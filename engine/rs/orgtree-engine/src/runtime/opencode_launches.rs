//! The folders of single OpenCode starts (docs/rust-engine/opencode-acp.md,
//! "Launch folders"): made for one start, deleted when it has ended.
//!
//! OpenCode runs a second process of its own, which ends a moment after the
//! one that was started and has a library in the folder loaded until then. So
//! a deletion is tried again, and what an ended engine left is cleaned up.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use crate::engine::Engine;

const PREFIX: &str = "launch-";
/// The lasting folder for the library that OpenCode unpacks at each start.
/// Only the start checks use it: an agent could change what is in it.
const UNPACKED: &str = "unpacked";
/// The library of an OpenCode that was updated since goes after this long.
const UNPACKED_KEPT: Duration = Duration::from_secs(30 * 24 * 3600);

/// The pauses before the later tries of a deletion.
const LATER: [Duration; 6] = [Duration::from_millis(50), Duration::from_millis(250), Duration::from_secs(1),
    Duration::from_secs(5), Duration::from_secs(30), Duration::from_secs(120)];

/// The folders this engine made and still has: the clean-up leaves them alone.
static OWN: LazyLock<Mutex<HashSet<PathBuf>>> = LazyLock::new(Mutex::default);

#[nolog]
fn own() -> std::sync::MutexGuard<'static, HashSet<PathBuf>> {
    OWN.lock().unwrap_or_else(|e| e.into_inner())
}

/// One start's folder. Dropping it deletes the folder.
pub struct Folder(PathBuf);

#[nolog]
impl Folder {
    pub fn create(profile: &Path) -> std::io::Result<Folder> {
        let folder = Folder(profile.join(format!("{PREFIX}{}", uuid::Uuid::new_v4())));
        own().insert(folder.0.clone());
        std::fs::create_dir(&folder.0)?;
        Ok(folder)
    }

    pub fn path(&self) -> &Path { &self.0 }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let path = std::mem::take(&mut self.0);
        if remove(&path).is_ok() {
            own().remove(&path);
            return;
        }
        let again = path.clone();
        let started = std::thread::Builder::new().name("opencode-folder".into()).spawn(move || {
            let mut last = None;
            for pause in LATER {
                std::thread::sleep(pause);
                last = remove(&again).err();
                if last.is_none() { break; }
            }
            if let Some(e) = last {
                tracing::warn!(folder = %again.display(), error = %e, "an OpenCode launch folder could not be deleted; the next clean-up tries again");
            }
            own().remove(&again);
        });
        if started.is_err() { own().remove(&path); }
    }
}

#[nolog]
fn remove(path: &Path) -> std::io::Result<()> {
    match std::fs::remove_dir_all(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        done => done,
    }
}

/// Where the start checks' OpenCode keeps the library it unpacks.
#[nolog]
pub fn unpacked(profile: &Path) -> std::io::Result<PathBuf> {
    let dir = profile.join(UNPACKED);
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

/// The folders below `dir`, never a link to one.
#[nolog]
fn folders(dir: &Path) -> Vec<(PathBuf, String)> {
    std::fs::read_dir(dir).into_iter().flatten().flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|e| Some((e.path(), e.file_name().into_string().ok()?)))
        .collect()
}

/// Exactly the names made here.
#[nolog]
fn is_launch(name: &str) -> bool {
    name.strip_prefix(PREFIX).is_some_and(|n| n.len() == 36 && uuid::Uuid::try_parse(n).is_ok())
}

/// The launch folders of the start checks and of every agent
/// (`opencode/<org>/<agent>/<generation>`) that this engine does not have.
#[nolog]
fn leftovers(profiles: &Path) -> Vec<PathBuf> {
    let mut places = vec![profiles.join(DISCOVERY)];
    let mut agents = vec![profiles.join(crate::portable::sessions::OPENCODE)];
    for _ in 0..3 {
        agents = agents.iter().flat_map(|d| folders(d))
            .filter(|(_, name)| name.bytes().all(|b| b.is_ascii_digit())).map(|(path, _)| path).collect();
    }
    places.append(&mut agents);
    // read before `OWN`, which holds a new folder before it exists
    let found: Vec<_> = places.iter().flat_map(|d| folders(d)).filter(|(_, name)| is_launch(name)).collect();
    let own = own();
    found.into_iter().map(|(path, _)| path).filter(|path| !own.contains(path)).collect()
}

/// The start checks' folder below `profiles`.
pub const DISCOVERY: &str = "opencode-discovery";

/// Delete a folder an ended engine left. One with a file in use stays whole.
#[nolog]
fn clear(path: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    unused(path)?;
    remove(path)
}

/// Err when a file in the folder is open, or is a running program or loaded
/// library: then nobody else can open it to write. (Such a file, or a folder
/// with one, can still be renamed, so a rename does not tell.)
#[cfg(windows)]
#[nolog]
fn unused(path: &Path) -> std::io::Result<()> {
    use std::os::windows::fs::OpenOptionsExt;
    const ERROR_SHARING_VIOLATION: i32 = 32;
    for entry in std::fs::read_dir(path)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        if kind.is_dir() {
            unused(&entry.path())?;
        } else if kind.is_file() {
            match std::fs::OpenOptions::new().write(true).share_mode(0).open(entry.path()) {
                Err(e) if e.raw_os_error() == Some(ERROR_SHARING_VIOLATION) => return Err(e),
                _ => {}
            }
        }
    }
    Ok(())
}

