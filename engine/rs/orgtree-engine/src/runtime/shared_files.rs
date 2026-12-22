//! Recordings and pictures that one local agent attaches for another (`tools/mailtools.rs`; @coordinator-opus
//! 2026-12-22 m1f9c3b04efeb). Such mail carries paths in its text, never copies, so its `attachments` are empty and
//! nothing would reach the context. `noted` remembers each such file on the mail (`extra.shared_files`); `add` puts it
//! among the attachments of the claimed rows, never of the stored mail, when the recipient may read it itself and it is
//! still the file that was sent. Otherwise the agent has the path, as for any other file.
use std::path::Path;

use orgtree_logged::nolog;
use serde_json::{json, Value};

use super::{attached_image, attached_sound};
use crate::domain::docs::{self, Presenter};
use crate::engine::Engine;

/// Size and change time: enough to see that a file was replaced or written since.
#[nolog]
fn stamp(path: &Path) -> Option<(u64, String)> {
    let m = std::fs::metadata(path).ok().filter(|m| m.is_file())?;
    let changed = m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos();
    Some((m.len(), changed.to_string()))
}

/// What the mail remembers of a file whose path it shares; None for anything but a recording or a picture.
#[nolog]
pub(crate) fn noted(path: &Path) -> Option<Value> {
    let (bytes, changed) = stamp(path)?;
    let file = json!({ "name": path.file_name()?.to_string_lossy(), "path": path.to_string_lossy(), "bytes": bytes, "changed": changed });
    (attached_sound::is_recording(&file) || attached_image::media_type(&file).is_some()).then_some(file)
}

/// The file as an attachment of the row, when `reader` may read it now and it hasn't changed.
#[nolog]
fn attachment(reader: &Presenter, file: &Value) -> Option<Value> {
    let path = file["path"].as_str()?;
    let real = docs::attachable(reader, path).ok().filter(|p| p == Path::new(path))?;
    let (bytes, changed) = stamp(&real)?;
    (file["bytes"] == bytes && file["changed"] == changed.as_str()).then(|| json!({ "name": file["name"], "path": path, "bytes": bytes }))
}

#[nolog]
fn add_for(reader: &Presenter, rows: &mut [Value]) {
    for row in rows {
        let files: Vec<Value> = row["extra"]["shared_files"].as_array().into_iter().flatten().filter_map(|f| attachment(reader, f)).collect();
        if files.is_empty() { continue; }
        match row.get_mut("attachments").and_then(Value::as_array_mut) {
            Some(list) => list.extend(files),
            None => row["attachments"] = Value::Array(files),
        }
    }
}

/// Before `attached_sound::give`: the shared files of `rows` that `agent` may read become their attachments.
#[nolog]
pub(crate) async fn add(engine: &Engine, org_id: i64, agent: i64, rows: &mut [Value]) {
    if !rows.iter().any(|r| r["extra"]["shared_files"].is_array()) { return; }
    let Some(org) = engine.orgs.by_id(org_id) else { return };
    match docs::presenter(engine, &org, agent).await {
        Ok(reader) => add_for(&reader, rows),
        Err(e) => tracing::warn!(agent, "shared files stay paths: cannot read the agent's folders: {e:#}"),
    }
}

#[cfg(test)]
#[path = "shared_files_tests.rs"]
mod tests;
