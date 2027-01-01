//! The Storage block of Org settings, agent settings and project settings: how much room the folders take, how much of it
//! is in temp folders, and emptying those (USER 2026-12-31 m9bba83ab48af). The numbers and the folders are those of the
//! agents' tool (`tools/storage.rs`).
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::extract::{Path, Query, State};
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};

use super::error::ApiResult;
use super::orgs::org;
use crate::engine::Engine;
use crate::orgs::OrgHandle;
use crate::storage::{self, Known};
use crate::temp_folders;
use crate::tools::storage::{others, part, sharers, Node, Sharers};

/// how long an answer may wait while freed files are counted
const PATIENCE: Duration = Duration::from_secs(10);

#[derive(Deserialize, Debug, Default)]
pub struct Which {
    /// an agent or project; without it, the organization
    node: Option<String>,
    /// measure what is old again. The block asks so once when it opens and then only looks: folders that take longer
    /// than a number is good for would otherwise be measured without end
    #[serde(default)]
    refresh: bool,
}

#[derive(Deserialize, Debug)]
pub struct Empty {
    /// with everything below it
    all: bool,
}

/// Folders that are added up, each once.
#[derive(Default)]
struct Group {
    folders: Vec<PathBuf>,
    agents: usize,
    retired: usize,
    shared: usize,
    /// of deleted agents and projects
    deleted: usize,
    working: Vec<String>,
    /// live agents of elsewhere that work in one of these folders too
    also: Vec<String>,
    /// who works now, by its own folder: told when that is emptied
    tell: Vec<(PathBuf, i64)>,
}

#[nolog]
impl Group {
    fn node(&mut self, n: &Node, shared: bool, sharers: &Sharers) {
        if !n.project {
            for (id, name, working) in sharers.get(&crate::domain::scope::norm_path(&n.own.to_string_lossy())).into_iter().flatten() {
                self.also.push(name.clone());
                if *working {
                    self.tell.push((n.own.clone(), *id));
                }
            }
            self.folders.push(n.own.clone());
            self.agents += 1;
            self.retired += usize::from(!n.live);
            if n.working {
                self.working.push(n.name.clone());
                self.tell.push((n.own.clone(), n.id));
            }
        }
        if shared && n.shared.is_dir() {
            self.folders.push(n.shared.clone());
            self.shared += 1;
        }
    }

    fn once(mut self) -> Group {
        let mut seen = HashSet::new();
        self.folders.retain(|f| seen.insert(crate::domain::scope::norm_path(&f.to_string_lossy())));
        self.also.sort();
        self.also.dedup();
        self
    }

    fn sum(&self, known: &HashMap<PathBuf, Known>) -> Value {
        let all: Vec<&Known> = self.folders.iter().filter_map(|f| known.get(f)).collect();
        let oldest = (all.len() == self.folders.len()).then(|| all.iter().map(|k| k.at).min()).flatten();
        let temp: u64 = all.iter().map(|k| k.size.apart_bytes).sum();
        json!({
            "bytes": temp + all.iter().map(|k| k.size.bytes).sum::<u64>(), "temp_bytes": temp,
            "folders": self.folders.len(), "temp_folders": all.iter().filter(|k| k.size.apart_files > 0).count(),
            "agents": self.agents, "retired": self.retired, "shared": self.shared, "deleted": self.deleted, "working": self.working, "also_used_by": self.also,
            "measured_at": oldest.and_then(|ms| chrono::DateTime::from_timestamp_millis(ms as i64)).map(crate::util::iso),
        })
    }
}

