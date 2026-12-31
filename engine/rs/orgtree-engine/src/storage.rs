//! How much room folders take. One walk for the temp folders (`temp_folders.rs`), the live backups' numbers and the
//! agents' storage tool, so that they agree. Links are not followed; a folder in `apart` is counted for itself.
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::http::scratch_files::is_link;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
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

/// a number is used for this long
const FRESH: Duration = Duration::from_secs(600);

struct Known {
    size: Size,
    at: Instant,
}

/// What was measured, by folder. In memory only: after a start it is measured again.
static KNOWN: Mutex<Option<HashMap<PathBuf, Known>>> = Mutex::new(None);
/// one walk at a time: this is work for the disk
static ONE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// The size of `folder` with its own `temp` apart, and its age, when it is known.
#[nolog]
fn known(folder: &Path) -> Option<(Size, Duration)> {
    let all = KNOWN.lock().unwrap();
    let k = all.as_ref()?.get(folder)?;
    let age = k.at.elapsed();
    (age < FRESH).then_some((k.size, age))
}

/// Its files changed at once: measure it again.
#[nolog]
pub fn forget(folder: &Path) {
    if let Some(all) = KNOWN.lock().unwrap().as_mut() {
        all.remove(folder);
    }
}

/// Measures `folders` in the background and waits for at most `patience`. The answer has those that are known by
/// then; the rest goes on.
#[logged]
pub async fn sizes(folders: Vec<PathBuf>, patience: Duration) -> HashMap<PathBuf, (Size, Duration)> {
    let missing: Vec<PathBuf> = folders.iter().filter(|f| known(f).is_none()).cloned().collect();
    if !missing.is_empty() {
        let work = tokio::spawn(async move {
            for f in missing {
                let _one = ONE.lock().await;
                // another call may have done it while this one waited
                if known(&f).is_some() {
                    continue;
                }
                let _ = tokio::task::spawn_blocking(move || {
                    let temp = std::fs::read_dir(&f).into_iter().flatten().flatten()
                        .filter(|e| crate::temp_folders::is_name(&e.file_name().to_string_lossy())).map(|e| e.path()).collect();
                    let size = measure(&f, &temp, None);
                    KNOWN.lock().unwrap().get_or_insert_default().insert(f, Known { size, at: Instant::now() });
                }).await;
            }
        });
        // dropping the handle on a timeout leaves the work running
        let _ = tokio::time::timeout(patience, work).await;
    }
    folders.into_iter().filter_map(|f| known(&f).map(|k| (f, k))).collect()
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
        let got = tokio::runtime::Runtime::new().unwrap().block_on(sizes(vec![t.join("a"), t.join("gone")], Duration::from_secs(30)));
        assert_eq!((got.len(), got[&t.join("a")].0.apart_bytes, got[&t.join("gone")].0), (2, 200, Size::default()));
        std::fs::write(t.join("a/four"), [0; 5]).unwrap();
        assert_eq!(known(&t.join("a")).unwrap().0.bytes, 3010, "used again");
        forget(&t.join("a"));
        assert!(known(&t.join("a")).is_none());
        std::fs::remove_dir_all(t).unwrap();
    }
}
