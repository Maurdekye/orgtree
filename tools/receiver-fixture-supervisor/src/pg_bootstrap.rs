//! Exclusive disposable PostgreSQL 18.6-4 cluster lifecycle and checked
//! same-connection bootstrapping with ZERO `DROP` statements.
//!
//! Matches the exact contract expected by
//! `engine/rs/orgtree-engine/src/net/receiver_fixture/guard.rs`:
//! - Cluster superuser role: `pair_bootstrap`
//! - Restricted fixture role & pristine DB: `orginbox_queue_fixture`
//! - Admin-owned marker table: `fixture_guard.run_identity (nonce BYTEA NOT NULL)`
//! - Every DDL executes on the exact checked connection that verified
//!   `current_database()`, `current_user`, `session_user`, `inet_server_addr()`,
//!   `inet_server_port()`, `pg_backend_pid()`, and canonical `data_directory`.

use crate::fs_guard::{
    check_ancestors_plain, open_pinned_dir, write_exclusive_new_file, ExclusiveRunRoots,
};
use crate::pg_pin::VerifiedPgToolchain;
use crate::proc_job::{
    build_pg_env, host_env_utf8, sanitize_diagnostic_text, spawn_in_job, JobContainment,
    ManagedProcess, StdioTarget,
};
use anyhow::{bail, ensure, Context, Result};
use rand::RngCore;
use std::ffi::OsString;
use std::fs::OpenOptions;
use std::io::Write;
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use tokio_postgres::{Client, Config, NoTls};

pub(crate) const ADMIN_ROLE: &str = "pair_bootstrap";
pub(crate) const FIXTURE_ROLE: &str = "orginbox_queue_fixture";
pub(crate) const FIXTURE_DB: &str = "orginbox_queue_fixture";
const DEFAULT_PG_PORT: u16 = 5432;
const DEFAULT_HUB_PORT: u16 = 7370;
const PROBE_TIMEOUT: Duration = Duration::from_secs(5);
const CONN_JOIN_TIMEOUT: Duration = Duration::from_secs(2);

const ADMIN_OBSERVE_SQL: &str = "
SELECT current_database()::text,
       current_user::text,
       session_user::text,
       host(inet_server_addr()),
       inet_server_port(),
       pg_backend_pid(),
       current_setting('data_directory'),
       d.oid::bigint
FROM pg_database d
WHERE d.datname = current_database()";

const MAINTENANCE_PRISTINE_SQL: &str = "
SELECT NOT EXISTS (SELECT FROM pg_roles WHERE rolname = 'orginbox_queue_fixture')
   AND NOT EXISTS (SELECT FROM pg_database WHERE datname = 'orginbox_queue_fixture')";

const TARGET_DB_PRISTINE_SQL: &str = "
SELECT NOT EXISTS (SELECT FROM pg_namespace WHERE nspname NOT IN
        ('pg_catalog','pg_toast','information_schema','public'))
   AND NOT EXISTS (SELECT FROM pg_class c JOIN pg_namespace n ON c.relnamespace = n.oid
        WHERE n.nspname = 'public')
   AND NOT EXISTS (SELECT FROM pg_proc p JOIN pg_namespace n ON p.pronamespace = n.oid
        WHERE n.nspname = 'public')
   AND NOT EXISTS (SELECT FROM pg_type t JOIN pg_namespace n ON t.typnamespace = n.oid
        WHERE n.nspname = 'public')
   AND NOT EXISTS (SELECT FROM pg_extension WHERE extname <> 'plpgsql')
   AND to_regnamespace('ot') IS NULL
   AND to_regclass('public.ot_migrations') IS NULL
   AND to_regnamespace('fixture_guard') IS NULL";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AdminObservation {
    pub(crate) db: String,
    pub(crate) current_user: String,
    pub(crate) session_user: String,
    pub(crate) host: String,
    pub(crate) port: i32,
    pub(crate) pid: i32,
    pub(crate) data_directory: PathBuf,
    pub(crate) db_oid: i64,
}

pub(crate) struct BootstrappedTarget {
    pub(crate) port: u16,
    pub(crate) database_oid: i64,
    pub(crate) marker: [u8; 32],
    pub(crate) password: [u8; 32],
}

