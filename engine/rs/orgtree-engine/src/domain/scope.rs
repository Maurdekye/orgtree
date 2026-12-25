//! Agent scope: folders, tools, visibility, permission mode — and the one
//! containment rule: a child's effective scope always lies within its
//! parent's (the top level within the org's own folders).

use serde_json::{json, Map, Value};

pub const PM_LEVELS: &[&str] = &["plan", "default", "acceptEdits", "bypassPermissions"];
pub const VIS_LEVELS: &[&str] = &["self", "team", "subtree", "full"];

fn rank(levels: &[&str], v: &str) -> usize {
    levels.iter().position(|l| *l == v).unwrap_or(0)
}

/// The narrowest visibility along a chain, from the org's ceiling (full):
/// what `clamp` makes of it, an unset or unknown value counting as subtree.
#[logged]
pub fn narrowest_visibility<'a>(chain: impl IntoIterator<Item = Option<&'a str>>) -> &'static str {
    let mut eff: &'static str = "full";
    for v in chain {
        let v = v.and_then(|s| VIS_LEVELS.iter().find(|l| **l == s).copied()).unwrap_or("subtree");
        if vis_rank(v) < vis_rank(eff) {
            eff = v;
        }
    }
    eff
}

/// The levels as 3.x's refusals name them: `('plan', 'default', …)`.
#[logged]
pub fn levels_text(levels: &[&str]) -> String {
    format!("({})", levels.iter().map(|l| format!("'{l}'")).collect::<Vec<_>>().join(", "))
}

pub fn pm_rank(v: &str) -> usize {
    rank(PM_LEVELS, v)
}

pub fn vis_rank(v: &str) -> usize {
    rank(VIS_LEVELS, v)
}

pub fn default_tools() -> Value {
    json!({ "bash": true, "web": true, "edit": true, "subagents": true, "orgtree_disabled": false, "mcp": [] })
}

/// Fill every key a NodeScope has, keeping any extra per-node knobs.
pub fn normalize(scope: &Value) -> Value {
    let mut out = scope.as_object().cloned().unwrap_or_default();
    if !out.get("permission_mode").map(Value::is_string).unwrap_or(false) {
        out.insert("permission_mode".into(), json!("acceptEdits"));
    }
    let dirs = out.get("add_dirs").and_then(Value::as_array).cloned().unwrap_or_default();
    let dirs: Vec<Value> = dirs
        .into_iter()
        .filter_map(|d| match d {
            Value::String(p) => Some(json!({ "path": p, "mode": "rw" })),
            Value::Object(o) => {
                let path = o.get("path").and_then(Value::as_str)?.to_string();
                let mode = if o.get("mode").and_then(Value::as_str) == Some("ro") { "ro" } else { "rw" };
                Some(json!({ "path": path, "mode": mode }))
            }
            _ => None,
        })
        .collect();
    out.insert("add_dirs".into(), Value::Array(dirs));
    let tools = out.get("tools").cloned().unwrap_or_else(default_tools);
    out.insert("tools".into(), normalize_tools(&tools));
    if !out.get("org_visibility").map(Value::is_string).unwrap_or(false) {
        out.insert("org_visibility".into(), json!("subtree"));
    }
    Value::Object(out)
}

/// The scope of an agent that takes another's place (promotion, swap): the place's folders, tools, visibility and
/// permission mode. Everything else in a scope (effort, model version, fast mode, session, account fallback, peer
/// mail, cold-turn compaction) belongs to the agent and stays its own (user 2026-09-15; 3.x moved the same four).
#[nolog]
pub fn in_place_of(own: &Value, place: &Value) -> Value {
    let (mut out, place) = (normalize(own), normalize(place));
    for k in ["add_dirs", "tools", "org_visibility", "permission_mode"] {
        out[k] = place[k].clone();
    }
    out
}

pub fn normalize_tools(t: &Value) -> Value {
    let b = |k: &str| t.get(k).and_then(Value::as_bool).unwrap_or(true);
    let mut mcp: Vec<String> = t
        .get("mcp")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
        .unwrap_or_default();
    mcp.sort();
    mcp.dedup();
    json!({ "bash": b("bash"), "web": b("web"), "edit": b("edit"), "subagents": b("subagents"), "mcp": mcp,
        "orgtree_disabled": t["orgtree_disabled"].as_bool().unwrap_or(false),
        "orgtree": super::tool_groups::normalize(t) })
}

