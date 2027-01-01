//! `orgtree_storage`: how much room the working folders take, and emptying temp folders (dockets
//! orgtree-a-tool-that-shows-agents-how-much-storag, USER 2026-12-31 14:47Z mf3feb2fafa07, and
//! orgtree-a-built-in-temp-folder-in-every-agent-s-f, USER 14:46:49Z meaa932f98177). Both actions take the same
//! choice of folders. Sizes and names only, never what is in a file.
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Result;
use serde::Deserialize;
use serde_json::{json, Value};

use super::{Client, Done, Me};
use crate::storage::Size;
use crate::{engine::Engine, runtime::Caller, temp_folders};

/// a call answers with what is known by then
const PATIENCE: Duration = Duration::from_secs(20);
/// named one by one; the rest is added up
const NAMED: usize = 50;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    action: String,
    scope: Option<String>,
    node: Option<String>,
    #[serde(default)]
    include_working: bool,
    #[serde(default)]
    include_shared: bool,
}

/// One node of the chosen part, retired ones included.
pub(crate) struct Node {
    pub id: i64,
    pub name: String,
    pub project: bool,
    pub live: bool,
    pub working: bool,
    /// an agent's working folder
    pub own: PathBuf,
    /// the folder its team or the project shares
    pub shared: PathBuf,
}

#[logged]
pub async fn run(engine: &Arc<Engine>, caller: &Caller, args: &Value) -> Result<Done> {
    let i: Input = match serde_json::from_value(args.clone()) {
        Ok(i) => i,
        Err(e) => crate::refuse!(BadRequest, "{e}"),
    };
    let scope = i.scope.as_deref().unwrap_or(if i.node.is_some() { "node" } else if i.action == "sizes" { "team" } else { "self" });
    if (scope == "node") != i.node.is_some() {
        crate::refuse!(BadRequest, "scope=node goes with `node`, the name of an agent or project");
    }
    let client = engine.db.get().await?;
    let me = super::me(&client, caller).await?;
    let see = super::visible(&client, &me).await?;
    // the top of the part that is looked at; None is the whole org
    let top = match (scope, i.node.as_deref()) {
        ("self" | "below" | "team", _) => Some(me.id),
        ("org", _) => None,
        ("node", Some(n)) => {
            let t = super::target(&client, me.org_id, n).await?;
            let below = t.id == me.id || super::is_descendant(&client, me.id, t.id).await?;
            if !below && see.as_ref().is_some_and(|s| !s.contains(&t.id)) {
                crate::refuse!(Forbidden, "{} is outside what your org visibility shows you", t.name);
            }
            if i.action == "empty_temp" && !below {
                crate::refuse!(Forbidden, "you can only empty your own temp folder and those below you; {} is not below you", t.name);
            }
            Some(t.id)
        }
        _ => crate::refuse!(BadRequest, "scope must be self, below, team, node or org"),
    };
    let mut nodes = part(engine, &client, caller.org_id, &caller.org_slug, top).await?;
    match scope {
        "self" => nodes.retain(|n| n.id == me.id),
        "below" => nodes.retain(|n| n.id != me.id),
        _ => {}
    }
    match i.action.as_str() {
        "sizes" => {
            let below: HashSet<i64> = part(engine, &client, caller.org_id, &caller.org_slug, Some(me.id)).await?.iter().map(|n| n.id).collect();
            let all = nodes.len();
            nodes.retain(|n| below.contains(&n.id) || see.as_ref().is_none_or(|s| s.contains(&n.id)));
            let hidden = nodes.len() < all;
            drop(client);
            sizes(engine, caller, scope, nodes, hidden).await
        }
        "empty_temp" => {
            if scope == "org" {
                crate::refuse!(Forbidden, "an agent can't empty the temp folders of the whole org; use self, below, team or node");
            }
            let shared = sharers(engine, &client, me.org_id, &caller.org_slug, &nodes).await?;
            drop(client);
            empty(engine, &me, &i, nodes, shared).await
        }
        _ => crate::refuse!(BadRequest, "action must be sizes or empty_temp"),
    }
}

