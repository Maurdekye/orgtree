//! How much room folders take. One walk for the temp folders (`temp_folders.rs`), the live backups' numbers and the
//! agents' storage tool, so that they agree. Links are not followed; a folder in `apart` is counted for itself.
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::http::scratch_files::is_link;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Size {
    pub files: u64,
    pub bytes: u64,
    /// of the folders in `apart`, not part of the numbers above
    pub apart_files: u64,
    pub apart_bytes: u64,
    /// folders that could not be read
    pub unread: u64,
    /// the time was up before the end: at least this much
    pub partial: bool,
}

/// Blocking. Stops at `until` with what it has.
#[nolog]
pub fn measure(top: &Path, apart: &HashSet<PathBuf>, until: Option<Instant>) -> Size {
    let mut s = Size::default();
    let mut todo = vec![(top.to_path_buf(), apart.contains(top))];
    while let Some((dir, aside)) = todo.pop() {
        if until.is_some_and(|t| Instant::now() >= t) {
            s.partial = true;
            break;
        }
        let list = match std::fs::read_dir(&dir) {
            Ok(l) => l,
            Err(e) => {
                s.unread += u64::from(e.kind() != std::io::ErrorKind::NotFound);
                continue;
            }
        };
        for e in list.flatten() {
            // on Windows this comes with the listing, without opening the file
            let Ok(m) = e.metadata() else { continue };
            if is_link(&m) {
                continue;
            }
            if m.is_dir() {
                let p = e.path();
                let aside = aside || apart.contains(&p);
                todo.push((p, aside));
            } else if aside {
                s.apart_files += 1;
                s.apart_bytes += m.len();
            } else {
                s.files += 1;
                s.bytes += m.len();
            }
        }
    }
    s
}

/// a number is used for this long before it is measured again
const FRESH: Duration = Duration::from_secs(600);
/// the last numbers, for the time after a restart (USER 2026-12-31 m4b450d54e89f); not in a backup
pub const FILE: &str = "storage-sizes.json";
/// of folders nobody asked about any more
const FORGET: Duration = Duration::from_secs(60 * 24 * 3600);

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Known {
    pub size: Size,
    /// when it was measured, in milliseconds since 1970
    pub at: u64,
}

impl Known {
    #[nolog]
    pub fn age(&self) -> Duration {
        Duration::from_millis(now().saturating_sub(self.at))
    }
}

#[derive(Default)]
struct State {
    /// by data folder: whether its file was read
    read: HashSet<PathBuf>,
    known: HashMap<PathBuf, Known>,
    /// asked for and not measured yet
    waiting: HashSet<PathBuf>,
}

static STATE: LazyLock<Mutex<State>> = LazyLock::new(Mutex::default);
/// one walk at a time: this is work for the disk
static ONE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

#[nolog]
fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

#[nolog]
fn state(data: &Path) -> std::sync::MutexGuard<'static, State> {
    let mut s = STATE.lock().unwrap();
    if s.read.insert(data.to_path_buf()) {
        let old: HashMap<PathBuf, Known> = std::fs::read(data.join(FILE)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        for (p, k) in old {
            s.known.entry(p).or_insert(k);
        }
    }
    s
}

/// The last numbers of `folders`, however old, and how many of them are being measured now.
#[nolog]
pub fn last(data: &Path, folders: &[PathBuf]) -> (HashMap<PathBuf, Known>, usize) {
    let s = state(data);
    (folders.iter().filter_map(|f| s.known.get(f).map(|k| (f.clone(), *k))).collect(), folders.iter().filter(|f| s.waiting.contains(*f)).count())
}

/// Measures `folders` in the background: those with no fresh number, or all of them (`again`).
#[logged]
pub fn refresh(data: &Path, folders: &[PathBuf], again: bool) {
    let todo: Vec<PathBuf> = {
        let mut s = state(data);
        let stale: Vec<PathBuf> = folders.iter().filter(|f| again || s.known.get(*f).is_none_or(|k| k.age() >= FRESH)).cloned().collect();
        stale.into_iter().filter(|f| s.waiting.insert(f.clone())).collect()
    };
    if todo.is_empty() {
        return;
    }
    let data = data.to_path_buf();
    tokio::spawn(async move {
        let mut saved = Instant::now();
        let end = todo.len() - 1;
        for (i, f) in todo.into_iter().enumerate() {
            let _one = ONE.lock().await;
            let folder = f.clone();
            let size = tokio::task::spawn_blocking(move || {
                let temp = std::fs::read_dir(&folder).into_iter().flatten().flatten()
                    .filter(|e| crate::temp_folders::is_name(&e.file_name().to_string_lossy())).map(|e| e.path()).collect();
                measure(&folder, &temp, None)
            }).await;
            {
                let mut s = state(&data);
                s.waiting.remove(&f);
                if let Ok(size) = size {
                    s.known.insert(f, Known { size, at: now() });
                }
            }
            if i == end || saved.elapsed() > Duration::from_secs(10) {
                save(&data);
                saved = Instant::now();
            }
        }
    });
}

