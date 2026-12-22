//! Files that came through a mail hub are kept as `uploads/<org>/@org-inbox/<incoming id>/<n>.part`: the name on
//! disk says nothing about them, so what a received file IS comes from the name recorded when it arrived. The name
//! is the sender's, so it only ever picks from a fixed list (`media_file::media_type`, `image_type`), never a type of
//! its own. Names and paths are private: not logged.
use axum::http::{header, HeaderMap, HeaderValue};
use orgtree_logged::nolog;
use serde_json::json;
use std::path::Path;

/// The incoming message and the file's number in it, for a canonical `path` that is such a file under the canonical
/// `uploads` folder. Anything else (an ordinary upload, a `.part` anywhere else) keeps its own name.
#[nolog]
pub(super) fn part_of(uploads: &Path, path: &Path) -> Option<(String, i32)> {
    if !crate::domain::scope::path_within(&path.to_string_lossy(), &uploads.to_string_lossy()) {
        return None;
    }
    let rest: Vec<String> = path.components().skip(uploads.components().count()).map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
    let [_owner, inbox, id, file] = rest.as_slice() else { return None };
    let number = file.strip_suffix(".part")?;
    if !inbox.eq_ignore_ascii_case("@org-inbox") || number.is_empty() || !number.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some((id.clone(), number.parse().ok()?))
}

/// The name a received file was sent under. The arrival's own record answers; a message that gave up its ID to a
/// verified copy has no such record any more, and its mail still names the file. `paths` are the spellings it may
/// be stored under.
#[nolog]
pub(super) async fn recorded_name(
    client: &impl tokio_postgres::GenericClient, org: i64, part: &(String, i32), paths: &[String],
) -> Result<Option<String>, tokio_postgres::Error> {
    if let Some(row) = client.query_opt("SELECT name FROM ot.net_downloads WHERE incoming_id=$1 AND file_no=$2", &[&part.0, &part.1]).await? {
        return Ok(Some(row.get(0)));
    }
    for path in paths {
        let named = json!([{ "path": path }]);
        let row = client
            .query_opt(
                "SELECT a->>'name' FROM (
                     SELECT attachments FROM ot.org_inbox WHERE org_id=$1 AND attachments @> $2
                     UNION ALL SELECT attachments FROM ot.mail WHERE org_id=$1 AND attachments @> $2) m,
                     jsonb_array_elements(m.attachments) a
                  WHERE a->>'path'=$3 AND a->>'name' IS NOT NULL LIMIT 1",
                &[&org, &named, path],
            )
            .await?;
        if let Some(row) = row {
            return Ok(Some(row.get(0)));
        }
    }
    Ok(None)
}

/// The pictures the desk shows, by name (the renderer's `isImg`).
#[nolog]
fn image_type(name: &str) -> Option<&'static str> {
    match Path::new(name).extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "gif" => Some("image/gif"),
        "webp" => Some("image/webp"),
        "avif" => Some("image/avif"),
        "bmp" => Some("image/bmp"),
        "ico" => Some("image/x-icon"),
        "svg" => Some("image/svg+xml"),
        _ => None,
    }
}

/// The headers of a received file served whole: its own name, and a picture's type so that it shows (an SVG doesn't
/// without one). Everything else stays plain bytes, so nothing a sender attaches opens as a page of this app; an SVG
/// opened by itself is a page, and is sandboxed.
#[nolog]
pub(super) fn describe(headers: &mut HeaderMap, name: &str) {
    let mime = image_type(name).unwrap_or("application/octet-stream");
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(mime));
    headers.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    if mime == "image/svg+xml" {
        headers.insert(
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_static("default-src 'none'; style-src 'unsafe-inline'; img-src data:; sandbox"),
        );
    }
    let disposition = super::scratch_files::disposition(name).replacen("attachment", "inline", 1);
    if let Ok(value) = disposition.parse() {
        headers.insert(header::CONTENT_DISPOSITION, value);
    }
}

#[cfg(test)]
#[path = "received_file_tests.rs"]
mod tests;
