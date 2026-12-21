//! Restricted side of the test supervisor boundary, adapted from 81cb495
//! (`net/inline_pair/guard.rs`) while preserving its exact security properties.
//! No URL, admin login, destructive DDL, or fallback to an unguarded engine pool.
use super::*;
use deadpool_postgres::{Hook, HookError, Manager, ManagerConfig, Pool, RecyclingMethod, Runtime};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use tokio_postgres::{Client, Config, NoTls};

const ROLE: &str = "orginbox_queue_fixture";
const DEFAULT_PG_PORT: u16 = 5432;
pub(super) const PROBE: Duration = Duration::from_secs(5);

// The supervisor owns the private directories and checks their ACL, owner and
// stable file identities via retained handles on each invocation. These values
// never come from argv or an inherited environment DSN.
pub(super) struct Bootstrap {
    pub parent: PathBuf,
    pub root: PathBuf,
    pub verify_handles: Box<dyn Fn() -> Result<()> + Send + Sync>,
    pub password: [u8; 32],
    pub target: Target,
}

#[derive(Clone)]
pub(super) struct Target {
    pub port: u16,
    pub database_oid: i64,
    pub marker: [u8; 32],
}

#[nolog]
pub(super) fn valid_pg_port(port: u16) -> bool {
    port > 1024 && port != DEFAULT_PG_PORT && port != DEFAULT_HUB_PORT
}

#[nolog]
pub(super) fn plain_directory(dir: &Path) -> Result<()> {
    let info = dir.symlink_metadata()?;
    ensure!(info.is_dir() && !info.is_symlink());
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        ensure!(info.file_attributes() & 0x400 == 0);
    }
    Ok(())
}

#[nolog]
pub(super) fn fresh_root(b: &Bootstrap) -> Result<()> {
    (b.verify_handles)()?;
    ensure!(b.parent.is_absolute() && b.root.parent() == Some(b.parent.as_path()));
    ensure!(b.root.file_name() == Some(std::ffi::OsStr::new("engine")));
    for dir in b.root.ancestors() {
        plain_directory(dir)?;
    }
    ensure!(
        b.parent.canonicalize()? == b.parent && b.root.canonicalize()? == b.parent.join("engine")
    );
    ensure!(b.root.read_dir()?.next().is_none());
    (b.verify_handles)()
}

// The checked cluster admin creates this single-row table in the exact fresh
// database and grants USAGE + SELECT only. Never send the expected nonce in
// SQL or request a marker from an arbitrary server.
const SESSION: &str = "
SELECT current_database()::text, current_user::text, session_user::text,
       host(inet_server_addr()), inet_server_port(), pg_backend_pid(),
       d.oid::bigint, m.nonce,
       (d.datdba = a.oid AND n.nspowner=a.oid AND c.relowner=a.oid
        AND c.relkind='r' AND c.relpersistence='p' AND NOT c.relrowsecurity
        AND NOT pg_has_role(current_user,a.oid,'MEMBER')
        AND NOT EXISTS (SELECT FROM pg_auth_members WHERE member=u.oid)
        AND NOT (u.rolsuper OR u.rolcreatedb OR u.rolcreaterole OR u.rolreplication OR u.rolbypassrls)
        AND NOT has_schema_privilege(n.oid,'CREATE')
        AND NOT has_table_privilege(c.oid,'INSERT,UPDATE,DELETE,TRUNCATE,REFERENCES,TRIGGER'))
FROM fixture_guard.run_identity m
JOIN pg_class c ON c.oid=m.tableoid JOIN pg_namespace n ON n.oid=c.relnamespace
JOIN pg_roles a ON a.rolname='pair_bootstrap'
JOIN pg_roles u ON u.rolname=current_user
JOIN pg_database d ON d.datname=current_database()
WHERE n.nspname='fixture_guard' AND c.relname='run_identity'";

