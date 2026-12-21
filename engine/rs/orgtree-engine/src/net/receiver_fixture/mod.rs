//! Single-process engine-only guarded fixture for the two extended ignored
//! receiver cases (`attachment_fails_closed_and_surviving_holder_uses_own_locator`
//! and `review_delayed_cancel_reply_keeps_poll_identity`).
//!
//! No inherited environment DSN, no destructive schema drops, no unguarded pool,
//! and no second server binary or real Mail hub. Each case requires an explicit
//! supervisor-provisioned pristine DB target and empty owned `engine` root
//! delivered once over a dedicated inherited anonymous pipe handle/fd.
use super::cancel_recipient_tests::{World, RECIPIENT_SLUG};
use super::*;
use anyhow::{ensure, Context};
use futures::FutureExt;
use orgtree_mailhub_routing::wire::parse_unique;
use std::collections::HashSet;
use std::ffi::OsStr;
use std::fs::{File, OpenOptions};
use std::future::Future;
#[cfg(any(windows, unix))]
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

mod guard;
mod hub;

pub(super) use hub::BoundedHub;

pub(super) const EXCHANGE: Duration = Duration::from_secs(10);
pub(super) const PROBE: Duration = guard::PROBE;

const BOOTSTRAP_READ_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_BOOTSTRAP_FRAME: usize = 8 * 1024;
const MAX_SETUP_SECS: u64 = 120;
const MAX_FINISH_SECS: u64 = 270;
const CONN_TEARDOWN_TIMEOUT: Duration = Duration::from_secs(2);
const MAX_CLEAN_DEPTH: usize = 16;

const BOOTSTRAP_HANDLE_ENV: &str = "ORGTREE_RECEIVER_FIXTURE_BOOTSTRAP_HANDLE";
const BOOTSTRAP_FD_ENV: &str = "ORGTREE_RECEIVER_FIXTURE_BOOTSTRAP_FD";

static BOOTSTRAP_CONSUMED: AtomicBool = AtomicBool::new(false);

pub(super) enum SecretMode {
    Ephemeral,
    FrozenVector(&'static str),
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct BootstrapWire {
    v: u32,
    case: String,
    parent: String,
    root: String,
    pg_port: u16,
    database_oid: i64,
    marker_hex: String,
    password_hex: String,
    setup_budget_secs: u64,
    finish_budget_secs: u64,
}

struct ParsedBootstrap {
    parent: PathBuf,
    root: PathBuf,
    target: guard::Target,
    password: [u8; 32],
    setup_budget: Duration,
    finish_budget: Duration,
}

#[nolog]
fn sanitize_env_key(raw: &str) -> String {
    raw.chars()
        .take(80)
        .map(|c| if c.is_ascii_graphic() { c } else { '?' })
        .collect()
}

// Fail-closed strict minimal child environment allowlist: every ambient
// ORGTREE_*, PG*, proxy, TLS/CA, profile, temp, PATH, or loader override
// outside this tiny platform set is refused.
#[nolog]
fn allowed_env_key(key: &str, windows: bool) -> bool {
    if windows {
        matches!(
            key.to_ascii_uppercase().as_str(),
            BOOTSTRAP_HANDLE_ENV | "SYSTEMROOT" | "WINDIR" | "SYSTEMDRIVE" | "RUST_BACKTRACE"
        )
    } else {
        matches!(key, BOOTSTRAP_FD_ENV | "RUST_BACKTRACE")
    }
}

#[nolog]
fn check_clean_env_keys<I, S>(keys: I, windows: bool) -> Result<()>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let required = if windows {
        BOOTSTRAP_HANDLE_ENV
    } else {
        BOOTSTRAP_FD_ENV
    };
    let mut seen = HashSet::new();
    let mut saw_bootstrap = false;
    for key in keys {
        let raw = key.as_ref();
        if raw.is_empty() || !allowed_env_key(raw, windows) {
            anyhow::bail!(
                "disallowed inherited environment variable present: {}; launch via isolated supervisor with minimal allowlist",
                sanitize_env_key(raw)
            );
        }
        let norm = if windows {
            raw.to_ascii_uppercase()
        } else {
            raw.to_owned()
        };
        ensure!(
            seen.insert(norm.clone()),
            "duplicate inherited environment variable present: {}",
            sanitize_env_key(&norm)
        );
        if norm == required {
            saw_bootstrap = true;
        }
    }
    ensure!(
        saw_bootstrap,
        "missing required supervisor bootstrap environment variable ({required}); inherited environment DSNs are disabled"
    );
    Ok(())
}

#[nolog]
fn check_clean_env_os<I, K>(keys: I, windows: bool) -> Result<()>
where
    I: IntoIterator<Item = K>,
    K: AsRef<OsStr>,
{
    let mut utf8_keys = Vec::new();
    for key in keys {
        let Some(s) = key.as_ref().to_str() else {
            anyhow::bail!("disallowed non-UTF-8 inherited environment variable");
        };
        utf8_keys.push(s.to_owned());
    }
    check_clean_env_keys(utf8_keys, windows)
}

#[nolog]
fn check_clean_env() -> Result<()> {
    let keys: Vec<std::ffi::OsString> = std::env::vars_os().map(|(k, _)| k).collect();
    check_clean_env_os(keys, cfg!(windows))
}

#[nolog]
fn decode_hex32(raw: &str) -> Result<[u8; 32]> {
    ensure!(
        raw.len() == 64
            && raw
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)),
        "expected 64 lowercase hex characters"
    );
    let bytes = hex::decode(raw).map_err(|_| anyhow::anyhow!("invalid hex bytes"))?;
    let arr: [u8; 32] = bytes
        .try_into()
        .map_err(|_| anyhow::anyhow!("expected 32 decoded bytes"))?;
    ensure!(
        arr != [0u8; 32],
        "all-zero fixture credential or marker refused"
    );
    Ok(arr)
}

#[nolog]
fn parse_bootstrap_frame(raw: &[u8], expected_case: &str) -> Result<ParsedBootstrap> {
    ensure!(raw.len() >= 4, "truncated supervisor bootstrap frame");
    let len = u32::from_be_bytes([raw[0], raw[1], raw[2], raw[3]]) as usize;
    ensure!(
        (1..=MAX_BOOTSTRAP_FRAME).contains(&len),
        "invalid supervisor bootstrap frame length"
    );
    ensure!(
        raw.len() == 4 + len,
        "supervisor bootstrap frame truncated or contains trailing bytes"
    );
    let value = parse_unique(&raw[4..])
        .map_err(|_| anyhow::anyhow!("ambiguous or invalid supervisor bootstrap JSON"))?;
    let wire: BootstrapWire = serde_json::from_value(value)
        .map_err(|_| anyhow::anyhow!("invalid supervisor bootstrap schema"))?;
    ensure!(wire.v == 1, "unsupported supervisor bootstrap version");
    ensure!(
        wire.case == expected_case,
        "supervisor bootstrap case mismatch"
    );
    ensure!(
        guard::valid_pg_port(wire.pg_port),
        "invalid supervisor fixture pg_port"
    );
    ensure!(
        wire.database_oid > 0,
        "invalid supervisor fixture database_oid"
    );
    ensure!(
        (1..=MAX_SETUP_SECS).contains(&wire.setup_budget_secs),
        "invalid setup_budget_secs"
    );
    ensure!(
        (wire.setup_budget_secs..=MAX_FINISH_SECS).contains(&wire.finish_budget_secs),
        "invalid finish_budget_secs"
    );
    let marker = decode_hex32(&wire.marker_hex)?;
    let password = decode_hex32(&wire.password_hex)?;
    ensure!(
        marker != password,
        "supervisor fixture marker and password must be distinct"
    );
    ensure!(
        !wire.parent.is_empty() && !wire.root.is_empty(),
        "empty supervisor fixture path"
    );
    let parent = PathBuf::from(&wire.parent);
    let root = PathBuf::from(&wire.root);
    ensure!(
        parent.is_absolute() && root.is_absolute(),
        "supervisor fixture paths must be absolute"
    );
    ensure!(
        !parent
            .components()
            .any(|c| matches!(c, Component::ParentDir))
            && !root.components().any(|c| matches!(c, Component::ParentDir)),
        "supervisor fixture path traversal refused"
    );
    ensure!(
        root.parent() == Some(parent.as_path()) && root.file_name() == Some(OsStr::new("engine")),
        "supervisor fixture root must be <parent>/engine"
    );
    Ok(ParsedBootstrap {
        parent,
        root,
        target: guard::Target {
            port: wire.pg_port,
            database_oid: wire.database_oid,
            marker,
        },
        password,
        setup_budget: Duration::from_secs(wire.setup_budget_secs),
        finish_budget: Duration::from_secs(wire.finish_budget_secs),
    })
}

