//! Message reactions for internal mail, local `@org:` mail, and hub `@net:` mail
//! (USER 2026-12-06 rulings `m62b53813625d`, `ma0f35a53d38d`, `mbe788b12d853`,
//! `m7e1199ae5380`, `md912a2480367`, `ma51b02ef0fa9`).
//!
//! Core invariants:
//! - Any single valid canonicalized Unicode emoji (`emoji::canonicalize`), caps 10/actor/message
//!   and 20 distinct/message.
//! - Canonical target anchoring: internal `ot.mail` anchors at `('mail', mail.uid)`; outside
//!   `ot.org_inbox` and all its agent/project copies anchor at `('org_inbox', oi.uid)`.
//! - Concurrency serialized per target via `pg_advisory_xact_lock(hashtextextended('ot.rx:...', 0))`;
//!   cross-org `@org:` mirroring acquires `orginbox::admit(&tx, &[org_a, org_b])` first (sorted IDs).
//! - Org-level `reaction_wake` (`"never"` | `"first"` [default] | `"always"`):
//!   - Removals NEVER wake.
//!   - Self-reactions NEVER wake, NEVER consume the first-wake latch, and NEVER emit notices.
//!   - `"first"` uses monotonic `ot.mail_reaction_state` (never cleared when count drops to 0).
//!   - `"always"` coalesces pending wakes in place per `(target, trust_bucket)` and cancels
//!     pending wake rows if all pending additions are retracted before delivery.
//!   - Non-waking changes coalesce net-delta in `ot.mail_reaction_notices` (opposite deltas cancel
//!     to net-zero) and render bounded in `[ORG NOTICES]` at next turn.
//! - User-authored mail reactions stay passive SSE pill updates (no unread bump, no desktop alert).
//! - Never escalates `one_time` reply audiences and NEVER ACKs project queue jobs.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use anyhow::Result;
use chrono::{DateTime, Utc};
use serde_json::{json, Map, Value};
use tokio_postgres::{GenericClient, Transaction};

use crate::changes::{self, Change};
use crate::engine::Engine;
use crate::refuse;
use crate::util::{gist, iso, uid};

pub mod emoji;

#[cfg(test)]
#[path = "reactions_tests.rs"]
mod tests;

pub const MAX_REACTIONS_PER_ACTOR: i64 = 10;
pub const MAX_DISTINCT_EMOJIS_PER_MESSAGE: i64 = 20;
pub const MAX_NOTICE_MESSAGES_PER_TURN: usize = 15;
pub const MAX_NOTICE_ACTORS_PER_MESSAGE: usize = 6;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    Add,
    Remove,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct Outcome {
    pub ok: bool,
    pub message_id: String,
    pub target_kind: String,
    pub target_uid: String,
    pub emoji: String,
    pub active: bool,
    pub changed: bool,
    pub reactions: Vec<Value>,
    pub hub_delivery: String,
    pub woke_author: bool,
}

/// One reaction entry reported by a Mail hub 2.9.0+ snapshot (`POST /api/poll` or `/api/stream`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HubReactionItem {
    pub by: String,
    pub emoji: String,
    pub at: DateTime<Utc>,
}

/// One message's authoritative live reaction snapshot from one Mail hub (`[]` when all removed).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HubReactionChange {
    pub message_id: String,
    pub reactions: Vec<HubReactionItem>,
}

#[derive(Debug, Clone)]
struct Actor {
    kind: &'static str,
    id: String,
    name: String,
}

impl Actor {
    #[nolog]
    fn trust_bucket(&self) -> String {
        match self.kind {
            "user" => "user".into(),
            "agent" => "agent".into(),
            _ => format!("ext:{}", self.id),
        }
    }

    #[nolog]
    fn mail_sender(&self) -> String {
        match self.kind {
            "user" => "@user".into(),
            "agent" => self.name.clone(),
            _ => self.id.clone(),
        }
    }
}

#[derive(Debug, Clone)]
struct MailTarget {
    uid: String,
    sender: String,
    sender_agent_id: Option<i64>,
    recipient_kind: String,
    recipient_agent_id: Option<i64>,
    recipient_name: String,
    body: String,
    created_at: DateTime<Utc>,
}

#[derive(Debug, Clone)]
struct OrgInboxTarget {
    uid: String,
    dir: String,
    peer: String,
    body: String,
    at: DateTime<Utc>,
    sender_agent_id: Option<i64>,
    by_name: Option<String>,
    net_id: Option<String>,
    hub: Option<String>,
    hub_thread: Option<String>,
    state: Option<String>,
}

#[derive(Debug, Clone)]
enum ResolvedTarget {
    Mail(MailTarget),
    OrgInbox(OrgInboxTarget),
}

impl ResolvedTarget {
    #[nolog]
    fn kind(&self) -> &'static str {
        match self {
            ResolvedTarget::Mail(_) => "mail",
            ResolvedTarget::OrgInbox(_) => "org_inbox",
        }
    }

    #[nolog]
    fn uid(&self) -> &str {
        match self {
            ResolvedTarget::Mail(m) => &m.uid,
            ResolvedTarget::OrgInbox(o) => &o.uid,
        }
    }

    #[nolog]
    fn reply_quote(&self) -> Value {
        match self {
            ResolvedTarget::Mail(m) => {
                mail_reply_quote(&m.uid, &m.sender, &m.recipient_kind, &m.recipient_name, &m.body, m.created_at)
            }
            ResolvedTarget::OrgInbox(o) => {
                org_inbox_reply_quote(&o.uid, &o.dir, &o.peer, o.by_name.as_deref(), o.net_id.as_deref(), &o.body, o.at)
            }
        }
    }
}

#[nolog]
fn mail_reply_quote(
    uid: &str,
    sender: &str,
    recipient_kind: &str,
    recipient_name: &str,
    body: &str,
    created_at: DateTime<Utc>,
) -> Value {
    let box_name = if recipient_kind == "user" || sender == "@user" { "user" } else { "node" };
    let mut q = json!({
        "kind": "mail",
        "box": box_name,
        "id": uid,
        "from": sender,
        "at": iso(created_at),
        "gist": gist(body, 160),
    });
    if box_name == "node" && !recipient_name.is_empty() {
        q["node"] = json!(recipient_name);
    }
    q
}

#[nolog]
fn org_inbox_reply_quote(
    uid: &str,
    dir: &str,
    peer: &str,
    by_name: Option<&str>,
    net_id: Option<&str>,
    body: &str,
    at: DateTime<Utc>,
) -> Value {
    let mut q = json!({
        "kind": "mail",
        "box": "org",
        "id": uid,
        "from": by_name.unwrap_or(if dir == "in" { peer } else { "org" }),
        "peer": peer,
        "at": iso(at),
        "gist": gist(body, 160),
    });
    if let Some(nid) = net_id.filter(|s| !s.is_empty()) {
        q["net_id"] = json!(nid);
    }
    q
}

/// Effective `reaction_wake` policy for an org (`"never"` | `"first"` | `"always"`).
#[nolog]
pub fn wake_mode(org_settings: &Value, app_defaults: &Map<String, Value>) -> &'static str {
    let eff = crate::feed::groups::effective_settings(org_settings, app_defaults);
    match eff["reaction_wake"].as_str() {
        Some("never") => "never",
        Some("always") => "always",
        _ => "first",
    }
}

#[nolog]
async fn lock_target(tx: &Transaction<'_>, org_id: i64, target_kind: &str, target_uid: &str) -> Result<()> {
    let key = format!("ot.rx:{org_id}:{target_kind}:{target_uid}");
    tx.execute("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))", &[&key]).await?;
    Ok(())
}

#[nolog]
async fn load_org_inbox_target<C: GenericClient + Sync>(client: &C, org_id: i64, oi_uid: &str) -> Result<Option<OrgInboxTarget>> {
    let row = client
        .query_opt(
            "SELECT uid, dir, peer, body, at, sender_agent_id, by_name, net_id, hub, hub_thread, state
               FROM ot.org_inbox
              WHERE org_id = $1 AND uid = $2 AND set_aside_at IS NULL",
            &[&org_id, &oi_uid],
        )
        .await?;
    Ok(row.map(|r| OrgInboxTarget {
        uid: r.get(0),
        dir: r.get(1),
        peer: r.get(2),
        body: r.get(3),
        at: r.get(4),
        sender_agent_id: r.get(5),
        by_name: r.get(6),
        net_id: r.get(7),
        hub: r.get(8),
        hub_thread: r.get(9),
        state: r.get(10),
    }))
}

/// Resolve and authorize an agent reaction target (mail uid or org_inbox uid).
#[nolog]
async fn resolve_for_agent<C: GenericClient + Sync>(
    engine: &Engine,
    client: &C,
    org_id: i64,
    org_settings: &Value,
    agent_id: i64,
    agent_name: &str,
    message_id: &str,
) -> Result<ResolvedTarget> {
    if let Some(r) = client
        .query_opt(
            "SELECT uid, sender, sender_agent_id, recipient_kind, recipient_agent_id, recipient_name, kind, state, body, created_at, net_id, extra
               FROM ot.mail
              WHERE org_id = $1 AND uid = $2",
            &[&org_id, &message_id],
        )
        .await?
    {
        let uid: String = r.get(0);
        let sender: String = r.get(1);
        let sender_agent_id: Option<i64> = r.get(2);
        let recipient_kind: String = r.get(3);
        let recipient_agent_id: Option<i64> = r.get(4);
        let recipient_name: String = r.get(5);
        let kind: String = r.get(6);
        let state: String = r.get(7);
        let body: String = r.get(8);
        let created_at: DateTime<Utc> = r.get(9);
        let net_id: Option<String> = r.get(10);
        let extra: Value = r.get(11);

        if state == "retracted" {
            refuse!(Unprocessable, "cannot react to a retracted message");
        }
        if kind == "reaction" {
            refuse!(Unprocessable, "cannot react to a reaction notification");
        }
        if sender_agent_id != Some(agent_id) && recipient_agent_id != Some(agent_id) {
            refuse!(Forbidden, "you are not a participant on this message");
        }
        let outside = sender.starts_with("@org:") || sender.starts_with("@net:");
        if outside {
            crate::domain::orginbox::check(org_settings)?;
        }

        // Canonical target anchor: copies of outside org_inbox mail share one ('org_inbox', oi.uid) target.
        let mut oi_uid: Option<String> = extra["org_inbox_source"]
            .as_str()
            .or_else(|| extra["org_inbox"]["uid"].as_str())
            .map(str::to_string);
        if oi_uid.is_none() {
            if let Some(job_uid) = extra["outside_job"].as_str() {
                oi_uid = client
                    .query_opt(
                        "SELECT extra->'org_inbox'->>'uid' FROM ot.mail WHERE org_id = $1 AND uid = $2",
                        &[&org_id, &job_uid],
                    )
                    .await?
                    .and_then(|row| row.get::<_, Option<String>>(0));
            }
        }
        if oi_uid.is_none() && outside {
            if let Some(nid) = &net_id {
                oi_uid = client
                    .query_opt(
                        "SELECT uid FROM ot.org_inbox WHERE org_id = $1 AND net_id = $2 ORDER BY id LIMIT 1",
                        &[&org_id, nid],
                    )
                    .await?
                    .map(|row| row.get(0));
            }
        }
        if let Some(oid) = oi_uid {
            crate::domain::orginbox::check(org_settings)?;
            if let Some(oi) = load_org_inbox_target(client, org_id, &oid).await? {
                return Ok(ResolvedTarget::OrgInbox(oi));
            }
        }
        return Ok(ResolvedTarget::Mail(MailTarget {
            uid,
            sender,
            sender_agent_id,
            recipient_kind,
            recipient_agent_id,
            recipient_name,
            body,
            created_at,
        }));
    }

    // Not in ot.mail: check ot.org_inbox (e.g., outbound outside mail or org mailbox uid).
    let Some(row) = client
        .query_opt(
            "SELECT uid, dir, peer, body, at, sender_agent_id, by_name, net_id, hub, hub_thread, set_aside_at, state
               FROM ot.org_inbox
              WHERE org_id = $1 AND uid = $2",
            &[&org_id, &message_id],
        )
        .await?
    else {
        refuse!(NotFound, "message not found");
    };
    crate::domain::orginbox::check(org_settings)?;
    if row.get::<_, Option<DateTime<Utc>>>(10).is_some() {
        refuse!(Forbidden, "cannot react to a set-aside message");
    }
    let oi = OrgInboxTarget {
        uid: row.get(0),
        dir: row.get(1),
        peer: row.get(2),
        body: row.get(3),
        at: row.get(4),
        sender_agent_id: row.get(5),
        by_name: row.get(6),
        net_id: row.get(7),
        hub: row.get(8),
        hub_thread: row.get(9),
        state: row.get(11),
    };

    // Authorization check for org_inbox row:
    let mut allowed = oi.sender_agent_id == Some(agent_id);
    if !allowed && oi.dir == "out" && oi.by_name.as_deref() == Some(agent_name) {
        allowed = client
            .query_opt(
                "SELECT 1 FROM ot.agents WHERE id = $1 AND org_id = $2 AND $3 >= created_at",
                &[&agent_id, &org_id, &oi.at],
            )
            .await?
            .is_some();
    }
    if !allowed {
        // Agent holds a delivered copy pointing to this org_inbox row.
        allowed = client
            .query_opt(
                "SELECT 1 FROM ot.mail
                  WHERE org_id = $1 AND recipient_agent_id = $2
                    AND (extra->>'org_inbox_source' = $3 OR extra->'org_inbox'->>'uid' = $3
                         OR ($4::text IS NOT NULL AND net_id = $4))
                  LIMIT 1",
                &[&org_id, &agent_id, &oi.uid, &oi.net_id],
            )
            .await?
            .is_some();
    }
    if !allowed {
        if let Some(thread) = &oi.hub_thread {
            allowed = client
                .query_opt(
                    "SELECT 1 FROM ot.hub_thread_links
                      WHERE org_id = $1 AND peer = $2 AND name = $3 AND node_id = $4 AND ended_at IS NULL
                      LIMIT 1",
                    &[&org_id, &oi.peer, thread, &agent_id],
                )
                .await?
                .is_some();
        }
    }
    if !allowed {
        let multi = crate::feed::groups::effective_settings(org_settings, &engine.settings.defaults())["org_inbox_multi_holder"]
            .as_bool()
            .unwrap_or(false);
        let holders = crate::domain::orginbox::holder_agents(client, org_id, multi).await?;
        if holders.iter().any(|h| h == agent_name) {
            // Holders may react unless the row lies in a thread bound exclusively to another node.
            let other_bound = match &oi.hub_thread {
                Some(thread) => client
                    .query_opt(
                        "SELECT 1 FROM ot.hub_thread_links
                          WHERE org_id = $1 AND peer = $2 AND name = $3 AND role = 'primary' AND ended_at IS NULL AND node_id <> $4
                          LIMIT 1",
                        &[&org_id, &oi.peer, thread, &agent_id],
                    )
                    .await?
                    .is_some(),
                None => false,
            };
            allowed = !other_bound;
        }
    }
    if !allowed {
        refuse!(Forbidden, "you are not authorized to react to this org mailbox message");
    }
    Ok(ResolvedTarget::OrgInbox(oi))
}

