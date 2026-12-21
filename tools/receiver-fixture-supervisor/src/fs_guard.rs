//! Owned directory and read-only file pinning, two-pass ACL/owner trust checks,
//! exclusive per-run root creation, single-handle hashing, secret zeroization,
//! and verified bottom-up no-reparse cleanup (Windows-only, matching the
//! approved local Windows x64 PostgreSQL 18.6-4 pin).
//!
//! Mirrors `engine/rs/orgtree-engine/src/data_location.rs` (`verify_directory_trust`)
//! and `engine/rs/orgtree-engine/src/net/receiver_fixture/mod.rs` (`OwnedRoots`).

use anyhow::{bail, ensure, Context, Result};
use sha2::{Digest, Sha256};
use std::ffi::OsStr;
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{compiler_fence, Ordering};
use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::Storage::FileSystem::{
    GetFileInformationByHandle, GetFileType, GetFinalPathNameByHandleW, BY_HANDLE_FILE_INFORMATION,
    FILE_ATTRIBUTE_DIRECTORY, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
    FILE_NAME_NORMALIZED, FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_TYPE_DISK, VOLUME_NAME_DOS,
};

const MAX_CLEAN_DEPTH: usize = 16;
const DISALLOWED_ATTRS: u32 = 0x400 | 0x1000 | 0x40000 | 0x400000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FileId {
    volume: u32,
    index: u64,
}

/// Volatile secret wipe with compiler barrier so dead-store elimination cannot
/// remove zeroization of passwords, nonces, SQL strings, or bootstrap frames.
pub(crate) fn zeroize_bytes(buf: &mut [u8]) {
    for b in buf.iter_mut() {
        unsafe {
            std::ptr::write_volatile(b, 0);
        }
    }
    compiler_fence(Ordering::SeqCst);
}

/// Volatile wipe of an owned UTF-8 `String` (zeros are valid UTF-8) before drop.
pub(crate) fn zeroize_string(s: &mut String) {
    unsafe {
        zeroize_bytes(s.as_bytes_mut());
    }
    s.clear();
}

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
    if !is_drive_root(dir) {
        ensure!(
            meta.file_attributes() & DISALLOWED_ATTRS == 0,
            "directory has reparse point or placeholder attribute: {}",
            dir.display()
        );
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
    ensure!(
        meta.file_attributes() & DISALLOWED_ATTRS == 0,
        "file has reparse point or placeholder attribute: {}",
        file.display()
    );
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

/// Two-pass directory trust check matching `data_location::verify_directory_trust`:
/// verifies plain ancestors and owner/DACL on BOTH the requested path and its
/// canonicalized target.
pub(crate) fn verify_directory_trust(dir: &Path) -> Result<()> {
    check_ancestors_plain(dir)?;
    win_trust::verify_dir(dir)
        .map_err(|e| anyhow::anyhow!("untrusted directory {}: {e}", dir.display()))?;
    let real = dir
        .canonicalize()
        .with_context(|| format!("could not canonicalize {}", dir.display()))?;
    check_ancestors_plain(&real)?;
    win_trust::verify_dir(&real)
        .map_err(|e| anyhow::anyhow!("untrusted canonical directory {}: {e}", real.display()))?;
    Ok(())
}

fn query_pinned_handle(file: &File, expected: &Path, expect_dir: bool) -> Result<(FileId, u64)> {
    let handle = file.as_raw_handle() as HANDLE;
    ensure!(
        unsafe { GetFileType(handle) } == FILE_TYPE_DISK,
        "pinned handle is not a disk object: {}",
        expected.display()
    );
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    if unsafe { GetFileInformationByHandle(handle, &mut info) } == 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    let is_dir = (info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY) != 0;
    ensure!(
        is_dir == expect_dir,
        "pinned handle file/directory type mismatch for {}",
        expected.display()
    );
    if !expect_dir || !is_drive_root(expected) {
        ensure!(
            info.dwFileAttributes & DISALLOWED_ATTRS == 0,
            "pinned handle has reparse point or placeholder attribute: {}",
            expected.display()
        );
    }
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
            ensure!(n < 32_768, "pinned path too long");
            buf.resize(n + 1, 0);
            continue;
        }
        let actual = PathBuf::from(String::from_utf16(&buf[..n])?);
        ensure!(
            actual == expected,
            "pinned path drifted from {}",
            expected.display()
        );
        break;
    }
    let id = FileId {
        volume: info.dwVolumeSerialNumber,
        index: ((info.nFileIndexHigh as u64) << 32) | u64::from(info.nFileIndexLow),
    };
    let size = ((info.nFileSizeHigh as u64) << 32) | u64::from(info.nFileSizeLow);
    Ok((id, size))
}

