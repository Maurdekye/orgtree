//! Extract exactly the local direct fact. A peer-reported route is not
//! evidence that this installation fetched mail from that other endpoint.
use super::*;
use orgtree_mailhub_routing::wire::{valid_route_id, Content, FileDigest};

#[nolog]
fn hex_string(s: &str, n: usize) -> bool {
    s.len() == n && s.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

#[nolog]
fn optional<'a>(m: &'a Value, key: &str) -> Result<Option<&'a str>> {
    match m.get(key) {
        Some(Value::String(s)) => Ok(Some(s.as_str())),
        None | Some(Value::Null) => Ok(None),
        _ => anyhow::bail!("bad optional copy field"),
    }
}

#[nolog]
pub(super) fn owner<'a>(roster: &'a [Value], slug: &str) -> Result<&'a str> {
    ensure!(
        !slug.is_empty()
            && slug.len() <= 128
            && slug.as_bytes()[0].is_ascii_alphanumeric()
            && slug
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._-".contains(&b))
    );
    let mut matches = roster.iter().filter(|entry| entry["slug"] == slug);
    let value = text(matches.next().context("absent roster entry")?, "picture_owner")?;
    ensure!(matches.next().is_none() && hex_string(value, 64));
    Ok(value)
}

#[nolog]
fn opaque<'a>(m: &'a Value) -> Result<Option<&'a str>> {
    let id = optional(m, "thread_id")?;
    match optional(m, "thread")? {
        Some(name) => {
            ensure!(crate::domain::hub_threads::valid_name(name) && m["conversation"] == format!("thread:{name}"));
            ensure!(id == Some(name) && i64::try_from(decimal(&m["thread_ref"])?).is_ok());
            Ok(None)
        }
        None => {
            ensure!(m["conversation"] == "main" && m.get("thread_ref").is_none());
            Ok(id)
        }
    }
}

#[nolog]
fn files(m: &Value) -> Result<Vec<FileDigest<'_>>> {
    let list = m["attachments"].as_array().context("missing attachment list")?;
    ensure!(list.len() <= 10);
    let mut handles = HashMap::new();
    let mut descriptors = Vec::with_capacity(list.len());
    for file in list {
        let id = text(file, "id")?;
        let name = text(file, "name")?;
        let hash = text(file, "sha256")?;
        let bytes = file["bytes"].as_u64().context("missing file size")?;
        ensure!(hex_string(id, 32) && hex_string(hash, 64) && !name.contains('\0'));
        let tuple = (name, bytes, hash);
        ensure!(handles.insert(id, tuple).is_none_or(|old| old == tuple));
        descriptors.push(FileDigest {
            name,
            bytes,
            sha256: hash,
        });
    }
    Ok(descriptors)
}

pub(super) struct Direct<'a> {
    pub fact: &'a Value,
    pub accepted: chrono::DateTime<chrono::Utc>,
    pub external: Option<u64>,
}

#[nolog]
pub(super) fn inspect<'a>(
    keys: &trust::Keys,
    limit: u64,
    recipient: &str,
    recipient_owner: &str,
    roster: &[Value],
    m: &'a Value,
) -> Result<Direct<'a>> {
    ensure!(m["to"] == recipient && owner(roster, recipient)? == recipient_owner);
    let sender = owner(roster, text(m, "from")?)?;
    ensure!(valid_route_id(text(m, "id")?) && hex_string(text(m, "content_digest")?, 64));
    let manifest = &m["route_facts"];
    decimal(&manifest["generation"])?;
    ensure!(manifest["settled"].is_boolean() && canonical(manifest).is_ok_and(|encoded| encoded.len() <= 65536));
    let local = keys.instance.to_string();
    let mut facts = manifest["facts"]
        .as_array()
        .context("no route facts")?
        .iter()
        .filter(|v| v["hub_id"] == local);
    let fact = facts.next().context("no local acceptance")?;
    ensure!(
        facts.next().is_none()
            && fact["id"] == m["id"]
            && fact["from_owner"] == sender
            && fact["to_owner"] == recipient_owner
            && fact["content_digest"] == m["content_digest"]
            && fact["accepted_at"] == m["received_at"]
    );
    let accepted = keys.direct(fact)?;
    opaque(m)?;
    text(m, "sent_at")?;
    optional(m, "kind")?;
    optional(m, "reply_to")?;
    ensure!(m["meta"].is_null() || m["meta"].is_object());
    let inline = m["body"].as_str().context("missing body or preview")?;
    ensure!(!inline.contains('\0'));
    let external = m
        .get("body_bytes")
        .map(|v| v.as_u64().filter(|n| *n > 0).context("bad body length"))
        .transpose()?;
    let total = files(m)?
        .iter()
        .try_fold(external.unwrap_or(inline.len() as u64), |n, f| n.checked_add(f.bytes))
        .context("byte count overflow")?;
    ensure!(total <= limit && limit < (1u64 << 53));
    Ok(Direct {
        fact,
        accepted,
        external,
    })
}

// All names and hashes come from the observed holder. The caller must
// independently hash all ordered payload bytes before retaining this proof.
#[nolog]
pub(super) fn check_digest(m: &Value, fact: &Value, body_hash: &str) -> Result<()> {
    let descriptors = files(m)?;
    let digest = Content {
        from_owner: text(fact, "from_owner")?,
        to_owner: text(fact, "to_owner")?,
        conversation: text(m, "conversation")?,
        id: text(m, "id")?,
        kind: optional(m, "kind")?,
        sent_at: text(m, "sent_at")?,
        thread_id: opaque(m)?,
        reply_to: optional(m, "reply_to")?,
        meta: &m["meta"],
        body_sha256: body_hash,
        files: &descriptors,
    }
    .digest()
    .map_err(|_| anyhow::anyhow!("invalid content projection"))?;
    ensure!(
        fact["id"] == m["id"] && fact["content_digest"] == digest && m["content_digest"] == digest,
        "copy content differs from direct acceptance"
    );
    Ok(())
}

#[nolog]
pub(super) fn project(m: &Value, body: &str) -> Result<Value> {
    let mut kept = Map::new();
    for key in [
        "id",
        "from",
        "to",
        "kind",
        "sent_at",
        "received_at",
        "thread",
        "thread_id",
        "thread_ref",
        "reply_to",
        "meta",
        "body_bytes",
        "conversation",
        "content_digest",
    ] {
        if let Some(value) = m.get(key) {
            kept.insert(key.to_owned(), value.clone());
        }
    }
    kept.insert("body".into(), Value::from(body));
    let attachments = m["attachments"]
        .as_array()
        .context("missing list")?
        .iter()
        .map(|f| json!({"id": f["id"], "name": f["name"], "bytes": f["bytes"], "sha256": f["sha256"]}))
        .collect();
    kept.insert("attachments".into(), Value::Array(attachments));
    let projected = Value::Object(kept);
    canonical(&projected).map_err(|_| anyhow::anyhow!("invalid copy fields"))?;
    Ok(projected)
}
