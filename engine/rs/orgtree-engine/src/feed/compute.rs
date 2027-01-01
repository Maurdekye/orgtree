//! Database reads behind the feed: every read is keyed (ids, one org, one
//! agent) or a LIMITed newest-first window over an index. Nothing here grows
//! with inactive history.

use std::collections::HashMap;

use anyhow::Result;
use serde_json::{json, Value};
use tokio_postgres::Client;

use crate::domain::tree::{ask_card, ts};

/// Window sizes (newest first).
pub const EVENTS_WINDOW: i64 = 300;
pub const USER_LOG_WINDOW: i64 = 200;
pub const USER_SENT_WINDOW: i64 = 200;
pub const USER_PENDING_WINDOW: i64 = 500;

#[cfg(test)]
mod mention_attention_tests {
    use super::*;
    #[test]
    fn user_mentions_get_mailbox_attention_without_forging_urgency() {
        for sender in ["agent", "project", "@org:outside"] {
            let m=mail_entry(&json!({"uid":"m1","sender":sender,"body":"Ready @user.","recipient_kind":"user","urgent":false}));
            assert_eq!(m["mailbox_attention"],true,"mention should enter urgent attention path");
            assert_ne!(m["urgent"],true);
            assert!(m.get("urgent_reason").is_none());
        }
    }
    #[test]
    fn visible_subject_and_reply_snapshots_qualify() {
        for extra in [json!({"ev":{"subject":"Review @user"}}),json!({"reply_to":{"gist":"Quoted @user"}}),json!({"replies":[{"quoted_context":"For @user"}]}),json!({"ev":{"quote":{"gist":"See @user"}}})] {
            let mut raw=json!({"body":"ordinary","urgent":false,"recipient_kind":"user"});
            raw.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            assert_eq!(mail_entry(&raw)["mailbox_attention"],true,"visible quoted mention qualifies");
        }
    }
    #[test]
    fn ordinary_and_non_tokens_remain_ordinary() {
        for body in ["plain", "email@user.com", "@username", "/@user/path", "@user-name"] {
            assert_ne!(mail_entry(&json!({"body":body}))["mailbox_attention"],true);
        }
    }
    #[test]
    fn summaries_and_native_attention_share_the_mail_predicate() {
        for source in [include_str!("groups.rs"),include_str!("../domain/notices.rs")] {
            assert!(source.contains("mail_attention::pending_summary"),"summary and native notice must use same eligibility");
        }
    }
}
pub const MAILBOX_WINDOW: i64 = 150;
pub const HISTORY_WINDOW: i64 = 200;
pub const ASK_HISTORY_KEEP: i64 = 12;

const AGENT_SQL: &str = r#"
WITH target_a AS MATERIALIZED (
  SELECT a.* FROM ot.agents a WHERE __AGENT_FILTER__
),
target_docs AS MATERIALIZED (
  SELECT d.id, d.org_id, d.agent_id, d.slug, d.title, d.at, d.viewed_at, d.format, d.bytes, d.presented_by,
         a.name AS a_name, a.kind AS a_kind, a.state AS a_state, a.tier AS a_tier,
         a.created_at AS a_created_at, a.extra AS a_extra
    FROM target_a a
    CROSS JOIN LATERAL (
      SELECT id, org_id, agent_id, slug, title, at, viewed_at, format, bytes, presented_by
        FROM ot.documents
       WHERE agent_id = a.id AND NOT dismissed
       ORDER BY at DESC, id DESC
       LIMIT 20
    ) d
),
matched_docs AS MATERIALIZED (
  SELECT d.id, d.org_id, d.agent_id, d.slug, d.title, d.at, d.viewed_at, d.format, d.bytes, d.presented_by,
         d.a_name, d.a_kind, d.a_state, d.a_tier,
         p.id AS p_id, p.state AS p_state, p.tier AS p_tier
    FROM target_docs d
    LEFT JOIN ot.agents p
      ON d.a_kind = 'project' AND d.presented_by IS NOT NULL
     AND p.org_id = d.org_id AND p.name = d.presented_by
     AND p.state <> 'deleted' AND p.kind = 'agent'
     AND (p.created_at <= d.at
          OR (d.a_extra ? 'ported' AND p.extra ? 'ported' AND p.created_at = d.a_created_at))
),
needed_names AS MATERIALIZED (
  SELECT DISTINCT m.presented_by AS name
    FROM matched_docs m
   WHERE m.p_id IS NOT NULL
),
deleted_presenters AS MATERIALIZED (
  SELECT del.name, max(coalesce(del.archived_at, del.created_at)) AS last_at
    FROM ot.agents del
   WHERE del.org_id = $1
     AND del.kind = 'agent'
     AND del.state = 'deleted'
     AND EXISTS (SELECT 1 FROM needed_names)
     AND del.name = ANY(ARRAY(SELECT name FROM needed_names))
   GROUP BY del.name
),
docs_by_agent AS (
  SELECT m.agent_id,
         jsonb_agg(jsonb_build_object(
           'id', m.slug, 'title', m.title, 'at', m.at, 'viewed_at', m.viewed_at,
           'format', m.format, 'bytes', m.bytes, 'node', m.a_name,
           'presented_by', CASE WHEN m.a_kind = 'agent' THEN m.a_name ELSE coalesce(m.presented_by, m.a_name) END,
           'presenter_tier', CASE WHEN m.a_kind = 'agent' THEN CASE WHEN m.a_state <> 'deleted' THEN m.a_tier ELSE NULL END
                                  WHEN m.p_id IS NOT NULL AND del.name IS NULL THEN m.p_tier ELSE NULL END,
           'presenter_state', CASE WHEN m.a_kind = 'agent' THEN m.a_state
                                   WHEN m.p_id IS NOT NULL AND del.name IS NULL THEN coalesce(m.p_state, 'deleted') ELSE 'deleted' END
         ) ORDER BY m.at DESC, m.id DESC) AS x_docs
    FROM matched_docs m
    LEFT JOIN deleted_presenters del
      ON m.p_id IS NOT NULL AND del.name = m.presented_by AND del.last_at >= m.at
   GROUP BY m.agent_id
)
SELECT a.id, (to_jsonb(a) - 'extra') || jsonb_build_object(
  'x_mail_pending', (SELECT count(*) FROM ot.mail m
                      WHERE ((m.sender NOT LIKE '@org:%' AND m.sender NOT LIKE '@net:%' AND COALESCE(m.ev->>'variant','') <> 'runtime.external_unroutable' AND m.extra->>'transfer_failure' IS NULL) OR NOT EXISTS (SELECT 1 FROM ot.orgs inbox_org WHERE inbox_org.id=m.org_id AND inbox_org.settings->'org_inbox_enabled'='false'::jsonb)) AND m.recipient_agent_id = a.id AND m.state IN __UNREAD_STATES__),
  'x_mail_held', CASE WHEN a.kind = 'project' THEN (SELECT count(*) FROM ot.mail m
                      WHERE m.recipient_agent_id = a.id AND m.state = 'read'
                        AND coalesce((m.extra->'claimed'->>'ack')::boolean, false)
                        AND m.extra->'claimed'->>'acked_at' IS NULL
                        AND NOT (m.extra ? 'dead_letter')) ELSE 0 END,
  'x_dead_letters', CASE WHEN a.kind = 'project' THEN coalesce((SELECT open_count
                      FROM ot.project_dead_letter_counts WHERE recipient_agent_id = a.id), 0) ELSE 0 END,
  'x_last_fire', CASE WHEN a.kind = 'project' THEN (SELECT max(f.id) FROM ot.project_fires f WHERE f.project_id = a.id) END,
  'x_retired_children', (SELECT count(*) FROM ot.agents c
                      WHERE c.org_id = a.org_id AND c.parent_id = a.id AND c.state IN ('archived','unrecoverable')),
  'x_children_hold', (SELECT coalesce(sum(c.seat + c.grant_credits), 0) FROM ot.agents c
                      WHERE c.parent_id = a.id AND c.state = 'live'),
  'x_turns', (SELECT coalesce(jsonb_agg(t ORDER BY t.id), '[]'::jsonb) FROM
               (SELECT id, started_at, ended_at, cost_usd, ms, toks, denials, approvals, killed, estimated, cost_source
                  FROM ot.turns WHERE agent_id = a.id AND kind = 'turn' ORDER BY id DESC LIMIT 8) t),
  'x_docs_count', (SELECT count(*) FROM ot.documents d WHERE d.agent_id = a.id AND NOT d.dismissed),
  'x_docs', coalesce(da.x_docs, '[]'::jsonb),
  'x_ask', (SELECT to_jsonb(k) FROM (SELECT * FROM ot.asks WHERE agent_id = a.id
               ORDER BY (status = 'open') DESC, id DESC LIMIT 1) k),
  'x_dnd', ot.agent_dnd(a.id),
  'x_extra', a.extra
) AS raw
FROM target_a a
LEFT JOIN docs_by_agent da ON da.agent_id = a.id
"#;

