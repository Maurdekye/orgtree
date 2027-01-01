//! The bundled PostgreSQL cluster: start it as our own child, create it on a
//! fresh data root, stop it cleanly, and hand out a connection pool.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Context, Result};
use deadpool_postgres::{Manager, ManagerConfig, Pool, RecyclingMethod};
use serde_json::json;
use tokio::process::Command;
use tokio_postgres::NoTls;

use crate::config::Config;
use crate::winproc;

pub const ENGINE_DB: &str = "orgtree_engine";
pub const ADMIN_ROLE: &str = "orgtree_admin";

/// The postmaster: on Windows a native child started without administrator
/// rights (`spawn_postmaster`), elsewhere a tokio child. Both answer `id`,
/// `try_wait`, `start_kill` and `wait`.
#[cfg(windows)]
type PgChild = winproc::RestrictedChild;
#[cfg(not(windows))]
type PgChild = tokio::process::Child;

/// How long a fast shutdown may take before the cluster is killed. A killed
/// cluster's next start fsyncs its whole data folder before it replays WAL
/// (minutes on a busy disk), so a caller that allows a long stop (the
/// installer's 45 s) gets one; the desktop and the background host kill the
/// engine sooner (docs/AGENTS.md).
const STOP_WAIT: Duration = Duration::from_secs(120);

pub struct Cluster {
    pub data_dir: PathBuf,
    pub cluster_dir: PathBuf,
    pub bin: PathBuf,
    pub port: u16,
    pub password: String,
    child: Option<PgChild>,
    _reaper_guard: Option<crate::reaper::OwnedPid>,
}

#[logged]
impl Cluster {
    fn tool(&self, name: &str) -> PathBuf {
        self.bin.join(crate::util::exe_name(name))
    }

    #[nolog]
    pub fn connect_config(&self, db: &str) -> tokio_postgres::Config {
        let mut c = tokio_postgres::Config::new();
        c.host("127.0.0.1")
            .port(self.port)
            .user(ADMIN_ROLE)
            .password(self.password.clone())
            .dbname(db)
            .application_name("orgtree-engine")
            .connect_timeout(Duration::from_secs(10))
            .keepalives(true);
        c
    }

    /// Locate (or, on a fresh root that allows it, create) the cluster and
    /// start postgres.exe as a child of this process.
    pub async fn start(cfg: &Config, progress: &dyn Fn(&str)) -> Result<Cluster> {
        Self::start_observed(cfg, progress, &tokio_util::sync::CancellationToken::new()).await
    }

    pub async fn start_observed(cfg: &Config, progress: &dyn Fn(&str), cancelled: &tokio_util::sync::CancellationToken) -> Result<Cluster> {
        let bin = cfg
            .pg_bin
            .clone()
            .ok_or_else(|| anyhow!("PostgreSQL binaries not found (set ORGTREE_P03_PG_BIN)"))?;
        if !bin.join(crate::util::exe_name("postgres")).is_file() {
            bail!("{} not found in {}", crate::util::exe_name("postgres"), bin.display());
        }
        let cluster_dir = cfg.data_root.join("pg").join("cluster");
        let data_dir = cluster_dir.join("data");
        let creds_file = cluster_dir.join("secrets").join("credentials.json");
        if !data_dir.join("PG_VERSION").is_file() {
            if !cfg.pg_bootstrap && std::env::var("ORGTREE_ENGINE_ALLOW_INITDB").as_deref() != Ok("1") {
                bail!(
                    "no PostgreSQL cluster at {} and this launch may not create one",
                    data_dir.display()
                );
            }
            progress("database-init");
            initdb(&bin, &cluster_dir, &data_dir, &creds_file, cancelled).await?;
        }
        let password = read_password(&creds_file)?;
        let port = pick_pg_port(&cluster_dir);
        clear_stale_postmaster_pid(&data_dir)?;
        let log_dir = cluster_dir.join("log");
        std::fs::create_dir_all(&log_dir).ok();
        let log = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(log_dir.join("postgres.log"))
            .context("could not open the PostgreSQL log")?;
        let mut cmd = Command::new(bin.join(crate::util::exe_name("postgres")));
        cmd.arg("-D")
            .arg(&data_dir)
            .arg("-p")
            .arg(port.to_string())
            .args(["-c", "listen_addresses=127.0.0.1"])
            .args(["-c", "max_connections=200"])
            .args(["-c", "shared_buffers=512MB"])
            .args(["-c", "jit=off"])
            .args(["-c", "max_wal_size=2GB"])
            // a backup keeps the log it needs through a slot of its own (backup/database.rs); older
            // clusters have 256 MB in their file, less than is written during a backup
            .args(["-c", "max_slot_wal_keep_size=16GB"])
            // the dirty data a stop must flush stays small: the engine's
            // callers kill it 8-15 s after asking it to stop (docs/AGENTS.md)
            .args(["-c", "checkpoint_timeout=5min"])
            .args(["-c", "logging_collector=off"])
            .args(["-c", "log_min_duration_statement=2000"]);
        // Unix: TCP only. No socket file, so nothing clashes with a system
        // PostgreSQL's socket directory (or needs /var/run/postgresql).
        #[cfg(unix)]
        cmd.args(["-c", "unix_socket_directories="]);
        progress("database-start");
        let child = spawn_postmaster(cmd, log).context("could not start postgres")?;
        #[cfg(not(windows))]
        let reaper_guard = Some(crate::reaper::own_child(&child));
        #[cfg(windows)]
        let reaper_guard = None;
        let mut cluster = Cluster { data_dir, cluster_dir, bin, port, password, child: Some(child), _reaper_guard: reaper_guard };
        let ready = tokio::select! {
            biased;
            _ = cancelled.cancelled() => Err(anyhow!("core process exited during database startup")),
            result = cluster.wait_ready(progress) => result,
        };
        if let Err(error) = ready {
            cluster.stop().await;
            return Err(error);
        }
        cluster.write_attach();
        Ok(cluster)
    }