// Allow only the baseline catalogs, public and the private marker. Refuse
// even an empty ot schema, a migration journal or an unrelated user object.
const PRISTINE: &str = "
SELECT NOT EXISTS (SELECT FROM pg_namespace WHERE nspname NOT IN
        ('pg_catalog','pg_toast','information_schema','public','fixture_guard'))
   AND NOT EXISTS (SELECT FROM pg_class c JOIN pg_namespace n ON c.relnamespace=n.oid
        WHERE n.nspname IN ('public','fixture_guard') AND c.oid <> 'fixture_guard.run_identity'::regclass)
   AND NOT EXISTS (SELECT FROM pg_proc p JOIN pg_namespace n ON p.pronamespace=n.oid
        WHERE n.nspname IN ('public','fixture_guard'))
   AND NOT EXISTS (SELECT FROM pg_type t JOIN pg_namespace n ON t.typnamespace=n.oid
        WHERE n.nspname IN ('public','fixture_guard') AND t.typrelid <> 'fixture_guard.run_identity'::regclass
        AND t.typelem <> 'fixture_guard.run_identity'::regtype)
   AND NOT EXISTS (SELECT FROM pg_extension WHERE extname <> 'plpgsql')
   AND to_regnamespace('ot') IS NULL AND to_regclass('public.ot_migrations') IS NULL";

struct Observation {
    db: String,
    role: String,
    session: String,
    host: String,
    port: i32,
    pid: i32,
    oid: i64,
    marker: Vec<u8>,
    restricted: bool,
}

#[nolog]
fn matches_target(t: &Target, o: &Observation) -> bool {
    valid_pg_port(t.port)
        && t.database_oid > 0
        && t.marker != [0; 32]
        && o.db == ROLE
        && o.role == ROLE
        && o.session == ROLE
        && o.host == "127.0.0.1"
        && o.port == i32::from(t.port)
        && o.pid > 0
        && o.oid == t.database_oid
        && o.marker.as_slice() == t.marker
        && o.restricted
}

#[nolog]
async fn observe(c: &Client) -> Result<Observation> {
    let r = tokio::time::timeout(PROBE, c.query_one(SESSION, &[])).await??;
    Ok(Observation {
        db: r.try_get(0)?,
        role: r.try_get(1)?,
        session: r.try_get(2)?,
        host: r.try_get(3)?,
        port: r.try_get(4)?,
        pid: r.try_get(5)?,
        oid: r.try_get(6)?,
        marker: r.try_get(7)?,
        restricted: r.try_get(8)?,
    })
}

#[nolog]
fn permit_ddl(
    t: &Target,
    first: &Observation,
    last: &Observation,
    pristine: bool,
    root: Result<()>,
) -> Result<()> {
    root?;
    ensure!(
        pristine && matches_target(t, first) && matches_target(t, last) && first.pid == last.pid,
        "refusing unverified fixture"
    );
    Ok(())
}

// Each deadpool-postgres ClientWrapper owns a distinct Arc<StatementCache>.
// Retain the allocation (not its contents) as an identity across wrapper moves
// and checkouts. A discarded client cannot donate its identity to a new one.
type Binding = Arc<dyn Send + Sync>;
type ClientId = std::sync::Weak<dyn Send + Sync>;

// Deadpool can discard a failed recycle and silently replace the client.
// Latch failures across both hook paths so such a run cannot report success.
#[derive(Clone)]
pub(super) struct Check {
    target: Target,
    failed: Arc<AtomicBool>,
    backends: Arc<std::sync::Mutex<Vec<(ClientId, i32)>>>,
    recycled: Arc<AtomicBool>,
}

#[nolog]
impl Check {
    fn new(target: Target) -> Self {
        Self {
            target,
            failed: Arc::new(AtomicBool::new(false)),
            backends: Arc::new(std::sync::Mutex::new(Vec::new())),
            recycled: Arc::new(AtomicBool::new(false)),
        }
    }