pub(crate) fn valid_pg_port(port: u16) -> bool {
    port > 1024 && port != DEFAULT_PG_PORT && port != DEFAULT_HUB_PORT
}

fn random_nonzero_32() -> [u8; 32] {
    let mut out = [0u8; 32];
    loop {
        rand::thread_rng().fill_bytes(&mut out);
        if out != [0u8; 32] {
            return out;
        }
    }
}

fn pick_valid_pg_port() -> Result<u16> {
    for _ in 0..32 {
        let listener = TcpListener::bind(("127.0.0.1", 0))
            .context("could not bind ephemeral loopback port for PostgreSQL")?;
        let port = listener.local_addr()?.port();
        drop(listener);
        if valid_pg_port(port) {
            return Ok(port);
        }
    }
    bail!("could not allocate a valid non-reserved ephemeral loopback port for PostgreSQL");
}

pub(crate) fn admin_observation_matches(
    expected_db: &str,
    expected_port: u16,
    expected_oid: Option<i64>,
    expected_data_canon: &Path,
    obs: &AdminObservation,
) -> bool {
    valid_pg_port(expected_port)
        && obs.db == expected_db
        && obs.current_user == ADMIN_ROLE
        && obs.session_user == ADMIN_ROLE
        && obs.host == "127.0.0.1"
        && obs.port == i32::from(expected_port)
        && obs.pid > 0
        && obs.db_oid > 0
        && expected_oid.is_none_or(|oid| obs.db_oid == oid)
        && obs.data_directory == expected_data_canon
}

/// Pure gate called directly before any admin DDL on the checked connection.
pub(crate) fn permit_admin_ddl(
    expected_db: &str,
    expected_port: u16,
    expected_oid: Option<i64>,
    expected_data_canon: &Path,
    first: &AdminObservation,
    second: &AdminObservation,
    pristine: bool,
    dir_check: Result<()>,
) -> Result<()> {
    dir_check?;
    ensure!(
        pristine
            && admin_observation_matches(
                expected_db,
                expected_port,
                expected_oid,
                expected_data_canon,
                first
            )
            && admin_observation_matches(
                expected_db,
                expected_port,
                expected_oid,
                expected_data_canon,
                second
            )
            && first.pid == second.pid,
        "refusing admin DDL on unverified PostgreSQL connection"
    );
    Ok(())
}

async fn observe_admin(client: &Client, expected_data_dir: &Path) -> Result<AdminObservation> {
    let row = tokio::time::timeout(PROBE_TIMEOUT, client.query_one(ADMIN_OBSERVE_SQL, &[]))
        .await
        .context("admin identity observation timed out")??;
    let raw_data_dir: String = row.try_get(6)?;
    let data_path = PathBuf::from(&raw_data_dir);
    ensure!(
        data_path.is_absolute(),
        "PostgreSQL data_directory is not absolute: {raw_data_dir}"
    );
    check_ancestors_plain(&data_path)?;
    let canon = data_path
        .canonicalize()
        .with_context(|| format!("could not canonicalize PG data_directory {raw_data_dir}"))?;
    ensure!(
        canon == expected_data_dir,
        "PostgreSQL data_directory {} does not match exclusive cluster {}",
        canon.display(),
        expected_data_dir.display()
    );
    Ok(AdminObservation {
        db: row.try_get(0)?,
        current_user: row.try_get(1)?,
        session_user: row.try_get(2)?,
        host: row.try_get(3)?,
        port: row.try_get(4)?,
        pid: row.try_get(5)?,
        data_directory: canon,
        db_oid: row.try_get(7)?,
    })
}

fn admin_pg_config(port: u16, db: &str, password_hex: &str) -> Config {
    let mut cfg = Config::new();
    cfg.host("127.0.0.1")
        .port(port)
        .dbname(db)
        .user(ADMIN_ROLE)
        .password(password_hex)
        .connect_timeout(PROBE_TIMEOUT)
        .options("-csearch_path=public -cstatement_timeout=30000");
    cfg
}

