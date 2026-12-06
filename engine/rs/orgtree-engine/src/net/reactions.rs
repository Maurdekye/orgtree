//! Mail hub 2.9.0 message reactions on the wire (feature `reactions`).
//!
//! Pure reaction sync & outbound drain:
//! - Gated strictly on `/healthz` `"reactions"` (Q1-A; zero plain-text fallback on hubs <= 2.8).
//! - Poll (`POST /api/poll` and `/api/stream` `poll` frame) attaches `"reactions": { "<slug>": "<cursor>" }`
//!   only for hubs listing `reactions`.
//! - Inbound snapshots commit atomically with `ot.net_reaction_cursors` in `domain::reactions`.
//! - Outbound `ot.net_pending_reactions` drains to `POST /api/reactions` with `X-Org-Auth`,
//!   handling `200`, `401`, `429` (`Retry-After`), terminal `403`/`404`/`422` (drop + revert),
//!   and `5xx`/network backoff.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use serde_json::{json, Value};

use super::{backed_off, failed, kick, presence, request, request_error, set_registered, succeeded, Part, HTTP};
use crate::domain::reactions::{HubReactionChange, HubReactionItem};
use crate::engine::Engine;

const BOOT_PREFIX: &str = "boot:";

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SentReaction {
    pub org_id: i64,
    pub hub_id: String,
    pub net_slug: String,
    pub asked_cursor: String,
    pub bootstrap: bool,
}

/// A hub reaction-log cursor: digits (at most 18 chars) or empty for start.
#[nolog]
pub(crate) fn valid_cursor(cursor: &str) -> bool {
    cursor.len() <= 18 && cursor.bytes().all(|b| b.is_ascii_digit())
}

/// Decode persisted `ot.net_reaction_cursors.cursor` into `(wire_cursor, bootstrap)`.
/// Absent row => `("", true)`; `"boot:<digits>"` => `("<digits>", true)`; `"<digits>"` => `("<digits>", false)`.
#[nolog]
pub(crate) fn decode_stored_cursor(raw: Option<&str>) -> (String, bool) {
    match raw {
        None => (String::new(), true),
        Some(s) => {
            if let Some(rest) = s.strip_prefix(BOOT_PREFIX) {
                let c = if valid_cursor(rest) { rest.to_string() } else { String::new() };
                (c, true)
            } else {
                let c = if valid_cursor(s) { s.to_string() } else { String::new() };
                (c, false)
            }
        }
    }
}

/// Encode next persisted `ot.net_reaction_cursors.cursor` preserving multi-page silent bootstrap until `more == false`.
#[nolog]
pub(crate) fn encode_stored_cursor(bootstrap: bool, more: bool, cursor: &str) -> String {
    if bootstrap && more {
        format!("{BOOT_PREFIX}{cursor}")
    } else {
        cursor.to_string()
    }
}

/// Parse one hub `reactions.<slug>.changes` array into structured snapshots, ignoring malformed items.
#[nolog]
pub(crate) fn parse_hub_changes(arr: &[Value]) -> Vec<HubReactionChange> {
    let mut out = Vec::with_capacity(arr.len());
    for entry in arr {
        let Some(message_id) = entry["message_id"].as_str().filter(|s| !s.is_empty() && s.len() <= 200) else {
            continue;
        };
        let mut reactions = Vec::new();
        for item in entry["reactions"].as_array().into_iter().flatten() {
            let Some(by) = item["by"].as_str().filter(|s| !s.is_empty() && s.len() <= 128) else {
                continue;
            };
            let Some(emoji) = item["emoji"].as_str().filter(|s| !s.is_empty() && s.len() <= 64) else {
                continue;
            };
            let Some(at) = item["at"].as_str().and_then(crate::util::parse_ts) else {
                continue;
            };
            reactions.push(HubReactionItem {
                by: by.to_string(),
                emoji: emoji.to_string(),
                at,
            });
        }
        out.push(HubReactionChange {
            message_id: message_id.to_string(),
            reactions,
        });
    }
    out
}

