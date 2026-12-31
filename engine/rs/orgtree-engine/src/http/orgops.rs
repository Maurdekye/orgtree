//! Organization-level actions: create, delete, the canvas's tree ops, the
//! killswitch and dissolve-all.

use std::path::{Path as FsPath, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{Path, State};
use axum::Json;
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::domain::ops::{self, Actor};
use crate::engine::Engine;
use crate::changes::{self, Change};
use crate::http::error::{ApiError, ApiResult};
use crate::http::orgs::org;
use crate::runtime::AgentMsg;
use crate::util::now_iso;

#[derive(Deserialize, Debug)]
pub struct CreateOrg {
    name: String,
    #[serde(default)]
    dirs: Vec<String>,
    net_autoconnect: Option<bool>,
    #[serde(default)]
    net_hubs: Vec<String>,
    /// hire a template's agents with the org, in the same transaction
    #[serde(default)]
    template: Option<crate::http::templates::Pick>,
}

/// 3.x's org slug (ledger.slugify): lower case, every run of anything but
/// a-z and 0-9 one dash, none at either end, no length cap.
#[logged]
fn org_slug(name: &str) -> String {
    let mut out = String::new();
    for ch in name.trim().to_lowercase().chars() {
        if ch.is_ascii_lowercase() || ch.is_ascii_digit() {
            out.push(ch);
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_matches('-').to_string()
}

/// The one org-name check: Create organization and a rename (Org settings >
/// Basic > Name) both run it. Returns the trimmed name.
#[logged]
pub(crate) fn validate_org_name(name: &str) -> Result<String, ApiError> {
    let name = name.trim().to_string();
    if org_slug(&name).is_empty() {
        return Err(ApiError::bad_request("name is mandatory and must contain letters or digits (§4.7)"));
    }
    Ok(name)
}

/// Initial `ot.orgs.settings` for a newly created org: on standalone engines,
/// persist `headless: true` explicitly (USER 2026-12-13 m270a9ee89e3e).
#[nolog]
fn initial_org_settings(dirs: Vec<Value>, standalone: bool) -> Value {
    let mut settings = json!({ "dirs": dirs });
    if standalone {
        settings["headless"] = json!(true);
    }
    settings
}

#[logged]
pub async fn create(State(e): State<Arc<Engine>>, Json(b): Json<CreateOrg>) -> ApiResult<Json<Value>> {
    let name = validate_org_name(&b.name)?;
    let slug = org_slug(&name);
    // 3.x refuses a name an org already holds (a trashed org frees it)
    let taken = || ApiError::bad_request(format!("org '{slug}' already exists"));
    // a name an organization of a remote engine holds in this list is taken too:
    // the slug is the window's identity (remote/mod.rs, aliases)
    if let Some(remote) = e.remotes.alias_holder(&slug).filter(|_| e.remotes.active(&e)) {
        return Err(ApiError::bad_request(crate::remote::text::alias_taken(&slug, &remote)));
    }
    let mut client = e.db.get().await?;
    let tx = client.transaction().await?;
    if tx.query_opt("SELECT 1 FROM ot.orgs WHERE slug = $1 AND state = 'active'", &[&slug]).await?.is_some() {
        return Err(taken());
    }
    let dirs: Vec<Value> = b
        .dirs
        .iter()
        .map(|d| d.trim())
        .filter(|d| !d.is_empty())
        .map(|d| json!({ "path": d, "mode": "rw" }))
        .collect();
    // a template is planned before anything is written: a slot nothing on
    // this machine can run, or a plan that moved since the preview, refuses
    let planned = match &b.template {
        None => None,
        Some(pick) => {
            // never hire on a plan made before the sign-ins were checked
            if !e.providers.state.load().probed {
                return Err(ApiError::conflict("Orgtree is still checking the sign-ins on this computer; try again in a moment"));
            }
            let (t, planned, blocked) = crate::http::templates::plan_pick(&e, pick, &slug, &dirs)?;
            if !blocked.is_empty() {
                return Err(ApiError::unprocessable(format!(
                    "no tier on offer can run {}: pick another tier or remove the agent", blocked.join(", "))));
            }
            if let Some(expect) = &pick.expect {
                let moved = planned.iter().any(|p| expect.get(&p.slot.name).map(String::as_str) != p.tier.as_deref())
                    || expect.len() != planned.len();
                if moved {
                    return Err(ApiError::conflict("what this computer can run changed since the preview; check the layout and create again"));
                }
            }
            Some((t, planned))
        }
    };
    let mut settings = initial_org_settings(dirs, e.cfg.standalone);
    if let Some((t, planned)) = &planned {
        // the template's org-wide settings, checked as Org settings checks them
        if let Some(s) = &t.settings {
            let s = crate::http::settings::template_settings(&e, s)
                .map_err(|why| ApiError::unprocessable(format!("the template's org settings: {why}")))?;
            for (k, v) in s {
                settings[k] = v;
            }
        }
        if let Some(q) = crate::domain::templates::quick_chat_for_in(&e.catalog, t, planned) {
            settings["quick_chat"] = q;
        }
    }
    let auto = b.net_autoconnect.unwrap_or(true);
    let net = json!({ "autoconnect": auto, "hubs": crate::net::hub_entries(&e, auto, &b.net_hubs) });
    let uuid = uuid::Uuid::new_v4();
    let id: i64 = match tx
        .query_one(
            "INSERT INTO ot.orgs (uuid, slug, name, settings, net) VALUES ($1, $2, $3, $4, $5) RETURNING id",
            &[&uuid, &slug, &name, &settings, &net],
        )
        .await
    {
        Ok(r) => r.get(0),
        // another create of the name got there first
        Err(err) if err.code() == Some(&tokio_postgres::error::SqlState::UNIQUE_VIOLATION) => return Err(taken()),
        Err(err) => return Err(err.into()),
    };
    tx.execute(
        "INSERT INTO ot.events (org_id, op, actor, detail, via) VALUES ($1, 'org_created', '@user', $2, $3)",
        &[&id, &json!({ "name": name, "slug": slug, "template": planned.as_ref().map(|(t, _)| t.id.clone()) }), &crate::caller::via()],
    )
    .await?;
    // the new row holds the name until this commits: folders a deleted org
    // of the name left behind go to the trash first, so the new org starts
    // clean (a refusal rolls the org back)
    sweep_leftovers(&e, &*tx, &slug).await?;
    // a name the file system refuses (a device name, an unwritable data
    // folder) refuses the org, as in 3.x, rather than leave it without a home
    std::fs::create_dir_all(e.cfg.workspace_dir(&slug))
        .and_then(|_| std::fs::create_dir_all(e.cfg.scratch_root(&slug)))
        .map_err(|err| ApiError::unprocessable(format!("could not create the org's workspace: {err}")))?;
    // the template's agents, as the user's own hires: any refusal rolls the
    // whole org back
    let mut fx = ops::Effects::default();
    let mut hired = Vec::new();
    let mut projects = Vec::new();
    let mut pending_notes = Vec::new();
    let mut template_links = crate::domain::template_links::Plan::default();
    if let Some((template, planned)) = &planned {
        let pending = crate::orgs::provisional(id, uuid.to_string(), slug.clone(), name.clone());
        let kickoff = b.template.as_ref().is_some_and(|p| p.kickoff);
        (hired, projects) = crate::domain::templates::create_nodes(&e, &pending, &tx, planned, kickoff, &mut fx).await?;
        let mut locations = Vec::new(); let mut after = 0_i64;
        loop {
            let page = tx.query("SELECT id,name,tier,scratch_dir FROM ot.agents WHERE org_id=$1 AND state='live' AND id>$2 ORDER BY id LIMIT 200", &[&id,&after]).await?;
            if page.is_empty() { break; }
            after = page.last().unwrap().get(0);
            locations.extend(page.into_iter().map(|row| crate::domain::template_notes::Location {
                id: row.get(0), name: row.get(1), project: row.get::<_,String>(2) == crate::domain::projects::TIER,
                personal: row.get::<_,Option<String>>(3).map(PathBuf::from).unwrap_or_else(|| e.cfg.scratch_root(&slug).join(row.get::<_,String>(1))),
            }));
        }
        pending_notes = crate::domain::template_notes::pending(&e.cfg.scratch_root(&slug), template, planned, &locations);
        crate::domain::apps::templates::restore(&tx,id,&template.apps).await?;
        // Hub thread presets (USER 2026-12-03 m3bdf028e3871, plan section 4.9): inert rows, on no hub and binding nobody,
        // until someone applies one to a contact. No contact is chosen while the org is created.
        if !template.thread_presets.is_empty() {
            let by_name: std::collections::HashMap<String, i64> = locations.iter().map(|l| (l.name.clone(), l.id)).collect();
            crate::domain::hub_thread_ops::restore_presets(&*tx, id, &template.thread_presets, &by_name).await?;
        }
        template_links = crate::domain::template_links::plan(template, planned);
        for grant in &template_links.audiences {
            crate::domain::audiences::grant_tx(&e, &*tx, &pending, &Actor::User, &grant.grantee, Some(&grant.grantor), "restored from template").await?;
        }
    }
    tx.commit().await?;
    drop(client);
    // Seed before org open/warm/kickoff; no filesystem work extends the transaction.
    let note_result = crate::domain::template_notes::seed(&e.cfg.scratch_root(&slug), &pending_notes);
    if let Some(md) = planned.as_ref().and_then(|(t, _)| t.org_md.clone()).filter(|m| !m.trim().is_empty()) {
        if let Err(err) = crate::phone::replace_file(&e.cfg.workspace_dir(&slug).join("org.md"), md.as_bytes()) {
            tracing::warn!(error = %err, "the template's org.md could not be written");
        }
    }
    if let Err(err) = crate::net::ensure_identity(&e, id, &slug).await {
        tracing::warn!(error = %format!("{err:#}"), "the new organization's network identity could not be minted yet");
    }
    crate::net::kick(&e);
    let o = crate::orgs::open(&e, id, uuid.to_string(), slug.clone(), name);
    o.set_headless(0, crate::feed::groups::org_headless(&settings, e.cfg.standalone));
    let watchdog_result = crate::domain::template_links::restore(&e, id, &template_links).await;
    if planned.is_some() {
        ops::apply_effects(&e, &o, fx).await;
    }
    changes::notify(&e, &o, vec![Change::Registry, Change::Org]);
    let mut out = json!({ "slug": slug });
    if planned.is_some() {
        out["hired"] = json!(hired);
        out["apps"] = json!(planned.as_ref().map(|(t,_)|t.apps.len()).unwrap_or(0));
        if !projects.is_empty() { out["projects"] = json!(projects); }
        if !pending_notes.is_empty() { out["standing_notes"] = note_result; }
        out["watchdogs"] = watchdog_result;
        out["audiences"] = json!(template_links.audiences.len());
    }
    Ok(Json(out))
}

/// The folders that belong to one org, under the names its trash keeps
/// them by: 3.x's two (workspace, scratch), and the uploads and docket
/// files this engine also keeps per org.
#[logged]
fn org_folders(e: &Engine, slug: &str) -> [(&'static str, PathBuf); 4] {
    [
        ("workspace", e.cfg.workspace_dir(slug)),
        ("scratch", e.cfg.scratch_root(slug)),
        ("uploads", e.cfg.path("uploads").join(slug)),
        ("docket", e.cfg.path("docket").join(slug)),
    ]
}

/// Where a trashed org's folders are kept (3.x `trash_folder`): named by
/// its slug, the time it was trashed and its id.
#[logged]
fn trash_dir(e: &Engine, slug: &str, at: DateTime<Utc>, id: &str) -> PathBuf {
    e.cfg.path("deleted").join(format!("{slug}-{}-{id}", at.format("%Y%m%dt%H%M%S")))
}

/// Move what exists of an org's folders into `keep`, each under its label
/// (a label already there gains -2, -3…). `tries` attempts each, 250 ms
/// apart: a folder a stopped CLI held open is let go within moments on
/// Windows. Returns the folders that would not move, with why.
#[logged]
async fn move_folders(e: &Engine, slug: &str, keep: &FsPath, tries: u32) -> Vec<Value> {
    let mut kept = Vec::new();
    for (label, path) in org_folders(e, slug) {
        if !path.exists() {
            continue;
        }
        let mut dest = keep.join(label);
        let mut n = 1;
        while dest.exists() {
            n += 1;
            dest = keep.join(format!("{label}-{n}"));
        }
        let mut failed = None;
        for i in 0..tries.max(1) {
            if i > 0 {
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
            match std::fs::create_dir_all(keep).and_then(|_| std::fs::rename(&path, &dest)) {
                Ok(()) => {
                    failed = None;
                    break;
                }
                Err(err) => failed = Some(err),
            }
        }
        if let Some(err) = failed {
            tracing::warn!(folder = %path.display(), error = %err, "an organization's folder could not be moved to the trash");
            kept.push(json!({ "folder": path.to_string_lossy(), "error": err.to_string() }));
        }
    }
    kept
}

/// Folders still under a name no active org holds were left by a deleted
/// org of that name: one deleted before the trash took its folders, or one
/// whose folder was held open then. They go to the trash with that org
/// (the last one of the name trashed) before a new org takes the name;
/// one that will not move refuses the new org rather than hand it the old
/// one's files.
#[logged]
async fn sweep_leftovers(e: &Engine, client: &impl tokio_postgres::GenericClient, slug: &str) -> ApiResult<()> {
    if org_folders(e, slug).iter().all(|(_, p)| !p.exists()) {
        return Ok(());
    }
    let last = client
        .query_opt(
            "SELECT id, trashed_at FROM ot.orgs WHERE slug = $1 AND state = 'trashed' ORDER BY trashed_at DESC NULLS LAST, id DESC LIMIT 1",
            &[&slug],
        )
        .await?;
    let keep = match last {
        Some(r) => trash_dir(e, slug, r.get::<_, Option<DateTime<Utc>>>(1).unwrap_or_else(Utc::now), &r.get::<_, i64>(0).to_string()),
        None => trash_dir(e, slug, Utc::now(), "leftover"),
    };
    let kept = move_folders(e, slug, &keep, 1).await;
    if let Some(k) = kept.first() {
        return Err(ApiError::conflict(format!(
            "a deleted organization's folder is still in use and could not be moved to the trash ({}: {}); close what holds it and try again",
            k["folder"].as_str().unwrap_or_default(),
            k["error"].as_str().unwrap_or_default()
        )));
    }
    Ok(())
}

/// Delete moves the organization to the trash (no purge): its row, and
/// (3.x §2.13) its folders, once its agents have stopped.
#[logged]
pub async fn delete(State(e): State<Arc<Engine>>, Path(slug): Path<String>) -> ApiResult<Json<Value>> {
    let o = org(&e, &slug)?;
    let client = e.db.get().await?;
    let row = client
        .query_one("UPDATE ot.orgs SET state = 'trashed', trashed_at = now() WHERE id = $1 RETURNING net, trashed_at", &[&o.id])
        .await?;
    let net: Value = row.get(0);
    let at: DateTime<Utc> = row.get::<_, Option<DateTime<Utc>>>(1).unwrap_or_else(Utc::now);
    crate::net::unregister(&e, net);
    let live: Vec<i64> = client
        .query("SELECT id FROM ot.agents WHERE org_id = $1 AND state = 'live'", &[&o.id])
        .await?
        .iter()
        .map(|r| r.get(0))
        .collect();
    let dogs = client.query("SELECT id FROM ot.watchdogs WHERE org_id = $1 AND state = 'armed'", &[&o.id]).await?;
    drop(client);
    for d in &dogs {
        crate::runtime::watchdogs::disarm(&e, d.get::<_, i64>(0));
    }
    for id in live {
        if let Some(h) = e.agents.get(id) {
            let (tx, rx) = tokio::sync::oneshot::channel();
            if h.send(AgentMsg::Stop(tx)) {
                let _ = tokio::time::timeout(std::time::Duration::from_secs(5), rx).await;
            }
        }
    }
    e.orgs.remove(&slug);
    // a deleted organization is shared with nobody (remote_access/mod.rs)
    crate::remote_access::org_deleted(&e, &o.uuid);
    // the folders go last, with nothing left running in them; one still
    // held open stays, reported, and the next org of the name sweeps it
    let trash = trash_dir(&e, &slug, at, &o.id.to_string());
    let kept = move_folders(&e, &slug, &trash, 20).await;
    // its temp folders go for good (USER 2026-12-31 m62bba289446a)
    if let Err(error) = crate::temp_folders::org_deleted(&e, o.id, &slug, &trash).await {
        tracing::warn!(org = %slug, error = %format!("{error:#}"), "a deleted organization's temp folders could not be deleted");
    }
    changes::notify(&e, &o, vec![Change::Registry]);
    Ok(Json(json!({ "ok": true, "trash": trash.to_string_lossy(), "folders_kept": kept })))
}

/// Orgs are never "unavailable" on this engine: retry just answers the entry.
#[logged]
pub async fn retry(State(e): State<Arc<Engine>>, Path(slug): Path<String>) -> ApiResult<Json<Value>> {
    let o = org(&e, &slug)?;
    Ok(Json(json!({ "slug": o.slug, "name": o.name.load().as_str(), "state": "active", "state_reason": null })))
}

#[logged]
pub async fn run_op(State(e): State<Arc<Engine>>, Path(slug): Path<String>, Json(b): Json<Value>) -> ApiResult<Json<Value>> {
    let o = org(&e, &slug)?;
    if matches!(b["op"].as_str(), Some("halt" | "unhalt")) {
        return Ok(Json(super::nodes::halt_batch(&e, &o, &b, b["op"] == "halt").await?));
    }
    // the user's move, hire, retire and retool enter the undo history
    if crate::domain::undo::RECORDED_OPS.contains(&b["op"].as_str().unwrap_or("")) {
        return Ok(Json(super::undo::single(&e, &o, b).await?));
    }
    Ok(Json(ops::run(&e, &o, Actor::User, &b).await?))
}

#[logged]
pub async fn reorder(
    State(e): State<Arc<Engine>>,
    Path((slug, nid)): Path<(String, String)>,
    Json(mut b): Json<Value>,
) -> ApiResult<Json<Value>> {
    let o = org(&e, &slug)?;
    if !b.is_object() {
        return Err(ApiError::bad_request("the body must be a JSON object"));
    }
    b["op"] = json!("reorder");
    b["node"] = json!(nid);
    Ok(Json(super::undo::single(&e, &o, b).await?))
}

#[logged]
pub async fn account(
    State(e): State<Arc<Engine>>,
    Path((slug, nid)): Path<(String, String)>,
    Json(mut b): Json<Value>,
) -> ApiResult<Json<Value>> {
    let o = org(&e, &slug)?;
    if !b.is_object() {
        return Err(ApiError::bad_request("the body must be a JSON object"));
    }
    b["op"] = json!("account");
    b["node"] = json!(nid);
    Ok(Json(super::undo::single(&e, &o, b).await?))
}

/// Retire every top-level agent with its team.
#[logged]
pub async fn dissolve_all(State(e): State<Arc<Engine>>, Path(slug): Path<String>) -> ApiResult<Json<Value>> {
    let o = org(&e, &slug)?;
    let client = e.db.get().await?;
    let tops: Vec<String> = client
        .query("SELECT name FROM ot.agents WHERE org_id=$1 AND kind='agent' AND ot.superior_of(id) IS NULL AND state='live' ORDER BY id", &[&o.id])
        .await?
        .iter()
        .map(|r| r.get(0))
        .collect();
    drop(client);
    let mut freed = 0.0;
    let mut nodes = 0;
    for t in tops {
        let r = ops::run(&e, &o, Actor::User, &json!({ "op": "dissolve", "node": t })).await?;
        freed += r["freed"].as_f64().unwrap_or(0.0);
        nodes += r["nodes"].as_i64().unwrap_or(0);
    }
    Ok(Json(json!({ "freed": freed, "nodes": nodes })))
}

/// Why Stop All paused a watchdog (3.x wording); release leaves it paused.
const KILLSWITCH_PAUSE: &str =
    "⏹ STOP ALL paused every watchdog. Nothing un-pauses it automatically — resume this dog deliberately when you want it back.";

#[cfg(test)]
mod stop_all_tests;
#[cfg(test)]
mod rename_tests;
#[cfg(test)]
tokio::task_local! {
    /// Stop All ends right after its latch commits, as a crash or a failed
    /// request would there (stop_all_tests).
    static STOP_AFTER_LATCH: bool;
}

/// Stop everything: running turns are interrupted, watchdogs paused, app
/// panels powered off, and nothing starts a turn until the latch is released.
#[logged]
pub async fn killswitch(State(e): State<Arc<Engine>>, Path(slug): Path<String>) -> ApiResult<Json<Value>> {
    let o = org(&e, &slug)?;
    let mut client = e.db.get().await?;
    // USER 2026-10-26: Stop all also powers off every app panel, hidden ones
    // included; release starts none of them again. The latch, that power-off
    // and the watchdog pause commit as one, before any agent wait, so neither a
    // failure nor a restart leaves a latch over panels still marked to run
    // (4.5.0 review B10). App rows come first, as starts and app event
    // delivery take them, then the org row.
    let tx = client.transaction().await?;
    crate::domain::apps::runtime::hold_apps(&tx, o.id).await?;
    let latched = tx
        .execute(
            "UPDATE ot.orgs SET killswitch = $2, row_version = row_version + 1 WHERE id = $1 AND killswitch IS NULL",
            &[&o.id, &json!({ "at": now_iso(), "by": "@user" })],
        )
        .await?;
    let panels = crate::domain::apps::runtime::stop_all(&tx, o.id).await?;
    let paused = tx
        .query(
            "UPDATE ot.watchdogs w SET state = 'paused',
                    memo = memo || jsonb_build_object('paused_why', $2::text)
               FROM ot.agents a WHERE a.id = w.owner_agent_id AND w.org_id = $1 AND w.state = 'armed'
             RETURNING w.id, w.uid, w.name, a.name",
            &[&o.id, &KILLSWITCH_PAUSE],
        )
        .await?;
    tx.commit().await?;
    #[cfg(test)]
    if STOP_AFTER_LATCH.try_with(|stop| *stop).unwrap_or(false) {
        return Err(ApiError::internal("Stop All ended after its latch committed"));
    }
    crate::domain::apps::runtime::stopped(&e, &o, panels)?;
    let live: Vec<(i64, String)> = client
        .query("SELECT id, name FROM ot.agents WHERE org_id = $1 AND state = 'live'", &[&o.id])
        .await?
        .iter()
        .map(|r| (r.get(0), r.get(1)))
        .collect();
    drop(client);
    let mut interrupted = Vec::new();
    for (id, name) in live {
        let Some(h) = e.agents.get(id) else { continue };
        if !h.view.load().get("busy").and_then(Value::as_bool).unwrap_or(false) {
            continue;
        }
        let (tx, rx) = tokio::sync::oneshot::channel();
        if h.send(AgentMsg::Interrupt(tx)) {
            if let Ok(Ok(v)) = tokio::time::timeout(std::time::Duration::from_secs(5), rx).await {
                if v["interrupted"].as_bool().unwrap_or(false) {
                    interrupted.push(name);
                }
            }
        }
    }
    for r in &paused {
        crate::runtime::watchdogs::disarm(&e, r.get::<_, i64>(0));
    }
    changes::notify(&e, &o, vec![Change::Org, Change::Watchdogs]);
    let watchdogs: Vec<Value> = paused
        .iter()
        .map(|r| json!({ "id": r.get::<_, String>(1), "name": r.get::<_, String>(2), "owner": r.get::<_, String>(3) }))
        .collect();
    Ok(Json(json!({ "latched": latched > 0, "already_latched": latched == 0, "interrupted": interrupted,
                    "watchdogs_paused": watchdogs, "panels_stopped": panels })))
}

/// Release the latch, and only the latch (as 3.x): no turn is started or
/// resumed, and the watchdogs Stop All paused stay paused until each is
/// resumed by hand. Agents merely become eligible again for whatever
/// legitimately drives them next.
#[logged]
pub async fn killswitch_release(State(e): State<Arc<Engine>>, Path(slug): Path<String>) -> ApiResult<Json<Value>> {
    let o = org(&e, &slug)?;
    let client = e.db.get().await?;
    let released = client
        .execute("UPDATE ot.orgs SET killswitch = NULL, row_version = row_version + 1 WHERE id = $1 AND killswitch IS NOT NULL", &[&o.id])
        .await?;
    drop(client);
    changes::notify(&e, &o, vec![Change::Org]);
    if released > 0 {
        // feed rows held under the switch become digests now, waking nobody (lead K44), as outside mail that arrived
        // meanwhile waits for the agent's next turn
        if let Err(error) = crate::domain::hub_feed_digests::pending_without_waking(&e, o.id).await {
            tracing::warn!(org_id = o.id, %error, "feed digests deferred to the next delivery");
        }
    }
    Ok(Json(json!({ "released": released > 0, "status": if released > 0 { "released" } else { "the killswitch is not latched" } })))
}

#[cfg(test)]
mod headless_create_tests {
    use super::*;

    #[test]
    fn initial_org_settings_sets_headless_on_standalone_only() {
        let desktop = initial_org_settings(vec![], false);
        assert!(desktop.get("headless").is_none());
        let standalone = initial_org_settings(vec![], true);
        assert_eq!(standalone["headless"], json!(true));
    }
}
