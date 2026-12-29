//! The folder a backup is written to. Around rustic's own access to it:
//! notes which packs a run wrote, so they can be read back, and keeps the last
//! packs in memory, so a restore reads each one once and not piece by piece.
//! And it writes each file under another name first: rustic writes in place, so
//! an abrupt end left half a file under a finished one's name.
use std::collections::VecDeque;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use rustic_core::{BytesList, ErrorKind, FileType, Id, ReadBackend, RusticError, RusticResult, WriteBackend};

#[derive(Debug, Default)]
pub struct Notes {
    pub written: Mutex<Vec<Id>>,
    kept: Mutex<VecDeque<(Id, Bytes)>>,
}

#[derive(Debug)]
pub struct Store {
    inner: rustic_backend::LocalBackend,
    dir: PathBuf,
    pub notes: Arc<Notes>,
}

/// packs are 32 MB and up; a restore works on a few at a time
const KEEP: usize = 12;
/// in the repository's folder; restic does not look at it
const UNFINISHED: &str = "unfinished";
const LOCK: &str = "orgtree.lock";

impl Store {
    pub fn new(dir: &Path) -> RusticResult<Self> {
        Ok(Self { dir: dir.to_path_buf(), inner: rustic_backend::LocalBackend::new(dir.to_string_lossy(), std::iter::empty::<(String, String)>())?, notes: Arc::default() })
    }
}

impl Store {
    /// The right to write here, for as long as the file is open. Reading needs
    /// none: the list can be opened while a backup runs.
    pub fn lock(&self) -> anyhow::Result<File> {
        let f = File::options().create(true).truncate(false).write(true).open(self.dir.join(LOCK))?;
        match f.try_lock() {
            Ok(()) => {}
            Err(fs::TryLockError::WouldBlock) => anyhow::bail!("another Orgtree is using this backup folder"),
            // some network folders cannot lock
            Err(fs::TryLockError::Error(_)) => {}
        }
        // what a killed run left
        let _ = fs::remove_dir_all(self.dir.join(UNFINISHED));
        Ok(f)
    }

    fn place(&self, tpe: FileType, id: &Id) -> PathBuf {
        let name = id.to_hex();
        match tpe {
            FileType::Config => self.dir.join("config"),
            FileType::Pack => self.dir.join("data").join(&name[..2]).join(&*name),
            _ => self.dir.join(tpe.dirname()).join(&*name),
        }
    }

    fn write(&self, tpe: FileType, id: &Id, content: &BytesList) -> std::io::Result<()> {
        let (to, unfinished) = (self.place(tpe, id), self.dir.join(UNFINISHED));
        fs::create_dir_all(&unfinished)?;
        let from = unfinished.join(format!("{}-{}", tpe.dirname(), &*id.to_hex()));
        let mut f = File::create(&from)?;
        for b in content.slice() {
            f.write_all(b)?;
        }
        f.sync_all()?;
        drop(f);
        if let Some(up) = to.parent() {
            fs::create_dir_all(up)?;
        }
        // a virus scanner may hold a new file for a moment
        let mut tries = 0;
        while let Err(e) = fs::rename(&from, &to) {
            tries += 1;
            if tries > 20 {
                return Err(e);
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        Ok(())
    }
}

impl ReadBackend for Store {
    fn location(&self) -> String {
        self.inner.location()
    }
    fn list_with_size(&self, tpe: FileType) -> RusticResult<Vec<(Id, u32)>> {
        self.inner.list_with_size(tpe)
    }
    fn read_full(&self, tpe: FileType, id: &Id) -> RusticResult<Bytes> {
        self.inner.read_full(tpe, id)
    }
    fn read_partial(&self, tpe: FileType, id: &Id, cacheable: bool, offset: u32, length: u32) -> RusticResult<Bytes> {
        // tree packs are read once at random; data packs in order
        if tpe != FileType::Pack || cacheable {
            return self.inner.read_partial(tpe, id, cacheable, offset, length);
        }
        let range = offset as usize..offset as usize + length as usize;
        if let Some((_, b)) = self.notes.kept.lock().unwrap().iter().find(|(k, _)| k == id) {
            if range.end <= b.len() {
                return Ok(b.slice(range));
            }
        }
        let Ok(all) = self.inner.read_full(tpe, id) else {
            // a pack with a bad spot may still give this piece
            return self.inner.read_partial(tpe, id, cacheable, offset, length);
        };
        if range.end > all.len() {
            return self.inner.read_partial(tpe, id, cacheable, offset, length);
        }
        let piece = all.slice(range);
        let mut kept = self.notes.kept.lock().unwrap();
        if !kept.iter().any(|(k, _)| k == id) {
            kept.push_back((*id, all));
            if kept.len() > KEEP {
                kept.pop_front();
            }
        }
        Ok(piece)
    }
    fn warmup_path(&self, tpe: FileType, id: &Id) -> String {
        self.inner.warmup_path(tpe, id)
    }
}

impl WriteBackend for Store {
    fn create(&self) -> RusticResult<()> {
        self.inner.create()
    }
    fn write_bytes(&self, tpe: FileType, id: &Id, _cacheable: bool, content: BytesList) -> RusticResult<()> {
        self.write(tpe, id, &content).map_err(|e| {
            let full = e.kind() == std::io::ErrorKind::StorageFull;
            RusticError::with_source(ErrorKind::InputOutput, if full { "the backup disk is full" } else { "could not write to the backup folder" }, e)
        })?;
        if tpe == FileType::Pack {
            self.notes.written.lock().unwrap().push(*id);
        }
        Ok(())
    }
    fn remove(&self, tpe: FileType, id: &Id, cacheable: bool) -> RusticResult<()> {
        self.inner.remove(tpe, id, cacheable)
    }
}
