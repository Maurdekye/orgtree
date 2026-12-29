//! Getting things out of a backup. rustic's own restore ends at the first
//! damaged piece; here such a file is named and everything else comes back.
//! A restore that was interrupted can be started again: files that are
//! already there, whole, are not read a second time.
use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::sync_channel;
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use anyhow::{bail, Context, Result};
use rustic_core::jiff::Timestamp;
use rustic_core::repofile::{Node, NodeType};
use rustic_core::{IndexedFullStatus, LsOptions, Repository};
use serde_json::{json, Value};

use crate::repo::{lib, Repo};
use crate::source::Watch;

pub struct Wanted {
    pub to: PathBuf,
    pub strip: String,
    pub only: Vec<String>,
    pub exclude: Vec<String>,
}

fn under(name: &str, top: &str) -> bool {
    top.is_empty() || name == top || name.strip_prefix(top).is_some_and(|r| r.starts_with('/'))
}

impl Wanted {
    /// where a name goes; None: not wanted
    fn place(&self, name: &str) -> Option<PathBuf> {
        if (!self.only.is_empty() && !self.only.iter().any(|o| under(name, o))) || self.exclude.iter().any(|x| under(name, x)) || !under(name, &self.strip) {
            return None;
        }
        let rest = name[self.strip.len()..].trim_start_matches('/');
        (!rest.is_empty()).then(|| self.to.join(rest.split('/').collect::<PathBuf>()))
    }
}

/// `a/b` for a stored path; None for one that would lead out of the target
fn plain(p: &Path) -> Option<String> {
    let mut names = vec![];
    for c in p.components() {
        match c {
            Component::Normal(n) => names.push(n.to_str()?),
            _ => return None,
        }
    }
    Some(names.join("/"))
}

const WORKERS: usize = 4;

pub fn restore(repo: &Repo, parts: &[String], want: &Wanted, watch: &Arc<Watch>) -> Result<Value> {
    watch.clear_problems();
    watch.files.store(0, Relaxed);
    watch.bytes.store(0, Relaxed);
    let full = repo.full()?;
    fs::create_dir_all(&want.to).with_context(|| format!("could not make {}", want.to.display()))?;
    let (already, disk_full) = (AtomicU64::new(0), AtomicBool::new(false));
    let mut folders: Vec<(PathBuf, Option<Timestamp>, Option<u32>)> = vec![];
    for snap in full.get_snapshots(parts).map_err(lib)? {
        let root = full.node_from_snapshot_and_path(&snap, "").map_err(lib)?;
        let (tx, rx) = sync_channel::<(String, PathBuf, Node)>(256);
        let rx = Mutex::new(rx);
        std::thread::scope(|s| -> Result<()> {
            for _ in 0..WORKERS {
                s.spawn(|| loop {
                    let Ok((name, to, node)) = rx.lock().unwrap().recv() else { return };
                    if watch.cancelled() || disk_full.load(Relaxed) {
                        continue; // empty the queue
                    }
                    *watch.now.lock().unwrap() = name.clone();
                    match file(&full, &node, &to) {
                        Ok(new) => {
                            if !new {
                                already.fetch_add(1, Relaxed);
                            }
                            watch.files.fetch_add(1, Relaxed);
                            watch.bytes.fetch_add(node.meta.size, Relaxed);
                        }
                        Err(e) => {
                            if e.downcast_ref::<std::io::Error>().is_some_and(|e| e.kind() == std::io::ErrorKind::StorageFull) {
                                disk_full.store(true, Relaxed);
                            }
                            watch.problem(&name, format!("{e:#}"));
                        }
                    }
                });
            }
            let tx = tx; // dropped at the end of this closure, which ends the workers
            for item in full.ls(&root, &LsOptions::default()).map_err(lib)? {
                if watch.cancelled() || disk_full.load(Relaxed) {
                    break;
                }
                let (path, node) = match item {
                    Ok(x) => x,
                    Err(e) => {
                        watch.problem("a folder", format!("its contents are damaged: {}", lib(e)));
                        continue;
                    }
                };
                let Some(name) = plain(&path) else {
                    watch.problem(&path.to_string_lossy(), "not a safe name");
                    continue;
                };
                let Some(to) = want.place(&name) else { continue };
                match &node.node_type {
                    NodeType::Dir => {
                        if let Err(e) = fs::create_dir_all(&to) {
                            watch.problem(&name, e.to_string());
                        }
                        folders.push((to, node.meta.mtime, node.meta.mode));
                    }
                    NodeType::File => {
                        if let Some(up) = to.parent() {
                            let _ = fs::create_dir_all(up);
                        }
                        let _ = tx.send((name, to, node));
                    }
                    t @ (NodeType::Symlink { .. }) => {
                        if let Err(e) = link(t.to_link(), &to) {
                            watch.problem(&name, format!("the link to {} was not made: {e}", t.to_link().display()));
                        }
                    }
                    _ => {}
                }
            }
            Ok(())
        })?;
    }
    if disk_full.load(Relaxed) {
        bail!("the disk is full");
    }
    if watch.cancelled() {
        bail!("stopped");
    }
    // children first: making a file changes its folder's date
    for (dir, mtime, mode) in folders.iter().rev() {
        finish_folder(dir, *mtime, *mode);
    }
    Ok(json!({"files": watch.files.load(Relaxed), "bytes": watch.bytes.load(Relaxed), "already_there": already.load(Relaxed), "problems": watch.problems()}))
}