#[nolog]
pub(crate) fn norm_path(p: &str) -> String {
    #[cfg(test)]
    normalization_measurement::record();
    // Match 3.x normpath before containment: work/../outside is not inside work.
    // Case folds only on Windows; other filesystems are case-sensitive.
    let s = p.replace('/', "\\");
    let s = if cfg!(windows) { s.to_lowercase() } else { s };
    let unc = s.starts_with("\\\\");
    let rooted = s.starts_with('\\') || s.as_bytes().get(1..3) == Some(b":\\");
    let mut parts: Vec<&str> = Vec::new();
    for part in s.split('\\').filter(|p| !p.is_empty() && *p != ".") {
        if part == ".." {
            let can_pop = parts.last().is_some_and(|p| *p != ".." && !p.ends_with(':')) && (!unc || parts.len() > 2);
            if can_pop { parts.pop(); } else if !rooted { parts.push(part); }
        } else { parts.push(part); }
    }
    let prefix = if unc { "\\\\" } else if s.starts_with('\\') { "\\" } else { "" };
    let mut out = format!("{prefix}{}", parts.join("\\"));
    if rooted && out.ends_with(':') { out.push('\\'); }
    out
}

#[cfg(test)]
pub(crate) mod normalization_measurement {
    std::thread_local! { static CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }
    pub fn reset() { CALLS.set(0); }
    pub fn count() -> usize { CALLS.get() }
    pub fn record() { CALLS.set(CALLS.get()+1); }
}

/// Is `child` the same as or inside `parent` (case-insensitive on Windows)?
#[nolog]
pub fn path_within(child: &str, parent: &str) -> bool {
    let c = norm_path(child);
    let p = norm_path(parent);
    normalized_within(&c, &p)
}

#[nolog]
fn normalized_within(c: &str, p: &str) -> bool {
    c == p || (c.starts_with(p) && (p.ends_with('\\') || c.as_bytes().get(p.len()) == Some(&b'\\')))
}

/// Clamp `dirs` to `ceiling`: a dir survives only inside a ceiling dir, with
/// the stricter of the two modes.
pub fn clamp_dirs(dirs: &[Value], ceiling: &[Value]) -> Vec<Value> {
    let mut out = Vec::new();
    // Normalize each list entry once, preserving its original spelling and
    // order in the result. Overlapping grants still use the original mode rule.
    let ceiling: Vec<_> = ceiling.iter().filter_map(|c| {
        Some((norm_path(c.get("path")?.as_str()?), c.get("mode").and_then(Value::as_str).unwrap_or("rw")))
    }).collect();
    for d in dirs {
        let Some(path) = d.get("path").and_then(Value::as_str) else { continue };
        let normalized = norm_path(path);
        let mode = d.get("mode").and_then(Value::as_str).unwrap_or("rw");
        let mut best: Option<&str> = None;
        for (cp, cm) in &ceiling {
            if normalized_within(&normalized, cp) {
                best = Some(match best {
                    Some("rw") => "rw",
                    _ => *cm,
                });
            }
        }
        if let Some(cm) = best {
            let eff = if mode == "ro" || cm == "ro" { "ro" } else { "rw" };
            out.push(json!({ "path": path, "mode": eff }));
        }
    }
    out
}

/// What changed from one folder list to another, matched by normalized path:
/// `{added: [{path, mode}], changed: [{path, from, to}], removed: [{path, mode}]}`.
#[logged]
pub fn dirs_diff(before: &[Value], after: &[Value]) -> Value {
    let key = |d: &Value| norm_path(d["path"].as_str().unwrap_or(""));
    let mode = |d: &Value| if d["mode"] == "ro" { "ro" } else { "rw" };
    let (mut added, mut changed, mut removed) = (Vec::new(), Vec::new(), Vec::new());
    for a in after {
        match before.iter().find(|b| key(*b) == key(a)) {
            None => added.push(json!({ "path": a["path"], "mode": mode(a) })),
            Some(b) if mode(b) != mode(a) => changed.push(json!({ "path": a["path"], "from": mode(b), "to": mode(a) })),
            Some(_) => {}
        }
    }
    for b in before {
        if !after.iter().any(|a| key(a) == key(b)) {
            removed.push(json!({ "path": b["path"], "mode": mode(b) }));
        }
    }
    json!({ "added": added, "changed": changed, "removed": removed })
}

/// Does a `dirs_diff` record any change?
#[logged]
pub fn dirs_changed(diff: &Value) -> bool {
    ["added", "changed", "removed"].iter().any(|k| diff[*k].as_array().is_some_and(|a| !a.is_empty()))
}

pub fn clamp_tools(child: &Value, parent: &Value) -> Value {
    let both = |k: &str| {
        child.get(k).and_then(Value::as_bool).unwrap_or(true) && parent.get(k).and_then(Value::as_bool).unwrap_or(true)
    };
    let list = |v: &Value| -> Vec<String> {
        v.get("mcp")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
            .unwrap_or_default()
    };
    let c = list(child);
    let p = list(parent);
    let mcp: Vec<String> = if p.iter().any(|s| s == "*") {
        c
    } else if c.iter().any(|s| s == "*") {
        p
    } else {
        c.into_iter().filter(|s| p.contains(s)).collect()
    };
    json!({ "bash": both("bash"), "web": both("web"), "edit": both("edit"), "subagents": both("subagents"), "mcp": mcp,
        "orgtree_disabled": child["orgtree_disabled"] == true && parent["orgtree_disabled"] == true,
        "orgtree": super::tool_groups::intersect(child, parent) })
}