/// Parse HTTP 429 `Retry-After` header or JSON `retry_after` seconds, clamped to `1..=300` (default 10).
#[nolog]
pub(crate) fn retry_after_secs(header: Option<&str>, body: &Value) -> u64 {
    let parsed = header
        .and_then(|h| h.trim().parse::<u64>().ok())
        .or_else(|| body["retry_after"].as_u64())
        .unwrap_or(10);
    parsed.clamp(1, 300)
}

/// Exponential backoff in seconds for transient outbound reaction drain errors: 5, 10, 20, 40, 80, 160, 300.
#[nolog]
pub(crate) fn backoff_secs(tries: i32) -> u64 {
    let shift = tries.clamp(0, 8) as u32;
    5u64.saturating_mul(1u64 << shift).min(300)
}

#[nolog]
async fn has_cursor_row(engine: &Engine, org_id: i64, hub_id: &str) -> Result<bool> {
    let c = engine.db.get().await?;
    Ok(c
        .query_opt(
            "SELECT 1 FROM ot.net_reaction_cursors WHERE org_id = $1 AND hub_id = $2",
            &[&org_id, &hub_id],
        )
        .await?
        .is_some())
}

#[nolog]
fn hub_display_label(engine: &Engine, hub_id: &str, addr: Option<&str>) -> String {
    let version = addr.and_then(|a| engine.net.versions.pin().get(a).cloned());
    match version {
        Some(v) => format!("mail hub {hub_id} (Mail hub {})", v.trim_start_matches('v')),
        None => format!("mail hub {hub_id}"),
    }
}

/// Verify that `hub_id` supports Mail hub 2.9.0+ `reactions` (Q1-A).
/// Allows offline queueing when `/healthz` is temporarily unreachable ONLY if this org already holds a
/// persisted cursor row in `ot.net_reaction_cursors` for `hub_id`.
#[logged]
pub(crate) async fn ensure_hub_supports_reactions(engine: &Engine, org_id: i64, hub_id: &str) -> Result<()> {
    if super::offline() {
        crate::refuse!(Unprocessable, "network mail (@net:) is paused for this run (the engine started in safe start)");
    }
    let addr = {
        let parts = engine.net.parts.load_full();
        parts
            .iter()
            .find(|p| p.org_id == org_id)
            .and_then(|p| p.hubs.iter().find(|(h, _)| h == hub_id).map(|(_, a)| a.clone()))
    };
    let label = hub_display_label(engine, hub_id, addr.as_deref());

    if let Some(addr) = addr {
        match presence::hub_features_known(engine, org_id, hub_id, &addr).await {
            Some(f) if f.reactions => return Ok(()),
            Some(_) => crate::refuse!(
                Unprocessable,
                "{label} does not support reactions (reactions require Mail hub 2.9.0 or later)"
            ),
            None => {
                if has_cursor_row(engine, org_id, hub_id).await? {
                    return Ok(());
                }
                crate::refuse!(
                    Unprocessable,
                    "{label} could not be reached to confirm reactions support (reactions require Mail hub 2.9.0 or later)"
                );
            }
        }
    }

    match engine.net.presence.features_read(org_id, hub_id) {
        Some(f) if f.reactions => Ok(()),
        Some(_) => crate::refuse!(
            Unprocessable,
            "{label} does not support reactions (reactions require Mail hub 2.9.0 or later)"
        ),
        None => {
            if has_cursor_row(engine, org_id, hub_id).await? {
                return Ok(());
            }
            crate::refuse!(
                Unprocessable,
                "{label} is not connected or does not support reactions (reactions require Mail hub 2.9.0 or later)"
            );
        }
    }
}

