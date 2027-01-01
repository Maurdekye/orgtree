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
    BackupOptions, CheckOptions, ConfigOptions, Credentials, FileType, Id, IndexedFullStatus, IndexedIdsStatus, KeyOptions, OpenStatus, ParentOptions,
    PruneOptions, ReadBackend, RepairIndexOptions, Repository, RepositoryBackends, RepositoryOptions, RusticError, SnapshotGroupCriterion, SnapshotOptions, WriteBackend,
};
use serde_json::{json, Value};

use crate::source::{Source, Watch, What};
use crate::store::Store;

/// the label of the snapshot that makes a run a backup
const WHOLE: &str = "orgtree-backup";
/// how long a run that did not finish helps the next one
const UNFINISHED_DAYS: i64 = 7;

pub fn lib(e: Box<RusticError>) -> anyhow::Error {
    let said = e.display_log();
    anyhow!("{}", said.lines().next().unwrap_or("unknown error").trim_start_matches("Error: "))
}

pub struct Repo {
    base: Repository<OpenStatus>,
    ids: Option<Repository<IndexedIdsStatus>>,
    store: Arc<Store>,
    lock: Option<std::fs::File>,
    /// false once writing began in a folder that cannot lock
    locked: bool,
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
        Ok(Self { base, ids: None, store, lock: None, locked: false, made: !there })
    }

    fn write_here(&mut self) -> Result<()> {
        if self.lock.is_none() {
            let (f, locked) = self.store.lock()?;
            (self.lock, self.locked) = (Some(f), locked);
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

    /// The structure of every backup, and the contents of `n` of every `of` pieces (`of` 0: none).
    /// Damage that is found is remembered: tomorrow's check reads other pieces.
    pub fn check(&mut self, n: u32, of: u32, watch: &Watch) -> Result<Value> {
        let found = self.base.check(CheckOptions::default()).map_err(lib)?;
        let mut errors: Vec<String> = found.0.iter().filter(|(l, _)| format!("{l:?}") == "Error").map(|(_, e)| e.to_string()).collect();
        if of > 0 {
            let mine: Vec<Id> = self.store.list(FileType::Pack).map_err(lib)?.into_iter()
                .filter(|id| u32::from_str_radix(&id.to_hex()[..8], 16).unwrap_or(0) % of == n % of).collect();
            errors.extend(self.read(&mine, watch)?.iter().map(|id| format!("the piece {} is damaged", &*id.to_hex())));
        }
        Ok(json!({"sound": errors.is_empty(), "errors": errors.iter().take(20).collect::<Vec<_>>(), "error_count": errors.len()}))
    }

    /// Reads these packs; the ones that are not what they were, which are remembered.
    fn read(&self, ids: &[Id], watch: &Watch) -> Result<Vec<Id>> {
        watch.files.store(0, Relaxed);
        watch.bytes.store(0, Relaxed);
        let mut bad = vec![];
        for id in ids {
            if watch.cancelled() {
                bail!("stopped");
            }
            let start = Instant::now();
            match self.store.whole(id) {
                Some(n) => {
                    watch.bytes.fetch_add(n, Relaxed);
                }
                None => bad.push(*id),
            }
            watch.files.fetch_add(1, Relaxed);
            crate::quiet::breathe(start.elapsed());
        }
        if !bad.is_empty() {
            let mut all = self.store.damaged();
            all.extend(bad.iter().filter(|id| !self.store.unproven().contains(id)).copied());
            all.sort();
            all.dedup();
            self.store.set_damaged(&all).context("could not write to the backup folder")?;
        }
        Ok(bad)
    }

    /// Are the pieces that were damaged still so? One whose file is gone or whole again is forgotten.
    pub fn damaged(&mut self, watch: &Watch) -> Result<Value> {
        let known = self.store.damaged();
        if known.is_empty() {
            return Ok(json!({"damaged": 0}));
        }
        let there = self.store.list(FileType::Pack).map_err(lib)?;
        let known: Vec<Id> = known.into_iter().filter(|id| there.contains(id)).collect();
        // the note changes only after all were read: a run that is stopped here must not forget them
        let bad = self.read(&known, watch)?;
        self.store.set_damaged(&bad).context("could not write to the backup folder")?;
        Ok(json!({"damaged": bad.len()}))
    }

    /// Reads back everything written since the last time, also by runs that were killed. No finished backup uses
    /// these pieces yet, so the bad ones are taken away: the next run then reads those files again.
    pub fn verify_new(&mut self, watch: &Watch) -> Result<Value> {
        self.write_here()?;
        self.ids = None;
        let there = self.store.list(FileType::Pack).map_err(lib)?;
        let listed = self.store.unproven();
        let new: Vec<Id> = listed.iter().filter(|id| there.contains(id)).copied().collect();
        let bad = self.read(&new, watch)?;
        if !bad.is_empty() && self.locked {
            for id in &bad {
                self.store.remove(FileType::Pack, id, false).map_err(lib)?;
            }
            self.base.repair_index(&RepairIndexOptions::default(), false).map_err(lib)?;
            // tries that never became a backup may name them, and every later check would find that
            let all = self.base.get_all_snapshots().map_err(lib)?;
            let whole: Vec<&str> = all.iter().filter(|s| s.label == WHOLE).flat_map(|s| s.tags.iter().map(String::as_str)).collect();
            let tries: Vec<_> = all.iter().filter(|s| !s.tags.iter().any(|t| whole.contains(&t.as_str()))).map(|s| s.id).collect();
            self.base.delete_snapshots(&tries).map_err(lib)?;
            self.ids = None;
        }
        if bad.is_empty() || self.locked {
            // only these: where nothing can be locked, another Orgtree may have written more meanwhile
            self.store.proven(&listed).context("could not write to the backup folder")?;
        }
        Ok(json!({"pieces": new.len(), "bytes": watch.bytes.load(Relaxed), "bad": bad.iter().map(|id| id.to_hex().to_string()).collect::<Vec<_>>()}))
    }

    /// Deletes these backups, tries older than a week that never became one (`tries`: all of them), and what only they used. Nothing in a
    /// folder that cannot be locked: another Orgtree may be saving something that needs those pieces.
    pub fn forget(&mut self, runs: &[String], tries: bool, watch: &Watch) -> Result<Value> {
        self.write_here()?;
        if !self.locked {
            return Ok(json!({"removed": 0, "no_lock": true}));
        }
        self.ids = None;
        let all = self.base.get_all_snapshots().map_err(lib)?;
        let whole: Vec<&str> = all.iter().filter(|s| s.label == WHOLE).flat_map(|s| s.tags.iter().map(String::as_str)).collect();
        let old = jiff_now() - UNFINISHED_DAYS * 86400;
        let gone: Vec<_> = all.iter()
            .filter(|s| runs.iter().any(|r| s.tags.contains(r)) || ((tries || s.time.timestamp().as_second() < old) && !s.tags.iter().any(|t| whole.contains(&t.as_str()))))
            .map(|s| s.id).collect();
        if !gone.is_empty() {
            self.base.delete_snapshots(&gone).map_err(lib)?;
        }
        let before = self.store.unproven();
        // one process writes to the repository, so nothing has to wait for another
        // no_resize: 10,000 tiny files fill a pack long before its full size. Such packs count as too small, so every
        // night a tenth of the repository was written anew, its files mixed from all over, and a restore read it many times
        let opts = PruneOptions::default().instant_delete(true).no_resize(true);
        let plan = self.base.prune_plan(&opts).map_err(lib)?;
        self.base.prune(&opts, plan).map_err(lib)?;
        // what it packed anew belongs to finished backups: read back at once, and never taken away
        let there = self.store.list(FileType::Pack).map_err(lib)?;
        let new: Vec<Id> = self.store.unproven().into_iter().filter(|id| !before.contains(id) && there.contains(id)).collect();
        self.store.proven(&new).context("could not write to the backup folder")?;
        Ok(json!({"removed": gone.len(), "damaged": self.read(&new, watch)?.len()}))
    }
}

fn jiff_now() -> i64 {
    rustic_core::jiff::Timestamp::now().as_second()
}