/// The stored scope of a project node: it passes its parent's effective
/// scope through unchanged (docs/rust-engine/PROJECT-NODES.md).
#[nolog]
pub fn transparent() -> Value {
    json!({ "transparent": true })
}

/// Does this stored scope pass its parent's through (a project node)?
#[nolog]
pub fn is_transparent(scope: &Value) -> bool {
    scope.get("transparent").and_then(Value::as_bool) == Some(true)
}

/// The effective scope of a node whose configured scope is `child`, under a
/// parent whose EFFECTIVE scope is `parent`. A transparent node (a project)
/// neither narrows nor widens it: its children are clamped by what is above.
pub fn clamp(child: &Value, parent: &Value) -> Value {
    if is_transparent(child) {
        return normalize(parent);
    }
    let child = normalize(child);
    let parent = normalize(parent);
    let mut out: Map<String, Value> = child.as_object().cloned().unwrap_or_default();
    // a stored value that is not one of the levels counts as unset: it never
    // reaches the CLI as given (3.x D-030)
    let level = |v: &Value, levels: &[&'static str], unset: &'static str| -> &'static str {
        v.as_str().and_then(|s| levels.iter().find(|l| **l == s).copied()).unwrap_or(unset)
    };
    let cpm = level(&child["permission_mode"], PM_LEVELS, "acceptEdits");
    let ppm = level(&parent["permission_mode"], PM_LEVELS, "bypassPermissions");
    out.insert("permission_mode".into(), json!(if pm_rank(cpm) <= pm_rank(ppm) { cpm } else { ppm }));
    let cv = level(&child["org_visibility"], VIS_LEVELS, "subtree");
    let pv = level(&parent["org_visibility"], VIS_LEVELS, "full");
    out.insert("org_visibility".into(), json!(if vis_rank(cv) <= vis_rank(pv) { cv } else { pv }));
    let cdirs = child["add_dirs"].as_array().cloned().unwrap_or_default();
    let pdirs = parent["add_dirs"].as_array().cloned().unwrap_or_default();
    out.insert("add_dirs".into(), Value::Array(clamp_dirs(&cdirs, &pdirs)));
    out.insert("tools".into(), clamp_tools(&child["tools"], &parent["tools"]));
    Value::Object(out)
}

/// The ceiling every top-level agent sits under: the org's folders, every
/// tool, every MCP server, the highest permission mode, full visibility.
pub fn org_ceiling(org_dirs: &Value) -> Value {
    json!({
        "permission_mode": "bypassPermissions",
        "add_dirs": org_dirs.as_array().cloned().unwrap_or_default(),
        "tools": { "bash": true, "web": true, "edit": true, "subagents": true, "orgtree_disabled": true, "mcp": ["*"] },
        "org_visibility": "full",
    })
}

/// `effective` plus the org's shared notes folder (`Config::org_notes_dir`),
/// as a launch runs with it and never stored: read-write when the seat may
/// write its own folder, else read-only. It replaces a stored grant of the
/// same folder and is marked, so the prompt names it apart from the folders
/// the agent was granted (user 2026-10-13 18:10Z).
#[logged]
pub fn with_org_notes(effective: &Value, dir: &str) -> Value {
    let mut out = effective.clone();
    let pm = out["permission_mode"].as_str().unwrap_or("acceptEdits");
    let may_write = out["tools"].get("edit").and_then(Value::as_bool).unwrap_or(true) && pm != "plan";
    let mut dirs = out["add_dirs"].as_array().cloned().unwrap_or_default();
    dirs.retain(|d| !d["path"].as_str().is_some_and(|p| norm_path(p) == norm_path(dir)));
    dirs.push(json!({ "path": dir, "mode": if may_write { "rw" } else { "ro" }, "org_notes": true }));
    out["add_dirs"] = Value::Array(dirs);
    out
}

/// Is this folder entry the org's shared notes folder (`with_org_notes`)?
#[logged]
pub fn is_org_notes(dir: &Value) -> bool {
    dir["org_notes"].as_bool() == Some(true)
}

