//! The desktop's hub thread routes (docs/rust-engine/hub-threads.md section 11; USER 2026-12-03 m3bdf028e3871,
//! plan section 4.6): the Threads tab reads the whole list and calls the same operations as `orgtree_thread`,
//! with the user as the actor (`domain::hub_thread_ops::run`). Nothing is decided here.

use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::domain::hub_thread_ops::{self, Args};
use crate::domain::ops::Actor;
use crate::domain::orginbox;
use crate::engine::Engine;
use crate::http::error::{ApiError, ApiResult};
use crate::http::orgs::org;
use crate::profile_pictures as pic;

#[derive(Deserialize)]
pub struct PictureQuery {
    pub peer: String,
    pub thread: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PictureEdit {
    pub peer: String,
    pub thread: String,
    pub data: Option<String>,
    pub crop: Option<pic::image::Crop>,
}

/// `GET /api/orgs/{slug}/org_inbox/threads`: every thread, open and closed, with its links, and the pending
/// requests and the template presets: `{threads, thread_requests, thread_presets}` (the feed's shapes).
// Contact addresses must not enter handler return diagnostics.
#[nolog]
pub async fn list(State(e): State<Arc<Engine>>, Path(slug): Path<String>) -> ApiResult<Json<Value>> {
    let o = org(&e, &slug)?;
    orginbox::require_enabled(&e, o.id).await?;
    let client = e.db.get().await?;
    let c: &tokio_postgres::Client = &client;
    Ok(Json(hub_thread_ops::feed_with(c, o.id, true, &crate::net::thread_view_context(&e, o.id)).await?))
}

/// `POST /api/orgs/{slug}/org_inbox/threads` `{action, peer, thread, agent?, project?, role?, preset?, reason?}`,
/// `action` one of create, grant, revoke, close, reopen, deny, apply_preset. The answer is the operation's own.
#[nolog]
pub async fn act(State(e): State<Arc<Engine>>, Path(slug): Path<String>, Json(b): Json<Args>) -> ApiResult<Json<Value>> {
    let o = org(&e, &slug)?;
    if matches!(b.action.trim(), "list" | "request" | "picture") || b.picture.is_some() || b.crop.is_some() || b.remove.is_some() {
        return Err(crate::domain::user_err(crate::domain::UserError::BadRequest, "action is create, grant, revoke, close, reopen, deny or apply_preset: the list is GET, picture edits use /org_inbox/threads/picture, and the user grants instead of asking").into());
    }
    Ok(Json(hub_thread_ops::run(&e, o.id, &Actor::User, &b).await?))
}

/// `GET /api/orgs/{slug}/org_inbox/threads/picture?peer=<@net:addr>&thread=<name>`:
/// native verified square PNG bytes for one hub thread, or `{"picture": null}` when unset/unavailable.
#[nolog]
pub async fn get_picture(State(e): State<Arc<Engine>>, Path(slug): Path<String>, Query(q): Query<PictureQuery>) -> ApiResult<Json<Value>> {
    let o = org(&e, &slug)?;
    orginbox::require_enabled(&e, o.id).await?;
    let picture = crate::net::threads::get_picture(&e, o.id, &q.peer, &q.thread).await?;
    Ok(Json(json!({ "picture": picture })))
}

/// `POST /api/orgs/{slug}/org_inbox/threads/picture` `{peer, thread, data: Option<base64>, crop?}`:
/// desktop upload/remove of a hub thread picture. Never reads host file paths; decodes and normalizes natively.
#[nolog]
pub async fn set_picture(State(e): State<Arc<Engine>>, Path(slug): Path<String>, Json(input): Json<PictureEdit>) -> ApiResult<Json<Value>> {
    let o = org(&e, &slug)?;
    let bytes = input
        .data
        .map(|data| pic::image::decode_input(&data))
        .transpose()
        .map_err(|err| ApiError::unprocessable(err.to_string()))?;
    let record = pic::image::prepare(bytes, input.crop.unwrap_or_default())
        .await
        .map_err(|err| ApiError::unprocessable(err.to_string()))?;
    let winning = hub_thread_ops::set_picture_prepared(&e, o.id, &Actor::User, &input.peer, &input.thread, record).await?;
    Ok(Json(json!({ "picture": winning })))
}