/// Attach `"reactions": { "<net_slug>": "<cursor>" }` to a poll request body when the hub advertises
/// `"reactions"` on `/healthz`. Older hubs receive the exact unchanged poll body.
#[logged]
pub(crate) async fn attach_poll(
    engine: &Engine,
    members: &[(Part, String)],
    addr: &str,
    ask: &mut Option<Value>,
    sent_threads: &[(i64, String)],
    refused: &HashSet<i64>,
) -> Vec<SentReaction> {
    let Some((first, first_hid)) = members.first() else {
        return Vec::new();
    };
    let Some(features) = presence::hub_features_known(engine, first.org_id, first_hid, addr).await else {
        return Vec::new();
    };
    if !features.reactions {
        return Vec::new();
    }

    let who: Vec<&(Part, String)> = if !sent_threads.is_empty() {
        members
            .iter()
            .filter(|(p, _)| sent_threads.iter().any(|(oid, _)| *oid == p.org_id))
            .collect()
    } else {
        members.iter().filter(|(p, _)| !refused.contains(&p.org_id)).collect()
    };
    if who.is_empty() {
        return Vec::new();
    }

    let org_ids: Vec<i64> = who.iter().map(|(p, _)| p.org_id).collect();
    let stored: HashMap<(i64, String), String> = match engine.db.get().await {
        Ok(c) => match c
            .query(
                "SELECT org_id, hub_id, cursor FROM ot.net_reaction_cursors WHERE org_id = ANY($1)",
                &[&org_ids],
            )
            .await
        {
            Ok(rows) => rows
                .into_iter()
                .map(|r| ((r.get::<_, i64>(0), r.get::<_, String>(1)), r.get::<_, String>(2)))
                .collect(),
            Err(e) => {
                tracing::warn!(hub = %addr, error = %format!("{e:#}"), "reaction cursors could not be read");
                return Vec::new();
            }
        },
        Err(e) => {
            tracing::warn!(hub = %addr, error = %format!("{e:#}"), "db unavailable for reaction cursors");
            return Vec::new();
        }
    };

    let mut rmap = serde_json::Map::new();
    let mut sent = Vec::with_capacity(who.len());
    for (p, hid) in who {
        let raw = stored.get(&(p.org_id, hid.clone())).map(String::as_str);
        let (cursor, bootstrap) = decode_stored_cursor(raw);
        rmap.insert(p.net_slug.clone(), json!(cursor));
        sent.push(SentReaction {
            org_id: p.org_id,
            hub_id: hid.clone(),
            net_slug: p.net_slug.clone(),
            asked_cursor: cursor,
            bootstrap,
        });
    }

    match ask {
        Some(Value::Object(obj)) => {
            obj.insert("reactions".into(), Value::Object(rmap));
        }
        _ => {
            *ask = Some(json!({ "reactions": rmap, "client_kinds": true }));
        }
    }
    sent
}

/// On re-registration (e.g. after 401 / rebuilt hub), rewind any existing live cursor to `""` without
/// deleting the row so previously-bootstrapped orgs stay non-bootstrap and `ot.mail_reaction_state`
/// prevents double-wakes while genuinely new reactions still wake.
#[logged]
pub(crate) async fn registered(engine: &Engine, org_id: i64, hub_id: &str) {
    let done = async {
        engine
            .db
            .get()
            .await?
            .execute(
                "UPDATE ot.net_reaction_cursors SET cursor = '' WHERE org_id = $1 AND hub_id = $2",
                &[&org_id, &hub_id],
            )
            .await?;
        Ok::<(), anyhow::Error>(())
    }
    .await;
    if let Err(e) = done {
        tracing::warn!(org_id, hub = %hub_id, error = %format!("{e:#}"), "reaction cursor could not be reset on register");
    }
}

/// Apply one poll answer's `reactions` block (MUST run AFTER inbound `messages` are stored).
/// Returns `true` if any member has `more == true` and should poll again immediately.
#[logged]
pub(crate) async fn heard(
    engine: &Arc<Engine>,
    _members: &[(Part, String)],
    data: &Value,
    sent: &[SentReaction],
) -> bool {
    let mut more = false;
    for s in sent {
        let news = &data["reactions"][s.net_slug.as_str()];
        let Some(cursor) = news["cursor"].as_str().filter(|c| valid_cursor(c)) else {
            continue;
        };
        let changes = news["changes"]
            .as_array()
            .map(|a| parse_hub_changes(a))
            .unwrap_or_default();
        let reset = news["reset"] == true;
        let again = news["more"] == true && cursor != s.asked_cursor.as_str();
        if !changes.is_empty() || s.bootstrap || reset || cursor != s.asked_cursor.as_str() {
            match crate::domain::reactions::apply_hub_reaction_page(
                engine,
                s.org_id,
                &s.hub_id,
                &s.net_slug,
                &changes,
                cursor,
                s.bootstrap,
                again,
            )
            .await
            {
                Ok(()) => {
                    more |= again;
                }
                Err(e) => {
                    tracing::warn!(
                        org_id = s.org_id,
                        hub = %s.hub_id,
                        error = %format!("{e:#}"),
                        "hub reaction page could not be stored"
                    );
                }
            }
        }
    }
    more
}

