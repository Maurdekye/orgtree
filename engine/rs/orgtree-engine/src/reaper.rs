//! Linux PID 1 / subreaper orphan-zombie reaper (defence in depth).
//!
//! When `orgtree-engine` runs as PID 1 (e.g. a container without `tini` or
//! `init: true`) or as a Linux child subreaper (`PR_SET_CHILD_SUBREAPER`),
//! orphaned grandchildren are reparented to this process. Without reaping,
//! they remain `<defunct>` until the container hits its PID limit.
//!
//! Safety against racing the engine's own `wait()` / `try_wait()` calls:
//! 1. Never call `waitpid(-1, WNOHANG)`. Discover zombie children via `/proc`
//!    and reap each confirmed orphan individually (using `pidfd_open` +
//!    `waitid(P_PIDFD, ...)` when supported, falling back to targeted
//!    `waitpid(pid, WNOHANG)`).
//! 2. `OwnedPid` guards registered by `winproc::ChildJob`, `pg::Cluster`,
//!    `mailhub`, and `phone` protect long-lived / pipe-draining children by
//!    `(pid, starttime)` so the reaper never touches them even if they sit as
//!    zombies for minutes while output drains.
//! 3. Unowned zombies (including short-lived `.output()`/`.status()` calls and
//!    the microsecond window between `spawn()` and `OwnedPid` registration)
//!    must remain in state `'Z'` with the same `(pid, starttime)` across a
//!    settle grace (2 s in production) before being reaped.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

#[cfg(target_os = "linux")]
use std::collections::HashSet;
#[cfg(target_os = "linux")]
use std::sync::atomic::{AtomicU64, Ordering};
#[cfg(target_os = "linux")]
use std::sync::Arc;
#[cfg(target_os = "linux")]
use std::time::{Duration, Instant};
#[cfg(target_os = "linux")]
use tokio_util::sync::CancellationToken;

#[cfg(target_os = "linux")]
const DEFAULT_SETTLE_GRACE: Duration = Duration::from_secs(2);
#[cfg(target_os = "linux")]
const SWEEP_INTERVAL: Duration = Duration::from_secs(10);
#[cfg(target_os = "linux")]
const LOG_SUMMARY_INTERVAL: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ProcStat {
    pub state: char,
    pub ppid: i32,
    pub starttime: u64,
}

/// Parse `/proc/<pid>/stat` safely even when `<comm>` contains spaces or `)`.
///
/// Format: `<pid> (<comm>) <state> <ppid> ... <starttime (field 22)>`.
/// After the LAST `')'`, whitespace-separated fields start at field 3 (`state`):
/// index 0 = state (field 3), index 1 = ppid (field 4), index 19 = starttime (field 22).
#[nolog]
pub(crate) fn parse_proc_stat(raw: &str) -> Option<ProcStat> {
    let end = raw.rfind(')')?;
    let mut fields = raw.get(end + 1..)?.split_ascii_whitespace();
    let state = fields.next()?.chars().next()?;
    let ppid = fields.next()?.parse::<i32>().ok()?;
    // After consuming indices 0 and 1, index 19 is 17 items further ahead.
    let starttime = fields.nth(17)?.parse::<u64>().ok()?;
    Some(ProcStat { state, ppid, starttime })
}

#[cfg(target_os = "linux")]
#[nolog]
fn read_proc_stat(pid: i32) -> Option<ProcStat> {
    let raw = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    parse_proc_stat(&raw)
}

#[nolog]
fn owned_registry() -> &'static Mutex<HashMap<i32, Vec<Option<u64>>>> {
    static OWNED: OnceLock<Mutex<HashMap<i32, Vec<Option<u64>>>>> = OnceLock::new();
    OWNED.get_or_init(|| Mutex::new(HashMap::new()))
}

/// RAII guard protecting a child `(pid, starttime)` from the engine's orphan
/// reaper while an engine owner still plans to wait on it.
#[derive(Debug)]
pub struct OwnedPid {
    entry: Option<(i32, Option<u64>)>,
}

