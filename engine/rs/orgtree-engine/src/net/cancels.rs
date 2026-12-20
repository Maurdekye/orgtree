//! Mail hub 2.9.0 cancel-aware polling on the wire (feature `cancel_send`).
//!
//! When a connected hub advertises `"cancel_send"` on `/healthz`, Orgtree's
//! poller (both HTTP `POST /api/poll` and WebSocket `/api/stream` `poll`
//! frames) includes `"cancels": { "<net_slug>": "<cursor>" }` and sends
//! `"cancel_send": true` on `POST /api/ack`. That tells the hub to leave
//! `messages.polled_at` unset so senders can unsend unread messages to this
//! org until an agent actually consumes the mail and Orgtree sends its
//! `"read"` receipt. Any cancel tombstones returned in `cancels.<slug>.ids`
//! remove unread local copies and staged downloads via
//! `domain::orginbox::cancel_inbound`.
//!
//! Cursors live in `ot.orgs.net->'cancel_cursors'->hub_id` (no schema
//! migration needed) and clear when an org re-registers on that hub.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use serde_json::{json, Value};

use super::{presence, Part};
use crate::engine::Engine;

/// Bounded wait for a synchronous pre-delivery read claim on the hub
/// (@coordinator-opus ruling m5e1d2e5e2994): availability wins after ~3 s.
pub(crate) const READ_CLAIM_TIMEOUT: Duration = Duration::from_secs(3);

/// Outcome of a synchronous pre-delivery hub read claim for one `(net_id, net_hub)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ClaimOutcome {
    /// Hub recorded `read_at` atomically (or already had `read_at`, or an older hub returned 2xx).
    Claimed,
    /// Hub confirmed the sender already cancelled this message; withdraw locally without reading.
    Cancelled,
    /// Message no longer exists on the hub (not a cancelled tombstone for this org); allow local read.
    NotFound,
    /// Hub could not be reached within `READ_CLAIM_TIMEOUT` (or returned error/offline).
    /// Availability wins: deliver locally, log the outage limit, and retry async read receipt.
    Unreachable,
}

