//! Settings: per-org settings and hire defaults, app-wide defaults, org.md,
//! runtime settings, provider switches, charters and the folder browser.

use std::path::{Path as FsPath, PathBuf};
use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Map, Value};

use crate::domain::scope;
use crate::engine::Engine;
use crate::feed::groups::{effective_settings, effective_settings_for, org_headless, setting_defaults};
use crate::changes::{self, Change};
use crate::http::error::{ApiError, ApiResult};
use crate::http::orgs::org;
use crate::runtime::AgentMsg;

mod charter_scan;

/// Keys an org's settings document may hold (others are refused or inert).
const ORG_KEYS: &[&str] = &[
    "max_top_grant", "default_top_grant", "compact_at", "default_tools", "default_visibility", "default_account",
    "permission_mode", "default_effort", "auto_resume", "auto_resume_compact", "auto_cheap_compact",
    "org_inbox_enabled", "org_inbox_mode", "org_inbox_multi_holder", "reaction_wake", "account_fallback_default", "headless", "disabled_accounts",
    "quick_chat", "default_fast_mode",
];

/// An organization setting as a window is shown it (the settings group of
/// `feed/groups.rs`): what a save's `expect` is compared with
/// (`domain/expect.rs`). `None` for what is no setting.
#[nolog]
fn org_setting_shown(effective: &Value, name: &str, field: &str) -> Option<Value> {
    Some(match field {
        "org_name" => json!(name),
        "org_dirs" => effective["dirs"].clone(),
        "compact_at" => json!(crate::feed::groups::compact_frac(&effective["compact_at"])),
        key if ORG_KEYS.contains(&key) => effective.get(key).cloned().unwrap_or(Value::Null),
        _ => return None,
    })
}

/// The compaction threshold is saved as a percentage and shown as a
/// fraction: an expectation may be either.
#[nolog]
fn percent_as_fraction(expect: &mut Map<String, Value>) {
    if let Some(percent) = expect.get("compact_at").and_then(Value::as_f64).filter(|p| *p > 1.0) {
        expect.insert("compact_at".into(), json!(percent / 100.0));
    }
}

/// Settings of removed features: accepted and ignored (the UI no longer shows them).
const INERT_KEYS: &[&str] = &[
    "fable_limit_policy", "fable_filter_policy", "fable_filter_model", "clear_fable_lock", "prefer_reserve",
    "clear_prefer_reserve",
    // moved to App settings > Runtime (credit_bubble_*): for the user's own actions only (USER 2026-10-22 14:30Z)
    "cascade_hire", "cascade_alloc",
];

#[logged]
fn dirs_of(v: &Value) -> (Vec<Value>, Vec<String>) {
    let mut warnings = Vec::new();
    let dirs = scope::normalize(&json!({ "add_dirs": v }))["add_dirs"].as_array().cloned().unwrap_or_default();
    for d in &dirs {
        if let Some(p) = d["path"].as_str() {
            if !FsPath::new(p).is_dir() {
                warnings.push(format!("{p} does not exist (yet); agents cannot use it until it does"));
            }
        }
    }
    (dirs, warnings)
}

/// 3.x's org_dirs edit (native storage, `_org_settings_apply`): a folder
/// taken off the org is revoked from every top-level grant, and one turned
/// read-only is downgraded there; descendants follow their parent chain.
/// Adding a folder back, or making it read/write again, reaches only future
/// hires (an upgrade is granted per agent), never a grant the edit took
/// away. The workspace is not one of these folders. Returns 3.x's warnings.
#[logged]
async fn sweep_top_grants(
    client: &impl tokio_postgres::GenericClient,
    org_id: i64,
    workspace: &str,
    old: &Value,
    new: &[Value],
) -> anyhow::Result<Vec<String>> {
    let ws = scope::norm_path(workspace);
    let held = |dirs: &[Value]| -> Vec<(String, String, String)> {
        dirs.iter()
            .filter_map(|d| {
                let p = d["path"].as_str()?;
                let k = scope::norm_path(p);
                (k != ws).then(|| (k, p.to_string(), d["mode"].as_str().unwrap_or("rw").to_string()))
            })
            .collect()
    };
    let old = held(old.as_array().map(Vec::as_slice).unwrap_or_default());
    let new = held(new);
    let gone: Vec<&(String, String, String)> = old.iter().filter(|(k, ..)| !new.iter().any(|(n, ..)| n == k)).collect();
    let down: Vec<&(String, String, String)> = new
        .iter()
        .filter(|(k, _, m)| m == "ro" && old.iter().any(|(o, _, om)| o == k && om == "rw"))
        .collect();
    if gone.is_empty() && down.is_empty() {
        return Ok(Vec::new());
    }
    let rows = client
        .query(
            "SELECT id, name, scope FROM ot.agents WHERE org_id = $1 AND kind='agent' AND ot.superior_of(id) IS NULL AND state <> 'deleted'
              ORDER BY sibling_order, id FOR UPDATE",
            &[&org_id],
        )
        .await?;
    let mut warnings = Vec::new();
    let mut downgraded = vec![0usize; down.len()];
    for r in &rows {
        let (id, name, mut sc): (i64, String, Value) = (r.get(0), r.get(1), r.get(2));
        let Some(dirs) = sc.get_mut("add_dirs").and_then(Value::as_array_mut) else { continue };
        let mut changed = false;
        for (k, path, _) in &gone {
            let n = dirs.len();
            dirs.retain(|d| d["path"].as_str().map(|p| scope::norm_path(p) != *k).unwrap_or(true));
            if dirs.len() != n {
                warnings.push(format!("revoked {path} from {name}"));
                changed = true;
            }
        }
        for d in dirs.iter_mut() {
            let Some(k) = d["path"].as_str().map(scope::norm_path) else { continue };
            if let Some(i) = down.iter().position(|(dk, ..)| *dk == k) {
                if d["mode"].as_str() != Some("ro") {
                    d["mode"] = json!("ro");
                    downgraded[i] += 1;
                    changed = true;
                }
            }
        }
        if changed {
            client.execute("UPDATE ot.agents SET scope = $2, row_version = row_version + 1 WHERE id = $1", &[&id, &sc]).await?;
        }
    }
    for ((_, path, _), n) in down.iter().zip(downgraded) {
        if n > 0 {
            warnings.push(format!(
                "downgraded {path} to read-only on {n} top-level grants; descendant permissions follow their current parent chain"
            ));
        }
    }
    Ok(warnings)
}

/// 3.x's value checks on an org setting (the Settings body,
/// set_hire_defaults): a bad value is refused (422) rather than stored,
/// where it would reach every later hire, or the CLI. `org` is the org whose
/// legacy org keys may be named (None: the app-wide defaults).
#[logged]
fn checked(e: &Engine, org: Option<&str>, key: &str, v: &Value) -> ApiResult<Value> {
    let bad = |why: String| Err(ApiError::unprocessable(why));
    match key {
        "org_inbox_mode" => match v.as_str() {
            Some("org"|"normal"|"dnd"|"closed") => Ok(v.clone()),
            _ => bad("org_inbox_mode must be org, normal, dnd or closed".into()),
        },
        "reaction_wake" => match v.as_str() {
            Some("never"|"first"|"always") => Ok(v.clone()),
            _ => bad("reaction_wake must be never, first or always".into()),
        },
        "default_fast_mode" => Ok(crate::providers::fast_mode::validate_defaults(&e.providers.state.load(),v)?),
        // Quick chat's starting choices in this org (set by a template)
        "quick_chat" => crate::domain::templates::quick_chat_in(&e.catalog, v).map_err(ApiError::unprocessable),
        // the lanes this org may not use (Org settings › Accounts)
        "disabled_accounts" => match v.as_array() {
            Some(ids) if ids.len() <= crate::org_accounts::MAX_IDS
                && ids.iter().all(|i| i.as_str().is_some_and(|s| !s.trim().is_empty() && s.len() <= 200)) => {
                let mut ids: Vec<String> = crate::org_accounts::ids_of(v).into_iter().collect();
                ids.sort();
                Ok(json!(ids))
            }
            _ => bad(format!("disabled_accounts is a list of at most {} account ids", crate::org_accounts::MAX_IDS)),
        },
        "permission_mode" => match v.as_str() {
            Some(m) if scope::PM_LEVELS.contains(&m) => Ok(v.clone()),
            _ => bad(format!("permission_mode must be one of {}", scope::levels_text(scope::PM_LEVELS))),
        },
        "default_visibility" => match v.as_str() {
            Some(m) if scope::VIS_LEVELS.contains(&m) => Ok(v.clone()),
            _ => bad(format!("default_visibility must be one of {}", scope::levels_text(scope::VIS_LEVELS))),
        },
        "default_effort" => match v.as_str() {
            // an org default spans harnesses: any level one of them names (each
            // launch sends its own harness's name, `catalog::launch_effort`)
            Some(x) if x.is_empty() || crate::providers::catalog::effort_rank(x).is_some() => Ok(v.clone()),
            _ => bad(format!(
                "default_effort must be '' (the CLI's own default) or one of {}",
                scope::levels_text(crate::providers::catalog::EFFORT_ORDER)
            )),
        },
        "default_account" => match v.as_str().map(str::trim) {
            None => bad("default_account must be an account id ('' for none)".into()),
            Some(a) if a.is_empty() || ["primary", "default", "claude/primary", "openai/primary", "google/primary", "muse/primary"].contains(&a) => {
                Ok(json!(a))
            }
            Some(a) => match e.accounts.view().get(a) {
                None => bad(format!("no account '{a}' is registered")),
                Some(acc) if !acc.available_to(org) => bad(format!(
                    "account {a} is an org key restricted to its origin organization '{}'",
                    acc.origin_org.clone().unwrap_or_default()
                )),
                Some(_) => Ok(json!(a)),
            },
        },
        "default_tools" if v.is_object() => {
            crate::domain::tool_groups::validate(v)?;
            let mut tools = scope::normalize_tools(v);
            tools["orgtree_disabled"] = json!(false);
            Ok(tools)
        },
        "default_tools" => bad("default_tools is an object of tool switches".into()),
        "auto_resume" | "auto_resume_compact" | "org_inbox_multi_holder"
        | "org_inbox_enabled" | "account_fallback_default" | "headless" => {
            if v.is_boolean() {
                Ok(v.clone())
            } else {
                bad(format!("{key} must be true or false"))
            }
        }
        "max_top_grant" | "default_top_grant" | "compact_at" if !v.is_number() => bad(format!("{key} must be a number")),
        _ => Ok(v.clone()),
    }
}

/// A template's org-wide settings, checked as Org settings checks them, for
/// the org created from it. Only the portable keys
/// (`templates::ORG_SETTINGS`): a template never carries this computer's
/// folders, accounts or hubs.
#[logged]
pub fn template_settings(e: &Engine, m: &Map<String, Value>) -> Result<Map<String, Value>, String> {
    let mut out = Map::new();
    for (k, v) in m {
        // an older template may still carry the retired credit-bubbling values: accepted, ignored
        if crate::domain::templates::RETIRED_SETTINGS.contains(&k.as_str()) {
            continue;
        }
        if !crate::domain::templates::ORG_SETTINGS.contains(&k.as_str()) {
            return Err(format!("a template cannot set the org setting '{k}'"));
        }
        if v.is_null() || (matches!(k.as_str(), "max_top_grant" | "default_top_grant") && v.as_f64().is_some_and(|c| c < 0.0)) {
            continue;
        }
        let v = checked(e, None, k, v).map_err(|err| err.detail)?;
        match k.as_str() {
            "compact_at" if !v.as_f64().is_some_and(|c| (50.0..=95.0).contains(&c)) => {
                return Err("compact_at is a percentage between 50 and 95".into());
            }
            "auto_cheap_compact" => {
                let current = effective_settings(&Value::Null, &e.settings.defaults())["auto_cheap_compact"].clone();
                if let Some(acc) = crate::settings::cheap_compact(&v, &current, true)? {
                    out.insert(k.clone(), acc);
                }
            }
            _ => {
                out.insert(k.clone(), v);
            }
        }
    }
    crate::domain::orginbox::normalize_patch(&mut out).map_err(|e|e.to_string())?;
    Ok(out)
}