#[nolog]
async fn bump_pending(engine: &Engine, pending_id: i64, wait_s: u64, err: &str) {
    if let Ok(c) = engine.db.get().await {
        let secs = wait_s as f64;
        let _ = c
            .execute(
                "UPDATE ot.net_pending_reactions
                    SET tries = tries + 1,
                        last_err = $2,
                        next_at = now() + make_interval(secs => $3)
                  WHERE id = $1",
                &[&pending_id, &err, &secs],
            )
            .await;
    }
}

/// Drain ready rows from `ot.net_pending_reactions` to `POST /api/reactions`.
#[logged]
pub(crate) async fn drain(engine: &Arc<Engine>, parts: &[Part]) {
    if parts.is_empty() {
        return;
    }
    let ids: Vec<i64> = parts.iter().map(|p| p.org_id).collect();
    let rows = match engine.db.get().await {
        Ok(c) => match c
            .query(
                "SELECT id, org_id, org_inbox_uid, net_id, hub_id, emoji, op, tries
                   FROM ot.net_pending_reactions
                  WHERE org_id = ANY($1) AND next_at <= now()
                  ORDER BY id
                  LIMIT 100",
                &[&ids],
            )
            .await
        {
            Ok(r) => r,
            Err(e) => {
                tracing::warn!(error = %format!("{e:#}"), "could not read pending hub reactions");
                return;
            }
        },
        Err(_) => return,
    };

    for r in rows {
        let pending_id: i64 = r.get(0);
        let org_id: i64 = r.get(1);
        let org_inbox_uid: String = r.get(2);
        let net_id: String = r.get(3);
        let hub_id: String = r.get(4);
        let emoji: String = r.get(5);
        let op: String = r.get(6);
        let tries: i32 = r.get(7);

        let Some(p) = parts.iter().find(|p| p.org_id == org_id) else { continue };
        let Some((_, addr)) = p.hubs.iter().find(|(h, _)| h == &hub_id) else { continue };
        if !p.registered.contains(&hub_id) || backed_off(engine, addr) {
            continue;
        }

        if let Some(f) = presence::hub_features_known(engine, org_id, &hub_id, addr).await {
            if !f.reactions {
                tracing::warn!(org = %p.slug, hub = %hub_id, "hub no longer advertises reactions; reverting pending reaction");
                let _ = crate::domain::reactions::revert_outbound_add(engine, pending_id, org_id, &org_inbox_uid, &emoji, &op).await;
                continue;
            }
        }

        let payload = json!({
            "message_id": net_id,
            "emoji": emoji,
            "op": op,
            "slug": p.net_slug,
        });
        let res = request(
            engine,
            &[org_id],
            HTTP.post(format!("{addr}/api/reactions"))
                .timeout(Duration::from_secs(10))
                .header("X-Org-Auth", p.auth())
                .json(&payload),
        )
        .await;

        match res {
            Ok(resp) if resp.status().is_success() => {
                if let Ok(c) = engine.db.get().await {
                    // Delete ONLY if the queued op still matches what we sent; an intervening local
                    // toggle updates `op` in place and stays queued for the next pass.
                    let _ = c
                        .execute(
                            "DELETE FROM ot.net_pending_reactions WHERE id = $1 AND op = $2",
                            &[&pending_id, &op],
                        )
                        .await;
                }
                succeeded(engine, addr);
            }
            Ok(resp) if resp.status().as_u16() == 401 => {
                let _ = set_registered(engine, org_id, &hub_id, None).await;
                bump_pending(engine, pending_id, 5, "HTTP 401").await;
                kick(engine);
            }
            Ok(resp) if resp.status().as_u16() == 429 => {
                let hdr = resp
                    .headers()
                    .get("retry-after")
                    .and_then(|v| v.to_str().ok())
                    .map(str::to_string);
                let body = resp.json::<Value>().await.unwrap_or(Value::Null);
                let wait = retry_after_secs(hdr.as_deref(), &body);
                bump_pending(engine, pending_id, wait, "rate limited (HTTP 429)").await;
            }
            Ok(resp) if matches!(resp.status().as_u16(), 403 | 404 | 422) => {
                let code = resp.status().as_u16();
                let body = resp.json::<Value>().await.unwrap_or(Value::Null);
                let detail = body["detail"].as_str().unwrap_or("");
                tracing::warn!(
                    org = %p.slug,
                    hub = %hub_id,
                    status = code,
                    detail = %crate::util::gist(detail, 160),
                    "hub terminally refused reaction; dropping pending op and reverting optimistic add"
                );
                let _ = crate::domain::reactions::revert_outbound_add(engine, pending_id, org_id, &org_inbox_uid, &emoji, &op).await;
            }
            Ok(resp) => {
                let code = resp.status().as_u16();
                let wait = backoff_secs(tries);
                bump_pending(engine, pending_id, wait, &format!("HTTP {code}")).await;
            }
            Err(e) => {
                failed(engine, addr);
                let wait = backoff_secs(tries);
                bump_pending(engine, pending_id, wait, &request_error(&e)).await;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    #[nolog]
    fn cursor_codec_and_parse_changes() {
        assert!(valid_cursor(""));
        assert!(valid_cursor("0"));
        assert!(valid_cursor("123456789012345678"));
        assert!(!valid_cursor("1234567890123456789"));
        assert!(!valid_cursor("abc"));
        assert!(!valid_cursor("boot:42"));

        assert_eq!(decode_stored_cursor(None), ("".into(), true));
        assert_eq!(decode_stored_cursor(Some("boot:")), ("".into(), true));
        assert_eq!(decode_stored_cursor(Some("boot:500")), ("500".into(), true));
        assert_eq!(decode_stored_cursor(Some("42")), ("42".into(), false));
        assert_eq!(decode_stored_cursor(Some("")), ("".into(), false));

        assert_eq!(encode_stored_cursor(true, true, "500"), "boot:500");
        assert_eq!(encode_stored_cursor(true, false, "820"), "820");
        assert_eq!(encode_stored_cursor(false, true, "99"), "99");
        assert_eq!(encode_stored_cursor(false, false, "99"), "99");

        let parsed = parse_hub_changes(&[
            json!({
                "message_id": "m1",
                "reactions": [
                    { "by": "alice.3f9c2a", "emoji": "❤", "at": "2026-12-06T14:00:00.000Z" },
                    { "by": "", "emoji": "👍", "at": "2026-12-06T14:00:01.000Z" },
                    { "by": "bob.1", "emoji": "👍", "at": "not-a-date" }
                ]
            }),
            json!({ "message_id": "m2", "reactions": [] }),
            json!({ "reactions": [] }),
        ]);
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].message_id, "m1");
        assert_eq!(parsed[0].reactions.len(), 1);
        assert_eq!(parsed[0].reactions[0].by, "alice.3f9c2a");
        assert_eq!(parsed[0].reactions[0].emoji, "❤");
        assert_eq!(parsed[1].message_id, "m2");
        assert!(parsed[1].reactions.is_empty());
    }

    #[test]
    #[nolog]
    fn retry_after_and_backoff_bounds() {
        assert_eq!(retry_after_secs(Some("12"), &json!({})), 12);
        assert_eq!(retry_after_secs(Some("0"), &json!({})), 1);
        assert_eq!(retry_after_secs(Some("999"), &json!({})), 300);
        assert_eq!(retry_after_secs(None, &json!({ "retry_after": 7 })), 7);
        assert_eq!(retry_after_secs(None, &json!({})), 10);

        assert_eq!(backoff_secs(0), 5);
        assert_eq!(backoff_secs(1), 10);
        assert_eq!(backoff_secs(2), 20);
        assert_eq!(backoff_secs(3), 40);
        assert_eq!(backoff_secs(4), 80);
        assert_eq!(backoff_secs(10), 300);
    }
}