pub(crate) fn query_pinned_dir(file: &File, expected: &Path) -> Result<FileId> {
    let (id, _) = query_pinned_handle(file, expected, true)?;
    Ok(id)
}

pub(crate) fn open_pinned_dir(path: &Path) -> Result<(File, FileId)> {
    let file = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
        .with_context(|| format!("could not pin directory {}", path.display()))?;
    let id = query_pinned_dir(&file, path)?;
    Ok((file, id))
}

/// Probe the canonical path and NTFS `FileId` of an existing regular file
/// without allowing write or delete races. Used to verify suspended child image
/// paths from `QueryFullProcessImageNameW`.
pub(crate) fn probe_regular_file_identity(path: &Path) -> Result<(PathBuf, FileId)> {
    ensure!(
        path.is_absolute(),
        "image path must be absolute: {}",
        path.display()
    );
    ensure!(
        !path.components().any(|c| matches!(c, Component::ParentDir)),
        "image path traversal refused: {}",
        path.display()
    );
    let parent = path
        .parent()
        .with_context(|| format!("image path has no parent: {}", path.display()))?;
    check_ancestors_plain(parent)?;
    let _ = plain_regular_file(path)?;
    let canonical = path
        .canonicalize()
        .with_context(|| format!("could not canonicalize {}", path.display()))?;
    let file = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(&canonical)
        .with_context(|| format!("could not open {} read-only", canonical.display()))?;
    let (id, _) = query_pinned_handle(&file, &canonical, false)?;
    Ok((canonical, id))
}

/// Retained read-only file handle denying both `FILE_SHARE_WRITE` and
/// `FILE_SHARE_DELETE`. Keeps executables, manifests, and PG closure assets
/// immutable on disk from verification through every process launch and exit.
pub(crate) struct PinnedFile {
    pub(crate) canonical: PathBuf,
    pub(crate) dos_path: PathBuf,
    pub(crate) len: u64,
    pub(crate) sha256: String,
    handle: File,
    id: FileId,
    parent_dir: Option<OwnedDir>,
}

impl PinnedFile {
    fn open_internal(
        path: &Path,
        pin_parent_dir: bool,
        capture_bytes_limit: Option<u64>,
    ) -> Result<(Self, Option<Vec<u8>>)> {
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
        let raw_parent = path
            .parent()
            .with_context(|| format!("file has no parent directory: {}", path.display()))?;
        verify_directory_trust(raw_parent)?;
        let expected_stat_len = plain_regular_file(path)?;
        let canonical = path
            .canonicalize()
            .with_context(|| format!("could not canonicalize {}", path.display()))?;
        let canon_parent = canonical
            .parent()
            .with_context(|| format!("canonical file has no parent: {}", canonical.display()))?;
        let parent_dir = if pin_parent_dir {
            Some(OwnedDir::open_existing_verified(canon_parent)?)
        } else {
            verify_directory_trust(canon_parent)?;
            None
        };
        let mut handle = OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(&canonical)
            .with_context(|| format!("could not pin file read-only {}", canonical.display()))?;
        let (id, handle_len) = query_pinned_handle(&handle, &canonical, false)?;
        ensure!(
            handle_len == expected_stat_len,
            "file size changed while opening {}",
            canonical.display()
        );
        if let Some(max_bytes) = capture_bytes_limit {
            ensure!(
                handle_len <= max_bytes,
                "file {} ({handle_len} bytes) exceeds read bound ({max_bytes} bytes)",
                canonical.display()
            );
        }

        let mut hasher = Sha256::new();
        let mut captured = capture_bytes_limit.map(|_| Vec::with_capacity(handle_len as usize));
        let mut buf = [0u8; 64 * 1024];
        let mut total = 0u64;
        loop {
            let n = handle.read(&mut buf)?;
            if n == 0 {
                break;
            }
            hasher.update(&buf[..n]);
            if let Some(ref mut out) = captured {
                out.extend_from_slice(&buf[..n]);
            }
            total = total.saturating_add(n as u64);
            if let Some(max_bytes) = capture_bytes_limit {
                ensure!(total <= max_bytes, "file exceeded read bound while reading");
            }
        }
        ensure!(
            total == handle_len,
            "file size changed while hashing {}",
            canonical.display()
        );
        let (post_id, post_len) = query_pinned_handle(&handle, &canonical, false)?;
        ensure!(
            post_id == id && post_len == handle_len,
            "pinned file identity changed during hash: {}",
            canonical.display()
        );
        let dos_path = strip_verbatim_prefix(&canonical)?;
        ensure!(
            dos_path.canonicalize()? == canonical,
            "DOS path {} does not resolve to pinned {}",
            dos_path.display(),
            canonical.display()
        );
        let sha256 = hex::encode(hasher.finalize());
        Ok((
            Self {
                canonical,
                dos_path,
                len: handle_len,
                sha256,
                handle,
                id,
                parent_dir,
            },
            captured,
        ))
    }