#[logged]
pub(crate) async fn part(engine: &Engine, client: &Client, org: i64, slug: &str, top: Option<i64>) -> Result<Vec<Node>> {
    let rows = client.query(
        "WITH RECURSIVE down(id) AS (
           SELECT id FROM ot.agents WHERE org_id = $1 AND state <> 'deleted' AND CASE WHEN $2::bigint IS NULL THEN parent_id IS NULL ELSE id = $2 END
           UNION SELECT a.id FROM ot.agents a JOIN down d ON a.parent_id = d.id WHERE a.org_id = $1 AND a.state <> 'deleted')
         SELECT a.id, a.name, a.kind = 'project', a.state = 'live', a.inflight_at IS NOT NULL, a.scratch_dir FROM down JOIN ot.agents a USING (id) ORDER BY a.id",
        &[&org, &top]).await?;
    let (scratch, teams) = (engine.cfg.scratch_root(slug), engine.cfg.teams_dir(slug));
    Ok(rows.iter().map(|r| {
        let (id, name): (i64, String) = (r.get(0), r.get(1));
        Node { id, project: r.get(2), live: r.get(3), working: r.get(4), shared: crate::domain::teams::workspace(&teams, id),
            own: r.get::<_, Option<String>>(5).map_or_else(|| scratch.join(&name), PathBuf::from), name }
    }).collect())
}

/// The live agents that are not in `nodes` and work in one of their folders: a renamed agent keeps its folder, and its
/// earlier name can be taken again. By the folder's `norm_path`: id, name and whether it works now.
pub(crate) type Sharers = HashMap<String, Vec<(i64, String, bool)>>;

#[logged]
pub(crate) async fn sharers(engine: &Engine, client: &Client, org: i64, slug: &str, nodes: &[Node]) -> Result<Sharers> {
    let inside: HashSet<i64> = nodes.iter().map(|n| n.id).collect();
    let used: HashSet<String> = nodes.iter().filter(|n| !n.project).map(|n| at(&n.own)).collect();
    let mut out = Sharers::new();
    for n in part(engine, client, org, slug, None).await?.into_iter().filter(|n| n.live && !n.project && !inside.contains(&n.id)) {
        let at = at(&n.own);
        if used.contains(&at) {
            out.entry(at).or_default().push((n.id, n.name, n.working));
        }
    }
    Ok(out)
}

/// The folders on the disk that belong to no node any more: those of deleted agents and projects. Blocking.
#[nolog]
pub(crate) fn others(engine: &Engine, slug: &str, nodes: &[Node]) -> Vec<PathBuf> {
    let known: HashSet<String> = nodes.iter().flat_map(|n| [at(&n.own), at(&n.shared)]).collect();
    let (scratch, teams) = (engine.cfg.scratch_root(slug), engine.cfg.teams_dir(slug));
    let inside = |d: &std::path::Path| std::fs::read_dir(d).into_iter().flatten().flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).map(|e| e.path()).collect::<Vec<_>>();
    let mut all = inside(&scratch);
    all.retain(|p| *p != teams && *p != engine.cfg.org_notes_dir(slug));
    all.extend(inside(&teams));
    all.retain(|p| !known.contains(&at(p)));
    all
}

#[nolog]
fn at(p: &std::path::Path) -> String {
    crate::domain::scope::norm_path(&p.to_string_lossy())
}

/// One list of the answer: the largest by name, the rest added up.
#[nolog]
fn listed(mut rows: Vec<(String, Size, Duration)>) -> Value {
    rows.retain(|(_, s, _)| s.files + s.apart_files + s.unread > 0);
    rows.sort_by(|a, b| (b.1.bytes + b.1.apart_bytes).cmp(&(a.1.bytes + a.1.apart_bytes)).then_with(|| a.0.cmp(&b.0)));
    let sum = total(&rows);
    let rest = rows.split_off(rows.len().min(NAMED));
    let mut v = json!({ "count": rows.len() + rest.len(), "total": sum, "largest": rows.iter().map(|(name, s, age)| {
        let mut v = size(s);
        v["name"] = json!(name);
        v["measured_s_ago"] = json!(age.as_secs());
        if s.unread > 0 {
            v["unreadable_folders"] = json!(s.unread);
        }
        v
    }).collect::<Vec<_>>() });
    if !rest.is_empty() {
        v["others"] = total(&rest);
    }
    v
}

#[nolog]
fn total(rows: &[(String, Size, Duration)]) -> Value {
    size(&rows.iter().fold(Size::default(), |mut a, (_, s, _)| {
        a.files += s.files;
        a.bytes += s.bytes;
        a.apart_files += s.apart_files;
        a.apart_bytes += s.apart_bytes;
        a
    }))
}

