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
    check_ancestors_plain, open_pinned_dir, plain_regular_file, write_exclusive_new_file,
    zeroize_bytes, zeroize_string, ExclusiveRunRoots,
};
use crate::pg_pin::VerifiedPgToolchain;
use crate::proc_job::{
    build_pg_env, host_env_utf8, sanitize_diagnostic_text, spawn_in_job, DrainEvidence,
    JobContainment, JobDrainReport, JobDrainState, ManagedProcess, StdioTarget, JOB_LIMITS_INITDB,
    JOB_LIMITS_PG_CTL, JOB_LIMITS_POSTGRES,
};
use anyhow::{anyhow, bail, ensure, Context, Result};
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
const OUTPUT_DRAIN_TIMEOUT: Duration = Duration::from_secs(2);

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

#[derive(Debug, Clone)]
pub(crate) struct PgStopReport {
    pub(crate) job_report: JobDrainReport,
    pub(crate) pg_ctl_job_report: JobDrainReport,
    pub(crate) port_closed: bool,
    pub(crate) graceful_exit: bool,
    pub(crate) errors: Vec<String>,
}

impl PgStopReport {
    pub(crate) fn not_started() -> Self {
        Self {
            job_report: JobDrainReport::not_started(),
            pg_ctl_job_report: JobDrainReport::not_started(),
            port_closed: true,
            graceful_exit: true,
            errors: Vec::new(),
        }
    }

    pub(crate) fn is_safe_to_clean(&self) -> bool {
        self.job_report.is_proven_empty()
            && self.pg_ctl_job_report.is_proven_empty()
            && self.port_closed
    }
}

pub(crate) struct PgStartError {
    pub(crate) stop_report: PgStopReport,
    pub(crate) error: anyhow::Error,
}

fn pg_err(context: &str, err: impl std::fmt::Display) -> anyhow::Error {
    anyhow!(
        "{context}: {}",
        sanitize_diagnostic_text(&err.to_string(), 300)
    )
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
#[allow(clippy::too_many_arguments)]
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
        .context("admin identity observation timed out")?
        .map_err(|e| pg_err("admin identity query failed", e))?;
    let raw_data_dir: String = row
        .try_get(6)
        .map_err(|e| pg_err("data_directory col", e))?;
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
        db: row.try_get(0).map_err(|e| pg_err("db col", e))?,
        current_user: row.try_get(1).map_err(|e| pg_err("current_user col", e))?,
        session_user: row.try_get(2).map_err(|e| pg_err("session_user col", e))?,
        host: row.try_get(3).map_err(|e| pg_err("host col", e))?,
        port: row.try_get(4).map_err(|e| pg_err("port col", e))?,
        pid: row.try_get(5).map_err(|e| pg_err("pid col", e))?,
        data_directory: canon,
        db_oid: row.try_get(7).map_err(|e| pg_err("oid col", e))?,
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
        Ok(Ok(Err(e))) => Err(pg_err("admin PostgreSQL driver error on close", e)),
        Ok(Err(e)) => Err(pg_err("admin PostgreSQL driver panicked", e)),
        Err(_) => bail!("admin PostgreSQL driver did not exit within teardown timeout"),
    }
}

pub(crate) struct DisposableCluster {
    pg_job: JobContainment,
    postmaster: Option<ManagedProcess>,
    port: u16,
    pg_data_dos: PathBuf,
    pg_tmp_dos: PathBuf,
}