enum PollRead {
    Data(usize),
    Pending,
    Eof,
}

#[nolog]
fn read_bounded_bootstrap<N, F, S>(
    timeout: Duration,
    mut now: N,
    mut step: F,
    mut sleep: S,
) -> Result<Vec<u8>>
where
    N: FnMut() -> Instant,
    F: FnMut(&mut Vec<u8>, usize, Duration) -> Result<PollRead>,
    S: FnMut(Duration),
{
    let deadline = now() + timeout;
    let cap = 4 + MAX_BOOTSTRAP_FRAME + 1;
    let mut out = Vec::new();
    loop {
        let Some(rem) = deadline
            .checked_duration_since(now())
            .filter(|d| !d.is_zero())
        else {
            anyhow::bail!("timed out reading supervisor bootstrap pipe");
        };
        let remaining = cap.saturating_sub(out.len());
        ensure!(remaining > 0, "oversized supervisor bootstrap frame");
        match step(&mut out, remaining, rem)? {
            PollRead::Eof => {
                ensure!(
                    now() < deadline,
                    "timed out reading supervisor bootstrap pipe"
                );
                break;
            }
            PollRead::Data(n) => {
                ensure!(
                    out.len() <= 4 + MAX_BOOTSTRAP_FRAME,
                    "oversized supervisor bootstrap frame"
                );
                if n == 0 {
                    ensure!(
                        now() < deadline,
                        "timed out reading supervisor bootstrap pipe"
                    );
                    break;
                }
            }
            PollRead::Pending => {
                sleep(rem.min(Duration::from_millis(5)));
            }
        }
    }
    Ok(out)
}

#[cfg(windows)]
#[nolog]
fn read_supervisor_frame_os() -> Result<Vec<u8>> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, RawHandle};
    use windows_sys::Win32::Foundation::{ERROR_BROKEN_PIPE, HANDLE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{GetFileType, FILE_TYPE_PIPE};
    use windows_sys::Win32::System::Console::{
        GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE,
    };
    use windows_sys::Win32::System::Pipes::PeekNamedPipe;

    let raw_env = std::env::var(BOOTSTRAP_HANDLE_ENV).with_context(|| {
        format!(
            "missing supervisor bootstrap pipe handle ({BOOTSTRAP_HANDLE_ENV}); inherited environment DSNs are disabled"
        )
    })?;
    ensure!(
        !raw_env.is_empty() && raw_env.bytes().all(|b| b.is_ascii_digit()),
        "invalid supervisor bootstrap handle format"
    );
    let handle_num: usize = raw_env
        .parse()
        .map_err(|_| anyhow::anyhow!("invalid supervisor bootstrap handle integer"))?;
    ensure!(handle_num != 0 && handle_num != usize::MAX);
    let raw = handle_num as HANDLE;
    ensure!(!raw.is_null() && raw != INVALID_HANDLE_VALUE);
    unsafe {
        for std_id in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
            ensure!(
                raw != GetStdHandle(std_id),
                "supervisor bootstrap handle must not be a standard stdio handle"
            );
        }
        ensure!(
            GetFileType(raw) == FILE_TYPE_PIPE,
            "supervisor bootstrap handle must be an inherited pipe"
        );
    }
    let mut file = unsafe { File::from_raw_handle(raw as RawHandle) };
    read_bounded_bootstrap(
        BOOTSTRAP_READ_TIMEOUT,
        Instant::now,
        |out, remaining, _rem| {
            let mut avail: u32 = 0;
            let ok = unsafe {
                PeekNamedPipe(
                    file.as_raw_handle() as HANDLE,
                    std::ptr::null_mut(),
                    0,
                    std::ptr::null_mut(),
                    &mut avail,
                    std::ptr::null_mut(),
                )
            };
            if ok == 0 {
                let err = std::io::Error::last_os_error();
                if err.raw_os_error() == Some(ERROR_BROKEN_PIPE as i32) {
                    return Ok(PollRead::Eof);
                }
                return Err(err.into());
            }
            if avail == 0 {
                return Ok(PollRead::Pending);
            }
            let to_read = (avail as usize).min(remaining);
            let start = out.len();
            out.resize(start + to_read, 0);
            let n = file.read(&mut out[start..])?;
            out.truncate(start + n);
            Ok(PollRead::Data(n))
        },
        std::thread::sleep,
    )
}

#[cfg(unix)]
#[nolog]
fn read_supervisor_frame_os() -> Result<Vec<u8>> {
    use std::os::fd::{AsRawFd, FromRawFd};

    let raw_env = std::env::var(BOOTSTRAP_FD_ENV).with_context(|| {
        format!(
            "missing supervisor bootstrap pipe fd ({BOOTSTRAP_FD_ENV}); inherited environment DSNs are disabled"
        )
    })?;
    ensure!(
        !raw_env.is_empty() && raw_env.bytes().all(|b| b.is_ascii_digit()),
        "invalid supervisor bootstrap fd format"
    );
    let fd: i32 = raw_env
        .parse()
        .map_err(|_| anyhow::anyhow!("invalid supervisor bootstrap fd integer"))?;
    ensure!(
        fd >= 3,
        "supervisor bootstrap fd must not be a standard stdio descriptor"
    );
    let mut st: libc::stat = unsafe { std::mem::zeroed() };
    ensure!(
        unsafe { libc::fstat(fd, &mut st) } == 0,
        "invalid supervisor bootstrap fd"
    );
    ensure!(
        (st.st_mode & libc::S_IFMT) == libc::S_IFIFO,
        "supervisor bootstrap fd must be an inherited pipe"
    );
    let mut file = unsafe { File::from_raw_fd(fd) };
    read_bounded_bootstrap(
        BOOTSTRAP_READ_TIMEOUT,
        Instant::now,
        |out, remaining, rem| {
            let ms = rem.as_millis().clamp(1, i32::MAX as u128) as i32;
            let mut pfd = libc::pollfd {
                fd: file.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            };
            let rc = unsafe { libc::poll(&mut pfd, 1, ms) };
            if rc < 0 {
                let err = std::io::Error::last_os_error();
                if err.kind() == std::io::ErrorKind::Interrupted {
                    return Ok(PollRead::Pending);
                }
                return Err(err.into());
            }
            ensure!(rc > 0, "timed out reading supervisor bootstrap pipe");
            ensure!(
                pfd.revents & (libc::POLLERR | libc::POLLNVAL) == 0,
                "supervisor bootstrap pipe error"
            );
            let to_read = remaining.min(1024);
            let start = out.len();
            out.resize(start + to_read, 0);
            let n = file.read(&mut out[start..])?;
            out.truncate(start + n);
            if n == 0 {
                Ok(PollRead::Eof)
            } else {
                Ok(PollRead::Data(n))
            }
        },
        |_| {},
    )
}

#[cfg(not(any(windows, unix)))]
#[nolog]
fn read_supervisor_frame_os() -> Result<Vec<u8>> {
    anyhow::bail!("unsupported platform for supervisor bootstrap pipe")
}

