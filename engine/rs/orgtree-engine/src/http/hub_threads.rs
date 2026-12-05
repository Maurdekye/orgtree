//! The desktop's hub thread routes (docs/rust-engine/hub-threads.md section 11; USER 2026-12-03 m3bdf028e3871,
//! plan section 4.6): the Threads tab reads the whole list and calls the same operations as `orgtree_thread`,
//! with the user as the actor (`domain::hub_thread_ops::run`). Nothing is decided here.

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::Json;
use serde_json::Value;

use crate::domain::hub_thread_ops::{self, Args};
use crate::domain::ops::Actor;
use crate::domain::orginbox;
use crate::engine::Engine;
use crate::http::error::ApiResult;
use crate::http::orgs::org;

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
    if matches!(b.action.trim(), "list" | "request") {
        return Err(crate::domain::user_err(crate::domain::UserError::BadRequest, "action is create, grant, revoke, close, reopen, deny or apply_preset: the list is GET, and the user grants instead of asking").into());
    }
    Ok(Json(hub_thread_ops::run(&e, o.id, &Actor::User, &b).await?))
}