    pub(crate) fn open_and_hash_verified(path: &Path, pin_parent_dir: bool) -> Result<Self> {
        let (pinned, _) = Self::open_internal(path, pin_parent_dir, None)?;
        Ok(pinned)
    }

    /// Open and pin a regular file directly inside an already-verified,
    /// handle-pinned `OwnedDir` (denying `FILE_SHARE_WRITE` and
    /// `FILE_SHARE_DELETE`). Avoids re-walking ancestor DACLs on every file in
    /// large verified closures while still verifying exact parent membership,
    /// non-reparse attributes, handle identity, and SHA-256 from one handle.
    pub(crate) fn open_in_verified_dir(parent: &OwnedDir, name: &OsStr) -> Result<Self> {
        let path = parent.canonical.join(name);
        let expected_stat_len = plain_regular_file(&path)?;
        let canonical = path
            .canonicalize()
            .with_context(|| format!("could not canonicalize {}", path.display()))?;
        ensure!(
            canonical.parent() == Some(parent.canonical.as_path())
                && canonical.file_name() == Some(name),
            "file {} escaped verified parent {}",
            canonical.display(),
            parent.canonical.display()
        );
        let mut handle = OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(&canonical)
            .with_context(|| format!("could not pin file read-only {}", canonical.display()))?;
        let (id, handle_len) = query_pinned_handle(&handle, &canonical, false)?;
        ensure!(
            handle_len == expected_stat_len,
            "file size changed while opening {}",
            canonical.display()
        );
        let mut hasher = Sha256::new();
        let mut buf = [0u8; 64 * 1024];
        let mut total = 0u64;
        loop {
            let n = handle.read(&mut buf)?;
            if n == 0 {
                break;
            }
            hasher.update(&buf[..n]);
            total = total.saturating_add(n as u64);
        }
        ensure!(
            total == handle_len,
            "file size changed while hashing {}",
            canonical.display()
        );
        let (post_id, post_len) = query_pinned_handle(&handle, &canonical, false)?;
        ensure!(
            post_id == id && post_len == handle_len,
            "pinned file identity changed during hash: {}",
            canonical.display()
        );
        let dos_path = strip_verbatim_prefix(&canonical)?;
        ensure!(
            dos_path.canonicalize()? == canonical,
            "DOS path {} does not resolve to pinned {}",
            dos_path.display(),
            canonical.display()
        );
        Ok(Self {
            canonical,
            dos_path,
            len: handle_len,
            sha256: hex::encode(hasher.finalize()),
            handle,
            id,
            parent_dir: None,
        })
    }