#[nolog]
fn size(s: &Size) -> Value {
    json!({ "without_temp": bytes(s.bytes), "temp": bytes(s.apart_bytes), "with_temp": bytes(s.bytes + s.apart_bytes),
            "bytes_without_temp": s.bytes, "bytes_temp": s.apart_bytes, "files": s.files + s.apart_files })
}

#[nolog]
pub(crate) fn bytes(n: u64) -> String {
    let (mut v, mut unit) = (n as f64, "bytes");
    for u in ["KB", "MB", "GB", "TB"] {
        if v < 1024.0 {
            break;
        }
        (v, unit) = (v / 1024.0, u);
    }
    if unit == "bytes" { format!("{n} bytes") } else { format!("{v:.1} {unit}") }
}

#[logged]
async fn sizes(engine: &Arc<Engine>, caller: &Caller, scope: &str, nodes: Vec<Node>, hidden: bool) -> Result<Done> {
    // two agents can have one folder, after a rename; it counts for the first, a live one before a retired one
    let mut seen: HashMap<String, String> = HashMap::new();
    let mut folders: Vec<(&str, String, PathBuf)> = vec![];
    let mut twice = vec![];
    let mut order: Vec<&Node> = nodes.iter().collect();
    order.sort_by_key(|n| !n.live);
    for n in &order {
        if !n.project {
            let at = at(&n.own);
            if let Some(first) = seen.get(&at) {
                twice.push(format!("{} has the same folder as {first}", n.name));
            } else {
                seen.insert(at, n.name.clone());
                folders.push((if n.live { "agents" } else { "retired_agents" }, n.name.clone(), n.own.clone()));
            }
        }
        let what = if n.project { format!("project {}", n.name) } else { format!("{}'s team", n.name) };
        folders.push(("shared_folders", if n.live { what } else { format!("{what} (retired)") }, n.shared.clone()));
    }
    if scope == "org" {
        folders.push(("shared_folders", "the org".into(), engine.cfg.org_notes_dir(&caller.org_slug)));
        if !hidden {
            for f in others(engine, &caller.org_slug, &nodes) {
                let name = f.file_name().unwrap_or_default().to_string_lossy().into_owned();
                folders.push(("deleted_agents", name, f));
            }
        }
    }
    let paths: Vec<PathBuf> = folders.iter().map(|f| f.2.clone()).collect();
    let (known, waiting) = crate::storage::sizes(&engine.cfg.data_root, &paths, PATIENCE).await;
    let mut lists: HashMap<&str, Vec<(String, Size, Duration)>> = HashMap::new();
    for (list, name, dir) in folders {
        if let Some(k) = known.get(&dir) {
            lists.entry(list).or_default().push((name, k.size, k.age()));
        }
    }
    let all: Vec<_> = lists.values().flatten().cloned().collect();
    let mut v = json!({ "scope": scope, "total": total(&all) });
    for l in ["agents", "retired_agents", "shared_folders", "deleted_agents"] {
        v[l] = listed(lists.remove(l).unwrap_or_default());
    }
    if waiting > 0 {
        v["still_measuring"] = json!(waiting);
        v["note"] = json!("Folders are still being measured in the background: they are missing or have an older number (measured_s_ago). Call again in a minute.");
    }
    if hidden {
        v["partial_view"] = json!("only the part of the org that your org visibility shows you");
    }
    if !twice.is_empty() {
        v["counted_once"] = json!(twice);
    }
    Done::json(&v)
}

