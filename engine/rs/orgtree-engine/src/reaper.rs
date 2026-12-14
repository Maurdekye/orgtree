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

#[cfg(target_os = "linux")]
use std::sync::atomic::AtomicU64;
#[cfg(target_os = "linux")]
use std::sync::Arc;
#[cfg(target_os = "linux")]
use std::time::Duration;
#[cfg(target_os = "linux")]
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ProcStat {
    pub state: char,
    pub ppid: i32,
    pub starttime: u64,
}

#[nolog]
pub(crate) fn parse_proc_stat(_raw: &str) -> Option<ProcStat> {
    None
}

#[derive(Debug)]
pub struct OwnedPid;

#[nolog]
pub(crate) fn register_owned(_pid: i32, _starttime: Option<u64>) -> OwnedPid {
    OwnedPid
}

#[nolog]
pub(crate) fn is_owned(_pid: i32, _starttime: Option<u64>) -> bool {
    false
}

#[nolog]
pub fn own_pid(_pid: u32) -> OwnedPid {
    OwnedPid
}

#[nolog]
pub fn own_child(_child: &tokio::process::Child) -> OwnedPid {
    OwnedPid
}

pub struct ReaperHandle;

#[nolog]
pub fn should_activate() -> bool {
    false
}

#[logged]
pub fn start_if_needed() -> ReaperHandle {
    ReaperHandle
}

#[cfg(target_os = "linux")]
#[nolog]
pub(crate) fn spawn_for_test(_settle_grace: Duration, _cancel: CancellationToken) -> Arc<AtomicU64> {
    Arc::new(AtomicU64::new(0))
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