#[nolog]
fn agent_sql(filter: &str) -> String {
    AGENT_SQL
        .replace("__AGENT_FILTER__", filter)
        .replace("__UNREAD_STATES__", crate::domain::mail::UNREAD_STATES)
}

/// Raw rows for these agents (any state except deleted).
#[logged]
pub async fn agents(client: &Client, org_id: i64, ids: &[i64]) -> Result<HashMap<i64, Value>> {
    agents_in(client, org_id, ids).await
}

/// `agents`, read inside the caller's transaction.
#[logged]
pub async fn agents_in(client: &impl tokio_postgres::GenericClient, org_id: i64, ids: &[i64]) -> Result<HashMap<i64, Value>> {
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    let sql = agent_sql("a.org_id = $1 AND a.id = ANY($2) AND a.state <> 'deleted'");
    let rows = client.query(&sql, &[&org_id, &ids]).await?;
    Ok(rows.into_iter().map(|r| (r.get::<_, i64>(0), r.get::<_, Value>(1))).collect())
}

/// The first and last archived child of each parent, in the canvas's sibling
/// order (sibling_order, then id). Each end is one probe of the
/// agents_retired_pile_edges index, however many retired children the parent has.
const PILE_EDGES: &str = "
SELECT p.parent, f.id, l.id
  FROM __PARENTS__ AS p(parent)
  CROSS JOIN LATERAL (SELECT c.id FROM ot.agents c
                       WHERE c.org_id = $1 AND c.parent_id = p.parent AND c.state = 'archived'
                       ORDER BY c.sibling_order, c.id LIMIT 1) f
  CROSS JOIN LATERAL (SELECT c.id FROM ot.agents c
                       WHERE c.org_id = $1 AND c.parent_id = p.parent AND c.state = 'archived'
                       ORDER BY c.sibling_order DESC, c.id DESC LIMIT 1) l";
const ROOT_PILE_EDGES: &str = "
SELECT (SELECT id FROM ot.agents WHERE org_id = $1 AND parent_id IS NULL AND state = 'archived'
         ORDER BY sibling_order, id LIMIT 1),
       (SELECT id FROM ot.agents WHERE org_id = $1 AND parent_id IS NULL AND state = 'archived'
         ORDER BY sibling_order DESC, id DESC LIMIT 1)";
/// A chain of retired fronts deeper than this is not followed further.
const PILE_ROUNDS: usize = 256;

/// The retired-pile representatives the shared set carries, as `(agent,
/// parent)` (`None` = the top level), each once. The record feed's design
/// (docs/state-system/pg-step6-record-feed.md §1.3) and 3.x's pile edges
/// (`foreground_store._pile_edges`): the first archived child of a visible
/// parent places its retired pile among the live siblings, and the last is
/// the pile's default front. Visible parents are the top level and every
/// live agent, then, round by round, each pile's default front, whose own
/// retired children pile under it. One probe per end per visible parent, so
/// this grows with the live tree, not with retired history.
#[logged]
pub async fn pile_edges(client: &impl tokio_postgres::GenericClient, org_id: i64) -> Result<Vec<(i64, Option<i64>)>> {
    let mut out: Vec<(i64, Option<i64>)> = Vec::new();
    let mut seen: std::collections::HashSet<i64> = std::collections::HashSet::new();
    let mut fronts: Vec<i64> = Vec::new();
    let mut take = |parent: Option<i64>, first: i64, last: i64, fronts: &mut Vec<i64>| {
        for id in [first, last] {
            if seen.insert(id) {
                out.push((id, parent));
            }
        }
        fronts.push(last);
    };
    let roots = client.query_one(ROOT_PILE_EDGES, &[&org_id]).await?;
    if let (Some(first), Some(last)) = (roots.get::<_, Option<i64>>(0), roots.get::<_, Option<i64>>(1)) {
        take(None, first, last, &mut fronts);
    }
    let live = PILE_EDGES.replace("__PARENTS__", "(SELECT id FROM ot.agents WHERE org_id = $1 AND state = 'live')");
    for r in client.query(&live, &[&org_id]).await? {
        take(Some(r.get(0)), r.get(1), r.get(2), &mut fronts);
    }
    let of = PILE_EDGES.replace("__PARENTS__", "unnest($2::bigint[])");
    let mut expanded: std::collections::HashSet<i64> = std::collections::HashSet::new();
    for round in 0.. {
        let parents: Vec<i64> = std::mem::take(&mut fronts).into_iter().filter(|f| expanded.insert(*f)).collect();
        if parents.is_empty() {
            break;
        }
        if round == PILE_ROUNDS {
            tracing::warn!(org_id, depth = PILE_ROUNDS, "retired piles nest deeper than the feed follows");
            break;
        }
        for r in client.query(&of, &[&org_id, &parents]).await? {
            take(Some(r.get(0)), r.get(1), r.get(2), &mut fronts);
        }
    }
    Ok(out)
}