async fn close_direct_connection(
    client: Client,
    driver: tokio::task::JoinHandle<std::result::Result<(), tokio_postgres::Error>>,
) -> Result<()> {
    drop(client);
    match tokio::time::timeout(CONN_JOIN_TIMEOUT, driver).await {
        Ok(Ok(Ok(()))) => Ok(()),
        Ok(Ok(Err(e))) => bail!("admin PostgreSQL driver error on close: {e}"),
        Ok(Err(e)) => bail!("admin PostgreSQL driver panicked: {e}"),
        Err(_) => bail!("admin PostgreSQL driver did not exit within teardown timeout"),
    }
}

pub(crate) struct DisposableCluster {
    pg_job: JobContainment,
    postmaster: Option<ManagedProcess>,
    port: u16,
    pg_data_dos: PathBuf,
    pg_tmp_dos: PathBuf,
    pg_ctl: PathBuf,
}

impl DisposableCluster {
    pub(crate) async fn start_and_bootstrap(
        toolchain: &VerifiedPgToolchain,
        roots: &ExclusiveRunRoots,
        setup_deadline: Instant,
    ) -> Result<(Self, BootstrappedTarget)> {
        roots.verify_all_live()?;
        let pg_data_dos = roots.pg_data.plain_dos_path()?;
        let pg_tmp_dos = roots.pg_tmp.plain_dos_path()?;
        let pg_secrets_dos = roots.pg_secrets.plain_dos_path()?;
        let pg_log_dos = roots.pg_log.plain_dos_path()?;

        let mut admin_pw = random_nonzero_32();
        let mut admin_pw_hex = hex::encode(admin_pw);
        let fixture_pw = random_nonzero_32();
        let mut marker = random_nonzero_32();
        while marker == fixture_pw || marker == admin_pw {
            marker = random_nonzero_32();
        }

        let pg_env = build_pg_env(&pg_tmp_dos, cfg!(windows), host_env_utf8)?;

        // 1. Run `initdb` in its own kill-on-close Job with an ephemeral pwfile
        // overwritten and deleted only after `initdb` and all descendants exit.
        let pwfile = pg_secrets_dos.join(".initdb-pw.tmp");
        let initdb_res = (|| -> Result<()> {
            let initdb_job = JobContainment::new().context("could not create initdb Job")?;
            write_exclusive_new_file(&pwfile, admin_pw_hex.as_bytes())
                .context("could not write temporary initdb pwfile")?;
            let initdb_args: Vec<OsString> = vec![
                OsString::from("-D"),
                pg_data_dos.as_os_str().to_os_string(),
                OsString::from("-U"),
                OsString::from(ADMIN_ROLE),
                OsString::from(format!("--pwfile={}", pwfile.display())),
                OsString::from("-A"),
                OsString::from("scram-sha-256"),
                OsString::from("-E"),
                OsString::from("UTF8"),
                OsString::from("--locale=C"),
                OsString::from("--no-instructions"),
            ];
            let mut proc = spawn_in_job(
                &initdb_job,
                &toolchain.initdb,
                &initdb_args,
                &pg_tmp_dos,
                &pg_env,
                cfg!(windows),
                StdioTarget::Capture,
                None,
                None,
            )
            .context("could not start initdb")?;
            let wait_limit = setup_deadline.min(Instant::now() + Duration::from_secs(60));
            let wait_res = proc.wait_until(wait_limit);
            let drain_res = initdb_job.terminate_and_wait_zero(1, Duration::from_secs(5));
            let out = proc.take_captured_output();
            let code = wait_res?.ok_or_else(|| anyhow::anyhow!("initdb timed out"))?;
            let _ = drain_res?;
            ensure!(
                code == 0,
                "initdb failed with exit code {code}: {}",
                sanitize_diagnostic_text(&out.stderr, 400)
            );
            Ok(())
        })();
        // Overwrite and remove temporary pwfile unconditionally before proceeding.
        if let Ok(mut f) = OpenOptions::new().write(true).open(&pwfile) {
            let _ = f.write_all(&vec![0u8; admin_pw_hex.len()]);
            let _ = f.sync_all();
        }
        let _ = std::fs::remove_file(&pwfile);
        if let Err(err) = initdb_res {
            admin_pw.fill(0);
            unsafe { admin_pw_hex.as_bytes_mut().fill(0) };
            return Err(err);
        }

        // 2. Start `postgres` with restricted token inside a dedicated `pg_job`
        // on a valid non-reserved loopback port.
        let pg_job = JobContainment::new().context("could not create PostgreSQL Job")?;
        let port = pick_valid_pg_port()?;
        let log_file = OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(pg_log_dos.join("postgres.log"))
            .context("could not create postgres.log")?;
        let mut pg_args: Vec<OsString> = vec![
            OsString::from("-D"),
            pg_data_dos.as_os_str().to_os_string(),
            OsString::from("-p"),
            OsString::from(port.to_string()),
            OsString::from("-c"),
            OsString::from("listen_addresses=127.0.0.1"),
            OsString::from("-c"),
            OsString::from("ssl=off"),
            OsString::from("-c"),
            OsString::from("max_connections=64"),
            OsString::from("-c"),
            OsString::from("shared_buffers=64MB"),
            OsString::from("-c"),
            OsString::from("fsync=off"),
            OsString::from("-c"),
            OsString::from("synchronous_commit=off"),
            OsString::from("-c"),
            OsString::from("full_page_writes=off"),
            OsString::from("-c"),
            OsString::from("jit=off"),
            OsString::from("-c"),
            OsString::from("logging_collector=off"),
        ];
        #[cfg(unix)]
        {
            pg_args.push(OsString::from("-c"));
            pg_args.push(OsString::from("unix_socket_directories="));
        }
        let postmaster = spawn_in_job(
            &pg_job,
            &toolchain.postgres,
            &pg_args,
            &pg_tmp_dos,
            &pg_env,
            cfg!(windows),
            StdioTarget::LogFile(&log_file),
            None,
            None,
        )
        .context("could not start disposable postgres")?;
        drop(log_file);

        let mut cluster = Self {
            pg_job,
            postmaster: Some(postmaster),
            port,
            pg_data_dos,
            pg_tmp_dos,
            pg_ctl: toolchain.pg_ctl.clone(),
        };

        let bootstrap_res = cluster
            .bootstrap_same_connection(roots, &admin_pw_hex, &fixture_pw, &marker, setup_deadline)
            .await;

        admin_pw.fill(0);
        unsafe { admin_pw_hex.as_bytes_mut().fill(0) };

        match bootstrap_res {
            Ok(database_oid) => Ok((
                cluster,
                BootstrappedTarget {
                    port,
                    database_oid,
                    marker,
                    password: fixture_pw,
                },
            )),
            Err(err) => {
                let _ = cluster
                    .stop_and_verify(roots, Instant::now() + Duration::from_secs(20))
                    .await;
                Err(err)
            }
        }
    }

