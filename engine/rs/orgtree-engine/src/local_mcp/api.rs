//! The user's own routes for the switch, the port and the key: this desktop's app and nobody else,
//! as `remote_access::api` (never relayed, refused at the remote door, refused with any token scope).

use std::sync::Arc;

use axum::extract::State;
use axum::{Extension, Json};
use serde::Deserialize;
use serde_json::{json, Value};

use super::{apply, command, publish, NOT_A_DESKTOP, OWNER_ONLY, PORT_RANGE};
use crate::client_tokens::Scope;
use crate::engine::Engine;
use crate::http::error::{ApiError, ApiResult};

#[nolog]
fn owner(engine: &Engine, scope: &Option<Extension<Scope>>) -> ApiResult<()> {
    if engine.cfg.standalone {
        return Err(ApiError::not_found(NOT_A_DESKTOP));
    }
    if scope.is_some() {
        return Err(ApiError::forbidden(OWNER_ONLY));
    }
    Ok(())
}

/// The view after a change, with the key in it when one was made: here and nowhere else.
#[nolog]
async fn changed(engine: &Arc<Engine>, made: Option<String>) -> Json<Value> {
    // The loop looks too, told first: this request ends here if the window closes meanwhile, and what
    // was saved must still take effect. It also tries a port again that is taken now.
    engine.local_mcp.woken.notify_one();
    apply(engine).await;
    publish(engine);
    let mut view = engine.local_mcp.view();
    if let Some(key) = made {
        let port = view["port"].as_u64().and_then(|port| u16::try_from(port).ok()).unwrap_or(super::DEFAULT_PORT);
        view["made"] = json!({ "key": key, "command": command(port, &key) });
    }
    Json(view)
}

/// `GET /api/local-mcp`.
#[nolog]
pub async fn get(State(engine): State<Arc<Engine>>, scope: Option<Extension<Scope>>) -> ApiResult<Json<Value>> {
    owner(&engine, &scope)?;
    Ok(Json(engine.local_mcp.view()))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Change {
    on: Option<bool>,
    port: Option<u32>,
}

/// `PUT /api/local-mcp {"on"?, "port"?}`. The first time it goes on, the answer has the key.
#[nolog]
pub async fn put(State(engine): State<Arc<Engine>>, scope: Option<Extension<Scope>>, Json(body): Json<Change>) -> ApiResult<Json<Value>> {
    owner(&engine, &scope)?;
    let port = match body.port {
        Some(port) => Some(u16::try_from(port).ok().filter(|port| *port >= 1024).ok_or_else(|| ApiError::bad_request(PORT_RANGE))?),
        None => None,
    };
    let made = engine.local_mcp.set(body.on, port)?;
    Ok(changed(&engine, made).await)
}

/// `POST /api/local-mcp/key`: a new key; the old one stops working at once.
#[nolog]
pub async fn new_key(State(engine): State<Arc<Engine>>, scope: Option<Extension<Scope>>) -> ApiResult<Json<Value>> {
    owner(&engine, &scope)?;
    let made = engine.local_mcp.new_key()?;
    Ok(changed(&engine, Some(made)).await)
}
