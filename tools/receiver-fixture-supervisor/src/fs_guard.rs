//! Owned directory pinning, ACL/owner trust checks, exclusive per-run root
//! creation, regular-file hashing, and verified bottom-up no-reparse cleanup.
//!
//! Mirrors `engine/rs/orgtree-engine/src/data_location.rs` (`verify_directory_trust`)
//! and `engine/rs/orgtree-engine/src/net/receiver_fixture/mod.rs` (`OwnedRoots`).

use anyhow::{bail, ensure, Context, Result};
use sha2::{Digest, Sha256};
use std::ffi::OsStr;
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};

const MAX_CLEAN_DEPTH: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg(windows)]
pub(crate) struct FileId {
    volume: u32,
    index: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg(unix)]
pub(crate) struct FileId {
    dev: u64,
    ino: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg(not(any(windows, unix)))]
pub(crate) struct FileId;

#[cfg(windows)]
pub(crate) fn is_drive_root(folder: &Path) -> bool {
    let text = folder.as_os_str().to_string_lossy();
    let plain = text.strip_prefix(r"\\?\").unwrap_or(&text);
    let mut chars = plain.chars();
    matches!(
        (chars.next(), chars.next(), chars.next(), chars.next()),
        (Some(letter), Some(':'), Some('\\' | '/'), None) if letter.is_ascii_alphabetic()
    )
}

pub(crate) fn plain_directory(dir: &Path) -> Result<()> {
    let meta = std::fs::symlink_metadata(dir)
        .with_context(|| format!("could not stat directory {}", dir.display()))?;
    ensure!(
        meta.is_dir() && !meta.file_type().is_symlink(),
        "path is not a plain directory: {}",
        dir.display()
    );
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if !is_drive_root(dir) {
            ensure!(
                meta.file_attributes() & (0x400 | 0x1000 | 0x40000 | 0x400000) == 0,
                "directory has reparse point or placeholder attribute: {}",
                dir.display()
            );
        }
    }
    Ok(())
}

pub(crate) fn plain_regular_file(file: &Path) -> Result<u64> {
    let meta = std::fs::symlink_metadata(file)
        .with_context(|| format!("could not stat file {}", file.display()))?;
    ensure!(
        meta.is_file() && !meta.file_type().is_symlink(),
        "path is not a plain regular file: {}",
        file.display()
    );
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        ensure!(
            meta.file_attributes() & (0x400 | 0x1000 | 0x40000 | 0x400000) == 0,
            "file has reparse point or placeholder attribute: {}",
            file.display()
        );
    }
    Ok(meta.len())
}

pub(crate) fn check_ancestors_plain(dir: &Path) -> Result<()> {
    ensure!(
        dir.is_absolute(),
        "path must be absolute: {}",
        dir.display()
    );
    ensure!(
        !dir.components().any(|c| matches!(c, Component::ParentDir)),
        "path traversal refused: {}",
        dir.display()
    );
    for ancestor in dir.ancestors() {
        plain_directory(ancestor)?;
    }
    Ok(())
}

pub(crate) fn strip_verbatim_prefix(canonical: &Path) -> Result<PathBuf> {
    let text = canonical
        .to_str()
        .context("canonical path is not valid UTF-8")?;
    ensure!(
        !text.starts_with(r"\\?\UNC\"),
        "UNC network paths are refused: {text}"
    );
    let plain = PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(text));
    ensure!(
        plain.is_absolute(),
        "stripped path is not absolute: {}",
        plain.display()
    );
    Ok(plain)
}