/// Every live agent of the org (the shared set's agent records).
#[logged]
pub async fn live_agents(client: &Client, org_id: i64) -> Result<HashMap<i64, Value>> {
    let sql = agent_sql("a.org_id = $1 AND a.state = 'live'");
    let rows = client.query(&sql, &[&org_id]).await?;
    Ok(rows.into_iter().map(|r| (r.get::<_, i64>(0), r.get::<_, Value>(1))).collect())
}

/// Retired agents for a window: all of them, or the ones under one parent
/// (`None` = the top level).
#[logged]
pub async fn retired_agents(
    client: &Client,
    org_id: i64,
    under: Option<Option<i64>>,
) -> Result<HashMap<i64, Value>> {
    let rows = match under {
        None => {
            let sql = agent_sql("a.org_id = $1 AND a.state IN ('archived','unrecoverable') ORDER BY a.id LIMIT 5000");
            client.query(&sql, &[&org_id]).await?
        }
        Some(None) => {
            let sql = agent_sql("a.org_id = $1 AND a.parent_id IS NULL AND a.state IN ('archived','unrecoverable') ORDER BY a.id LIMIT 5000");
            client.query(&sql, &[&org_id]).await?
        }
        Some(Some(p)) => {
            let sql = agent_sql("a.org_id = $1 AND a.parent_id = $2 AND a.state IN ('archived','unrecoverable') ORDER BY a.id LIMIT 5000");
            client.query(&sql, &[&org_id, &p]).await?
        }
    };
    Ok(rows.into_iter().map(|r| (r.get::<_, i64>(0), r.get::<_, Value>(1))).collect())
}

#[logged]
pub async fn org_row(client: &Client, org_id: i64) -> Result<Value> {
    let row = client
        .query_one("SELECT to_jsonb(o) FROM ot.orgs o WHERE o.id = $1", &[&org_id])
        .await?;
    Ok(row.get(0))
}

/// Grantee name → grantor names (active audiences).
#[logged]
pub async fn audiences_held(client: &impl tokio_postgres::GenericClient, org_id: i64) -> Result<crate::domain::audiences::EffectiveAudiences> {
    let rows = client
        .query(
            "SELECT DISTINCT grantee, grantor, source_project FROM ot.effective_audiences WHERE org_id = $1 ORDER BY grantee, grantor, source_project NULLS FIRST",
            &[&org_id],
        )
        .await?;
    let mut out = crate::domain::audiences::EffectiveAudiences::new();
    for r in rows {
        out.entry(r.get(0)).or_default().push(crate::domain::audiences::EffectiveGrant { grantor: r.get(1), source_project: r.get(2) });
    }
    Ok(out)
}

/// The hub thread a stored mail lies in, from its `extra`: a holder's copy carries `hub_thread`, a project's job made
/// from outside mail `org_inbox.hub_thread`. None for the main conversation and for mail that is not hub mail.
#[nolog]
pub fn mail_thread(extra: &Value) -> Option<&str> {
    extra["hub_thread"].as_str().or_else(|| extra["org_inbox"]["hub_thread"].as_str()).filter(|t| crate::domain::hub_threads::valid_name(t))
}