    async fn wait_ready(&mut self, progress: &dyn Fn(&str)) -> Result<()> {
        let started = Instant::now();
        let mut last_progress = Instant::now();
        loop {
            match self.connect_config("postgres").connect(NoTls).await {
                Ok((client, conn)) => {
                    let task = tokio::spawn(conn);
                    let ok = client.simple_query("SELECT 1").await.is_ok();
                    drop(client);
                    task.abort();
                    if ok {
                        return Ok(());
                    }
                }
                Err(e) => {
                    let msg = e.to_string();
                    // "the database system is starting up" / recovery: keep waiting
                    if started.elapsed() > Duration::from_secs(3600) {
                        bail!("PostgreSQL did not become ready: {msg}");
                    }
                }
            }
            if let Some(child) = self.child.as_mut() {
                if let Ok(Some(status)) = child.try_wait() {
                    bail!("{}", startup_exit_message(cfg!(windows), &status, status.code(), &self.cluster_dir.join("log").join("postgres.log")));
                }
            }
            if last_progress.elapsed() > Duration::from_secs(10) {
                progress("database-recovery");
                last_progress = Instant::now();
            }
            tokio::time::sleep(Duration::from_millis(150)).await;
        }
    }

    fn write_attach(&self) {
        let pid = self.child.as_ref().and_then(|c| c.id()).unwrap_or(0);
        let doc = json!({
            "schema": "orgtree.engine-pg/v1",
            "host": "127.0.0.1",
            "port": self.port,
            "postmaster_pid": pid,
            "admin_role": ADMIN_ROLE,
            "pgpass_file": self.cluster_dir.join("secrets").join("pgpass.conf"),
            "started_by": "orgtree-engine",
            "started_at_unix": chrono::Utc::now().timestamp(),
        });
        let _ = std::fs::write(
            self.cluster_dir.join("pg-attach.json"),
            serde_json::to_vec_pretty(&doc).unwrap_or_default(),
        );
    }

    /// Fast shutdown: active transactions roll back, the cluster checkpoints;
    /// killed only after STOP_WAIT. (A CHECKPOINT before it was measured to
    /// cost a second checkpoint's fixed time on a busy disk and to save
    /// nothing: the engine reaches this stop within half a second.)
    pub async fn stop(&mut self) {
        let started = Instant::now();
        let mut cmd = Command::new(self.tool("pg_ctl"));
        cmd.arg("-D").arg(&self.data_dir).args(["stop", "-m", "fast", "-w", "-t"]).arg(STOP_WAIT.as_secs().to_string());
        cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        winproc::no_window(&mut cmd);
        let stopped = match cmd.status().await {
            Ok(s) => s.success(),
            Err(_) => false,
        };
        let ms = started.elapsed().as_millis() as u64;
        if stopped {
            tracing::info!(ms, "database stopped");
        } else {
            tracing::warn!(ms, "database did not stop in time; killing it (its next start fsyncs the data folder)");
        }
        if let Some(mut child) = self.child.take() {
            if !stopped {
                let _ = child.start_kill();
            }
            let _ = tokio::time::timeout(Duration::from_secs(10), child.wait()).await;
        }
        self._reaper_guard = None;
    }