    /// Open ONCE read-only, verify handle & trust, hash and return full bytes
    /// from that exact handle (never re-reading from disk).
    pub(crate) fn open_read_bytes_and_hash(path: &Path, max_bytes: u64) -> Result<(Self, Vec<u8>)> {
        let (pinned, bytes) = Self::open_internal(path, false, Some(max_bytes))?;
        Ok((pinned, bytes.unwrap_or_default()))
    }

    pub(crate) fn id(&self) -> FileId {
        self.id
    }

    pub(crate) fn verify_live(&self) -> Result<()> {
        if let Some(ref parent) = self.parent_dir {
            parent.verify_live()?;
        } else if let Some(parent) = self.canonical.parent() {
            verify_directory_trust(parent)?;
        }
        let (retained_id, retained_len) =
            query_pinned_handle(&self.handle, &self.canonical, false)?;
        ensure!(
            retained_id == self.id && retained_len == self.len,
            "retained file identity changed: {}",
            self.canonical.display()
        );
        let (live_canon, live_id) = probe_regular_file_identity(&self.dos_path)?;
        ensure!(
            live_canon == self.canonical && live_id == self.id,
            "live file path drifted from pinned handle: {}",
            self.canonical.display()
        );
        Ok(())
    }

    /// Re-verify pinned and live identities and re-hash directly from the
    /// retained handle at offset 0.
    pub(crate) fn verify_live_and_rehash(&mut self) -> Result<String> {
        self.verify_live()?;
        self.handle.seek(SeekFrom::Start(0))?;
        let mut hasher = Sha256::new();
        let mut buf = [0u8; 64 * 1024];
        let mut total = 0u64;
        loop {
            let n = self.handle.read(&mut buf)?;
            if n == 0 {
                break;
            }
            hasher.update(&buf[..n]);
            total = total.saturating_add(n as u64);
        }
        ensure!(
            total == self.len,
            "pinned file byte length drifted on rehash: {}",
            self.canonical.display()
        );
        self.verify_live()?;
        Ok(hex::encode(hasher.finalize()))
    }
}

pub(crate) struct OwnedDir {
    pub(crate) canonical: PathBuf,
    handle: File,
    id: FileId,
}

