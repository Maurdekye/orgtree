//! What a part of a backup reads: folders of a running Orgtree.
//!
//! Three rules, each measured (docs/rust-engine/backups.md):
//! - Every file is asked for its size and date itself. A folder listing on
//!   Windows shows old values while a program holds the file open, so a
//!   conversation that is still being written would pass for unchanged.
//! - Files are opened so that others may rename and delete them meanwhile
//!   (Rust's default on Windows).
//! - An SQLite database in use is held at one state while it and its log are read.
use std::collections::HashSet;
use std::fs::File;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use rustic_core::jiff::Timestamp;
use rustic_core::repofile::{Metadata, Node, NodeType};
use rustic_core::{ErrorKind, ReadSource, ReadSourceEntry, ReadSourceOpen, RusticError, RusticResult};
use serde::{Deserialize, Serialize};

use crate::quiet;

#[derive(Clone, Debug, Deserialize)]
pub struct Root {
    /// where it is on this computer
    pub src: PathBuf,
    /// its name in the backup, `/` between folders: `data/scratch/orgtree`
    #[serde(rename = "as")]
    pub name: String,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Text {
    #[serde(rename = "as")]
    pub name: String,
    pub text: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct What {
    #[serde(default)]
    pub roots: Vec<Root>,
    /// names in the backup that are left out, with everything below them
    #[serde(default)]
    pub exclude: HashSet<String>,
    /// names whose contents are left out; the empty folder is kept
    #[serde(default)]
    pub empty: HashSet<String>,
    /// files made up by the engine
    #[serde(default)]
    pub texts: Vec<Text>,
    /// PostgreSQL's own files during its backup mode: always read, and a file
    /// that shrinks or goes away meanwhile is what its log repairs
    #[serde(default)]
    pub database: bool,
    /// leave out folders that programs make again
    #[serde(default)]
    pub skip_regenerable: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct Problem {
    pub path: String,
    pub why: String,
}

/// Shared between the walk, the readers and the command loop.
#[derive(Debug, Default)]
pub struct Watch {
    pub cancel: AtomicBool,
    pub files: AtomicU64,
    pub bytes: AtomicU64,
    pub skipped_folders: AtomicU64,
    pub now: Mutex<String>,
    problems: Mutex<Vec<Problem>>,
}

impl Watch {
    pub fn cancelled(&self) -> bool {
        self.cancel.load(Relaxed)
    }

    pub fn problem(&self, path: &str, why: impl Into<String>) {
        self.problems.lock().unwrap().push(Problem { path: path.into(), why: why.into() });
    }

    pub fn problems(&self) -> Vec<Problem> {
        self.problems.lock().unwrap().clone()
    }

    pub fn clear_problems(&self) {
        self.problems.lock().unwrap().clear();
    }
}

fn reason(e: &std::io::Error) -> String {
    match (e.kind(), e.raw_os_error()) {
        (_, Some(32 | 33)) if cfg!(windows) => "another program has locked it".into(),
        (std::io::ErrorKind::PermissionDenied, _) => "no permission to read it".into(),
        _ => e.to_string(),
    }
}

pub struct Source {
    pub what: Arc<What>,
    pub watch: Arc<Watch>,
    /// stop handing out files then; the caller saves what there is and goes on
    pub until: Option<Instant>,
    pub stopped_early: Arc<AtomicBool>,
}

impl ReadSource for Source {
    type Open = Open;
    type Iter = Walk;

    fn size(&self) -> RusticResult<Option<u64>> {
        Ok(None)
    }

    fn entries(&self) -> Walk {
        // names sorted as the stored trees are, across roots and made-up files
        let mut top: Vec<(String, Top)> = self.what.roots.iter().map(|r| (r.name.clone(), Top::Folder(r.src.clone()))).collect();
        top.extend(self.what.texts.iter().map(|t| (t.name.clone(), Top::Text(t.text.clone()))));
        top.sort_by(|a, b| a.0.split('/').cmp(b.0.split('/')));
        top.reverse();
        Walk {
            what: self.what.clone(),
            watch: self.watch.clone(),
            until: self.until,
            stopped_early: self.stopped_early.clone(),
            stack: top.into_iter().map(|(name, t)| Next::Top(name, t)).collect(),
            guard: None,
        }
    }
}

enum Top {
    Folder(PathBuf),
    Text(String),
}

enum Next {
    Top(String, Top),
    Path(PathBuf, String),
}

pub struct Walk {
    what: Arc<What>,
    watch: Arc<Watch>,
    until: Option<Instant>,
    stopped_early: Arc<AtomicBool>,
    stack: Vec<Next>,
    /// the SQLite database just handed out, whose log comes next
    guard: Option<(PathBuf, Arc<Held>)>,
}

fn stamp(t: std::io::Result<std::time::SystemTime>) -> Option<Timestamp> {
    t.ok().and_then(|t| Timestamp::try_from(t).ok())
}

/// `target`, `.venv` and the like carry this mark; its text is a standard (bford.info/cachedir)
fn is_cache(dir: &Path) -> bool {
    let mut head = [0u8; 43];
    File::open(dir.join("CACHEDIR.TAG")).and_then(|mut f| f.read_exact(&mut head)).is_ok() && &head == b"Signature: 8a477f597d28d172789f06886806bc55"
}

impl Walk {
    fn excluded(&self, name: &str) -> bool {
        self.what.exclude.contains(name)
    }

    fn entry(&self, name: &str, kind: NodeType, meta: Metadata, open: Option<Open>) -> ReadSourceEntry<Open> {
        let path: PathBuf = name.split('/').collect();
        let node = Node::new_node(path.file_name().unwrap_or_default(), kind, meta);
        ReadSourceEntry { path, node, open }
    }

    fn step(&mut self, next: Next) -> Option<ReadSourceEntry<Open>> {
        let (path, name) = match next {
            Next::Top(name, Top::Text(text)) => {
                let bytes = text.into_bytes();
                let meta = Metadata { size: bytes.len() as u64, mtime: Some(Timestamp::now()), mode: Some(0o600), ..Default::default() };
                return Some(self.entry(&name, NodeType::File, meta, Some(Open::Bytes(bytes))));
            }
            Next::Top(name, Top::Folder(src)) => (src, name),
            Next::Path(path, name) => (path, name),
        };
        if self.excluded(&name) {
            return None;
        }
        let m = match std::fs::symlink_metadata(&path) {
            Ok(m) => m,
            // deleted since its folder was listed: that is how it is now
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
            Err(e) => {
                self.watch.problem(&name, reason(&e));
                return None;
            }
        };
        let mut meta = Metadata { mtime: stamp(m.modified()), atime: stamp(m.modified()), ..Default::default() };
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            meta.mode = Some(m.mode() & 0o777);
            meta.uid = Some(m.uid());
            meta.gid = Some(m.gid());
            meta.inode = m.ino();
            meta.ctime = i32::try_from(m.ctime_nsec()).ok().and_then(|ns| Timestamp::new(m.ctime(), ns).ok());
        }
        if m.is_symlink() {
            return match std::fs::read_link(&path) {
                Ok(to) => Some(self.entry(&name, NodeType::from_link(&to), meta, None)),
                Err(e) => {
                    self.watch.problem(&name, reason(&e));
                    None
                }
            };
        }
        if m.is_dir() {
            let base = name.rsplit('/').next().unwrap_or(&name);
            if self.what.skip_regenerable && (matches!(base, "node_modules" | "__pycache__") || is_cache(&path)) {
                self.watch.skipped_folders.fetch_add(1, Relaxed);
                return None;
            }
            if !self.what.empty.contains(&name) {
                match std::fs::read_dir(&path) {
                    Ok(list) => {
                        let mut inside: Vec<_> = list.flatten().map(|e| e.file_name()).collect();
                        inside.sort();
                        for f in inside.into_iter().rev() {
                            // a name that is no valid text cannot be stored under its own name
                            match f.to_str() {
                                Some(s) => self.stack.push(Next::Path(path.join(&f), format!("{name}/{s}"))),
                                None => self.watch.problem(&format!("{name}/{}", f.to_string_lossy()), "its name is not valid text"),
                            }
                        }
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
                    Err(e) => self.watch.problem(&name, reason(&e)),
                }
            }
            return Some(self.entry(&name, NodeType::Dir, meta, None));
        }
        if !m.is_file() {
            return None; // sockets and pipes live only as long as their program
        }
        let held = if self.what.database { None } else { self.sqlite(&path, &name)? };
        // after the database is held: its log then contains all it needs
        meta.size = if held.is_some() { std::fs::metadata(&path).map_or(m.len(), |m| m.len()) } else { m.len() };
        if self.what.database {
            // never "unchanged": it is written in place all the time
            meta.ctime = Some(Timestamp::now());
        }
        self.watch.files.fetch_add(1, Relaxed);
        let open = Open::File(Box::new(FileOpen { path, name: name.clone(), size: meta.size, database: self.what.database, watch: self.watch.clone(), held }));
        Some(self.entry(&name, NodeType::File, meta, Some(open)))
    }

    /// `None`: this file is left out (SQLite's shared memory, made again on
    /// opening). A database in use, or its log, comes with the hold on it.
    #[allow(clippy::option_option)]
    fn sqlite(&mut self, path: &Path, name: &str) -> Option<Option<Arc<Held>>> {
        let beside = |tail: &str| {
            let mut s = path.as_os_str().to_owned();
            s.push(tail);
            PathBuf::from(s)
        };
        if let Some(base) = name.strip_suffix("-shm") {
            let db = PathBuf::from(path.to_string_lossy().strip_suffix("-shm").unwrap_or_default());
            if !base.is_empty() && is_sqlite(&db) {
                return None;
            }
        }
        // let go of it once its log has been handed out (or there is none)
        if let Some((log, held)) = self.guard.take() {
            if log == path {
                return Some(Some(held));
            }
        }
        // in use only: opening one nobody uses would make files beside it
        if !beside("-shm").exists() || !beside("-wal").exists() || !is_sqlite(path) {
            return Some(None);
        }
        match Held::hold(path) {
            Ok(h) => {
                let h = Arc::new(h);
                self.guard = Some((beside("-wal"), h.clone()));
                Some(Some(h))
            }
            // read as an ordinary file then; SQLite repairs most such copies, not all
            Err(e) => {
                self.watch.problem(name, format!("a program was writing to this database, and it could not be held still ({e}): the copy may be incomplete"));
                Some(None)
            }
        }
    }
}

fn is_sqlite(p: &Path) -> bool {
    let mut head = [0u8; 16];
    File::open(p).and_then(|mut f| f.read_exact(&mut head)).is_ok() && &head == b"SQLite format 3\0"
}

impl Iterator for Walk {
    type Item = RusticResult<ReadSourceEntry<Open>>;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            if self.watch.cancelled() || self.until.is_some_and(|t| Instant::now() > t) {
                if !self.stack.is_empty() {
                    self.stopped_early.store(true, Relaxed);
                }
                return None;
            }
            let next = self.stack.pop()?;
            if let Some(e) = self.step(next) {
                return Some(Ok(e));
            }
        }
    }
}

/// An SQLite database whose log cannot be folded away or restarted: an open
/// read transaction. Writers go on.
pub struct Held(#[expect(dead_code, reason = "held, not used: closing it lets go")] Mutex<rusqlite::Connection>);

impl Held {
    fn hold(path: &Path) -> rusqlite::Result<Self> {
        let c = rusqlite::Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
        c.busy_timeout(std::time::Duration::from_millis(500))?;
        c.execute_batch("BEGIN; SELECT count(*) FROM sqlite_master;")?;
        Ok(Self(Mutex::new(c)))
    }
}

pub enum Open {
    Bytes(Vec<u8>),
    File(Box<FileOpen>),
}

pub struct FileOpen {
    path: PathBuf,
    name: String,
    size: u64,
    database: bool,
    watch: Arc<Watch>,
    held: Option<Arc<Held>>,
}

impl ReadSourceOpen for Open {
    type Reader = Box<dyn Read + Send + 'static>;

    fn open(self) -> RusticResult<Self::Reader> {
        match self {
            Open::Bytes(b) => Ok(Box::new(Cursor::new(b))),
            Open::File(f) => match File::open(&f.path) {
                Ok(file) => {
                    *f.watch.now.lock().unwrap() = f.name.clone();
                    Ok(Box::new(FileRead { file, left: f.size, of: f, padding: false }))
                }
                // gone since it was listed
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err(RusticError::new(ErrorKind::InputOutput, "gone")),
                Err(e) => {
                    f.watch.problem(&f.name, reason(&e));
                    Err(RusticError::new(ErrorKind::InputOutput, "not readable"))
                }
            },
        }
    }
}

/// Reads exactly the size the file had when it was listed: what is appended
/// meanwhile belongs to the next backup.
struct FileRead {
    file: File,
    left: u64,
    of: Box<FileOpen>,
    padding: bool,
}

impl Read for FileRead {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.of.watch.cancelled() {
            return Err(std::io::Error::other("cancelled"));
        }
        let want = buf.len().min(usize::try_from(self.left).unwrap_or(usize::MAX));
        if want == 0 {
            return Ok(0);
        }
        if self.padding {
            buf[..want].fill(0);
            self.left -= want as u64;
            return Ok(want);
        }
        let start = Instant::now();
        let n = match self.file.read(&mut buf[..want]) {
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => return Err(e),
            Err(e) => {
                self.of.watch.problem(&self.of.name, reason(&e));
                return Err(e);
            }
        };
        if n == 0 {
            if self.of.database {
                self.padding = true;
                return self.read(buf);
            }
            self.of.watch.problem(&self.of.name, "it got shorter while it was being read");
            return Err(std::io::Error::other("shorter"));
        }
        self.left -= n as u64;
        self.of.watch.bytes.fetch_add(n as u64, Relaxed);
        quiet::breathe(start.elapsed());
        Ok(n)
    }
}

impl Drop for FileRead {
    fn drop(&mut self) {
        self.of.held = None;
    }
}