impl OwnedPid {
    #[nolog]
    pub const fn noop() -> Self {
        Self { entry: None }
    }
}

impl Drop for OwnedPid {
    fn drop(&mut self) {
        let Some((pid, starttime)) = self.entry.take() else {
            return;
        };
        let mut map = owned_registry().lock().unwrap_or_else(|e| e.into_inner());
        if let Some(entries) = map.get_mut(&pid) {
            if let Some(pos) = entries.iter().position(|&t| t == starttime) {
                entries.swap_remove(pos);
            }
            if entries.is_empty() {
                map.remove(&pid);
            }
        }
    }
}

#[nolog]
pub(crate) fn register_owned(pid: i32, starttime: Option<u64>) -> OwnedPid {
    if pid <= 0 {
        return OwnedPid::noop();
    }
    let mut map = owned_registry().lock().unwrap_or_else(|e| e.into_inner());
    map.entry(pid).or_default().push(starttime);
    OwnedPid { entry: Some((pid, starttime)) }
}

/// True when an engine caller currently owns this `(pid, starttime)` instance.
/// A recorded `starttime` protects ONLY that exact process instance (never a
/// recycled PID); `None` conservatively protects `pid` until the guard drops.
#[nolog]
pub(crate) fn is_owned(pid: i32, starttime: Option<u64>) -> bool {
    let map = owned_registry().lock().unwrap_or_else(|e| e.into_inner());
    let Some(entries) = map.get(&pid) else {
        return false;
    };
    entries.iter().any(|&saved| saved.is_none() || starttime.is_none() || saved == starttime)
}

/// Guard a spawned child PID against the Linux PID 1 / subreaper orphan reaper.
/// No-op off Linux.
#[nolog]
pub fn own_pid(pid: u32) -> OwnedPid {
    #[cfg(target_os = "linux")]
    {
        let Ok(p) = i32::try_from(pid) else {
            return OwnedPid::noop();
        };
        if p <= 0 {
            return OwnedPid::noop();
        }
        let starttime = read_proc_stat(p).map(|s| s.starttime);
        register_owned(p, starttime)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = pid;
        OwnedPid::noop()
    }
}

/// Guard a `tokio::process::Child` against the Linux orphan reaper.
#[nolog]
pub fn own_child(child: &tokio::process::Child) -> OwnedPid {
    child.id().map(own_pid).unwrap_or_else(OwnedPid::noop)
}

/// Cancels the background reaper task when dropped at engine shutdown.
pub struct ReaperHandle {
    #[cfg(target_os = "linux")]
    cancel: Option<CancellationToken>,
}

impl Drop for ReaperHandle {
    fn drop(&mut self) {
        #[cfg(target_os = "linux")]
        if let Some(cancel) = self.cancel.take() {
            cancel.cancel();
        }
    }
}

#[cfg(target_os = "linux")]
#[nolog]
fn is_child_subreaper() -> bool {
    let mut flag: libc::c_int = 0;
    let rc = unsafe { libc::prctl(libc::PR_GET_CHILD_SUBREAPER, &mut flag as *mut libc::c_int, 0, 0, 0) };
    rc == 0 && flag != 0
}

/// True on Linux when this process is PID 1 or a child subreaper.
#[nolog]
pub fn should_activate() -> bool {
    #[cfg(target_os = "linux")]
    {
        std::process::id() == 1 || is_child_subreaper()
    }
    #[cfg(not(target_os = "linux"))]
    {
        false
    }
}

/// Start the orphan-zombie reaper task if (and only if) this Linux process is
/// PID 1 or a child subreaper. Dormant everywhere else.
#[logged]
pub fn start_if_needed() -> ReaperHandle {
    #[cfg(target_os = "linux")]
    {
        let is_pid1 = std::process::id() == 1;
        let subreaper = is_child_subreaper();
        if !is_pid1 && !subreaper {
            return ReaperHandle { cancel: None };
        }
        let cancel = CancellationToken::new();
        let reaped = Arc::new(AtomicU64::new(0));
        tracing::info!(
            pid = std::process::id(),
            is_pid1,
            is_subreaper = subreaper,
            settle_grace_ms = DEFAULT_SETTLE_GRACE.as_millis() as u64,
            "Linux orphan-zombie reaper active"
        );
        spawn_reaper_task(DEFAULT_SETTLE_GRACE, cancel.clone(), reaped);
        ReaperHandle { cancel: Some(cancel) }
    }
    #[cfg(not(target_os = "linux"))]
    {
        ReaperHandle {}
    }
}