/// Synchronously claim `"read"` on the originating hub(s) BEFORE copying a hub
/// message into an agent turn or tool read result. Never called while holding a
/// database transaction or row lock.
#[logged]
pub(crate) async fn claim_reads(
    engine: &Engine,
    org_id: i64,
    items: &[(String, String)],
    part: Option<Part>,
    tracked: &HashMap<(String, String), CancelOrigin>,
) -> HashMap<(String, String), ClaimOutcome> {
    let mut by_hub: HashMap<String, Vec<String>> = HashMap::new();
    let mut seen: HashSet<(String, String)> = HashSet::new();
    for (mid, hid) in items {
        if mid.is_empty() || hid.is_empty() {
            continue;
        }
        if seen.insert((mid.clone(), hid.clone())) {
            by_hub.entry(hid.clone()).or_default().push(mid.clone());
        }
    }
    if by_hub.is_empty() {
        return HashMap::new();
    }

    let mark_all_unreachable = |reason: &str, by_hub: &HashMap<String, Vec<String>>| {
        let mut out = HashMap::new();
        for (hid, mids) in by_hub {
            tracing::warn!(
                org_id,
                hub = %hid,
                net_ids = ?mids,
                reason,
                "hub read claim unreachable; delivering locally for availability and queuing read retry (an unsend during an outage may report success and the hub will keep the late read)"
            );
            for mid in mids {
                out.insert((mid.clone(), hid.clone()), ClaimOutcome::Unreachable);
            }
        }
        out
    };

    if super::offline() {
        return mark_all_unreachable("network mail offline", &by_hub);
    }
    let Some(part) = part else {
        return mark_all_unreachable("org hub credentials unavailable", &by_hub);
    };

    let hub_calls = by_hub.into_iter().map(|(hid, mids)| {
        let part = part.clone();
        async move {
            let Some(addr) = part
                .hubs
                .iter()
                .find(|(id, _)| id == &hid)
                .map(|(_, a)| a.clone())
            else {
                tracing::warn!(
                    org_id,
                    hub = %hid,
                    net_ids = ?mids,
                    "hub read claim unreachable (hub not enabled or configured); delivering locally for availability and queuing read retry (an unsend during an outage may report success and the hub will keep the late read)"
                );
                let out: Vec<((String, String), ClaimOutcome)> = mids
                    .into_iter()
                    .map(|mid| ((mid, hid.clone()), ClaimOutcome::Unreachable))
                    .collect();
                return out;
            };

            let at = super::now_iso();
            let receipts: Vec<Value> = mids
                .iter()
                .map(|mid| json!({ "id": mid, "state": "read", "at": at }))
                .collect();
            let payload = json!({ "claim": true, "receipts": receipts });
            let send_fut = async {
                let resp = super::request(
                    engine,
                    &[org_id],
                    super::HTTP
                        .post(format!("{addr}/api/receipts"))
                        .timeout(READ_CLAIM_TIMEOUT)
                        .header("X-Org-Auth", part.auth())
                        .json(&payload),
                )
                .await?;
                let status = resp.status();
                let body = resp.json::<Value>().await.ok();
                Ok::<_, anyhow::Error>((status, body))
            };

            match tokio::time::timeout(READ_CLAIM_TIMEOUT, send_fut).await {
                Ok(Ok((status, Some(body)))) if status.is_success() => {
                    let mut per_id: HashMap<String, ClaimOutcome> = HashMap::new();
                    if let Some(results) = body.get("results").and_then(Value::as_array) {
                        for entry in results {
                            let Some(mid) = entry.get("id").and_then(Value::as_str) else {
                                continue;
                            };
                            let outcome = match entry.get("status").and_then(Value::as_str) {
                                Some("read" | "already_read") => ClaimOutcome::Claimed,
                                Some("cancelled") => ClaimOutcome::Cancelled,
                                Some("not_found") => ClaimOutcome::NotFound,
                                _ if tracked.contains_key(&(mid.into(), hid.clone())) => ClaimOutcome::Unreachable,
                                _ => ClaimOutcome::Claimed,
                            };
                            per_id.insert(mid.to_string(), outcome);
                        }
                    } else {
                        // Older hub (pre-schema 25) answered 2xx without per-id `results`.
                        let recorded = body.get("recorded").and_then(Value::as_u64).unwrap_or(1);
                        for mid in &mids {
                            let outcome = if tracked.contains_key(&(mid.clone(), hid.clone())) {
                                ClaimOutcome::Unreachable
                            } else if recorded == 0
                                && has_local_cancel_news(engine, org_id, &hid, mid).await
                            {
                                ClaimOutcome::Cancelled
                            } else {
                                ClaimOutcome::Claimed
                            };
                            per_id.insert(mid.clone(), outcome);
                        }
                    }
                    let mut out = Vec::with_capacity(mids.len());
                    for mid in mids {
                        let outcome = per_id.get(&mid).copied().unwrap_or(ClaimOutcome::NotFound);
                        if outcome == ClaimOutcome::Claimed {
                            engine.net.read_owed.pin().remove(&(org_id, mid.clone()));
                            engine.net.owed.pin().remove(&(org_id, mid.clone(), "read"));
                        }
                        out.push(((mid, hid.clone()), outcome));
                    }
                    out
                }
                Ok(Ok((status, _))) => {
                    tracing::warn!(
                        org_id,
                        hub = %hid,
                        status = %status,
                        net_ids = ?mids,
                        "hub read claim failed (hub unreachable or returned error within 3s); delivering locally for availability and queuing read retry (an unsend during an outage may report success and the hub will keep the late read)"
                    );
                    mids.into_iter()
                        .map(|mid| ((mid, hid.clone()), ClaimOutcome::Unreachable))
                        .collect()
                }
                Ok(Err(e)) => {
                    tracing::warn!(
                        org_id,
                        hub = %hid,
                        error = %format!("{e:#}"),
                        net_ids = ?mids,
                        "hub read claim unreachable; delivering locally for availability and queuing read retry (an unsend during an outage may report success and the hub will keep the late read)"
                    );
                    mids.into_iter()
                        .map(|mid| ((mid, hid.clone()), ClaimOutcome::Unreachable))
                        .collect()
                }
                Err(_) => {
                    tracing::warn!(
                        org_id,
                        hub = %hid,
                        timeout_s = READ_CLAIM_TIMEOUT.as_secs(),
                        net_ids = ?mids,
                        "hub read claim timed out after 3s (hub unreachable); delivering locally for availability and queuing read retry (an unsend during an outage may report success and the hub will keep the late read)"
                    );
                    mids.into_iter()
                        .map(|mid| ((mid, hid.clone()), ClaimOutcome::Unreachable))
                        .collect()
                }
            }
        }
    });

    let mut combined = HashMap::new();
    for entries in futures::future::join_all(hub_calls).await {
        for (k, v) in entries {
            combined.insert(k, v);
        }
    }
    combined
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SentCancel {
    pub org_id: i64,
    pub hub_id: String,
    pub net_slug: String,
    pub origin: Option<CancelOrigin>,
}

/// The owner and hub *when the request was made*. Never rebuild this from
/// a slot at reply time. A legacy hub may have no instance identity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CancelOrigin {
    pub instance: uuid::Uuid,
    pub recipient: String,
}

