//! The folder a backup is written to. Around rustic's own access to it:
//! notes which packs a run wrote, so they can be read back, and keeps the last
//! packs in memory, so a restore reads each one once and not piece by piece.
use std::collections::VecDeque;
use std::path::Path;
use std::sync::{Arc, Mutex};

use bytes::Bytes;
use rustic_core::{BytesList, FileType, Id, ReadBackend, RusticResult, WriteBackend};

#[derive(Debug, Default)]
pub struct Notes {
    pub written: Mutex<Vec<Id>>,
    kept: Mutex<VecDeque<(Id, Bytes)>>,
}

#[derive(Debug)]
pub struct Store {
    inner: rustic_backend::LocalBackend,
    pub notes: Arc<Notes>,
}

/// packs are 32 MB and up; a restore works on a few at a time
const KEEP: usize = 12;

impl Store {
    pub fn new(dir: &Path) -> RusticResult<Self> {
        Ok(Self { inner: rustic_backend::LocalBackend::new(dir.to_string_lossy(), std::iter::empty::<(String, String)>())?, notes: Arc::default() })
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
    fn write_bytes(&self, tpe: FileType, id: &Id, cacheable: bool, content: BytesList) -> RusticResult<()> {
        self.inner.write_bytes(tpe, id, cacheable, content)?;
        if tpe == FileType::Pack {
            self.notes.written.lock().unwrap().push(*id);
        }
        Ok(())
    }
    fn remove(&self, tpe: FileType, id: &Id, cacheable: bool) -> RusticResult<()> {
        self.inner.remove(tpe, id, cacheable)
    }
}