    async fn connect_ready(
        &self,
        db: &str,
        admin_pw_hex: &str,
        deadline: Instant,
    ) -> Result<(
        Client,
        tokio::task::JoinHandle<std::result::Result<(), tokio_postgres::Error>>,
    )> {
        let cfg = admin_pg_config(self.port, db, admin_pw_hex);
        loop {
            if let Some(pm) = self.postmaster.as_ref() {
                if let Some(code) = pm.try_wait()? {
                    bail!("disposable postgres exited early during startup (code {code})");
                }
            }
            let Some(rem) = deadline.checked_duration_since(Instant::now()) else {
                bail!("disposable postgres did not accept connections before setup deadline");
            };
            let attempt = rem.min(PROBE_TIMEOUT);
            match tokio::time::timeout(attempt, cfg.connect(NoTls)).await {
                Ok(Ok((client, conn))) => {
                    let driver = tokio::spawn(conn);
                    return Ok((client, driver));
                }
                Ok(Err(_)) | Err(_) => {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
            }
        }
    }

    fn verify_pg_data_identity(&self, roots: &ExclusiveRunRoots, observed: &Path) -> Result<()> {
        roots.pg_data.verify_live()?;
        ensure!(
            observed == roots.pg_data.canonical,
            "observed data_directory does not match exclusive pg/data"
        );
        let (_h, live_id) = open_pinned_dir(observed)?;
        ensure!(
            live_id == roots.pg_data.id(),
            "observed data_directory file identity differs from pinned pg/data handle"
        );
        Ok(())
    }

    async fn bootstrap_same_connection(
        &self,
        roots: &ExclusiveRunRoots,
        admin_pw_hex: &str,
        fixture_pw: &[u8; 32],
        marker: &[u8; 32],
        setup_deadline: Instant,
    ) -> Result<i64> {
        // Connection 1: maintenance DB `postgres` — verify exact cluster identity
        // and create restricted role + pristine DB on the EXACT SAME connection.
        let (c1, d1) = self
            .connect_ready("postgres", admin_pw_hex, setup_deadline)
            .await?;
        let db_oid = async {
            let first = observe_admin(&c1, &roots.pg_data.canonical).await?;
            self.verify_pg_data_identity(roots, &first.data_directory)?;
            let pristine: bool =
                tokio::time::timeout(PROBE_TIMEOUT, c1.query_one(MAINTENANCE_PRISTINE_SQL, &[]))
                    .await??
                    .try_get(0)?;
            let second = observe_admin(&c1, &roots.pg_data.canonical).await?;
            permit_admin_ddl(
                "postgres",
                self.port,
                None,
                &roots.pg_data.canonical,
                &first,
                &second,
                pristine,
                self.verify_pg_data_identity(roots, &second.data_directory),
            )?;

            // Validated lowercase 64-hex password; zeroed immediately after DDL.
            let mut fixture_pw_hex = hex::encode(fixture_pw);
            ensure!(
                fixture_pw_hex.len() == 64
                    && fixture_pw_hex
                        .bytes()
                        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            );
            let mut create_role_sql = format!(
                "CREATE ROLE {FIXTURE_ROLE} LOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE NOINHERIT NOREPLICATION NOBYPASSRLS PASSWORD '{fixture_pw_hex}'"
            );
            let role_res =
                tokio::time::timeout(PROBE_TIMEOUT, c1.batch_execute(&create_role_sql)).await;
            unsafe {
                fixture_pw_hex.as_bytes_mut().fill(0);
                create_role_sql.as_bytes_mut().fill(0);
            }
            role_res??;

            let create_db_sql = format!(
                "CREATE DATABASE {FIXTURE_DB} OWNER {ADMIN_ROLE} TEMPLATE template0 ENCODING 'UTF8' LC_COLLATE 'C' LC_CTYPE 'C'"
            );
            tokio::time::timeout(Duration::from_secs(30), c1.batch_execute(&create_db_sql))
                .await??;

            let oid: i64 = tokio::time::timeout(
                PROBE_TIMEOUT,
                c1.query_one(
                    "SELECT oid::bigint FROM pg_database WHERE datname = $1",
                    &[&FIXTURE_DB],
                ),
            )
            .await??
            .try_get(0)?;
            ensure!(oid > 0, "invalid created database OID");
            let after = observe_admin(&c1, &roots.pg_data.canonical).await?;
            ensure!(
                after.pid == first.pid,
                "maintenance admin connection PID changed during bootstrap"
            );
            Ok::<_, anyhow::Error>(oid)
        }
        .await;
        let close1 = close_direct_connection(c1, d1).await;
        let database_oid = db_oid?;
        close1?;

        // Connection 2: fresh pristine DB `orginbox_queue_fixture` — verify exact
        // DB OID + data_directory + pristine baseline, then apply minimal grants
        // and write `fixture_guard.run_identity` marker on the EXACT SAME connection.
        let (c2, d2) = self
            .connect_ready(FIXTURE_DB, admin_pw_hex, setup_deadline)
            .await?;
        let marker_res = async {
            let first = observe_admin(&c2, &roots.pg_data.canonical).await?;
            self.verify_pg_data_identity(roots, &first.data_directory)?;
            let pristine: bool =
                tokio::time::timeout(PROBE_TIMEOUT, c2.query_one(TARGET_DB_PRISTINE_SQL, &[]))
                    .await??
                    .try_get(0)?;
            let second = observe_admin(&c2, &roots.pg_data.canonical).await?;
            permit_admin_ddl(
                FIXTURE_DB,
                self.port,
                Some(database_oid),
                &roots.pg_data.canonical,
                &first,
                &second,
                pristine,
                self.verify_pg_data_identity(roots, &second.data_directory),
            )?;

            let setup_sql = format!(
                "REVOKE ALL ON DATABASE {FIXTURE_DB} FROM PUBLIC;
                 GRANT CONNECT, CREATE, TEMPORARY ON DATABASE {FIXTURE_DB} TO {FIXTURE_ROLE};
                 REVOKE ALL ON SCHEMA public FROM PUBLIC;
                 GRANT USAGE, CREATE ON SCHEMA public TO {FIXTURE_ROLE};
                 CREATE SCHEMA fixture_guard AUTHORIZATION {ADMIN_ROLE};
                 REVOKE ALL ON SCHEMA fixture_guard FROM PUBLIC;
                 GRANT USAGE ON SCHEMA fixture_guard TO {FIXTURE_ROLE};
                 CREATE TABLE fixture_guard.run_identity (nonce BYTEA NOT NULL);
                 REVOKE ALL ON TABLE fixture_guard.run_identity FROM PUBLIC;
                 GRANT SELECT ON TABLE fixture_guard.run_identity TO {FIXTURE_ROLE};"
            );
            tokio::time::timeout(PROBE_TIMEOUT, c2.batch_execute(&setup_sql)).await??;
            tokio::time::timeout(
                PROBE_TIMEOUT,
                c2.execute(
                    "INSERT INTO fixture_guard.run_identity (nonce) VALUES ($1)",
                    &[&marker.as_slice()],
                ),
            )
            .await??;
            let count: i64 = tokio::time::timeout(
                PROBE_TIMEOUT,
                c2.query_one("SELECT count(*) FROM fixture_guard.run_identity", &[]),
            )
            .await??
            .try_get(0)?;
            ensure!(count == 1, "expected exactly 1 run_identity marker row");
            let after = observe_admin(&c2, &roots.pg_data.canonical).await?;
            ensure!(
                after.pid == first.pid && after.db_oid == database_oid,
                "target DB admin connection identity changed during marker bootstrap"
            );
            Ok::<_, anyhow::Error>(())
        }
        .await;
        let close2 = close_direct_connection(c2, d2).await;
        marker_res?;
        close2?;

        Ok(database_oid)
    }

    pub(crate) async fn stop_and_verify(
        &mut self,
        roots: &ExclusiveRunRoots,
        deadline: Instant,
    ) -> Result<u32> {
        let mut errors = Vec::new();
        // Graceful fast shutdown via pinned `pg_ctl` only while pinned pg/data is live.
        if roots.pg_data.verify_live().is_ok() {
            let pg_env = build_pg_env(&self.pg_tmp_dos, cfg!(windows), host_env_utf8);
            if let Ok(env) = pg_env {
                let stop_args: Vec<OsString> = vec![
                    OsString::from("-D"),
                    self.pg_data_dos.as_os_str().to_os_string(),
                    OsString::from("stop"),
                    OsString::from("-m"),
                    OsString::from("fast"),
                    OsString::from("-w"),
                    OsString::from("-t"),
                    OsString::from("15"),
                ];
                if let Ok(mut proc) = spawn_in_job(
                    &self.pg_job,
                    &self.pg_ctl,
                    &stop_args,
                    &self.pg_tmp_dos,
                    &env,
                    cfg!(windows),
                    StdioTarget::Capture,
                    None,
                    None,
                ) {
                    let wait_limit = deadline.min(Instant::now() + Duration::from_secs(18));
                    let _ = proc.wait_until(wait_limit);
                    let _ = proc.take_captured_output();
                }
            }
        } else {
            errors.push("pg/data handle verification failed before pg_ctl stop".to_owned());
        }

        if let Some(pm) = self.postmaster.as_ref() {
            let wait_limit = deadline.min(Instant::now() + Duration::from_secs(5));
            match pm.wait_until(wait_limit) {
                Ok(Some(_)) => {}
                Ok(None) => errors
                    .push("postmaster did not exit gracefully; forcing Job termination".to_owned()),
                Err(e) => errors.push(format!("postmaster wait error: {e}")),
            }
        }

        let remaining = match self
            .pg_job
            .terminate_and_wait_zero(1, Duration::from_secs(10))
        {
            Ok(0) => 0,
            Ok(n) => {
                errors.push(format!("PostgreSQL Job still has {n} active process(es)"));
                n
            }
            Err(e) => {
                errors.push(format!("PostgreSQL Job teardown failed: {e}"));
                self.pg_job.active_processes().unwrap_or(1)
            }
        };

        if let Some(pm) = self.postmaster.take() {
            match pm.try_wait() {
                Ok(Some(_)) => {}
                Ok(None) => {
                    errors.push("postmaster handle still active after Job termination".to_owned())
                }
                Err(e) => errors.push(format!("postmaster final status error: {e}")),
            }
        }

        // Verify loopback socket is no longer accepting connections.
        let addr: SocketAddr = ([127, 0, 0, 1], self.port).into();
        if TcpStream::connect_timeout(&addr, Duration::from_millis(200)).is_ok() {
            errors.push(format!(
                "loopback port {} still accepts connections after PostgreSQL shutdown",
                self.port
            ));
        }

        if remaining != 0 || !errors.is_empty() {
            bail!("PostgreSQL teardown error: {}", errors.join("; "));
        }
        Ok(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn admin_ddl_gate_refuses_every_mismatch_with_zero_ddl_calls() {
        let expected_dir = PathBuf::from(if cfg!(windows) {
            r"\\?\S:\orgtree\build\fix\run-1\pg\data"
        } else {
            "/tmp/fix/run-1/pg/data"
        });
        let valid = || AdminObservation {
            db: FIXTURE_DB.into(),
            current_user: ADMIN_ROLE.into(),
            session_user: ADMIN_ROLE.into(),
            host: "127.0.0.1".into(),
            port: 41234,
            pid: 99,
            data_directory: expected_dir.clone(),
            db_oid: 16384,
        };
        let mut ddl_calls = 0usize;
        let mut try_ddl = |port, oid, a: AdminObservation, b: AdminObservation, pristine, dir| {
            if permit_admin_ddl(FIXTURE_DB, port, oid, &expected_dir, &a, &b, pristine, dir).is_ok()
            {
                ddl_calls += 1;
            }
        };

        for mutate in [
            (|o: &mut AdminObservation| o.db = "other".into()) as fn(&mut AdminObservation),
            |o| o.current_user = "postgres".into(),
            |o| o.session_user = "postgres".into(),
            |o| o.host = "::1".into(),
            |o| o.port = 41235,
            |o| o.pid = 100,
            |o| o.db_oid = 16385,
            |o| o.data_directory = PathBuf::from("/wrong/data"),
        ] {
            let mut a = valid();
            mutate(&mut a);
            try_ddl(41234, Some(16384), a, valid(), true, Ok(()));
            let mut b = valid();
            mutate(&mut b);
            try_ddl(41234, Some(16384), valid(), b, true, Ok(()));
        }
        for bad_port in [0u16, 1024, DEFAULT_PG_PORT, DEFAULT_HUB_PORT] {
            let mut a = valid();
            a.port = i32::from(bad_port);
            let mut b = valid();
            b.port = i32::from(bad_port);
            try_ddl(bad_port, Some(16384), a, b, true, Ok(()));
        }
        try_ddl(41234, Some(16384), valid(), valid(), false, Ok(()));
        try_ddl(
            41234,
            Some(16384),
            valid(),
            valid(),
            true,
            Err(anyhow::anyhow!("drifted handle")),
        );
        assert_eq!(ddl_calls, 0);
        assert!(permit_admin_ddl(
            FIXTURE_DB,
            41234,
            Some(16384),
            &expected_dir,
            &valid(),
            &valid(),
            true,
            Ok(())
        )
        .is_ok());
    }

    #[test]
    fn no_drop_statements_exist_in_bootstrap_sql() {
        for sql in [
            ADMIN_OBSERVE_SQL,
            MAINTENANCE_PRISTINE_SQL,
            TARGET_DB_PRISTINE_SQL,
        ] {
            assert!(!sql.to_ascii_uppercase().contains("DROP "));
        }
    }
}