pub fn mail_entry(m: &Value) -> Value {
    let mut o = serde_json::Map::new();
    if m["recipient_kind"]=="user" && crate::domain::mail_attention::qualifies(m) {o.insert("mailbox_attention".into(),json!(true));}
    if let Some(tags)=m.get("tags").filter(|t|t.as_array().is_some_and(|a|!a.is_empty())) { o.insert("tags".into(),tags.clone()); }
    o.insert("id".into(), m["uid"].clone());
    o.insert("from".into(), m["sender"].clone());
    // a holder's copy of org mailbox mail: the org row it came from (docket mail-link-context-menus-open-in-recipient-s-inbo)
    if let Some(row) = m["extra"]["org_inbox_source"].as_str().or(m["extra"]["org_inbox"]["uid"].as_str()) {
        o.insert("org_row".into(), json!(row));
    }
    // the hub thread outside mail lies in (a holder's copy by `extra.hub_thread`, a project's job by
    // `extra.org_inbox`): every reader links the thread from it (docket threads-a-link-to-the-thread-on-threaded-message)
    if let Some(thread) = mail_thread(&m["extra"]) {
        o.insert("thread".into(), json!(thread));
        // a passive copy of thread mail is not from the contact (a binder's copy of what another agent wrote out is
        // from `@system`): it names the thread's contact itself, so the link does not depend on the sender
        if let Some(peer) = m["extra"]["thread_copy"]["peer"].as_str().filter(|p| p.starts_with("@net:")) {
            o.insert("thread_peer".into(), json!(peer));
        }
    }
    // the hub row that carried outside mail: a feed mention with a hub's short name is read by it (`hub_names`)
    if let Some(h) = m.get("net_hub").filter(|v| v.as_str().is_some_and(|s| !s.is_empty())) {
        o.insert("net_hub".into(), h.clone());
    }
    // which computer the user's mail came through (`caller`); a row without one reads as before
    if let Some(via) = m.get("via").filter(|v| !v.is_null()) {
        o.insert("via".into(), via.clone());
    }
    o.insert("kind".into(), m["kind"].clone());
    o.insert("body".into(), m["body"].clone());
    o.insert("at".into(), ts(&m["created_at"]));
    if let Some(r) = m.get("relationship").filter(|v| !v.is_null()) {
        o.insert("relationship".into(), r.clone());
    }
    let att = m.get("attachments").cloned().unwrap_or(json!([]));
    if att.as_array().map(|a| !a.is_empty()).unwrap_or(false) {
        o.insert("attachments".into(), att);
    }
    if m["urgent"].as_bool().unwrap_or(false) {
        o.insert("urgent".into(), json!(true));
        o.insert("urgent_reason".into(), m["urgent_reason"].clone());
    }
    if let Some(ev) = m.get("ev").filter(|v| !v.is_null()) {
        let mut ev = ev.clone();
        // the 2.x engine stored these leaves without the body the row already holds
        let variant = ev["variant"].as_str().unwrap_or("");
        if (variant.starts_with("ordinary.") || variant == "reply.mail" || variant == "reply.document") && ev.get("body").is_none() {
            if let Some(obj) = ev.as_object_mut() {
                obj.insert("body".into(), m["body"].clone());
            }
        }
        o.insert("ev".into(), ev);
    }
    if let Some(rt) = m.get("reply_to").filter(|v| !v.is_null()) {
        o.insert("reply_to".into(), rt.clone());
    }
    let replies=crate::domain::replies::value(m.get("reply_to"),m.get("replies"));
    if replies.as_array().is_some_and(|a| !a.is_empty()) { o.insert("replies".into(),replies); }
    if let Some(op) = m.get("client_op").filter(|v| !v.is_null()) {
        o.insert("client_op".into(), op.clone());
    }
    if m["notice"].as_bool().unwrap_or(false) {
        o.insert("notice".into(), json!(true));
    }
    if m["state"].as_str() == Some("retracted") {
        o.insert("retracted".into(), json!(true));
    }
    if m["dnd_held"] == true { o.insert("dnd_held".into(),json!(true)); }
    // Legacy UI field means an explicit content read, including outside DND.
    if m["extra"]["dnd_read"] == true || m["extra"]["manual_read"] == true { o.insert("dnd_read".into(),json!(true)); }
    let state = m["state"].as_str().unwrap_or("");
    // a project mail back in its queue (taken back, released, retried) waits again from then: the listeners folder's
    // Mail waited counts from it, while `at` stays its arrival (docket mail-queues-store-and-show-the-mail-s-own-wait-s)
    if state == "pending" {
        if let Some(q) = m["extra"].get("queued_at").filter(|v| v.is_string()) {
            o.insert("queued_at".into(), q.clone());
        }
    }
    if state == "delivering" {
        o.insert("delivering".into(), json!(true));
    }
    // whether the agent's CLI has taken it (the one check mark of the user's chats). Said both ways,
    // so a reader can tell "not yet" from an older engine's silence and never shows a clock that
    // could not turn. A retracted mail says nothing. Also carry normalized `read_at` (preferring
    // `read_at`, falling back to `delivered_at`) once taken so Chats unsend can suppress stale
    // already-read refusal notices (> 60 s old) without hitting the engine.
    if m["recipient_kind"] == "agent" && state != "retracted" {
        let taken = matches!(state, "delivered" | "read");
        o.insert("delivered".into(), json!(taken));
        if taken {
            let read_at = match m.get("read_at").map(ts) {
                Some(Value::String(s)) => Some(s),
                _ => match m.get("delivered_at").map(ts) {
                    Some(Value::String(s)) => Some(s),
                    _ => None,
                },
            };
            if let Some(at) = read_at {
                o.insert("read_at".into(), Value::String(at));
            }
        }
    }
    // a project mail's place in its queue (user 2026-10-18 08:01Z): who was
    // handed it and whether it is acked, released back to the queue, or an
    // ack record closing another mail
    let x = &m["extra"];
    // one copy of the user's megaphone send to a project: the project, the send its copies share, how many agents
    if let Some(g) = x.get("megaphone").filter(|v| v.is_object()) {
        o.insert("megaphone".into(), json!({ "name": g["name"], "send": g["send"], "to": g["to"] }));
    }
    // the messages the user forwarded with this mail, for the forwarded cards: `{note, items}` (domain/forward.rs).
    // `body` stays the whole text an agent reads, so an older window shows the forward complete.
    if let Some(f) = x.get("forward").filter(|v| v["items"].as_array().is_some_and(|a| !a.is_empty())) {
        o.insert("forward".into(), f.clone());
    }
    let mut q = serde_json::Map::new();
    if let Some(c) = x.get("claimed").filter(|v| v.is_object()) {
        q.insert("held_by".into(), c["by"].clone());
        if let Some(at) = c.get("at").filter(|v| v.is_string()) {
            q.insert("held_at".into(), at.clone());
        }
        q.insert("ack".into(), json!(c["ack"].as_bool() == Some(true)));
        for k in ["acked_at", "ack_mail", "ack_waived_at"] {
            if let Some(v) = c.get(k).filter(|v| !v.is_null()) {
                q.insert(k.into(), v.clone());
            }
        }
    }
    if let Some(r) = x.get("released").filter(|v| v.is_object()) {
        q.insert("released".into(), json!({ "by": r["by"], "why": r["why"] }));
    }
    // a job the project's queue handed THIS mailbox (the user's inbox reader
    // offers Acknowledge on one whose project is in ACK mode, until acknowledged)
    if let Some(v) = x.get("via_project").filter(|v| v.is_object()) {
        let mut job = serde_json::Map::new();
        for k in ["id", "name", "mail", "ack", "acked_at"] {
            if let Some(f) = v.get(k).filter(|f| !f.is_null()) {
                job.insert(k.into(), f.clone());
            }
        }
        q.insert("job".into(), Value::Object(job));
    }
    if let Some(a) = x.get("ack_of").filter(|v| v.is_string()) {
        q.insert("ack_of".into(), a.clone());
    }
    // a job another project's relay took: the project and the job it came from (read-only, for a thread's view)
    if let Some(r) = x.get("relayed_from").filter(|v| v.is_object()) {
        q.insert("relayed_from".into(), json!({ "name": r["name"], "job": r["job"] }));
    }
    // an org-mailbox follow-up: bundled with a job (the stored row) or handed alongside it (the copy)
    let follows = x.get("bundled_with").and_then(Value::as_str).or_else(|| {
        let v = &x["via_project"];
        (v["followup"] == true || v["bundled"] == true).then(|| v["job"].as_str()).flatten()
    });
    if let Some(job) = follows {
        q.insert("follow_up_to".into(), json!(job));
    }
    if let Some(d) = x.get("dead_letter").filter(|v| v.is_object()) {
        q.insert("dead_letter".into(), json!({ "by": d["by"], "why": d["why"], "attempts": d["attempts"] }));
    }
    if let Some(p) = x.get("purged").filter(|v| v.is_object()) {
        q.insert("purged".into(), json!({ "by": p["by"] }));
    }
    if let Some(n) = x.get("attempts").filter(|v| v.is_number()) {
        q.insert("attempts".into(), n.clone());
    }
    if !q.is_empty() {
        o.insert("queue".into(), Value::Object(q));
    }
    Value::Object(o)
}