    fn accept(&self, client: Binding, o: &Observation, recycle: bool) -> bool {
        if self.failed.load(Ordering::SeqCst) || !matches_target(&self.target, o) {
            return false;
        }
        let Ok(mut seen) = self.backends.lock() else {
            return false;
        };
        let client = Arc::downgrade(&client);
        if !recycle {
            if seen
                .iter()
                .any(|(key, pid)| *pid == o.pid || key.ptr_eq(&client))
            {
                return false;
            }
            seen.push((client, o.pid));
            return true;
        }
        if !seen
            .iter()
            .any(|(key, pid)| *pid == o.pid && key.ptr_eq(&client))
        {
            return false;
        }
        self.recycled.store(true, Ordering::SeqCst);
        true
    }

    fn checkout(&self, client: Binding, observation: Result<Observation>, recycle: bool) -> bool {
        if observation.is_ok_and(|o| self.accept(client, &o, recycle)) {
            return !self.failed.load(Ordering::SeqCst);
        }
        self.failed.store(true, Ordering::SeqCst);
        false
    }

    fn hook(&self, recycle: bool) -> Hook {
        let guard = self.clone();
        Hook::async_fn(move |c, _| {
            let guard = guard.clone();
            Box::pin(async move {
                let client: Binding = c.statement_cache.clone();
                if !guard.failed.load(Ordering::SeqCst)
                    && guard.checkout(client, observe(c).await, recycle)
                {
                    return Ok(());
                }
                Err(HookError::message("fixture database check failed"))
            })
        })
    }

    pub(super) async fn witness(&self, c: &Client, pid: i32) -> Result<()> {
        let o = observe(c).await?;
        ensure!(
            !self.failed.load(Ordering::SeqCst) && matches_target(&self.target, &o) && o.pid == pid
        );
        Ok(())
    }
}

#[nolog]
pub(super) fn config(b: &Bootstrap) -> Result<Config> {
    fresh_root(b)?;
    let t = &b.target;
    ensure!(
        valid_pg_port(t.port)
            && t.marker != [0; 32]
            && b.password != [0; 32]
            && t.marker != b.password
            && t.database_oid > 0
    );
    let mut cfg = Config::new();
    cfg.host("127.0.0.1")
        .port(t.port)
        .dbname(ROLE)
        .user(ROLE)
        .password(hex::encode(b.password))
        .connect_timeout(PROBE)
        .options("-csearch_path=public -cstatement_timeout=10000");
    Ok(cfg)
}

#[nolog]
pub(super) async fn prepare(b: &Bootstrap, mut c: Client) -> Result<(Client, i32, Pool, Check)> {
    let cfg = config(b)?;
    let t = &b.target;
    let first = observe(&c).await?;
    ensure!(matches_target(t, &first));
    let pristine = tokio::time::timeout(PROBE, c.query_one(PRISTINE, &[]))
        .await??
        .try_get::<_, bool>(0)?;
    permit_ddl(t, &first, &observe(&c).await?, pristine, fresh_root(b))?;
    crate::migrate::run(&mut c, &|_| {}).await?;
    let guard = Check::new(t.clone());
    guard.witness(&c, first.pid).await?;
    let mgr = Manager::from_config(
        cfg,
        NoTls,
        ManagerConfig {
            recycling_method: RecyclingMethod::Fast,
        },
    );
    let pool = Pool::builder(mgr)
        .max_size(6)
        .runtime(Runtime::Tokio1)
        .post_create(guard.hook(false))
        .post_recycle(guard.hook(true))
        .build()?;
    let verify_pool = async {
        // Exercise both the first checkout and reuse before provisioning an org.
        for _ in 0..2 {
            let _client = tokio::time::timeout(Duration::from_secs(12), pool.get()).await??;
        }
        ensure!(guard.recycled.load(Ordering::SeqCst) && !guard.failed.load(Ordering::SeqCst));
        fresh_root(b)?;
        Ok::<_, anyhow::Error>(())
    }
    .await;
    if let Err(err) = verify_pool {
        pool.close();
        return Err(err);
    }
    Ok((c, first.pid, pool, guard))
}

