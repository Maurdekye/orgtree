//! Which disk a folder is on, how large it is, and where backups fit best.
use std::path::{Path, PathBuf};

#[cfg(windows)]
pub fn total(path: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    let mut all = 0u64;
    // SAFETY: a NUL-terminated path and one valid out pointer
    let ok = unsafe { windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(wide.as_ptr(), std::ptr::null_mut(), &mut all, std::ptr::null_mut()) };
    (ok != 0).then_some(all)
}

#[cfg(unix)]
pub fn total(path: &Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    // SAFETY: a zeroed statvfs is a valid out value
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    (unsafe { libc::statvfs(c.as_ptr(), &mut st) } == 0).then(|| (st.f_blocks as u64).saturating_mul(st.f_frsize as u64))
}

#[cfg(windows)]
pub fn same(a: &Path, b: &Path) -> bool {
    let drive = |p: &Path| p.components().next().map(|c| c.as_os_str().to_ascii_lowercase());
    drive(a) == drive(b)
}

#[cfg(unix)]
pub fn same(a: &Path, b: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    matches!((std::fs::metadata(a), std::fs::metadata(b)), (Ok(a), Ok(b)) if a.dev() == b.dev())
}

/// The internal disk with the most room that holds neither the data nor Windows.
#[cfg(windows)]
pub fn suggest(data: &Path) -> Option<PathBuf> {
    use windows_sys::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};
    const DRIVE_FIXED: u32 = 3;
    let system = PathBuf::from(std::env::var_os("SystemDrive")?);
    // SAFETY: takes nothing
    let there = unsafe { GetLogicalDrives() };
    (0..26u8)
        .filter(|i| there & (1 << i) != 0)
        .map(|i| PathBuf::from(format!("{}:\\", char::from(b'A' + i))))
        .filter(|d| {
            let wide: Vec<u16> = d.to_string_lossy().encode_utf16().chain(std::iter::once(0)).collect();
            // SAFETY: a NUL-terminated root path
            let fixed = unsafe { GetDriveTypeW(wide.as_ptr()) } == DRIVE_FIXED;
            fixed && !same(d, data) && !same(d, &system)
        })
        .max_by_key(|d| crate::domain::docs::free_bytes(d))
        .map(|d| d.join("Orgtree backups"))
}

#[cfg(unix)]
pub fn suggest(_data: &Path) -> Option<PathBuf> {
    None
}

/// As the helper would save it: without `skip` and what programs make again. Links are not followed.
pub fn folder_size(top: &Path, skip: &[PathBuf]) -> u64 {
    let (mut n, mut todo) = (0, vec![top.to_path_buf()]);
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
            let Ok(m) = e.metadata() else { continue };
            if m.is_dir() {
                if !skip.contains(&e.path()) && !matches!(e.file_name().to_str(), Some("node_modules" | "__pycache__")) && !e.path().join("CACHEDIR.TAG").is_file() {
                    todo.push(e.path());
                }
            } else if m.is_file() {
                n += m.len();
            }
        }
    }
    n
}