pub(crate) fn hash_regular_file(path: &Path) -> Result<(PathBuf, u64, String)> {
    ensure!(
        path.is_absolute(),
        "file path must be absolute: {}",
        path.display()
    );
    ensure!(
        !path.components().any(|c| matches!(c, Component::ParentDir)),
        "file path traversal refused: {}",
        path.display()
    );
    let parent = path
        .parent()
        .with_context(|| format!("file has no parent directory: {}", path.display()))?;
    check_ancestors_plain(parent)?;
    let expected_len = plain_regular_file(path)?;
    let canonical = path
        .canonicalize()
        .with_context(|| format!("could not canonicalize {}", path.display()))?;
    let mut f = File::open(&canonical)
        .with_context(|| format!("could not open {}", canonical.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    let mut total = 0u64;
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        total = total.saturating_add(n as u64);
    }
    ensure!(
        total == expected_len,
        "file size changed while hashing {}",
        canonical.display()
    );
    Ok((canonical, total, hex::encode(hasher.finalize())))
}

#[cfg(windows)]
mod win_trust {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;

    use windows_sys::Win32::Foundation::{CloseHandle, LocalFree, HANDLE};
    use windows_sys::Win32::Security::Authorization::{
        ConvertStringSidToSidW, GetNamedSecurityInfoW, SE_FILE_OBJECT,
    };
    use windows_sys::Win32::Security::{
        EqualSid, GetAce, GetTokenInformation, TokenUser, ACCESS_ALLOWED_ACE, ACE_HEADER, ACL,
        DACL_SECURITY_INFORMATION, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID,
        SID_AND_ATTRIBUTES, TOKEN_QUERY,
    };
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    // Exact masks from `engine/rs/orgtree-engine/src/data_location.rs`.
    const WRITE_MASK: u32 = 0x116 | 0x40 | 0x10000 | 0x40000 | 0x80000 | 0x1000_0000 | 0x4000_0000;
    const REPLACE_MASK: u32 = 0x10000 | 0x40 | 0x40000 | 0x80000 | 0x1000_0000;
    const ROOT_MASK: u32 = 0x40 | 0x40000 | 0x80000 | 0x1000_0000;
    const INHERIT_ONLY_ACE: u8 = 0x08;
    const ACCESS_ALLOWED_ACE_TYPE: u8 = 0;

    struct LocalMem(*mut c_void);
    impl Drop for LocalMem {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe { LocalFree(self.0) };
            }
        }
    }

    struct Sid(PSID);
    impl Drop for Sid {
        fn drop(&mut self) {
            unsafe { LocalFree(self.0) };
        }
    }

    struct SidBuf(Vec<u8>);
    impl SidBuf {
        fn as_ptr(&self) -> *mut c_void {
            unsafe { (*(self.0.as_ptr() as *const SID_AND_ATTRIBUTES)).Sid }
        }
    }

    fn ancestor_mask(folder: &Path) -> u32 {
        if super::is_drive_root(folder) {
            ROOT_MASK
        } else {
            REPLACE_MASK
        }
    }

    pub(super) fn verify_dir(dir: &Path) -> std::result::Result<(), &'static str> {
        unsafe {
            let me = current_sid().ok_or("this account's SID could not be read")?;
            let system = sid("S-1-5-18").ok_or("SID")?;
            let admins = sid("S-1-5-32-544").ok_or("SID")?;
            let creator = sid("S-1-3-0").ok_or("SID")?;
            let me_ptr = me.as_ptr() as PSID;
            let allowed = [me_ptr, system.0, admins.0, creator.0];

            let (owner, dacl, _sd) =
                security(dir).ok_or("directory permissions could not be read")?;
            if owner.is_null()
                || !(EqualSid(owner, me_ptr) != 0
                    || EqualSid(owner, system.0) != 0
                    || EqualSid(owner, admins.0) != 0)
            {
                return Err("directory is not owned by this account");
            }
            if foreign_writer(dacl, &allowed, WRITE_MASK) {
                return Err("others can write the directory");
            }

            let mut up = dir.parent();
            while let Some(a) = up {
                let (_, dacl, _sd) =
                    security(a).ok_or("an ancestor directory's permissions could not be read")?;
                if foreign_writer(dacl, &allowed, ancestor_mask(a)) {
                    return Err("others can replace an ancestor directory");
                }
                up = a.parent();
            }
            Ok(())
        }
    }

    unsafe fn security(p: &Path) -> Option<(PSID, *mut ACL, LocalMem)> {
        let w: Vec<u16> = p
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let mut owner: PSID = std::ptr::null_mut();
        let mut dacl: *mut ACL = std::ptr::null_mut();
        let mut sd: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
        let rc = GetNamedSecurityInfoW(
            w.as_ptr(),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
            &mut owner,
            std::ptr::null_mut(),
            &mut dacl,
            std::ptr::null_mut(),
            &mut sd,
        );
        (rc == 0).then(|| (owner, dacl, LocalMem(sd)))
    }

    unsafe fn foreign_writer(dacl: *mut ACL, allowed: &[PSID], mask: u32) -> bool {
        if dacl.is_null() {
            return true;
        }
        for i in 0..(*dacl).AceCount as u32 {
            let mut ace: *mut c_void = std::ptr::null_mut();
            if GetAce(dacl, i, &mut ace) == 0 {
                return true;
            }
            let header = &*(ace as *const ACE_HEADER);
            if header.AceType != ACCESS_ALLOWED_ACE_TYPE || header.AceFlags & INHERIT_ONLY_ACE != 0
            {
                continue;
            }
            let allow = &*(ace as *const ACCESS_ALLOWED_ACE);
            let who = &allow.SidStart as *const u32 as PSID;
            if allowed.iter().any(|a| EqualSid(who, *a) != 0) {
                continue;
            }
            if allow.Mask & mask != 0 {
                return true;
            }
        }
        false
    }

    unsafe fn sid(text: &str) -> Option<Sid> {
        let w: Vec<u16> = std::ffi::OsStr::new(text)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let mut p: PSID = std::ptr::null_mut();
        (ConvertStringSidToSidW(w.as_ptr(), &mut p) != 0).then_some(Sid(p))
    }

    unsafe fn current_sid() -> Option<SidBuf> {
        let mut t: HANDLE = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut t) == 0 {
            return None;
        }
        let mut size = 0u32;
        GetTokenInformation(t, TokenUser, std::ptr::null_mut(), 0, &mut size);
        let mut buf = vec![0u8; size.max(1) as usize];
        let ok = size != 0
            && GetTokenInformation(
                t,
                TokenUser,
                buf.as_mut_ptr() as *mut c_void,
                size,
                &mut size,
            ) != 0;
        CloseHandle(t);
        ok.then_some(SidBuf(buf))
    }
}