impl CancelOrigin {
    #[nolog]
    fn observe(engine: &Engine, p: &Part, hub: &str) -> Option<Self> {
        let instance = engine.net.presence.hub_id_read(p.org_id, hub)?.parse().ok()?;
        Some(Self { instance, recipient: super::receiver::owner(p) })
    }

    #[nolog]
    pub(super) fn marker(&self, mid: &str) -> String {
        // The UUID and the owner digest have fixed width.
        format!("{}:{}:{mid}", self.instance, self.recipient)
    }
}

/// A hub cancel-log cursor: digits (at most 18 chars) or empty to bootstrap at head.
#[nolog]
pub(crate) fn valid_cursor(cursor: &str) -> bool {
    cursor.len() <= 18 && cursor.bytes().all(|b| b.is_ascii_digit())
}

/// Attach `"cancels": { "<net_slug>": "<cursor>" }` to a poll body when the hub
/// advertises `"cancel_send"` on `/healthz`. Older hubs receive the exact
/// unchanged poll body.
#[logged]
pub(crate) async fn attach_poll(
    engine: &Engine,
    members: &[(Part, String)],
    addr: &str,
    ask: &mut Option<Value>,
    sent_threads: &[(i64, String)],
    refused: &HashSet<i64>,
) -> Vec<SentCancel> {
    let Some((first, first_hid)) = members.first() else {
        return Vec::new();
    };
    let Some(features) = presence::hub_features_known(engine, first.org_id, first_hid, addr).await else {
        return Vec::new();
    };
    if !features.cancel_send {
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
    let stored: HashMap<i64, Value> = match engine.db.get().await {
        Ok(c) => match c
            .query("SELECT id, net->'cancel_cursors' FROM ot.orgs WHERE id = ANY($1)", &[&org_ids])
            .await
        {
            Ok(rows) => rows
                .into_iter()
                .filter_map(|r| r.get::<_, Option<Value>>(1).map(|v| (r.get::<_, i64>(0), v)))
                .collect(),
            Err(e) => {
                tracing::warn!(hub = %addr, error = %format!("{e:#}"), "cancel cursors could not be read");
                return Vec::new();
            }
        },
        Err(e) => {
            tracing::warn!(hub = %addr, error = %format!("{e:#}"), "db unavailable for cancel cursors");
            return Vec::new();
        }
    };

    let mut cmap = serde_json::Map::new();
    let mut sent = Vec::with_capacity(who.len());
    for (p, hid) in who {
        let cursor = stored
            .get(&p.org_id)
            .and_then(|v| v.get(hid))
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty() && valid_cursor(s))
            .unwrap_or("")
            .to_string();
        cmap.insert(p.net_slug.clone(), json!(cursor));
        sent.push(SentCancel {
            org_id: p.org_id,
            hub_id: hid.clone(),
            net_slug: p.net_slug.clone(),
            origin: CancelOrigin::observe(engine, p, hid),
        });
    }

    if let Some(Value::Object(obj)) = ask.as_mut() {
        obj.insert("cancels".into(), Value::Object(cmap));
    } else {
        *ask = Some(json!({ "cancels": Value::Object(cmap) }));
    }
    sent
}

