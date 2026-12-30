//! The user's requests about backups (App settings > Backups). For the user
//! alone: agents have `orgtree_backup`, which starts one and reads the state.
use std::path::PathBuf;
use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};

use super::error::{ApiError, ApiResult};
use crate::backup::{key, service};
use crate::engine::Engine;

fn said(e: anyhow::Error) -> ApiError {
    ApiError::unprocessable(format!("{e:#}"))
}

#[derive(Debug, Deserialize)]
pub struct Asked {
    /// every window asks this when it opens, and the whole state measures folders
    #[serde(default)]
    copy_failed: bool,
}

/// `GET /api/desktop/backups`; with `?copy_failed=true` only why the last
/// update has no copy from before it, until the user has seen that
#[logged]
pub async fn get(State(e): State<Arc<Engine>>, Query(q): Query<Asked>) -> ApiResult<Json<Value>> {
    if q.copy_failed {
        return service::unseen_copy_failure(&e).await.map(|v| Json(json!({ "copy_failed": v }))).map_err(said);
    }
    service::status(&e).await.map(Json).map_err(said)
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Choices {
    nightly: Option<bool>,
    at: Option<String>,
    keep_daily: Option<u64>,
    keep_weekly: Option<u64>,
    left_out: Option<Vec<String>>,
    copy_before_update: Option<bool>,
    /// the user has read that there is no copy from before the last update
    copy_failure_seen: Option<bool>,
}

/// `PUT /api/desktop/backups`: any of the choices; the others stay.
#[logged]
pub async fn put(State(e): State<Arc<Engine>>, Json(b): Json<Choices>) -> ApiResult<Json<Value>> {
    if b.at.as_deref().is_some_and(|t| chrono::NaiveTime::parse_from_str(t, "%H:%M").is_err()) {
        return Err(ApiError::unprocessable("the time must look like 04:00"));
    }
    if [b.keep_daily, b.keep_weekly].iter().flatten().any(|n| *n > 365) {
        return Err(ApiError::unprocessable("keep at most 365"));
    }
    let mut p = serde_json::Map::new();
    let mut set = |k: &str, v: Option<Value>| {
        if let Some(v) = v {
            p.insert(k.into(), v);
        }
    };
    set("nightly", b.nightly.map(Value::from));
    set("at", b.at.map(Value::from));
    set("keep_daily", b.keep_daily.map(Value::from));
    set("keep_weekly", b.keep_weekly.map(Value::from));
    set("left_out", b.left_out.map(Value::from));
    set("copy_before_update", b.copy_before_update.map(Value::from));
    let mut c = e.conn().await.map_err(said)?;
    e.settings.merge(&mut c, json!({ "backups": p })).await.map_err(said)?;
    drop(c);
    if b.copy_failure_seen == Some(true) {
        service::copy_failure_seen(&e).await.map_err(said)?;
    }
    service::status(&e).await.map(Json).map_err(said)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Place {
    folder: PathBuf,
    /// of the backups that are already there
    key: Option<String>,
    /// the user knows that this key takes the place of the one in use
    #[serde(default)]
    replace_key: bool,
}

/// `PUT /api/desktop/backups/place {folder, key?}` (holds a secret: not
/// logged). Answers a new recovery key once, when one was made.
#[nolog]
pub async fn place(State(e): State<Arc<Engine>>, Json(b): Json<Place>) -> ApiResult<Json<Value>> {
    let made = service::choose_folder(&e, &b.folder, b.key.as_deref().filter(|k| !k.trim().is_empty()), b.replace_key).await.map_err(said)?;
    Ok(Json(json!({ "recovery_key": made })))
}

/// `GET /api/desktop/backups/key` (a secret: not logged)
#[nolog]
pub async fn recovery_key(State(e): State<Arc<Engine>>) -> ApiResult<Json<Value>> {
    let secrets = e.cfg.path("secrets");
    let k = key::load(&secrets).ok_or_else(|| ApiError::not_found("there is no recovery key on this computer yet"))?;
    Ok(Json(json!({ "recovery_key": k, "earlier": key::earlier(&secrets) })))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Run {
    /// organizations to leave out, by uuid; remembered for the next time
    left_out: Vec<String>,
}

/// `POST /api/desktop/backups/run`
#[logged]
pub async fn run(State(e): State<Arc<Engine>>, Json(b): Json<Run>) -> ApiResult<Json<Value>> {
    let mut c = e.conn().await.map_err(said)?;
    e.settings.merge(&mut c, json!({"backups": {"last_choice": b.left_out}})).await.map_err(said)?;
    drop(c);
    service::start(&e, "user", b.left_out.into_iter().collect()).await.map(Json).map_err(said)
}

/// `POST /api/desktop/backups/stop`
#[logged]
pub async fn stop(State(e): State<Arc<Engine>>) -> Json<Value> {
    Json(json!({ "stopping": service::stop(&e) }))
}

/// `DELETE /api/desktop/backups/last`: the user has seen how the last one ended
#[logged]
pub async fn seen(State(e): State<Arc<Engine>>) -> ApiResult<Json<Value>> {
    service::seen(&e).await.map_err(said)?;
    service::status(&e).await.map(Json).map_err(said)
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GoBack {
    #[serde(default)]
    confirm: bool,
}

/// `POST /api/desktop/backups/go-back`: readies the copy from before the last
/// update. Answers which version it is for, and in `hub_off` why its mail hub
/// will not start, so that the user reads that first. With `confirm` it takes
/// the database's place when this engine ends.
#[logged]
pub async fn go_back(State(e): State<Arc<Engine>>, Json(b): Json<GoBack>) -> ApiResult<Json<Value>> {
    if b.confirm {
        return crate::backup::restore::confirm_go_back(&e.cfg).map(Json).map_err(said);
    }
    // on a task of its own: a window that closes meanwhile does not stop it
    tokio::spawn(async move { service::go_back(&e).await }).await.map_err(|x| said(x.into()))?.map(Json).map_err(said)
}

/// `GET /api/desktop/backups/list`
#[logged]
pub async fn list(State(e): State<Arc<Engine>>) -> ApiResult<Json<Value>> {
    service::list(&e).await.map(Json).map_err(said)
}

#[derive(Debug, Deserialize)]
pub struct At {
    #[serde(default)]
    path: String,
}

/// `GET /api/desktop/backups/list/{run}?path=`: what is in one of its folders
#[logged]
pub async fn browse(State(e): State<Arc<Engine>>, Path(run): Path<String>, Query(q): Query<At>) -> ApiResult<Json<Value>> {
    service::browse(&e, &run, &q.path).await.map(Json).map_err(said)
}

/// `POST /api/desktop/backups/list/{run} {do, …}`: check, delete, copy files out, restore
#[logged]
pub async fn act(State(e): State<Arc<Engine>>, Path(run): Path<String>, Json(b): Json<service::Act>) -> ApiResult<Json<Value>> {
    // on a task of its own: a window that closes meanwhile does not stop it
    tokio::spawn(async move { service::act(&e, &run, b).await }).await.map_err(|x| said(x.into()))?.map(Json).map_err(said)
}