/// Resolve and authorize a user reaction target (`POST /api/orgs/{slug}/mail/{id}/reactions`).
#[nolog]
async fn resolve_for_user<C: GenericClient + Sync>(client: &C, org_id: i64, message_id: &str) -> Result<ResolvedTarget> {
    if let Some(r) = client
        .query_opt(
            "SELECT uid, sender, sender_agent_id, recipient_kind, recipient_agent_id, recipient_name, kind, state, body, created_at
               FROM ot.mail
              WHERE org_id = $1 AND uid = $2",
            &[&org_id, &message_id],
        )
        .await?
    {
        let uid: String = r.get(0);
        let sender: String = r.get(1);
        let sender_agent_id: Option<i64> = r.get(2);
        let recipient_kind: String = r.get(3);
        let recipient_agent_id: Option<i64> = r.get(4);
        let recipient_name: String = r.get(5);
        let kind: String = r.get(6);
        let state: String = r.get(7);
        let body: String = r.get(8);
        let created_at: DateTime<Utc> = r.get(9);

        if recipient_kind != "user" && sender != "@user" {
            refuse!(Forbidden, "you can only react to messages in your own chats and mailbox");
        }
        if state == "retracted" {
            refuse!(Unprocessable, "cannot react to a retracted message");
        }
        if kind == "reaction" {
            refuse!(Unprocessable, "cannot react to a reaction notification");
        }
        return Ok(ResolvedTarget::Mail(MailTarget {
            uid,
            sender,
            sender_agent_id,
            recipient_kind,
            recipient_agent_id,
            recipient_name,
            body,
            created_at,
        }));
    }
    // Q5-A: OrgInboxModal is read-only for user clicks.
    if client
        .query_opt("SELECT 1 FROM ot.org_inbox WHERE org_id = $1 AND uid = $2", &[&org_id, &message_id])
        .await?
        .is_some()
    {
        refuse!(Forbidden, "reactions on org mailbox messages are read-only for the user");
    }
    refuse!(NotFound, "message not found")
}

/// Resolve live author agent(s) to wake or passively notify for a target.
#[nolog]
async fn resolve_live_authors(
    engine: &Engine,
    tx: &Transaction<'_>,
    org_id: i64,
    org_settings: &Value,
    target: &ResolvedTarget,
) -> Result<Vec<(i64, String)>> {
    match target {
        ResolvedTarget::Mail(m) => {
            let Some(aid) = m.sender_agent_id else { return Ok(Vec::new()) };
            let row = tx
                .query_opt(
                    "SELECT id, name FROM ot.agents WHERE id = $1 AND org_id = $2 AND kind = 'agent' AND state = 'live'",
                    &[&aid, &org_id],
                )
                .await?;
            Ok(row.map(|r| vec![(r.get(0), r.get(1))]).unwrap_or_default())
        }
        ResolvedTarget::OrgInbox(o) => {
            if o.dir != "out" {
                return Ok(Vec::new());
            }
            let Some(aid) = o.sender_agent_id else {
                // User-authored outside mail stays passive SSE only.
                return Ok(Vec::new());
            };
            if let Some(r) = tx
                .query_opt(
                    "SELECT id, name FROM ot.agents WHERE id = $1 AND org_id = $2 AND kind = 'agent' AND state = 'live'",
                    &[&aid, &org_id],
                )
                .await?
            {
                return Ok(vec![(r.get(0), r.get(1))]);
            }
            // Original agent author retired/deleted: fall back to live hub-thread binder or org-mailbox primary holder.
            if let Some(thread) = &o.hub_thread {
                let binders = tx
                    .query(
                        "SELECT a.id, a.name
                           FROM ot.hub_thread_links l
                           JOIN ot.agents a ON a.id = l.node_id AND a.org_id = l.org_id
                          WHERE l.org_id = $1 AND l.peer = $2 AND l.name = $3
                            AND l.role = 'primary' AND l.ended_at IS NULL
                            AND a.kind = 'agent' AND a.state = 'live'
                          ORDER BY a.id",
                        &[&org_id, &o.peer, thread],
                    )
                    .await?;
                if !binders.is_empty() {
                    return Ok(binders.into_iter().map(|r| (r.get(0), r.get(1))).collect());
                }
            }
            let multi = crate::feed::groups::effective_settings(org_settings, &engine.settings.defaults())["org_inbox_multi_holder"]
                .as_bool()
                .unwrap_or(false);
            let names = crate::domain::orginbox::holder_agents(tx, org_id, multi).await?;
            if names.is_empty() {
                return Ok(Vec::new());
            }
            let rows = tx
                .query(
                    "SELECT id, name FROM ot.agents WHERE org_id = $1 AND name = ANY($2) AND kind = 'agent' AND state = 'live' ORDER BY id",
                    &[&org_id, &names],
                )
                .await?;
            Ok(rows.into_iter().map(|r| (r.get(0), r.get(1))).collect())
        }
    }
}

/// Apply add/remove on `ot.mail_reactions` under the caller's target lock, enforcing caps.
/// Returns `(changed, active)`.
#[nolog]
async fn mutate_reaction_row(
    tx: &Transaction<'_>,
    org_id: i64,
    target_kind: &str,
    target_uid: &str,
    actor: &Actor,
    canon: &str,
    op: Op,
) -> Result<(bool, bool)> {
    match op {
        Op::Add => {
            let exists = tx
                .query_opt(
                    "SELECT 1 FROM ot.mail_reactions
                      WHERE org_id = $1 AND target_kind = $2 AND target_uid = $3
                        AND actor_kind = $4 AND actor_id = $5 AND emoji = $6",
                    &[&org_id, &target_kind, &target_uid, &actor.kind, &actor.id, &canon],
                )
                .await?
                .is_some();
            if exists {
                return Ok((false, true));
            }
            let actor_count: i64 = tx
                .query_one(
                    "SELECT count(*) FROM ot.mail_reactions
                      WHERE org_id = $1 AND target_kind = $2 AND target_uid = $3
                        AND actor_kind = $4 AND actor_id = $5",
                    &[&org_id, &target_kind, &target_uid, &actor.kind, &actor.id],
                )
                .await?
                .get(0);
            if actor_count >= MAX_REACTIONS_PER_ACTOR {
                refuse!(Unprocessable, "reaction limit reached (at most {MAX_REACTIONS_PER_ACTOR} per actor per message)");
            }
            let emoji_exists = tx
                .query_opt(
                    "SELECT 1 FROM ot.mail_reactions
                      WHERE org_id = $1 AND target_kind = $2 AND target_uid = $3 AND emoji = $4
                      LIMIT 1",
                    &[&org_id, &target_kind, &target_uid, &canon],
                )
                .await?
                .is_some();
            if !emoji_exists {
                let distinct_count: i64 = tx
                    .query_one(
                        "SELECT count(DISTINCT emoji) FROM ot.mail_reactions
                          WHERE org_id = $1 AND target_kind = $2 AND target_uid = $3",
                        &[&org_id, &target_kind, &target_uid],
                    )
                    .await?
                    .get(0);
                if distinct_count >= MAX_DISTINCT_EMOJIS_PER_MESSAGE {
                    refuse!(Unprocessable, "reaction limit reached (at most {MAX_DISTINCT_EMOJIS_PER_MESSAGE} distinct emojis per message)");
                }
            }
            let inserted = tx
                .query_opt(
                    "INSERT INTO ot.mail_reactions (org_id, target_kind, target_uid, actor_kind, actor_id, actor_name, emoji)
                     VALUES ($1, $2, $3, $4, $5, $6, $7)
                     ON CONFLICT (org_id, target_kind, target_uid, actor_kind, actor_id, emoji) DO NOTHING
                     RETURNING 1",
                    &[&org_id, &target_kind, &target_uid, &actor.kind, &actor.id, &actor.name, &canon],
                )
                .await?
                .is_some();
            Ok((inserted, true))
        }
        Op::Remove => {
            let deleted = tx
                .query_opt(
                    "DELETE FROM ot.mail_reactions
                      WHERE org_id = $1 AND target_kind = $2 AND target_uid = $3
                        AND actor_kind = $4 AND actor_id = $5 AND emoji = $6
                      RETURNING 1",
                    &[&org_id, &target_kind, &target_uid, &actor.kind, &actor.id, &canon],
                )
                .await?
                .is_some();
            Ok((deleted, false))
        }
    }
}