    pub async fn ensure_database(&self, db: &str) -> Result<()> {
        let (client, conn) = self.connect_config("postgres").connect(NoTls).await?;
        let task = tokio::spawn(conn);
        let exists = client
            .query_opt("SELECT 1 FROM pg_database WHERE datname = $1", &[&db])
            .await?
            .is_some();
        if !exists {
            client
                .batch_execute(&format!(
                    "CREATE DATABASE {db} TEMPLATE template0 ENCODING 'UTF8' LC_COLLATE 'C' LC_CTYPE 'C'"
                ))
                .await
                .context("could not create the engine database")?;
        }
        drop(client);
        task.abort();
        Ok(())
    }

    pub fn pool(&self, db: &str, max: usize) -> Result<Pool> {
        let mgr = Manager::from_config(
            self.connect_config(db),
            NoTls,
            ManagerConfig { recycling_method: RecyclingMethod::Fast },
        );
        Pool::builder(mgr)
            .max_size(max)
            .wait_timeout(Some(Duration::from_secs(30)))
            .create_timeout(Some(Duration::from_secs(10)))
            .runtime(deadpool_postgres::Runtime::Tokio1)
            .build()
            .map_err(|e| anyhow!("pool: {e}"))
    }
}

/// Start the postmaster, its stdout and stderr appending to `log`. Windows:
/// postgres.exe refuses administrator rights ("Execution of PostgreSQL by a
/// user with administrative permissions is not permitted"), so it always
/// starts with a restricted copy of the engine's token, as pg_ctl starts it.
/// An engine that runs as administrator (Run as admin, Run this session as
/// admin) keeps its rights for its agents; the database never has them.
#[cfg(windows)]
#[logged]
fn spawn_postmaster(cmd: Command, log: std::fs::File) -> std::io::Result<PgChild> {
    winproc::spawn_restricted(cmd.as_std(), &log)
}

#[cfg(not(windows))]
#[logged]
fn spawn_postmaster(mut cmd: Command, log: std::fs::File) -> std::io::Result<PgChild> {
    let log2 = log.try_clone()?;
    cmd.stdin(Stdio::null()).stdout(Stdio::from(log)).stderr(Stdio::from(log2)).kill_on_drop(false);
    // start() runs inside run(), the future main() drives with block_on on
    // the main thread, so the death signal is tied to the process.
    winproc::die_with_engine(&mut cmd);
    cmd.spawn()
}

fn read_password(creds: &Path) -> Result<String> {
    let raw = std::fs::read_to_string(creds)
        .with_context(|| format!("could not read {}", creds.display()))?;
    let v: serde_json::Value = serde_json::from_str(&raw).context("credentials.json is not JSON")?;
    v.get(ADMIN_ROLE)
        .and_then(|p| p.as_str())
        .map(str::to_string)
        .ok_or_else(|| anyhow!("credentials.json has no {ADMIN_ROLE} entry"))
}

#[logged]
fn pick_pg_port(cluster_dir: &Path) -> u16 {
    let preferred = std::fs::read_to_string(cluster_dir.join("pg-attach.json"))
        .ok()
        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
        .and_then(|v| v.get("port").and_then(|p| p.as_u64()))
        .map(|p| p as u16);
    let free = |p: u16| std::net::TcpListener::bind(("127.0.0.1", p)).is_ok();
    if let Some(p) = preferred {
        if p >= 1024 && free(p) {
            return p;
        }
    }
    // let the OS choose
    std::net::TcpListener::bind(("127.0.0.1", 0))
        .and_then(|l| l.local_addr())
        .map(|a| a.port())
        .unwrap_or(55433)
}

/// Does no running PostgreSQL own this folder?
#[logged]
pub fn stopped(data_dir: &Path) -> bool {
    let pid = std::fs::read_to_string(data_dir.join("postmaster.pid")).ok().and_then(|t| t.lines().next()?.trim().parse::<u32>().ok()).unwrap_or(0);
    pid == 0 || !winproc::process_alive(pid) || !is_postgres(pid)
}