impl DisposableCluster {
    pub(crate) async fn start_and_bootstrap(
        toolchain: &VerifiedPgToolchain,
        roots: &ExclusiveRunRoots,
        setup_deadline: Instant,
        evidence: &mut Vec<DrainEvidence>,
    ) -> std::result::Result<(Self, BootstrappedTarget), PgStartError> {
        let prep = (|| -> Result<(PathBuf, PathBuf, PathBuf, PathBuf, Vec<(String, String)>)> {
            toolchain.verify_live_for_launch()?;
            roots.verify_all_pristine()?;
            let pg_data_dos = roots.pg_data.plain_dos_path()?;
            let pg_tmp_dos = roots.pg_tmp.plain_dos_path()?;
            let pg_secrets_dos = roots.pg_secrets.plain_dos_path()?;
            let pg_log_dos = roots.pg_log.plain_dos_path()?;
            let pg_env = build_pg_env(&pg_tmp_dos, host_env_utf8)?;
            Ok((pg_data_dos, pg_tmp_dos, pg_secrets_dos, pg_log_dos, pg_env))
        })();
        let (pg_data_dos, pg_tmp_dos, pg_secrets_dos, pg_log_dos, pg_env) = match prep {
            Ok(v) => v,
            Err(error) => {
                return Err(PgStartError {
                    stop_report: PgStopReport::not_started(),
                    error,
                });
            }
        };

        let mut admin_pw = random_nonzero_32();
        let mut admin_pw_hex = hex::encode(admin_pw);
        let mut fixture_pw = random_nonzero_32();
        let mut marker = random_nonzero_32();
        while marker == fixture_pw || marker == admin_pw {
            marker = random_nonzero_32();
        }

        // 1. Run `initdb` in its own kill-on-close Job with an ephemeral pwfile
        // overwritten and deleted ONLY after `initdb_job` is drained.
        let pwfile = pg_secrets_dos.join(".initdb-pw.tmp");
        let mut initdb_job_report = JobDrainReport::not_started();
        let initdb_res = (|| -> Result<()> {
            toolchain.verify_live_for_launch()?;
            let initdb_job =
                JobContainment::new(JOB_LIMITS_INITDB).context("could not create initdb Job")?;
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
            let mut proc = match spawn_in_job(
                &initdb_job,
                &toolchain.initdb,
                &initdb_args,
                &roots.pg_tmp,
                &pg_env,
                StdioTarget::Capture,
                None,
                None,
            ) {
                Ok(p) => p,
                Err(e) => {
                    initdb_job_report = initdb_job.drain_immediately(Duration::from_secs(3));
                    return Err(e.context("could not start initdb"));
                }
            };
            let wait_limit = setup_deadline.min(Instant::now() + Duration::from_secs(60));
            let wait_res = proc.wait_until(wait_limit);
            // ALWAYS drain initdb_job BEFORE collecting captured output.
            initdb_job_report = initdb_job.drain_after_wait(
                "initdb",
                proc.pid,
                &wait_res,
                wait_limit,
                Duration::from_secs(5),
                evidence,
            );
            let out = proc.take_captured_output(OUTPUT_DRAIN_TIMEOUT);
            if !initdb_job_report.is_proven_empty() {
                bail!(
                    "initdb Job did not drain to zero active processes: {}",
                    initdb_job_report
                        .error
                        .as_deref()
                        .unwrap_or("active processes remain")
                );
            }
            ensure!(
                initdb_job_report.state == JobDrainState::CleanZero,
                "initdb Job required forced cleanup; see drain accounting"
            );
            let code = wait_res?.ok_or_else(|| anyhow!("initdb timed out"))?;
            ensure!(
                !out.drain_timed_out,
                "initdb output drain timed out after exit"
            );
            ensure!(
                code == 0,
                "initdb failed with exit code {code}: {}",
                sanitize_diagnostic_text(&out.stderr, 400)
            );
            Ok(())
        })();

        // Best-effort overwrite & remove temporary pwfile whenever pg_secrets
        // is verified live and pwfile is a plain regular file (never leave
        // plaintext admin password on disk even if a suspect root is preserved).
        if roots.pg_secrets.verify_live().is_ok() && plain_regular_file(&pwfile).is_ok() {
            if let Ok(mut f) = OpenOptions::new().write(true).open(&pwfile) {
                let zeros = vec![0u8; admin_pw_hex.len()];
                let _ = f.write_all(&zeros);
                let _ = f.sync_all();
            }
            let _ = std::fs::remove_file(&pwfile);
        }
        if let Err(error) = initdb_res {
            zeroize_bytes(&mut admin_pw);
            zeroize_string(&mut admin_pw_hex);
            zeroize_bytes(&mut fixture_pw);
            zeroize_bytes(&mut marker);
            let mut stop_report = PgStopReport::not_started();
            if let Some(ref e) = initdb_job_report.error {
                stop_report.errors.push(e.clone());
            }
            stop_report.job_report = initdb_job_report;
            return Err(PgStartError { stop_report, error });
        }

        // 2. Start `postgres` with restricted Medium token inside a dedicated
        // `pg_job` on a valid non-reserved loopback port.
        let mut pg_spawn_report = JobDrainReport::not_started();
        let spawn_pg = (|| -> Result<(JobContainment, ManagedProcess, u16)> {
            toolchain.verify_live_for_launch()?;
            roots.verify_all_live()?;
            let pg_job =
                JobContainment::new(JOB_LIMITS_POSTGRES).context("could not create PG Job")?;
            let port = pick_valid_pg_port()?;
            let log_file = OpenOptions::new()
                .create_new(true)
                .write(true)
                .open(pg_log_dos.join("postgres.log"))
                .context("could not create postgres.log")?;
            let pg_args: Vec<OsString> = vec![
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
            let postmaster = match spawn_in_job(
                &pg_job,
                &toolchain.postgres,
                &pg_args,
                &roots.pg_tmp,
                &pg_env,
                StdioTarget::LogFile(&log_file),
                None,
                None,
            ) {
                Ok(p) => p,
                Err(e) => {
                    pg_spawn_report = pg_job.drain_immediately(Duration::from_secs(3));
                    return Err(e.context("could not start disposable postgres"));
                }
            };
            drop(log_file);
            Ok((pg_job, postmaster, port))
        })();
        let (pg_job, postmaster, port) = match spawn_pg {
            Ok(v) => v,
            Err(error) => {
                zeroize_bytes(&mut admin_pw);
                zeroize_string(&mut admin_pw_hex);
                zeroize_bytes(&mut fixture_pw);
                zeroize_bytes(&mut marker);
                let mut stop_report = PgStopReport::not_started();
                if let Some(ref e) = pg_spawn_report.error {
                    stop_report.errors.push(e.clone());
                }
                stop_report.job_report = pg_spawn_report;
                return Err(PgStartError { stop_report, error });
            }
        };

        let mut cluster = Self {
            pg_job,
            postmaster: Some(postmaster),
            port,
            pg_data_dos,
            pg_tmp_dos,
        };

        let bootstrap_res = cluster
            .bootstrap_same_connection(roots, &admin_pw_hex, &fixture_pw, &marker, setup_deadline)
            .await;

        zeroize_bytes(&mut admin_pw);
        zeroize_string(&mut admin_pw_hex);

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
            Err(error) => {
                zeroize_bytes(&mut fixture_pw);
                zeroize_bytes(&mut marker);
                let stop_report = cluster
                    .stop_and_verify(
                        toolchain,
                        roots,
                        Instant::now() + Duration::from_secs(20),
                        evidence,
                    )
                    .await;
                Err(PgStartError { stop_report, error })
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
                    .await
                    .context("maintenance pristine query timed out")?
                    .map_err(|e| pg_err("maintenance pristine query failed", e))?
                    .try_get(0)
                    .map_err(|e| pg_err("maintenance pristine col", e))?;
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
            zeroize_string(&mut fixture_pw_hex);
            zeroize_string(&mut create_role_sql);
            role_res
                .context("CREATE ROLE timed out")?
                .map_err(|e| pg_err("CREATE ROLE failed", e))?;

            let create_db_sql = format!(
                "CREATE DATABASE {FIXTURE_DB} OWNER {ADMIN_ROLE} TEMPLATE template0 ENCODING 'UTF8' LC_COLLATE 'C' LC_CTYPE 'C'"
            );
            tokio::time::timeout(Duration::from_secs(30), c1.batch_execute(&create_db_sql))
                .await
                .context("CREATE DATABASE timed out")?
                .map_err(|e| pg_err("CREATE DATABASE failed", e))?;

            let oid: i64 = tokio::time::timeout(
                PROBE_TIMEOUT,
                c1.query_one(
                    "SELECT oid::bigint FROM pg_database WHERE datname = $1",
                    &[&FIXTURE_DB],
                ),
            )
            .await
            .context("database OID query timed out")?
            .map_err(|e| pg_err("database OID query failed", e))?
            .try_get(0)
            .map_err(|e| pg_err("database OID col", e))?;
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
                    .await
                    .context("target DB pristine query timed out")?
                    .map_err(|e| pg_err("target DB pristine query failed", e))?
                    .try_get(0)
                    .map_err(|e| pg_err("target DB pristine col", e))?;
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
            tokio::time::timeout(PROBE_TIMEOUT, c2.batch_execute(&setup_sql))
                .await
                .context("fixture_guard setup DDL timed out")?
                .map_err(|e| pg_err("fixture_guard setup DDL failed", e))?;
            tokio::time::timeout(
                PROBE_TIMEOUT,
                c2.execute(
                    "INSERT INTO fixture_guard.run_identity (nonce) VALUES ($1)",
                    &[&marker.as_slice()],
                ),
            )
            .await
            .context("run_identity marker insert timed out")?
            .map_err(|e| pg_err("run_identity marker insert failed", e))?;
            let count: i64 = tokio::time::timeout(
                PROBE_TIMEOUT,
                c2.query_one("SELECT count(*) FROM fixture_guard.run_identity", &[]),
            )
            .await
            .context("run_identity count query timed out")?
            .map_err(|e| pg_err("run_identity count query failed", e))?
            .try_get(0)
            .map_err(|e| pg_err("run_identity count col", e))?;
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
        toolchain: &VerifiedPgToolchain,
        roots: &ExclusiveRunRoots,
        deadline: Instant,
        evidence: &mut Vec<DrainEvidence>,
    ) -> PgStopReport {
        let mut errors = Vec::new();
        let mut pg_ctl_job_report = JobDrainReport::not_started();

        // 1. Attempt graceful fast shutdown via pinned `pg_ctl` inside its own
        // isolated Job so `pg_ctl` timeout/drain never blocks or tangles `pg_job`.
        if roots.pg_data.verify_live().is_ok() && toolchain.verify_live_for_launch().is_ok() {
            if let Ok(env) = build_pg_env(&self.pg_tmp_dos, host_env_utf8) {
                match JobContainment::new(JOB_LIMITS_PG_CTL) {
                    Ok(pg_ctl_job) => {
                        let stop_args: Vec<OsString> = vec![
                            OsString::from("-D"),
                            self.pg_data_dos.as_os_str().to_os_string(),
                            OsString::from("stop"),
                            OsString::from("-m"),
                            OsString::from("fast"),
                            OsString::from("-w"),
                            OsString::from("-t"),
                            OsString::from("12"),
                        ];
                        match spawn_in_job(
                            &pg_ctl_job,
                            &toolchain.pg_ctl,
                            &stop_args,
                            &roots.pg_tmp,
                            &env,
                            StdioTarget::Capture,
                            None,
                            None,
                        ) {
                            Ok(mut proc) => {
                                let wait_limit =
                                    deadline.min(Instant::now() + Duration::from_secs(14));
                                let waited = proc.wait_until(wait_limit);
                                // Drain pg_ctl_job FIRST, then bounded output collect.
                                pg_ctl_job_report = pg_ctl_job.drain_after_wait(
                                    "pg_ctl",
                                    proc.pid,
                                    &waited,
                                    wait_limit,
                                    Duration::from_secs(3),
                                    evidence,
                                );
                                if !matches!(waited, Ok(Some(0))) {
                                    errors.push(
                                        "pg_ctl stop did not confirm successful exit".to_owned(),
                                    );
                                }
                                let _ = proc.take_captured_output(Duration::from_secs(1));
                                if pg_ctl_job_report.state == JobDrainState::ForcedZero {
                                    errors.push(
                                        "pg_ctl stop required forced Job termination".to_owned(),
                                    );
                                }
                                if let Some(ref e) = pg_ctl_job_report.error {
                                    errors.push(format!("pg_ctl Job drain failed: {e}"));
                                }
                            }
                            Err(e) => errors.push(format!("could not spawn pg_ctl stop: {e}")),
                        }
                    }
                    Err(e) => errors.push(format!("could not create pg_ctl Job: {e}")),
                }
            }
        } else {
            errors.push(
                "pg/data or pinned PG toolchain verification failed before pg_ctl stop".to_owned(),
            );
        }

        // 2. Check whether postmaster exited gracefully before forcing Job drain.
        let mut graceful_exit = false;
        let mut postmaster_wait = None;
        if let Some(pm) = self.postmaster.as_ref() {
            let wait_limit = deadline.min(Instant::now() + Duration::from_secs(4));
            let waited = pm.wait_until(wait_limit);
            match &waited {
                Ok(Some(_)) => graceful_exit = true,
                Ok(None) => errors
                    .push("postmaster did not exit gracefully; forcing Job termination".to_owned()),
                Err(e) => errors.push(format!("postmaster wait error: {e}")),
            }
            postmaster_wait = Some((pm.pid, waited, wait_limit));
        } else {
            graceful_exit = true;
        }

        // 3. Drain `pg_job` and obtain honest tri-state report (CleanZero vs
        // ForcedZero vs Live vs Unknown).
        let drain_budget = deadline
            .saturating_duration_since(Instant::now())
            .clamp(Duration::from_secs(2), Duration::from_secs(10));
        let job_report = match postmaster_wait {
            Some((pid, waited, limit)) => self.pg_job.drain_after_wait(
                "postgres",
                pid,
                &waited,
                limit,
                drain_budget,
                evidence,
            ),
            None => self.pg_job.drain_immediately(drain_budget),
        };
        if let Some(ref e) = job_report.error {
            errors.push(format!("PostgreSQL Job teardown failed: {e}"));
        }

        if let Some(pm) = self.postmaster.take() {
            match pm.try_wait() {
                Ok(Some(_)) => {}
                Ok(None) => {
                    errors.push("postmaster handle still active after Job termination".to_owned())
                }
                Err(e) => errors.push(format!("postmaster final status error: {e}")),
            }
        }

        // 4. Verify loopback socket is no longer accepting connections.
        let addr: SocketAddr = ([127, 0, 0, 1], self.port).into();
        let port_closed = TcpStream::connect_timeout(&addr, Duration::from_millis(200)).is_err();
        if !port_closed {
            errors.push(format!(
                "loopback port {} still accepts connections after PostgreSQL shutdown",
                self.port
            ));
        }

        PgStopReport {
            job_report,
            pg_ctl_job_report,
            port_closed,
            graceful_exit,
            errors,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn admin_ddl_gate_refuses_every_mismatch_with_zero_ddl_calls() {
        let expected_dir = PathBuf::from(r"\\?\S:\orgtree\build\fix\run-1\pg\data");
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
            |o| o.data_directory = PathBuf::from(r"\\?\S:\wrong\data"),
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
            Err(anyhow!("drifted handle")),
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
    fn stop_report_allows_cleanup_after_forced_zero_when_port_closed_but_blocks_live_or_unknown() {
        let forced_ok = PgStopReport {
            job_report: JobDrainReport {
                state: JobDrainState::ForcedZero,
                active_processes: Some(0),
                error: None,
            },
            pg_ctl_job_report: JobDrainReport {
                state: JobDrainState::CleanZero,
                active_processes: Some(0),
                error: None,
            },
            port_closed: true,
            graceful_exit: false,
            errors: vec!["postmaster forced".into()],
        };
        assert!(forced_ok.is_safe_to_clean());

        let port_open = PgStopReport {
            port_closed: false,
            ..forced_ok.clone()
        };
        assert!(!port_open.is_safe_to_clean());

        let live_job = PgStopReport {
            job_report: JobDrainReport {
                state: JobDrainState::Live,
                active_processes: Some(1),
                error: Some("active".into()),
            },
            ..forced_ok.clone()
        };
        assert!(!live_job.is_safe_to_clean());

        let unknown_ctl = PgStopReport {
            pg_ctl_job_report: JobDrainReport {
                state: JobDrainState::Unknown,
                active_processes: None,
                error: Some("query failed".into()),
            },
            ..forced_ok
        };
        assert!(!unknown_ctl.is_safe_to_clean());
    }

    #[test]
    fn pg_err_redacts_secrets_at_source() {
        let pw = "cc".repeat(32);
        let err = pg_err(
            "CREATE ROLE failed",
            format!("syntax error near PASSWORD '{pw}' postgres://u:{pw}@127.0.0.1:41234/db"),
        );
        let msg = err.to_string();
        assert!(!msg.contains(&pw));
        assert!(!msg.contains("postgres://"));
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