impl OwnedDir {
    pub(crate) fn open_existing_verified(path: &Path) -> Result<Self> {
        verify_directory_trust(path)?;
        let canonical = path
            .canonicalize()
            .with_context(|| format!("could not canonicalize {}", path.display()))?;
        let (handle, id) = open_pinned_dir(&canonical)?;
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

    pub(crate) fn verify_exact_children(&self, expected_names: &[&str]) -> Result<()> {
        self.verify_live()?;
        let mut actual = Vec::new();
        for entry in std::fs::read_dir(&self.canonical)? {
            let entry = entry?;
            let name = entry.file_name().into_string().map_err(|_| {
                anyhow::anyhow!("non-UTF-8 child entry inside {}", self.canonical.display())
            })?;
            actual.push(name);
        }
        actual.sort();
        let mut expected: Vec<String> = expected_names.iter().map(|s| (*s).to_owned()).collect();
        expected.sort();
        ensure!(
            actual == expected,
            "directory {} children drifted: expected {:?}, got {:?}",
            self.canonical.display(),
            expected,
            actual
        );
        Ok(())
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
        verify_directory_trust(&self.canonical)?;
        ensure!(
            self.canonical.canonicalize()? == self.canonical,
            "directory canonical path changed: {}",
            self.canonical.display()
        );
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
/// parent directory (`create_new(true)`). Refuses path traversal or overwriting
/// any existing entry or link.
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
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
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
        ensure!(
            meta.file_attributes() & DISALLOWED_ATTRS == 0,
            "refusing reparse point or placeholder during cleanup: {}",
            path.display()
        );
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
        roots.verify_all_pristine()?;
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

    /// Revalidate that every directory handle is live and trusted, no stray
    /// entries were created inside `parent` or `pg`, and all five leaf roots
    /// remain completely empty (called after creation and after `--list`).
    pub(crate) fn verify_all_pristine(&self) -> Result<()> {
        self.verify_all_live()?;
        self.parent.verify_exact_children(&["engine", "pg"])?;
        self.pg
            .verify_exact_children(&["data", "log", "secrets", "tmp"])?;
        ensure!(self.engine.is_empty()?, "engine root is no longer empty");
        ensure!(self.pg_data.is_empty()?, "pg/data root is no longer empty");
        ensure!(self.pg_log.is_empty()?, "pg/log root is no longer empty");
        ensure!(self.pg_tmp.is_empty()?, "pg/tmp root is no longer empty");
        ensure!(
            self.pg_secrets.is_empty()?,
            "pg/secrets root is no longer empty"
        );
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
    fn exclusive_run_roots_create_verify_pristine_and_remove_cleanly() {
        let base = std::env::temp_dir().join(format!(
            "ot-sup-fs-unit-{}",
            hex::encode(rand::random::<[u8; 8]>())
        ));
        std::fs::create_dir(&base).unwrap();
        let run_id = format!("run-{}", hex::encode(rand::random::<[u8; 8]>()));
        let roots = ExclusiveRunRoots::create_under(&base, &run_id).unwrap();
        let run_path = roots.parent.canonical.clone();
        assert!(roots.verify_all_pristine().is_ok());

        // Creating the exact same exclusive run_id again must fail closed.
        assert!(ExclusiveRunRoots::create_under(&base, &run_id).is_err());

        // Stray file in pg_tmp breaks pristine check (e.g. after --list).
        let stray = roots.pg_tmp.canonical.join("stray.tmp");
        std::fs::write(&stray, b"stray").unwrap();
        assert!(roots.verify_all_pristine().is_err());

        // Nested disposable files inside engine & pg_tmp still clean cleanly.
        let nested = roots.engine.canonical.join("uploads").join("sub");
        std::fs::create_dir_all(&nested).unwrap();
        std::fs::write(nested.join("f.bin"), b"test").unwrap();

        roots.verify_and_cleanup().unwrap();
        assert!(!run_path.exists());
        assert!(base.is_dir());
        std::fs::remove_dir(&base).unwrap();
    }

    #[test]
    fn pinned_file_blocks_write_and_delete_while_held_and_rehashes_cleanly() {
        let base = std::env::temp_dir().join(format!(
            "ot-sup-pin-unit-{}",
            hex::encode(rand::random::<[u8; 8]>())
        ));
        std::fs::create_dir(&base).unwrap();
        let file_path = base.join("sample.bin");
        write_exclusive_new_file(&file_path, b"pinned-payload-bytes").unwrap();
        // Existing file cannot be overwritten by write_exclusive_new_file.
        assert!(write_exclusive_new_file(&file_path, b"overwrite").is_err());

        let mut pinned = PinnedFile::open_and_hash_verified(&file_path, true).unwrap();
        // While PinnedFile holds FILE_SHARE_READ only, write/delete must fail.
        assert!(OpenOptions::new().write(true).open(&file_path).is_err());
        assert!(std::fs::remove_file(&file_path).is_err());
        // Read-only opens (like OS loader / probe) continue to succeed.
        let (canon, id) = probe_regular_file_identity(&file_path).unwrap();
        assert_eq!(canon, pinned.canonical);
        assert_eq!(id, pinned.id());
        let rehash = pinned.verify_live_and_rehash().unwrap();
        assert_eq!(rehash, pinned.sha256);

        drop(pinned);
        std::fs::remove_file(&file_path).unwrap();
        std::fs::remove_dir(&base).unwrap();
    }

    #[test]
    fn strip_verbatim_refuses_unc_paths() {
        assert!(strip_verbatim_prefix(Path::new(r"\\?\UNC\server\share\dir")).is_err());
        let stripped = strip_verbatim_prefix(Path::new(r"\\?\C:\Windows")).unwrap();
        assert!(stripped.is_absolute());
        assert!(!stripped.to_string_lossy().starts_with(r"\\?\"));
    }

    #[test]
    fn zeroize_clears_bytes_and_strings() {
        let mut raw = [0xAAu8; 32];
        zeroize_bytes(&mut raw);
        assert_eq!(raw, [0u8; 32]);
        let mut s = "secret-hex-value".to_owned();
        zeroize_string(&mut s);
        assert!(s.is_empty());
    }
}