#[logged]
fn clear_stale_postmaster_pid(data_dir: &Path) -> Result<()> {
    let pidfile = data_dir.join("postmaster.pid");
    let Ok(text) = std::fs::read_to_string(&pidfile) else { return Ok(()) };
    let pid: u32 = text.lines().next().and_then(|l| l.trim().parse().ok()).unwrap_or(0);
    if pid != 0 && winproc::process_alive(pid) && is_postgres(pid) {
        bail!("another PostgreSQL (pid {pid}) is already running on this cluster");
    }
    std::fs::remove_file(&pidfile).ok();
    Ok(())
}

#[cfg(windows)]
#[logged]
fn is_postgres(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return false;
        }
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut len);
        CloseHandle(h);
        ok != 0 && String::from_utf16_lossy(&buf[..len as usize]).to_lowercase().ends_with("postgres.exe")
    }
}

/// Linux: the process name in /proc (`comm`) is `postgres` for the postmaster.
#[cfg(target_os = "linux")]
#[logged]
fn is_postgres(pid: u32) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/comm")).map(|c| c.trim() == "postgres").unwrap_or(false)
}

/// macOS: the executable path the kernel reports for the pid ends in `/postgres`.
#[cfg(target_os = "macos")]
#[logged]
fn is_postgres(pid: u32) -> bool {
    let Ok(pid) = libc::c_int::try_from(pid) else { return false };
    let mut buf = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    let n = unsafe { libc::proc_pidpath(pid, buf.as_mut_ptr().cast(), buf.len() as u32) };
    n > 0 && buf[..n as usize].ends_with(b"/postgres")
}

#[cfg(all(not(windows), not(target_os = "linux"), not(target_os = "macos")))]
#[logged]
fn is_postgres(_pid: u32) -> bool {
    true
}

/// Windows ends a program that cannot load a DLL it needs (not found, entry point not found, failed to
/// initialize, bad image), or that crashes inside one, with one of these statuses. The bundled PostgreSQL ships
/// no Microsoft Visual C++ runtime of its own, so on a PC where that runtime is missing or too old its programs
/// end this way before they can say anything (user 2026-11-12). Setup checks the runtime
/// (tools/vc-runtime.ps1), but a silent update only reports it, and the runtime can be removed later. The text
/// follows the error's own words; "" for every other exit.
#[nolog]
fn startup_exit_message(windows: bool, status: &impl std::fmt::Display, code: Option<i32>, log: &Path) -> String {
    if windows {
        format!("postgres.exe exited during startup ({status}); see {}.{}", log.display(), vc_runtime_hint(code))
    } else {
        format!("postgres exited during startup ({status}); see {}.", log.display())
    }
}

pub(crate) fn vc_runtime_hint(code: Option<i32>) -> &'static str {
    match code.map(|c| c as u32) {
        Some(0xC000_0135 | 0xC000_0139 | 0xC000_0142 | 0xC000_007B | 0xC000_0005) => {
            " A likely cause is a missing or outdated Microsoft Visual C++ runtime on this PC: install the latest from https://aka.ms/vs/17/release/vc_redist.x64.exe, then start Orgtree again."
        }
        _ => "",
    }
}

#[logged]
async fn initdb(bin: &Path, cluster_dir: &Path, data_dir: &Path, creds_file: &Path, cancelled: &tokio_util::sync::CancellationToken) -> Result<()> {
    use rand::RngCore;
    let secrets = cluster_dir.join("secrets");
    std::fs::create_dir_all(&secrets)?;
    // Unix: the secrets folder is owner-only (0700), so the password files in
    // it are unreadable to other local users whatever their own mode.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&secrets, std::fs::Permissions::from_mode(0o700))?;
    }
    let mut raw = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut raw);
    let admin_pw = hex::encode(raw);
    rand::thread_rng().fill_bytes(&mut raw);
    let runtime_pw = hex::encode(raw);
    let pwfile = secrets.join(".initdb-pw.tmp");
    std::fs::write(&pwfile, &admin_pw)?;
    let mut cmd = initdb_command(bin, data_dir, &pwfile);
    let out = tokio::select! {
        biased;
        _ = cancelled.cancelled() => Err(anyhow!("core process exited during database initialization")),
        result = cmd.output() => result.context("could not run initdb"),
    };
    std::fs::remove_file(&pwfile).ok();
    let out = out?;
    if !out.status.success() {
        bail!("initdb failed ({}): {}{}", out.status, String::from_utf8_lossy(&out.stderr).trim_end(), vc_runtime_hint(out.status.code()));
    }
    let creds = json!({ ADMIN_ROLE: admin_pw, "orgtree_runtime": runtime_pw });
    std::fs::write(creds_file, serde_json::to_vec_pretty(&creds)?)?;
    std::fs::write(
        secrets.join("pgpass.conf"),
        format!("127.0.0.1:*:*:{ADMIN_ROLE}:{admin_pw}\n127.0.0.1:*:*:orgtree_runtime:{runtime_pw}\n"),
    )?;
    Ok(())
}