#[nolog]
fn render_wake_body(adds: &[Value]) -> String {
    let mut order: Vec<(String, String, Vec<String>)> = Vec::new();
    for item in adds {
        let key = format!("{}:{}", item["actor_kind"].as_str().unwrap_or(""), item["actor_id"].as_str().unwrap_or(""));
        let by = item["by"].as_str().unwrap_or("someone").to_string();
        let emoji = item["emoji"].as_str().unwrap_or("").to_string();
        if let Some(entry) = order.iter_mut().find(|(k, _, _)| *k == key) {
            if !entry.2.contains(&emoji) {
                entry.2.push(emoji);
            }
        } else {
            order.push((key, by, vec![emoji]));
        }
    }
    if order.len() <= 1 {
        let emojis = order.first().map(|(_, _, es)| es.join(", ")).unwrap_or_default();
        format!("Reacted {emojis}")
    } else {
        let parts: Vec<String> = order.into_iter().map(|(_, by, es)| format!("{by} {}", es.join(" "))).collect();
        format!("Reactions added: {}", parts.join(", "))
    }
}

#[nolog]
fn wake_sender_for_adds(adds: &[Value], fallback: &Actor) -> String {
    let mut distinct: HashSet<(String, String)> = HashSet::new();
    for item in adds {
        distinct.insert((
            item["actor_kind"].as_str().unwrap_or("").to_string(),
            item["actor_id"].as_str().unwrap_or("").to_string(),
        ));
    }
    if distinct.len() <= 1 {
        if let Some(first) = adds.first() {
            return match first["actor_kind"].as_str().unwrap_or("") {
                "user" => "@user".into(),
                "agent" => first["by"].as_str().unwrap_or(&fallback.name).to_string(),
                _ => first["actor_id"].as_str().unwrap_or(&fallback.id).to_string(),
            };
        }
        return fallback.mail_sender();
    }
    "@system".into()
}

/// Upsert one net-delta passive reaction notice into `ot.mail_reaction_notices`
/// (opposite pending delta cancels to net-zero by deleting the pending row).
/// Returns `true` when a pending notice remains to be delivered.
#[nolog]
#[allow(clippy::too_many_arguments)]
async fn upsert_passive_notice(
    tx: &Transaction<'_>,
    org_id: i64,
    recipient_id: i64,
    target_kind: &str,
    target_uid: &str,
    actor: &Actor,
    canon: &str,
    delta: &'static str,
    event_at: DateTime<Utc>,
) -> Result<bool> {
    let existing = tx
        .query_opt(
            "SELECT id, delta FROM ot.mail_reaction_notices
              WHERE org_id = $1 AND recipient_id = $2 AND target_kind = $3 AND target_uid = $4
                AND actor_kind = $5 AND actor_id = $6 AND emoji = $7
                AND claimed_turn IS NULL AND delivered_turn IS NULL
              FOR UPDATE",
            &[&org_id, &recipient_id, &target_kind, &target_uid, &actor.kind, &actor.id, &canon],
        )
        .await?;
    match existing {
        Some(row) => {
            let id: i64 = row.get(0);
            let old_delta: String = row.get(1);
            if old_delta != delta {
                tx.execute("DELETE FROM ot.mail_reaction_notices WHERE id = $1", &[&id]).await?;
                Ok(false)
            } else {
                tx.execute(
                    "UPDATE ot.mail_reaction_notices SET actor_name = $2, at = $3 WHERE id = $1",
                    &[&id, &actor.name, &event_at],
                )
                .await?;
                Ok(true)
            }
        }
        None => {
            tx.execute(
                "INSERT INTO ot.mail_reaction_notices
                   (org_id, recipient_id, target_kind, target_uid, actor_kind, actor_id, actor_name, emoji, delta, at)
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)",
                &[&org_id, &recipient_id, &target_kind, &target_uid, &actor.kind, &actor.id, &actor.name, &canon, &delta, &event_at],
            )
            .await?;
            Ok(true)
        }
    }
}

/// Apply wake / coalesce / retract-cancel / passive-notice rules for one target's live authors.
/// Returns `(woken, noticed)` author agent IDs.
#[nolog]
#[allow(clippy::too_many_arguments)]
async fn apply_author_effects(
    engine: &Engine,
    tx: &Transaction<'_>,
    org_id: i64,
    org_settings: &Value,
    target: &ResolvedTarget,
    actor: &Actor,
    canon: &str,
    op: Op,
    event_at: DateTime<Utc>,
) -> Result<(Vec<i64>, Vec<i64>)> {
    let authors = resolve_live_authors(engine, tx, org_id, org_settings, target).await?;
    if authors.is_empty() {
        return Ok((Vec::new(), Vec::new()));
    }
    // Filter out self-reactions (actor == author never wakes, latches, or notices).
    let recipients: Vec<(i64, String)> = authors
        .into_iter()
        .filter(|(aid, _)| !(actor.kind == "agent" && actor.id == aid.to_string()))
        .collect();
    if recipients.is_empty() {
        return Ok((Vec::new(), Vec::new()));
    }

    let mode = wake_mode(org_settings, &engine.settings.defaults());
    let target_kind = target.kind();
    let target_uid = target.uid();
    let bucket = actor.trust_bucket();
    let now_s = iso(event_at);
    let add_entry = json!({
        "actor_kind": actor.kind,
        "actor_id": actor.id,
        "by": actor.name,
        "emoji": canon,
        "at": now_s,
    });
    let mut woken = Vec::new();
    let mut noticed = Vec::new();

    match op {
        Op::Add => {
            let should_wake = match mode {
                "never" => false,
                "always" => true,
                _ => {
                    // "first": monotonic once-per-message latch.
                    tx.query_opt(
                        "INSERT INTO ot.mail_reaction_state
                           (org_id, target_kind, target_uid, first_actor_kind, first_actor_id, first_emoji)
                         VALUES ($1, $2, $3, $4, $5, $6)
                         ON CONFLICT (org_id, target_kind, target_uid) DO NOTHING
                         RETURNING 1",
                        &[&org_id, &target_kind, &target_uid, &actor.kind, &actor.id, &canon],
                    )
                    .await?
                    .is_some()
                }
            };

            for (recipient_id, recipient_name) in &recipients {
                if !should_wake {
                    if upsert_passive_notice(tx, org_id, *recipient_id, target_kind, target_uid, actor, canon, "added", event_at).await? {
                        noticed.push(*recipient_id);
                    }
                    continue;
                }
                // Cancel any opposite pending 'removed' notice for the same (actor, emoji) so [ORG NOTICES] stays clean.
                tx.execute(
                    "DELETE FROM ot.mail_reaction_notices
                      WHERE org_id = $1 AND recipient_id = $2 AND target_kind = $3 AND target_uid = $4
                        AND actor_kind = $5 AND actor_id = $6 AND emoji = $7
                        AND delta = 'removed' AND claimed_turn IS NULL AND delivered_turn IS NULL",
                    &[&org_id, recipient_id, &target_kind, &target_uid, &actor.kind, &actor.id, &canon],
                )
                .await?;

                // Under "always", coalesce in-place into an existing still-pending reaction wake row
                // for the same (target, trust_bucket).
                let pending = if mode == "always" {
                    tx.query_opt(
                        "SELECT id, extra FROM ot.mail
                          WHERE org_id = $1 AND recipient_agent_id = $2 AND kind = 'reaction' AND state = 'pending'
                            AND extra->'reaction_target'->>'kind' = $3
                            AND extra->'reaction_target'->>'uid' = $4
                            AND extra->>'reaction_bucket' = $5
                          ORDER BY id DESC LIMIT 1
                          FOR UPDATE",
                        &[&org_id, recipient_id, &target_kind, &target_uid, &bucket],
                    )
                    .await?
                } else {
                    None
                };

                if let Some(row) = pending {
                    let mail_id: i64 = row.get(0);
                    let mut extra: Value = row.get(1);
                    let mut adds = extra["reaction_adds"].as_array().cloned().unwrap_or_default();
                    let dup = adds.iter().any(|x| {
                        x["actor_kind"].as_str() == Some(actor.kind)
                            && x["actor_id"].as_str() == Some(actor.id.as_str())
                            && x["emoji"].as_str() == Some(canon)
                    });
                    if !dup {
                        adds.push(add_entry.clone());
                    }
                    let body = render_wake_body(&adds);
                    let sender = wake_sender_for_adds(&adds, actor);
                    extra["reaction_adds"] = Value::Array(adds);
                    tx.execute(
                        "UPDATE ot.mail SET sender = $2, body = $3, extra = $4 WHERE id = $1",
                        &[&mail_id, &sender, &body, &extra],
                    )
                    .await?;
                } else {
                    let adds = vec![add_entry.clone()];
                    let body = render_wake_body(&adds);
                    let sender = wake_sender_for_adds(&adds, actor);
                    let reply_to = target.reply_quote();
                    let extra = json!({
                        "reaction_target": { "kind": target_kind, "uid": target_uid },
                        "reaction_bucket": bucket,
                        "reaction_adds": adds,
                    });
                    // sender_agent_id is intentionally NULL so synthetic reaction wakes never pollute Sent boxes.
                    // No ot.audiences row is inserted, so one_time mail never escalates.
                    tx.execute(
                        "INSERT INTO ot.mail
                           (uid, org_id, sender, sender_agent_id, recipient_kind, recipient_agent_id, recipient_name,
                            kind, notice, urgent, body, reply_to, state, extra)
                         VALUES ($1, $2, $3, NULL, 'agent', $4, $5, 'reaction', false, false, $6, $7, 'pending', $8)",
                        &[&uid("m"), &org_id, &sender, recipient_id, recipient_name, &body, &reply_to, &extra],
                    )
                    .await?;
                }
                woken.push(*recipient_id);
            }
        }
        Op::Remove => {
            // Removals NEVER wake in any mode.
            for (recipient_id, _) in &recipients {
                // Pre-delivery retract cancellation: if this (actor, emoji) sits in a still-pending
                // waking reaction row, prune it (and delete the row if empty) without emitting a notice.
                let pending_rows = tx
                    .query(
                        "SELECT id, extra FROM ot.mail
                          WHERE org_id = $1 AND recipient_agent_id = $2 AND kind = 'reaction' AND state = 'pending'
                            AND extra->'reaction_target'->>'kind' = $3
                            AND extra->'reaction_target'->>'uid' = $4
                          ORDER BY id DESC
                          FOR UPDATE",
                        &[&org_id, recipient_id, &target_kind, &target_uid],
                    )
                    .await?;
                let mut cancelled_pending = false;
                for row in pending_rows {
                    let mail_id: i64 = row.get(0);
                    let mut extra: Value = row.get(1);
                    let mut adds = extra["reaction_adds"].as_array().cloned().unwrap_or_default();
                    let before = adds.len();
                    adds.retain(|x| {
                        !(x["actor_kind"].as_str() == Some(actor.kind)
                            && x["actor_id"].as_str() == Some(actor.id.as_str())
                            && x["emoji"].as_str() == Some(canon))
                    });
                    if adds.len() < before {
                        cancelled_pending = true;
                        if adds.is_empty() {
                            tx.execute("DELETE FROM ot.mail WHERE id = $1", &[&mail_id]).await?;
                        } else {
                            let body = render_wake_body(&adds);
                            let sender = wake_sender_for_adds(&adds, actor);
                            extra["reaction_adds"] = Value::Array(adds);
                            tx.execute(
                                "UPDATE ot.mail SET sender = $2, body = $3, extra = $4 WHERE id = $1",
                                &[&mail_id, &sender, &body, &extra],
                            )
                            .await?;
                        }
                        break;
                    }
                }
                if !cancelled_pending {
                    if upsert_passive_notice(tx, org_id, *recipient_id, target_kind, target_uid, actor, canon, "removed", event_at).await? {
                        noticed.push(*recipient_id);
                    }
                }
            }
        }
    }
    Ok((woken, noticed))
}