/// Every running agent of the org restarts its CLI before its next turn.
#[logged]
pub async fn reconfigure_org(engine: &Engine, org_id: i64) -> anyhow::Result<()> {
    let client = engine.db.get().await?;
    let ids: Vec<i64> = client
        .query("SELECT id FROM ot.agents WHERE org_id = $1 AND state = 'live'", &[&org_id])
        .await?
        .iter()
        .map(|r| r.get(0))
        .collect();
    drop(client);
    for id in ids {
        if let Some(h) = engine.agents.get(id) {
            h.send(AgentMsg::Reconfigured);
        }
    }
    Ok(())
}

/// Every live agent of every org: the instructions for all orgs changed.
#[logged]
pub async fn reconfigure_all(engine: &Engine) -> anyhow::Result<()> {
    for o in engine.orgs.all() {
        reconfigure_org(engine, o.id).await?;
    }
    Ok(())
}

/// V1 §9.6 headless toggle couplings & warnings (post-2026-09-12 decoupling;
/// USER 2026-12-13 m270a9ee89e3e + coordinator Q4 ruling maef681fe6e3e):
/// - `false -> true`: force `auto_resume = true` with a warning when off so a
///   usage-limit freeze never parks an unattended org.
/// - `true -> false`: warn the user to review accumulated user inbox mail.
/// Returns `(headless_changed, warnings)`.
#[logged]
fn apply_headless_couplings(
    old_settings: &Value,
    app_defaults: &Map<String, Value>,
    standalone: bool,
    patch: &mut Map<String, Value>,
) -> (bool, Vec<String>) {
    let mut warnings = Vec::new();
    let Some(next) = patch.get("headless").and_then(Value::as_bool) else {
        return (false, warnings);
    };
    let was = org_headless(old_settings, standalone);
    if next && !was {
        let auto_resume = patch
            .get("auto_resume")
            .and_then(Value::as_bool)
            .unwrap_or_else(|| {
                effective_settings(old_settings, app_defaults)["auto_resume"]
                    .as_bool()
                    .unwrap_or(true)
            });
        if !auto_resume {
            patch.insert("auto_resume".into(), json!(true));
            warnings.push(
                "auto-resume forced ON — a limit freeze must not park an org nobody will un-park".into(),
            );
        }
    } else if !next && was {
        warnings.push(
            "headless off — review the user inbox for what accumulated while nobody was watching".into(),
        );
    }
    (next != was, warnings)
}

#[logged]
pub async fn save_org(State(e): State<Arc<Engine>>, Path(slug): Path<String>, Json(mut b): Json<Map<String, Value>>) -> ApiResult<Json<Value>> {
    let o = org(&e, &slug)?;
    // what the edits started from, when the window says so (`domain/expect.rs`); compared below, under the row lock
    let mut expect = crate::domain::expect::take(&mut b).map_err(ApiError::bad_request)?;
    if let Some(expect) = &mut expect {
        percent_as_fraction(expect);
    }
    let mut patch = Map::new();
    let mut warnings = Vec::new();
    // a display-name change (Org settings > Basic > Name): the slug never moves
    let mut new_name: Option<String> = None;
    for (k, v) in &b {
        if v.is_null() {
            continue;
        }
        match k.as_str() {
            "org_name" => {
                let raw = v.as_str().ok_or_else(|| ApiError::unprocessable("org_name is text"))?;
                new_name = Some(crate::http::orgops::validate_org_name(raw)?);
            }
            "org_dirs" => {
                // 3.x: a malformed entry is refused, never read as "no folders"
                let entries = v.as_array().ok_or_else(|| ApiError::unprocessable("org_dirs is a list of folders"))?;
                if let Some(bad) = entries.iter().find(|d| !(d.is_string() || d.get("path").is_some_and(Value::is_string))) {
                    return Err(ApiError::unprocessable(format!("org_dirs entries must be a path string or {{path, mode}} — got {bad}")));
                }
                let (dirs, w) = dirs_of(v);
                warnings.extend(w);
                patch.insert("dirs".into(), Value::Array(dirs));
            }
            // a negative cap or default grant is ignored, as 3.x did (a cap of 0 is
            // stored: uncapped, D-014)
            "max_top_grant" | "default_top_grant" if v.as_f64().is_some_and(|c| c < 0.0) => {}
            "net_autoconnect" | "net_hubs" | "net_hub_address" => {}
            key if ORG_KEYS.contains(&key) => {
                patch.insert(key.into(), checked(&e, Some(&o.slug), key, v)?);
            }
            key if INERT_KEYS.contains(&key) => {}
            other => return Err(ApiError::bad_request(format!("unknown setting {other}"))),
        }
    }
    crate::domain::orginbox::normalize_patch(&mut patch)?;
    if let Some(acc) = patch.get("auto_cheap_compact") {
        // checked whole here; merged with the stored value below
        crate::settings::cheap_compact(acc, &Value::Null, true).map_err(ApiError::unprocessable)?;
    }
    if let Some(c) = patch.get("compact_at").and_then(Value::as_f64) {
        if !(50.0..=95.0).contains(&c) {
            return Err(ApiError::bad_request("compact_at is a percentage between 50 and 95"));
        }
    }
    // Cancel org-owned I/O before taking the database row lock. This also
    // serializes re-enable with pending disable writers without global locks.
    let inbox_pause = if patch.contains_key("org_inbox_enabled") {
        Some(e.net.isolation.pause(o.id).await)
    } else { None };
    let mut conn = e.db.get().await?;
    let client = conn.transaction().await?;
    // No referenced org key is changed. Keep settings writers exclusive to
    // each other while allowing FK KEY SHARE from ordinary node operations.
    let old: Value = client.query_one("SELECT settings FROM ot.orgs WHERE id = $1 FOR NO KEY UPDATE", &[&o.id]).await?.get(0);
    // Org decides: the gate follows the org's stored choice (USER 2026-11-25 14:10:26Z)
    crate::domain::orginbox::resolve_patch(&mut patch, &old);
    if let Some(expect) = &expect {
        let effective = effective_settings_for(&old, &e.settings.defaults(), e.cfg.standalone);
        let name = o.name.load_full();
        let mut changed = crate::domain::expect::differing(expect, |field| org_setting_shown(&effective, name.as_str(), field))
            .map_err(ApiError::bad_request)?;
        if !changed.is_empty() {
            // nothing is written: the answer says what is stored now, who changed it and when
            for field in &mut changed {
                let key = if field.field == "org_dirs" { "dirs" } else { field.field.as_str() };
                field.by = crate::domain::expect::org_changed_by(&*client, o.id, key).await?;
            }
            return Err((&crate::domain::expect::refusal("org", changed)).into());
        }
    }
    let (headless_changed, headless_warnings) = apply_headless_couplings(&old, &e.settings.defaults(), e.cfg.standalone, &mut patch);
    warnings.extend(headless_warnings);
    if let Some(acc) = patch.remove("auto_cheap_compact") {
        // 3.x: a partial write keeps the other current value; occ stays within 5–95%
        let current = effective_settings(&old, &e.settings.defaults())["auto_cheap_compact"].clone();
        if let Some(v) = crate::settings::cheap_compact(&acc, &current, true).map_err(ApiError::unprocessable)? {
            patch.insert("auto_cheap_compact".into(), v);
        }
    }
    if patch.get("org_inbox_multi_holder").and_then(Value::as_bool) == Some(false) {
        // never chooses a survivor: extra holders, and the extra binders of any thread (USER 2026-12-05 m626fc33b89af)
        if let Err(e) = crate::domain::orginbox::may_leave_multi_holder(&*client, o.id).await {
            return Err(ApiError::bad_request(format!("{e:#}")));
        }
    }
    let row = client
        .query_one(
            "UPDATE ot.orgs SET settings = settings || $2, row_version = row_version + 1 WHERE id = $1 RETURNING settings, row_version",
            &[&o.id, &Value::Object(patch.clone())],
        )
        .await?;
    let stored: Value = row.get(0);
    let mut row_version: i64 = row.get(1);
    if let Some(name) = &new_name {
        let old_name = o.name.load_full();
        if name != old_name.as_str() {
            let Some(renamed) = client
                .query_opt(
                    "UPDATE ot.orgs SET name = $2, row_version = row_version + 1 WHERE id = $1 AND state = 'active' RETURNING row_version",
                    &[&o.id, name],
                )
                .await?
            else {
                return Err(ApiError::conflict("this organization is not active, so it cannot be renamed"));
            };
            row_version = renamed.get(0);
            client
                .execute(
                    "INSERT INTO ot.events (org_id, op, actor, detail, via) VALUES ($1, 'org_renamed', '@user', $2, $3)",
                    &[&o.id, &json!({ "from": old_name.as_str(), "to": name }), &crate::caller::via()],
                )
                .await?;
        }
    }
    if let Some(Value::Array(dirs)) = patch.get("dirs") {
        let workspace = e.cfg.workspace_dir(&o.slug).to_string_lossy().to_string();
        warnings.extend(sweep_top_grants(&*client, o.id, &workspace, &old["dirs"], dirs).await?);
    }
    if let Some(cap) = patch.get("max_top_grant").and_then(Value::as_f64).filter(|c| *c > 0.0) {
        // D-014: existing grants above a lowered cap are kept (the cap binds
        // increases), and the user is told which (3.x)
        let over: Vec<String> = client
            .query(
                "SELECT name, grant_credits::float8 FROM ot.agents
                  WHERE org_id = $1 AND kind='agent' AND ot.superior_of(id) IS NULL AND state = 'live' AND grant_credits > $2::float8
                  ORDER BY sibling_order, id",
                &[&o.id, &cap],
            )
            .await?
            .iter()
            .map(|r| format!("{} (grant {})", r.get::<_, String>(0), crate::util::round2(r.get::<_, f64>(1))))
            .collect();
        if !over.is_empty() {
            warnings.push(format!("top-level grants already above the new cap (kept as-is; the cap binds increases): {}", over.join(", ")));
        }
    }
    // the network settings live beside the settings document
    if b.contains_key("net_autoconnect") || b.contains_key("net_hubs") {
        let mut net = Map::new();
        let auto = b.get("net_autoconnect").and_then(Value::as_bool);
        if let Some(a) = auto {
            net.insert("autoconnect".into(), json!(a));
        }
        let stored: Option<Value> = client.query_one("SELECT net->'hubs' FROM ot.orgs WHERE id = $1", &[&o.id]).await?.get(0);
        let (hubs, warning) = saved_hubs(b.get("net_hubs"), stored.as_ref(), auto,
            || json!({ "id": crate::net::LOCAL_HUB_ID, "address": crate::net::local_address(&e), "enabled": true }));
        if let Some(hubs) = hubs {
            net.insert("hubs".into(), Value::Array(hubs));
        }
        warnings.extend(warning.map(str::to_string));
        client
            .execute("UPDATE ot.orgs SET net = net || $2 WHERE id = $1", &[&o.id, &Value::Object(net)])
            .await?;
        // a hub taken off the list is forgotten, its signing key too
        crate::net::forget_removed_hub_keys(&*client, o.id).await?;
        crate::net::kick(&e);
    }
    client
        .execute(
            "INSERT INTO ot.events (org_id, op, actor, detail, via) VALUES ($1, 'settings', '@user', $2, $3)",
            &[&o.id, &Value::Object(patch.clone()), &crate::caller::via()],
        )
        .await?;
    client.commit().await?;
    drop(conn);
    drop(inbox_pause);
    o.set_headless(row_version, org_headless(&stored, e.cfg.standalone));
    if patch.contains_key("org_inbox_enabled") {
        crate::net::kick(&e);
        changes::notify(&e, &o, vec![Change::OrgInbox, Change::Net]);
        crate::domain::orginbox::resume_pending(&e,o.id).await;
    }
    let mut changed = vec![Change::Org, Change::Events];
    if let Some(name) = new_name {
        if name != o.name.load().as_str() {
            // agents read the name from the handle on their next turn
            o.name.store(Arc::new(name));
            changed.push(Change::Registry);
        }
    }
    changes::notify(&e, &o, changed);
    if patch.contains_key("dirs") || patch.contains_key("permission_mode") || headless_changed {
        reconfigure_org(&e, o.id).await?;
    }
    if let Some(ids) = patch.get(crate::org_accounts::KEY) {
        crate::org_accounts::set(&o.slug, crate::org_accounts::ids_of(ids));
        // an agent bound to a lane switched off moves at its next turn; one
        // frozen because nothing was left is let go to look again (off the
        // save's own path: the reply does not wait for it)
        let (eng, org_id) = (e.clone(), o.id);
        tokio::spawn(async move { crate::org_accounts::recheck(&eng, org_id).await });
        crate::accounts::publish(&e);
    }
    let eff = effective_settings_for(&stored, &e.settings.defaults(), e.cfg.standalone);
    Ok(Json(json!({ "dirs": eff["dirs"], "warnings": warnings, "name": o.name.load().as_str() })))
}