/// `effective` plus the team workspaces the agent holds (`domain::teams`),
/// nearest first, with the org notes folder's write rule: read-write when the
/// seat may write its own folder, else read-only. Never stored; each replaces
/// a stored grant of the same folder and is marked with its subtree's root.
#[logged]
pub fn with_team_workspaces(effective: &Value, teams: &[crate::domain::teams::Team]) -> Value {
    let mut out = effective.clone();
    let pm = out["permission_mode"].as_str().unwrap_or("acceptEdits");
    let may_write = out["tools"].get("edit").and_then(Value::as_bool).unwrap_or(true) && pm != "plan";
    let mut dirs = out["add_dirs"].as_array().cloned().unwrap_or_default();
    for t in teams {
        let path = t.dir.to_string_lossy().to_string();
        dirs.retain(|d| d["path"].as_str().is_none_or(|p| norm_path(p) != norm_path(&path)));
        let mut entry = json!({ "path": path, "mode": if may_write { "rw" } else { "ro" },
                                "team": t.root, "team_id": t.root_id, "own_team": t.own });
        // a project's folder (docs/rust-engine/PROJECT-NODES.md): one the agent
        // is under, or (`below`) one it reaches from above
        if t.project { entry["project"] = json!(true); }
        if t.below { entry["below"] = json!(true); }
        dirs.push(entry);
    }
    out["add_dirs"] = Value::Array(dirs);
    out
}

/// Is this folder entry a team workspace (`with_team_workspaces`)?
#[logged]
pub fn is_team_workspace(dir: &Value) -> bool {
    dir["team_id"].is_i64()
}

/// How many characters of folder paths the reports' entries may add to a
/// launch. Claude Code takes each folder as a `--add-dir` argument and a
/// Windows command line holds at most 32,767 characters; this leaves room for
/// the rest of the command (about 600 reports' folders at 40 characters each).
pub const REPORT_DIRS_BUDGET: usize = 24_000;
/// What one `--add-dir "<path>"` costs beyond the path itself.
const ADD_DIR_OVERHEAD: usize = 12;

/// The folder entries a Claude Code seat is started with (`--add-dir`): all of
/// `effective`'s but a report's working folder that holds `.claude/skills`,
/// which Claude Code would load as the superior's own skills (ruling
/// @coordinator-opus 2026-12-10 m31bbcb3bb370, option b: Claude Code only,
/// `.claude/skills` only; every other harness keeps every report's folder).
/// The second value counts the folders left out; the engine paths
/// (`orgtree_read_scratch`, mail attachments) still reach them.
#[logged]
pub fn claude_dirs(effective: &Value) -> (Vec<Value>, usize) {
    let mut left_out = 0;
    let kept = effective["add_dirs"].as_array().into_iter().flatten()
        .filter(|d| {
            let skip = is_report_folder(d)
                && d["path"].as_str().is_some_and(|p| std::path::Path::new(p).join(".claude").join("skills").is_dir());
            if skip { left_out += 1; }
            !skip
        })
        .cloned().collect();
    (kept, left_out)
}

/// `effective` plus the working folder of every report below the agent
/// (`domain::teams::reports_in`; docket
/// superiors-can-read-and-attach-their-descendants-w, USER 2026-12-10 12:09Z
/// "all reports should be read and write to their superior"), nearest first,
/// with the org notes folder's write rule: read-write when the seat may write
/// its own folder, else read-only. Never stored; marked `report`, so the
/// prompt never lists them (a hire below would change the prompt) and their
/// AGENTS.md is never read into the superior's notes (nor its skills:
/// `runtime::actor::skill_roots`, and for Claude Code `claude_dirs`). Past `budget`
/// characters of paths the rest are left out, deepest first, and counted in
/// the second value: those stay readable and attachable through the engine
/// (`orgtree_read_scratch`, mail attachments), only not natively.
#[logged]
pub fn with_reports(effective: &Value, reports: &[crate::domain::teams::Report], budget: usize) -> (Value, usize) {
    let mut out = effective.clone();
    let pm = out["permission_mode"].as_str().unwrap_or("acceptEdits");
    let may_write = out["tools"].get("edit").and_then(Value::as_bool).unwrap_or(true) && pm != "plan";
    let mut dirs = out["add_dirs"].as_array().cloned().unwrap_or_default();
    let (mut used, mut left_out) = (0usize, 0usize);
    for r in reports {
        let path = r.dir.to_string_lossy().to_string();
        let cost = path.chars().count() + ADD_DIR_OVERHEAD;
        if used + cost > budget { left_out += 1; continue; }
        used += cost;
        // a stored grant of the same folder keeps its own entry and mode
        if dirs.iter().any(|d| d["path"].as_str().is_some_and(|p| norm_path(p) == norm_path(&path))) { continue; }
        dirs.push(json!({ "path": path, "mode": if may_write { "rw" } else { "ro" }, "report": r.name, "report_id": r.id }));
    }
    out["add_dirs"] = Value::Array(dirs);
    (out, left_out)
}

/// Is this folder entry a report's working folder (`with_reports`)?
#[logged]
pub fn is_report_folder(dir: &Value) -> bool {
    dir["report_id"].is_i64()
}

