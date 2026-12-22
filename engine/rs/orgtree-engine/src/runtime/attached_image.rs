//! Which of a message's attachments is a picture the agent can be shown. By the file's extension, as ever; but a file
//! that came through a mail hub is kept as `@org-inbox/<incoming id>/<n>.part` (net/incoming.rs), so for one of those
//! the name it was sent under says it is a picture and its own first bytes have to agree. The name is the sender's
//! and proves nothing: a file that only claims to be a picture stays a file.
use std::io::Read;
use std::path::Path;

use orgtree_logged::nolog;
use serde_json::Value;

/// What an agent is shown: the same four formats in every program.
#[nolog]
fn by_extension(name: &str) -> Option<&'static str> {
    match Path::new(name).extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "gif" => Some("image/gif"),
        "webp" => Some("image/webp"),
        _ => None,
    }
}

#[nolog]
fn by_content(path: &Path) -> Option<&'static str> {
    let mut head = Vec::with_capacity(12);
    std::fs::File::open(path).ok()?.take(12).read_to_end(&mut head).ok()?;
    match head.as_slice() {
        [0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n', ..] => Some("image/png"),
        [0xff, 0xd8, 0xff, ..] => Some("image/jpeg"),
        [b'G', b'I', b'F', b'8', b'7' | b'9', b'a', ..] => Some("image/gif"),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P'] => Some("image/webp"),
        _ => None,
    }
}

/// `<...>/@org-inbox/<incoming id>/<n>.part`.
#[nolog]
fn received_part(path: &Path) -> bool {
    path.extension().is_some_and(|e| e == "part")
        && path.file_stem().is_some_and(|s| s.to_string_lossy().bytes().all(|b| b.is_ascii_digit()))
        && path.parent().and_then(Path::parent).and_then(Path::file_name).is_some_and(|n| n.eq_ignore_ascii_case("@org-inbox"))
}

/// The name a file received through a mail hub was sent under, when its path doesn't have it.
#[nolog]
pub(crate) fn sent_name(attachment: &Value) -> Option<&str> {
    let path = attachment.get("path").and_then(Value::as_str)?;
    received_part(Path::new(path)).then(|| attachment.get("name").and_then(Value::as_str)).flatten()
}

/// The picture's media type, or None for any other file.
#[nolog]
pub(crate) fn media_type(attachment: &Value) -> Option<&'static str> {
    let path = attachment.get("path").and_then(Value::as_str)?;
    match sent_name(attachment) {
        Some(name) => by_extension(name).and_then(|_| by_content(Path::new(path))),
        None => by_extension(path),
    }
}

/// A picture small enough to be put into a context (the actor's limit for every program).
#[nolog]
pub(crate) fn loadable(attachment: &Value) -> bool {
    media_type(attachment).is_some()
        && attachment.get("path").and_then(Value::as_str).and_then(|p| std::fs::metadata(p).ok()).is_some_and(|m| m.len() < 5 * 1024 * 1024)
}

/// The pictures among one message's attachments, as (path, media type).
#[nolog]
pub(crate) fn pictures(attachments: &Value) -> Vec<(String, &'static str)> {
    attachments
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|a| Some((a.get("path").and_then(Value::as_str)?.to_string(), media_type(a)?)))
        .collect()
}