#[nolog]
async fn collect_changes(tx: &Transaction<'_>, org_id: i64, target: &ResolvedTarget, woken: &[i64]) -> Result<Vec<Change>> {
    let mut ch: Vec<Change> = Vec::new();
    let mut seen_boxes: HashSet<i64> = HashSet::new();
    match target {
        ResolvedTarget::Mail(m) => {
            if m.recipient_kind == "user" || m.sender == "@user" {
                ch.push(Change::UserMail);
            }
            if let Some(sid) = m.sender_agent_id {
                if seen_boxes.insert(sid) {
                    ch.push(Change::Mailbox(sid));
                }
            }
            if let Some(rid) = m.recipient_agent_id {
                if seen_boxes.insert(rid) {
                    ch.push(Change::Mailbox(rid));
                }
            }
        }
        ResolvedTarget::OrgInbox(o) => {
            ch.push(Change::OrgInbox);
            if let Some(sid) = o.sender_agent_id {
                if seen_boxes.insert(sid) {
                    ch.push(Change::Mailbox(sid));
                }
            }
            let holders = tx
                .query(
                    "SELECT DISTINCT recipient_agent_id FROM ot.mail
                      WHERE org_id = $1 AND recipient_agent_id IS NOT NULL
                        AND (extra->>'org_inbox_source' = $2 OR extra->'org_inbox'->>'uid' = $2
                             OR ($3::text IS NOT NULL AND net_id = $3))",
                    &[&org_id, &o.uid, &o.net_id],
                )
                .await?;
            for r in holders {
                let id: i64 = r.get(0);
                if seen_boxes.insert(id) {
                    ch.push(Change::Mailbox(id));
                }
            }
        }
    }
    for &id in woken {
        if seen_boxes.insert(id) {
            ch.push(Change::Mailbox(id));
        }
    }
    Ok(ch)
}

#[nolog]
fn notify_wakes(engine: &Arc<Engine>, org_id: i64, woken: &[i64], noticed: &[i64], ch: Vec<Change>) {
    for &id in woken {
        crate::runtime::wake(engine, org_id, id);
        if let Some(h) = engine.agents.get(id) {
            h.send(crate::runtime::AgentMsg::Wake);
        }
    }
    crate::runtime::notify_running_many(
        engine,
        noticed.iter().copied().filter(|id| !woken.contains(id)),
    );
    if !ch.is_empty() {
        changes::notify_id(engine, org_id, ch);
    }
}

/// Agent tool entry (`orgtree_react`).
#[logged]
pub async fn agent_react(
    engine: &Arc<Engine>,
    org_id: i64,
    agent_id: i64,
    agent_name: &str,
    message_id: &str,
    raw_emoji: &str,
    op: Op,
) -> Result<Outcome> {
    let message_id = message_id.trim();
    if message_id.is_empty() {
        refuse!(BadRequest, "message_id is required");
    }
    let canon = emoji::canonicalize(raw_emoji).map_err(crate::domain::UserError::Unprocessable)?;

    // Quick pre-check before starting the PG transaction:
    // 1. For `@net:` targets, verify sent state + hub `/healthz` `"reactions"` capability BEFORE
    //    holding any DB transaction or advisory lock (Q1-A).
    // 2. For local cross-org `@org:` targets, identify peer org so we acquire
    //    `orginbox::admit(&tx, &[org_id, peer_org_id])` in sorted order inside the tx.
    let (pre_peer_org, pre_net_hub) = {
        let c = engine.db.get().await?;
        let org_settings: Value = c.query_one("SELECT settings FROM ot.orgs WHERE id = $1", &[&org_id]).await?.get(0);
        let pre = resolve_for_agent(engine, &**c, org_id, &org_settings, agent_id, agent_name, message_id).await?;
        drop(c);
        match &pre {
            ResolvedTarget::OrgInbox(oi) => {
                if oi.peer.starts_with("@net:") {
                    if oi.dir == "out"
                        && (matches!(oi.state.as_deref(), Some("queued" | "failed")) || oi.hub.is_none())
                    {
                        refuse!(Unprocessable, "cannot react to an unsent or failed external message");
                    }
                    let Some(hub_id) = oi.hub.as_deref().filter(|s| !s.is_empty()) else {
                        refuse!(Unprocessable, "external message is not associated with a mail hub");
                    };
                    if oi.net_id.as_deref().filter(|s| !s.is_empty()).is_none() {
                        refuse!(Unprocessable, "external message has no hub message id");
                    }
                    crate::net::reactions::ensure_hub_supports_reactions(engine, org_id, hub_id).await?;
                    (None, Some(hub_id.to_string()))
                } else {
                    let peer_org = oi
                        .peer
                        .strip_prefix("@org:")
                        .and_then(|slug| engine.orgs.get(slug))
                        .filter(|dst| dst.id != org_id)
                        .map(|dst| (dst.id, dst.slug.clone()));
                    (peer_org, None)
                }
            }
            ResolvedTarget::Mail(_) => (None, None),
        }
    };

    let mut conn = engine.db.get().await?;
    let tx = conn.transaction().await?;
    if let Some((peer_org_id, _)) = &pre_peer_org {
        crate::domain::orginbox::admit(&tx, &[org_id, *peer_org_id]).await?;
    }
    let org_row = tx.query_one("SELECT slug, settings FROM ot.orgs WHERE id = $1", &[&org_id]).await?;
    let org_slug: String = org_row.get(0);
    let org_settings: Value = org_row.get(1);

    let target = resolve_for_agent(engine, &*tx, org_id, &org_settings, agent_id, agent_name, message_id).await?;
    let target_kind = target.kind();
    let target_uid = target.uid().to_string();
    lock_target(&tx, org_id, target_kind, &target_uid).await?;

    // Resolve live agent name inside the transaction.
    let live_name: String = tx
        .query_opt("SELECT name FROM ot.agents WHERE id = $1 AND org_id = $2", &[&agent_id, &org_id])
        .await?
        .map(|r| r.get(0))
        .unwrap_or_else(|| agent_name.to_string());
    let actor = Actor { kind: "agent", id: agent_id.to_string(), name: live_name };

    // Snapshot internal ref-count before mutation for cross-org / hub 0->1 & 1->0 projection (Q7-A).
    let internal_before: i64 = if matches!(target, ResolvedTarget::OrgInbox(_)) {
        tx.query_one(
            "SELECT count(*) FROM ot.mail_reactions
              WHERE org_id = $1 AND target_kind = 'org_inbox' AND target_uid = $2
                AND actor_kind IN ('agent', 'user') AND emoji = $3",
            &[&org_id, &target_uid, &canon],
        )
        .await?
        .get(0)
    } else {
        0
    };

    let (changed, active) = mutate_reaction_row(&tx, org_id, target_kind, &target_uid, &actor, &canon, op).await?;

    let mut woken = Vec::new();
    let mut noticed = Vec::new();
    let mut peer_wake: Option<(i64, Vec<i64>, Vec<i64>, Vec<Change>)> = None;
    let mut hub_delivery = "local".to_string();

    if changed {
        let now = Utc::now();
        let (w, n) = apply_author_effects(engine, &tx, org_id, &org_settings, &target, &actor, &canon, op, now).await?;
        woken = w;
        noticed = n;

        if let ResolvedTarget::OrgInbox(oi) = &target {
            let internal_after: i64 = tx
                .query_one(
                    "SELECT count(*) FROM ot.mail_reactions
                      WHERE org_id = $1 AND target_kind = 'org_inbox' AND target_uid = $2
                        AND actor_kind IN ('agent', 'user') AND emoji = $3",
                    &[&org_id, &target_uid, &canon],
                )
                .await?
                .get(0);
            let edge_op = if internal_before == 0 && internal_after > 0 {
                Some(Op::Add)
            } else if internal_before > 0 && internal_after == 0 {
                Some(Op::Remove)
            } else {
                None
            };

            if oi.peer.starts_with("@net:") {
                // Q7-A: Ref-counted org-address-only projection onto Mail hub 2.9.0 queue.
                if let (Some(eop), Some(net_id), Some(hub_id)) = (
                    edge_op,
                    oi.net_id.as_deref().filter(|s| !s.is_empty()),
                    oi.hub.as_deref().filter(|s| !s.is_empty()).or(pre_net_hub.as_deref()),
                ) {
                    let op_s = match eop { Op::Add => "add", Op::Remove => "remove" };
                    tx.execute(
                        "INSERT INTO ot.net_pending_reactions
                           (org_id, org_inbox_uid, net_id, hub_id, peer, emoji, op, tries, last_err, next_at)
                         VALUES ($1, $2, $3, $4, $5, $6, $7, 0, NULL, now())
                         ON CONFLICT (org_id, hub_id, net_id, emoji) DO UPDATE
                           SET op = EXCLUDED.op,
                               org_inbox_uid = EXCLUDED.org_inbox_uid,
                               peer = EXCLUDED.peer,
                               tries = 0,
                               last_err = NULL,
                               next_at = now()",
                        &[&org_id, &oi.uid, &net_id, &hub_id, &oi.peer, &canon, &op_s],
                    )
                    .await?;
                    hub_delivery = "queued".to_string();
                }
            } else if let Some((peer_org_id, _)) = &pre_peer_org {
                // Local cross-org @org:<other> ref-counted mirroring (Q7-A: org address only, never internal agent name!).
                if let (Some(mop), Some(net_id)) = (edge_op, &oi.net_id) {
                    let src_peer = format!("@org:{org_slug}");
                    if let Some(peer_uid_row) = tx
                        .query_opt(
                            "SELECT uid FROM ot.org_inbox
                              WHERE org_id = $1 AND net_id = $2 AND peer = $3 AND set_aside_at IS NULL
                              ORDER BY id LIMIT 1",
                            &[peer_org_id, net_id, &src_peer],
                        )
                        .await?
                    {
                        let peer_oi_uid: String = peer_uid_row.get(0);
                        lock_target(&tx, *peer_org_id, "org_inbox", &peer_oi_uid).await?;
                        if let Some(peer_oi) = load_org_inbox_target(&*tx, *peer_org_id, &peer_oi_uid).await? {
                            let peer_settings: Value = tx
                                .query_one("SELECT settings FROM ot.orgs WHERE id = $1", &[peer_org_id])
                                .await?
                                .get(0);
                            let peer_actor = Actor { kind: "org", id: src_peer.clone(), name: src_peer };
                            let (peer_changed, _) =
                                mutate_reaction_row(&tx, *peer_org_id, "org_inbox", &peer_oi_uid, &peer_actor, &canon, mop).await?;
                            if peer_changed {
                                let peer_target = ResolvedTarget::OrgInbox(peer_oi);
                                let (peer_woken, peer_noticed) = apply_author_effects(
                                    engine,
                                    &tx,
                                    *peer_org_id,
                                    &peer_settings,
                                    &peer_target,
                                    &peer_actor,
                                    &canon,
                                    mop,
                                    now,
                                )
                                .await?;
                                let peer_ch = collect_changes(&tx, *peer_org_id, &peer_target, &peer_woken).await?;
                                peer_wake = Some((*peer_org_id, peer_woken, peer_noticed, peer_ch));
                            }
                        }
                    }
                }
            }
        }
    }

    let reactions = list_for_target(&*tx, org_id, target_kind, &target_uid).await?;
    let ch = if changed { collect_changes(&tx, org_id, &target, &woken).await? } else { Vec::new() };
    tx.commit().await?;
    drop(conn);

    if changed {
        notify_wakes(engine, org_id, &woken, &noticed, ch);
    }
    if let Some((pid, pwoken, pnoticed, pch)) = peer_wake {
        notify_wakes(engine, pid, &pwoken, &pnoticed, pch);
    }
    if hub_delivery == "queued" {
        crate::net::kick(engine);
    }

    Ok(Outcome {
        ok: true,
        message_id: message_id.to_string(),
        target_kind: target_kind.to_string(),
        target_uid,
        emoji: canon,
        active,
        changed,
        reactions,
        hub_delivery,
        woke_author: !woken.is_empty(),
    })
}