pub(crate) fn verify_directory_trust(dir: &Path) -> Result<()> {
    check_ancestors_plain(dir)?;
    #[cfg(windows)]
    {
        win_trust::verify_dir(dir)
            .map_err(|e| anyhow::anyhow!("untrusted directory {}: {e}", dir.display()))?;
        Ok(())
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let uid = unsafe { libc::getuid() };
        let euid = unsafe { libc::geteuid() };
        ensure!(uid == euid, "refusing directory while running setuid");
        let meta = std::fs::symlink_metadata(dir)?;
        ensure!(meta.is_dir() && !meta.file_type().is_symlink());
        ensure!(
            meta.uid() == uid || meta.uid() == 0,
            "directory {} is not owned by this account",
            dir.display()
        );
        ensure!(
            (meta.mode() & 0o022) == 0,
            "directory {} is writable by group or others",
            dir.display()
        );
        for ancestor in dir.ancestors().skip(1) {
            let am = std::fs::symlink_metadata(ancestor)?;
            ensure!(am.is_dir() && !am.file_type().is_symlink());
            let sticky = (am.mode() & 0o1000) != 0;
            ensure!(
                am.uid() == uid || am.uid() == 0,
                "ancestor {} is not owned by this account or root",
                ancestor.display()
            );
            if !sticky {
                ensure!(
                    (am.mode() & 0o022) == 0,
                    "non-sticky ancestor {} is writable by group or others",
                    ancestor.display()
                );
            }
        }
        Ok(())
    }
    #[cfg(not(any(windows, unix)))]
    {
        bail!("unsupported platform for directory trust verification");
    }
}

#[cfg(windows)]
pub(crate) fn query_pinned_dir(file: &File, expected: &Path) -> Result<FileId> {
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
        "pinned directory handle is not a disk directory"
    );
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    if unsafe { GetFileInformationByHandle(handle, &mut info) } == 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    ensure!(
        info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0
            && info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT == 0,
        "pinned directory handle is not a plain directory"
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
            ensure!(n < 32_768, "pinned directory path too long");
            buf.resize(n + 1, 0);
            continue;
        }
        let actual = PathBuf::from(String::from_utf16(&buf[..n])?);
        ensure!(
            actual == expected,
            "pinned directory path drifted from {}",
            expected.display()
        );
        break;
    }
    Ok(FileId {
        volume: info.dwVolumeSerialNumber,
        index: ((info.nFileIndexHigh as u64) << 32) | u64::from(info.nFileIndexLow),
    })
}