/// A folder an agent holds by position, not by a grant: the org's shared
/// folder, a team workspace or a report's working folder. The prompt
/// describes these on their own, never among the granted folders.
#[logged]
pub fn is_shared(dir: &Value) -> bool {
    is_org_notes(dir) || is_team_workspace(dir) || is_report_folder(dir)
}

/// Refuse a capability grant above the caller, rather than storing a dormant
/// privilege that could become effective after a move. Only supplied axes count.
#[logged]
pub fn require_grant(wanted: &Value, ceiling: &Value) -> anyhow::Result<()> {
    let normal = normalize(wanted);
    let bounded = clamp(&normal, ceiling);
    for key in ["add_dirs", "tools", "org_visibility", "permission_mode"] {
        if wanted.get(key).is_some() && normal[key] != bounded[key] {
            crate::refuse!(Forbidden, "{key} exceeds your own capability; nobody grants above themselves");
        }
    }
    Ok(())
}

/// Raise only explicitly granted axes, retaining unrelated existing grants.
#[logged]
pub fn raise(current: &Value, wanted: &Value) -> Value {
    let mut out = normalize(current);
    let want = normalize(wanted);
    if wanted.get("tools").is_some() {
        for k in ["bash", "web", "edit", "subagents", "orgtree_disabled"] {
            if want["tools"][k] == true { out["tools"][k] = json!(true); }
        }
        for g in super::tool_groups::GROUPS {
            if wanted["tools"]["orgtree"][*g] == true {
                out["tools"]["orgtree"][*g] = json!(true);
            }
        }
        let mut mcp = out["tools"]["mcp"].as_array().cloned().unwrap_or_default();
        for m in want["tools"]["mcp"].as_array().into_iter().flatten() {
            if !mcp.contains(m) { mcp.push(m.clone()); }
        }
        if mcp.contains(&json!("*")) { mcp = vec![json!("*")]; }
        out["tools"]["mcp"] = json!(mcp);
        out["tools"] = normalize_tools(&out["tools"]);
    }
    if wanted.get("add_dirs").is_some() {
        let mut dirs = out["add_dirs"].as_array().cloned().unwrap_or_default();
        for d in want["add_dirs"].as_array().into_iter().flatten() {
            let p = d["path"].as_str().unwrap_or("");
            let covered = dirs.iter().any(|x| path_within(p, x["path"].as_str().unwrap_or("")) && (d["mode"] == "ro" || x["mode"] == "rw"));
            if !covered {
                dirs.retain(|x| !(path_within(x["path"].as_str().unwrap_or(""), p) && (x["mode"] == "ro" || d["mode"] == "rw")));
                dirs.push(d.clone());
            }
        }
        out["add_dirs"] = json!(dirs);
    }
    if wanted.get("permission_mode").is_some() && pm_rank(want["permission_mode"].as_str().unwrap_or("")) > pm_rank(out["permission_mode"].as_str().unwrap_or("")) {
        out["permission_mode"] = want["permission_mode"].clone();
    }
    if wanted.get("org_visibility").is_some() && vis_rank(want["org_visibility"].as_str().unwrap_or("")) > vis_rank(out["org_visibility"].as_str().unwrap_or("")) {
        out["org_visibility"] = want["org_visibility"].clone();
    }
    out
}

/// The tools a user's save turns on, as the grant `raise` passes up: what `after` has and `before` did not, plus
/// what the save names in `raise_tools` (a tool already stored on the agent that has no effect while a superior
/// lacks it is not a change, so the window says that the user turned it on). Nothing else that is stored counts:
/// an unrelated save never passes it up. Every switch is written out, because a missing one reads as on. None
/// when nothing is granted.
#[logged]
pub fn tool_grant(before: Option<&Value>, after: &Value, named: &Value) -> Option<Value> {
    let after = normalize_tools(after);
    let before = before.map(normalize_tools);
    let mut any = false;
    let mut grant = json!({});
    for k in ["bash", "web", "edit", "subagents", "orgtree_disabled"] {
        let on = after[k] == true && (named[k] == true || before.as_ref().is_some_and(|b| b[k] != true));
        any |= on;
        grant[k] = json!(on);
    }
    let mut groups = json!({});
    for g in super::tool_groups::GROUPS {
        if after["orgtree"][*g] == true && (named["orgtree"][*g] == true || before.as_ref().is_some_and(|b| b["orgtree"][*g] != true)) {
            groups[*g] = json!(true);
            any = true;
        }
    }
    grant["orgtree"] = groups;
    let list = |v: &Value| -> Vec<Value> { v["mcp"].as_array().cloned().unwrap_or_default() };
    let (have, all) = (list(&after), json!("*"));
    let mut mcp: Vec<Value> = list(named).into_iter().filter(|s| s.is_string() && (have.contains(s) || have.contains(&all))).collect();
    if let Some(b) = &before {
        let had = list(b);
        if !had.contains(&all) {
            mcp.extend(have.into_iter().filter(|s| !had.contains(s)));
        }
    }
    any |= !mcp.is_empty();
    grant["mcp"] = json!(mcp);
    any.then_some(grant)
}