/// The org's hire defaults (tools, visibility, effort, account).
#[logged]
pub async fn save_org_defaults(
    State(e): State<Arc<Engine>>,
    Path(slug): Path<String>,
    Json(b): Json<Map<String, Value>>,
) -> ApiResult<Json<Value>> {
    let mut keep = Map::new();
    // `expect` rides along: what these edits started from (`domain/expect.rs`)
    for k in ["default_tools", "default_visibility", "default_effort", "default_account", "expect"] {
        if let Some(v) = b.get(k) {
            keep.insert(k.into(), v.clone());
        }
    }
    let Json(_) = save_org(State(e), Path(slug), Json(keep)).await?;
    Ok(Json(json!({})))
}

#[logged]
fn defaults_payload(engine: &Engine) -> Value {
    defaults_shown(&engine.settings.get())
}

/// The app-wide defaults as the defaults form is shown them, from the stored
/// app settings document: what `GET /api/defaults` answers, and what a
/// save's `expect` is compared with.
#[nolog]
fn defaults_shown(doc: &Value) -> Value {
    let mut out = setting_defaults();
    if let Some(o) = out.as_object_mut() {
        for (k, v) in doc.get("defaults").and_then(Value::as_object).cloned().unwrap_or_default() {
            o.insert(k, v);
        }
        // the defaults form reads the threshold as a fraction
        let frac = crate::feed::groups::compact_frac(&o.get("compact_at").cloned().unwrap_or(Value::Null));
        o.insert("compact_at".into(), json!(frac));
    }
    out
}

/// The app-wide defaults a save's `expect` no longer matches, with who set
/// each last (`defaults_changed`, written beside the values by every save:
/// for each key the pair `[via, at]`).
#[nolog]
fn defaults_differing(doc: &Value, expect: &Map<String, Value>) -> std::result::Result<Vec<crate::domain::expect::Changed>, String> {
    let shown = defaults_shown(doc);
    let mut changed = crate::domain::expect::differing(expect, |field| match field {
        "org_dirs" => Some(shown["dirs"].clone()),
        key if ORG_KEYS.contains(&key) => Some(shown.get(key).cloned().unwrap_or(Value::Null)),
        _ => None,
    })?;
    for field in &mut changed {
        let stamp = &doc["defaults_changed"][field.field.as_str()];
        field.by = stamp[1].as_str().and_then(crate::util::parse_ts).map(|at| crate::domain::expect::Who {
            actor: crate::events::USER.to_string(), via: Some(stamp[0].clone()).filter(|v| !v.is_null()), at });
    }
    Ok(changed)
}

#[logged]
pub async fn get_defaults(State(e): State<Arc<Engine>>) -> ApiResult<Json<Value>> {
    Ok(Json(defaults_payload(&e)))
}

#[logged]
pub async fn save_defaults(State(e): State<Arc<Engine>>, Json(mut b): Json<Map<String, Value>>) -> ApiResult<Json<Value>> {
    // what the edits started from, when the window says so (`domain/expect.rs`)
    let mut expect = crate::domain::expect::take(&mut b).map_err(ApiError::bad_request)?;
    if let Some(expect) = &mut expect {
        percent_as_fraction(expect);
    }
    let mut defaults = Map::new();
    let mut top = Map::new();
    for (k, v) in &b {
        match k.as_str() {
            "org_inbox_enabled" => return Err(ApiError::bad_request("org mailbox access is an organization setting, not a hire default")),
            "headless" => return Err(ApiError::bad_request("headless mode is an organization setting, not a hire default")),
            "org_dirs" => {
                defaults.insert("dirs".into(), Value::Array(dirs_of(v).0));
            }
            "net_hub_address" => {
                top.insert("net_hub_address".into(), v.clone());
            }
            "auto_cheap_compact" if !v.is_null() => {
                let current = effective_settings(&Value::Null, &e.settings.defaults())["auto_cheap_compact"].clone();
                if let Some(acc) = crate::settings::cheap_compact(v, &current, true).map_err(ApiError::unprocessable)? {
                    defaults.insert("auto_cheap_compact".into(), acc);
                }
            }
            key if ORG_KEYS.contains(&key) && !v.is_null() => {
                defaults.insert(key.into(), checked(&e, None, key, v)?);
            }
            key if ORG_KEYS.contains(&key) => {
                defaults.insert(key.into(), v.clone());
            }
            key if INERT_KEYS.contains(&key) || key == "net_autoconnect" || key == "net_hubs" => {}
            other => return Err(ApiError::bad_request(format!("unknown setting {other}"))),
        }
    }
    top.insert("defaults".into(), Value::Object(defaults));
    // Who set each default and when (decision 103), beside the values and never among them: the next save
    // that would replace one is told. A stamp is the pair [via, at]: a list, which the merge below replaces
    // whole (it merges objects member by member, so members of an older stamp would stay).
    let stamp = json!([crate::caller::via(), crate::util::now_iso()]);
    let stamps: Map<String, Value> = b.keys().filter(|k| *k == "org_dirs" || ORG_KEYS.contains(&k.as_str())).map(|k| (k.clone(), stamp.clone())).collect();
    top.insert("defaults_changed".into(), Value::Object(stamps));
    let mut client = e.db.get().await?;
    match &expect {
        None => {
            e.settings.merge(&mut client, Value::Object(top)).await?;
        }
        // compared and written under one row lock
        Some(expect) => {
            let outcome = e.settings.merge_unless(&mut client, Value::Object(top), |doc| match defaults_differing(doc, expect) {
                Ok(changed) if changed.is_empty() => None,
                other => Some(other),
            }).await?;
            match outcome {
                Ok(_) => {}
                Err(Err(why)) => return Err(ApiError::bad_request(why)),
                Err(Ok(changed)) => return Err((&crate::domain::expect::refusal("defaults", changed)).into()),
            }
        }
    }
    drop(client);
    for o in e.orgs.all() {
        changes::notify(&e, &o, vec![Change::Org]);
    }
    Ok(Json(defaults_payload(&e)))
}

// ------------------------------------------------------------ org.md

const ORGMD_EDIT_MAX: usize = 200_000;
pub const ORGMD_PROMPT_MAX: usize = 16_000;

#[logged]
pub async fn get_orgmd(State(e): State<Arc<Engine>>, Path(slug): Path<String>) -> ApiResult<Json<Value>> {
    let o = org(&e, &slug)?;
    let path = e.cfg.workspace_dir(&o.slug).join("org.md");
    // 3.x orgmd_get: no file is an empty charter, but a file that exists and
    // cannot be read is an error — an empty editor would let a save erase it.
    // Undecodable bytes are replaced, as 3.x read with errors="replace".
    let content = match std::fs::read(&path) {
        Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(err) => return Err(ApiError::internal(format!("org.md could not be read: {err}"))),
    };
    let rev = crate::phone::orgmd_rev(content.as_bytes());
    let chars = content.chars().count();
    let truncated = chars > ORGMD_EDIT_MAX;
    let shown: String = if truncated { content.chars().take(ORGMD_EDIT_MAX).collect() } else { content };
    Ok(Json(json!({
        "path": path.to_string_lossy(), "content": shown, "chars": chars, "read_truncated": truncated,
        "edit_max": ORGMD_EDIT_MAX, "prompt_max": ORGMD_PROMPT_MAX, "rev": rev,
    })))
}

#[derive(Deserialize, Debug)]
pub struct OrgMdBody {
    content: String,
    /// the `rev` the editor loaded: a save over a newer org.md (Connect your
    /// phone added or removed its note meanwhile) is refused
    #[serde(default)]
    base_rev: Option<String>,
}

#[logged]
pub async fn put_orgmd(State(e): State<Arc<Engine>>, Path(slug): Path<String>, Json(b): Json<OrgMdBody>) -> ApiResult<Json<Value>> {
    let o = org(&e, &slug)?;
    let chars = b.content.chars().count();
    if chars > ORGMD_EDIT_MAX {
        return Err(ApiError::bad_request(format!("org.md is limited to {ORGMD_EDIT_MAX} characters")));
    }
    let dir = e.cfg.workspace_dir(&o.slug);
    std::fs::create_dir_all(&dir).map_err(|x| ApiError::internal(x.to_string()))?;
    let path = dir.join("org.md");
    // one org.md writer at a time (the phone's trust note shares this lock)
    let lock = crate::phone::orgmd_lock(&e, o.id);
    let _one = lock.lock().await;
    if let Some(base) = b.base_rev.as_deref() {
        let now = match std::fs::read(&path) {
            Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(err) => return Err(ApiError::internal(format!("org.md could not be read: {err}"))),
        };
        let stored_rev = crate::phone::orgmd_rev(now.as_bytes());
        if stored_rev != base {
            // Beside the sentence (decision 103): the text that is there now, and who saved it when a window
            // did. Connect your phone changes org.md with no such record, and the sentence is then the one this
            // refusal always had.
            let by = {
                let client = e.db.get().await?;
                crate::domain::expect::notes_saved_by(&**client, o.id, &stored_rev).await?
            };
            let named = by.as_ref().map(crate::domain::expect::name_of);
            let conflict = crate::domain::expect::refusal("orgmd", vec![crate::domain::expect::Changed { field: "org.md".into(), stored: json!(now), by }]);
            let mut refusal: ApiError = (&conflict).into();
            refusal.detail = match named {
                Some(name) => format!("{name} changed org.md since you opened it. Reload it and make your edit again."),
                None => "org.md changed since you opened it (Connect your phone added or removed its note). Reload it and make your edit again.".into(),
            };
            return Err(refusal);
        }
    }
    let rev = crate::phone::orgmd_rev(b.content.as_bytes());
    // Who saves it, recorded first: the next save that would replace this text is told (decision 103). An
    // event whose text was then not written names a revision no stored text has, so it names nobody.
    {
        let client = e.db.get().await?;
        client.execute("INSERT INTO ot.events (org_id, op, actor, detail, via) VALUES ($1, 'notes_saved', '@user', $2, $3)",
            &[&o.id, &json!({ "what": "org.md", "rev": rev, "chars": chars }), &crate::caller::via()]).await?;
    }
    crate::phone::replace_file(&path, b.content.as_bytes()).map_err(|x| ApiError::internal(x.to_string()))?;
    changes::notify(&e, &o, vec![Change::Events]);
    let mut warnings = Vec::new();
    if chars > ORGMD_PROMPT_MAX {
        warnings.push(format!("only the first {ORGMD_PROMPT_MAX} characters reach agents' instructions"));
    }
    // the system prompt changed: running CLIs restart before their next turn
    reconfigure_org(&e, o.id).await?;
    Ok(Json(json!({ "path": path.to_string_lossy(), "bytes": b.content.len(), "chars": chars, "rev": rev,
                    "prompt_max": ORGMD_PROMPT_MAX, "prompt_truncated": chars > ORGMD_PROMPT_MAX, "warnings": warnings })))
}

