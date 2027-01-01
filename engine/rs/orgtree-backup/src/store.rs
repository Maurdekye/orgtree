//! The folder a backup is written to. Around rustic's own access to it:
//! notes in the folder which packs were written, so they can be read back, and reads packs in
//! blocks that it keeps while they are in use, so a restore reads each one once and not piece by piece.
//! And it writes each file under another name first: rustic writes in place, so
//! an abrupt end left half a file under a finished one's name.
use std::collections::VecDeque;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use bytes::Bytes;
use rustic_core::{BytesList, ErrorKind, FileType, Id, ReadBackend, RusticError, RusticResult, WriteBackend};
use sha2::{Digest, Sha256};

#[derive(Debug, Default)]
pub struct Notes {
    /// the blocks used last, the newest at the end
    kept: Mutex<VecDeque<((Id, u32), Bytes)>>,
    /// one thread reads a block and the others wait for it; each block belongs to one of these
    reading: [Mutex<()>; READERS],
    #[cfg(test)]
    read: std::sync::atomic::AtomicUsize,
}

#[derive(Debug)]
pub struct Store {
    inner: rustic_backend::LocalBackend,
    dir: PathBuf,
    pub notes: Arc<Notes>,
}

/// Packs are read in blocks of this size. Not whole: after some daily backups the files of one folder lie
/// in more packs than fit in memory, and each small file would cost a whole pack (measured: 276 GB read from 5 GB).
const BLOCK: u32 = 1 << 20;
/// so the packs take at most 256 MB, and 4 more while they are read
const KEEP: usize = 256;
const READERS: usize = 4;
/// in the repository's folder; restic does not look at it
const UNFINISHED: &str = "unfinished";
const LOCK: &str = "orgtree.lock";
/// packs that were written and not read back yet, one name per line: also those of a run that was killed
const UNPROVEN: &str = "orgtree-unproven.txt";
/// packs known to be damaged, one name per line
const DAMAGED: &str = "orgtree-damaged.txt";

impl Store {
    pub fn new(dir: &Path) -> RusticResult<Self> {
        Ok(Self { dir: dir.to_path_buf(), inner: rustic_backend::LocalBackend::new(dir.to_string_lossy(), std::iter::empty::<(String, String)>())?, notes: Arc::default() })
    }
}

impl Store {
    /// The right to write here, for as long as the file is open. Reading needs
    /// none: the list can be opened while a backup runs. False: this folder
    /// cannot lock, so another Orgtree may be writing too.
    pub fn lock(&self) -> anyhow::Result<(File, bool)> {
        let f = File::options().create(true).truncate(false).write(true).open(self.dir.join(LOCK))?;
        match f.try_lock() {
            Ok(()) => {}
            Err(fs::TryLockError::WouldBlock) => anyhow::bail!("another Orgtree is using this backup folder"),
            // some network folders cannot lock
            Err(fs::TryLockError::Error(_)) => return Ok((f, false)),
        }
        // what a killed run left
        let _ = fs::remove_dir_all(self.dir.join(UNFINISHED));
        Ok((f, true))
    }

    fn noted(&self, file: &str) -> Vec<Id> {
        let mut ids: Vec<Id> = fs::read_to_string(self.dir.join(file)).unwrap_or_default().lines().filter_map(|l| l.trim().parse().ok()).collect();
        ids.sort();
        ids.dedup();
        ids
    }

    /// Written since the last time everything written was read back.
    pub fn unproven(&self) -> Vec<Id> {
        self.noted(UNPROVEN)
    }

    /// `proven` were read back whole.
    pub fn proven(&self, proven: &[Id]) -> std::io::Result<()> {
        let left: Vec<Id> = self.unproven().into_iter().filter(|id| !proven.contains(id)).collect();
        self.note(UNPROVEN, &left)
    }

    pub fn damaged(&self) -> Vec<Id> {
        self.noted(DAMAGED)
    }

    pub fn set_damaged(&self, ids: &[Id]) -> std::io::Result<()> {
        self.note(DAMAGED, ids)
    }

