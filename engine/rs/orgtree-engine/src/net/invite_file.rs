//! Shareable `.mailhub-invite` file parser and hub-list upsert helpers
//! (Orgtree 4.13.0, Mail hub 2.10.1; docket
//! `secure-hubs-one-step-invite-files-open-the-file-t`).
//!
//! All functions that touch raw invite files or invite codes are `#[nolog]`,
//! and [`ParsedInviteFile`] redacts `invite` in `Debug`.

use serde_json::{json, Value};

use crate::net::{assign_hub_ids, tokens};

pub const INVITE_FILE_FORMAT: &str = "orgtree-mailhub-invite";
pub const INVITE_FILE_VERSION: u64 = 1;
pub const INVITE_FILE_MAX_BYTES: usize = 16 * 1024;
pub const INVITE_FILE_MAX_HUBS: usize = 8;
pub const INVITE_FILE_MAX_URL_LEN: usize = 255;
pub const INVITE_CODE_MAX_LEN: usize = 256;

/// Parsed `.mailhub-invite` v1 file (or legacy 2.10.0 `invite create --json` output).
#[derive(Clone, PartialEq, Eq)]
pub struct ParsedInviteFile {
    /// Ordered hub URLs embedded by the operator; empty when address-less.
    pub hubs: Vec<String>,
    /// Short-lived secret invite code (`mhi1_...`), redacted in `Debug`.
    pub invite: String,
    pub hub_name: Option<String>,
    pub hub_id: Option<String>,
    pub label: Option<String>,
    pub expires_at: Option<String>,
    pub legacy_admin_json: bool,
}

impl std::fmt::Debug for ParsedInviteFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ParsedInviteFile")
            .field("hubs", &self.hubs)
            .field("invite", &"*****")
            .field("hub_name", &self.hub_name)
            .field("hub_id", &self.hub_id)
            .field("label", &self.label)
            .field("expires_at", &self.expires_at)
            .field("legacy_admin_json", &self.legacy_admin_json)
            .finish()
    }
}

#[nolog]
fn opt_str(obj: &serde_json::Map<String, Value>, key: &str) -> Result<Option<String>, String> {
    match obj.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => {
            let t = s.trim();
            Ok((!t.is_empty()).then(|| t.to_string()))
        }
        Some(_) => Err(format!("Invite file field '{key}' must be a string.")),
    }
}

#[nolog]
fn validate_invite_code(raw: &str) -> Result<String, String> {
    let s = raw.trim();
    if !s.starts_with("mhi1_")
        || s.len() <= "mhi1_".len()
        || s.len() > INVITE_CODE_MAX_LEN
        || !s.bytes().all(|b| b.is_ascii_graphic())
    {
        return Err("Invite file is missing a valid mhi1_… invite code.".into());
    }
    Ok(s.to_string())
}

#[nolog]
fn validate_hub_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > INVITE_FILE_MAX_URL_LEN {
        return Err(format!("Hub URL must be 1–{INVITE_FILE_MAX_URL_LEN} characters."));
    }
    if trimmed.bytes().any(|b| b.is_ascii_whitespace() || b.is_ascii_control()) {
        return Err("Hub URL must not contain whitespace or control characters.".into());
    }
    let parsed = reqwest::Url::parse(trimmed)
        .map_err(|_| format!("Invalid hub URL in invite file: {trimmed:?}."))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(format!("Hub URL must use http:// or https://, got {:?}.", parsed.scheme()));
    }
    if parsed.host_str().is_none_or(str::is_empty) {
        return Err("Hub URL in invite file has no host.".into());
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("Hub URL in invite file must not embed credentials.".into());
    }
    if parsed.query().is_some() || parsed.fragment().is_some() {
        return Err("Hub URL in invite file must not include a query or fragment.".into());
    }
    let normalized = parsed.as_str().trim_end_matches('/').to_string();
    if normalized.len() > INVITE_FILE_MAX_URL_LEN {
        return Err(format!("Hub URL must be at most {INVITE_FILE_MAX_URL_LEN} characters."));
    }
    Ok(normalized)
}