// ------------------------------------------------------------ instructions for all orgs

/// `GET /api/app-settings/instructions`: the whole block, the Connect your
/// phone note included, and the caps (`app_instructions.rs`).
#[logged]
pub async fn get_app_instructions(State(e): State<Arc<Engine>>) -> ApiResult<Json<Value>> {
    Ok(Json(crate::app_instructions::payload(&e.app_instructions.get())))
}

/// `PUT`: the whole block, stored as sent, the note too (an edited or
/// removed note is the user's own text). As for org.md, a save over a newer
/// block is refused, and every live agent restarts its CLI before its next turn.
#[logged]
pub async fn put_app_instructions(State(e): State<Arc<Engine>>, Json(b): Json<OrgMdBody>) -> ApiResult<Json<Value>> {
    use crate::app_instructions::{check, rev, Doc, PROMPT_MAX};
    check(&b.content).map_err(ApiError::bad_request)?;
    let (content, base) = (b.content.clone(), b.base_rev.clone());
    // who saves it and when (decision 103): the next save that would replace this text is told
    let saved = json!({ "rev": rev(&b.content), "via": crate::caller::via(), "at": crate::util::now_iso() });
    let (text, changed) = e
        .app_instructions
        .update_or(&e.db, move |doc| {
            if base.as_deref().is_some_and(|base| rev(&doc.text) != base) {
                // Beside the sentence: the text that is there now, and who saved it when the editor did.
                // Otherwise the sentence is the one this refusal always had.
                let by = doc.saved_by();
                let named = by.as_ref().map(crate::domain::expect::name_of);
                let conflict = crate::domain::expect::refusal("instructions", vec![crate::domain::expect::Changed {
                    field: "instructions".into(), stored: json!(doc.text), by }]);
                let mut refusal: ApiError = (&conflict).into();
                refusal.detail = match named {
                    Some(name) => format!("{name} changed the instructions for all orgs since you opened them. Reload them and make your edit again."),
                    None => "The instructions for all orgs changed since you opened them (Connect your phone added \
                             or removed its note). Reload them and make your edit again."
                        .to_string(),
                };
                return Err(refusal);
            }
            let next = Doc { text: content.clone(), saved: Some(saved), ..doc.clone() };
            let text = next.text.clone();
            Ok((next, text))
        })
        .await
        .map_err(|x| ApiError::internal(format!("the instructions for all orgs could not be saved: {x:#}")))??;
    if changed {
        // every agent's system prompt changed: running CLIs restart before their next turn
        reconfigure_all(&e).await?;
    }
    let delivered = text.trim().chars().count();
    let mut warnings = Vec::new();
    if delivered > PROMPT_MAX {
        warnings.push(format!("only the first {PROMPT_MAX} characters reach agents' instructions"));
    }
    Ok(Json(json!({ "chars": b.content.chars().count(), "rev": rev(&text), "prompt_max": PROMPT_MAX,
                    "prompt_chars": delivered, "prompt_truncated": delivered > PROMPT_MAX, "warnings": warnings })))
}

// ------------------------------------------------------------ live feed access tokens

#[nolog]
pub async fn live_feed_tokens(State(e): State<Arc<Engine>>) -> ApiResult<Json<Value>> {
    let tokens = e.live_feed.list_tokens(&e).await.map_err(|x| ApiError::internal(format!("{x:#}")))?;
    Ok(Json(json!({ "tokens": tokens })))
}