    fn note(&self, file: &str, ids: &[Id]) -> std::io::Result<()> {
        let to = self.dir.join(file);
        if ids.is_empty() {
            return match fs::remove_file(to) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
                _ => Ok(()),
            };
        }
        let tmp = self.dir.join(format!("{file}.{}", std::process::id()));
        fs::write(&tmp, ids.iter().map(|id| format!("{}\n", &*id.to_hex())).collect::<String>())?;
        fs::rename(tmp, to)
    }

    /// Is a pack's name the hash of what it holds? Its size in bytes, None when it is not.
    pub fn whole(&self, id: &Id) -> Option<u64> {
        let b = self.inner.read_full(FileType::Pack, id).ok()?;
        (hex::encode(Sha256::digest(&b)) == id.to_hex().as_str()).then_some(b.len() as u64)
    }

    /// Block `n` of a pack: shorter at the pack's end, and empty when it can't be read. That is kept too, so
    /// that the many pieces of a bad block don't each wait for the disk to give up.
    fn block(&self, id: &Id, n: u32) -> Bytes {
        let key = (*id, n);
        let kept = || {
            let mut k = self.notes.kept.lock().unwrap_or_else(PoisonError::into_inner);
            let at = k.iter().position(|(have, _)| *have == key)?;
            let b = k.remove(at)?;
            k.push_back(b.clone());
            Some(b.1)
        };
        if let Some(b) = kept() {
            return b;
        }
        let _reading = self.notes.reading[(id.to_hex().as_bytes()[0] as usize + n as usize) % READERS].lock().unwrap_or_else(PoisonError::into_inner);
        // another thread may have read it while this one waited
        if let Some(b) = kept() {
            return b;
        }
        let b = Bytes::from(self.read_block(id, n).unwrap_or_default());
        #[cfg(test)]
        self.notes.read.fetch_add(b.len(), std::sync::atomic::Ordering::Relaxed);
        let mut k = self.notes.kept.lock().unwrap_or_else(PoisonError::into_inner);
        k.push_back((key, b.clone()));
        if k.len() > KEEP {
            k.pop_front();
        }
        b
    }

    fn read_block(&self, id: &Id, n: u32) -> std::io::Result<Vec<u8>> {
        let mut f = File::open(self.place(FileType::Pack, id))?;
        let (start, len) = (u64::from(n) * u64::from(BLOCK), f.metadata()?.len());
        let size = len.saturating_sub(start).min(u64::from(BLOCK));
        let mut b = Vec::with_capacity(size as usize);
        f.seek(SeekFrom::Start(start))?;
        f.take(size).read_to_end(&mut b)?;
        Ok(b)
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
        // with this process in the name: where nothing can be locked, another one may write the same piece
        let from = unfinished.join(format!("{}-{}-{}", std::process::id(), tpe.dirname(), &*id.to_hex()));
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
        let end = offset + length;
        // a copy: a part of the block would keep all of it in memory
        let mut piece = Vec::with_capacity(length as usize);
        let mut at = offset;
        while at < end {
            let (n, from) = (at / BLOCK, (at % BLOCK) as usize);
            let to = (end - n * BLOCK).min(BLOCK) as usize;
            let b = self.block(id, n);
            let Some(part) = b.get(from..to) else {
                // a block with a bad spot may still give this piece; if not, this says why
                return self.inner.read_partial(tpe, id, cacheable, offset, length);
            };
            piece.extend_from_slice(part);
            at = n * BLOCK + to as u32;
        }
        Ok(piece.into())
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
        // before the piece itself: one that is not noted would never be read back after a kill
        if tpe == FileType::Pack {
            let noted = File::options().create(true).append(true).open(self.dir.join(UNPROVEN)).and_then(|mut f| f.write_all(format!("{}\n", &*id.to_hex()).as_bytes()));
            noted.map_err(|e| RusticError::with_source(ErrorKind::InputOutput, "could not write to the backup folder", e))?;
        }
        self.write(tpe, id, &content).map_err(|e| {
            let full = e.kind() == std::io::ErrorKind::StorageFull;
            RusticError::with_source(ErrorKind::InputOutput, if full { "the backup disk is full" } else { "could not write to the backup folder" }, e)
        })?;
        Ok(())
    }
    fn remove(&self, tpe: FileType, id: &Id, cacheable: bool) -> RusticResult<()> {
        self.inner.remove(tpe, id, cacheable)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::Ordering::Relaxed;

    fn id(n: usize) -> Id {
        format!("{n:064x}").parse().unwrap()
    }

    /// a folder with these packs, and what each holds
    fn store(name: &str, packs: usize, size: usize) -> (PathBuf, Store, Vec<Vec<u8>>) {
        let dir = std::env::temp_dir().join(format!("orgtree-store-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let s = Store::new(&dir).unwrap();
        let all: Vec<Vec<u8>> = (0..packs).map(|p| (0..size).map(|i| (i / 7 + i / 4093 + p) as u8).collect()).collect();
        for (p, b) in all.iter().enumerate() {
            let to = s.place(FileType::Pack, &id(p));
            fs::create_dir_all(to.parent().unwrap()).unwrap();
            fs::write(to, b).unwrap();
        }
        (dir, s, all)
    }

    fn piece(s: &Store, p: usize, at: usize, len: usize) -> RusticResult<Bytes> {
        s.read_partial(FileType::Pack, &id(p), false, at as u32, len as u32)
    }

    #[test]
    fn a_pack_in_use_stays_while_more_than_fit_go_by() {
        let packs = KEEP * 2 + 20;
        let (dir, s, all) = store("use", packs, 10_000);
        for p in 1..packs {
            assert_eq!(piece(&s, 0, p * 10, 10).unwrap(), all[0][p * 10..p * 10 + 10]);
            assert_eq!(piece(&s, p, 500, 100).unwrap(), all[p][500..600]);
        }
        assert_eq!(s.notes.read.load(Relaxed), packs * 10_000, "each pack once");
        assert_eq!(s.notes.kept.lock().unwrap().len(), KEEP);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_small_piece_costs_a_block_and_not_the_pack() {
        let block = BLOCK as usize;
        let (dir, s, all) = store("block", 1, block * 3 + 1000);
        assert_eq!(piece(&s, 0, block * 2 + 5, 100).unwrap(), all[0][block * 2 + 5..block * 2 + 105]);
        assert_eq!(s.notes.read.load(Relaxed), block);
        // over two edges, to the very end
        assert_eq!(piece(&s, 0, block - 3, block * 2 + 1003).unwrap(), all[0][block - 3..]);
        assert_eq!(s.notes.read.load(Relaxed), block * 3 + 1000);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn many_threads_on_one_pack_read_it_once() {
        let size = BLOCK as usize * 8;
        let (dir, s, all) = store("threads", 1, size);
        let start = std::sync::Barrier::new(32);
        std::thread::scope(|t| {
            for n in 0..32 {
                let (s, all, start) = (&s, &all, &start);
                t.spawn(move || {
                    start.wait();
                    for k in 0..50 {
                        let at = (n * 50 + k) * 5000;
                        assert_eq!(piece(s, 0, at, 5000).unwrap(), all[0][at..at + 5000]);
                    }
                });
            }
        });
        assert_eq!(s.notes.read.load(Relaxed), size);
        let _ = fs::remove_dir_all(dir);
    }

    /// nobody waits for ever, and nobody gets wrong bytes, when the read they wait for fails
    #[test]
    fn a_read_that_fails_fails_for_each_who_waits_and_for_no_other() {
        let (dir, s, all) = store("fails", 2, 10_000);
        fs::remove_file(s.place(FileType::Pack, &id(0))).unwrap();
        let start = std::sync::Barrier::new(16);
        std::thread::scope(|t| {
            for n in 0..16 {
                let (s, all, start) = (&s, &all, &start);
                t.spawn(move || {
                    start.wait();
                    assert!(piece(s, 0, n * 10, 10).is_err());
                    assert_eq!(piece(s, 1, n * 10, 10).unwrap(), all[1][n * 10..n * 10 + 10]);
                    assert!(piece(s, 1, 9_995, 10).is_err(), "past the end");
                });
            }
        });
        // a thread that ended abruptly while it read blocks nobody
        let _ = std::thread::scope(|t| t.spawn(|| { let _all: Vec<_> = s.notes.reading.iter().map(|m| m.lock().unwrap()).collect(); panic!("as meant") }).join());
        s.notes.kept.lock().unwrap().clear();
        assert_eq!(piece(&s, 1, 0, 10).unwrap(), all[1][..10]);
        // the pack can be read again: the piece itself is asked for, although the block is noted as unreadable
        assert!(piece(&s, 0, 0, 10).is_err());
        fs::write(s.place(FileType::Pack, &id(0)), &all[0]).unwrap();
        assert_eq!(piece(&s, 0, 0, 10).unwrap(), all[0][..10]);
        let _ = fs::remove_dir_all(dir);
    }
}