#[cfg(windows)]
pub(crate) fn open_pinned_dir(path: &Path) -> Result<(File, FileId)> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ, FILE_SHARE_WRITE,
    };

    let file = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
        .with_context(|| format!("could not pin directory {}", path.display()))?;
    let id = query_pinned_dir(&file, path)?;
    Ok((file, id))
}

#[cfg(unix)]
pub(crate) fn query_pinned_dir(file: &File, _expected: &Path) -> Result<FileId> {
    use std::os::unix::fs::MetadataExt;
    let uid = unsafe { libc::getuid() };
    let euid = unsafe { libc::geteuid() };
    ensure!(uid == euid, "refusing directory while running setuid");
    let meta = file.metadata()?;
    ensure!(meta.is_dir(), "pinned handle is not a directory");
    ensure!(
        meta.uid() == uid || meta.uid() == 0,
        "pinned directory is not owned by this account"
    );
    ensure!(
        (meta.mode() & 0o022) == 0,
        "pinned directory is writable by group or others"
    );
    Ok(FileId {
        dev: meta.dev(),
        ino: meta.ino(),
    })
}

#[cfg(unix)]
pub(crate) fn open_pinned_dir(path: &Path) -> Result<(File, FileId)> {
    use std::os::unix::fs::OpenOptionsExt;
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(path)
        .with_context(|| format!("could not pin directory {}", path.display()))?;
    let id = query_pinned_dir(&file, path)?;
    Ok((file, id))
}

#[cfg(not(any(windows, unix)))]
pub(crate) fn query_pinned_dir(_file: &File, _expected: &Path) -> Result<FileId> {
    bail!("unsupported platform")
}

#[cfg(not(any(windows, unix)))]
pub(crate) fn open_pinned_dir(_path: &Path) -> Result<(File, FileId)> {
    bail!("unsupported platform")
}

pub(crate) struct OwnedDir {
    pub(crate) canonical: PathBuf,
    handle: File,
    id: FileId,
}

impl OwnedDir {
    pub(crate) fn open_existing_verified(path: &Path) -> Result<Self> {
        check_ancestors_plain(path)?;
        let canonical = path
            .canonicalize()
            .with_context(|| format!("could not canonicalize {}", path.display()))?;
        check_ancestors_plain(&canonical)?;
        let (handle, id) = open_pinned_dir(&canonical)?;
        verify_directory_trust(&canonical)?;
        let out = Self {
            canonical,
            handle,
            id,
        };
        out.verify_live()?;
        Ok(out)
    }

