//! Black-box integration regressions verifying that a rejected same-root engine
//! launch (`root-owned` refusal) acquires `.desktop-engine.lock` before opening
//! or pruning `diagnostics/logs`, leaving the incumbent engine's active log and
//! log directory completely untouched.

use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime};

struct TempRoot(PathBuf);

impl TempRoot {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "orgtree-log-lock-it-{tag}-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).expect("create isolated temp root");
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempRoot {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Acquire `.desktop-engine.lock` using the exact same lock primitive as
/// `launch::RootLock::acquire`, simulating a live incumbent engine.
fn hold_root_lock(data_root: &Path) -> File {
    let lock_path = data_root.join(".desktop-engine.lock");
    let mut file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&lock_path)
        .expect("open .desktop-engine.lock");

    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Storage::FileSystem::{
            LockFileEx, LOCKFILE_EXCLUSIVE_LOCK, LOCKFILE_FAIL_IMMEDIATELY,
        };
        use windows_sys::Win32::System::IO::OVERLAPPED;
        let mut ov: OVERLAPPED = unsafe { std::mem::zeroed() };
        let ok = unsafe {
            LockFileEx(
                file.as_raw_handle() as _,
                LOCKFILE_EXCLUSIVE_LOCK | LOCKFILE_FAIL_IMMEDIATELY,
                0,
                1,
                0,
                &mut ov,
            )
        };
        assert_ne!(ok, 0, "LockFileEx failed: {}", std::io::Error::last_os_error());
    }

    #[cfg(not(windows))]
    {
        file.try_lock().expect("flock .desktop-engine.lock");
    }

    let mut buf = [0u8; 1];
    file.seek(SeekFrom::Start(0)).unwrap();
    if file.read(&mut buf).unwrap() == 0 {
        file.seek(SeekFrom::Start(0)).unwrap();
        file.write_all(b"0").unwrap();
        file.flush().unwrap();
    }
    file
}

fn sorted_names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .expect("read logs dir")
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn assert_rejected_same_root_preserves_logs(mode: &str) {
    let tmp = TempRoot::new(mode);
    let data_root = tmp.path().join("data");
    let fake_home = tmp.path().join("fake-home");
    let logs_dir = data_root.join("diagnostics").join("logs");
    std::fs::create_dir_all(&logs_dir).unwrap();
    std::fs::create_dir_all(&fake_home).unwrap();

    let now = SystemTime::now();
    let fifteen_days = Duration::from_secs(15 * 24 * 3600);

    // 1. Incumbent open active log, aged > 14 days and opened with plain
    //    OpenOptions::append (default FILE_SHARE_DELETE on Windows), matching
    //    even an older incumbent binary.
    let incumbent_log = logs_dir.join("2026-11-28_00-00-00.log");
    {
        let mut f = File::create(&incumbent_log).unwrap();
        f.write_all(b"incumbent-open-start\n").unwrap();
        f.flush().unwrap();
        f.set_modified(now - fifteen_days).unwrap();
    }
    let mut incumbent_writer = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&incumbent_log)
        .unwrap();
    assert!(
        std::fs::metadata(&incumbent_log).unwrap().modified().unwrap()
            < now - Duration::from_secs(14 * 24 * 3600),
        "incumbent open log mtime must remain > 14 days old before second launch"
    );

    // 2. Old 15-day rotated .gz archive: a rejected launch must NOT run prune at all.
    let old_gz = logs_dir.join("2026-11-28_00-00-00.log.00000000000000000000000000000001.gz");
    {
        let mut f = File::create(&old_gz).unwrap();
        f.write_all(b"old-gz-canary").unwrap();
        f.set_modified(now - fifteen_days).unwrap();
    }

    // 3. Oversized codex-kills.log (> 4 MiB CAP): a rejected launch must NOT rotate it.
    let codex_kills = logs_dir.join("codex-kills.log");
    {
        let f = File::create(&codex_kills).unwrap();
        f.set_len(5 * 1024 * 1024).unwrap();
    }

    let before_names = sorted_names(&logs_dir);
    let root_lock = hold_root_lock(&data_root);

    let mut cmd = Command::new(env!("CARGO_BIN_EXE_orgtree-engine"));
    cmd.arg(mode)
        .env("ORGTREE_DATA", &data_root)
        .env("ORGTREE_V2_DATA", &data_root)
        .env("ORGTREE_V2_TOKEN", "")
        .env("APPDATA", &fake_home)
        .env("LOCALAPPDATA", fake_home.join("Local"))
        .env("USERPROFILE", &fake_home)
        .env("HOME", &fake_home)
        .env("XDG_CONFIG_HOME", fake_home.join("xdg"))
        .env_remove("ORGTREE_ENGINE_RIG")
        .env_remove("ORGTREE_ENGINE_SAFE_START")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if mode == "standalone" {
        cmd.env(
            "ORGTREE_STANDALONE_TOKEN",
            "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
        );
    }

    let output = cmd.output().expect("spawn orgtree-engine");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert_eq!(
        output.status.code(),
        Some(3),
        "second {mode} launch on locked root must exit 3 (stdout={stdout:?}, stderr={stderr:?})"
    );
    let refused_line = stdout
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line.trim()).ok())
        .find(|v| v["type"] == "refused" && v["code"] == "root-owned");
    assert!(
        refused_line.is_some(),
        "expected structured root-owned refusal on stdout (stdout={stdout:?}, stderr={stderr:?})"
    );

    // Logs directory must be completely untouched: no stray log, no pruned .gz, no codex-kills rotation.
    let after_names = sorted_names(&logs_dir);
    assert_eq!(
        after_names, before_names,
        "rejected {mode} launch must not create, rotate, or prune anything in diagnostics/logs"
    );

    // Incumbent's open log must stay reopenable while open (never DELETE_PENDING).
    let mut reopened_text = String::new();
    File::open(&incumbent_log)
        .expect("incumbent active log must stay reopenable after rejected same-root launch")
        .read_to_string(&mut reopened_text)
        .unwrap();
    assert_eq!(reopened_text, "incumbent-open-start\n");

    // Incumbent writer keeps appending, and the file remains intact after close.
    incumbent_writer.write_all(b"incumbent-open-after\n").unwrap();
    incumbent_writer.flush().unwrap();
    drop(incumbent_writer);
    drop(root_lock);

    assert_eq!(
        std::fs::read_to_string(&incumbent_log)
            .expect("incumbent active log must still exist on disk after closing handle"),
        "incumbent-open-start\nincumbent-open-after\n"
    );
    assert!(old_gz.exists(), "old .gz must not have been pruned by rejected launch");
    assert!(codex_kills.exists(), "codex-kills.log must not have been rotated by rejected launch");
}

#[test]
fn rejected_same_root_serve_preserves_incumbent_open_log_and_logs_dir() {
    assert_rejected_same_root_preserves_logs("serve");
}

#[test]
fn rejected_same_root_standalone_preserves_incumbent_open_log_and_logs_dir() {
    assert_rejected_same_root_preserves_logs("standalone");
}