/// Desktop user HTTP entry (`POST /api/orgs/{slug}/mail/{id}/reactions`).
#[logged]
pub async fn user_react(
    engine: &Arc<Engine>,
    org_id: i64,
    message_id: &str,
    raw_emoji: &str,
    op: Op,
) -> Result<Outcome> {
    let message_id = message_id.trim();
    if message_id.is_empty() {
        refuse!(BadRequest, "message_id is required");
    }
    let canon = emoji::canonicalize(raw_emoji).map_err(crate::domain::UserError::Unprocessable)?;

    let mut conn = engine.db.get().await?;
    let tx = conn.transaction().await?;
    let org_settings: Value = tx.query_one("SELECT settings FROM ot.orgs WHERE id = $1", &[&org_id]).await?.get(0);
    let target = resolve_for_user(&*tx, org_id, message_id).await?;
    let target_kind = target.kind();
    let target_uid = target.uid().to_string();
    lock_target(&tx, org_id, target_kind, &target_uid).await?;

    let actor = Actor { kind: "user", id: "@user".into(), name: "user".into() };
    let (changed, active) = mutate_reaction_row(&tx, org_id, target_kind, &target_uid, &actor, &canon, op).await?;
    let (woken, noticed) = if changed {
        apply_author_effects(engine, &tx, org_id, &org_settings, &target, &actor, &canon, op, Utc::now()).await?
    } else {
        (Vec::new(), Vec::new())
    };
    let reactions = list_for_target(&*tx, org_id, target_kind, &target_uid).await?;
    let ch = if changed { collect_changes(&tx, org_id, &target, &woken).await? } else { Vec::new() };
    tx.commit().await?;
    drop(conn);

    if changed {
        notify_wakes(engine, org_id, &woken, &noticed, ch);
    }

    Ok(Outcome {
        ok: true,
        message_id: message_id.to_string(),
        target_kind: target_kind.to_string(),
        target_uid,
        emoji: canon,
        active,
        changed,
        reactions,
        hub_delivery: "local".into(),
        woke_author: !woken.is_empty(),
    })
}

/// Read current canonical reactions for one target (resolving live agent names).
#[nolog]
pub async fn list_for_target<C: GenericClient + Sync>(
    client: &C,
    org_id: i64,
    target_kind: &str,
    target_uid: &str,
) -> Result<Vec<Value>> {
    let rows = client
        .query(
            "SELECT r.actor_kind, r.actor_id, COALESCE(a.name, r.actor_name) AS by_name, r.emoji, r.created_at
               FROM ot.mail_reactions r
               LEFT JOIN ot.agents a
                 ON r.actor_kind = 'agent' AND a.org_id = r.org_id AND a.id::text = r.actor_id
              WHERE r.org_id = $1 AND r.target_kind = $2 AND r.target_uid = $3
              ORDER BY r.created_at ASC, r.id ASC",
            &[&org_id, &target_kind, &target_uid],
        )
        .await?;
    Ok(rows
        .into_iter()
        .map(|r| {
            let actor_kind: String = r.get(0);
            let actor_id: String = r.get(1);
            let by: String = r.get(2);
            let emoji: String = r.get(3);
            let at: DateTime<Utc> = r.get(4);
            json!({
                "emoji": emoji,
                "by": by,
                "actor_kind": actor_kind,
                "actor_id": actor_id,
                "at": iso(at),
            })
        })
        .collect())
}

/// Batch-load reactions for many targets `(&target_kind, &target_uid)` in one query.
#[nolog]
pub async fn load_for_targets<C: GenericClient + Sync>(
    client: &C,
    org_id: i64,
    targets: &[(&str, &str)],
) -> Result<HashMap<(String, String), Vec<Value>>> {
    if targets.is_empty() {
        return Ok(HashMap::new());
    }
    let mut mail_uids: Vec<String> = Vec::new();
    let mut oi_uids: Vec<String> = Vec::new();
    let mut seen_mail: HashSet<&str> = HashSet::new();
    let mut seen_oi: HashSet<&str> = HashSet::new();
    for &(k, u) in targets {
        if u.is_empty() {
            continue;
        }
        if k == "org_inbox" {
            if seen_oi.insert(u) {
                oi_uids.push(u.to_string());
            }
        } else if seen_mail.insert(u) {
            mail_uids.push(u.to_string());
        }
    }
    if mail_uids.is_empty() && oi_uids.is_empty() {
        return Ok(HashMap::new());
    }
    let rows = client
        .query(
            "SELECT r.target_kind, r.target_uid, r.actor_kind, r.actor_id,
                    COALESCE(a.name, r.actor_name) AS by_name, r.emoji, r.created_at
               FROM ot.mail_reactions r
               LEFT JOIN ot.agents a
                 ON r.actor_kind = 'agent' AND a.org_id = r.org_id AND a.id::text = r.actor_id
              WHERE r.org_id = $1
                AND ((r.target_kind = 'mail' AND r.target_uid = ANY($2))
                  OR (r.target_kind = 'org_inbox' AND r.target_uid = ANY($3)))
              ORDER BY r.created_at ASC, r.id ASC",
            &[&org_id, &mail_uids, &oi_uids],
        )
        .await?;
    let mut map: HashMap<(String, String), Vec<Value>> = HashMap::new();
    for r in rows {
        let tk: String = r.get(0);
        let tu: String = r.get(1);
        let entry = json!({
            "emoji": r.get::<_, String>(5),
            "by": r.get::<_, String>(4),
            "actor_kind": r.get::<_, String>(2),
            "actor_id": r.get::<_, String>(3),
            "at": iso(r.get::<_, DateTime<Utc>>(6)),
        });
        map.entry((tk, tu)).or_default().push(entry);
    }
    Ok(map)
}

/// Attach `"reactions": [...]` to `mail_entry`-shaped JSON objects (omitting when empty).
/// Uses `org_row` -> `('org_inbox', org_row)` when present, otherwise `('mail', id)`.
#[nolog]
pub async fn attach_to_mail_entries<C: GenericClient + Sync>(
    client: &C,
    org_id: i64,
    entries: &mut [Value],
) -> Result<()> {
    if entries.is_empty() {
        return Ok(());
    }
    let keys: Vec<(String, String)> = entries
        .iter()
        .map(|e| {
            if let Some(org_row) = e["org_row"].as_str().filter(|s| !s.is_empty()) {
                ("org_inbox".to_string(), org_row.to_string())
            } else if e["box"].as_str() == Some("org") {
                ("org_inbox".to_string(), e["id"].as_str().unwrap_or("").to_string())
            } else {
                ("mail".to_string(), e["id"].as_str().unwrap_or("").to_string())
            }
        })
        .collect();
    let refs: Vec<(&str, &str)> = keys.iter().map(|(k, u)| (k.as_str(), u.as_str())).collect();
    let map = load_for_targets(client, org_id, &refs).await?;
    for (entry, key) in entries.iter_mut().zip(keys.into_iter()) {
        if let Some(rx) = map.get(&key).filter(|v| !v.is_empty()) {
            if let Some(obj) = entry.as_object_mut() {
                obj.insert("reactions".into(), Value::Array(rx.clone()));
            }
        }
    }
    Ok(())
}