#[nolog]
fn sample() -> (Target, Observation) {
    let t = Target {
        port: 61234,
        database_oid: 87,
        marker: [9; 32],
    };
    let o = Observation {
        db: ROLE.into(),
        role: ROLE.into(),
        session: ROLE.into(),
        host: "127.0.0.1".into(),
        port: 61234,
        pid: 3,
        oid: 87,
        marker: vec![9; 32],
        restricted: true,
    };
    (t, o)
}

#[test]
#[nolog]
fn pool_mismatch_survives_replacement() {
    for error in 0..=2 {
        let check = Check::new(sample().0);
        let client: Binding = Arc::new(());
        assert!(check.checkout(client.clone(), Ok(sample().1), false));
        assert!(check.checkout(client.clone(), Ok(sample().1), true));
        assert!(check.recycled.load(Ordering::SeqCst));
        let mut bad = sample().1;
        let observation = match error {
            0 => {
                bad.pid += 1;
                Ok(bad)
            }
            1 => {
                bad.marker[1] ^= 1;
                Ok(bad)
            }
            _ => Err(anyhow::anyhow!("no response")),
        };
        assert!(!check.checkout(client, observation, true));
        let mut fresh = sample().1;
        fresh.pid += 2;
        assert!(!check.checkout(Arc::new(()), Ok(fresh), false));
    }
}

#[test]
#[nolog]
fn pool_cross_match_latches_through_replacement() {
    let check = Check::new(sample().0);
    let first: Binding = Arc::new(());
    let second: Binding = Arc::new(());
    let at = |pid| Ok(Observation { pid, ..sample().1 });
    for (key, pid) in [(&first, 31), (&second, 32)] {
        assert!(check.checkout(key.clone(), at(pid), false));
        assert!(check.checkout(key.clone(), at(pid), true));
    }
    assert!(!check.checkout(first, at(32), true));
    assert!(check.failed.load(Ordering::SeqCst));
    assert!(!check.checkout(Arc::new(()), at(33), false));
    assert!(!check.checkout(second, at(32), true));
}

#[test]
#[nolog]
fn refusal_precedes_ddl() {
    let target = sample().0;
    let valid = || sample().1;
    let mut calls = 0;
    let mut attempt = |t: &Target, a: Observation, b: Observation, pristine, root| {
        if permit_ddl(t, &a, &b, pristine, root).is_ok() {
            calls += 1;
        }
    };
    for alter in [
        (|o: &mut Observation| o.db = "postgres".into()) as fn(&mut Observation),
        |o| o.role.clear(),
        |o| o.session.clear(),
        |o| o.host = "::1".into(),
        |o| o.port += 1,
        |o| o.pid += 1,
        |o| o.oid += 1,
        |o| o.marker.clear(),
        |o| o.marker[0] ^= 1,
        |o| o.restricted = false,
    ] {
        let mut first = valid();
        alter(&mut first);
        attempt(&target, first, valid(), true, Ok(()));
        let mut last = valid();
        alter(&mut last);
        attempt(&target, valid(), last, true, Ok(()));
    }
    for bad_port in [0u16, 1024, DEFAULT_PG_PORT, DEFAULT_HUB_PORT] {
        let mut bad_target = sample().0;
        bad_target.port = bad_port;
        let mut first = valid();
        first.port = i32::from(bad_port);
        let mut last = valid();
        last.port = i32::from(bad_port);
        attempt(&bad_target, first, last, true, Ok(()));
    }
    attempt(&target, valid(), valid(), false, Ok(()));
    attempt(
        &target,
        valid(),
        valid(),
        true,
        Err(anyhow::anyhow!("unrelated root")),
    );
    assert_eq!(calls, 0);
    assert!(permit_ddl(&target, &valid(), &valid(), true, Ok(())).is_ok());
}