#[cfg(target_os = "linux")]
#[nolog]
pub(crate) fn spawn_for_test(settle_grace: Duration, cancel: CancellationToken) -> Arc<AtomicU64> {
    let reaped = Arc::new(AtomicU64::new(0));
    spawn_reaper_task(settle_grace, cancel, reaped.clone());
    reaped
}

#[cfg(target_os = "linux")]
#[nolog]
fn spawn_reaper_task(settle_grace: Duration, cancel: CancellationToken, reaped: Arc<AtomicU64>) {
    tokio::spawn(run_loop(settle_grace, cancel, reaped));
}

/// Discover direct zombie children `(pid, starttime)` of `self_pid`.
/// Prefers `/proc/self/task/*/children` (O(children) when `CONFIG_PROC_CHILDREN`
/// is enabled) and falls back to scanning numeric `/proc` entries otherwise
/// (e.g. WSL2 kernels).
#[cfg(target_os = "linux")]
#[nolog]
fn list_zombie_children(self_pid: i32) -> Vec<(i32, u64)> {
    let mut saw_children_file = false;
    let mut candidates = HashSet::new();

    if let Ok(tasks) = std::fs::read_dir("/proc/self/task") {
        for entry in tasks.flatten() {
            let path = entry.path().join("children");
            if let Ok(text) = std::fs::read_to_string(path) {
                saw_children_file = true;
                for tok in text.split_ascii_whitespace() {
                    if let Ok(pid) = tok.parse::<i32>() {
                        if pid > 0 {
                            candidates.insert(pid);
                        }
                    }
                }
            }
        }
    }

    let mut zombies = Vec::new();
    if saw_children_file {
        for pid in candidates {
            if let Some(st) = read_proc_stat(pid) {
                if st.ppid == self_pid && st.state == 'Z' {
                    zombies.push((pid, st.starttime));
                }
            }
        }
        return zombies;
    }

    if let Ok(entries) = std::fs::read_dir("/proc") {
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(pid) = name.to_str().and_then(|s| s.parse::<i32>().ok()) else {
                continue;
            };
            if pid <= 0 || pid == self_pid {
                continue;
            }
            if let Some(st) = read_proc_stat(pid) {
                if st.ppid == self_pid && st.state == 'Z' {
                    zombies.push((pid, st.starttime));
                }
            }
        }
    }
    zombies
}