/// Record local cancel news for `(org_id, hub_id, net_id)` both in memory and
/// in a bounded per-hub ring under `ot.orgs.net->'cancel_seen'`, so a later
/// `"not_found"` answer to a pre-delivery read claim (e.g. from a pre-schema-25
/// tombstone) is never approved.
#[logged]
pub(crate) async fn note_local_cancel(engine: &Engine, org_id: i64, hub_id: &str, net_id: &str) {
    if hub_id.is_empty() || net_id.is_empty() {
        return;
    }
    engine
        .net
        .local_cancels
        .pin()
        .insert((org_id, hub_id.to_string(), net_id.to_string()));
    if let Ok(c) = engine.db.get().await {
        if let Err(e) = remember(&**c, org_id, hub_id, "cancel_seen", net_id).await {
            tracing::warn!(org_id, hub = %hub_id, net_id = %net_id, error = %format!("{e:#}"), "local cancel news could not be persisted");
        }
    }
}

/// The legacy and scoped pre-arrival rings have independent 2,048-entry
/// budgets. A verified holder's permanent cancellation lives on its own row.
#[nolog]
pub(super) async fn remember<C: tokio_postgres::GenericClient + Sync>(
    c: &C, org_id: i64, hub_id: &str, ring: &str, entry: &str,
) -> anyhow::Result<()> {
    c.execute(
                "UPDATE ot.orgs
                    SET net = jsonb_set(
                        CASE WHEN jsonb_typeof(coalesce(net, '{}'::jsonb)->$4::text) = 'object'
                             THEN coalesce(net, '{}'::jsonb)
                             ELSE jsonb_set(coalesce(net, '{}'::jsonb), ARRAY[$4::text], '{}'::jsonb, true)
                        END,
                        ARRAY[$4::text, $2::text],
                        (
                            SELECT coalesce(jsonb_agg(elem ORDER BY ord), '[]'::jsonb)
                              FROM (
                                SELECT elem, ord
                                  FROM (
                                    SELECT elem, ord
                                      FROM jsonb_array_elements_text(
                                          CASE WHEN jsonb_typeof(coalesce(net, '{}'::jsonb)->$4::text->$2) = 'array'
                                               THEN coalesce(net, '{}'::jsonb)->$4::text->$2
                                               ELSE '[]'::jsonb
                                          END
                                      ) WITH ORDINALITY AS t(elem, ord)
                                     WHERE elem <> $3
                                    UNION ALL
                                    SELECT $3::text AS elem, 9223372036854775807::bigint AS ord
                                  ) combined
                                 ORDER BY ord DESC
                                 LIMIT 2048
                              ) kept
                        ),
                        true
                    )
                  WHERE id = $1",
                &[&org_id, &hub_id, &entry, &ring],
            )
            .await?;
    Ok(())
}

/// True when Orgtree already holds local cancel news (in memory or persisted
/// under `ot.orgs.net->'cancel_seen'`) for `(org_id, hub_id, net_id)`.
#[logged]
pub(crate) async fn has_local_cancel_news(engine: &Engine, org_id: i64, hub_id: &str, net_id: &str) -> bool {
    if hub_id.is_empty() || net_id.is_empty() {
        return false;
    }
    let key = (org_id, hub_id.to_string(), net_id.to_string());
    if engine.net.local_cancels.pin().contains(&key) {
        return true;
    }
    if let Ok(c) = engine.db.get().await {
        if let Ok(Some(row)) = c
            .query_opt(
                "SELECT COALESCE((net->'cancel_seen'->$2) ? $3, false) FROM ot.orgs WHERE id = $1",
                &[&org_id, &hub_id, &net_id],
            )
            .await
        {
            if row.get::<_, bool>(0) {
                engine.net.local_cancels.pin().insert(key);
                return true;
            }
        }
    }
    false
}