/// `(user_inbox, user_mail_log, user_outbox)` windows, keyed by mail id.
// Private mail projections must not bypass the nolog HTTP reader.
#[nolog]
pub async fn user_mail(client: &Client, org_id: i64) -> Result<(Vec<(i64, Value)>, Vec<(i64, Value)>, Vec<(i64, Value)>)> {
    let pending = client
        .query(
            "SELECT id, (to_jsonb(m)||jsonb_build_object('dnd_held',m.state='pending' AND NOT m.urgent AND ot.agent_dnd(m.recipient_agent_id)))||jsonb_build_object('tags',ot.mail_tag_labels(m.id)) FROM ot.mail m WHERE ((m.sender NOT LIKE '@org:%' AND m.sender NOT LIKE '@net:%' AND COALESCE(m.ev->>'variant','') <> 'runtime.external_unroutable' AND m.extra->>'transfer_failure' IS NULL) OR NOT EXISTS (SELECT 1 FROM ot.orgs inbox_org WHERE inbox_org.id=m.org_id AND inbox_org.settings->'org_inbox_enabled'='false'::jsonb)) AND org_id = $1 AND recipient_kind = 'user' AND state = 'pending'
             ORDER BY id DESC LIMIT $2",
            &[&org_id, &USER_PENDING_WINDOW],
        )
        .await?;
    let read = client
        .query(
            "SELECT id, (to_jsonb(m)||jsonb_build_object('dnd_held',m.state='pending' AND NOT m.urgent AND ot.agent_dnd(m.recipient_agent_id)))||jsonb_build_object('tags',ot.mail_tag_labels(m.id)) FROM ot.mail m WHERE ((m.sender NOT LIKE '@org:%' AND m.sender NOT LIKE '@net:%' AND COALESCE(m.ev->>'variant','') <> 'runtime.external_unroutable' AND m.extra->>'transfer_failure' IS NULL) OR NOT EXISTS (SELECT 1 FROM ot.orgs inbox_org WHERE inbox_org.id=m.org_id AND inbox_org.settings->'org_inbox_enabled'='false'::jsonb)) AND org_id = $1 AND recipient_kind = 'user' AND state = 'read'
             ORDER BY id DESC LIMIT $2",
            &[&org_id, &USER_LOG_WINDOW],
        )
        .await?;
    let sent = client
        .query(
            "SELECT id, (to_jsonb(m)||jsonb_build_object('dnd_held',m.state='pending' AND NOT m.urgent AND ot.agent_dnd(m.recipient_agent_id)))||jsonb_build_object('tags',ot.mail_tag_labels(m.id)) FROM ot.mail m WHERE ((m.sender NOT LIKE '@org:%' AND m.sender NOT LIKE '@net:%' AND COALESCE(m.ev->>'variant','') <> 'runtime.external_unroutable' AND m.extra->>'transfer_failure' IS NULL) OR NOT EXISTS (SELECT 1 FROM ot.orgs inbox_org WHERE inbox_org.id=m.org_id AND inbox_org.settings->'org_inbox_enabled'='false'::jsonb)) AND org_id = $1 AND sender = '@user' AND kind <> 'reaction'
             ORDER BY id DESC LIMIT $2",
            &[&org_id, &USER_SENT_WINDOW],
        )
        .await?;
    let map = |rows: Vec<tokio_postgres::Row>, sent: bool| -> Vec<(i64, Value)> {
        rows.into_iter()
            .map(|r| {
                let id: i64 = r.get(0);
                let m: Value = r.get(1);
                let mut e = mail_entry(&m);
                if sent {
                    e["to"] = m["recipient_name"].clone();
                }
                (id, e)
            })
            .collect()
    };
    let mut pending = map(pending, false);
    let mut read = map(read, false);
    let mut sent = map(sent, true);
    let mut keys: Vec<(String, String)> = Vec::with_capacity(pending.len() + read.len() + sent.len());
    for (_, e) in pending.iter().chain(read.iter()).chain(sent.iter()) {
        let key = if let Some(org_row) = e["org_row"].as_str().filter(|s| !s.is_empty()) {
            ("org_inbox".to_string(), org_row.to_string())
        } else {
            ("mail".to_string(), e["id"].as_str().unwrap_or("").to_string())
        };
        keys.push(key);
    }
    let refs: Vec<(&str, &str)> = keys.iter().map(|(k, u)| (k.as_str(), u.as_str())).collect();
    let rx_map = crate::domain::reactions::load_for_targets(client, org_id, &refs).await?;
    for ((_, e), key) in pending.iter_mut().chain(read.iter_mut()).chain(sent.iter_mut()).zip(keys.into_iter()) {
        if let Some(rx) = rx_map.get(&key).filter(|v| !v.is_empty()) {
            e["reactions"] = Value::Array(rx.clone());
        }
    }
    Ok((pending, read, sent))
}

pub fn event_entry(e: &Value) -> Value {
    let mut o = serde_json::Map::new();
    o.insert("at".into(), ts(&e["at"]));
    o.insert("op".into(), e["op"].clone());
    o.insert("actor".into(), e["actor"].clone());
    o.insert("detail".into(), e.get("detail").cloned().unwrap_or(json!({})));
    if let Some(w) = e.get("warnings").filter(|v| !v.is_null()) {
        o.insert("warnings".into(), w.clone());
    }
    // which computer the user's action came through (`caller`); an event without one reads as before
    if let Some(via) = e.get("via").filter(|v| !v.is_null()) {
        o.insert("via".into(), via.clone());
    }
    Value::Object(o)
}

#[logged]
pub async fn events_window(client: &Client, org_id: i64) -> Result<(Vec<(i64, Value)>, i64)> {
    let rows = client
        .query(
            "SELECT id, to_jsonb(e) FROM ot.events e WHERE org_id = $1 ORDER BY id DESC LIMIT $2",
            &[&org_id, &EVENTS_WINDOW],
        )
        .await?;
    let count: i64 = client
        .query_one("SELECT count(*) FROM ot.events WHERE org_id = $1", &[&org_id])
        .await?
        .get(0);
    Ok((rows.into_iter().map(|r| (r.get::<_, i64>(0), event_entry(&r.get::<_, Value>(1)))).collect(), count))
}