/// Attach `"reactions": [...]` to `org_inbox`-shaped JSON objects (`('org_inbox', id)`), omitting when empty.
#[nolog]
pub async fn attach_to_org_inbox_entries<C: GenericClient + Sync>(
    client: &C,
    org_id: i64,
    entries: &mut [Value],
) -> Result<()> {
    if entries.is_empty() {
        return Ok(());
    }
    let keys: Vec<String> = entries.iter().map(|e| e["id"].as_str().unwrap_or("").to_string()).collect();
    let refs: Vec<(&str, &str)> = keys.iter().map(|u| ("org_inbox", u.as_str())).collect();
    let map = load_for_targets(client, org_id, &refs).await?;
    for (entry, uid) in entries.iter_mut().zip(keys.into_iter()) {
        if let Some(rx) = map.get(&("org_inbox".to_string(), uid)).filter(|v| !v.is_empty()) {
            if let Some(obj) = entry.as_object_mut() {
                obj.insert("reactions".into(), Value::Array(rx.clone()));
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------- Passive [ORG NOTICES] digest

struct NoticeRow {
    id: i64,
    target_kind: String,
    target_uid: String,
    actor_kind: String,
    actor_id: String,
    by: String,
    emoji: String,
    delta: String,
    at: DateTime<Utc>,
}

#[nolog]
fn actor_current_emojis(live_list: Option<&Vec<Value>>, actor_kind: &str, actor_id: &str) -> Vec<String> {
    let mut out = Vec::new();
    for item in live_list.into_iter().flatten() {
        if item["actor_kind"].as_str() == Some(actor_kind) && item["actor_id"].as_str() == Some(actor_id) {
            if let Some(emoji) = item["emoji"].as_str().filter(|s| !s.is_empty()) {
                let s = emoji.to_string();
                if !out.contains(&s) {
                    out.push(s);
                }
            }
        }
    }
    out
}

#[nolog]
fn notice_card_sender(actor_kind: &str, actor_id: &str, live_name: &str) -> String {
    match actor_kind {
        "user" => "@user".into(),
        "agent" => live_name.to_string(),
        _ => actor_id.to_string(),
    }
}

#[nolog]
async fn format_notices_and_cards<C: GenericClient + Sync>(
    client: &C,
    org_id: i64,
    rows: Vec<NoticeRow>,
) -> Result<ClaimedNotices> {
    if rows.is_empty() {
        return Ok(ClaimedNotices::default());
    }
    // Group by (target_kind, target_uid) ordered by latest notice id.
    let mut order: Vec<(String, String)> = Vec::new();
    let mut grouped: HashMap<(String, String), Vec<NoticeRow>> = HashMap::new();
    for r in rows {
        let key = (r.target_kind.clone(), r.target_uid.clone());
        if !grouped.contains_key(&key) {
            order.push(key.clone());
        }
        grouped.entry(key).or_default().push(r);
    }
    // Sort targets by most recent activity ascending, keeping the newest MAX_NOTICE_MESSAGES_PER_TURN
    // and collapsing older targets into one overflow line.
    order.sort_by_key(|k| grouped[k].iter().map(|r| r.id).max().unwrap_or(0));
    let overflow_count = order.len().saturating_sub(MAX_NOTICE_MESSAGES_PER_TURN);
    let overflow_at = if overflow_count > 0 {
        order[..overflow_count]
            .iter()
            .filter_map(|k| grouped[k].iter().map(|r| r.at).max())
            .max()
            .unwrap_or_else(Utc::now)
    } else {
        Utc::now()
    };
    let shown_keys: Vec<(String, String)> = order.into_iter().skip(overflow_count).collect();

    // Batch-load target gists, reply quotes, and live current reactions in two queries.
    let mail_uids: Vec<String> = shown_keys.iter().filter(|(k, _)| k == "mail").map(|(_, u)| u.clone()).collect();
    let oi_uids: Vec<String> = shown_keys.iter().filter(|(k, _)| k == "org_inbox").map(|(_, u)| u.clone()).collect();
    let mut gists: HashMap<(String, String), String> = HashMap::new();
    let mut reply_quotes: HashMap<(String, String), Value> = HashMap::new();
    if !mail_uids.is_empty() {
        for r in client
            .query(
                "SELECT uid, sender, recipient_kind, recipient_name, left(body, 400), created_at
                   FROM ot.mail
                  WHERE org_id = $1 AND uid = ANY($2)",
                &[&org_id, &mail_uids],
            )
            .await?
        {
            let uid: String = r.get(0);
            let sender: String = r.get(1);
            let recipient_kind: String = r.get(2);
            let recipient_name: String = r.get(3);
            let body: String = r.get(4);
            let created_at: DateTime<Utc> = r.get(5);
            gists.insert(("mail".into(), uid.clone()), gist(&body, 60));
            reply_quotes.insert(
                ("mail".into(), uid.clone()),
                mail_reply_quote(&uid, &sender, &recipient_kind, &recipient_name, &body, created_at),
            );
        }
    }
    if !oi_uids.is_empty() {
        for r in client
            .query(
                "SELECT o.uid, o.dir, o.peer, COALESCE(a.name, o.by_name) AS by_name, o.net_id, left(o.body, 400), o.at
                   FROM ot.org_inbox o
                   LEFT JOIN ot.agents a ON a.id = o.sender_agent_id
                  WHERE o.org_id = $1 AND o.uid = ANY($2)",
                &[&org_id, &oi_uids],
            )
            .await?
        {
            let uid: String = r.get(0);
            let dir: String = r.get(1);
            let peer: String = r.get(2);
            let by_name: Option<String> = r.get(3);
            let net_id: Option<String> = r.get(4);
            let body: String = r.get(5);
            let at: DateTime<Utc> = r.get(6);
            gists.insert(("org_inbox".into(), uid.clone()), gist(&body, 60));
            reply_quotes.insert(
                ("org_inbox".into(), uid.clone()),
                org_inbox_reply_quote(&uid, &dir, &peer, by_name.as_deref(), net_id.as_deref(), &body, at),
            );
        }
    }
    let target_refs: Vec<(&str, &str)> = shown_keys.iter().map(|(k, u)| (k.as_str(), u.as_str())).collect();
    let live_rx = load_for_targets(client, org_id, &target_refs).await?;

    let mut notice_lines: Vec<(String, String)> = Vec::with_capacity(shown_keys.len() + usize::from(overflow_count > 0));
    let mut transcript_rows: Vec<Value> = Vec::with_capacity(shown_keys.len() + usize::from(overflow_count > 0));
    for key in shown_keys {
        let items = &grouped[&key];
        let latest_at = items.iter().map(|r| r.at).max().unwrap_or_else(Utc::now);
        let latest_iso = iso(latest_at);

        // Group actor clauses deterministically by earliest notice id.
        let mut actor_order: Vec<(String, String)> = Vec::new();
        let mut actor_map: HashMap<(String, String), (String, Vec<String>, Vec<String>)> = HashMap::new();
        for item in items {
            let akey = (item.actor_kind.clone(), item.actor_id.clone());
            if !actor_map.contains_key(&akey) {
                actor_order.push(akey.clone());
                actor_map.insert(akey.clone(), (item.by.clone(), Vec::new(), Vec::new()));
            }
            let entry = actor_map.get_mut(&akey).unwrap();
            if item.delta == "removed" {
                entry.1.push(item.emoji.clone());
            } else {
                entry.2.push(item.emoji.clone());
            }
        }
        let mut clauses: Vec<String> = Vec::new();
        for akey in actor_order.iter().take(MAX_NOTICE_ACTORS_PER_MESSAGE) {
            let (name, removed, added) = &actor_map[akey];
            let mut verbs = Vec::new();
            if !removed.is_empty() {
                verbs.push(format!("removed {}", removed.join(" ")));
            }
            if !added.is_empty() {
                verbs.push(format!("added {}", added.join(" ")));
            }
            clauses.push(format!("{name} {}", verbs.join(", ")));
        }
        let extra_actors = actor_order.len().saturating_sub(MAX_NOTICE_ACTORS_PER_MESSAGE);
        if extra_actors > 0 {
            clauses.push(format!("+{extra_actors} more"));
        }

        // Summarize current live counts ordered by earliest created_at (already sorted by load_for_targets).
        let live_list = live_rx.get(&key);
        let summary = match live_list {
            Some(list) if !list.is_empty() => {
                let mut e_order: Vec<String> = Vec::new();
                let mut counts: BTreeMap<String, usize> = BTreeMap::new();
                for x in list {
                    let e = x["emoji"].as_str().unwrap_or("").to_string();
                    if !counts.contains_key(&e) {
                        e_order.push(e.clone());
                    }
                    *counts.entry(e).or_insert(0) += 1;
                }
                e_order.into_iter().map(|e| format!("{e}×{}", counts[&e])).collect::<Vec<_>>().join(", ")
            }
            _ => "none".into(),
        };

        let target_gist = gists.get(&key).map(String::as_str).unwrap_or("");
        let line = if target_gist.is_empty() {
            format!("Reaction updates on {}: {} (now: {summary})", key.1, clauses.join("; "))
        } else {
            format!("Reaction updates on {} (\"{target_gist}\"): {} (now: {summary})", key.1, clauses.join("; "))
        };
        notice_lines.push((latest_iso.clone(), line));

        // Build ONE transcript reaction card matching this notice line (USER 2026-12-07 m7b3bc78d2725).
        let (card_from, card_body) = if actor_order.len() == 1 {
            let akey = &actor_order[0];
            let (name, removed, _) = &actor_map[akey];
            let current = actor_current_emojis(live_list, &akey.0, &akey.1);
            let from = notice_card_sender(&akey.0, &akey.1, name);
            let body = if !current.is_empty() && !removed.is_empty() {
                format!("Changed reaction: {}, removed {}", current.join(" "), removed.join(" "))
            } else if !current.is_empty() {
                format!("Changed reaction: {}", current.join(" "))
            } else {
                format!("Removed reaction {}", removed.join(" "))
            };
            (from, body)
        } else {
            let mut parts: Vec<String> = Vec::new();
            let mut all_removed = extra_actors == 0;
            for akey in actor_order.iter().take(MAX_NOTICE_ACTORS_PER_MESSAGE) {
                let (name, removed, _) = &actor_map[akey];
                let current = actor_current_emojis(live_list, &akey.0, &akey.1);
                if !current.is_empty() {
                    all_removed = false;
                    if !removed.is_empty() {
                        parts.push(format!("{name}: {}, removed {}", current.join(" "), removed.join(" ")));
                    } else {
                        parts.push(format!("{name}: {}", current.join(" ")));
                    }
                } else {
                    parts.push(format!("{name} removed {}", removed.join(" ")));
                }
            }
            if extra_actors > 0 {
                parts.push(format!("+{extra_actors} more"));
            }
            let prefix = if all_removed { "Removed reactions: " } else { "Changed reactions: " };
            ("@system".to_string(), format!("{prefix}{}", parts.join("; ")))
        };
        let mut card = serde_json::Map::new();
        card.insert("from".into(), json!(card_from));
        card.insert("kind".into(), json!("reaction"));
        card.insert("body".into(), json!(card_body));
        card.insert("at".into(), json!(latest_iso));
        card.insert("notice".into(), json!(false));
        if let Some(rt) = reply_quotes.get(&key) {
            card.insert("reply_to".into(), rt.clone());
            card.insert("replies".into(), json!([rt.clone()]));
        }
        transcript_rows.push(Value::Object(card));
    }

    if overflow_count > 0 {
        let overflow_iso = iso(overflow_at);
        let overflow_line = format!("(+{overflow_count} older messages with reaction changes; inspect via orgtree_inbox)");
        notice_lines.push((overflow_iso.clone(), overflow_line.clone()));
        transcript_rows.push(json!({
            "from": "@system",
            "kind": "reaction",
            "body": overflow_line,
            "at": overflow_iso,
            "notice": false,
        }));
    }
    Ok(ClaimedNotices { notice_lines, transcript_rows })
}

/// Passive reaction notices claimed for a turn: the unchanged `[ORG NOTICES]` text
/// lines sent to the agent plus the matching transcript reaction-card rows.
#[derive(Debug, Clone, Default)]
pub struct ClaimedNotices {
    pub notice_lines: Vec<(String, String)>,
    pub transcript_rows: Vec<Value>,
}

/// Claim pending passive reaction notices for `agent_id` into `turn_id` inside `start_turn`'s tx
/// and format them for `[ORG NOTICES]` along with their transcript reaction cards.
#[logged]
pub async fn claim_notices_for_turn(
    tx: &Transaction<'_>,
    org_id: i64,
    agent_id: i64,
    turn_id: i64,
) -> Result<ClaimedNotices> {
    let rows = tx
        .query(
            "WITH claimed AS (
               UPDATE ot.mail_reaction_notices
                  SET claimed_turn = $3
                WHERE org_id = $1 AND recipient_id = $2
                  AND claimed_turn IS NULL AND delivered_turn IS NULL
                RETURNING id, org_id, target_kind, target_uid, actor_kind, actor_id, actor_name, emoji, delta, at
             )
             SELECT c.id, c.target_kind, c.target_uid, c.actor_kind, c.actor_id,
                    COALESCE(a.name, c.actor_name) AS by_name, c.emoji, c.delta, c.at
               FROM claimed c
               LEFT JOIN ot.agents a
                 ON c.actor_kind = 'agent' AND a.org_id = c.org_id AND a.id::text = c.actor_id
              ORDER BY c.id ASC",
            &[&org_id, &agent_id, &turn_id],
        )
        .await?;
    let items: Vec<NoticeRow> = rows
        .into_iter()
        .map(|r| NoticeRow {
            id: r.get(0),
            target_kind: r.get(1),
            target_uid: r.get(2),
            actor_kind: r.get(3),
            actor_id: r.get(4),
            by: r.get(5),
            emoji: r.get(6),
            delta: r.get(7),
            at: r.get(8),
        })
        .collect();
    format_notices_and_cards(tx, org_id, items).await
}

/// Claim pending passive reaction notices for `agent_id` into `turn_id` inside `start_turn`'s tx
/// and format them for `[ORG NOTICES]`.
#[logged]
pub async fn claim_notices(
    tx: &Transaction<'_>,
    org_id: i64,
    agent_id: i64,
    turn_id: i64,
) -> Result<Vec<(String, String)>> {
    Ok(claim_notices_for_turn(tx, org_id, agent_id, turn_id).await?.notice_lines)
}

/// Read-only preview of pending passive reaction notices for `orgtree_context_inspect`.
#[nolog]
pub async fn preview_notices<C: GenericClient + Sync>(
    client: &C,
    org_id: i64,
    agent_id: i64,
) -> Result<Vec<(String, String)>> {
    let rows = client
        .query(
            "SELECT n.id, n.target_kind, n.target_uid, n.actor_kind, n.actor_id,
                    COALESCE(a.name, n.actor_name) AS by_name, n.emoji, n.delta, n.at
               FROM ot.mail_reaction_notices n
               LEFT JOIN ot.agents a
                 ON n.actor_kind = 'agent' AND a.org_id = n.org_id AND a.id::text = n.actor_id
              WHERE n.org_id = $1 AND n.recipient_id = $2
                AND n.claimed_turn IS NULL AND n.delivered_turn IS NULL
              ORDER BY n.id ASC",
            &[&org_id, &agent_id],
        )
        .await?;
    let items: Vec<NoticeRow> = rows
        .into_iter()
        .map(|r| NoticeRow {
            id: r.get(0),
            target_kind: r.get(1),
            target_uid: r.get(2),
            actor_kind: r.get(3),
            actor_id: r.get(4),
            by: r.get(5),
            emoji: r.get(6),
            delta: r.get(7),
            at: r.get(8),
        })
        .collect();
    Ok(format_notices_and_cards(client, org_id, items).await?.notice_lines)
}

/// Passive reaction notices claimed mid-turn: exact row IDs so delivery acks
/// or releases ONLY that mid-turn batch without touching opening-turn notices.
#[derive(Debug, Clone, Default)]
pub struct ClaimedMidturnNotices {
    pub ids: Vec<i64>,
    pub notice_lines: Vec<(String, String)>,
    pub transcript_rows: Vec<Value>,
}

/// Read-only preview of pending passive reaction notices (with exact row IDs)
/// for mid-turn prompt sizing before atomic claim.
#[nolog]
pub async fn preview_notices_with_ids<C: GenericClient + Sync>(
    client: &C,
    org_id: i64,
    agent_id: i64,
) -> Result<ClaimedMidturnNotices> {
    let rows = client
        .query(
            "SELECT n.id, n.target_kind, n.target_uid, n.actor_kind, n.actor_id,
                    COALESCE(a.name, n.actor_name) AS by_name, n.emoji, n.delta, n.at
               FROM ot.mail_reaction_notices n
               LEFT JOIN ot.agents a
                 ON n.actor_kind = 'agent' AND a.org_id = n.org_id AND a.id::text = n.actor_id
              WHERE n.org_id = $1 AND n.recipient_id = $2
                AND n.claimed_turn IS NULL AND n.delivered_turn IS NULL
              ORDER BY n.id ASC",
            &[&org_id, &agent_id],
        )
        .await?;
    if rows.is_empty() {
        return Ok(ClaimedMidturnNotices::default());
    }
    let items: Vec<NoticeRow> = rows
        .into_iter()
        .map(|r| NoticeRow {
            id: r.get(0),
            target_kind: r.get(1),
            target_uid: r.get(2),
            actor_kind: r.get(3),
            actor_id: r.get(4),
            by: r.get(5),
            emoji: r.get(6),
            delta: r.get(7),
            at: r.get(8),
        })
        .collect();
    let ids: Vec<i64> = items.iter().map(|i| i.id).collect();
    let claimed = format_notices_and_cards(client, org_id, items).await?;
    Ok(ClaimedMidturnNotices {
        ids,
        notice_lines: claimed.notice_lines,
        transcript_rows: claimed.transcript_rows,
    })
}

/// Atomically claim specific pending passive reaction notices for mid-turn
/// delivery inside `turn_id`, re-checking `NOT ot.agent_dnd($2)` under row lock.
#[logged]
pub async fn claim_midturn_notices<C: GenericClient + Sync>(
    client: &C,
    org_id: i64,
    agent_id: i64,
    turn_id: i64,
    ids: &[i64],
) -> Result<ClaimedMidturnNotices> {
    if ids.is_empty() {
        return Ok(ClaimedMidturnNotices::default());
    }
    let rows = client
        .query(
            "WITH claimed AS (
               UPDATE ot.mail_reaction_notices
                  SET claimed_turn = $3
                WHERE id IN (
                      SELECT id FROM ot.mail_reaction_notices
                       WHERE org_id = $1 AND recipient_id = $2
                         AND claimed_turn IS NULL AND delivered_turn IS NULL
                         AND NOT ot.agent_dnd($2)
                         AND id = ANY($4)
                       ORDER BY id ASC FOR UPDATE SKIP LOCKED
                )
                RETURNING id, org_id, target_kind, target_uid, actor_kind, actor_id, actor_name, emoji, delta, at
             )
             SELECT c.id, c.target_kind, c.target_uid, c.actor_kind, c.actor_id,
                    COALESCE(a.name, c.actor_name) AS by_name, c.emoji, c.delta, c.at
               FROM claimed c
               LEFT JOIN ot.agents a
                 ON c.actor_kind = 'agent' AND a.org_id = c.org_id AND a.id::text = c.actor_id
              ORDER BY c.id ASC",
            &[&org_id, &agent_id, &turn_id, &ids],
        )
        .await?;
    if rows.is_empty() {
        return Ok(ClaimedMidturnNotices::default());
    }
    let items: Vec<NoticeRow> = rows
        .into_iter()
        .map(|r| NoticeRow {
            id: r.get(0),
            target_kind: r.get(1),
            target_uid: r.get(2),
            actor_kind: r.get(3),
            actor_id: r.get(4),
            by: r.get(5),
            emoji: r.get(6),
            delta: r.get(7),
            at: r.get(8),
        })
        .collect();
    let claimed_ids: Vec<i64> = items.iter().map(|i| i.id).collect();
    let claimed = format_notices_and_cards(client, org_id, items).await?;
    Ok(ClaimedMidturnNotices {
        ids: claimed_ids,
        notice_lines: claimed.notice_lines,
        transcript_rows: claimed.transcript_rows,
    })
}

/// Mark specific mid-turn claimed reaction notices as delivered without
/// affecting other notices claimed by the same turn (such as opening notices).
#[logged]
pub async fn acknowledge_notice_ids<C: GenericClient + Sync>(client: &C, turn_id: i64, ids: &[i64]) -> Result<u64> {
    if ids.is_empty() {
        return Ok(0);
    }
    let n = client
        .execute(
            "UPDATE ot.mail_reaction_notices
                SET delivered_turn = claimed_turn
              WHERE claimed_turn = $1 AND id = ANY($2) AND delivered_turn IS NULL",
            &[&turn_id, &ids],
        )
        .await?;
    Ok(n)
}

/// Release ONLY the specific mid-turn reaction notice IDs back to pending when
/// a steer/hook delivery fails or is unconsumed, coalescing/cancelling cleanly
/// against any newer pending rows without touching other notices of `turn_id`.
#[logged]
pub async fn release_claimed_notice_ids(engine: &Engine, turn_id: i64, ids: &[i64]) -> Result<()> {
    if ids.is_empty() {
        return Ok(());
    }
    let mut conn = engine.db.get().await?;
    let tx = conn.transaction().await?;
    let targets = tx
        .query(
            "SELECT DISTINCT org_id, target_kind, target_uid
               FROM ot.mail_reaction_notices
              WHERE claimed_turn = $1 AND id = ANY($2) AND delivered_turn IS NULL
              ORDER BY org_id, target_kind, target_uid",
            &[&turn_id, &ids],
        )
        .await?;
    if targets.is_empty() {
        tx.commit().await?;
        return Ok(());
    }
    for t in &targets {
        lock_target(&tx, t.get(0), &t.get::<_, String>(1), &t.get::<_, String>(2)).await?;
    }
    tx.execute(
        "WITH claimed AS (
           SELECT id, org_id, recipient_id, target_kind, target_uid, actor_kind, actor_id, emoji, delta
             FROM ot.mail_reaction_notices
            WHERE claimed_turn = $1 AND id = ANY($2) AND delivered_turn IS NULL
         ),
         cancel_both AS (
           DELETE FROM ot.mail_reaction_notices p
            USING claimed c
            WHERE p.claimed_turn IS NULL AND p.delivered_turn IS NULL
              AND p.org_id = c.org_id AND p.recipient_id = c.recipient_id
              AND p.target_kind = c.target_kind AND p.target_uid = c.target_uid
              AND p.actor_kind = c.actor_kind AND p.actor_id = c.actor_id
              AND p.emoji = c.emoji AND p.delta <> c.delta
            RETURNING c.id AS claimed_id
         ),
         dup_same AS (
           SELECT c.id AS claimed_id
             FROM claimed c
             JOIN ot.mail_reaction_notices p
               ON p.claimed_turn IS NULL AND p.delivered_turn IS NULL
              AND p.org_id = c.org_id AND p.recipient_id = c.recipient_id
              AND p.target_kind = c.target_kind AND p.target_uid = c.target_uid
              AND p.actor_kind = c.actor_kind AND p.actor_id = c.actor_id
              AND p.emoji = c.emoji AND p.delta = c.delta
         ),
         drop_claimed AS (
           DELETE FROM ot.mail_reaction_notices
            WHERE id IN (SELECT claimed_id FROM cancel_both UNION SELECT claimed_id FROM dup_same)
            RETURNING id
         )
         UPDATE ot.mail_reaction_notices
            SET claimed_turn = NULL
          WHERE id IN (SELECT id FROM claimed)
            AND id NOT IN (SELECT id FROM drop_claimed)",
        &[&turn_id, &ids],
    )
    .await?;
    tx.commit().await?;
    Ok(())
}

/// Mark claimed reaction notices for `turn_id` as delivered (called on turn ack).
#[logged]
pub async fn acknowledge_notices<C: GenericClient + Sync>(client: &C, turn_id: i64) -> Result<u64> {
    let n = client
        .execute(
            "UPDATE ot.mail_reaction_notices n
                SET delivered_turn = n.claimed_turn
              WHERE n.claimed_turn = $1 AND n.delivered_turn IS NULL
                AND NOT EXISTS (
                    SELECT 1 FROM ot.opencode_mail_batches b
                     WHERE b.agent_id = n.recipient_id AND n.id = ANY(b.reaction_notice_ids)
                )",
            &[&turn_id],
        )
        .await?;
    Ok(n)
}

/// Release claimed reaction notices back to pending when a turn fails before send,
/// coalescing/cancelling cleanly against any newer pending notices with zero unique-index collisions.
#[logged]
pub async fn release_claimed_notices(engine: &Engine, turn_id: i64) -> Result<()> {
    let mut conn = engine.db.get().await?;
    let tx = conn.transaction().await?;
    // Lock all affected targets in deterministic order so concurrent writers cannot race.
    let targets = tx
        .query(
            "SELECT DISTINCT org_id, target_kind, target_uid
               FROM ot.mail_reaction_notices
              WHERE claimed_turn = $1 AND delivered_turn IS NULL
              ORDER BY org_id, target_kind, target_uid",
            &[&turn_id],
        )
        .await?;
    if targets.is_empty() {
        tx.commit().await?;
        return Ok(());
    }
    for t in &targets {
        lock_target(&tx, t.get(0), &t.get::<_, String>(1), &t.get::<_, String>(2)).await?;
    }
    tx.execute(
        "WITH claimed AS (
           SELECT id, org_id, recipient_id, target_kind, target_uid, actor_kind, actor_id, emoji, delta
             FROM ot.mail_reaction_notices
            WHERE claimed_turn = $1 AND delivered_turn IS NULL
         ),
         cancel_both AS (
           DELETE FROM ot.mail_reaction_notices p
            USING claimed c
            WHERE p.claimed_turn IS NULL AND p.delivered_turn IS NULL
              AND p.org_id = c.org_id AND p.recipient_id = c.recipient_id
              AND p.target_kind = c.target_kind AND p.target_uid = c.target_uid
              AND p.actor_kind = c.actor_kind AND p.actor_id = c.actor_id
              AND p.emoji = c.emoji AND p.delta <> c.delta
            RETURNING c.id AS claimed_id
         ),
         dup_same AS (
           SELECT c.id AS claimed_id
             FROM claimed c
             JOIN ot.mail_reaction_notices p
               ON p.claimed_turn IS NULL AND p.delivered_turn IS NULL
              AND p.org_id = c.org_id AND p.recipient_id = c.recipient_id
              AND p.target_kind = c.target_kind AND p.target_uid = c.target_uid
              AND p.actor_kind = c.actor_kind AND p.actor_id = c.actor_id
              AND p.emoji = c.emoji AND p.delta = c.delta
         ),
         drop_claimed AS (
           DELETE FROM ot.mail_reaction_notices
            WHERE id IN (SELECT claimed_id FROM cancel_both UNION SELECT claimed_id FROM dup_same)
            RETURNING id
         )
         UPDATE ot.mail_reaction_notices
            SET claimed_turn = NULL
          WHERE id IN (SELECT id FROM claimed)
            AND id NOT IN (SELECT id FROM drop_claimed)",
        &[&turn_id],
    )
    .await?;
    tx.commit().await?;
    Ok(())
}

