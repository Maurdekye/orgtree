//! Organization templates: the picker's list and preview, the templates
//! folder (generate the defaults, open it) and "Save as template".

use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::domain::templates::{self, Choices, Include};
use crate::engine::Engine;
use crate::http::error::{ApiError, ApiResult};
use crate::http::orgs::org;

#[derive(Deserialize, Default, Debug)]
pub struct ListQuery {
    #[serde(default)]
    name: String,
}

#[logged]
pub async fn list(State(e): State<Arc<Engine>>, Query(q): Query<ListQuery>) -> ApiResult<Json<Value>> {
    // read afresh on every call: a file dropped into the folder shows at once
    let (list, problem) = tokio::task::spawn_blocking(templates::listing).await.map_err(|e| ApiError::internal(e.to_string()))?;
    let av = templates::avail(&e, &crate::util::slugify(&q.name, 200));
    let all: Vec<Value> = list.iter().map(|(t, src, path)| templates::summary_with_availability(t, src, path, &av)).collect();
    Ok(Json(json!({ "templates": all, "dir": templates::folder().to_string_lossy(), "folder_error": problem, "loading": av.checking })))
}

#[logged]
pub async fn populate() -> ApiResult<Json<Value>> {
    templates::populate().map(Json).map_err(ApiError::internal)
}

#[logged]
pub async fn open() -> ApiResult<Json<Value>> {
    let dir = templates::folder();
    let _ = std::fs::create_dir_all(&dir);
    let opener = if cfg!(windows) { "explorer.exe" } else if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
    let ok = std::process::Command::new(opener).arg(&dir).spawn().is_ok();
    Ok(Json(json!({ "ok": ok, "path": dir.to_string_lossy() })))
}

/// The picker's choice, as the preview and the create both read it.
#[derive(Deserialize, Debug, Default, Clone)]
pub struct Pick {
    pub id: String,
    #[serde(flatten)]
    pub choices: Choices,
    /// send the top-level agents their first message (off unless asked)
    #[serde(default)]
    pub kickoff: bool,
    /// the tiers the preview showed, slot → tier: a create whose plan has
    /// moved since (a sign-in changed) is refused rather than hire otherwise
    #[serde(default)]
    pub expect: Option<std::collections::BTreeMap<String, String>>,
}

#[derive(Deserialize, Debug)]
pub struct ResolveBody {
    #[serde(flatten)]
    pick: Pick,
    /// the org name typed so far (accounts kept for one org follow it)
    #[serde(default)]
    name: String,
    #[serde(default)]
    dirs: Vec<String>,
}

/// The org's folders as the create stores them.
#[logged]
pub fn org_dirs(dirs: &[String]) -> Vec<Value> {
    dirs.iter().map(|d| d.trim()).filter(|d| !d.is_empty()).map(|d| json!({ "path": d, "mode": "rw" })).collect()
}

/// Plan a pick for an org of this slug: the template, its plan and the
/// slots nothing can run.
#[logged]
pub fn plan_pick(e: &Engine, pick: &Pick, slug: &str, dirs: &[Value])
    -> ApiResult<(templates::Template, Vec<templates::Planned>, Vec<String>)> {
    let t = templates::find(&e.catalog, &pick.id).map_err(ApiError::unprocessable)?;
    let av = templates::avail(e, slug);
    let (planned, blocked) = templates::plan(&t, &pick.choices, &av, dirs).map_err(ApiError::unprocessable)?;
    Ok((t, planned, blocked))
}

#[logged]
pub async fn resolve(State(e): State<Arc<Engine>>, Json(b): Json<ResolveBody>) -> ApiResult<Json<Value>> {
    let slug = crate::util::slugify(&b.name, 200);
    let (t, planned, blocked) = plan_pick(&e, &b.pick, &slug, &org_dirs(&b.dirs))?;
    let mut out = templates::plan_json_in(&e.catalog, &t, &planned, &blocked);
    // the preview shows the thread presets the template brings; two of one name with different links stay apart
    out["thread_presets"] = json!(t.thread_presets);
    let av = templates::avail(&e, &slug);
    out["offered"] = json!(av.listed().into_iter()
        .map(|(k, o)| json!({ "tier": k, "seat": o.seat, "provider": o.provider })).collect::<Vec<_>>());
    // the first sign-in check has not landed: the picker asks again shortly
    out["loading"] = json!(av.checking);
    out["harnesses"] = json!(av.harnesses);
    out["fast_tiers"] = json!(av.fast_tiers);
    out["unusable_here"] = json!(templates::unusable_here(&planned, av.checking));
    Ok(Json(out))
}

#[derive(Deserialize, Debug)]
pub struct SaveBody {
    name: String,
    /// optional: left out of the file when blank
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    include: Include,
    /// "Include threads" as its own switch (off by default); the same as `include.threads`
    #[serde(default)]
    include_threads: bool,
    #[serde(default)]
    replace: bool,
    /// what Quick chat shows for this org now (the renderer keeps its memory)
    #[serde(default)]
    quick_chat: Option<Value>,
}