fn time(t: Option<Timestamp>) -> Option<SystemTime> {
    t.map(SystemTime::from)
}

/// false: it was there already
fn file(repo: &Repository<IndexedFullStatus>, node: &Node, to: &Path) -> Result<bool> {
    let when = time(node.meta.mtime);
    if let Ok(m) = fs::symlink_metadata(to) {
        // the date is set last, so an unfinished file has another one
        if m.is_file() && m.len() == node.meta.size && when.is_some() && m.modified().ok() == when {
            return Ok(false);
        }
    }
    let mut w = Keep { w: BufWriter::with_capacity(1 << 20, File::create(to)?), n: 0, err: None };
    if let Err(e) = repo.dump(node, &mut w) {
        // the disk's own answer, not the library's text about it
        return Err(w.err.take().map_or_else(|| lib(e).context("its stored contents are damaged"), anyhow::Error::from));
    }
    w.flush()?;
    if w.n != node.meta.size {
        bail!("only {} of {} bytes were stored", w.n, node.meta.size);
    }
    let f = w.w.into_inner().map_err(|e| e.into_error())?;
    #[cfg(unix)]
    if let Some(mode) = node.meta.mode {
        use std::os::unix::fs::PermissionsExt;
        let _ = f.set_permissions(fs::Permissions::from_mode(mode & 0o777));
    }
    if let Some(t) = when {
        f.set_modified(t)?;
    }
    Ok(true)
}

struct Keep {
    w: BufWriter<File>,
    n: u64,
    err: Option<std::io::Error>,
}

impl Write for Keep {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        match self.w.write(b) {
            Ok(n) => {
                self.n += n as u64;
                Ok(n)
            }
            Err(e) => {
                let again = std::io::Error::from(e.kind());
                self.err = Some(e);
                Err(again)
            }
        }
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.w.flush()
    }
}

#[cfg(unix)]
fn link(target: &Path, at: &Path) -> std::io::Result<()> {
    let _ = fs::remove_file(at);
    std::os::unix::fs::symlink(target, at)
}

#[cfg(windows)]
fn link(target: &Path, at: &Path) -> std::io::Result<()> {
    let _ = fs::remove_file(at);
    let _ = fs::remove_dir(at);
    let real = at.parent().map_or_else(|| target.to_path_buf(), |p| p.join(target));
    if real.is_dir() {
        std::os::windows::fs::symlink_dir(target, at)
    } else {
        std::os::windows::fs::symlink_file(target, at)
    }
}

#[cfg(unix)]
fn finish_folder(dir: &Path, mtime: Option<Timestamp>, mode: Option<u32>) {
    use std::os::unix::fs::PermissionsExt;
    if let (Ok(f), Some(t)) = (File::open(dir), time(mtime)) {
        let _ = f.set_modified(t);
    }
    if let Some(m) = mode {
        let _ = fs::set_permissions(dir, fs::Permissions::from_mode(m & 0o777));
    }
}

#[cfg(windows)]
fn finish_folder(dir: &Path, mtime: Option<Timestamp>, _mode: Option<u32>) {
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    const FILE_WRITE_ATTRIBUTES: u32 = 0x100;
    if let (Ok(f), Some(t)) = (File::options().access_mode(FILE_WRITE_ATTRIBUTES).custom_flags(FILE_FLAG_BACKUP_SEMANTICS).open(dir), time(mtime)) {
        let _ = f.set_modified(t);
    }
}

pub fn ls(repo: &Repo, parts: &[String], path: &str) -> Result<Value> {
    let full = repo.full()?;
    let mut rows: Vec<(String, bool, u64, Option<String>)> = vec![];
    for snap in full.get_snapshots(parts).map_err(lib)? {
        // a part that has nothing at this path
        let Ok(node) = full.node_from_snapshot_and_path(&snap, path) else { continue };
        let Some(tree) = node.subtree else { continue };
        for n in full.get_tree(&tree).map_err(lib)?.nodes {
            let row = (n.name().to_string_lossy().into_owned(), n.is_dir(), n.meta.size, n.meta.mtime.map(|t| t.to_string()));
            match rows.iter_mut().find(|r| r.0 == row.0) {
                Some(r) if r.3.is_none() => *r = row, // a folder one part only passes through has no date
                Some(_) => {}
                None => rows.push(row),
            }
        }
    }
    rows.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.to_lowercase().cmp(&b.0.to_lowercase())));
    Ok(json!({"entries": rows.into_iter().map(|(name, dir, size, at)| json!({"name": name, "dir": dir, "size": size, "modified": at})).collect::<Vec<_>>()}))
}