/// initdb drops administrator rights itself on Windows: it starts itself
/// again with a restricted token, which its bootstrap postgres inherits,
/// unless PG_RESTRICT_EXEC=1 says it already did. An inherited marker would
/// let an elevated engine's bootstrap postgres refuse to run.
#[logged]
fn initdb_command(bin: &Path, data_dir: &Path, pwfile: &Path) -> Command {
    let mut cmd = Command::new(bin.join(crate::util::exe_name("initdb")));
    cmd.arg("-D")
        .arg(data_dir)
        .arg("-U")
        .arg(ADMIN_ROLE)
        .arg(format!("--pwfile={}", pwfile.display()))
        .args(["-A", "scram-sha-256", "-E", "UTF8", "--locale=C", "--no-instructions"])
        .env_remove("PG_RESTRICT_EXEC")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    winproc::no_window(&mut cmd);
    cmd
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initdb_never_inherits_the_restricted_marker() {
        let cmd = initdb_command(Path::new("bin"), Path::new("data"), Path::new("pw"));
        let removed = cmd.as_std().get_envs().any(|(k, v)| k == "PG_RESTRICT_EXEC" && v.is_none());
        assert!(removed, "initdb may inherit PG_RESTRICT_EXEC and then skip dropping administrator rights");
    }
}

#[cfg(all(test, windows))]
mod rights_tests;

#[cfg(test)]
mod vc_runtime_hint_tests {
    use super::vc_runtime_hint;

    // user 2026-11-12: on a PC with an outdated Visual C++ runtime the bundled PostgreSQL "failed to initialize
    // every time it tried to start up"; the database-start error names the runtime as a likely cause
    #[test]
    fn a_start_that_windows_ended_for_a_missing_or_broken_dll_names_the_visual_cpp_runtime() {
        // DLL not found, entry point not found, DLL initialization failed, bad image, access violation
        for status in [0xC000_0135u32, 0xC000_0139, 0xC000_0142, 0xC000_007B, 0xC000_0005] {
            let hint = vc_runtime_hint(Some(status as i32));
            assert!(hint.contains("Microsoft Visual C++ runtime"), "{status:#x}: {hint}");
            assert!(hint.contains("https://aka.ms/vs/17/release/vc_redist.x64.exe"), "{status:#x}: {hint}");
            assert!(hint.contains("likely cause"), "a likely cause, not a certainty: {hint}");
            assert!(hint.starts_with(' '), "it follows the error's own words: {hint:?}");
        }
    }

    #[test]
    fn an_ordinary_failure_keeps_its_own_words() {
        // initdb and postgres report their own errors with small exit codes; a signal or a clean exit says nothing
        for code in [Some(0), Some(1), Some(2), Some(3), Some(-1), None] {
            assert_eq!(vc_runtime_hint(code), "", "{code:?}");
        }
        // control-C and a stack overflow are not about a DLL
        assert_eq!(vc_runtime_hint(Some(0xC000_013Au32 as i32)), "");
        assert_eq!(vc_runtime_hint(Some(0xC000_00FDu32 as i32)), "");
    }

    #[test]
    fn startup_exit_message_keeps_windows_exact_and_omits_exe_off_windows() {
        let log = std::path::Path::new("/tmp/cluster/log/postgres.log");
        assert_eq!(
            super::startup_exit_message(true, &"exit code: 1", Some(1), log),
            format!("postgres.exe exited during startup (exit code: 1); see {}.", log.display())
        );
        let with_vc = super::startup_exit_message(true, &"exit code: 0xc0000135", Some(0xC000_0135u32 as i32), log);
        assert!(with_vc.starts_with(&format!("postgres.exe exited during startup (exit code: 0xc0000135); see {}.", log.display())));
        assert!(with_vc.contains("Microsoft Visual C++ runtime"));
        let non_win = super::startup_exit_message(false, &"exit status: 1", Some(0xC000_0135u32 as i32), log);
        assert_eq!(non_win, format!("postgres exited during startup (exit status: 1); see {}.", log.display()));
        assert!(!non_win.contains(".exe") && !non_win.contains("Visual C++"));
    }
}
