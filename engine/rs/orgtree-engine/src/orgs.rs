//! The directory of open organizations: slug/id → handle (its feed and
//! rooms). Lock-free maps; handles are immutable apart from their name.

use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::sync::Arc;

use anyhow::Result;
use arc_swap::ArcSwap;

use crate::engine::Engine;
use crate::feed::{self, rooms::Rooms, Key, OrgFeed};

pub struct OrgHandle {
    pub id: i64,
    pub uuid: String,
    pub slug: String,
    pub name: ArcSwap<String>,
    pub feed: OrgFeed,
    pub rooms: Rooms,
    /// agents running a turn right now
    pub working: AtomicI64,
    /// moves on every change to this org: the docket list's ETag
    pub docket: AtomicU64,
    /// packed `(epoch << 1) | headless_bit` where `epoch = 0` is the unsynced
    /// open-time default and `epoch = row_version + 1` is a committed `ot.orgs`
    /// row version; monotonic updates prevent out-of-order post-commit writes
    /// from regressing a newer committed mode.
    headless_state: AtomicU64,
}

#[logged]
impl OrgHandle {
    /// Whether this org's latest committed/observed state is headless.
    #[nolog]
    pub fn is_headless(&self) -> bool {
        (self.headless_state.load(Ordering::Acquire) & 1) != 0
    }
    /// Publish a committed `(row_version, headless)` snapshot. Strictly older
    /// `row_version` values are ignored so interleaved saves cannot regress the
    /// fallback handle state.
    #[nolog]
    pub fn set_headless(&self, row_version: i64, headless: bool) {
        let epoch = (row_version.max(0) as u64).saturating_add(1);
        let next = (epoch << 1) | u64::from(headless);
        let _ = self.headless_state.fetch_update(Ordering::AcqRel, Ordering::Acquire, |cur| {
            let cur_epoch = cur >> 1;
            if epoch < cur_epoch {
                None
            } else {
                Some(next)
            }
        });
    }
    /// A turn started (+1) or ended (-1); the app feed shows the count.
    pub fn turn_delta(&self, engine: &Engine, d: i64) {
        let n = (self.working.fetch_add(d, Ordering::SeqCst) + d).max(0);
        engine.app.working(self.id, n);
    }
    pub fn invalidate(&self, keys: impl IntoIterator<Item = Key>) {
        self.feed.invalidate(keys);
    }
    /// An org-wide pushed frame (pulses, mail sparks).
    pub fn emit(&self, frame: serde_json::Value) {
        self.rooms.emit_org(&frame);
    }
    /// A frame for windows with this agent's desk open.
    #[nolog]
    pub fn emit_agent(&self, agent: i64, frame: serde_json::Value) {
        self.rooms.emit_agent(agent, &frame);
    }
}

#[derive(Default)]
pub struct OrgDirectory {
    by_slug: papaya::HashMap<String, Arc<OrgHandle>>,
    by_id: papaya::HashMap<i64, Arc<OrgHandle>>,
}

#[logged]
impl OrgDirectory {
    pub fn get(&self, slug: &str) -> Option<Arc<OrgHandle>> {
        self.by_slug.pin().get(slug).cloned()
    }
    pub fn by_id(&self, id: i64) -> Option<Arc<OrgHandle>> {
        self.by_id.pin().get(&id).cloned()
    }
    pub fn insert(&self, h: Arc<OrgHandle>) {
        self.by_slug.pin().insert(h.slug.clone(), h.clone());
        self.by_id.pin().insert(h.id, h);
    }
    pub fn remove(&self, slug: &str) -> Option<Arc<OrgHandle>> {
        let h = self.by_slug.pin().remove(slug).cloned();
        if let Some(h) = &h {
            self.by_id.pin().remove(&h.id);
        }
        h
    }
    pub fn all(&self) -> Vec<Arc<OrgHandle>> {
        let mut v: Vec<Arc<OrgHandle>> = self.by_id.pin().values().cloned().collect();
        v.sort_by(|a, b| a.slug.cmp(&b.slug));
        v
    }
}

#[logged]
pub fn open(engine: &Arc<Engine>, id: i64, uuid: String, slug: String, name: String) -> Arc<OrgHandle> {
    // the org's shared scratch folder exists from the start, so agents can
    // hand files over before any of them has run (user 2026-10-14 13:25Z);
    // backfill missing notes for existing orgs too; launch/HTTP retry on use
    if let Err(e) = crate::shared_notes::ensure(&engine.cfg.data_root, &engine.cfg.scratch_root(&slug), &engine.cfg.org_notes_dir(&slug)) {
        tracing::warn!(org = %slug, error = %e, "the org's shared notes could not be initialized");
    }
    let feed = feed::spawn(engine.clone(), id, uuid.clone());
    let h = Arc::new(OrgHandle { id, uuid, slug, name: ArcSwap::from_pointee(name), feed, rooms: Rooms::default(), working: AtomicI64::new(0),
                             docket: AtomicU64::new(0), headless_state: AtomicU64::new(u64::from(engine.cfg.standalone)) });
    engine.orgs.insert(h.clone());
    crate::domain::apps::events::notify(engine);
    h
}

/// A handle for an org whose row is not committed yet: nothing is
/// registered and no feed runs. `open` it once the row commits.
#[logged]
pub fn provisional(id: i64, uuid: String, slug: String, name: String) -> Arc<OrgHandle> {
    Arc::new(OrgHandle { id, uuid, slug, name: ArcSwap::from_pointee(name), feed: feed::detached(), rooms: Rooms::default(),
                         working: AtomicI64::new(0), docket: AtomicU64::new(0), headless_state: AtomicU64::new(0) })
}

#[logged]
pub async fn load_all(engine: &Arc<Engine>) -> Result<()> {
    let mut client = engine.db.get().await?;
    let rows = client
        .query("SELECT id, uuid::text, slug, name, settings, row_version FROM ot.orgs WHERE state = 'active' ORDER BY id", &[])
        .await?;
    for r in rows {
        crate::domain::mention_navigation::seed(&mut client, r.get(0)).await?;
        let h = open(engine, r.get(0), r.get(1), r.get(2), r.get(3));
        let raw: serde_json::Value = r.get(4);
        let row_version: i64 = r.get(5);
        h.set_headless(row_version, crate::feed::groups::org_headless(&raw, engine.cfg.standalone));
    }
    Ok(())
}

#[cfg(test)]
mod headless_version_tests {
    use super::*;

    #[test]
    fn org_handle_set_headless_ignores_older_row_versions() {
        let h = provisional(1, "u".into(), "s".into(), "Org".into());
        assert!(!h.is_headless());
        // Save B commits row_version=3 (ON) and publishes first.
        h.set_headless(3, true);
        assert!(h.is_headless());
        // Save A committed earlier at row_version=2 (OFF) and publishes late: must be ignored.
        h.set_headless(2, false);
        assert!(h.is_headless(), "older row_version must never overwrite newer committed headless mode");
        // A strictly newer save at row_version=4 (OFF) applies cleanly.
        h.set_headless(4, false);
        assert!(!h.is_headless());
    }
}