#[logged]
async fn empty(engine: &Arc<Engine>, me: &Me, i: &Input, nodes: Vec<Node>, sharers: Sharers) -> Result<Done> {
    struct Folder {
        names: Vec<String>,
        path: PathBuf,
        /// who hears of it
        tell: Vec<i64>,
        team: bool,
    }
    let (mut working, mut shared) = (vec![], vec![]);
    let mut folders: Vec<Folder> = vec![];
    // two agents can have one folder, after a rename: it goes once, and waits for whoever of them works
    let mut seen: HashMap<String, usize> = HashMap::new();
    let busy: HashSet<String> = nodes.iter().filter(|n| n.working && n.id != me.id && !i.include_working).map(|n| at(&n.own)).collect();
    for n in &nodes {
        let tell = (n.live && !n.project && n.id != me.id).then_some(n.id);
        if !n.project {
            let key = at(&n.own);
            if let Some(others) = sharers.get(&key) {
                shared.push(json!({ "name": n.name, "also_used_by": others.iter().map(|o| &o.1).collect::<Vec<_>>() }));
            } else if busy.contains(&key) {
                working.push(n.name.clone());
            } else if let Some(k) = seen.get(&key) {
                folders[*k].names.push(n.name.clone());
                folders[*k].tell.extend(tell);
            } else {
                seen.insert(key, folders.len());
                folders.push(Folder { names: vec![n.name.clone()], path: n.own.clone(), tell: tell.into_iter().collect(), team: false });
            }
        }
        if i.include_shared {
            let name = if n.project { format!("project {}", n.name) } else { format!("{}'s team", n.name) };
            folders.push(Folder { names: vec![name], path: n.shared.clone(), tell: tell.into_iter().collect(), team: true });
        }
    }
    let temps = folders.iter().map(|f| f.path.join(temp_folders::NAME)).collect();
    let done = temp_folders::empty(engine, temps, Instant::now() + PATIENCE).await?;
    let (mut rows, mut freed, mut partial, mut nothing) = (vec![], 0, false, 0);
    for f in &folders {
        let e = done[&f.path.join(temp_folders::NAME)];
        if e.freed.files == 0 && e.left == 0 && !e.refused && !e.freed.partial {
            nothing += 1;
            continue;
        }
        crate::storage::emptied(&engine.cfg.data_root, &f.path, e.left == 0 && !e.refused);
        freed += e.freed.bytes;
        partial |= e.freed.partial;
        let name = f.names.join(", ");
        if e.refused {
            rows.push((0, json!({ "name": name, "refused": "its temp folder is a link or lies behind one, so nothing was deleted" })));
            continue;
        }
        for id in &f.tell {
            temp_folders::tell(engine, me.org_id, *id, &format!("@{}", me.name), if f.team { "your team's shared folder" } else { "your working folder" }, &bytes(e.freed.bytes)).await;
        }
        let mut v = json!({ "name": name, "freed": bytes(e.freed.bytes), "files": e.freed.files });
        if e.freed.partial {
            v["note"] = json!("at least; it was too much to count in time");
        }
        if e.left > 0 {
            v["stayed"] = json!(format!("{} or more files or folders are in use", e.left));
        }
        rows.push((e.freed.bytes, v));
    }
    crate::storage::save(&engine.cfg.data_root);
    rows.sort_by_key(|r| std::cmp::Reverse(r.0));
    let others = rows.len().saturating_sub(NAMED);
    let mut v = json!({ "freed": format!("{}{}", if partial { "at least " } else { "" }, bytes(freed)), "emptied": rows.into_iter().take(NAMED).map(|r| r.1).collect::<Vec<_>>(), "already_empty": nothing });
    if others > 0 {
        v["others_emptied"] = json!(others);
    }
    if !working.is_empty() {
        v["left_out_working_now"] = json!(working);
        v["note"] = json!("These agents are working right now, so their temp folders were not touched. include_working=true empties them too; programs that use those files may fail.");
    }
    if !shared.is_empty() {
        v["left_out_used_by_others"] = json!(shared);
    }
    Done::json(&v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_names_the_largest_and_adds_up_the_rest() {
        let rows = (0..60u64).map(|n| (format!("a{n}"), Size { files: 1, bytes: n * 10, apart_files: 1, apart_bytes: 1000 - n, ..Size::default() }, Duration::from_secs(3))).collect();
        let v = listed(rows);
        assert_eq!((v["count"].as_u64(), v["largest"].as_array().unwrap().len()), (Some(60), NAMED));
        assert_eq!((v["largest"][0]["name"].as_str(), v["largest"][0]["with_temp"].as_str()), (Some("a59"), Some("1.5 KB")));
        assert_eq!(v["others"]["files"], 20);
        assert_eq!(v["total"]["bytes_temp"].as_u64().unwrap(), (0..60).map(|n| 1000 - n).sum::<u64>());
        assert_eq!(listed(vec![("empty".into(), Size::default(), Duration::ZERO)])["count"], 0);
        assert_eq!((bytes(5).as_str(), bytes(3 << 30).as_str()), ("5 bytes", "3.0 GB"));
    }
}