/// Apply cancel tombstones from a poll answer and persist each org's updated
/// cancel cursor. Returns true when any hub page signalled `more: true`.
#[logged]
pub(crate) async fn heard(
    engine: &Engine,
    _members: &[(Part, String)],
    data: &Value,
    sent: &[SentCancel],
) -> bool {
    let Some(cancels_obj) = data["cancels"].as_object() else {
        return false;
    };
    let mut more = false;
    for sc in sent {
        let Some(entry) = cancels_obj.get(&sc.net_slug) else {
            continue;
        };
        // A late page may not advance a replacement's cursor or write into
        // its legacy ring. A fresh poll on the original can fetch it again.
        if let Some(origin) = &sc.origin {
            if !engine.net.parts.load().iter().any(|p| {
                p.org_id == sc.org_id && p.net_slug == sc.net_slug && p.registered.contains(&sc.hub_id)
                    && CancelOrigin::observe(engine, p, &sc.hub_id).as_ref() == Some(origin)
            }) {
                continue;
            }
        }
        if entry["more"].as_bool() == Some(true) {
            more = true;
        }
        let mut all_ok = true;
        for id in entry["ids"].as_array().into_iter().flatten().filter_map(Value::as_str) {
            if id.is_empty() {
                continue;
            }
            note_local_cancel(engine, sc.org_id, &sc.hub_id, id).await;
            if let Err(e) = crate::domain::orginbox::cancel_inbound_from(engine, sc.org_id, &sc.hub_id, id, sc.origin.as_ref()).await {
                tracing::warn!(org_id = sc.org_id, hub = %sc.hub_id, net_id = %id, error = %format!("{e:#}"), "inbound cancel could not be applied");
                all_ok = false;
            }
        }
        if !all_ok {
            continue;
        }
        let Some(next_cursor) = entry["cursor"].as_str().filter(|s| !s.is_empty() && valid_cursor(s)) else {
            continue;
        };
        if let Ok(c) = engine.db.get().await {
            if let Err(e) = c
                .execute(
                    "UPDATE ot.orgs
                        SET net = jsonb_set(
                            CASE WHEN jsonb_typeof(coalesce(net, '{}'::jsonb)->'cancel_cursors') = 'object'
                                 THEN coalesce(net, '{}'::jsonb)
                                 ELSE jsonb_set(coalesce(net, '{}'::jsonb), '{cancel_cursors}', '{}'::jsonb, true)
                            END,
                            ARRAY['cancel_cursors', $2::text],
                            to_jsonb($3::text),
                            true
                        )
                      WHERE id = $1",
                    &[&sc.org_id, &sc.hub_id, &next_cursor],
                )
                .await
            {
                tracing::warn!(org_id = sc.org_id, hub = %sc.hub_id, error = %format!("{e:#}"), "cancel cursor could not be saved");
            }
        }
    }
    more
}

/// Clear the stored cancel cursor and recent local cancel news when an org
/// (re-)registers on `hub_id` so a rebuilt hub bootstraps cleanly from head.
#[logged]
pub(crate) async fn registered(engine: &Engine, org_id: i64, hub_id: &str) {
    engine
        .net
        .local_cancels
        .pin()
        .retain(|(oid, hid, _)| !(*oid == org_id && hid == hub_id));
    if let Ok(c) = engine.db.get().await {
        let _ = c
            .execute(
                "UPDATE ot.orgs
                    SET net = jsonb_set(net, '{cancel_cursors}', (net->'cancel_cursors') - $2::text)
                  WHERE id = $1 AND jsonb_typeof(net->'cancel_cursors') = 'object'",
                &[&org_id, &hub_id],
            )
            .await;
        let _ = c
            .execute(
                "UPDATE ot.orgs
                    SET net = jsonb_set(net, '{cancel_seen}', (net->'cancel_seen') - $2::text)
                  WHERE id = $1 AND jsonb_typeof(net->'cancel_seen') = 'object'",
                &[&org_id, &hub_id],
            )
            .await;
    }
}
