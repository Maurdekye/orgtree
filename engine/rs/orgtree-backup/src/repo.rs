//! The repository: one snapshot per part, and one that ties a run's parts
//! together. Only that last one makes a backup; parts without it are the
//! progress of a run that did not finish, and the next run builds on them.
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Context, Result};
use rustic_core::repofile::SnapshotFile;
use rustic_core::{
    BackupOptions, CheckOptions, ConfigOptions, Credentials, FileType, IndexedFullStatus, IndexedIdsStatus, KeyOptions, OpenStatus, ParentOptions,
    PruneOptions, ReadBackend, ReadSubsetOption, Repository, RepositoryBackends, RepositoryOptions, RusticError, SnapshotGroupCriterion, SnapshotOptions,
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::source::{Source, Watch, What};
use crate::store::Store;

/// the label of the snapshot that makes a run a backup
const WHOLE: &str = "orgtree-backup";

pub fn lib(e: Box<RusticError>) -> anyhow::Error {
    let said = e.display_log();
    anyhow!("{}", said.lines().next().unwrap_or("unknown error").trim_start_matches("Error: "))
}

pub struct Repo {
    base: Repository<OpenStatus>,
    ids: Option<Repository<IndexedIdsStatus>>,
    store: Arc<Store>,
    lock: Option<std::fs::File>,
    pub made: bool,
}

impl Repo {
    pub fn open(dir: &Path, key: &str, create: bool) -> Result<Self> {
        let store = Arc::new(Store::new(dir).map_err(lib)?);
        let new = Self::closed(&store)?;
        let there = new.config_id().map_err(lib)?.is_some();
        let pass = Credentials::password(key);
        let base = if there {
            new.open(&pass).map_err(|e| if e.is_incorrect_password() { anyhow!("the recovery key does not fit this backup folder") } else { lib(e) })?
        } else if create {
            std::fs::create_dir_all(dir).with_context(|| format!("could not make {}", dir.display()))?;
            if std::fs::read_dir(dir)?.next().is_some() {
                bail!("{} is not empty and holds no backups", dir.display());
            }
            new.init(&pass, &KeyOptions::default(), &ConfigOptions::default()).map_err(lib)?
        } else {
            bail!("there are no backups in {}", dir.display());
        };
        Ok(Self { base, ids: None, store, lock: None, made: !there })
    }

    fn write_here(&mut self) -> Result<()> {
        if self.lock.is_none() {
            self.lock = Some(self.store.lock()?);
        }
        Ok(())
    }

    fn closed(store: &Arc<Store>) -> Result<Repository<()>> {
        // its own cache would be a second copy of a repository that is a local folder anyway
        Repository::new(&RepositoryOptions::default().no_cache(true), &RepositoryBackends::new(store.clone(), None)).map_err(lib)
    }

    /// Opened once more, to read the index as it is now. With the key itself: deriving it takes a second.
    fn again(&self) -> Result<Repository<OpenStatus>> {
        Self::closed(&self.store)?.open(&Credentials::Masterkey(self.base.key())).map_err(lib)
    }

    pub fn full(&self) -> Result<Repository<IndexedFullStatus>> {
        self.again()?.to_indexed().map_err(lib)
    }

    fn snapshot(label: &str, run: &str, description: Option<String>) -> Result<SnapshotFile> {
        let mut o = SnapshotOptions::default().label(label.to_string()).host("orgtree".to_string()).add_tags(run).map_err(lib)?;
        o.description = description;
        o.to_snapshot().map_err(lib)
    }

    /// What the next run of a part compares with: the newest try, which may
    /// have stopped halfway, and the newest one in a finished backup.
    fn before(&self, label: &str) -> Result<Vec<String>> {
        let mut all = self.base.get_all_snapshots().map_err(lib)?;
        all.sort_by(|a, b| b.time.cmp(&a.time));
        let whole: Vec<String> = all.iter().filter(|s| s.label == WHOLE).flat_map(|s| s.tags.iter().cloned().collect::<Vec<_>>()).collect();
        let mine: Vec<_> = all.iter().filter(|s| s.label == label).collect();
        let mut ids: Vec<String> = mine.first().into_iter().chain(mine.iter().find(|s| whole.iter().any(|run| s.tags.contains(run)))).map(|s| s.id.to_hex().to_string()).collect();
        ids.dedup();
        Ok(ids)
    }

    pub fn part(&mut self, name: &str, run: &str, what: What, point_s: u64, watch: &Arc<Watch>) -> Result<Value> {
        self.write_here()?;
        let what = Arc::new(what);
        let mut wait = Duration::from_secs(point_s.max(1));
        let mut stored = 0;
        let mut points = 0;
        loop {
            watch.clear_problems();
            let ids = match self.ids.take() {
                Some(r) => r,
                None => self.again()?.to_indexed_ids().map_err(lib)?,
            };
            let parents = ParentOptions::default().group_by(SnapshotGroupCriterion::new()).parents(self.before(name)?);
            let force = parents.parents.is_empty();
            let opts = BackupOptions::default().no_scan(true).parent_opts(parents.force(force));
            let stopped_early = Arc::new(AtomicBool::new(false));
            let src = Source { what: what.clone(), watch: watch.clone(), until: Some(Instant::now() + wait), stopped_early: stopped_early.clone() };
            let snap = ids.archive(&opts, &src, Self::snapshot(name, run, None)?, &[PathBuf::from(name)]).map_err(lib)?;
            let sum = snap.summary.clone().unwrap_or_default();
            stored += sum.data_added_packed;
            if sum.data_added == 0 {
                self.ids = Some(ids); // still knows everything there is
            }
            if watch.cancelled() {
                bail!("stopped");
            }
            if !stopped_early.load(Relaxed) {
                return Ok(json!({
                    "part": name, "snapshot": snap.id.to_hex().to_string(), "files": sum.total_files_processed, "bytes": sum.total_bytes_processed,
                    "stored": stored, "new_files": sum.files_new, "changed_files": sum.files_changed, "points": points, "problems": watch.problems(),
                }));
            }
            points += 1;
            // even a part that takes longer than this only to list gets done
            wait *= 2;
        }
    }

    pub fn finish(&mut self, run: &str, info: &Value) -> Result<Value> {
        self.write_here()?;
        let ids = self.again()?.to_indexed_ids().map_err(lib)?;
        let src = Source { what: Arc::default(), watch: Arc::default(), until: None, stopped_early: Arc::default() };
        let opts = BackupOptions::default().no_scan(true).parent_opts(ParentOptions::default().force(true));
        let snap = ids.archive(&opts, &src, Self::snapshot(WHOLE, run, Some(info.to_string()))?, &[PathBuf::from(WHOLE)]).map_err(lib)?;
        Ok(json!({"snapshot": snap.id.to_hex().to_string()}))
    }

    pub fn list(&self) -> Result<Value> {
        let mut all = self.base.get_all_snapshots().map_err(lib)?;
        all.retain(|s| s.label == WHOLE);
        all.sort_by(|a, b| b.time.cmp(&a.time));
        let rows: Vec<Value> = all
            .iter()
            .map(|s| {
                let info: Value = s.description.as_deref().and_then(|d| serde_json::from_str(d).ok()).unwrap_or(Value::Null);
                json!({"run": s.tags.iter().next(), "finished": s.time.timestamp().to_string(), "info": info})
            })
            .collect();
        Ok(json!({ "backups": rows }))
    }

    pub fn check(&self, n: u32, of: u32) -> Result<Value> {
        let opts = CheckOptions::default().read_data(of > 0).read_data_subset(ReadSubsetOption::IdSubSet((n, of.max(1))));
        let found = self.base.check(opts).map_err(lib)?;
        let errors: Vec<String> = found.0.iter().filter(|(l, _)| format!("{l:?}") == "Error").map(|(_, e)| e.to_string()).collect();
        Ok(json!({"sound": errors.is_empty(), "errors": errors.iter().take(20).collect::<Vec<_>>(), "error_count": errors.len()}))
    }

    /// Every stored piece's name is the hash of its contents.
    pub fn verify_new(&self, watch: &Watch) -> Result<Value> {
        let written = std::mem::take(&mut *self.store.notes.written.lock().unwrap());
        let (mut bytes, mut bad) = (0u64, vec![]);
        for id in &written {
            if watch.cancelled() {
                bail!("stopped");
            }
            let start = Instant::now();
            match self.store.read_full(FileType::Pack, id) {
                Ok(b) => {
                    bytes += b.len() as u64;
                    if hex::encode(Sha256::digest(&b)) != id.to_hex().as_str() {
                        bad.push(id.to_hex().to_string());
                    }
                }
                Err(_) => bad.push(id.to_hex().to_string()),
            }
            crate::quiet::breathe(start.elapsed());
        }
        Ok(json!({"pieces": written.len(), "bytes": bytes, "bad": bad}))
    }

    pub fn keep(&mut self, runs: &[String]) -> Result<Value> {
        self.write_here()?;
        self.ids = None;
        let all = self.base.get_all_snapshots().map_err(lib)?;
        let gone: Vec<_> = all.iter().filter(|s| !runs.iter().any(|r| s.tags.contains(r))).map(|s| s.id).collect();
        if !gone.is_empty() {
            self.base.delete_snapshots(&gone).map_err(lib)?;
        }
        // one process writes to the repository, so nothing has to wait for another
        let opts = PruneOptions::default().instant_delete(true);
        let plan = self.base.prune_plan(&opts).map_err(lib)?;
        self.base.prune(&opts, plan).map_err(lib)?;
        Ok(json!({"removed": gone.len()}))
    }
}