    /// Exclusively create one fresh empty child directory directly under `parent`.
    /// Never reuses a pre-existing directory.
    pub(crate) fn create_exclusive_child(parent: &OwnedDir, name: &str) -> Result<Self> {
        ensure!(
            !name.is_empty()
                && !name.contains(['/', '\\', '\0', ':'])
                && name != "."
                && name != "..",
            "invalid exclusive child directory name: {name}"
        );
        parent.verify_live()?;
        let child_path = parent.canonical.join(name);
        std::fs::create_dir(&child_path).with_context(|| {
            format!(
                "exclusive directory creation failed for {}",
                child_path.display()
            )
        })?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&child_path, std::fs::Permissions::from_mode(0o700))?;
        }
        let child = Self::open_existing_verified(&child_path)?;
        ensure!(
            child.canonical.parent() == Some(parent.canonical.as_path())
                && child.canonical.file_name() == Some(OsStr::new(name)),
            "created directory escaped expected parent"
        );
        ensure!(
            child.is_empty()?,
            "freshly created exclusive directory is not empty: {}",
            child.canonical.display()
        );
        Ok(child)
    }

    pub(crate) fn id(&self) -> FileId {
        self.id
    }

    pub(crate) fn is_empty(&self) -> Result<bool> {
        self.verify_live()?;
        Ok(std::fs::read_dir(&self.canonical)?.next().is_none())
    }

    pub(crate) fn plain_dos_path(&self) -> Result<PathBuf> {
        let plain = strip_verbatim_prefix(&self.canonical)?;
        ensure!(
            plain.canonicalize()? == self.canonical,
            "DOS path {} no longer resolves to pinned {}",
            plain.display(),
            self.canonical.display()
        );
        Ok(plain)
    }

    pub(crate) fn verify_live(&self) -> Result<()> {
        check_ancestors_plain(&self.canonical)?;
        ensure!(
            self.canonical.canonicalize()? == self.canonical,
            "directory canonical path changed: {}",
            self.canonical.display()
        );
        verify_directory_trust(&self.canonical)?;
        let retained = query_pinned_dir(&self.handle, &self.canonical)?;
        ensure!(
            retained == self.id,
            "retained directory identity changed: {}",
            self.canonical.display()
        );
        let (_live_handle, live_id) = open_pinned_dir(&self.canonical)?;
        ensure!(
            live_id == self.id,
            "live directory identity changed: {}",
            self.canonical.display()
        );
        Ok(())
    }

    pub(crate) fn clean_children_verified(&self) -> Result<()> {
        self.verify_live()?;
        remove_children_no_reparse(&self.canonical, 0)?;
        self.verify_live()?;
        ensure!(
            std::fs::read_dir(&self.canonical)?.next().is_none(),
            "directory not empty after child cleanup: {}",
            self.canonical.display()
        );
        Ok(())
    }

    /// Verify identity & trust, remove remaining children without following
    /// links, release the pinned handle at the last instant, and remove the
    /// directory itself. If any verification fails, preserves the path.
    pub(crate) fn into_verified_remove(self) -> Result<()> {
        self.clean_children_verified()?;
        let canonical = self.canonical.clone();
        drop(self.handle);
        std::fs::remove_dir(&canonical).with_context(|| {
            format!(
                "could not remove verified directory {}",
                canonical.display()
            )
        })?;
        Ok(())
    }
}

/// Atomically create a brand-new regular file inside a trusted, link-free
/// parent directory (`create_new(true)` / `O_CREAT | O_EXCL`, mode `0600` on
/// Unix). Refuses path traversal or overwriting any existing entry/link.
pub(crate) fn write_exclusive_new_file(path: &Path, bytes: &[u8]) -> Result<()> {
    ensure!(
        path.is_absolute(),
        "output file path must be absolute: {}",
        path.display()
    );
    ensure!(
        !path.components().any(|c| matches!(c, Component::ParentDir)),
        "output file path traversal refused: {}",
        path.display()
    );
    let parent = path
        .parent()
        .with_context(|| format!("output file has no parent directory: {}", path.display()))?;
    verify_directory_trust(parent)?;
    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut file = opts
        .open(path)
        .with_context(|| format!("could not exclusively create {}", path.display()))?;
    file.write_all(bytes)?;
    file.sync_all()?;
    Ok(())
}

pub(crate) fn remove_children_no_reparse(dir: &Path, depth: usize) -> Result<()> {
    ensure!(depth <= MAX_CLEAN_DEPTH, "cleanup directory depth exceeded");
    plain_directory(dir)?;
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let meta = std::fs::symlink_metadata(&path)?;
        ensure!(
            !meta.file_type().is_symlink(),
            "refusing symlink during cleanup: {}",
            path.display()
        );
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            ensure!(
                meta.file_attributes() & (0x400 | 0x1000 | 0x40000 | 0x400000) == 0,
                "refusing reparse point or placeholder during cleanup: {}",
                path.display()
            );
        }
        if meta.is_dir() {
            remove_children_no_reparse(&path, depth + 1)?;
            std::fs::remove_dir(&path)?;
        } else if meta.is_file() {
            if meta.permissions().readonly() {
                let mut perms = meta.permissions();
                perms.set_readonly(false);
                let _ = std::fs::set_permissions(&path, perms);
            }
            std::fs::remove_file(&path)?;
        } else {
            bail!(
                "refusing special filesystem entry during cleanup: {}",
                path.display()
            );
        }
    }
    Ok(())
}