#[nolog]
pub fn parse_invite_file_value(val: &Value) -> Result<ParsedInviteFile, String> {
    let obj = val
        .as_object()
        .ok_or_else(|| "Invite file must be a JSON object.".to_string())?;

    let legacy_admin_json = match obj.get("format") {
        Some(Value::String(fmt)) => {
            if fmt != INVITE_FILE_FORMAT {
                return Err(format!("Unsupported invite file format {fmt:?}."));
            }
            let ver = obj
                .get("version")
                .and_then(Value::as_u64)
                .ok_or_else(|| "Invite file is missing a numeric version.".to_string())?;
            if ver > INVITE_FILE_VERSION {
                return Err(format!(
                    "This invite file uses newer version {ver} — update Orgtree to open it."
                ));
            }
            if ver < 1 {
                return Err(format!("Invalid invite file version {ver}."));
            }
            false
        }
        Some(_) => return Err("Invite file 'format' must be a string.".into()),
        None => {
            if obj.contains_key("version") {
                return Err("Invite file has 'version' without 'format'.".into());
            }
            true
        }
    };

    let raw_invite = obj
        .get("invite")
        .and_then(Value::as_str)
        .ok_or_else(|| "Invite file is missing an 'invite' code.".to_string())?;
    let invite = validate_invite_code(raw_invite)?;

    let mut hubs = Vec::new();
    if !legacy_admin_json {
        if let Some(hubs_val) = obj.get("hubs") {
            if !hubs_val.is_null() {
                let arr = hubs_val
                    .as_array()
                    .ok_or_else(|| "Invite file 'hubs' must be an array of URLs.".to_string())?;
                for item in arr {
                    let s = item
                        .as_str()
                        .ok_or_else(|| "Each entry in 'hubs' must be a URL string.".to_string())?;
                    let u = validate_hub_url(s)?;
                    if !hubs.contains(&u) {
                        if hubs.len() >= INVITE_FILE_MAX_HUBS {
                            return Err(format!(
                                "Invite file may contain at most {INVITE_FILE_MAX_HUBS} hub addresses."
                            ));
                        }
                        hubs.push(u);
                    }
                }
            }
        } else if let Some(single) = obj.get("hub").and_then(Value::as_str) {
            if !single.trim().is_empty() {
                hubs.push(validate_hub_url(single)?);
            }
        }
    }

    Ok(ParsedInviteFile {
        hubs,
        invite,
        hub_name: if legacy_admin_json { None } else { opt_str(obj, "hub_name")? },
        hub_id: if legacy_admin_json { None } else { opt_str(obj, "hub_id")? },
        label: opt_str(obj, "label")?,
        expires_at: opt_str(obj, "expires_at")?,
        legacy_admin_json,
    })
}

#[nolog]
pub fn parse_invite_file_bytes(bytes: &[u8]) -> Result<ParsedInviteFile, String> {
    if bytes.len() > INVITE_FILE_MAX_BYTES {
        return Err(format!(
            "Invite file is too large (maximum {} KiB).",
            INVITE_FILE_MAX_BYTES / 1024
        ));
    }
    let text = std::str::from_utf8(bytes)
        .map_err(|_| "Invite file is not valid UTF-8 text.".to_string())?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let val: Value = serde_json::from_str(text)
        .map_err(|_| "Invite file is not valid JSON.".to_string())?;
    parse_invite_file_value(&val)
}

/// Parse the HTTP body of `POST /api/orgs/{slug}/net/accept-invite`.
///
/// Accepts EITHER:
/// - raw `.mailhub-invite` / legacy `--json` file content directly (so headless
///   operators can `curl --data-binary @invite.mailhub-invite`), OR
/// - a wrapper object `{ "content": "<raw file json>", "hub_address"?: "<url>", "label"?: "<label>" }`.
#[nolog]
pub fn parse_accept_request(
    bytes: &[u8],
    query_hub: Option<&str>,
) -> Result<(ParsedInviteFile, Option<String>, Option<String>), String> {
    if bytes.len() > INVITE_FILE_MAX_BYTES * 2 {
        return Err("Request body is too large for an invite file.".into());
    }
    let text = std::str::from_utf8(bytes)
        .map_err(|_| "Request body is not valid UTF-8.".to_string())?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let val: Value = serde_json::from_str(text)
        .map_err(|_| "Invite file is not valid JSON.".to_string())?;
    let obj = val
        .as_object()
        .ok_or_else(|| "Invite request body must be a JSON object.".to_string())?;

    if let Some(content) = obj.get("content").and_then(Value::as_str) {
        let parsed = parse_invite_file_bytes(content.as_bytes())?;
        let hub_override = opt_str(obj, "hub_address")?
            .or_else(|| query_hub.map(str::trim).filter(|s| !s.is_empty()).map(str::to_string));
        let label = opt_str(obj, "label")?;
        return Ok((parsed, hub_override, label));
    }

    if bytes.len() > INVITE_FILE_MAX_BYTES {
        return Err(format!(
            "Invite file is too large (maximum {} KiB).",
            INVITE_FILE_MAX_BYTES / 1024
        ));
    }
    let parsed = parse_invite_file_value(&val)?;
    let hub_override = query_hub
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    Ok((parsed, hub_override, None))
}

/// Upsert `canonical` into an organization's `net.hubs` array without creating
/// duplicates: matches by canonical URL, preserves `id == "local"` untouched,
/// re-enables a disabled matching row, and assigns an id for a newly added hub.
/// Returns `(next_hubs, already_connected, reenabled)`.
#[nolog]
pub fn upsert_org_hub(existing: Option<&Value>, canonical: &str) -> (Vec<Value>, bool, bool) {
    let target = tokens::canonical_url(canonical);
    let mut hubs: Vec<Value> = existing
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();

    for entry in hubs.iter_mut() {
        let Some(obj) = entry.as_object_mut() else { continue };
        let is_local = obj.get("id").and_then(Value::as_str) == Some(crate::net::LOCAL_HUB_ID);
        if is_local {
            continue;
        }
        let addr = obj.get("address").and_then(Value::as_str).unwrap_or("");
        if !addr.is_empty() && tokens::canonical_url(addr) == target {
            let was_enabled = obj.get("enabled").and_then(Value::as_bool).unwrap_or(true);
            obj.insert("enabled".into(), json!(true));
            return (hubs, true, !was_enabled);
        }
    }

    hubs.push(json!({ "address": target, "enabled": true }));
    let mut arr = Value::Array(hubs);
    assign_hub_ids(&mut arr);
    let out = match arr {
        Value::Array(v) => v,
        _ => Vec::new(),
    };
    (out, false, false)
}