/// Recovery helper called on engine startup (`mail::recover_deliveries`): settle notices
/// for turns that actually sent (`sent_at IS NOT NULL`) and release notices for turns
/// that died before send (`sent_at IS NULL` or missing turn).
#[logged]
pub async fn recover_claimed_notices(engine: &Engine) -> Result<()> {
    let client = engine.db.get().await?;
    client
        .execute(
            "UPDATE ot.mail_reaction_notices n
                SET delivered_turn = n.claimed_turn
               FROM ot.turns t
              WHERE n.claimed_turn = t.id AND n.delivered_turn IS NULL AND t.sent_at IS NOT NULL",
            &[],
        )
        .await?;
    let unsent_turns: Vec<i64> = client
        .query(
            "SELECT DISTINCT n.claimed_turn
               FROM ot.mail_reaction_notices n
               LEFT JOIN ot.turns t ON t.id = n.claimed_turn
              WHERE n.claimed_turn IS NOT NULL AND n.delivered_turn IS NULL
                AND (t.id IS NULL OR t.sent_at IS NULL)",
            &[],
        )
        .await?
        .into_iter()
        .map(|r| r.get(0))
        .collect();
    drop(client);
    for tid in unsent_turns {
        release_claimed_notices(engine, tid).await?;
    }
    Ok(())
}