/// `POST /api/orgs/{slug}/template`: save the org's live layout as a template
/// file in the templates folder. Reads the org; changes nothing in it.
// The response includes copied notes; never serialize it into diagnostic logs.
#[nolog]
pub async fn save(State(e): State<Arc<Engine>>, Path(slug): Path<String>, Json(b): Json<SaveBody>) -> ApiResult<Json<Value>> {
    let o = org(&e, &slug)?;
    let name = b.name.trim().to_string();
    let id = crate::util::slugify(&name, 80);
    if id.is_empty() {
        return Err(ApiError::bad_request("a template needs a name with letters or digits"));
    }
    let client = e.db.get().await?;
    let mut rows = Vec::new(); let mut after = 0_i64;
    loop {
        let page = client.query(
            "SELECT id,parent_id,name,tier,account,seat::float8,grant_credits::float8,charter,team_charter,scope,scratch_dir,extra,sibling_order
             FROM ot.agents WHERE org_id=$1 AND state='live' AND id>$2 ORDER BY id LIMIT 200", &[&o.id,&after]).await?;
        if page.is_empty() { break; }
        after = page.last().unwrap().get(0); rows.extend(page);
    }
    rows.sort_by(|a,b| a.get::<_,f64>(12).total_cmp(&b.get::<_,f64>(12)).then(a.get::<_,i64>(0).cmp(&b.get::<_,i64>(0))));
    drop(client);
    if rows.is_empty() {
        return Err(ApiError::unprocessable("this organization has no live agents to save"));
    }
    let locations: Vec<_> = rows.iter().map(|r| crate::domain::template_notes::Location {
        id: r.get(0), name: r.get(2), project: r.get::<_,String>(3) == crate::domain::projects::TIER,
        personal: r.get::<_,Option<String>>(10).map(std::path::PathBuf::from).unwrap_or_else(|| e.cfg.scratch_root(&slug).join(r.get::<_,String>(2))),
    }).collect();
    let rows: Vec<templates::Row> = rows.iter().map(|r| templates::Row {
        id: r.get(0), parent: r.get(1), name: r.get(2), tier: r.get(3), account: r.get(4), seat: r.get(5), grant: r.get(6),
        charter: r.get(7), team_charter: r.get(8), scope: r.get(9), extra: r.get(11),
    }).collect();
    let org_md = std::fs::read(e.cfg.workspace_dir(&o.slug).join("org.md")).ok().map(|b| String::from_utf8_lossy(&b).into_owned());
    let settings: Value = e.db.get().await?.query_one("SELECT settings FROM ot.orgs WHERE id = $1", &[&o.id]).await?.get(0);
    let mut t = templates::from_rows(&e.catalog, &id, &name, b.description.as_deref(), &rows, org_md, b.quick_chat.as_ref(), &settings, &b.include).map_err(ApiError::unprocessable)?;
    crate::domain::template_links::capture(&e, o.id, &rows, &b.include, &mut t.root).await?;
    // Hub threads (USER 2026-12-03 m3bdf028e3871, plan section 4.9): "Include threads" keeps presets, a thread's name and
    // the saved nodes it links for each open thread linked to one; at most 25; never a contact or anything from a hub.
    if b.include.threads || b.include_threads {
        let saved: std::collections::HashSet<String> = rows.iter().map(|r| r.name.clone()).collect();
        let client = e.db.get().await?;
        let c: &tokio_postgres::Client = &client;
        let (presets, over) = crate::domain::hub_thread_ops::capture_presets(c, o.id, &saved).await?;
        if !presets.is_empty() {
            t.root["thread_presets"] = json!(presets);
        }
        if over > 0 {
            let note = json!(format!("{over} more thread presets were left out: a template keeps at most {}.", crate::domain::hub_thread_ops::PRESET_MAX));
            match t.root["warnings"].as_array_mut() {
                Some(list) => list.push(note),
                None => t.root["warnings"] = json!([note]),
            }
        }
    }
    if b.include.standing_notes {
        crate::domain::template_notes::capture_layout(&e.cfg.scratch_root(&slug), &locations, &mut t)
            .map_err(ApiError::unprocessable)?;
    }
    crate::domain::apps::templates::capture(&e,o.id,&mut t.root).await?;
    let body = t.body().map_err(ApiError::unprocessable)?;
    let parsed = templates::parse(&body).map_err(ApiError::unprocessable)?;
    let problems = templates::validate_in(&e.catalog, &parsed);
    let path = templates::write(&id, &body, b.replace).map_err(|(code, msg)| {
        ApiError::new(StatusCode::from_u16(code).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR), msg)
    })?;
    Ok(Json(json!({ "id": id, "file": format!("{id}.json"), "path": path.to_string_lossy(), "content": body,
                    "agents": rows.iter().filter(|r| r.tier != crate::domain::projects::TIER).count(), "problems": problems,
                    "watchdogs": parsed.watchdogs.len(), "audiences": parsed.audiences.len(), "apps":parsed.apps.len(), "thread_presets": parsed.thread_presets.len(), "warnings": parsed.warnings })))
}