/// The folder alone, and with everything below it.
#[logged]
async fn groups(e: &Arc<Engine>, o: &OrgHandle, node: Option<&str>) -> ApiResult<(Group, Group)> {
    let client = e.db.get().await?;
    let top = match node {
        Some(n) => Some(crate::tools::target(&client, o.id, n).await?.id),
        None => None,
    };
    let nodes = part(e, &client, o.id, &o.slug, top).await?;
    let also = sharers(e, &client, o.id, &o.slug, &nodes).await?;
    drop(client);
    let shared = e.cfg.org_notes_dir(&o.slug);
    let (engine, slug) = (e.clone(), o.slug.clone());
    let made = tokio::task::spawn_blocking(move || {
        let (mut own, mut all) = (Group::default(), Group::default());
        for n in &nodes {
            all.node(n, true, &also);
            if top == Some(n.id) {
                own.node(n, n.project, &also);
            }
        }
        if top.is_none() {
            let gone = others(&engine, &slug, &nodes);
            all.deleted = gone.len();
            all.folders.extend(gone);
            for g in [&mut own, &mut all] {
                g.folders.push(shared.clone());
                g.shared += 1;
            }
        }
        (own.once(), all.once())
    }).await.map_err(anyhow::Error::from)?;
    Ok(made)
}

#[nolog]
fn answer(e: &Engine, own: &Group, all: &Group) -> Json<Value> {
    let (known, measuring) = storage::last(&e.cfg.data_root, &all.folders);
    Json(json!({ "own": own.sum(&known), "all": all.sum(&known), "measuring": measuring }))
}

/// The last known numbers at once; with `refresh`, older ones are measured again in the background.
#[logged]
pub async fn get(State(e): State<Arc<Engine>>, Path(slug): Path<String>, Query(q): Query<Which>) -> ApiResult<Json<Value>> {
    let (own, all) = groups(&e, &*org(&e, &slug)?, q.node.as_deref()).await?;
    if q.refresh {
        storage::refresh(&e.cfg.data_root, &all.folders, false);
    }
    Ok(answer(&e, &own, &all))
}

#[logged]
pub async fn measure(State(e): State<Arc<Engine>>, Path(slug): Path<String>, Query(q): Query<Which>) -> ApiResult<Json<Value>> {
    let (own, all) = groups(&e, &*org(&e, &slug)?, q.node.as_deref()).await?;
    storage::refresh(&e.cfg.data_root, &all.folders, true);
    Ok(answer(&e, &own, &all))
}

#[logged]
pub async fn empty(State(e): State<Arc<Engine>>, Path(slug): Path<String>, Query(q): Query<Which>, Json(b): Json<Empty>) -> ApiResult<Json<Value>> {
    let o = org(&e, &slug)?;
    let org_id = o.id;
    let (own, all) = groups(&e, &o, q.node.as_deref()).await?;
    let g = if b.all { all } else { own };
    let folders = g.folders;
    let temps = folders.iter().map(|f| f.join(temp_folders::NAME)).collect();
    let done = temp_folders::empty(&e, temps, Instant::now() + PATIENCE).await?;
    let (mut freed, mut left, mut refused, mut partial) = (0, 0, 0u64, false);
    for f in &folders {
        let d = done[&f.join(temp_folders::NAME)];
        freed += d.freed.bytes;
        left += d.left;
        refused += u64::from(d.refused);
        partial |= d.freed.partial;
        storage::emptied(&e.cfg.data_root, f, d.left == 0 && !d.refused);
    }
    storage::save(&e.cfg.data_root);
    // only who works now would look for a fault in what it runs (coordinator 2026-12-31 m29954da60ef1)
    for (f, id) in &g.tell {
        let d = done.get(&f.join(temp_folders::NAME)).copied().unwrap_or_default();
        if d.freed.files > 0 {
            temp_folders::tell(&e, org_id, *id, "The user", "your working folder", &crate::tools::storage::bytes(d.freed.bytes)).await;
        }
    }
    tracing::info!(org = %slug, node = q.node.as_deref().unwrap_or(""), all = b.all, freed, left, "the user emptied temp folders");
    Ok(Json(json!({ "freed": freed, "at_least": partial, "left": left, "refused": refused })))
}