#[nolog]
pub fn save(data: &Path) {
    // a request and the measuring may both save now
    static WRITING: Mutex<()> = Mutex::new(());
    let _one = WRITING.lock().unwrap();
    let all: HashMap<PathBuf, Known> = state(data).known.iter().filter(|(_, k)| k.age() < FORGET).map(|(p, k)| (p.clone(), *k)).collect();
    let (new, file) = (data.join(format!("{FILE}.new")), data.join(FILE));
    if let Err(e) = serde_json::to_vec(&all).map_err(std::io::Error::from).and_then(|b| std::fs::write(&new, b)).and_then(|()| std::fs::rename(&new, &file)) {
        tracing::warn!(error = %e, "the storage sizes could not be saved");
    }
}

/// `folder`'s temp folder was emptied. Its number is right at once, and measured again when something stayed. `save` when
/// all are told.
#[nolog]
pub fn emptied(data: &Path, folder: &Path, all: bool) {
    // a walk that began before the emptying ends with the old number, so another one follows it
    let walking = {
        let mut s = state(data);
        if let Some(k) = s.known.get_mut(folder).filter(|_| all) {
            k.size.apart_files = 0;
            k.size.apart_bytes = 0;
        }
        s.waiting.remove(folder)
    };
    if walking || !all {
        refresh(data, &[folder.to_path_buf()], true);
    }
}

/// The numbers of `folders`, after waiting for at most `patience` for those that are being measured. The rest goes on.
#[logged]
pub async fn sizes(data: &Path, folders: &[PathBuf], patience: Duration) -> (HashMap<PathBuf, Known>, usize) {
    refresh(data, folders, false);
    let end = Instant::now() + patience;
    loop {
        let got = last(data, folders);
        if got.1 == 0 || Instant::now() >= end {
            return got;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn temp_folders_count_for_themselves_and_links_not_at_all() {
        let t = std::env::temp_dir().join(crate::util::uid("storage"));
        std::fs::create_dir_all(t.join("a/temp/deep")).unwrap();
        std::fs::create_dir_all(t.join("a/src/temp")).unwrap();
        std::fs::write(t.join("a/one"), [0; 10]).unwrap();
        std::fs::write(t.join("a/temp/deep/two"), [0; 200]).unwrap();
        std::fs::write(t.join("a/src/temp/three"), [0; 3000]).unwrap();
        crate::temp_folders::tests::link(&t.join("a/temp"), &t.join("a/linked"));
        let apart = HashSet::from([t.join("a/temp")]);
        let s = measure(&t.join("a"), &apart, None);
        assert_eq!((s.files, s.bytes, s.apart_files, s.apart_bytes, s.partial), (2, 3010, 1, 200, false));
        assert_eq!(measure(&t.join("a/temp"), &apart, None).apart_bytes, 200, "the temp folder itself");
        assert!(measure(&t, &apart, Some(Instant::now())).partial);
        assert_eq!(measure(&t.join("gone"), &apart, None), Size::default());
        std::fs::remove_dir_all(t).unwrap();
    }

    #[tokio::test]
    async fn numbers_are_used_again_kept_for_a_restart_and_right_after_emptying() {
        let t = std::env::temp_dir().join(crate::util::uid("storage"));
        let a = t.join("a");
        std::fs::create_dir_all(a.join("temp")).unwrap();
        std::fs::write(a.join("one"), [0; 10]).unwrap();
        std::fs::write(a.join("temp/two"), [0; 200]).unwrap();
        let both = [a.clone(), t.join("gone")];
        let (got, waiting) = sizes(&t, &both, Duration::from_secs(30)).await;
        assert_eq!((got.len(), waiting, got[&a].size.bytes, got[&a].size.apart_bytes, got[&both[1]].size), (2, 0, 10, 200, Size::default()));
        std::fs::write(a.join("three"), [0; 5]).unwrap();
        assert_eq!(sizes(&t, &both, Duration::from_secs(30)).await.0[&a].size.bytes, 10, "used again");
        refresh(&t, &both, true);
        assert_eq!(sizes(&t, &both, Duration::from_secs(30)).await.0[&a].size.bytes, 15, "measured again on request");
        emptied(&t, &a, true);
        assert_eq!(last(&t, &both).0[&a].size.apart_bytes, 0);
        // as after a restart: old numbers are there at once
        for _ in 0..100 {
            if t.join(FILE).exists() { break; }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        {
            let mut s = STATE.lock().unwrap();
            s.read.remove(&t);
            s.known.retain(|p, _| !p.starts_with(&t));
        }
        assert_eq!(last(&t, &both).0[&a].size.bytes, 15);
        std::fs::remove_dir_all(t).unwrap();
    }
}