/// Positive intent in a whole-list user edit. Unchanged dormant folders and
/// removals/downgrades are not new authorization to expand the org ceiling.
#[logged]
pub fn folder_additions(before: &Value, after: &Value) -> Vec<Value> {
    let old = before.as_array().map(Vec::as_slice).unwrap_or_default();
    let mut added: Vec<Value> = Vec::new();
    for d in after.as_array().into_iter().flatten() {
        let key = norm_path(d["path"].as_str().unwrap_or(""));
        // Normalization retains historical aliases. Any equivalent RW row
        // already covers an unchanged RW intent, regardless of row order.
        if old.iter().any(|o| norm_path(o["path"].as_str().unwrap_or("")) == key
            && (o["mode"] == "rw" || d["mode"] == "ro")) {
            continue;
        }
        // Aggregate the newly supplied intent only, without rewriting stored
        // scope. A new mixed RO/RW list contributes one adequate RW grant.
        if let Some(existing) = added.iter_mut().find(|o| norm_path(o["path"].as_str().unwrap_or("")) == key) {
            if d["mode"] == "rw" { *existing = d.clone(); }
        } else { added.push(d.clone()); }
    }
    added
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tools(on: Value) -> Value {
        let mut t = json!({ "bash": false, "web": false, "edit": false, "subagents": false, "orgtree_disabled": false, "mcp": [],
            "orgtree": { "docket": false, "team": false } });
        crate::settings::deep_merge(&mut t, &on);
        t
    }

    #[test]
    fn an_agent_in_anothers_place_takes_its_rights_and_keeps_the_rest() {
        let own = json!({ "add_dirs": [], "tools": tools(json!({})), "org_visibility": "self", "permission_mode": "plan",
            "effort": "low", "model_version": "mine", "fast_mode": true, "session": "session0", "account_fallback": true, "peer_mail": false });
        let place = json!({ "add_dirs": [{ "path": "S:/x", "mode": "ro" }], "tools": tools(json!({ "bash": true })), "org_visibility": "full",
            "permission_mode": "acceptEdits", "effort": "max", "model_version": "theirs", "auto_cheap_compact": { "enabled": true } });
        let out = in_place_of(&own, &place);
        for k in ["add_dirs", "tools", "org_visibility", "permission_mode"] { assert_eq!(out[k], normalize(&place)[k], "{k}"); }
        for k in ["effort", "model_version", "fast_mode", "session", "account_fallback", "peer_mail"] { assert_eq!(out[k], own[k], "{k}"); }
        assert!(out.get("auto_cheap_compact").is_none(), "not taken over either");
    }

    /// USER 2026-12-22 medf4b2b4b619 "it should auto-bubble up tool grants like that".
    #[test]
    fn a_tool_grant_is_what_the_save_turns_on() {
        let before = tools(json!({ "bash": true, "mcp": ["old"] }));
        let after = tools(json!({ "bash": true, "web": true, "orgtree_disabled": true, "mcp": ["new", "old"], "orgtree": { "team": true } }));
        let grant = tool_grant(Some(&before), &after, &Value::Null).unwrap();
        assert_eq!((&grant["bash"], &grant["web"], &grant["edit"], &grant["orgtree_disabled"]), (&json!(false), &json!(true), &json!(false), &json!(true)));
        assert_eq!((&grant["mcp"], &grant["orgtree"]), (&json!(["new"]), &json!({ "team": true })));
        // the superior gets exactly that, and keeps what it has
        let up = raise(&json!({ "tools": tools(json!({ "edit": true, "mcp": ["mine"] })) }), &json!({ "tools": grant }))["tools"].clone();
        assert_eq!((&up["bash"], &up["web"], &up["edit"], &up["orgtree_disabled"]), (&json!(false), &json!(true), &json!(true), &json!(true)));
        assert_eq!((&up["mcp"], &up["orgtree"]["team"], &up["orgtree"]["docket"]), (&json!(["mine", "new"]), &json!(true), &json!(false)));
    }

    #[test]
    fn a_stored_tool_without_effect_is_passed_up_only_when_the_save_names_it() {
        let stored = tools(json!({ "web": true, "mcp": ["voice"], "orgtree": { "docket": true } }));
        // saving something else, or turning something off, grants nothing
        assert_eq!(tool_grant(Some(&stored), &stored, &Value::Null), None);
        assert_eq!(tool_grant(Some(&stored), &tools(json!({ "web": true })), &json!({})), None);
        let named = tool_grant(Some(&stored), &stored, &json!({ "mcp": ["voice"], "orgtree": { "docket": true } })).unwrap();
        assert_eq!((&named["web"], &named["mcp"], &named["orgtree"]), (&json!(false), &json!(["voice"]), &json!({ "docket": true })));
        // only what the agent itself has after the save
        assert_eq!(tool_grant(Some(&stored), &stored, &json!({ "bash": true, "mcp": ["other", 7], "orgtree": { "team": true } })), None);
        // every server held: a named one is within it, and dropping the wildcard for a list grants nothing
        let all = tools(json!({ "mcp": ["*"] }));
        assert_eq!(tool_grant(Some(&all), &all, &json!({ "mcp": ["voice"] })).unwrap()["mcp"], json!(["voice"]));
        assert_eq!(tool_grant(Some(&all), &tools(json!({ "mcp": ["voice"] })), &Value::Null), None);
        // a hire has nothing before it: what it takes by default is no grant
        assert_eq!(tool_grant(None, &stored, &Value::Null), None);
        assert_eq!(tool_grant(None, &stored, &json!({ "web": true })).unwrap()["web"], json!(true));
    }

    #[test]
    fn native_tools_default_off_parent_clamp_and_explicit_raise() {
        assert_eq!(normalize(&json!({}))["tools"]["orgtree_disabled"],false);
        assert_eq!(default_tools()["orgtree_disabled"],false);
        let enabled=json!({"tools":{"orgtree_disabled":true}});
        let ceiling=org_ceiling(&json!([]));
        assert_eq!(clamp(&enabled,&ceiling)["tools"]["orgtree_disabled"],true);
        assert_eq!(clamp(&enabled,&json!({}))["tools"]["orgtree_disabled"],false);
        assert_eq!(clamp(&json!({}),&enabled)["tools"]["orgtree_disabled"],false);
        assert_eq!(clamp(&transparent(),&enabled)["tools"]["orgtree_disabled"],true);
        assert!(require_grant(&enabled,&json!({})).is_err());
        assert_eq!(raise(&json!({}),&enabled)["tools"]["orgtree_disabled"],true);
        assert_eq!(raise(&enabled,&json!({"tools":{"bash":true}}))["tools"]["orgtree_disabled"],true);
    }


    #[test]
    fn whole_list_folder_intent_excludes_unchanged_latent_and_negative_edits() {
        let before = json!([{ "path": "E:\\latent", "mode": "rw" }, { "path": "E:\\upgrade", "mode": "ro" },
            { "path": "E:\\narrow", "mode": "rw" }, { "path": "E:\\remove", "mode": "rw" }]);
        let after = json!([{ "path": "E:/latent", "mode": "rw" }, { "path": "E:/upgrade", "mode": "rw" },
            { "path": "E:/narrow", "mode": "ro" }, { "path": "E:\\new-ro", "mode": "ro" }]);
        assert_eq!(folder_additions(&before, &after), json!([
            { "path": "E:/upgrade", "mode": "rw" }, { "path": "E:\\new-ro", "mode": "ro" }
        ]).as_array().unwrap().clone());
    }

    #[test]
    fn whole_list_folder_intent_aggregates_equivalent_modes_in_either_order() {
        let aliases = ["E:/latent/child/../.", "E:\\latent"];
        for modes in [["ro", "rw"], ["rw", "ro"]] {
            let before = json!([{ "path": aliases[0], "mode": modes[0] }, { "path": aliases[1], "mode": modes[1] }]);
            assert!(folder_additions(&before, &before).is_empty());
            let spelling = if cfg!(windows) { "e:/LATENT" } else { "E:/latent" };
            assert!(folder_additions(&before, &json!([{ "path": spelling, "mode": "rw" }])).is_empty());
        }
        let before = json!([{ "path": aliases[0], "mode": "ro" }, { "path": aliases[1], "mode": "ro" }]);
        let after = json!([{ "path": aliases[0], "mode": "ro" }, { "path": aliases[1], "mode": "rw" }]);
        assert_eq!(folder_additions(&before, &after), vec![after[1].clone()]);
        assert_eq!(folder_additions(&json!([]), &after), vec![after[1].clone()]);
    }

    #[test]
    fn group_denials_survive_normalization_and_parent_intersection() {
        let parent = json!({"tools":{"orgtree":{"team":false,"docket":false}}});
        let child = json!({"tools":{"orgtree":{"messaging":false}}});
        let effective = clamp(&child, &parent);
        assert_eq!(effective["tools"]["orgtree"]["team"], false);
        assert_eq!(effective["tools"]["orgtree"]["docket"], false);
        assert_eq!(effective["tools"]["orgtree"]["messaging"], false);
        assert_eq!(effective["tools"]["orgtree"]["watchdogs"], true);
        assert!(require_grant(&json!({"tools":{"orgtree":{"team":true}}}), &parent).is_err());
        let raised = raise(&effective, &json!({"tools":{"orgtree":{"messaging":true}}}));
        assert_eq!(raised["tools"]["orgtree"]["messaging"], true);
        assert_eq!(raised["tools"]["orgtree"]["team"], false);
    }

    #[test]
    fn team_workspaces_join_a_launch_scope_marked_nearest_first() {
        let teams = crate::domain::teams::workspaces(std::path::Path::new("D:/s/_teams"),
            &[(7, "ivy".into()), (3, "lead".into())]);
        let stored = json!({ "add_dirs": [{ "path": "D:/s/_teams/3", "mode": "ro" }, { "path": "E:/repo", "mode": "rw" }] });
        let eff = with_team_workspaces(&stored, &teams);
        let dirs = eff["add_dirs"].as_array().unwrap();
        assert_eq!(dirs.len(), 3, "the stored grant of the same folder is replaced");
        assert!(!is_shared(&dirs[0]) && is_team_workspace(&dirs[1]) && is_shared(&dirs[2]));
        assert_eq!((dirs[1]["mode"].as_str(), dirs[1]["team"].as_str(), dirs[1]["own_team"].as_bool()), (Some("rw"), Some("ivy"), Some(true)));
        assert_eq!(dirs[2]["team"], "lead");
        let ro = with_team_workspaces(&json!({ "tools": { "edit": false } }), &teams);
        assert_eq!(ro["add_dirs"][0]["mode"], "ro");
        let plan = with_team_workspaces(&json!({ "permission_mode": "plan" }), &teams);
        assert_eq!(plan["add_dirs"][0]["mode"], "ro");
    }

    #[test]
    fn org_notes_folder_joins_a_launch_scope_marked_with_the_seat_write_right() {
        let notes = "D:\\data\\scratch\\proof\\_shared";
        let stored = json!({ "permission_mode": "acceptEdits", "tools": { "edit": true },
            "add_dirs": [{ "path": "E:\\repo", "mode": "ro" }, { "path": "D:/data/scratch/proof/_shared/.", "mode": "ro" }] });
        let eff = with_org_notes(&stored, notes);
        // a stored grant of the same folder gives way; every other folder stays as it was
        assert_eq!(eff["add_dirs"], json!([{ "path": "E:\\repo", "mode": "ro" }, { "path": notes, "mode": "rw", "org_notes": true }]));
        assert!(is_org_notes(&eff["add_dirs"][1]) && !is_org_notes(&eff["add_dirs"][0]));
        assert_eq!(eff["permission_mode"], "acceptEdits");
        // a seat that may not write its own folder only reads the notes
        for seat in [json!({ "permission_mode": "plan" }), json!({ "tools": { "edit": false } })] {
            assert_eq!(with_org_notes(&seat, notes)["add_dirs"], json!([{ "path": notes, "mode": "ro", "org_notes": true }]));
        }
    }

    #[test]
    fn a_project_node_passes_its_parents_scope_through() {
        let parent = json!({ "permission_mode": "default", "org_visibility": "team",
            "add_dirs": [{ "path": "E:\\repo", "mode": "rw" }], "tools": { "bash": false, "mcp": ["git"] } });
        let through = clamp(&transparent(), &parent);
        assert_eq!(through, normalize(&parent));
        // its child is clamped by the agent above the project, never by an empty project scope
        let child = json!({ "add_dirs": [{ "path": "E:\\repo\\src", "mode": "rw" }], "tools": { "mcp": ["git"] } });
        let eff = clamp(&child, &through);
        assert_eq!(eff["add_dirs"], json!([{ "path": "E:\\repo\\src", "mode": "rw" }]));
        assert_eq!(eff["tools"]["bash"], false);
        assert_eq!(eff["tools"]["mcp"], json!(["git"]));
        assert_eq!(eff["permission_mode"], "default");
        // an ordinary empty scope would have dropped every folder
        assert_eq!(clamp(&child, &clamp(&json!({}), &parent))["add_dirs"], json!([]));
        assert!(is_transparent(&transparent()) && !is_transparent(&json!({})));
    }

    #[test]
    fn dirs_diff_matches_paths_and_reports_modes() {
        let before = vec![json!({ "path": "E:\\A", "mode": "rw" }), json!({ "path": "E:\\B", "mode": "rw" })];
        let after = vec![json!({ "path": "E:/B", "mode": "ro" }), json!({ "path": "E:\\C" })];
        let d = dirs_diff(&before, &after);
        assert_eq!(d["added"], json!([{ "path": "E:\\C", "mode": "rw" }]));
        assert_eq!(d["changed"], json!([{ "path": "E:/B", "from": "rw", "to": "ro" }]));
        assert_eq!(d["removed"], json!([{ "path": "E:\\A", "mode": "rw" }]));
        assert!(dirs_changed(&d));
        assert!(!dirs_changed(&dirs_diff(&before, &before)));
    }
}