/// Scoped recovery for specific cut turns (`mail::recover_turns`): never touches
/// other live agents' currently-starting turns.
#[logged]
pub async fn recover_claimed_notices_for_turns(engine: &Engine, turns: &[i64]) -> Result<()> {
    if turns.is_empty() {
        return Ok(());
    }
    let client = engine.db.get().await?;
    client
        .execute(
            "UPDATE ot.mail_reaction_notices n
                SET delivered_turn = n.claimed_turn
               FROM ot.turns t
              WHERE n.claimed_turn = ANY($1) AND n.claimed_turn = t.id
                AND n.delivered_turn IS NULL AND t.sent_at IS NOT NULL",
            &[&turns],
        )
        .await?;
    let unsent: Vec<i64> = client
        .query(
            "SELECT DISTINCT n.claimed_turn
               FROM ot.mail_reaction_notices n
               LEFT JOIN ot.turns t ON t.id = n.claimed_turn
              WHERE n.claimed_turn = ANY($1) AND n.delivered_turn IS NULL
                AND (t.id IS NULL OR t.sent_at IS NULL)",
            &[&turns],
        )
        .await?
        .into_iter()
        .map(|r| r.get(0))
        .collect();
    drop(client);
    for tid in unsent {
        release_claimed_notices(engine, tid).await?;
    }
    Ok(())
}

/// Commit one Mail hub 2.9.0 reaction poll page atomically with `ot.net_reaction_cursors`.
#[logged]
#[allow(clippy::too_many_arguments)]
pub async fn apply_hub_reaction_page(
    engine: &Arc<Engine>,
    org_id: i64,
    hub_id: &str,
    our_net_slug: &str,
    changes: &[HubReactionChange],
    new_cursor: &str,
    bootstrap: bool,
    more: bool,
) -> Result<()> {
    let mut conn = engine.db.get().await?;
    let tx = conn.transaction().await?;
    let org_settings: Value = tx
        .query_one("SELECT settings FROM ot.orgs WHERE id = $1", &[&org_id])
        .await?
        .get(0);

    let mut all_woken: Vec<i64> = Vec::new();
    let mut all_noticed: Vec<i64> = Vec::new();
    let mut all_changes: Vec<Change> = Vec::new();

    for change in changes {
        let oi_row = tx
            .query_opt(
                "SELECT uid, dir, peer, body, at, sender_agent_id, by_name, net_id, hub, hub_thread, state
                   FROM ot.org_inbox
                  WHERE org_id = $1 AND net_id = $2 AND set_aside_at IS NULL
                  ORDER BY id LIMIT 1",
                &[&org_id, &change.message_id],
            )
            .await?;
        let Some(r) = oi_row else {
            continue;
        };
        let oi = OrgInboxTarget {
            uid: r.get(0),
            dir: r.get(1),
            peer: r.get(2),
            body: r.get(3),
            at: r.get(4),
            sender_agent_id: r.get(5),
            by_name: r.get(6),
            net_id: r.get(7),
            hub: r.get(8),
            hub_thread: r.get(9),
            state: r.get(10),
        };
        lock_target(&tx, org_id, "org_inbox", &oi.uid).await?;

        // 1. Canonicalize & deduplicate incoming snapshot for THIS hub, skipping our own org's hub echo.
        let mut hub_set: BTreeMap<(String, String), DateTime<Utc>> = BTreeMap::new();
        for item in &change.reactions {
            if item.by.eq_ignore_ascii_case(our_net_slug) {
                continue;
            }
            let Ok(canon) = emoji::canonicalize(&item.emoji) else {
                continue;
            };
            hub_set
                .entry((item.by.clone(), canon))
                .and_modify(|prev| {
                    if item.at < *prev {
                        *prev = item.at;
                    }
                })
                .or_insert(item.at);
        }

        // 2. Replace ot.net_hub_reactions strictly for (org_id, hub_id, oi.uid) — other hubs stay untouched.
        tx.execute(
            "DELETE FROM ot.net_hub_reactions WHERE org_id = $1 AND hub_id = $2 AND org_inbox_uid = $3",
            &[&org_id, &hub_id, &oi.uid],
        )
        .await?;
        for ((actor_slug, canon), at) in &hub_set {
            tx.execute(
                "INSERT INTO ot.net_hub_reactions (org_id, hub_id, org_inbox_uid, actor_slug, emoji, at)
                 VALUES ($1, $2, $3, $4, $5, $6)",
                &[&org_id, &hub_id, &oi.uid, actor_slug, canon, at],
            )
            .await?;
        }

        // 3. Recompute lossless multi-hub union across ALL hubs for (org_id, oi.uid).
        let union_rows = tx
            .query(
                "SELECT actor_slug, emoji, min(at) AS first_at
                   FROM ot.net_hub_reactions
                  WHERE org_id = $1 AND org_inbox_uid = $2
                  GROUP BY actor_slug, emoji",
                &[&org_id, &oi.uid],
            )
            .await?;
        let mut desired: BTreeMap<(String, String), DateTime<Utc>> = BTreeMap::new();
        for ur in union_rows {
            let slug: String = ur.get(0);
            let emoji_s: String = ur.get(1);
            let first_at: DateTime<Utc> = ur.get(2);
            desired.insert((format!("@net:{slug}"), emoji_s), first_at);
        }

        // 4. Diff against currently persisted external ('net') reactions in ot.mail_reactions.
        let existing_rows = tx
            .query(
                "SELECT actor_id, emoji FROM ot.mail_reactions
                  WHERE org_id = $1 AND target_kind = 'org_inbox' AND target_uid = $2 AND actor_kind = 'net'",
                &[&org_id, &oi.uid],
            )
            .await?;
        let mut current: HashSet<(String, String)> = HashSet::with_capacity(existing_rows.len());
        for er in existing_rows {
            current.insert((er.get(0), er.get(1)));
        }

        let mut added: Vec<(DateTime<Utc>, String, String)> = desired
            .iter()
            .filter(|(k, _)| !current.contains(*k))
            .map(|((actor_id, emoji_s), &at)| (at, actor_id.clone(), emoji_s.clone()))
            .collect();
        // Deterministic offline catch-up ordering: (at ASC, actor_id ASC, emoji ASC).
        added.sort();

        let mut removed: Vec<(String, String)> = current
            .iter()
            .filter(|k| !desired.contains_key(*k))
            .cloned()
            .collect();
        removed.sort();

        for (at, actor_id, emoji_s) in &added {
            tx.execute(
                "INSERT INTO ot.mail_reactions
                   (org_id, target_kind, target_uid, actor_kind, actor_id, actor_name, emoji, created_at)
                 VALUES ($1, 'org_inbox', $2, 'net', $3, $3, $4, $5)
                 ON CONFLICT (org_id, target_kind, target_uid, actor_kind, actor_id, emoji) DO NOTHING",
                &[&org_id, &oi.uid, actor_id, emoji_s, at],
            )
            .await?;
        }
        for (actor_id, emoji_s) in &removed {
            tx.execute(
                "DELETE FROM ot.mail_reactions
                  WHERE org_id = $1 AND target_kind = 'org_inbox' AND target_uid = $2
                    AND actor_kind = 'net' AND actor_id = $3 AND emoji = $4",
                &[&org_id, &oi.uid, actor_id, emoji_s],
            )
            .await?;
        }

        let target = ResolvedTarget::OrgInbox(oi);
        let mut target_woken: Vec<i64> = Vec::new();
        let mut target_noticed: Vec<i64> = Vec::new();

        if bootstrap {
            // First-ever upgrade bootstrap: seed state and latch historical reacted messages silently
            // (0 wakes, 0 notices) so upgrading from 4.9.x -> 4.10.0 never causes a wake storm.
            if let Some((_, first_actor_id, first_emoji)) = added.first() {
                tx.execute(
                    "INSERT INTO ot.mail_reaction_state
                       (org_id, target_kind, target_uid, first_actor_kind, first_actor_id, first_emoji)
                     VALUES ($1, 'org_inbox', $2, 'net', $3, $4)
                     ON CONFLICT (org_id, target_kind, target_uid) DO NOTHING",
                    &[&org_id, &target.uid(), first_actor_id, first_emoji],
                )
                .await?;
            }
        } else {
            for (at, actor_id, emoji_s) in &added {
                let actor = Actor {
                    kind: "net",
                    id: actor_id.clone(),
                    name: actor_id.clone(),
                };
                let (w, n) = apply_author_effects(engine, &tx, org_id, &org_settings, &target, &actor, emoji_s, Op::Add, *at).await?;
                target_woken.extend(w);
                target_noticed.extend(n);
            }
            let now = Utc::now();
            for (actor_id, emoji_s) in &removed {
                let actor = Actor {
                    kind: "net",
                    id: actor_id.clone(),
                    name: actor_id.clone(),
                };
                let (_, n) = apply_author_effects(engine, &tx, org_id, &org_settings, &target, &actor, emoji_s, Op::Remove, now).await?;
                target_noticed.extend(n);
            }
        }

        if !added.is_empty() || !removed.is_empty() {
            let ch = collect_changes(&tx, org_id, &target, &target_woken).await?;
            all_changes.extend(ch);
            all_woken.extend(target_woken);
            all_noticed.extend(target_noticed);
        }
    }

    // 5. Persist hub cursor atomically in the exact same transaction.
    let stored_cursor = crate::net::reactions::encode_stored_cursor(bootstrap, more, new_cursor);
    tx.execute(
        "INSERT INTO ot.net_reaction_cursors (org_id, hub_id, cursor)
         VALUES ($1, $2, $3)
         ON CONFLICT (org_id, hub_id) DO UPDATE SET cursor = EXCLUDED.cursor",
        &[&org_id, &hub_id, &stored_cursor],
    )
    .await?;

    tx.commit().await?;
    drop(conn);

    all_woken.sort_unstable();
    all_woken.dedup();
    all_noticed.sort_unstable();
    all_noticed.dedup();
    if !all_woken.is_empty() || !all_noticed.is_empty() || !all_changes.is_empty() {
        notify_wakes(engine, org_id, &all_woken, &all_noticed, all_changes);
    }
    Ok(())
}

/// Terminal outbound hub refusal (`403`/`404`/`422`): drop the pending op (if `op` still matches)
/// and revert optimistic internal `'add'` rows in `ot.mail_reactions`.
#[logged]
pub async fn revert_outbound_add(
    engine: &Arc<Engine>,
    pending_id: i64,
    org_id: i64,
    org_inbox_uid: &str,
    emoji: &str,
    sent_op: &str,
) -> Result<bool> {
    let mut conn = engine.db.get().await?;
    let tx = conn.transaction().await?;
    lock_target(&tx, org_id, "org_inbox", org_inbox_uid).await?;

    let deleted = tx
        .query_opt(
            "DELETE FROM ot.net_pending_reactions WHERE id = $1 AND op = $2 RETURNING 1",
            &[&pending_id, &sent_op],
        )
        .await?
        .is_some();

    let mut ch: Vec<Change> = Vec::new();
    let mut reverted = false;
    if deleted && sent_op == "add" {
        let n = tx
            .execute(
                "DELETE FROM ot.mail_reactions
                  WHERE org_id = $1 AND target_kind = 'org_inbox' AND target_uid = $2
                    AND actor_kind IN ('agent', 'user') AND emoji = $3",
                &[&org_id, &org_inbox_uid, &emoji],
            )
            .await?;
        if n > 0 {
            reverted = true;
            if let Some(oi) = load_org_inbox_target(&*tx, org_id, org_inbox_uid).await? {
                ch = collect_changes(&tx, org_id, &ResolvedTarget::OrgInbox(oi), &[]).await?;
            } else {
                ch.push(Change::OrgInbox);
            }
        }
    }

    tx.commit().await?;
    drop(conn);

    if !ch.is_empty() {
        changes::notify_id(engine, org_id, ch);
    }
    Ok(reverted)
}