/// Reap a single confirmed, unowned zombie `(pid, expected_starttime)`.
/// Never calls `waitpid(-1, WNOHANG)`.
#[cfg(target_os = "linux")]
#[nolog]
fn reap_confirmed_zombie(self_pid: i32, pid: i32, expected_starttime: u64) -> bool {
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

    if is_owned(pid, Some(expected_starttime)) {
        return false;
    }

    // Preferred path (Linux 5.4+): pin the exact process instance with pidfd_open,
    // verify /proc/<pid>/stat while holding the pidfd, then waitid(P_PIDFD).
    let raw_fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid as libc::c_long, 0 as libc::c_uint) };
    if raw_fd >= 0 {
        // SAFETY: SYS_pidfd_open returned a fresh owned file descriptor.
        let fd = unsafe { OwnedFd::from_raw_fd(raw_fd as std::os::fd::RawFd) };
        let still_target = read_proc_stat(pid)
            .is_some_and(|s| s.ppid == self_pid && s.state == 'Z' && s.starttime == expected_starttime);
        if !still_target || is_owned(pid, Some(expected_starttime)) {
            return false;
        }
        let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
        let rc = unsafe {
            libc::waitid(
                libc::P_PIDFD,
                fd.as_raw_fd() as libc::id_t,
                &mut info as *mut libc::siginfo_t,
                libc::WEXITED | libc::WNOHANG,
            )
        };
        if rc == 0 {
            return info.si_signo != 0;
        }
        let err = std::io::Error::last_os_error().raw_os_error();
        if !matches!(err, Some(libc::EINVAL) | Some(libc::ENOSYS)) {
            return false;
        }
        drop(fd);
    } else {
        let err = std::io::Error::last_os_error().raw_os_error();
        if !matches!(
            err,
            Some(libc::ENOSYS) | Some(libc::EPERM) | Some(libc::EMFILE) | Some(libc::ENFILE)
        ) {
            return false;
        }
    }

    // Fallback (Linux < 5.4 or seccomp blocking pidfd_open): re-verify stat
    // immediately before targeted waitpid(pid, WNOHANG).
    let still_target = read_proc_stat(pid)
        .is_some_and(|s| s.ppid == self_pid && s.state == 'Z' && s.starttime == expected_starttime);
    if !still_target || is_owned(pid, Some(expected_starttime)) {
        return false;
    }
    let mut status: libc::c_int = 0;
    unsafe { libc::waitpid(pid, &mut status as *mut libc::c_int, libc::WNOHANG) == pid }
}