/// Remove what ended engines left: soon after the start and then every hour,
/// one folder after the other with pauses, so that thousands of them slow
/// neither the start nor the disk.
#[logged]
pub fn start(engine: &Arc<Engine>) {
    let (first, every) = if crate::rig::active() { (5, 10) } else { (120, 3600) };
    let engine = engine.clone();
    tokio::spawn(async move {
        let mut wait = Duration::from_secs(first);
        loop {
            tokio::select! {
                _ = tokio::time::sleep(wait) => {}
                _ = engine.shutdown.cancelled() => return,
            }
            wait = Duration::from_secs(every);
            crate::runtime::opencode_check::between_checks(&engine, drop_old_libraries).await;
            let profiles = engine.cfg.path("profiles");
            let found = tokio::task::spawn_blocking(move || leftovers(&profiles)).await.unwrap_or_default();
            if found.is_empty() { continue; }
            let (total, mut left, mut why) = (found.len(), 0usize, None);
            for path in found {
                match tokio::task::spawn_blocking(move || clear(&path)).await {
                    Ok(Err(e)) => { left += 1; why = Some(e); }
                    Ok(Ok(())) => {}
                    Err(_) => left += 1,
                }
                tokio::select! {
                    _ = tokio::time::sleep(Duration::from_millis(100)) => {}
                    _ = engine.shutdown.cancelled() => return,
                }
            }
            if total > left {
                tracing::info!(removed = total - left, left, error = ?why, "old OpenCode launch folders were cleaned up");
            } else {
                tracing::debug!(left, error = ?why, "old OpenCode launch folders are still in use");
            }
        }
    });
}

#[nolog]
fn drop_old_libraries(profile: &Path) {
    for entry in std::fs::read_dir(profile.join(UNPACKED)).into_iter().flatten().flatten() {
        let old = entry.metadata().ok().filter(|m| m.is_file()).and_then(|m| m.modified().ok())
            .and_then(|at| at.elapsed().ok()).is_some_and(|age| age > UNPACKED_KEPT);
        if old { let _ = std::fs::remove_file(entry.path()); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Temp(PathBuf);
    impl Temp {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!("opencode-launches-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir(&dir).unwrap();
            Self(dir)
        }
        fn path(&self) -> &Path { &self.0 }
    }
    impl Drop for Temp {
        fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
    }

    fn left_by_another_engine(profile: &Path) -> PathBuf {
        let path = profile.join(format!("{PREFIX}{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(path.join("tmp")).unwrap();
        std::fs::write(path.join("tmp").join("library.dll"), b"x").unwrap();
        path
    }

    /// Open in a way that lets nobody delete it, as a loaded library.
    #[cfg(windows)]
    fn hold(path: &Path) -> std::fs::File {
        use std::os::windows::fs::OpenOptionsExt;
        std::fs::OpenOptions::new().read(true).share_mode(1).open(path).unwrap()
    }

    #[test]
    fn only_launch_folders_are_leftovers() {
        let tmp = Temp::new();
        let (check, agent) = (tmp.path().join(DISCOVERY), tmp.path().join("opencode").join("2").join("31").join("1"));
        let mut expected = [left_by_another_engine(&check), left_by_another_engine(&agent)];
        for other in ["data", "state", UNPACKED, "launch-notes", "launch-"] {
            std::fs::create_dir(check.join(other)).unwrap();
        }
        std::fs::write(check.join(format!("{PREFIX}{}", uuid::Uuid::new_v4())), b"a file").unwrap();
        left_by_another_engine(&tmp.path().join("opencode").join("2").join("backup").join("1"));
        left_by_another_engine(&tmp.path().join("claude-1"));
        let live = Folder::create(&check).unwrap();
        let mut found = leftovers(tmp.path());
        found.sort();
        expected.sort();
        assert_eq!(found, expected);
        for path in &found { clear(path).unwrap(); }
        assert!(leftovers(tmp.path()).is_empty() && live.path().is_dir() && check.join("launch-notes").is_dir());
    }

    #[cfg(windows)]
    #[test]
    fn a_folder_in_use_stays_whole() {
        let tmp = Temp::new();
        let path = left_by_another_engine(tmp.path());
        std::fs::write(path.join("a-first-file"), b"x").unwrap();
        let held = hold(&path.join("tmp").join("library.dll"));
        assert!(clear(&path).is_err());
        assert!(path.join("a-first-file").is_file(), "nothing in it was deleted");
        drop(held);
        clear(&path).unwrap();
        assert_eq!(std::fs::read_dir(tmp.path()).unwrap().count(), 0);
    }

    #[cfg(windows)]
    #[test]
    fn a_deletion_is_tried_again_while_a_file_is_open() {
        let tmp = Temp::new();
        let folder = Folder::create(tmp.path()).unwrap();
        let path = folder.path().to_path_buf();
        std::fs::write(path.join("library.dll"), b"x").unwrap();
        let held = hold(&path.join("library.dll"));
        drop(folder);
        assert!(path.is_dir() && own().contains(&path), "the clean-up leaves it to the later tries");
        drop(held);
        let until = std::time::Instant::now() + Duration::from_secs(10);
        while own().contains(&path) && std::time::Instant::now() < until { std::thread::sleep(Duration::from_millis(20)); }
        assert!(!path.exists() && !own().contains(&path));
    }

    #[test]
    fn an_unused_library_goes_after_a_month() {
        let tmp = Temp::new();
        let dir = unpacked(tmp.path()).unwrap();
        for (name, days) in [("old.dll", 31), ("new.dll", 29)] {
            let file = std::fs::File::create(dir.join(name)).unwrap();
            file.set_modified(std::time::SystemTime::now() - Duration::from_secs(days * 24 * 3600)).unwrap();
        }
        drop_old_libraries(tmp.path());
        assert!(!dir.join("old.dll").exists() && dir.join("new.dll").exists());
    }
}