/// One agent's mailbox window: `MailRecord {folder, order, mail}` keyed by mail id.
// Private mailbox rows must not bypass the quiet node-inbox wire route.
#[nolog]
pub async fn agent_mailbox(client: &Client, agent_id: i64) -> Result<Vec<(String, Value)>> {
    let pending = client
        .query(
            &format!("SELECT id, (to_jsonb(m)||jsonb_build_object('dnd_held',m.state='pending' AND NOT m.urgent AND ot.agent_dnd(m.recipient_agent_id))) FROM ot.mail m WHERE ((m.sender NOT LIKE '@org:%' AND m.sender NOT LIKE '@net:%' AND COALESCE(m.ev->>'variant','') <> 'runtime.external_unroutable' AND m.extra->>'transfer_failure' IS NULL) OR NOT EXISTS (SELECT 1 FROM ot.orgs inbox_org WHERE inbox_org.id=m.org_id AND inbox_org.settings->'org_inbox_enabled'='false'::jsonb)) AND recipient_agent_id = $1 AND state IN {}
             ORDER BY id LIMIT $2", crate::domain::mail::UNREAD_STATES),
            &[&agent_id, &MAILBOX_WINDOW],
        )
        .await?;
    let delivered = client
        .query(
            "SELECT id, (to_jsonb(m)||jsonb_build_object('dnd_held',m.state='pending' AND NOT m.urgent AND ot.agent_dnd(m.recipient_agent_id))) FROM ot.mail m WHERE ((m.sender NOT LIKE '@org:%' AND m.sender NOT LIKE '@net:%' AND COALESCE(m.ev->>'variant','') <> 'runtime.external_unroutable' AND m.extra->>'transfer_failure' IS NULL) OR NOT EXISTS (SELECT 1 FROM ot.orgs inbox_org WHERE inbox_org.id=m.org_id AND inbox_org.settings->'org_inbox_enabled'='false'::jsonb)) AND recipient_agent_id = $1 AND recipient_kind = 'agent'
               AND state IN ('delivered','read','retracted')
             ORDER BY id DESC LIMIT $2",
            &[&agent_id, &MAILBOX_WINDOW],
        )
        .await?;
    let sent = client
        .query(
            "SELECT id, (to_jsonb(m)||jsonb_build_object('dnd_held',m.state='pending' AND NOT m.urgent AND ot.agent_dnd(m.recipient_agent_id))) FROM ot.mail m WHERE ((m.sender NOT LIKE '@org:%' AND m.sender NOT LIKE '@net:%' AND COALESCE(m.ev->>'variant','') <> 'runtime.external_unroutable' AND m.extra->>'transfer_failure' IS NULL) OR NOT EXISTS (SELECT 1 FROM ot.orgs inbox_org WHERE inbox_org.id=m.org_id AND inbox_org.settings->'org_inbox_enabled'='false'::jsonb)) AND sender_agent_id = $1 ORDER BY id DESC LIMIT $2",
            &[&agent_id, &MAILBOX_WINDOW],
        )
        .await?;
    // its mail to outside parties, in the same span of time as the Sent mails the window holds (orginbox::sent_entry)
    let from = if sent.len() as i64 >= MAILBOX_WINDOW { sent.last().map(|r| r.get::<_, i64>(0)) } else { None };
    let outside = crate::domain::orginbox::agent_sent(client, agent_id, from, MAILBOX_WINDOW).await?;
    let mut out = Vec::new();
    let mut keys: Vec<(String, String)> = Vec::new();
    for (id, mail) in outside {
        keys.push(("org_inbox".to_string(), mail["id"].as_str().unwrap_or("").to_string()));
        out.push((format!("sent:org:{id}"), json!({ "folder": "sent", "order": [id], "mail": mail })));
    }
    for (folder, rows) in [("pending", pending), ("delivered", delivered), ("sent", sent)] {
        for r in rows {
            let id: i64 = r.get(0);
            let m: Value = r.get(1);
            let mut mail = mail_entry(&m);
            if folder == "sent" {
                mail["to"] = m["recipient_name"].clone();
            }
            if folder == "pending" {
                let stage = if m["state"].as_str() == Some("delivering") { "turn" } else { "queued" };
                mail["stage"] = json!(stage);
            }
            let key = if let Some(org_row) = mail["org_row"].as_str().filter(|s| !s.is_empty()) {
                ("org_inbox".to_string(), org_row.to_string())
            } else {
                ("mail".to_string(), mail["id"].as_str().unwrap_or("").to_string())
            };
            keys.push(key);
            out.push((format!("{folder}:{id}"), json!({ "folder": folder, "order": [id], "mail": mail })));
        }
    }
    if !out.is_empty() {
        if let Some(row) = client.query_opt("SELECT org_id FROM ot.agents WHERE id = $1", &[&agent_id]).await? {
            let org_id: i64 = row.get(0);
            let refs: Vec<(&str, &str)> = keys.iter().map(|(k, u)| (k.as_str(), u.as_str())).collect();
            let rx_map = crate::domain::reactions::load_for_targets(client, org_id, &refs).await?;
            for ((_, rec), key) in out.iter_mut().zip(keys.into_iter()) {
                if let Some(rx) = rx_map.get(&key).filter(|v| !v.is_empty()) {
                    rec["mail"]["reactions"] = Value::Array(rx.clone());
                }
            }
        }
    }
    Ok(out)
}

/// One agent's history window: its events, newest first.
#[logged]
pub async fn agent_history(client: &Client, agent_id: i64) -> Result<Vec<(String, Value)>> {
    let rows = client
        .query(
            "SELECT id, to_jsonb(e) FROM ot.events e WHERE subject_agent_id = $1 ORDER BY id DESC LIMIT $2",
            &[&agent_id, &HISTORY_WINDOW],
        )
        .await?;
    Ok(rows
        .into_iter()
        .map(|r| {
            let id: i64 = r.get(0);
            let e: Value = r.get(1);
            let mut item = json!({
                "at": ts(&e["at"]),
                "kind": e["op"],
                "actor": e["actor"],
                "detail": e.get("detail").cloned().unwrap_or(json!({})),
                "warnings": e.get("warnings").cloned().filter(|w| !w.is_null()).unwrap_or(json!([])),
            });
            if let Some(via) = e.get("via").filter(|v| !v.is_null()) {
                item["via"] = via.clone();
            }
            (format!("event:{id}"), item)
        })
        .collect())
}

/// Open asks plus the newest resolved ones, as `AskInfo`, with the asker's name.
#[logged]
pub async fn asks(client: &Client, org_id: i64) -> Result<Vec<Value>> {
    let rows = client
        .query(
            "(SELECT to_jsonb(k), a.name FROM ot.asks k JOIN ot.agents a ON a.id = k.agent_id
               WHERE k.org_id = $1 AND k.status = 'open' ORDER BY k.id)
             UNION ALL
             (SELECT to_jsonb(k), a.name FROM ot.asks k JOIN ot.agents a ON a.id = k.agent_id
               WHERE k.org_id = $1 AND k.resolved_at IS NOT NULL ORDER BY k.resolved_at DESC LIMIT $2)",
            &[&org_id, &ASK_HISTORY_KEEP],
        )
        .await?;
    Ok(rows.into_iter().map(|r| ask_card(&r.get::<_, Value>(0), &r.get::<_, String>(1))).collect())
}