#[nolog]
fn read_supervisor_bootstrap(expected_case: &str) -> Result<ParsedBootstrap> {
    check_clean_env()?;
    ensure!(
        !BOOTSTRAP_CONSUMED.swap(true, Ordering::SeqCst),
        "supervisor bootstrap already consumed in this process; launch one isolated process per case"
    );
    let mut raw = read_supervisor_frame_os()?;
    let parsed = parse_bootstrap_frame(&raw, expected_case);
    raw.fill(0);
    parsed
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg(windows)]
struct FileId {
    volume: u32,
    index: u64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg(unix)]
struct FileId {
    dev: u64,
    ino: u64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg(not(any(windows, unix)))]
struct FileId;

#[cfg(windows)]
#[nolog]
fn query_pinned_dir(file: &File, expected: &Path) -> Result<FileId> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Foundation::HANDLE;
    use windows_sys::Win32::Storage::FileSystem::{
        GetFileInformationByHandle, GetFileType, GetFinalPathNameByHandleW,
        BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT,
        FILE_NAME_NORMALIZED, FILE_TYPE_DISK, VOLUME_NAME_DOS,
    };

    let handle = file.as_raw_handle() as HANDLE;
    ensure!(
        unsafe { GetFileType(handle) } == FILE_TYPE_DISK,
        "fixture directory handle is not a disk directory"
    );
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    if unsafe { GetFileInformationByHandle(handle, &mut info) } == 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    ensure!(
        info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0
            && info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT == 0,
        "fixture directory handle is not a plain directory"
    );
    let mut buf = vec![0u16; 512];
    loop {
        let n = unsafe {
            GetFinalPathNameByHandleW(
                handle,
                buf.as_mut_ptr(),
                buf.len() as u32,
                FILE_NAME_NORMALIZED | VOLUME_NAME_DOS,
            )
        } as usize;
        if n == 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        if n >= buf.len() {
            ensure!(n < 32_768, "fixture directory path too long");
            buf.resize(n + 1, 0);
            continue;
        }
        let actual = PathBuf::from(String::from_utf16(&buf[..n])?);
        ensure!(
            actual == expected,
            "fixture directory handle path changed from its pinned canonical path"
        );
        break;
    }
    Ok(FileId {
        volume: info.dwVolumeSerialNumber,
        index: ((info.nFileIndexHigh as u64) << 32) | u64::from(info.nFileIndexLow),
    })
}

#[cfg(windows)]
#[nolog]
fn open_pinned_dir(path: &Path) -> Result<(File, FileId)> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ, FILE_SHARE_WRITE,
    };

    // Deny FILE_SHARE_DELETE on the pinned run parent and engine root so neither
    // directory can be renamed or swapped while child uploads remain permitted.
    let file = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?;
    let id = query_pinned_dir(&file, path)?;
    Ok((file, id))
}

#[cfg(unix)]
#[nolog]
fn query_pinned_dir(file: &File, _expected: &Path) -> Result<FileId> {
    use std::os::unix::fs::MetadataExt;
    let uid = unsafe { libc::getuid() };
    let euid = unsafe { libc::geteuid() };
    ensure!(
        uid == euid,
        "refusing fixture directory while running setuid"
    );
    let meta = file.metadata()?;
    ensure!(meta.is_dir(), "fixture directory handle is not a directory");
    ensure!(
        meta.uid() == uid || meta.uid() == 0,
        "fixture directory handle is not owned by this account"
    );
    ensure!(
        (meta.mode() & 0o022) == 0,
        "fixture directory handle is writable by group or others"
    );
    Ok(FileId {
        dev: meta.dev(),
        ino: meta.ino(),
    })
}

#[cfg(unix)]
#[nolog]
fn open_pinned_dir(path: &Path) -> Result<(File, FileId)> {
    use std::os::unix::fs::OpenOptionsExt;
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(path)?;
    let id = query_pinned_dir(&file, path)?;
    Ok((file, id))
}

#[cfg(not(any(windows, unix)))]
#[nolog]
fn query_pinned_dir(_file: &File, _expected: &Path) -> Result<FileId> {
    anyhow::bail!("unsupported platform for pinned fixture handles")
}

#[cfg(not(any(windows, unix)))]
#[nolog]
fn open_pinned_dir(_path: &Path) -> Result<(File, FileId)> {
    anyhow::bail!("unsupported platform for pinned fixture handles")
}

#[nolog]
fn verify_pinned_handle(file: &File, expected_path: &Path, expected_id: FileId) -> Result<()> {
    let retained = query_pinned_dir(file, expected_path)?;
    ensure!(
        retained == expected_id,
        "retained directory identity changed"
    );
    let (_live_file, live_id) = open_pinned_dir(expected_path)?;
    ensure!(
        live_id == expected_id,
        "live directory path identity changed"
    );
    Ok(())
}

#[nolog]
fn verify_root_pair_trust<F>(parent: &Path, root: &Path, mut verify_dir: F) -> Result<()>
where
    F: FnMut(&Path) -> std::result::Result<(), String>,
{
    verify_dir(parent)
        .map_err(|e| anyhow::anyhow!("untrusted fixture parent ACL or owner: {e}"))?;
    verify_dir(root).map_err(|e| anyhow::anyhow!("untrusted fixture root ACL or owner: {e}"))?;
    Ok(())
}

pub(super) struct OwnedRoots {
    pub(super) parent: PathBuf,
    pub(super) root: PathBuf,
    parent_handle: File,
    root_handle: File,
    parent_id: FileId,
    root_id: FileId,
}

#[nolog]
impl OwnedRoots {
    fn open(parent: PathBuf, root: PathBuf) -> Result<Self> {
        ensure!(
            parent.is_absolute()
                && root.parent() == Some(parent.as_path())
                && root.file_name() == Some(OsStr::new("engine"))
        );
        for dir in root.ancestors() {
            guard::plain_directory(dir)?;
        }
        ensure!(
            parent.canonicalize()? == parent && root.canonicalize()? == parent.join("engine"),
            "fixture directories must be canonical with no link redirection"
        );
        let (parent_handle, parent_id) = open_pinned_dir(&parent)?;
        let (root_handle, root_id) = open_pinned_dir(&root)?;
        verify_root_pair_trust(&parent, &root, crate::data_location::verify_directory_trust)?;
        verify_pinned_handle(&parent_handle, &parent, parent_id)?;
        verify_pinned_handle(&root_handle, &root, root_id)?;
        ensure!(
            root.read_dir()?.next().is_none(),
            "fixture engine root must start empty"
        );
        Ok(Self {
            parent,
            root,
            parent_handle,
            root_handle,
            parent_id,
            root_id,
        })
    }

    pub(super) fn verify_live(&self) -> Result<()> {
        for dir in self.root.ancestors() {
            guard::plain_directory(dir)?;
        }
        ensure!(
            self.parent.canonicalize()? == self.parent
                && self.root.canonicalize()? == self.parent.join("engine"),
            "fixture directories no longer match canonical paths"
        );
        verify_root_pair_trust(
            &self.parent,
            &self.root,
            crate::data_location::verify_directory_trust,
        )?;
        verify_pinned_handle(&self.parent_handle, &self.parent, self.parent_id)?;
        verify_pinned_handle(&self.root_handle, &self.root, self.root_id)?;
        Ok(())
    }

    pub(super) fn clean_contents_if_verified(&self) -> Result<()> {
        self.verify_live()?;
        remove_children_no_reparse(&self.root, 0)?;
        self.verify_live()?;
        ensure!(
            self.root.read_dir()?.next().is_none(),
            "fixture engine root was not empty after cleanup"
        );
        Ok(())
    }
}

#[nolog]
fn remove_children_no_reparse(dir: &Path, depth: usize) -> Result<()> {
    ensure!(depth <= MAX_CLEAN_DEPTH, "fixture cleanup depth exceeded");
    guard::plain_directory(dir)?;
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let meta = std::fs::symlink_metadata(&path)?;
        ensure!(
            !meta.file_type().is_symlink(),
            "refusing symlink during fixture cleanup"
        );
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            ensure!(
                meta.file_attributes() & (0x400 | 0x1000 | 0x40000 | 0x400000) == 0,
                "refusing reparse point or placeholder during fixture cleanup"
            );
        }
        if meta.is_dir() {
            remove_children_no_reparse(&path, depth + 1)?;
            std::fs::remove_dir(&path)?;
        } else if meta.is_file() {
            std::fs::remove_file(&path)?;
        } else {
            anyhow::bail!("refusing special filesystem entry during fixture cleanup");
        }
    }
    Ok(())
}