/// Exclusive per-invocation directory tree owned by the supervisor:
/// `<work-root>/run-<rand>/{engine, pg/{data, log, tmp, secrets}}`.
pub(crate) struct ExclusiveRunRoots {
    pub(crate) parent: OwnedDir,
    pub(crate) engine: OwnedDir,
    pub(crate) pg: OwnedDir,
    pub(crate) pg_data: OwnedDir,
    pub(crate) pg_log: OwnedDir,
    pub(crate) pg_tmp: OwnedDir,
    pub(crate) pg_secrets: OwnedDir,
}

impl ExclusiveRunRoots {
    pub(crate) fn create_under(work_root: &Path, run_id: &str) -> Result<Self> {
        let base = OwnedDir::open_existing_verified(work_root)
            .context("work_root must exist as a trusted, link-free private directory")?;
        let parent = OwnedDir::create_exclusive_child(&base, run_id)?;
        let engine = OwnedDir::create_exclusive_child(&parent, "engine")?;
        let pg = OwnedDir::create_exclusive_child(&parent, "pg")?;
        let pg_data = OwnedDir::create_exclusive_child(&pg, "data")?;
        let pg_log = OwnedDir::create_exclusive_child(&pg, "log")?;
        let pg_tmp = OwnedDir::create_exclusive_child(&pg, "tmp")?;
        let pg_secrets = OwnedDir::create_exclusive_child(&pg, "secrets")?;
        let roots = Self {
            parent,
            engine,
            pg,
            pg_data,
            pg_log,
            pg_tmp,
            pg_secrets,
        };
        roots.verify_all_live()?;
        Ok(roots)
    }

    pub(crate) fn verify_all_live(&self) -> Result<()> {
        self.parent.verify_live()?;
        self.engine.verify_live()?;
        self.pg.verify_live()?;
        self.pg_data.verify_live()?;
        self.pg_log.verify_live()?;
        self.pg_tmp.verify_live()?;
        self.pg_secrets.verify_live()?;
        Ok(())
    }

    /// Clean ONLY this invocation's verified directories bottom-up.
    /// Never scans siblings or parent directories; preserves any suspect path on error.
    pub(crate) fn verify_and_cleanup(self) -> Result<()> {
        self.verify_all_live()?;
        self.pg_secrets.into_verified_remove()?;
        self.pg_tmp.into_verified_remove()?;
        self.pg_log.into_verified_remove()?;
        self.pg_data.into_verified_remove()?;
        self.pg.into_verified_remove()?;
        self.engine.into_verified_remove()?;
        self.parent.into_verified_remove()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exclusive_run_roots_create_verify_and_remove_cleanly() {
        let base = std::env::temp_dir().join(format!(
            "ot-sup-fs-unit-{}",
            hex::encode(rand::random::<[u8; 8]>())
        ));
        std::fs::create_dir(&base).unwrap();
        let run_id = format!("run-{}", hex::encode(rand::random::<[u8; 8]>()));
        let roots = ExclusiveRunRoots::create_under(&base, &run_id).unwrap();
        let run_path = roots.parent.canonical.clone();
        assert!(roots.engine.is_empty().unwrap());
        assert!(roots.pg_data.is_empty().unwrap());

        // Creating the exact same exclusive run_id again must fail closed.
        assert!(ExclusiveRunRoots::create_under(&base, &run_id).is_err());

        // Write nested disposable files inside engine & pg_tmp, verify full cleanup.
        let nested = roots.engine.canonical.join("uploads").join("sub");
        std::fs::create_dir_all(&nested).unwrap();
        std::fs::write(nested.join("f.bin"), b"test").unwrap();
        std::fs::write(roots.pg_tmp.canonical.join("t.tmp"), b"tmp").unwrap();

        roots.verify_and_cleanup().unwrap();
        assert!(!run_path.exists());
        assert!(base.is_dir());
        std::fs::remove_dir(&base).unwrap();
    }

    #[test]
    fn strip_verbatim_refuses_unc_paths() {
        assert!(strip_verbatim_prefix(Path::new(r"\\?\UNC\server\share\dir")).is_err());
        let sample = if cfg!(windows) {
            r"\\?\C:\Windows"
        } else {
            "/tmp"
        };
        let stripped = strip_verbatim_prefix(Path::new(sample)).unwrap();
        assert!(stripped.is_absolute());
        assert!(!stripped.to_string_lossy().starts_with(r"\\?\"));
    }
}