#[cfg(target_os = "linux")]
#[nolog]
async fn run_loop(settle_grace: Duration, cancel: CancellationToken, reaped_total: Arc<AtomicU64>) {
    let self_pid = std::process::id() as i32;
    let mut sigchld = match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::child()) {
        Ok(s) => Some(s),
        Err(e) => {
            tracing::warn!(error = %e, "orphan reaper could not subscribe to SIGCHLD; using periodic sweeps only");
            None
        }
    };
    let mut seen: HashMap<(i32, u64), Instant> = HashMap::new();
    let mut last_summary = Instant::now();
    let mut reaped_since_summary: u64 = 0;

    loop {
        if cancel.is_cancelled() {
            break;
        }
        let now = Instant::now();
        let current: HashSet<(i32, u64)> = list_zombie_children(self_pid)
            .into_iter()
            .filter(|&(pid, st)| !is_owned(pid, Some(st)))
            .collect();
        seen.retain(|k, _| current.contains(k));

        let mut reaped_now: u64 = 0;
        for &(pid, st) in &current {
            let first_seen = *seen.entry((pid, st)).or_insert(now);
            if now.saturating_duration_since(first_seen) >= settle_grace {
                if reap_confirmed_zombie(self_pid, pid, st) {
                    reaped_now += 1;
                    seen.remove(&(pid, st));
                } else {
                    // Back off by another settle_grace (e.g. ptrace-held or
                    // transient race) so `next_wait` never busy-spins at 10 ms.
                    seen.insert((pid, st), now);
                }
            }
        }

        if reaped_now > 0 {
            let total = reaped_total.fetch_add(reaped_now, Ordering::Relaxed) + reaped_now;
            reaped_since_summary += reaped_now;
            tracing::debug!(reaped = reaped_now, total, "reaped orphaned child zombies");
            if last_summary.elapsed() >= LOG_SUMMARY_INTERVAL || total == reaped_now {
                tracing::info!(reaped = reaped_since_summary, total, "reaped orphaned child zombies");
                reaped_since_summary = 0;
                last_summary = Instant::now();
            }
        }

        let next_wait = seen
            .values()
            .map(|&first| {
                let due = first + settle_grace;
                due.saturating_duration_since(Instant::now()).max(Duration::from_millis(10))
            })
            .min()
            .unwrap_or(SWEEP_INTERVAL)
            .min(SWEEP_INTERVAL);

        let sleep = tokio::time::sleep(next_wait);
        tokio::pin!(sleep);
        tokio::select! {
            biased;
            _ = cancel.cancelled() => break,
            _ = async {
                if let Some(s) = sigchld.as_mut() {
                    if s.recv().await.is_none() {
                        sigchld = None;
                        std::future::pending::<()>().await;
                    }
                } else {
                    std::future::pending::<()>().await;
                }
            } => {}
            _ = &mut sleep => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_proc_stat_handles_spaces_and_parens_in_comm() {
        // Real WSL2 /proc/self/stat sample shape with nasty comm containing spaces and parens.
        let sample = "394 (git (work) ) helper) Z 1 302 302 34816 302 4194304 125 0 0 0 0 0 0 0 20 0 1 0 13257980 3350528 416";
        let st = parse_proc_stat(sample).expect("parse /proc/<pid>/stat");
        assert_eq!(st.state, 'Z');
        assert_eq!(st.ppid, 1);
        assert_eq!(st.starttime, 13257980);
    }

    #[test]
    fn owned_pid_registry_tracks_refcounts_and_starttime() {
        let pid = 1_999_991;
        let t1 = 42_000u64;
        assert!(!is_owned(pid, Some(t1)));
        let g1 = register_owned(pid, Some(t1));
        assert!(is_owned(pid, Some(t1)));
        assert!(!is_owned(pid, Some(t1 + 1)), "reused pid with new starttime must not match");
        let g2 = register_owned(pid, Some(t1));
        drop(g1);
        assert!(is_owned(pid, Some(t1)), "second guard must still protect pid");
        drop(g2);
        assert!(!is_owned(pid, Some(t1)), "dropping final guard must clear ownership");
    }

    #[cfg(target_os = "linux")]
    mod linux_subreaper_tests {
        use super::*;
        use std::sync::atomic::Ordering;
        use std::sync::OnceLock;

        fn lock() -> &'static tokio::sync::Mutex<()> {
            static LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
            LOCK.get_or_init(|| tokio::sync::Mutex::new(()))
        }

        struct SubreaperGuard {
            prev: libc::c_int,
        }

        impl SubreaperGuard {
            fn enable() -> Self {
                let mut prev: libc::c_int = 0;
                let rc = unsafe { libc::prctl(libc::PR_GET_CHILD_SUBREAPER, &mut prev as *mut libc::c_int, 0, 0, 0) };
                assert_eq!(rc, 0, "PR_GET_CHILD_SUBREAPER failed");
                let rc = unsafe { libc::prctl(libc::PR_SET_CHILD_SUBREAPER, 1 as libc::c_ulong, 0, 0, 0) };
                assert_eq!(rc, 0, "PR_SET_CHILD_SUBREAPER(1) failed");
                Self { prev }
            }
        }

        impl Drop for SubreaperGuard {
            fn drop(&mut self) {
                unsafe {
                    libc::prctl(libc::PR_SET_CHILD_SUBREAPER, self.prev as libc::c_ulong, 0, 0, 0);
                }
            }
        }

        struct RawProcStat {
            comm: String,
            state: char,
            ppid: libc::pid_t,
            starttime: u64,
        }

        /// Test-local `/proc/<pid>/stat` parser independent of production `parse_proc_stat`,
        /// so `OrphanCleanup` identity pinning works identically in the RED commit too.
        fn parse_stat_raw(raw: &str) -> Option<RawProcStat> {
            let start = raw.find('(')?;
            let end = raw.rfind(')')?;
            if end <= start {
                return None;
            }
            let comm = raw[start + 1..end].to_string();
            let mut fields = raw.get(end + 1..)?.split_ascii_whitespace();
            let state = fields.next()?.chars().next()?;
            let ppid = fields.next()?.parse::<libc::pid_t>().ok()?;
            let starttime = fields.nth(17)?.parse::<u64>().ok()?;
            Some(RawProcStat { comm, state, ppid, starttime })
        }

        fn read_stat_raw(pid: libc::pid_t) -> Option<RawProcStat> {
            let raw = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
            parse_stat_raw(&raw)
        }

        /// Instance-pinned cleanup guard so a failing red test never leaves a stray zombie,
        /// while NEVER signalling a recycled or already-reaped PID.
        ///
        /// Pinned by `(pid, ppid == self_pid, expected_starttime)` plus a Linux `pidfd`
        /// (`SYS_pidfd_open` / `SYS_pidfd_send_signal` / `waitid(P_PIDFD)`), with no raw
        /// `libc::kill` fallback and explicit `disarm()` once reaping is confirmed.
        struct OrphanCleanup {
            pid: libc::pid_t,
            self_pid: libc::pid_t,
            expected_starttime: u64,
            pidfd: Option<std::os::fd::OwnedFd>,
            disarmed: bool,
        }

        impl OrphanCleanup {
            fn pin(pid: libc::pid_t, expected_starttime: u64) -> Self {
                use std::os::fd::{FromRawFd, OwnedFd};

                let self_pid = std::process::id() as libc::pid_t;
                let mut pidfd = None;
                let raw_fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid as libc::c_long, 0 as libc::c_uint) };
                if raw_fd >= 0 {
                    // SAFETY: SYS_pidfd_open returned a fresh owned file descriptor.
                    let fd = unsafe { OwnedFd::from_raw_fd(raw_fd as std::os::fd::RawFd) };
                    let matches = read_stat_raw(pid)
                        .is_some_and(|st| st.ppid == self_pid && st.starttime == expected_starttime);
                    if matches {
                        pidfd = Some(fd);
                    }
                }
                Self { pid, self_pid, expected_starttime, pidfd, disarmed: false }
            }

            fn exists(&self) -> bool {
                read_stat_raw(self.pid)
                    .is_some_and(|st| st.ppid == self.self_pid && st.starttime == self.expected_starttime)
            }

            fn disarm(&mut self) {
                self.disarmed = true;
                self.pidfd = None;
            }
        }

        impl Drop for OrphanCleanup {
            fn drop(&mut self) {
                use std::os::fd::AsRawFd;

                if self.disarmed {
                    return;
                }
                let Some(st) = read_stat_raw(self.pid) else {
                    return;
                };
                if st.ppid != self.self_pid || st.starttime != self.expected_starttime {
                    return;
                }
                // Only signal if still running (not already a zombie), verified as our `sleep`
                // fixture, and strictly through the kernel-pinned pidfd (never raw `libc::kill`).
                if st.state != 'Z' {
                    let cmdline = std::fs::read(format!("/proc/{}/cmdline", self.pid)).unwrap_or_default();
                    let is_sleep_fixture = st.comm == "sleep"
                        || cmdline.starts_with(b"sleep\0")
                        || cmdline.starts_with(b"/bin/sleep\0")
                        || cmdline.starts_with(b"/usr/bin/sleep\0");
                    if is_sleep_fixture {
                        if let Some(fd) = self.pidfd.as_ref() {
                            unsafe {
                                libc::syscall(
                                    libc::SYS_pidfd_send_signal,
                                    fd.as_raw_fd() as libc::c_long,
                                    libc::SIGKILL as libc::c_long,
                                    std::ptr::null::<libc::c_void>(),
                                    0 as libc::c_uint,
                                );
                            }
                        }
                    }
                }
                // Reap ONLY this exact pinned instance (or wait out the short `sleep` under
                // `(ppid, starttime)` verification when pidfd is unavailable).
                if let Some(fd) = self.pidfd.as_ref() {
                    for _ in 0..20 {
                        let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
                        let rc = unsafe {
                            libc::waitid(
                                libc::P_PIDFD,
                                fd.as_raw_fd() as libc::id_t,
                                &mut info as *mut libc::siginfo_t,
                                libc::WEXITED | libc::WNOHANG,
                            )
                        };
                        if rc != 0 || info.si_signo != 0 {
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(25));
                    }
                } else {
                    let mut status: libc::c_int = 0;
                    for _ in 0..20 {
                        if !self.exists() {
                            break;
                        }
                        if unsafe { libc::waitpid(self.pid, &mut status, libc::WNOHANG) } != 0 {
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(25));
                    }
                }
            }
        }

        fn read_stat(pid: libc::pid_t) -> Option<ProcStat> {
            let raw = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
            parse_proc_stat(&raw)
        }

        async fn spawn_orphan(sleep_arg: &str) -> (libc::pid_t, OrphanCleanup) {
            let mut cmd = tokio::process::Command::new("/bin/sh");
            cmd.arg("-c")
                .arg(format!(
                    "/bin/sleep {sleep_arg} >/dev/null 2>&1 & p=$!; printf '%s\\n' \"$p\"; cat \"/proc/$p/stat\""
                ))
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::null());
            let out = cmd.output().await.expect("spawn orphan parent");
            assert!(out.status.success(), "orphan parent failed: {:?}", out.status);
            let stdout = String::from_utf8_lossy(&out.stdout);
            let mut lines = stdout.lines();
            let pid: libc::pid_t = lines
                .next()
                .expect("grandchild pid line")
                .trim()
                .parse()
                .expect("grandchild pid");
            let stat_line = lines.next().expect("grandchild /proc/<pid>/stat line");
            let initial_stat = parse_stat_raw(stat_line).expect("parse grandchild initial /proc/<pid>/stat");
            (pid, OrphanCleanup::pin(pid, initial_stat.starttime))
        }

        #[tokio::test]
        async fn reaper_activates_when_subreaper_and_stays_dormant_otherwise() {
            let _guard = lock().lock().await;
            let mut prev: libc::c_int = 0;
            unsafe { libc::prctl(libc::PR_GET_CHILD_SUBREAPER, &mut prev as *mut libc::c_int, 0, 0, 0) };
            if std::process::id() != 1 && prev == 0 {
                assert!(!should_activate(), "reaper should stay dormant when not PID 1 and not subreaper");
            }
            let _sr = SubreaperGuard::enable();
            assert!(should_activate(), "reaper must activate when process is a child subreaper");
        }

        #[tokio::test]
        async fn subreaper_reaps_orphaned_grandchild() {
            let _guard = lock().lock().await;
            let _sr = SubreaperGuard::enable();
            let cancel = CancellationToken::new();
            let reaped = spawn_for_test(Duration::from_millis(150), cancel.clone());

            let (orphan_pid, mut cleanup) = spawn_orphan("0.15").await;
            let deadline = std::time::Instant::now() + Duration::from_secs(3);
            while cleanup.exists() && std::time::Instant::now() < deadline {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            cancel.cancel();
            let reaped_ok = !cleanup.exists();
            if reaped_ok {
                cleanup.disarm();
            }
            assert!(
                reaped_ok,
                "orphaned grandchild {orphan_pid} was not reaped by subreaper (still in /proc)"
            );
            assert!(reaped.load(Ordering::Relaxed) >= 1, "reaper counter should record at least one reap");
        }

        #[tokio::test]
        async fn subreaper_does_not_steal_owned_child_exit_status() {
            let _guard = lock().lock().await;
            let _sr = SubreaperGuard::enable();
            let cancel = CancellationToken::new();
            let _reaped = spawn_for_test(Duration::from_millis(100), cancel.clone());

            // Owned child exits quickly with status 42, while we hold ChildJob and delay wait().
            let mut owned_cmd = tokio::process::Command::new("/bin/sh");
            owned_cmd
                .arg("-c")
                .arg("sleep 0.05; exit 42")
                .stdin(std::process::Stdio::null())
                .kill_on_drop(true);
            crate::winproc::own_group(&mut owned_cmd);
            let mut owned_child = owned_cmd.spawn().expect("spawn owned child");
            let owned_pid = owned_child.id().expect("owned pid") as libc::pid_t;
            let job = crate::winproc::child_job(&owned_child).expect("owned child gets ChildJob");

            // Concurrently spawn an unowned orphan and wait until the reaper reaps IT, proving
            // the reaper ran passes past settle_grace while our owned child sat as a zombie.
            let (orphan_pid, mut cleanup) = spawn_orphan("0.1").await;
            let deadline = std::time::Instant::now() + Duration::from_secs(3);
            while cleanup.exists() && std::time::Instant::now() < deadline {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            let reaped_ok = !cleanup.exists();
            if reaped_ok {
                cleanup.disarm();
            }
            assert!(reaped_ok, "concurrent orphan {orphan_pid} should be reaped");

            // Give one extra settle window to be sure the reaper still skips our owned zombie.
            tokio::time::sleep(Duration::from_millis(250)).await;
            let st = read_stat(owned_pid).expect("owned child must still be waiting for its owner");
            assert_eq!(st.state, 'Z', "owned child should still be an unreaped zombie");

            let status = owned_child.wait().await.expect("owner waits on owned child");
            drop(job);
            cancel.cancel();
            assert_eq!(status.code(), Some(42), "reaper must never steal owned child's exit status");
        }

        #[tokio::test]
        async fn subreaper_does_not_steal_own_child_guard_exit_status() {
            let _guard = lock().lock().await;
            let _sr = SubreaperGuard::enable();
            let cancel = CancellationToken::new();
            let _reaped = spawn_for_test(Duration::from_millis(100), cancel.clone());

            // Non-ChildJob child guarded via reaper::own_child (as used by pg::Cluster, mailhub, phone).
            let mut owned_cmd = tokio::process::Command::new("/bin/sh");
            owned_cmd
                .arg("-c")
                .arg("sleep 0.05; exit 23")
                .stdin(std::process::Stdio::null())
                .kill_on_drop(true);
            let mut owned_child = owned_cmd.spawn().expect("spawn guarded child");
            let owned_pid = owned_child.id().expect("owned pid") as libc::pid_t;
            let guard = own_child(&owned_child);

            let (orphan_pid, mut cleanup) = spawn_orphan("0.1").await;
            let deadline = std::time::Instant::now() + Duration::from_secs(3);
            while cleanup.exists() && std::time::Instant::now() < deadline {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            let reaped_ok = !cleanup.exists();
            if reaped_ok {
                cleanup.disarm();
            }
            assert!(reaped_ok, "concurrent orphan {orphan_pid} should be reaped");

            tokio::time::sleep(Duration::from_millis(250)).await;
            let st = read_stat(owned_pid).expect("guarded child must still be waiting for its owner");
            assert_eq!(st.state, 'Z', "guarded child should still be an unreaped zombie");

            let status = owned_child.wait().await.expect("owner waits on guarded child");
            drop(guard);
            cancel.cancel();
            assert_eq!(status.code(), Some(23), "reaper must never steal own_child-guarded exit status");
        }

        #[tokio::test]
        async fn subreaper_respects_settle_grace_for_unowned_direct_child() {
            let _guard = lock().lock().await;
            let _sr = SubreaperGuard::enable();
            let cancel = CancellationToken::new();
            let _reaped = spawn_for_test(Duration::from_millis(800), cancel.clone());

            // Unowned direct child (like pg_ctl / initdb / cmd.output()): exits with 17,
            // caller waits after 200ms (well inside 800ms settle grace).
            let mut direct_cmd = tokio::process::Command::new("/bin/sh");
            direct_cmd
                .arg("-c")
                .arg("exit 17")
                .stdin(std::process::Stdio::null())
                .kill_on_drop(true);
            let mut direct_child = direct_cmd.spawn().expect("spawn unowned direct child");
            tokio::time::sleep(Duration::from_millis(200)).await;
            let status = direct_child.wait().await.expect("direct child wait within settle grace");
            assert_eq!(status.code(), Some(17), "unowned direct child status must survive settle grace");

            // Meanwhile a truly abandoned orphan IS reaped once past the 800ms settle grace.
            let (orphan_pid, mut cleanup) = spawn_orphan("0.1").await;
            let deadline = std::time::Instant::now() + Duration::from_secs(4);
            while cleanup.exists() && std::time::Instant::now() < deadline {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            cancel.cancel();
            let reaped_ok = !cleanup.exists();
            if reaped_ok {
                cleanup.disarm();
            }
            assert!(reaped_ok, "abandoned orphan {orphan_pid} should be reaped after settle grace");
        }
    }
}