#[nolog]
pub async fn live_feed_agents(State(e): State<Arc<Engine>>, Query(q): Query<std::collections::HashMap<String, String>>) -> ApiResult<Json<Value>> {
    let org = q.get("org").cloned().unwrap_or_default();
    let agents = e.live_feed.live_agents(&e, &org).await.map_err(|x| ApiError::bad_request(format!("{x:#}")))?;
    Ok(Json(json!({ "agents": agents })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewFeedToken { label: String, org: String, agent: String }

/// The token appears in this response only. No orgtree tool can create or read one.
#[nolog]
pub async fn live_feed_token_create(State(e): State<Arc<Engine>>, Json(b): Json<NewFeedToken>) -> ApiResult<Json<Value>> {
    let (id, token) = e.live_feed.create_token(&e, &b.label, &b.org, &b.agent).await.map_err(|x| ApiError::bad_request(format!("{x:#}")))?;
    Ok(Json(json!({ "id": id, "token": token })))
}

#[nolog]
pub async fn live_feed_token_revoke(State(e): State<Arc<Engine>>, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    if !e.live_feed.revoke_token(&id) { return Err(ApiError::not_found("no such live feed token")); }
    Ok(Json(json!({ "revoked": id })))
}

// ------------------------------------------------------------ runtime settings

#[logged]
async fn runtime_payload(engine: &Engine) -> Value {
    let sw = crate::runtime::reminders::switches(engine);
    let stats = engine.sched.stats().await;
    let by_org: Map<String, Value> = stats
        .waiting_by_org
        .iter()
        .filter_map(|(id, n)| engine.orgs.by_id(*id).map(|o| (o.slug.clone(), json!(n))))
        .collect();
    json!({
        "enter_key_behavior": engine.settings.enter_key_behavior(),
        "wrap_object_mentions": engine.settings.wrap_object_mentions(),
        "quick_staff_behavior": engine.settings.quick_staff_behavior(),
        "quick_staff_request_accounts": false,
        "git_periodic_fetch_enabled": false,
        "warming_enabled": engine.settings.keep_warm(),
        "antigravity_claude_enabled": engine.settings.antigravity_claude_enabled(),
        "antigravity_transport": engine.settings.antigravity_transport(),
        "working_checkups_enabled": sw.checkups,
        "wait_for_mcp_tools_enabled": engine.settings.wait_for_mcp_tools(),
        "project_listener_wake_enabled": engine.settings.project_listener_wake(),
        "credit_bubble_hire_enabled": engine.settings.credit_bubble_hire(),
        "credit_bubble_alloc_enabled": engine.settings.credit_bubble_alloc(),
        "export_strip_secrets": engine.settings.export_strip_secrets(),
        "import_shrink_strategy": engine.settings.import_shrink_strategy().as_str(),
        "suggest_agent_feedback_enabled": engine.settings.suggest_agent_feedback(),
        "idle_docket_reminders_enabled": sw.idle,
        "blocked_docket_reminders_enabled": sw.blocked,
        "max_concurrent_turns": engine.settings.max_concurrent_turns(),
        "turn_timeout_s": engine.settings.turn_timeout_s(),
        "turn_idle_s": engine.settings.turn_idle_s(),
        "verbose_logging": crate::trace::verbose(),
        "verbose_logging_pinned": crate::trace::pinned().is_some(),
        "live_feed_enabled": engine.settings.live_feed_enabled(),
        "live_feed_port": engine.settings.live_feed_port(),
        "live_feed_status": engine.live_feed.status(),
        "turn_slots": { "limit": stats.limit, "held": stats.held, "waiting": stats.waiting, "waiting_by_org": by_org },
    })
}

#[logged]
pub async fn get_runtime(State(e): State<Arc<Engine>>) -> ApiResult<Json<Value>> {
    Ok(Json(runtime_payload(&e).await))
}

#[logged]
pub async fn put_runtime(State(e): State<Arc<Engine>>, Json(b): Json<Map<String, Value>>) -> ApiResult<Json<Value>> {
    let feedback_before = e.settings.suggest_agent_feedback();
    let transport_before = e.settings.antigravity_transport();
    let mut rt = Map::new();
    let mut verbose = None;
    let mut warming = None;
    for (k, v) in &b {
        match k.as_str() {
            "antigravity_claude_enabled" | "wrap_object_mentions" => {
                let on = v.as_bool().ok_or_else(|| ApiError::bad_request(format!("{k} is true or false")))?;
                rt.insert(k.clone(), json!(on));
            }
            "antigravity_transport" => {
                let mode = v.as_str().filter(|s| ["stream-json", "acp"].contains(s))
                    .ok_or_else(|| ApiError::bad_request("antigravity_transport is stream-json or acp"))?;
                rt.insert(k.clone(), json!(mode));
            }
            "enter_key_behavior" => {
                let mode = v.as_str().filter(|s| ["send", "newline"].contains(s))
                    .ok_or_else(|| ApiError::bad_request("enter_key_behavior is send or newline"))?;
                rt.insert(k.clone(), json!(mode));
            }
            "verbose_logging" => {
                let on = v.as_bool().ok_or_else(|| ApiError::bad_request("verbose_logging is true or false"))?;
                rt.insert(k.clone(), json!(on));
                verbose = Some(on);
            }
            "enabled" | "warming_enabled" => {
                let on = v.as_bool().unwrap_or(true);
                rt.insert("warming_enabled".into(), json!(on));
                warming = Some(on);
            }
            "wait_for_mcp_tools_enabled" => {
                rt.insert(k.clone(), json!(v.as_bool().unwrap_or(false)));
            }
            "project_listener_wake_enabled" | "suggest_agent_feedback_enabled" | "credit_bubble_hire_enabled"
            | "credit_bubble_alloc_enabled" => {
                let on = v.as_bool().ok_or_else(|| ApiError::bad_request(format!("{k} is true or false")))?;
                rt.insert(k.clone(), json!(on));
            }
            "live_feed_enabled" => {
                let on = v.as_bool().ok_or_else(|| ApiError::bad_request("live_feed_enabled is true or false"))?;
                rt.insert(k.clone(), json!(on));
            }
            "export_strip_secrets" => {
                let on = v.as_bool().ok_or_else(|| ApiError::bad_request("export_strip_secrets is true or false"))?;
                rt.insert(k.clone(), json!(on));
            }
            "import_shrink_strategy" => {
                let strategy = v.as_str().and_then(crate::portable::credits::Shrink::parse)
                    .ok_or_else(|| ApiError::bad_request(format!("import_shrink_strategy is {}", crate::portable::credits::SHRINKS)))?;
                rt.insert(k.clone(), json!(strategy.as_str()));
            }
            "live_feed_port" => {
                let n = v.as_u64().filter(|n| (1024..=65535).contains(n)).ok_or_else(|| ApiError::bad_request("live_feed_port is a number from 1024 to 65535"))?;
                rt.insert(k.clone(), json!(n));
            }
            "max_concurrent_turns" => {
                let n = v.as_u64().filter(|n| (1..=1024).contains(n)).ok_or_else(|| {
                    ApiError::bad_request("max_concurrent_turns is a number from 1 to 1024")
                })?;
                rt.insert(k.clone(), json!(n));
                e.sched.set_limit(n as usize);
            }
            "turn_timeout_s" | "turn_idle_s" => {
                let n = v.as_u64().ok_or_else(|| ApiError::bad_request(format!("{k} is a number of seconds (0 = off)")))?;
                rt.insert(k.clone(), json!(n));
            }
            "quick_staff_behavior" => {
                let s = v.as_str().unwrap_or("request");
                if !["request", "under_assignee", "top_level"].contains(&s) {
                    return Err(ApiError::bad_request("quick_staff_behavior is request, under_assignee or top_level"));
                }
                rt.insert(k.clone(), json!(s));
            }
            // stored under the 3.x keys, so an imported app-settings.json keeps the user's choice
            "working_checkups_enabled" | "idle_docket_reminders_enabled" | "blocked_docket_reminders_enabled" => {
                let on = v.as_bool().ok_or_else(|| ApiError::bad_request(format!("{k} is true or false")))?;
                let key = match k.as_str() {
                    "working_checkups_enabled" => crate::runtime::reminders::KEY_CHECKUPS,
                    "idle_docket_reminders_enabled" => crate::runtime::reminders::KEY_IDLE,
                    _ => crate::runtime::reminders::KEY_BLOCKED,
                };
                rt.insert(key.into(), json!(on));
            }
            // the settings of removed features are accepted and ignored
            "git_periodic_fetch_enabled" | "quick_staff_request_accounts" => {}
            other => return Err(ApiError::bad_request(format!("unknown runtime setting {other}"))),
        }
    }
    let mut client = e.db.get().await?;
    e.settings.merge(&mut client, json!({ "runtime": rt })).await?;
    drop(client);
    if b.contains_key("live_feed_enabled") || b.contains_key("live_feed_port") {
        e.live_feed.apply(&e).await;
    }
    if b.contains_key("antigravity_claude_enabled") {
        crate::providers::publish(&e);
        for org in e.orgs.all() {
            changes::notify(&e, &org, vec![Change::Tiers]);
        }
        if e.settings.antigravity_claude_enabled() {
            crate::accounts::wake_waiting(&e, crate::accounts::Waiting::Native("google".into())).await;
            if e.settings.keep_warm() { crate::runtime::warm_all(&e); }
        }
    }
    if b.contains_key("antigravity_transport") && e.settings.antigravity_transport() != transport_before {
        reconfigure_all(&e).await?;
    }
    if b.contains_key("suggest_agent_feedback_enabled") && e.settings.suggest_agent_feedback() != feedback_before {
        // The prompt changes for every org. Busy turns finish; the next turn
        // gets a freshly planned prefix through the ordinary reconfigure path.
        for org in e.orgs.all() {
            reconfigure_org(&e, org.id).await?;
        }
    }
    if b.contains_key("credit_bubble_hire_enabled") || b.contains_key("credit_bubble_alloc_enabled") {
        // the org tree carries the app-wide values, which the desk's grant limits read
        for org in e.orgs.all() {
            changes::notify(&e, &org, vec![Change::Org]);
        }
    }
    if b.contains_key("enter_key_behavior") {
        e.app.set_value("enter_key_behavior", json!(e.settings.enter_key_behavior()));
    }
    if b.contains_key("wrap_object_mentions") {
        e.app.set_value("wrap_object_mentions", json!(e.settings.wrap_object_mentions()));
    }
    if let Some(on) = verbose {
        crate::trace::apply_verbose(on);
    }
    match warming {
        Some(true) => crate::runtime::warm_all(&e),
        Some(false) => crate::runtime::cool_all(&e),
        None => {}
    }
    Ok(Json(runtime_payload(&e).await))
}

// ------------------------------------------------------------ providers

#[derive(Deserialize, Debug, Default)]
pub struct ProviderQuery {
    #[serde(default)]
    force: bool,
    force_provider: Option<String>,
}

#[logged]
pub async fn get_providers(State(e): State<Arc<Engine>>, Query(q): Query<ProviderQuery>) -> ApiResult<Json<Value>> {
    if q.force {
        let scope = crate::providers::status_refresh::Scope::from_provider(q.force_provider.as_deref())
            .ok_or_else(|| ApiError::bad_request("unknown force_provider"))?;
        crate::providers::refresh_status_forced(&e, scope).await;
    }
    Ok(Json(crate::providers::payload(&e)))
}

/// A model choice or the providers page opened: re-read the account's
/// `agy models` (debounced) and answer with the providers document.
#[logged]
pub async fn refresh_agy_models(State(e): State<Arc<Engine>>) -> ApiResult<Json<Value>> {
    crate::providers::refresh_agy_models(&e).await;
    Ok(Json(crate::providers::payload(&e)))
}

#[derive(Deserialize, Debug)]
pub struct Enabled {
    enabled: bool,
}

#[logged]
async fn provider_switch(e: Arc<Engine>, provider: String, key: &'static str, enabled: bool) -> ApiResult<Json<Value>> {
    let known = [
        crate::providers::catalog::CLAUDE,
        crate::providers::catalog::OPENAI,
        crate::providers::catalog::GOOGLE,
        crate::providers::catalog::OPENROUTER,
        crate::providers::catalog::LANGSERVER,
        crate::providers::catalog::MUSE,
    ];
    if !known.contains(&provider.as_str()) {
        return Err(ApiError::not_found(format!("no provider {provider}")));
    }
    let mut inner = Map::new();
    inner.insert(provider.clone(), json!(enabled));
    let mut outer = Map::new();
    outer.insert(key.to_string(), Value::Object(inner));
    let mut client = e.db.get().await?;
    e.settings.merge(&mut client, Value::Object(outer)).await?;
    drop(client);
    crate::providers::publish(&e);
    for o in e.orgs.all() {
        changes::notify(&e, &o, vec![Change::Tiers]);
    }
    if enabled {
        match key {
            "providers" => crate::accounts::wake_waiting(&e, crate::accounts::Waiting::Provider(provider.clone())).await,
            "subscription_inference" => crate::accounts::wake_waiting(&e, crate::accounts::Waiting::Native(provider.clone())).await,
            _ => {}
        }
    }
    Ok(Json(crate::providers::payload(&e)))
}

#[logged]
pub async fn provider_enabled(State(e): State<Arc<Engine>>, Path(p): Path<String>, Json(b): Json<Enabled>) -> ApiResult<Json<Value>> {
    provider_switch(e, p, "providers", b.enabled).await
}

#[logged]
pub async fn provider_apikey_fallback(State(e): State<Arc<Engine>>, Path(p): Path<String>, Json(b): Json<Enabled>) -> ApiResult<Json<Value>> {
    provider_switch(e, p, "apikey_fallback", b.enabled).await
}

#[logged]
pub async fn provider_subscription_inference(
    State(e): State<Arc<Engine>>,
    Path(p): Path<String>,
    Json(b): Json<Enabled>,
) -> ApiResult<Json<Value>> {
    provider_switch(e, p, "subscription_inference", b.enabled).await
}

#[nolog]
pub async fn mcp_servers(State(e): State<Arc<Engine>>) -> ApiResult<Json<Value>> {
    Ok(Json(crate::providers::mcp::for_agents(&e, false).public()))
}

#[nolog]
pub async fn mcp_servers_refresh(State(e): State<Arc<Engine>>) -> ApiResult<Json<Value>> {
    Ok(Json(crate::providers::mcp::for_agents(&e, true).public()))
}

/// Only metadata leaves discovery. Refresh never writes a profile or touches
/// an active CLI; the existing startup checks apply edits at their boundary.
#[nolog]
pub async fn global_instructions_refresh() -> ApiResult<Json<Value>> {
    match tokio::task::spawn_blocking(crate::runtime::global_instructions::refresh).await {
        Ok(Ok(summary)) => Ok(Json(summary)),
        Ok(Err(count)) => Err(ApiError::internal(format!("Global instructions could not be fully refreshed: {count} source(s) could not be read."))),
        Err(_) => Err(ApiError::internal("Global instructions could not be refreshed.")),
    }
}

#[logged]
pub async fn skills(State(e): State<Arc<Engine>>) -> ApiResult<Json<Value>> {
    Ok(Json(e.providers.skills_registry().public()))
}

#[logged]
pub async fn skills_refresh(State(e): State<Arc<Engine>>) -> ApiResult<Json<Value>> {
    let registry = e.providers.refresh_skills_registry();
    crate::providers::skills::retention::schedule(&e);
    Ok(Json(registry.public()))
}

// ------------------------------------------------------------ charters

const BUNDLED: &[(&str, &str)] = &[
    ("business.md", include_str!("../../../../docs/charters/business.md")),
    ("coordinator.md", include_str!("../../../../docs/charters/coordinator.md")),
    ("curator.md", include_str!("../../../../docs/charters/curator.md")),
    ("developer.md", include_str!("../../../../docs/charters/developer.md")),
    ("implementer.md", include_str!("../../../../docs/charters/implementer.md")),
    ("integrator.md", include_str!("../../../../docs/charters/integrator.md")),
    ("liaison.md", include_str!("../../../../docs/charters/liaison.md")),
    ("redteam.md", include_str!("../../../../docs/charters/redteam.md")),
];
/// SHA-256 of the EXACT bytes (`raw_digest`, nothing normalised) of every text a bundled charter shipped with
/// BEFORE its current one, as an LF build and as a CRLF build wrote it (both listed). A copy in
/// ~/.orgtree/charters that still matches one was never edited and is refreshed to the current text; anything
/// else is the user's (coordinator 2026-11-26 m885921c766c9, the templates' SHIPPED_EARLIER rule). When a
/// bundled charter changes, add both forms of its previous digest here (the pin test names it).
const CHARTERS_SHIPPED_EARLIER: &[(&str, &[&str])] = &[
    // d5756dc, 3b46382, dc34e7f (LF, then CRLF): before the 10-second delegation rule (USER 2026-11-26 m22d773a3eeb2)
    ("coordinator.md", &[
        "a67ec6beaec84ecda243f5270d720a970660b04e620d0dac92f37207ba2a4324",
        "7b5304e7166f12a06347c19412d3b72d4d840c68a92c90f39a3ccdb1bac9fa5d",
        "22260b24e9c0a06cef01954b3178645a85eff8d5b9294cba5ef12faa391fdf97",
        "9e760e28cd09b12d6690bfa55902a9b043b69b12dda3348c09e96f82bfd90e62",
        "52a7eb9f898f6cf714b0a6b057e999dc38e18fff596a8f177930e8cee15a6b79",
        "22ede903101461980ccdc6a70d03b0fcbcd027e7ebcfc735543e9f2bceee2ce8",
    ]),
];

/// SHA-256 of exactly these bytes.
#[nolog]
fn raw_digest(bytes: &[u8]) -> String {
    use sha2::Digest;
    hex::encode(sha2::Sha256::digest(bytes))
}
const PRESET_MAX: usize = 100_000;
const CHARTER_LONG: usize = 12_000;

fn user_charter_dir() -> PathBuf {
    crate::rig::home_dir().unwrap_or_else(|| PathBuf::from(".")).join(".orgtree").join("charters")
}

/// Refresh every unedited bundled charter in ~/.orgtree/charters to its current text: at engine start, at
/// every listing and at populate, as templates are. A missing or edited file is left as it is.
#[logged]
pub(crate) fn refresh_charters() -> Vec<String> {
    refresh_unedited_in(&user_charter_dir(), BUNDLED, CHARTERS_SHIPPED_EARLIER)
}

#[nolog] // Takes the bundled charter texts.
fn refresh_unedited_in(dir: &FsPath, bundled: &[(&str, &str)], earlier: &[(&str, &[&str])]) -> Vec<String> {
    let mut refreshed = Vec::new();
    for (f, body) in bundled {
        let p = dir.join(f);
        // the listing's guarded, bounded reader: a missing, special, oversized or unreadable file is skipped
        let Some(have) = charter_scan::read(&p) else { continue };
        let digest = raw_digest(have.as_bytes());
        if !earlier.iter().any(|(e, ds)| e == f && ds.contains(&digest.as_str())) {
            continue;
        }
        match replace_if_unchanged(&p, body, &digest) {
            Ok(true) => {
                tracing::info!(charter = %f, "an unedited bundled charter was refreshed to the current text");
                refreshed.push(f.to_string());
            }
            Ok(false) => {}
            Err(e) => tracing::warn!(charter = %f, error = %e, "an unedited bundled charter could not be refreshed"),
        }
    }
    refreshed
}

/// Replace `path` with `body` only while it still holds the bytes whose digest is `judged`. The text is written
/// to a new temporary file beside it first and renamed over it, so the old copy is never truncated in place and
/// a failed write leaves it whole. A file edited or deleted since the check is kept (or stays absent); the window
/// that remains is the instant between the re-read and the rename. `Ok(false)` when nothing was replaced.
#[nolog] // Takes a charter text.
fn replace_if_unchanged(path: &FsPath, body: &str, judged: &str) -> Result<bool, String> {
    use std::io::Write;
    let name = path.file_name().and_then(|n| n.to_str()).ok_or("no file name")?;
    let tmp = path.with_file_name(format!(".{name}.refresh-{}.tmp", std::process::id()));
    let written = std::fs::OpenOptions::new().write(true).create_new(true).open(&tmp)
        .and_then(|mut t| { t.write_all(body.as_bytes())?; t.sync_all() });
    if let Err(e) = written {
        let _ = std::fs::remove_file(&tmp);
        return Err(e.to_string());
    }
    let unchanged = charter_scan::read(path).is_some_and(|now| raw_digest(now.as_bytes()) == judged);
    if !unchanged {
        let _ = std::fs::remove_file(&tmp);
        return Ok(false);
    }
    std::fs::rename(&tmp, path).map(|()| true).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        e.to_string()
    })
}

/// Populate: refresh the unedited copies, then write every bundled charter the folder lacks.
#[nolog] // Takes the bundled charter texts.
fn populate_into(dir: &FsPath, bundled: &[(&str, &str)], earlier: &[(&str, &[&str])])
    -> Result<(Vec<String>, Vec<String>), String> {
    std::fs::create_dir_all(dir).map_err(|x| x.to_string())?;
    refresh_unedited_in(dir, bundled, earlier);
    let mut created = Vec::new();
    let mut existing = Vec::new();
    for (f, c) in bundled {
        let p = dir.join(f);
        if p.exists() {
            existing.push(f.to_string());
            continue;
        }
        // create_new: a file that appeared since the check is the user's and is not overwritten
        let seeded = std::fs::OpenOptions::new().write(true).create_new(true).open(&p)
            .and_then(|mut n| std::io::Write::write_all(&mut n, c.as_bytes()));
        match seeded {
            Ok(()) => created.push(f.to_string()),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => existing.push(f.to_string()),
            Err(_) => {}
        }
    }
    Ok((created, existing))
}

/// A charter preset's text by name: the user's copy first, then the bundled one.
#[nolog] // Returns private charter text.
pub(crate) fn preset_content(name: &str) -> Option<String> {
    if !charter_name_ok(name) {
        return None;
    }
    let file = format!("{name}.md");
    let user = user_charter_dir().join(&file);
    if let Some(c) = charter_scan::read(&user) {
        return Some(c);
    }
    BUNDLED.iter().find(|(f, _)| *f == file).map(|(_, c)| c.to_string())
}

fn title_of(file: &str) -> String {
    file.rsplit_once('.').filter(|(_, ext)| ext.eq_ignore_ascii_case("md"))
        .map_or(file, |(stem, _)| stem).replace(['-', '_'], " ")
}

#[logged]
fn template_dirs(engine: &Engine) -> Vec<String> {
    engine
        .settings
        .get()
        .get("charter_template_dirs")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
        .unwrap_or_default()
}

#[logged]
pub async fn charters(State(e): State<Arc<Engine>>) -> ApiResult<Json<Value>> {
    refresh_charters();
    let mut out = Vec::new();
    let user = user_charter_dir();
    let (user_state, user_files) = charter_scan::scan(&user, true);
    let shadowed: Vec<String> = user_files.iter().map(|r| r.file.clone()).collect();
    let entry = |file: &str, path: &FsPath, text: &charter_scan::Text, source: &str, dir: Option<&FsPath>| {
        let mut v = json!({ "name": title_of(file), "file": file, "path": path.to_string_lossy(), "content": text.shown,
                            "chars": text.chars, "truncated": text.chars > PRESET_MAX, "source": source });
        if let Some(d) = dir {
            v["dir"] = json!(d.to_string_lossy());
        }
        v
    };
    for r in &user_files {
        out.push(entry(&r.file, &r.path, r.text.as_ref().unwrap(), "user", None));
    }
    for (f, c) in BUNDLED {
        if !shadowed.iter().any(|s| s == f) {
            let text = charter_scan::Text { shown: c.chars().take(PRESET_MAX).collect(), chars: c.chars().count() };
            out.push(entry(f, &PathBuf::from(format!("bundled/{f}")), &text, "bundled", None));
        }
    }
    let mut states = Vec::new();
    for d in template_dirs(&e) {
        let dir = PathBuf::from(&d);
        let (state, files) = charter_scan::scan(&dir, true);
        states.push(state);
        for r in files {
            out.push(entry(&r.file, &r.path, r.text.as_ref().unwrap(), "external", Some(&dir)));
        }
    }
    let mut payload = json!({ "charters": out, "preset_max": PRESET_MAX, "user_dir": user.to_string_lossy(),
                              "charter_long": CHARTER_LONG, "user_dir_state": user_state });
    if !states.is_empty() {
        payload["template_dirs"] = Value::Array(states);
    }
    Ok(Json(payload))
}

#[logged]
pub async fn charters_populate() -> ApiResult<Json<Value>> {
    let dir = user_charter_dir();
    let (created, existing) = populate_into(&dir, BUNDLED, CHARTERS_SHIPPED_EARLIER).map_err(ApiError::internal)?;
    Ok(Json(json!({ "dir": dir.to_string_lossy(), "created": created, "existing": existing })))
}

/// 3.x `CHARTER_NAME`: `[A-Za-z0-9](?:[A-Za-z0-9 _-]{0,118}[A-Za-z0-9])?`.
#[logged]
fn charter_name_ok(name: &str) -> bool {
    let b = name.as_bytes();
    !b.is_empty()
        && b.len() <= 120
        && b[0].is_ascii_alphanumeric()
        && b[b.len() - 1].is_ascii_alphanumeric()
        && b.iter().all(|c| c.is_ascii_alphanumeric() || matches!(c, b' ' | b'_' | b'-'))
}

/// 3.x `desktop_import._plain`: refuse when the path or any existing ancestor
/// is a link or reparse point (a junction planted at the charters folder
/// would receive every write).
#[logged]
pub(crate) fn plain_path(path: &FsPath) -> Result<(), String> {
    for part in path.ancestors().collect::<Vec<_>>().into_iter().rev() {
        let Ok(md) = std::fs::symlink_metadata(part) else { continue };
        #[cfg(windows)]
        let reparse = std::os::windows::fs::MetadataExt::file_attributes(&md) & 0x400 != 0;
        #[cfg(not(windows))]
        let reparse = false;
        if md.file_type().is_symlink() || reparse {
            return Err(format!("Links and reparse points are not imported: {}", part.display()));
        }
    }
    Ok(())
}

#[derive(Deserialize, Debug)]
pub struct CharterDoc {
    content: String,
}

/// `PUT /api/charters/{name}` (3.x `charters_save`): save one charter
/// document as `~/.orgtree/charters/<name>.md`; the next `/api/charters`
/// read serves it. Bundled presets and per-agent charters are untouched.
#[logged]
pub async fn charters_save(Path(name): Path<String>, Json(body): Json<CharterDoc>) -> ApiResult<Json<Value>> {
    if !charter_name_ok(&name) {
        return Err(ApiError::unprocessable("charter names are plain words, digits, spaces, - and _"));
    }
    if body.content.chars().count() > PRESET_MAX {
        return Err(ApiError::unprocessable(format!("charter documents are bounded at {PRESET_MAX} characters")));
    }
    let dir = user_charter_dir();
    plain_path(&dir).map_err(ApiError::conflict)?;
    std::fs::create_dir_all(&dir).map_err(|x| ApiError::internal(format!("Could not create charter directory: {x}")))?;
    let target = dir.join(format!("{name}.md"));
    // writing FOLLOWS a link and truncates its target: refuse the link itself
    plain_path(&target).map_err(ApiError::conflict)?;
    std::fs::write(&target, body.content.as_bytes())
        .map_err(|x| ApiError::unavailable(format!("Could not save the charter document: {x}")))?;
    let abs = std::path::absolute(&target).unwrap_or(target);
    Ok(Json(json!({ "saved": format!("{name}.md"), "path": abs.to_string_lossy() })))
}

#[logged]
pub async fn charters_open() -> ApiResult<Json<Value>> {
    let dir = user_charter_dir();
    let _ = std::fs::create_dir_all(&dir);
    let opener = if cfg!(windows) { "explorer.exe" } else if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
    let ok = std::process::Command::new(opener).arg(&dir).spawn().is_ok();
    Ok(Json(json!({ "ok": ok, "path": dir.to_string_lossy() })))
}

#[logged]
fn template_dirs_payload(engine: &Engine) -> Value {
    let dirs = template_dirs(engine);
    let mut states = Vec::new();
    let mut seen: std::collections::HashMap<String, Vec<Value>> = std::collections::HashMap::new();
    for d in &dirs {
        let (mut state, files) = charter_scan::scan(FsPath::new(d), false);
        state["templates"] = json!(files.iter().map(|r| json!({ "name": title_of(&r.file), "file": r.file, "path": r.path.to_string_lossy() })).collect::<Vec<_>>());
        states.push(state);
        for r in files {
            seen.entry(title_of(&r.file)).or_default().push(json!({ "source": "external", "path": r.path.to_string_lossy() }));
        }
    }
    let duplicates: Vec<Value> = seen
        .into_iter()
        .filter(|(_, l)| l.len() > 1)
        .map(|(name, locations)| json!({ "name": name, "locations": locations }))
        .collect();
    json!({ "dirs": dirs, "max_dirs": 16, "directories": states, "duplicates": duplicates })
}

#[logged]
pub async fn get_template_dirs(State(e): State<Arc<Engine>>) -> ApiResult<Json<Value>> {
    Ok(Json(template_dirs_payload(&e)))
}

#[derive(Deserialize, Debug)]
pub struct TemplateDirs {
    dirs: Vec<String>,
}

#[logged]
pub async fn put_template_dirs(State(e): State<Arc<Engine>>, Json(b): Json<TemplateDirs>) -> ApiResult<Json<Value>> {
    let dirs: Vec<String> = b.dirs.into_iter().map(|d| d.trim().to_string()).filter(|d| !d.is_empty()).take(16).collect();
    let mut client = e.db.get().await?;
    e.settings.merge(&mut client, json!({ "charter_template_dirs": null })).await?;
    e.settings.merge(&mut client, json!({ "charter_template_dirs": dirs })).await?;
    drop(client);
    Ok(Json(template_dirs_payload(&e)))
}

// ------------------------------------------------------------ folders

#[derive(Deserialize, Debug)]
pub struct FsQuery {
    #[serde(default)]
    path: String,
}

/// The folder picker: subfolders of `path`, or the drives and home.
#[logged]
pub async fn fs(Query(q): Query<FsQuery>) -> ApiResult<Json<Value>> {
    let home = crate::rig::home_dir().map(|h| h.to_string_lossy().to_string());
    if q.path.trim().is_empty() {
        let mut roots = Vec::new();
        for letter in b'A'..=b'Z' {
            let root = format!("{}:\\", letter as char);
            if FsPath::new(&root).exists() {
                roots.push(json!({ "name": root.clone(), "path": root }));
            }
        }
        return Ok(Json(json!({ "path": "", "parent": null, "dirs": roots, "home": home })));
    }
    let path = PathBuf::from(q.path.trim());
    let rd = std::fs::read_dir(&path).map_err(|x| ApiError::not_found(format!("{}: {x}", path.display())))?;
    let mut dirs: Vec<Value> = rd
        .flatten()
        .filter(|ent| ent.file_type().map(|t| t.is_dir()).unwrap_or(false))
        .filter(|ent| !ent.file_name().to_string_lossy().starts_with('.') && !ent.file_name().to_string_lossy().starts_with('$'))
        .map(|ent| json!({ "name": ent.file_name().to_string_lossy(), "path": ent.path().to_string_lossy() }))
        .collect();
    dirs.sort_by(|a, b| a["name"].as_str().unwrap_or("").to_lowercase().cmp(&b["name"].as_str().unwrap_or("").to_lowercase()));
    let parent = path.parent().map(|p| p.to_string_lossy().to_string()).filter(|p| !p.is_empty());
    Ok(Json(json!({ "path": path.to_string_lossy(), "parent": parent, "dirs": dirs, "home": home })))
}

/// The org's hub list after a settings save (`None`: the save leaves it
/// alone). `sent` is a `net_hubs` list, `stored` the org's list now.
/// 3.x: auto-connect on adds this computer's hub to the list (first), off
/// takes it out.
#[nolog]
fn saved_hubs(sent: Option<&Value>, stored: Option<&Value>, autoconnect: Option<bool>,
    local: impl FnOnce() -> Value) -> (Option<Vec<Value>>, Option<&'static str>) {
    let mut hubs: Option<Vec<Value>> = sent.filter(|v| v.is_array()).map(|h| {
        let mut h = h.clone();
        crate::net::assign_hub_ids(&mut h);
        h.as_array().cloned().unwrap_or_default()
    });
    let local_id = json!(crate::net::LOCAL_HUB_ID);
    let Some(a) = autoconnect else {
        // the Connections panel sends the other hubs only: this computer's
        // hub keeps its place, and only the checkbox adds or removes it
        // (USER 2026-11-27 18:07:59Z medd95d6eea12)
        if let (Some(list), Some(kept)) = (hubs.as_mut(), stored.and_then(Value::as_array).and_then(|s| s.iter().find(|h| h["id"] == local_id))) {
            if !list.iter().any(|h| h["id"] == local_id) {
                list.insert(0, kept.clone());
            }
        }
        return (hubs, None);
    };
    let mut list = hubs.take().or_else(|| stored.and_then(Value::as_array).cloned()).unwrap_or_default();
    let has_local = list.iter().any(|h| h["id"] == local_id);
    let mut warning = None;
    if a && !has_local {
        list.insert(0, local());
    } else if !a && has_local {
        list.retain(|h| h["id"] != local_id);
        warning = Some("local hub entry removed — the org no longer auto-connects");
    }
    (Some(list), warning)
}

#[cfg(test)]
mod saved_hubs_tests {
    use super::*;

    fn local() -> Value { json!({ "id": "local", "address": "http://127.0.0.1:7370", "enabled": true }) }
    fn ids(h: &[Value]) -> Vec<&str> { h.iter().map(|h| h["id"].as_str().unwrap()).collect() }

    /// USER 2026-11-27 18:07:59Z medd95d6eea12: "does adding an external
    /// mailhub connection for an org disable its "connect to this computer's
    /// mail hub" checkbox? it shouldnt do that". The Connections panel saves
    /// the external hubs only; this computer's hub stays where it was.
    #[test]
    fn adding_removing_or_toggling_an_external_hub_keeps_this_computers_hub() {
        let stored = json!([local(), { "id": "ab12", "address": "http://far:7378", "enabled": true }]);
        // add
        let (h, w) = saved_hubs(Some(&json!([{ "id": "ab12", "address": "http://far:7378", "enabled": true },
            { "address": "http://new:7378", "enabled": true }])), Some(&stored), None, local);
        let h = h.unwrap();
        assert_eq!(h.len(), 3, "{h:?}");
        assert_eq!(ids(&h)[..2], ["local", "ab12"], "this computer's hub kept first: {h:?}");
        assert_eq!(h[0], local(), "kept as stored");
        assert!(w.is_none());
        // remove the external one
        let (h, _) = saved_hubs(Some(&json!([])), Some(&stored), None, local);
        assert_eq!(ids(&h.unwrap()), ["local"]);
        // switch it off
        let (h, _) = saved_hubs(Some(&json!([{ "id": "ab12", "address": "http://far:7378", "enabled": false }])), Some(&stored), None, local);
        let h = h.unwrap();
        assert_eq!(ids(&h), ["local", "ab12"]);
        assert_eq!(h[1]["enabled"], json!(false));
    }

    #[test]
    fn an_org_without_this_computers_hub_does_not_gain_it_from_an_external_edit() {
        let stored = json!([{ "id": "ab12", "address": "http://far:7378", "enabled": true }]);
        let (h, _) = saved_hubs(Some(&json!([{ "address": "http://new:7378", "enabled": true }])), Some(&stored), None, local);
        let h = h.unwrap();
        assert_eq!(h.len(), 1, "{h:?}");
        assert_eq!(h[0]["address"], json!("http://new:7378"));
    }

    #[test]
    fn the_checkbox_alone_adds_or_removes_this_computers_hub() {
        let far = json!({ "id": "ab12", "address": "http://far:7378", "enabled": true });
        let (h, w) = saved_hubs(None, Some(&json!([far.clone()])), Some(true), local);
        assert_eq!(ids(&h.unwrap()), ["local", "ab12"]);
        assert!(w.is_none());
        let (h, w) = saved_hubs(None, Some(&json!([local(), far.clone()])), Some(false), local);
        assert_eq!(ids(&h.unwrap()), ["ab12"]);
        assert!(w.is_some());
        let (h, _) = saved_hubs(None, Some(&json!([local(), far])), None, local);
        assert!(h.is_none(), "a save without either key leaves the list alone");
    }
}

#[cfg(test)]
mod expect_tests {
    use super::*;

    fn fields(v: Value) -> Map<String, Value> {
        v.as_object().unwrap().clone()
    }

    /// Decision 103: what a save says it was based on is compared with the
    /// setting as the form is shown it.
    #[test]
    fn an_organization_setting_is_compared_as_the_window_is_shown_it() {
        let effective = json!({ "dirs": [{ "path": "S:/a", "mode": "rw" }], "compact_at": 80, "default_effort": "high", "auto_resume": true });
        assert_eq!(org_setting_shown(&effective, "Far Lab", "org_name"), Some(json!("Far Lab")));
        assert_eq!(org_setting_shown(&effective, "Far Lab", "org_dirs"), Some(json!([{ "path": "S:/a", "mode": "rw" }])));
        assert_eq!(org_setting_shown(&effective, "Far Lab", "compact_at"), Some(json!(0.8)), "the threshold is shown as a fraction");
        assert_eq!(org_setting_shown(&effective, "Far Lab", "default_effort"), Some(json!("high")));
        assert_eq!(org_setting_shown(&effective, "Far Lab", "default_account"), Some(Value::Null), "a setting nobody set");
        assert_eq!(org_setting_shown(&effective, "Far Lab", "colour"), None);
        // the form saves the threshold as a percentage: its base may be either
        let mut expect = fields(json!({ "compact_at": 80, "default_effort": "high" }));
        percent_as_fraction(&mut expect);
        assert_eq!(Value::Object(expect.clone()), json!({ "compact_at": 0.8, "default_effort": "high" }));
        let changed = crate::domain::expect::differing(&expect, |field| org_setting_shown(&effective, "Far Lab", field)).unwrap();
        assert!(changed.is_empty(), "{changed:?}");
    }

    #[test]
    fn an_app_wide_default_names_who_set_it_last() {
        let sam = json!({ "id": "c-1", "name": "Sam" });
        let doc = json!({ "defaults": { "default_effort": "high", "compact_at": 80 },
            "defaults_changed": { "default_effort": [sam, "2026-11-13T14:02:00.000Z"], "compact_at": [null, "2026-11-13T14:03:00.000Z"] } });
        assert!(defaults_differing(&doc, &fields(json!({ "default_effort": "high", "compact_at": 0.8 }))).unwrap().is_empty());
        let changed = defaults_differing(&doc, &fields(json!({ "default_effort": "medium", "compact_at": 0.7, "default_visibility": "none-such" }))).unwrap();
        let of = |name: &str| changed.iter().find(|c| c.field == name).unwrap_or_else(|| panic!("{name} differs: {changed:?}"));
        assert_eq!(changed.len(), 3, "{changed:?}");
        assert_eq!(of("default_effort").stored, json!("high"));
        assert_eq!(of("default_effort").by.as_ref().unwrap().via, Some(sam.clone()));
        assert_eq!(of("compact_at").stored, json!(0.8));
        let unnamed = of("compact_at").by.as_ref().unwrap();
        assert_eq!((unnamed.actor.as_str(), &unnamed.via), ("@user", &None), "set through no named computer");
        assert!(of("default_visibility").by.is_none(), "nobody set it: it is the built-in default");
        assert!(defaults_differing(&doc, &fields(json!({ "colour": "blue" }))).unwrap_err().contains("colour"));
    }
}

/// `GET /api/orgs/{slug}/accounts-allowed`: every account lane this org could
/// be given (the default sign-ins, registered logins, OpenRouter, language
/// servers) and whether it may use it (Org settings › Accounts).
#[logged]
pub async fn accounts_allowed(State(e): State<Arc<Engine>>, Path(slug): Path<String>) -> ApiResult<Json<Value>> {
    let o = org(&e, &slug)?;
    Ok(Json(json!({ "org": o.slug, "accounts": crate::org_accounts::lanes(&e, &o.slug) })))
}

/// UNEDITED BUNDLED CHARTERS FOLLOW THE APP (coordinator 2026-11-26 m885921c766c9, after USER 2026-11-26
/// m22d773a3eeb2 changed the shipped coordinator charter): a copy in ~/.orgtree/charters that is still
/// byte-identical to an earlier shipped text (its LF or its CRLF build, both listed) is refreshed; an edited one is never touched,
/// as the templates' SHIPPED_EARLIER does.
#[cfg(test)]
mod charter_refresh_tests {
    use super::*;

    fn scratch(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("orgtree-charters-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn an_unedited_copy_is_refreshed_an_edited_one_kept_and_a_missing_one_seeded_as_before() {
        let d = scratch("refresh");
        let bundled: &[(&str, &str)] = &[("a.md", "new A\n"), ("b.md", "new B\n"), ("c.md", "new C\n")];
        // the exact shipped bytes, both line endings listed explicitly (a Windows build ships CRLF)
        let (old_a, old_a_crlf, old_b) = (raw_digest(b"old A\nline\n"), raw_digest(b"old A\r\nline\r\n"), raw_digest(b"old B\n"));
        let earlier: &[(&str, &[&str])] = &[("a.md", &[old_a.as_str(), old_a_crlf.as_str()]), ("b.md", &[old_b.as_str()])];
        std::fs::write(d.join("a.md"), "old A\r\nline\r\n").unwrap();
        std::fs::write(d.join("b.md"), "old B, then the user's edit\n").unwrap();
        let (created, existing) = populate_into(&d, bundled, earlier).unwrap();
        assert_eq!(std::fs::read_to_string(d.join("a.md")).unwrap(), "new A\n", "unedited: refreshed");
        assert_eq!(std::fs::read_to_string(d.join("b.md")).unwrap(), "old B, then the user's edit\n", "edited: kept");
        assert_eq!(std::fs::read_to_string(d.join("c.md")).unwrap(), "new C\n", "missing: seeded, as populate always did");
        assert_eq!(created, ["c.md"]);
        assert_eq!(existing, ["a.md", "b.md"]);
        // the refresh alone (engine start, listing) touches only existing unedited copies
        std::fs::remove_file(d.join("c.md")).unwrap();
        std::fs::write(d.join("a.md"), "old A\nline\n").unwrap();
        assert_eq!(refresh_unedited_in(&d, bundled, earlier), ["a.md"]);
        assert!(!d.join("c.md").exists(), "a deleted charter is not brought back by the refresh");
        assert_eq!(refresh_unedited_in(&d, bundled, earlier), Vec::<String>::new(), "the current text is left alone");
        // a digest belongs to its own file name
        std::fs::write(d.join("b.md"), "old A\nline\n").unwrap();
        assert_eq!(refresh_unedited_in(&d, bundled, earlier), Vec::<String>::new());
        // build-sol review 2: only the listed bytes; a lone carriage return is an edit, not a line ending
        std::fs::write(d.join("a.md"), "old A\nli\rne\n").unwrap();
        assert_eq!(refresh_unedited_in(&d, bundled, earlier), Vec::<String>::new(), "a lone CR is the user's");
        // build-sol review 3: the guarded, bounded reader; an oversized file is never read, so never refreshed
        let big = "x".repeat(1_000_001);
        let big_digest = raw_digest(big.as_bytes());
        std::fs::write(d.join("a.md"), &big).unwrap();
        assert_eq!(refresh_unedited_in(&d, bundled, &[("a.md", &[big_digest.as_str()])]), Vec::<String>::new());
        assert_eq!(std::fs::read(d.join("a.md")).unwrap().len(), 1_000_001, "left as it is");
        assert_eq!(leftovers(&d), Vec::<String>::new(), "no temporary file is left behind");
        let _ = std::fs::remove_dir_all(&d);
    }

    fn leftovers(d: &FsPath) -> Vec<String> {
        std::fs::read_dir(d).unwrap().filter_map(|e| e.ok()?.file_name().into_string().ok())
            .filter(|n| !n.ends_with(".md")).collect()
    }

    /// build-sol review 1: the replacement never truncates the file in place. The text goes to a temporary file
    /// beside it and is renamed over it only while the file still holds the bytes that were judged unedited; an
    /// edit or a deletion made since keeps the user's file (or its absence), and nothing is left behind.
    #[test]
    fn a_replacement_keeps_an_edit_or_deletion_made_after_the_check() {
        let d = scratch("race");
        let p = d.join("a.md");
        let old = raw_digest(b"old A\n");
        std::fs::write(&p, "the user's edit, saved after the check\n").unwrap();
        assert_eq!(replace_if_unchanged(&p, "new A\n", &old), Ok(false));
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "the user's edit, saved after the check\n");
        std::fs::remove_file(&p).unwrap();
        assert_eq!(replace_if_unchanged(&p, "new A\n", &old), Ok(false));
        assert!(!p.exists(), "a deletion made since stays deleted");
        std::fs::write(&p, "old A\n").unwrap();
        assert_eq!(replace_if_unchanged(&p, "new A\n", &old), Ok(true), "POSITIVE CONTROL: unchanged, replaced");
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "new A\n");
        assert_eq!(leftovers(&d), Vec::<String>::new());
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Whoever changes a bundled charter must list its previous digest in CHARTERS_SHIPPED_EARLIER, or the
    /// installs seeded with it keep it forever. This pins the current texts so the change cannot be missed.
    #[test]
    fn every_bundled_charter_has_its_current_digest_pinned_and_its_earlier_ones_listed() {
        const CURRENT: &[(&str, &str)] = &[
            ("business.md", "0196f8883002c25a7ed9b3340021b65c16dffd90da5a89b2fadeafb3fedfdfcf"),
            ("coordinator.md", "c94ed90efbd2653f2d562fc5d52883d944c0328217f119b3da2a420d4a88f3bd"),
            ("curator.md", "9b1683f64bdcd1ea342d2cda1b5f9fb98f9eaf9272c257fee5b90d20dcf14b06"),
            ("developer.md", "589e59fbf59e1b34141b14cf2b7e11e30be31facbe0ab084a0932e96304dbd32"),
            ("implementer.md", "4d9528ada851cb38050f2de1aea840bd20a05959e177c78eeb846ba0f90331b9"),
            ("integrator.md", "01ea3e5778b17d6fd7f8a3cc188a59ce4a60192d5b2f8aef9db51cf62dacf484"),
            ("liaison.md", "940c35e7b5a4c3900a4faa0be24034f1272bf79735a12d8836221fd44898ea93"),
            ("redteam.md", "2e86879b78fe92282ead3c19c8a16e1cf3d2d47030b03d140eb06ac56ba17015"),
        ];
        assert_eq!(CURRENT.len(), BUNDLED.len());
        for ((f, body), (pinned_file, pinned)) in BUNDLED.iter().zip(CURRENT) {
            assert_eq!(f, pinned_file);
            assert_eq!(raw_digest(body.replace("\r\n", "\n").as_bytes()), *pinned,
                "{f} changed: add its PREVIOUS digest ({pinned}) to CHARTERS_SHIPPED_EARLIER in settings.rs, then pin the new one here");
        }
        // every coordinator.md Orgtree shipped before the 10-second rule (d5756dc, 3b46382, dc34e7f), as the exact
        // bytes of an LF and of a CRLF build (.gitattributes eol=crlf)
        let coordinator = CHARTERS_SHIPPED_EARLIER.iter().find(|(f, _)| *f == "coordinator.md").unwrap().1;
        for d in ["a67ec6beaec84ecda243f5270d720a970660b04e620d0dac92f37207ba2a4324",
            "7b5304e7166f12a06347c19412d3b72d4d840c68a92c90f39a3ccdb1bac9fa5d",
            "22260b24e9c0a06cef01954b3178645a85eff8d5b9294cba5ef12faa391fdf97",
            "9e760e28cd09b12d6690bfa55902a9b043b69b12dda3348c09e96f82bfd90e62",
            "52a7eb9f898f6cf714b0a6b057e999dc38e18fff596a8f177930e8cee15a6b79",
            "22ede903101461980ccdc6a70d03b0fcbcd027e7ebcfc735543e9f2bceee2ce8"] {
            assert!(coordinator.contains(&d), "{d}");
        }
        // the current text, in either form, is never an earlier one
        for (f, body) in BUNDLED {
            let lf = body.replace("\r\n", "\n");
            for form in [lf.clone(), lf.replace('\n', "\r\n")] {
                let digest = raw_digest(form.as_bytes());
                assert!(!CHARTERS_SHIPPED_EARLIER.iter().any(|(e, ds)| e == f && ds.contains(&digest.as_str())), "{f}");
            }
        }
    }
}

#[cfg(test)]
mod reaction_wake_tests {
    use super::*;

    #[test]
    fn reaction_wake_accepts_only_never_first_always() {
        assert!(ORG_KEYS.contains(&"reaction_wake"), "reaction_wake must be an ORG_KEY");
        let e = Engine::for_tests(std::path::PathBuf::new());
        for good in ["never", "first", "always"] {
            assert_eq!(checked(&e, None, "reaction_wake", &json!(good)).unwrap(), json!(good));
        }
        for bad in [json!("sometimes"), json!(""), json!("FIRST"), json!(true), json!(1), Value::Null] {
            let err = checked(&e, None, "reaction_wake", &bad).unwrap_err();
            assert_eq!(err.status, axum::http::StatusCode::UNPROCESSABLE_ENTITY, "{bad}: {err:?}");
        }
    }
}

#[cfg(test)]
mod headless_tests {
    use super::*;

    #[tokio::test]
    async fn save_defaults_refuses_headless_as_org_setting() {
        let e = Engine::for_tests(std::env::temp_dir().join("orgtree-headless-defaults-synthetic"));
        let mut body = Map::new();
        body.insert("headless".into(), json!(true));
        let err = save_defaults(State(e), Json(body)).await.unwrap_err();
        assert_eq!(err.status, axum::http::StatusCode::BAD_REQUEST, "{err:?}");
        assert!(err.detail.contains("organization setting"), "unexpected detail: {}", err.detail);
    }

    #[test]
    fn headless_couplings_force_auto_resume_and_emit_v1_warnings() {
        let defaults = Map::new();
        // Desktop false -> true with auto_resume off forces auto_resume ON + warning.
        let mut patch = Map::new();
        patch.insert("headless".into(), json!(true));
        let (changed, warnings) = apply_headless_couplings(&json!({"auto_resume": false}), &defaults, false, &mut patch);
        assert!(changed);
        assert_eq!(patch.get("auto_resume"), Some(&json!(true)));
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].contains("auto-resume forced ON"));

        // Desktop false -> true when auto_resume is already on emits no warning.
        let mut patch = Map::new();
        patch.insert("headless".into(), json!(true));
        let (changed, warnings) = apply_headless_couplings(&json!({}), &defaults, false, &mut patch);
        assert!(changed);
        assert!(patch.get("auto_resume").is_none());
        assert!(warnings.is_empty());

        // Standalone default ON -> false emits inbox-review warning and marks changed.
        let mut patch = Map::new();
        patch.insert("headless".into(), json!(false));
        let (changed, warnings) = apply_headless_couplings(&json!({}), &defaults, true, &mut patch);
        assert!(changed);
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].contains("headless off") && warnings[0].contains("user inbox"));

        // No-op true -> true emits no warning and does not mark changed.
        let mut patch = Map::new();
        patch.insert("headless".into(), json!(true));
        let (changed, warnings) = apply_headless_couplings(&json!({}), &defaults, true, &mut patch);
        assert!(!changed);
        assert!(warnings.is_empty());
    }
}
