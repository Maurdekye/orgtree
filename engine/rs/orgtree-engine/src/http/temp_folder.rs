//! The organization's shared temp folder in Org settings: its size, and emptying it. The other temp folders have no
//! button (USER 2026-12-31 m7880d88e610a: "The only temp folder that the user should be able to manually delete from a
//! menu is the org-wide temp folder").
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::extract::{Path, State};
use axum::Json;
use serde_json::{json, Value};

use super::orgs::org;
use super::error::{ApiError, ApiResult};
use crate::engine::Engine;

const PATIENCE: Duration = Duration::from_secs(10);

#[nolog]
fn folder(e: &Engine, slug: &str) -> PathBuf {
    e.cfg.org_notes_dir(slug).join(crate::temp_folders::NAME)
}

/// `bytes` is null while a large one is still being measured: ask again.
#[logged]
pub async fn get(State(e): State<Arc<Engine>>, Path(slug): Path<String>) -> ApiResult<Json<Value>> {
    let dir = folder(&e, &org(&e, &slug)?.slug);
    let known = crate::storage::sizes(vec![dir.clone()], PATIENCE).await;
    let size = known.get(&dir).map(|k| k.0);
    Ok(Json(json!({ "path": dir, "bytes": size.map(|s| s.bytes + s.apart_bytes), "files": size.map(|s| s.files + s.apart_files) })))
}

#[logged]
pub async fn empty(State(e): State<Arc<Engine>>, Path(slug): Path<String>) -> ApiResult<Json<Value>> {
    let dir = folder(&e, &org(&e, &slug)?.slug);
    let done = crate::temp_folders::empty(&e, vec![dir.clone()], Instant::now() + PATIENCE).await?;
    crate::storage::forget(&dir);
    crate::storage::forget(&e.cfg.org_notes_dir(&slug));
    let d = done[&dir];
    if d.refused {
        return Err(ApiError::conflict("The temp folder is a link or lies behind one, so nothing was deleted."));
    }
    tracing::info!(org = %slug, files = d.freed.files, left = d.left, "the user emptied the organization's temp folder");
    Ok(Json(json!({ "freed": d.freed.bytes, "at_least": d.freed.partial, "left": d.left })))
}