struct PoolDropGuard(Option<deadpool_postgres::Pool>);

impl Drop for PoolDropGuard {
    #[nolog]
    fn drop(&mut self) {
        if let Some(pool) = self.0.take() {
            pool.close();
        }
    }
}

struct RootCleanupGuard {
    roots: Arc<OwnedRoots>,
    armed: bool,
}

#[nolog]
impl RootCleanupGuard {
    fn new(roots: Arc<OwnedRoots>) -> Self {
        Self { roots, armed: true }
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for RootCleanupGuard {
    #[nolog]
    fn drop(&mut self) {
        if self.armed {
            let _ = self.roots.clean_contents_if_verified();
        }
    }
}

struct TeardownState {
    pool: Option<deadpool_postgres::Pool>,
    hub_tasks: Vec<hub::BoundedHubTask>,
}

#[nolog]
impl TeardownState {
    fn new() -> Self {
        Self {
            pool: None,
            hub_tasks: Vec::with_capacity(2),
        }
    }

    fn register_pool(&mut self, pool: deadpool_postgres::Pool) {
        self.pool = Some(pool);
    }

    fn register_hub_task(&mut self, task: hub::BoundedHubTask) {
        self.hub_tasks.push(task);
    }
}

impl Drop for TeardownState {
    #[nolog]
    fn drop(&mut self) {
        if let Some(pool) = self.pool.take() {
            pool.close();
        }
        for mut task in self.hub_tasks.drain(..) {
            task.abort_now();
        }
    }
}

pub(super) struct GuardedWorld {
    w: Option<World>,
    hubs: [BoundedHub; 2],
    pid: i32,
    check: guard::Check,
    roots: Arc<OwnedRoots>,
}

#[nolog]
impl GuardedWorld {
    pub(super) fn w(&self) -> &World {
        self.w.as_ref().expect("active guarded fixture world")
    }

    pub(super) fn w_mut(&mut self) -> &mut World {
        self.w.as_mut().expect("active guarded fixture world")
    }

    pub(super) fn hubs(&self) -> &[BoundedHub; 2] {
        &self.hubs
    }

    pub(super) async fn witness(&self) -> Result<()> {
        self.roots.verify_live()?;
        self.check.witness(&self.w().c, self.pid).await
    }
}

impl Drop for GuardedWorld {
    #[nolog]
    fn drop(&mut self) {
        // Close DB handles only; outer teardown joins all hub tasks before
        // running verified root cleanup.
        if let Some(w) = self.w.take() {
            w.engine.db.close();
            drop(w);
        }
    }
}

#[nolog]
async fn provision_world(
    boot: &guard::Bootstrap,
    c: tokio_postgres::Client,
    pool: deadpool_postgres::Pool,
    hubs: &[BoundedHub; 2],
    uuids: [&str; 2],
    secret: String,
) -> Result<World> {
    let mut pool_guard = PoolDropGuard(Some(pool));
    let net = json!({
        "identity": { "slug": RECIPIENT_SLUG, "secret": secret },
        "hubs": [
            { "id": "h1", "address": hubs[0].addr, "enabled": true },
            { "id": "h2", "address": hubs[1].addr, "enabled": true },
        ],
    });
    let org: i64 = tokio::time::timeout(
        PROBE,
        c.query_one(
            "INSERT INTO ot.orgs(uuid,slug,name,settings,net) VALUES(gen_random_uuid(),'acme','Acme','{}',$1) RETURNING id",
            &[&net],
        ),
    )
    .await??
    .try_get(0)?;
    let boss: i64 = tokio::time::timeout(
        PROBE,
        c.query_one(
            "INSERT INTO ot.agents(org_id,name,parent_id,tier,state,born) VALUES($1,'boss',NULL,'sol','live','2026-12-06') RETURNING id",
            &[&org],
        ),
    )
    .await??
    .try_get(0)?;
    let front: i64 = tokio::time::timeout(
        PROBE,
        c.query_one(
            "INSERT INTO ot.agents(org_id,name,parent_id,tier,state,born) VALUES($1,'front',$2,'sol','live','2026-12-06') RETURNING id",
            &[&org, &boss],
        ),
    )
    .await??
    .try_get(0)?;
    tokio::time::timeout(
        PROBE,
        c.execute(
            "INSERT INTO ot.audiences(org_id,grantee,grantor,reason) VALUES($1,'front','@extern','fixture')",
            &[&org],
        ),
    )
    .await??;

    guard::fresh_root(boot)?;
    let mut engine = Engine::for_tests(boot.root.clone());
    Arc::get_mut(&mut engine)
        .context("fixture engine handle unexpectedly shared")?
        .db = pool_guard.0.take().expect("guarded pool");
    engine.stopping.store(true, Ordering::SeqCst);
    engine.orgs.insert(crate::orgs::provisional(
        org,
        "acme".into(),
        "acme".into(),
        "Acme".into(),
    ));
    let (tx, front_rx) = tokio::sync::mpsc::unbounded_channel();
    let handle = Arc::new(crate::runtime::AgentHandle {
        id: front,
        org_id: org,
        tx,
        view: arc_swap::ArcSwap::from_pointee(Value::Null),
        helpers: arc_swap::ArcSwap::from_pointee(
            json!({ "count": 0, "items": [], "truncated": false }),
        ),
    });
    engine.agents.map.pin().insert(front, handle.clone());

    let part = Part {
        org_id: org,
        slug: "acme".into(),
        name: "Acme".into(),
        net_slug: RECIPIENT_SLUG.into(),
        secret,
        hubs: vec![
            ("h1".into(), hubs[0].addr.clone()),
            ("h2".into(), hubs[1].addr.clone()),
        ],
        registered: ["h1".to_owned(), "h2".to_owned()].into_iter().collect(),
    };
    engine.net.parts.store(Arc::new(vec![part.clone()]));

    let w = World {
        engine,
        c,
        org,
        front,
        handle,
        part,
        front_rx,
    };
    for (i, hub) in hubs.iter().enumerate() {
        let slot = &w.part.hubs[i].0;
        let result: Result<()> = async {
            ensure!(
                w.engine
                    .net
                    .tokens
                    .token_for(&w.engine, &hub.addr)
                    .is_none(),
                "fixture loopback hub must never inherit a stored hub token"
            );
            tokio::time::timeout(
                EXCHANGE,
                presence::hub_features_known(&w.engine, w.org, slot, &hub.addr),
            )
            .await
            .context("hub_features_known timeout")?
            .context("hub_features_known returned None")?;
            ensure!(
                w.engine.net.presence.hub_id_read(w.org, slot).as_deref() == Some(uuids[i]),
                "hub_id_read mismatch after /healthz"
            );
            Ok(())
        }
        .await;
        if let Err(err) = result {
            w.engine.db.close();
            return Err(err);
        }
    }
    Ok(w)
}

#[nolog]
fn panic_message(payload: Box<dyn std::any::Any + Send>) -> String {
    if let Some(s) = payload.downcast_ref::<&str>() {
        (*s).to_owned()
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else {
        "non-string panic payload".to_owned()
    }
}

#[nolog]
async fn drive_guarded_run<Conn, ConnErr, Work, Clean>(
    case_name: &str,
    conn: Conn,
    teardown: Arc<std::sync::Mutex<TeardownState>>,
    work: Work,
    clean_roots: Clean,
) -> Result<()>
where
    Conn: Future<Output = std::result::Result<(), ConnErr>>,
    ConnErr: std::fmt::Debug + std::fmt::Display,
    Work: Future<Output = Result<()>>,
    Clean: FnOnce() -> Result<()>,
{
    let mut conn = Some(Box::pin(conn));
    let mut conn_completed = false;
    let run_result = {
        let conn_fut = conn.as_mut().expect("active observer connection");
        tokio::select! {
            res = conn_fut => {
                conn_completed = true;
                Err(anyhow::anyhow!(
                    "observer PostgreSQL connection ended early: {res:?}"
                ))
            }
            res = std::panic::AssertUnwindSafe(work).catch_unwind() => match res {
                Ok(outcome) => outcome,
                Err(payload) => Err(anyhow::anyhow!(
                    "fixture case {case_name} panicked: {}",
                    panic_message(payload)
                )),
            },
        }
    };
    if conn_completed {
        // Drop the already-completed DB driver so it can never be polled again.
        conn = None;
    }

    // Uninterrupted post-select teardown on pass, failure, timeout, panic, or
    // early disconnect: close pool, join every hub task owned outside `work`,
    // drain the DB driver only if still live, and clean verified roots last.
    let mut teardown_errors = Vec::new();
    let (pool, tasks) = {
        let mut st = teardown.lock().unwrap_or_else(|p| p.into_inner());
        (st.pool.take(), std::mem::take(&mut st.hub_tasks))
    };
    if let Some(pool) = pool {
        pool.close();
    }

    let mut all_hubs_joined = true;
    for task in tasks {
        let outcome = task.shutdown().await;
        if !outcome.joined {
            all_hubs_joined = false;
        }
        if let Some(err) = outcome.error {
            teardown_errors.push(err);
        } else if run_result.is_ok() && !outcome.violations.is_empty() {
            teardown_errors.push(format!(
                "hub {} violations: {}",
                outcome.name,
                outcome.violations.join(", ")
            ));
        }
    }

    if let Some(pending_conn) = conn.take() {
        match tokio::time::timeout(CONN_TEARDOWN_TIMEOUT, pending_conn).await {
            Ok(Ok(())) => {}
            Ok(Err(err)) => {
                teardown_errors.push(format!(
                    "observer PostgreSQL connection error during teardown: {err}"
                ));
            }
            Err(_) => {
                teardown_errors.push(
                    "observer PostgreSQL connection did not exit within teardown timeout".into(),
                );
            }
        }
    }

    if all_hubs_joined {
        if let Err(err) = clean_roots() {
            teardown_errors.push(format!(
                "root cleanup failed (suspect path preserved): {err}"
            ));
        }
    } else {
        teardown_errors.push("skipped root cleanup because a hub task failed to join".into());
    }

    match (run_result, teardown_errors.is_empty()) {
        (Ok(()), true) => Ok(()),
        (Err(err), true) => Err(err),
        (Ok(()), false) => {
            anyhow::bail!("fixture teardown failed: {}", teardown_errors.join("; "))
        }
        (Err(err), false) => anyhow::bail!(
            "{err} (teardown also failed: {})",
            teardown_errors.join("; ")
        ),
    }
}

#[nolog]
pub(super) async fn run_with_supervisor<F, Fut>(
    case_name: &'static str,
    uuids: [&str; 2],
    secret_mode: SecretMode,
    body: F,
) -> Result<()>
where
    F: FnOnce(GuardedWorld) -> Fut,
    Fut: Future<Output = (GuardedWorld, Result<()>)>,
{
    let parsed = read_supervisor_bootstrap(case_name)?;
    let now = tokio::time::Instant::now();
    let setup_by = now + parsed.setup_budget;
    let finish_by = now + parsed.finish_budget;

    let roots = Arc::new(OwnedRoots::open(parsed.parent, parsed.root)?);
    let mut setup_roots_cleanup = RootCleanupGuard::new(roots.clone());
    let roots_check = roots.clone();
    let boot = guard::Bootstrap {
        parent: roots.parent.clone(),
        root: roots.root.clone(),
        verify_handles: Box::new(move || roots_check.verify_live()),
        password: parsed.password,
        target: parsed.target,
    };

    let (c, connection) = tokio::time::timeout_at(setup_by, async {
        let cfg = guard::config(&boot)?;
        tokio::time::timeout(PROBE, cfg.connect(tokio_postgres::NoTls))
            .await?
            .context("guarded fixture connect")
    })
    .await??;

    let teardown = Arc::new(std::sync::Mutex::new(TeardownState::new()));
    let teardown_work = teardown.clone();
    let roots_work = roots.clone();
    let work = async move {
        let gw = tokio::time::timeout_at(setup_by, async {
            let (c, pid, pool, check) = guard::prepare(&boot, c).await?;
            teardown_work
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .register_pool(pool.clone());
            let secret = match secret_mode {
                SecretMode::Ephemeral => hex::encode(rand::random::<[u8; 32]>()),
                SecretMode::FrozenVector(s) => s.to_owned(),
            };
            let expected_auth = format!("{RECIPIENT_SLUG}:{secret}");
            let (h0, task0) = BoundedHub::spawn(
                "fixture-h1",
                &["cancel_send"],
                uuids[0],
                expected_auth.clone(),
                boot.target.port,
                None,
            )
            .await?;
            teardown_work
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .register_hub_task(task0);
            let (h1, task1) = BoundedHub::spawn(
                "fixture-h2",
                &["cancel_send"],
                uuids[1],
                expected_auth,
                boot.target.port,
                Some(h0.port),
            )
            .await?;
            teardown_work
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .register_hub_task(task1);
            let hubs = [h0, h1];
            let w = provision_world(&boot, c, pool, &hubs, uuids, secret).await?;
            check.witness(&w.c, pid).await?;
            Ok::<_, anyhow::Error>(GuardedWorld {
                w: Some(w),
                hubs,
                pid,
                check,
                roots: roots_work,
            })
        })
        .await
        .context("guarded fixture setup deadline exceeded")??;

        match tokio::time::timeout_at(finish_by, body(gw)).await {
            Ok((gw, outcome)) => {
                // Verify final DB witness and retained handles while observer `w.c`
                // and `conn` are still live.
                let witness_res = if outcome.is_ok() {
                    gw.witness().await
                } else {
                    Ok(())
                };
                drop(gw);
                match (outcome, witness_res) {
                    (Ok(()), Ok(())) => Ok(()),
                    (Err(err), _) => Err(err),
                    (Ok(()), Err(err)) => Err(err),
                }
            }
            Err(_) => {
                anyhow::bail!("fixture case {case_name} exceeded finish_by deadline");
            }
        }
    };

    let result = drive_guarded_run(case_name, connection, teardown, work, || {
        roots.clean_contents_if_verified()
    })
    .await;
    setup_roots_cleanup.disarm();
    result
}

#[test]
#[nolog]
fn env_allowlist_accepts_only_minimal_child_env_and_rejects_all_others() {
    // Minimal Windows child environment allowlist.
    assert!(check_clean_env_keys(
        [
            "SystemRoot",
            "WINDIR",
            "SystemDrive",
            "RUST_BACKTRACE",
            BOOTSTRAP_HANDLE_ENV,
        ],
        true
    )
    .is_ok());
    assert!(check_clean_env_keys(["SystemRoot", BOOTSTRAP_HANDLE_ENV], true).is_ok());
    // Minimal Unix child environment allowlist.
    assert!(check_clean_env_keys([BOOTSTRAP_FD_ENV], false).is_ok());
    assert!(check_clean_env_keys([BOOTSTRAP_FD_ENV, "RUST_BACKTRACE"], false).is_ok());

    // Missing required platform bootstrap variable is refused.
    assert!(check_clean_env_keys(["SystemRoot"], true).is_err());
    assert!(check_clean_env_keys(["RUST_BACKTRACE"], false).is_err());
    assert!(check_clean_env_keys(std::iter::empty::<&str>(), true).is_err());
    assert!(check_clean_env_keys(std::iter::empty::<&str>(), false).is_err());

    // Cross-platform bootstrap keys, case mismatches on Unix, and duplicates are refused.
    assert!(check_clean_env_keys(["SystemRoot", BOOTSTRAP_FD_ENV], true).is_err());
    assert!(check_clean_env_keys([BOOTSTRAP_HANDLE_ENV], false).is_err());
    assert!(check_clean_env_keys(["orgtree_receiver_fixture_bootstrap_fd"], false).is_err());
    assert!(
        check_clean_env_keys(["SystemRoot", "SYSTEMROOT", BOOTSTRAP_HANDLE_ENV], true).is_err()
    );
    assert!(check_clean_env_keys([BOOTSTRAP_FD_ENV, BOOTSTRAP_FD_ENV], false).is_err());

    // Fail-closed rejection of real Orgtree, PG, proxy, TLS, profile, temp, loader, and unknown keys.
    for bad in [
        "",
        "=C:",
        "PATH",
        "TEMP",
        "TMP",
        "TMPDIR",
        "HOME",
        "USERPROFILE",
        "APPDATA",
        "LOCALAPPDATA",
        "XDG_CONFIG_HOME",
        "XDG_DATA_HOME",
        "XDG_RUNTIME_DIR",
        "ORGTREE_DATA",
        "ORGTREE_V2_DATA",
        "ORGTREE_P03_PG_BIN",
        "ORGTREE_HUB_BIN",
        "ORGTREE_TEST_HOME",
        "ORGTREE_TEST_PG_BIN",
        "ORGTREE_TEST_ROOT",
        "ORGTREE_RIG_HUB",
        "ORGTREE_RIG_BOOT_ISOLATED",
        "ORGTREE_RIG_STREAM_PROBE",
        "ORGTREE_ENGINE_RIG",
        "ORGTREE_ENGINE_SAFE_START",
        "ORGTREE_NET_OFFLINE",
        "ORGTREE_CORE_MODE",
        "ORGTREE_LOG",
        "ORGTREE_ORGINBOX_TEST_URL",
        "ORGTREE_ORGINBOX_TEST_ROOT",
        "DATABASE_URL",
        "PGHOST",
        "PGPORT",
        "PGDATABASE",
        "pgpassword",
        "HTTP_PROXY",
        "https_proxy",
        "ALL_PROXY",
        "NO_PROXY",
        "SSL_CERT_FILE",
        "SSL_CERT_DIR",
        "REQUESTS_CA_BUNDLE",
        "CURL_CA_BUNDLE",
        "RUSTLS_LOG",
        "HUB_TEST_DATABASE_URL",
        "HUB_TEST_PG",
        "LD_PRELOAD",
        "LD_LIBRARY_PATH",
        "DYLD_INSERT_LIBRARIES",
        "UNEXPECTED_CUSTOM_VAR",
    ] {
        assert!(
            check_clean_env_keys(["SystemRoot", BOOTSTRAP_HANDLE_ENV, bad], true).is_err(),
            "windows allowlist should reject {bad:?}"
        );
        assert!(
            check_clean_env_keys([BOOTSTRAP_FD_ENV, bad], false).is_err(),
            "unix allowlist should reject {bad:?}"
        );
    }

    // Non-UTF-8 OsStr keys are refused on both Windows and Unix.
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStringExt;
        let bad = std::ffi::OsString::from_wide(&[0xD800]);
        assert!(
            check_clean_env_os([OsStr::new(BOOTSTRAP_HANDLE_ENV), bad.as_os_str()], true).is_err()
        );
    }
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let bad = OsStr::from_bytes(&[0xff]);
        assert!(check_clean_env_os([OsStr::new(BOOTSTRAP_FD_ENV), bad], false).is_err());
    }
}

#[test]
#[nolog]
fn bootstrap_frame_enforces_case_bounds_and_uniqueness() {
    let parent = if cfg!(windows) {
        r"\\?\S:\orgtree\build\fixture\run-1"
    } else {
        "/tmp/orgtree-fixture/run-1"
    };
    let root = if cfg!(windows) {
        r"\\?\S:\orgtree\build\fixture\run-1\engine"
    } else {
        "/tmp/orgtree-fixture/run-1/engine"
    };
    let frame = |payload: &[u8]| {
        let mut out = (payload.len() as u32).to_be_bytes().to_vec();
        out.extend_from_slice(payload);
        out
    };
    let valid_json = |overrides: &[(&str, Value)]| {
        let mut obj = json!({
            "v": 1,
            "case": "attachment_fails_closed_and_surviving_holder_uses_own_locator",
            "parent": parent,
            "root": root,
            "pg_port": 41234,
            "database_oid": 16384,
            "marker_hex": "11".repeat(32),
            "password_hex": "22".repeat(32),
            "setup_budget_secs": 120,
            "finish_budget_secs": 270
        });
        for (k, v) in overrides {
            obj[*k] = v.clone();
        }
        serde_json::to_vec(&obj).unwrap()
    };

    let good = frame(&valid_json(&[]));
    assert!(parse_bootstrap_frame(
        &good,
        "attachment_fails_closed_and_surviving_holder_uses_own_locator"
    )
    .is_ok());
    // Case mismatch refused (prevents cross-case bootstrap reuse).
    assert!(
        parse_bootstrap_frame(&good, "review_delayed_cancel_reply_keeps_poll_identity").is_err()
    );
    // Truncated and trailing bytes refused.
    assert!(parse_bootstrap_frame(
        &good[..good.len() - 1],
        "attachment_fails_closed_and_surviving_holder_uses_own_locator"
    )
    .is_err());
    let mut with_trailing = good.clone();
    with_trailing.push(b' ');
    assert!(parse_bootstrap_frame(
        &with_trailing,
        "attachment_fails_closed_and_surviving_holder_uses_own_locator"
    )
    .is_err());
    // Zero-length and oversized frame headers refused.
    assert!(parse_bootstrap_frame(&0u32.to_be_bytes(), "c").is_err());
    assert!(parse_bootstrap_frame(&((MAX_BOOTSTRAP_FRAME as u32) + 1).to_be_bytes(), "c").is_err());
    // Duplicate JSON keys refused.
    let dup = format!(
        r#"{{"v":1,"v":1,"case":"c","parent":{parent:?},"root":{root:?},"pg_port":41234,"database_oid":16384,"marker_hex":"{}","password_hex":"{}","setup_budget_secs":60,"finish_budget_secs":120}}"#,
        "11".repeat(32),
        "22".repeat(32)
    );
    assert!(parse_bootstrap_frame(&frame(dup.as_bytes()), "c").is_err());
    // Unknown fields, invalid ports, equal/zero secrets, bad budgets, and bad root names refused.
    let mut extra = valid_json(&[]);
    extra.pop();
    extra.extend_from_slice(br#","extra":true}"#);
    assert!(parse_bootstrap_frame(
        &frame(&extra),
        "attachment_fails_closed_and_surviving_holder_uses_own_locator"
    )
    .is_err());
    for overrides in [
        vec![("v", json!(2))],
        vec![("pg_port", json!(5432))],
        vec![("pg_port", json!(DEFAULT_HUB_PORT))],
        vec![("pg_port", json!(1024))],
        vec![("database_oid", json!(0))],
        vec![("marker_hex", json!("00".repeat(32)))],
        vec![("password_hex", json!("00".repeat(32)))],
        vec![("password_hex", json!("11".repeat(32)))],
        vec![("marker_hex", json!("AA".repeat(32)))],
        vec![("setup_budget_secs", json!(0))],
        vec![("setup_budget_secs", json!(121))],
        vec![("finish_budget_secs", json!(119))],
        vec![("finish_budget_secs", json!(271))],
        vec![("root", json!(parent))],
        vec![("root", json!("relative/engine"))],
    ] {
        assert!(
            parse_bootstrap_frame(
                &frame(&valid_json(&overrides)),
                "attachment_fails_closed_and_surviving_holder_uses_own_locator"
            )
            .is_err(),
            "expected refusal for {overrides:?}"
        );
    }
}

#[test]
#[nolog]
fn safe_cleanup_empties_children_without_removing_root() {
    struct TempDir(PathBuf);
    impl Drop for TempDir {
        #[nolog]
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    let base = std::env::temp_dir().join(format!(
        "ot-rcvr-fixture-unit-{}",
        uuid::Uuid::new_v4().simple()
    ));
    let parent = base.join("run");
    let engine = parent.join("engine");
    std::fs::create_dir_all(&engine).unwrap();
    let _cleanup = TempDir(base);
    let parent_canon = parent.canonicalize().unwrap();
    let engine_canon = engine.canonicalize().unwrap();

    // Non-empty root is refused by guard::fresh_root before DDL/connect.
    let nested = engine_canon
        .join("uploads")
        .join("acme")
        .join("@org-inbox")
        .join("incoming-1");
    std::fs::create_dir_all(&nested).unwrap();
    std::fs::write(nested.join("0.part"), b"xyz").unwrap();
    let boot = guard::Bootstrap {
        parent: parent_canon.clone(),
        root: engine_canon.clone(),
        verify_handles: Box::new(|| Ok(())),
        password: [2u8; 32],
        target: guard::Target {
            port: 41234,
            database_oid: 87,
            marker: [1u8; 32],
        },
    };
    assert!(guard::fresh_root(&boot).is_err());

    // Safe no-reparse cleanup empties child uploads while keeping `engine` intact.
    remove_children_no_reparse(&engine_canon, 0).unwrap();
    assert!(engine_canon.is_dir());
    assert!(engine_canon.read_dir().unwrap().next().is_none());
    assert!(guard::fresh_root(&boot).is_ok());
}

#[test]
#[nolog]
fn bootstrap_read_loop_bounds_whole_deadline_even_while_data_trickles() {
    let base = Instant::now();
    let timeout = Duration::from_secs(5);

    // Normal chunked delivery completing inside the deadline succeeds.
    let elapsed = std::cell::Cell::new(Duration::ZERO);
    let mut chunks = vec![b"hello ".to_vec(), b"world".to_vec()].into_iter();
    let got = read_bounded_bootstrap(
        timeout,
        || base + elapsed.get(),
        |out, remaining, _rem| {
            elapsed.set(elapsed.get() + Duration::from_millis(50));
            if let Some(chunk) = chunks.next() {
                let take = chunk.len().min(remaining);
                out.extend_from_slice(&chunk[..take]);
                Ok(PollRead::Data(take))
            } else {
                Ok(PollRead::Eof)
            }
        },
        |d| elapsed.set(elapsed.get() + d),
    )
    .unwrap();
    assert_eq!(got, b"hello world");

    // Continuous 1-byte trickle (avail > 0 every step, never Pending) still fails once deadline expires.
    let elapsed = std::cell::Cell::new(Duration::ZERO);
    let mut steps = 0usize;
    let err = read_bounded_bootstrap(
        timeout,
        || base + elapsed.get(),
        |out, _remaining, _rem| {
            steps += 1;
            out.push(b'x');
            elapsed.set(elapsed.get() + Duration::from_secs(2));
            Ok(PollRead::Data(1))
        },
        |_| panic!("sleep should not run during continuous trickle"),
    )
    .unwrap_err();
    assert!(
        err.to_string().contains("timed out"),
        "expected trickle timeout, got: {err}"
    );
    assert_eq!(steps, 3);

    // Pending loop clamps sleep to remaining budget and times out cleanly.
    let elapsed = std::cell::Cell::new(Duration::ZERO);
    let mut sleeps = Vec::new();
    let err = read_bounded_bootstrap(
        Duration::from_millis(12),
        || base + elapsed.get(),
        |_out, _remaining, _rem| Ok(PollRead::Pending),
        |d| {
            sleeps.push(d);
            elapsed.set(elapsed.get() + d);
        },
    )
    .unwrap_err();
    assert!(err.to_string().contains("timed out"));
    assert_eq!(
        sleeps,
        vec![
            Duration::from_millis(5),
            Duration::from_millis(5),
            Duration::from_millis(2),
        ]
    );

    // Oversized frame is rejected immediately before EOF.
    let err = read_bounded_bootstrap(
        timeout,
        || base,
        |out, remaining, _rem| {
            out.resize(out.len() + remaining, b'a');
            Ok(PollRead::Data(remaining))
        },
        |_| {},
    )
    .unwrap_err();
    assert!(err.to_string().contains("oversized"));

    // Slow EOF completing at/past deadline is rejected.
    let elapsed = std::cell::Cell::new(Duration::ZERO);
    let err = read_bounded_bootstrap(
        timeout,
        || base + elapsed.get(),
        |_out, _remaining, _rem| {
            elapsed.set(Duration::from_secs(6));
            Ok(PollRead::Eof)
        },
        |_| {},
    )
    .unwrap_err();
    assert!(err.to_string().contains("timed out"));
}

#[test]
#[nolog]
fn root_trust_checks_both_parent_and_engine_root() {
    let parent = Path::new("/fixture/run-1");
    let root = Path::new("/fixture/run-1/engine");

    // Both levels are checked in order when both pass.
    let mut visited = Vec::new();
    verify_root_pair_trust(parent, root, |p| {
        visited.push(p.to_path_buf());
        Ok(())
    })
    .unwrap();
    assert_eq!(visited, vec![parent.to_path_buf(), root.to_path_buf()]);

    // Untrusted parent fails closed even when engine root would pass.
    let err = verify_root_pair_trust(parent, root, |p| {
        if p == parent {
            Err("others can write parent".into())
        } else {
            Ok(())
        }
    })
    .unwrap_err();
    assert!(err.to_string().contains("untrusted fixture parent"));

    // Untrusted engine root fails closed even when parent passes.
    let err = verify_root_pair_trust(parent, root, |p| {
        if p == root {
            Err("others can write root".into())
        } else {
            Ok(())
        }
    })
    .unwrap_err();
    assert!(err.to_string().contains("untrusted fixture root"));
}

#[tokio::test]
#[nolog]
async fn drive_guarded_run_joins_hubs_before_cleanup_and_never_repolls_driver() {
    use std::sync::atomic::AtomicUsize;

    struct NoRepollDriver {
        rx: tokio::sync::oneshot::Receiver<std::result::Result<(), String>>,
        completed: Arc<AtomicBool>,
        repolls: Arc<AtomicUsize>,
        events: Arc<std::sync::Mutex<Vec<&'static str>>>,
    }

    impl Future for NoRepollDriver {
        type Output = std::result::Result<(), String>;

        #[nolog]
        fn poll(
            mut self: std::pin::Pin<&mut Self>,
            cx: &mut std::task::Context<'_>,
        ) -> std::task::Poll<Self::Output> {
            if self.completed.load(Ordering::SeqCst) {
                self.repolls.fetch_add(1, Ordering::SeqCst);
                panic!("observer DB driver repolled after completion");
            }
            match std::pin::Pin::new(&mut self.rx).poll(cx) {
                std::task::Poll::Ready(res) => {
                    self.completed.store(true, Ordering::SeqCst);
                    self.events.lock().unwrap().push("driver-done");
                    match res {
                        Ok(v) => std::task::Poll::Ready(v),
                        Err(_) => std::task::Poll::Ready(Ok(())),
                    }
                }
                std::task::Poll::Pending => std::task::Poll::Pending,
            }
        }
    }

    #[nolog]
    fn mk_hub_task(
        name: &'static str,
        tag: &'static str,
        events: Arc<std::sync::Mutex<Vec<&'static str>>>,
    ) -> hub::BoundedHubTask {
        let stop = CancellationToken::new();
        let stop_child = stop.clone();
        let handle = tokio::spawn(async move {
            stop_child.cancelled().await;
            tokio::task::yield_now().await;
            events.lock().unwrap().push(tag);
            Ok(())
        });
        hub::BoundedHubTask::from_parts_for_test(name, Vec::new(), stop, handle)
    }

    // 0. Clean passing run: joins all hubs, drains driver once, cleans roots last.
    {
        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let repolls = Arc::new(AtomicUsize::new(0));
        let (tx, rx) = tokio::sync::oneshot::channel();
        let driver = NoRepollDriver {
            rx,
            completed: Arc::new(AtomicBool::new(false)),
            repolls: repolls.clone(),
            events: events.clone(),
        };
        let teardown = Arc::new(std::sync::Mutex::new(TeardownState::new()));
        let td_work = teardown.clone();
        let ev_work = events.clone();
        let ev_clean = events.clone();
        drive_guarded_run(
            "clean-pass",
            driver,
            teardown,
            async move {
                let _keep_client_alive = tx;
                td_work.lock().unwrap().register_hub_task(mk_hub_task(
                    "h1",
                    "h1-joined",
                    ev_work.clone(),
                ));
                td_work
                    .lock()
                    .unwrap()
                    .register_hub_task(mk_hub_task("h2", "h2-joined", ev_work));
                Ok(())
            },
            || {
                ev_clean.lock().unwrap().push("roots-cleaned");
                Ok(())
            },
        )
        .await
        .unwrap();
        assert_eq!(repolls.load(Ordering::SeqCst), 0);
        assert_eq!(
            *events.lock().unwrap(),
            vec!["h1-joined", "h2-joined", "driver-done", "roots-cleaned"]
        );
    }

    // 1. Early DB driver completion: never repolls completed driver; joins all hubs before cleanup.
    {
        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let repolls = Arc::new(AtomicUsize::new(0));
        let (tx, rx) = tokio::sync::oneshot::channel();
        let driver = NoRepollDriver {
            rx,
            completed: Arc::new(AtomicBool::new(false)),
            repolls: repolls.clone(),
            events: events.clone(),
        };
        let teardown = Arc::new(std::sync::Mutex::new(TeardownState::new()));
        let td_work = teardown.clone();
        let ev_work = events.clone();
        let ev_clean = events.clone();
        let err = drive_guarded_run(
            "early-disconnect",
            driver,
            teardown,
            async move {
                td_work.lock().unwrap().register_hub_task(mk_hub_task(
                    "h1",
                    "h1-joined",
                    ev_work.clone(),
                ));
                td_work
                    .lock()
                    .unwrap()
                    .register_hub_task(mk_hub_task("h2", "h2-joined", ev_work));
                let _ = tx.send(Ok(()));
                std::future::pending::<()>().await;
                Ok(())
            },
            || {
                ev_clean.lock().unwrap().push("roots-cleaned");
                Ok(())
            },
        )
        .await
        .unwrap_err();
        assert!(err.to_string().contains("ended early"));
        assert_eq!(repolls.load(Ordering::SeqCst), 0);
        assert_eq!(
            *events.lock().unwrap(),
            vec!["driver-done", "h1-joined", "h2-joined", "roots-cleaned"]
        );
    }

    // 2. Finish timeout drops cancellable body future; external teardown still joins hubs before cleanup.
    {
        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let repolls = Arc::new(AtomicUsize::new(0));
        let (tx, rx) = tokio::sync::oneshot::channel();
        let driver = NoRepollDriver {
            rx,
            completed: Arc::new(AtomicBool::new(false)),
            repolls: repolls.clone(),
            events: events.clone(),
        };
        let teardown = Arc::new(std::sync::Mutex::new(TeardownState::new()));
        let td_work = teardown.clone();
        let ev_work = events.clone();
        let ev_clean = events.clone();
        let err = drive_guarded_run(
            "timeout-case",
            driver,
            teardown,
            async move {
                let _keep_client_alive = tx;
                td_work.lock().unwrap().register_hub_task(mk_hub_task(
                    "h1",
                    "h1-joined",
                    ev_work.clone(),
                ));
                td_work
                    .lock()
                    .unwrap()
                    .register_hub_task(mk_hub_task("h2", "h2-joined", ev_work));
                let _ =
                    tokio::time::timeout(Duration::from_millis(20), std::future::pending::<()>())
                        .await
                        .map_err(|_| anyhow::anyhow!("exceeded finish_by deadline"))?;
                Ok(())
            },
            || {
                ev_clean.lock().unwrap().push("roots-cleaned");
                Ok(())
            },
        )
        .await
        .unwrap_err();
        assert!(err.to_string().contains("finish_by deadline"));
        assert_eq!(repolls.load(Ordering::SeqCst), 0);
        assert_eq!(
            *events.lock().unwrap(),
            vec!["h1-joined", "h2-joined", "driver-done", "roots-cleaned"]
        );
    }

    // 3. Panic inside body is caught; hubs still join before cleanup.
    {
        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let (tx, rx) = tokio::sync::oneshot::channel();
        let driver = NoRepollDriver {
            rx,
            completed: Arc::new(AtomicBool::new(false)),
            repolls: Arc::new(AtomicUsize::new(0)),
            events: events.clone(),
        };
        let teardown = Arc::new(std::sync::Mutex::new(TeardownState::new()));
        let td_work = teardown.clone();
        let ev_work = events.clone();
        let ev_clean = events.clone();
        let err = drive_guarded_run(
            "panic-case",
            driver,
            teardown,
            async move {
                let _keep_client_alive = tx;
                td_work
                    .lock()
                    .unwrap()
                    .register_hub_task(mk_hub_task("h1", "h1-joined", ev_work));
                panic!("body boom")
            },
            || {
                ev_clean.lock().unwrap().push("roots-cleaned");
                Ok(())
            },
        )
        .await
        .unwrap_err();
        assert!(err.to_string().contains("panicked: body boom"));
        assert_eq!(
            *events.lock().unwrap(),
            vec!["h1-joined", "driver-done", "roots-cleaned"]
        );
    }

    // 4. Hub accept task JoinError is propagated as teardown failure on an otherwise passing run.
    {
        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let (tx, rx) = tokio::sync::oneshot::channel();
        let driver = NoRepollDriver {
            rx,
            completed: Arc::new(AtomicBool::new(false)),
            repolls: Arc::new(AtomicUsize::new(0)),
            events: events.clone(),
        };
        let teardown = Arc::new(std::sync::Mutex::new(TeardownState::new()));
        let td_work = teardown.clone();
        let ev_clean = events.clone();
        let err = drive_guarded_run(
            "join-error-case",
            driver,
            teardown,
            async move {
                let _keep_client_alive = tx;
                let stop = CancellationToken::new();
                let bad_task = hub::BoundedHubTask::from_parts_for_test(
                    "h1",
                    Vec::new(),
                    stop,
                    tokio::spawn(async { panic!("accept panic") }),
                );
                td_work.lock().unwrap().register_hub_task(bad_task);
                Ok(())
            },
            || {
                ev_clean.lock().unwrap().push("roots-cleaned");
                Ok(())
            },
        )
        .await
        .unwrap_err();
        assert!(err.to_string().contains("accept task join failed"));
        assert_eq!(
            *events.lock().unwrap(),
            vec!["driver-done", "roots-cleaned"]
        );
    }

    // 5. Post-join hub violations fail an otherwise passing run.
    {
        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let (tx, rx) = tokio::sync::oneshot::channel();
        let driver = NoRepollDriver {
            rx,
            completed: Arc::new(AtomicBool::new(false)),
            repolls: Arc::new(AtomicUsize::new(0)),
            events: events.clone(),
        };
        let teardown = Arc::new(std::sync::Mutex::new(TeardownState::new()));
        let td_work = teardown.clone();
        let ev_clean = events.clone();
        let err = drive_guarded_run(
            "violation-case",
            driver,
            teardown,
            async move {
                let _keep_client_alive = tx;
                let stop = CancellationToken::new();
                let stop_child = stop.clone();
                let violated = hub::BoundedHubTask::from_parts_for_test(
                    "h1",
                    vec!["unexpected hub route".into()],
                    stop,
                    tokio::spawn(async move {
                        stop_child.cancelled().await;
                        Ok(())
                    }),
                );
                td_work.lock().unwrap().register_hub_task(violated);
                Ok(())
            },
            || {
                ev_clean.lock().unwrap().push("roots-cleaned");
                Ok(())
            },
        )
        .await
        .unwrap_err();
        assert!(err.to_string().contains("violations: unexpected hub route"));
        assert_eq!(
            *events.lock().unwrap(),
            vec!["driver-done", "roots-cleaned"]
        );
    }
}