/// Decision 103 (several people on one organization): a record of a user
/// action says which computer it came through; a record without one reads
/// exactly as it did before.
#[cfg(test)]
mod delivered_tests {
    use super::*;
    /// The one check mark of the user's chats (USER 2026-11-24 m0a5d2a5b266e): mail to an agent is
    /// `delivered` once the agent's CLI has taken it, and not while it waits or is only claimed.
    #[test]
    fn mail_to_an_agent_says_when_the_agent_has_taken_it() {
        let row = |state: &str| json!({"uid":"m1","sender":"@user","recipient_kind":"agent","recipient_name":"boss","body":"hello","state":state});
        for state in ["delivered", "read"] {
            assert_eq!(mail_entry(&row(state))["delivered"], true, "{state}");
        }
        for state in ["pending", "delivering"] {
            assert_eq!(mail_entry(&row(state))["delivered"], false, "{state}: said, as not yet");
        }
        assert!(mail_entry(&row("retracted")).get("delivered").is_none(), "taken back: nothing to say");
        assert_eq!(mail_entry(&row("delivering"))["delivering"], true, "the claim keeps its own mark");
        // the user's own inbox rows are a different thing: "read" there is the user's reading
        let mine = json!({"uid":"m2","sender":"boss","recipient_kind":"user","recipient_name":"user","body":"hi","state":"read"});
        assert!(mail_entry(&mine).get("delivered").is_none());
    }

    #[test]
    fn mail_entry_exposes_read_at_for_agent_consumed_mail_and_omits_when_unknown() {
        let deliv = json!({
            "uid": "m-deliv", "sender": "@user", "recipient_kind": "agent", "recipient_name": "boss",
            "body": "hello", "state": "delivered", "delivered_at": "2026-12-07T19:20:00+00:00"
        });
        assert_eq!(mail_entry(&deliv)["read_at"], "2026-12-07T19:20:00.000Z");

        let read = json!({
            "uid": "m-read", "sender": "@user", "recipient_kind": "agent", "recipient_name": "boss",
            "body": "hello", "state": "read",
            "delivered_at": "2026-12-07T19:20:00+00:00",
            "read_at": "2026-12-07T19:21:00+00:00"
        });
        assert_eq!(mail_entry(&read)["read_at"], "2026-12-07T19:21:00.000Z");

        let unknown = json!({
            "uid": "m-unk", "sender": "@user", "recipient_kind": "agent", "recipient_name": "boss",
            "body": "hello", "state": "delivered"
        });
        assert!(mail_entry(&unknown).get("read_at").is_none(), "missing timestamps must omit read_at");

        for state in ["pending", "delivering", "retracted"] {
            let row = json!({
                "uid": "m-s", "sender": "@user", "recipient_kind": "agent", "recipient_name": "boss",
                "body": "hello", "state": state, "delivered_at": "2026-12-07T19:20:00+00:00"
            });
            assert!(mail_entry(&row).get("read_at").is_none(), "{state} must omit read_at");
        }
    }
}

#[cfg(test)]
mod via_tests {
    use super::*;

    /// Outside mail in a hub thread names the thread on its row, so a transcript can link it (docket
    /// threads-a-link-to-the-thread-on-threaded-message): a copy by `extra.hub_thread`, a job by `extra.org_inbox`.
    /// Mail of the main conversation, other mail and a name no thread can have say nothing.
    #[test]
    fn a_mail_row_names_the_hub_thread_it_lies_in() {
        let base = json!({ "uid": "m1", "sender": "@net:bob.1", "kind": "message", "body": "hi", "created_at": "2026-12-24T10:00:00+00:00" });
        let mut copy = base.clone();
        copy["extra"] = json!({ "org_inbox_source": "x-row", "hub_thread": "auth-fix" });
        assert_eq!(mail_entry(&copy)["thread"], "auth-fix");
        let mut job = base.clone();
        job["extra"] = json!({ "org_inbox": { "uid": "x-job-row", "peer": "@net:bob.1", "hub_thread": "billing" } });
        assert_eq!(mail_entry(&job)["thread"], "billing");
        assert!(mail_entry(&base).get("thread").is_none(), "the main conversation names no thread");
        let mut bad = base.clone();
        bad["extra"] = json!({ "hub_thread": "not a/name" });
        assert!(mail_entry(&bad).get("thread").is_none(), "a name no thread can have is not a thread");
        // a binder's passive copy of what another agent wrote into the thread comes from `@system`: it names the contact
        let mut passive = base.clone();
        passive["sender"] = json!("@system");
        passive["extra"] = json!({ "hub_thread": "auth-fix", "thread_copy": { "dir": "out", "peer": "@net:bob.1", "by": "scout" } });
        let row = mail_entry(&passive);
        assert_eq!((row["thread"].as_str(), row["thread_peer"].as_str()), (Some("auth-fix"), Some("@net:bob.1")));
        assert!(mail_entry(&copy).get("thread_peer").is_none(), "mail from the contact needs no other name for it");
    }

    /// A holder's copy of inbound org mail names the org mailbox row it came from, so its menu can offer "View in org
    /// inbox" at that row (docket mail-link-context-menus-open-in-recipient-s-inbo): an agent's copy by
    /// `extra.org_inbox_source`, a project's job by `extra.org_inbox.uid`. Other mail names none.
    #[test]
    fn an_org_mailbox_copy_names_its_org_row() {
        let base = json!({ "uid": "m1", "sender": "@net:bob.1", "kind": "message", "body": "hi", "created_at": "2026-11-28T10:00:00+00:00" });
        let mut copy = base.clone();
        copy["extra"] = json!({ "org_inbox_source": "x-row" });
        assert_eq!(mail_entry(&copy)["org_row"], "x-row");
        let mut job = base.clone();
        job["extra"] = json!({ "org_inbox": { "uid": "x-job-row", "peer": "@net:bob.1" } });
        assert_eq!(mail_entry(&job)["org_row"], "x-job-row");
        assert!(mail_entry(&base).get("org_row").is_none());
    }

    fn sam() -> Value {
        json!({ "id": "c-1", "name": "Sam", "on": "Orgtree desktop (PC2)" })
    }

    /// A project mail that went back in the queue (taken back, released, retried) says since when it has waited there
    /// again, so the listeners folder's Mail waited counts from then; its inbox date stays its arrival. Only while it
    /// waits: a handed mail's `queued_at` is history (docket mail-queues-store-and-show-the-mail-s-own-wait-s, bounce
    /// me43c972cb1c6).
    #[test]
    fn a_requeued_waiting_mail_says_since_when_it_waits_again() {
        let mail = json!({ "uid": "m1", "sender": "@user", "kind": "message", "body": "hi", "recipient_kind": "agent", "state": "pending",
                           "created_at": "2026-11-27T10:00:00+00:00", "extra": { "queued_at": "2026-11-27T10:10:00+00:00" } });
        let row = mail_entry(&mail);
        assert_eq!(row["queued_at"], "2026-11-27T10:10:00+00:00", "{row}");
        assert_eq!(row["at"], mail_entry(&json!({ "created_at": "2026-11-27T10:00:00+00:00" }))["at"], "the inbox date stays its arrival");
        let mut handed = mail.clone();
        handed["state"] = json!("read");
        assert!(mail_entry(&handed).get("queued_at").is_none(), "a handed mail no longer waits");
        let mut fresh = mail.clone();
        fresh["extra"] = json!({});
        assert!(mail_entry(&fresh).get("queued_at").is_none(), "a mail never requeued waits from its arrival");
    }

    #[test]
    fn a_mail_row_says_which_computer_it_came_through_only_when_its_record_does() {
        let mail = json!({ "uid": "m1", "sender": "@user", "kind": "message", "body": "hi", "recipient_kind": "agent", "state": "pending", "extra": {} });
        let plain = mail_entry(&mail);
        assert!(plain.get("via").is_none(), "{plain}");
        let mut null = mail.clone();
        null["via"] = Value::Null;
        assert_eq!(mail_entry(&null), plain, "a row from before reads exactly as it did");
        let mut named = mail.clone();
        named["via"] = sam();
        let mut shown = mail_entry(&named);
        assert_eq!(shown["via"], sam());
        assert_eq!(shown["from"], "@user", "the sender stays the user");
        shown.as_object_mut().unwrap().remove("via");
        assert_eq!(shown, plain, "nothing else about the row changes");
    }

    #[test]
    fn an_event_says_which_computer_it_came_through_only_when_its_record_does() {
        let event = json!({ "id": 7, "org_id": 1, "at": "2026-11-13T12:00:00Z", "op": "hire", "actor": "@user", "subject_agent_id": 3, "detail": { "node": "scout" }, "via": null });
        let plain = event_entry(&event);
        let mut keys: Vec<&str> = plain.as_object().unwrap().keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(keys, ["actor", "at", "detail", "op"], "an event from before reads exactly as it did");
        let mut named = event.clone();
        named["via"] = sam();
        let mut shown = event_entry(&named);
        assert_eq!(shown["via"], sam());
        assert_eq!(shown["actor"], "@user", "the actor stays the user");
        shown.as_object_mut().unwrap().remove("via");
        assert_eq!(shown, plain);
    }
}

#[cfg(test)]
mod project_thread_tests {
    use super::*;

    // USER 2026-11-23 mb52269db6058: the user's chats fold a project thread, which needs these two marks
    #[test]
    fn a_megaphone_copy_says_which_project_and_which_send() {
        let copy = mail_entry(&json!({"uid":"c1","sender":"@user","body":"hello all","recipient_kind":"agent",
            "extra":{"megaphone":{"id":7,"name":"crew","send":"g1","to":3}}}));
        assert_eq!(copy["megaphone"], json!({"name":"crew","send":"g1","to":3}));
        let plain = mail_entry(&json!({"uid":"c2","sender":"@user","body":"hi","recipient_kind":"agent","extra":{}}));
        assert!(plain.get("megaphone").is_none(), "ordinary mail has no mark");
    }

    #[test]
    fn a_relayed_job_names_the_job_it_was_relayed_from() {
        let child = mail_entry(&json!({"uid":"j2","sender":"@user","body":"do this","recipient_kind":"agent",
            "extra":{"relayed_from":{"project":5,"name":"front","job":"j1","dog":"d1","chain":[5]}}}));
        assert_eq!(child["queue"]["relayed_from"], json!({"name":"front","job":"j1"}));
        let plain = mail_entry(&json!({"uid":"j1","sender":"@user","body":"do this","recipient_kind":"agent","extra":{}}));
        assert!(plain.get("queue").is_none(), "a job nobody relayed says nothing");
    }
}

#[cfg(test)]
mod follow_up_tests {
    use super::*;
    #[test]
    fn a_bundled_row_and_a_handed_follow_up_name_the_job_they_follow() {
        let bundled = mail_entry(&json!({"uid":"b1","sender":"@net:bob.1","body":"more","recipient_kind":"agent","state":"read","extra":{"bundled_with":"job1"}}));
        assert_eq!(bundled["queue"]["follow_up_to"], "job1");
        let copy = mail_entry(&json!({"uid":"c1","sender":"@net:bob.1","body":"more","recipient_kind":"agent","extra":{"via_project":{"id":3,"name":"p","job":"job1","bundled":true}}}));
        assert_eq!(copy["queue"]["follow_up_to"], "job1");
        let direct = mail_entry(&json!({"uid":"c2","sender":"@net:bob.1","body":"more","recipient_kind":"agent","extra":{"via_project":{"id":3,"name":"p","job":"job1","followup":true}}}));
        assert_eq!(direct["queue"]["follow_up_to"], "job1");
        let plain = mail_entry(&json!({"uid":"c3","sender":"x","body":"hi","recipient_kind":"agent","extra":{"via_project":{"id":3,"name":"p","mail":"j"}}}));
        assert!(plain["queue"].get("follow_up_to").is_none(), "an ordinary job is not a follow-up");
    }
}
