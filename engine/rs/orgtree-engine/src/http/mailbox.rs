//! The user's inbox, one message by id, the org's event log, an agent's
//! history, and an archived seat's full detail.

use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::domain::scope;
use crate::domain::tree::{agent_body, TreeCtx};
use crate::engine::Engine;
use crate::feed::compute;
use crate::changes::{self, Change};
use crate::http::error::{ApiError, ApiResult};
use crate::http::nodes::agent;
use crate::http::orgs::org;

// Returns private mail bodies, including historical pages.
#[nolog]
pub async fn inbox(State(e): State<Arc<Engine>>, Path(slug): Path<String>, Query(q):Query<InboxQuery>) -> ApiResult<Json<Value>> {
    let o = org(&e, &slug)?;
    let client = e.db.get().await?;
    if let Some(ids) = q.ids.as_deref() {
        if q.before.is_some() { return Err(ApiError::bad_request("mail refresh ids cannot be combined with a cursor")); }
        return Ok(Json(crate::domain::mail_history::selected_page(&client,o.id,None,q.folder.as_deref().unwrap_or("inbox"),ids).await?));
    }
    if let Some(folder) = q.folder.as_deref() {
        return Ok(Json(crate::domain::mail_history::user_page(&client,o.id,folder,q.before,q.peer.as_deref()).await?));
    }
    if q.tags_only.unwrap_or(false) {
        return Ok(Json(crate::domain::mail_tags::choices_page(&client,o.id,q.prefix.as_deref().unwrap_or(""),q.after.as_deref()).await?));
    }
    if let Some(tag)=q.tag.as_deref().filter(|t|!t.trim().is_empty()) {
        return Ok(Json(crate::domain::mail_tags::window(&client,o.id,tag,q.before).await?));
    }
    let (pending, read, sent) = compute::user_mail(&client, o.id).await?;
    let pick = |v: Vec<(i64, Value)>| -> Vec<Value> { v.into_iter().map(|(_, m)| m).collect() };
    Ok(Json(json!({ "pending": pick(pending), "delivered": pick(read), "sent": pick(sent) })))
}

#[derive(Deserialize, Debug)]
pub struct InboxQuery {
    folder:Option<String>,
    /// with `folder`: page one counterparty's mail (the user's chats)
    peer:Option<String>,
    ids:Option<String>,
    tag:Option<String>, before:Option<i64>, tags_only:Option<bool>, prefix:Option<String>, after:Option<String>,
}

#[derive(Deserialize, Debug)]
pub struct TagFilter {
    tags:Vec<String>, before:Option<String>,
}

// Filtered pages contain private mail bodies even when the wire is quiet.
#[nolog]
pub async fn filter_inbox(State(e):State<Arc<Engine>>,Path(slug):Path<String>,Json(body):Json<TagFilter>)->ApiResult<Json<Value>> {
    let o=org(&e,&slug)?;
    let before=body.before.as_deref().map(str::parse::<i64>).transpose()
        .map_err(|_|ApiError::bad_request("mail cursor must be a positive id"))?;
    let client=e.db.get().await?;
    Ok(Json(crate::domain::mail_tags::window_many(&client,o.id,&body.tags,before).await?))
}

#[derive(Deserialize, Debug)]
pub struct Ids {
    #[serde(default)]
    ids: Vec<String>,
}

#[logged]
pub async fn mark_read(State(e): State<Arc<Engine>>, Path(slug): Path<String>, Json(b): Json<Ids>) -> ApiResult<Json<Value>> {
    let o = org(&e, &slug)?;
    let mut client = e.db.get().await?;
    let tx=client.transaction().await?;
    let rows = tx
        .query(
            "UPDATE ot.mail SET state = 'read', read_at = now()
              WHERE ((ot.mail.sender NOT LIKE '@org:%' AND ot.mail.sender NOT LIKE '@net:%' AND COALESCE(ot.mail.ev->>'variant','') <> 'runtime.external_unroutable' AND ot.mail.extra->>'transfer_failure' IS NULL) OR NOT EXISTS (SELECT 1 FROM ot.orgs inbox_org WHERE inbox_org.id=ot.mail.org_id AND inbox_org.settings->'org_inbox_enabled'='false'::jsonb)) AND org_id = $1 AND recipient_kind = 'user' AND uid = ANY($2) AND state = 'pending' RETURNING to_jsonb(ot.mail.*)",
            &[&o.id, &b.ids],
        )
        .await?;
    let read_mail:Vec<Value>=rows.iter().map(|r|r.get(0)).collect();
    let affected=crate::domain::mail_attention::clear_read_mentions(&*tx,o.id,&read_mail).await?;
    tx.commit().await?;
    let n=rows.len();
    drop(client);
    let mut changed=vec![Change::UserMail];
    changed.extend(affected.into_iter().map(Change::Agent));
    changes::notify(&e, &o, changed);
    Ok(Json(json!({ "read": n })))
}

#[logged]
pub async fn clear(State(e): State<Arc<Engine>>, Path(slug): Path<String>) -> ApiResult<Json<Value>> {
    let o = org(&e, &slug)?;
    let mut client = e.db.get().await?;
    let tx=client.transaction().await?;
    let rows=tx
        .query(
            "UPDATE ot.mail SET state = 'read', read_at = now() WHERE ((ot.mail.sender NOT LIKE '@org:%' AND ot.mail.sender NOT LIKE '@net:%' AND COALESCE(ot.mail.ev->>'variant','') <> 'runtime.external_unroutable' AND ot.mail.extra->>'transfer_failure' IS NULL) OR NOT EXISTS (SELECT 1 FROM ot.orgs inbox_org WHERE inbox_org.id=ot.mail.org_id AND inbox_org.settings->'org_inbox_enabled'='false'::jsonb)) AND org_id = $1 AND recipient_kind = 'user' AND state = 'pending' RETURNING to_jsonb(ot.mail.*)",
            &[&o.id],
        )
        .await?;
    let read_mail:Vec<Value>=rows.iter().map(|r|r.get(0)).collect();
    let affected=crate::domain::mail_attention::clear_read_mentions(&*tx,o.id,&read_mail).await?;
    tx.commit().await?;
    drop(client);
    let mut changed=vec![Change::UserMail];
    changed.extend(affected.into_iter().map(Change::Agent));
    changes::notify(&e, &o, changed);
    Ok(Json(json!({ "ok": true })))
}

/// Permanently remove one message copy addressed to the user. Sender history,
/// other recipients' copies and attachment files are independent records.
#[logged]
pub async fn delete_user_mail(
    State(e): State<Arc<Engine>>,
    Path((slug, uid)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let o = org(&e, &slug)?;
    let mut client = e.db.get().await?;
    let tx = client.transaction().await?;
    let copy = tx.query_opt(
        "SELECT extra->'via_project' FROM ot.mail WHERE org_id = $1 AND uid = $2 AND recipient_kind = 'user'",
        &[&o.id, &uid],
    ).await?.ok_or_else(|| ApiError::not_found("user inbox message not found"))?;
    let via: Value = copy.get::<_, Option<Value>>(0).unwrap_or(Value::Null);
    if let (Some(project), Some(original)) = (via["id"].as_i64(), via["mail"].as_str()) {
        // Match the ACK writer's project -> job lock order. The job's current
        // claim, not stale delivery metadata on the inbox copy, owns custody.
        tx.query_opt("SELECT 1 FROM ot.agents WHERE org_id = $1 AND id = $2 AND kind = 'project' FOR NO KEY UPDATE", &[&o.id, &project]).await?;
        if let Some(job) = tx.query_opt(
            "SELECT extra->'claimed' FROM ot.mail WHERE org_id = $1 AND uid = $2 AND recipient_agent_id = $3 FOR UPDATE",
            &[&o.id, &original, &project],
        ).await? {
            let claim: Value = job.get::<_, Option<Value>>(0).unwrap_or(Value::Null);
            if claim["copy"].as_str() == Some(uid.as_str()) && claim["by_user"].as_bool() == Some(true)
                && claim["ack"].as_bool() == Some(true) && claim["acked_at"].is_null()
            {
                return Err(ApiError::conflict("This inbox message is a project job you still hold. Open it and use Acknowledge job, Reply & acknowledge, or Acknowledge without reply before deleting it. Deleting does not acknowledge a job."));
            }
        }
    }
    let deleted = tx.query_opt(
        "DELETE FROM ot.mail WHERE org_id = $1 AND uid = $2 AND recipient_kind = 'user' RETURNING id",
        &[&o.id, &uid],
    ).await?;
    if deleted.is_none() {
        return Err(ApiError::not_found("user inbox message not found"));
    }
    tx.execute(
        "DELETE FROM ot.mail_tags t WHERE t.org_id = $1
           AND NOT EXISTS (SELECT 1 FROM ot.mail_tag_links l WHERE l.org_id = t.org_id AND l.tag_key = t.key)",
        &[&o.id],
    ).await?;
    tx.commit().await?;
    drop(client);
    changes::notify(&e, &o, vec![Change::UserMail]);
    Ok(Json(json!({ "deleted": true })))
}

#[derive(Deserialize, Debug)]
pub struct NodeQuery {
    node: Option<String>,
}

/// One message from the box that holds it (a reference outside the loaded window).
// Full private message body; the wire guard records route/status only.
#[nolog]
pub async fn mail_by_id(
    State(e): State<Arc<Engine>>,
    Path((slug, boxname, id)): Path<(String, String, String)>,
    Query(q): Query<NodeQuery>,
) -> ApiResult<Json<Value>> {
    let o = org(&e, &slug)?;
    let client = e.db.get().await?;
    if boxname == "org" { crate::domain::orginbox::require_enabled(&e, o.id).await?; }
    let found = match boxname.as_str() {
        "org" => client
            .query_opt("SELECT to_jsonb(i) FROM ot.org_inbox i WHERE org_id = $1 AND uid = $2", &[&o.id, &id])
            .await?
            .map(|r| r.get::<_, Value>(0)),
        "user" => client
            .query_opt(
                "SELECT to_jsonb(m)||jsonb_build_object('tags',ot.mail_tag_labels(m.id)) FROM ot.mail m WHERE ((m.sender NOT LIKE '@org:%' AND m.sender NOT LIKE '@net:%' AND COALESCE(m.ev->>'variant','') <> 'runtime.external_unroutable' AND m.extra->>'transfer_failure' IS NULL) OR NOT EXISTS (SELECT 1 FROM ot.orgs inbox_org WHERE inbox_org.id=m.org_id AND inbox_org.settings->'org_inbox_enabled'='false'::jsonb)) AND org_id = $1 AND uid = $2 AND (recipient_kind = 'user' OR (sender = '@user' AND kind <> 'reaction'))",
                &[&o.id, &id],
            )
            .await?
            .map(|r| user_mail_entry(&r.get::<_, Value>(0))),
        "node" => {
            let name = q.node.unwrap_or_default();
            let mail = client
                .query_opt(
                    "SELECT to_jsonb(m) FROM ot.mail m WHERE ((m.sender NOT LIKE '@org:%' AND m.sender NOT LIKE '@net:%' AND COALESCE(m.ev->>'variant','') <> 'runtime.external_unroutable' AND m.extra->>'transfer_failure' IS NULL) OR NOT EXISTS (SELECT 1 FROM ot.orgs inbox_org WHERE inbox_org.id=m.org_id AND inbox_org.settings->'org_inbox_enabled'='false'::jsonb)) AND org_id = $1 AND uid = $2
                        AND (recipient_name = $3 OR sender = $3)",
                    &[&o.id, &id, &name],
                )
                .await?
                .map(|r| {
                    let m: Value = r.get(0);
                    let mut entry = compute::mail_entry(&m);
                    entry["to"] = m["recipient_name"].clone();
                    // an agent-addressed message reads or not by the recipient's row (the unread states the inbox counts); a
                    // sender's view of what it sent answers for that recipient (USER 2026-11-01 mc13db4358667)
                    entry["unread"] = json!(matches!(m["state"].as_str(), Some("pending" | "delivering")));
                    entry
                });
            // the agent's own mail to an outside party, which is in its Sent as the org mailbox's row (orginbox::sent_entry)
            match mail { Some(m) => Some(m), None => crate::domain::orginbox::agent_sent_by_id(&**client, o.id, &id, &name).await? }
        }
        other => return Err(ApiError::bad_request(format!("no mailbox {other}"))),
    };
    // an org row: its entry, and an inbound row's holder copies (a mail link's "View in @agent's inbox")
    let mut found = match (boxname.as_str(), found) {
        ("org", Some(raw)) => {
            let mut entry = crate::domain::orginbox::entry(&raw);
            let copies = crate::domain::orginbox::row_copies(&**client, o.id, &raw).await?;
            if copies.as_array().is_some_and(|a| !a.is_empty()) { entry["copies"] = copies; }
            Some(entry)
        }
        (_, found) => found,
    };
    if let Some(entry) = found.as_mut() {
        if boxname == "org" {
            crate::domain::reactions::attach_to_org_inbox_entries(&**client, o.id, std::slice::from_mut(entry)).await?;
        } else {
            crate::domain::reactions::attach_to_mail_entries(&**client, o.id, std::slice::from_mut(entry)).await?;
        }
    }
    Ok(Json(json!({ "found": found.is_some(), "mail": found })))
}

#[derive(Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct ReactBody {
    emoji: String,
    op: String,
}

/// `POST /api/orgs/{slug}/mail/{id}/reactions`: the desktop user adds or removes a reaction
/// on a message in their own chats or inbox (OrgInboxModal stays read-only per Q5-A).
#[logged]
pub async fn react(
    State(e): State<Arc<Engine>>,
    Path((slug, id)): Path<(String, String)>,
    Json(b): Json<ReactBody>,
) -> ApiResult<Json<Value>> {
    let o = org(&e, &slug)?;
    let op = match b.op.as_str() {
        "add" => crate::domain::reactions::Op::Add,
        "remove" => crate::domain::reactions::Op::Remove,
        _ => return Err(ApiError::unprocessable("op must be add or remove")),
    };
    let out = crate::domain::reactions::user_react(&e, o.id, &id, &b.emoji, op).await?;
    Ok(Json(json!({
        "ok": out.ok,
        "message_id": out.message_id,
        "emoji": out.emoji,
        "active": out.active,
        "changed": out.changed,
        "reactions": out.reactions,
        "woke_author": out.woke_author,
    })))
}

/// One message of the user's box read by id: the common row, whether it is still unread, and for the user's own mail its
/// recipient, as the agent box's read names it (docket mail-link-context-menus-open-in-recipient-s-inbo).
#[logged]
fn user_mail_entry(raw: &Value) -> Value {
    let mut entry = compute::mail_entry(raw);
    entry["unread"] = json!(raw["state"] == "pending");
    if raw["sender"] == "@user" { entry["to"] = raw["recipient_name"].clone(); }
    entry
}

#[derive(Deserialize, Debug)]
pub struct LastQuery {
    last: Option<i64>,
}

/// The event log, oldest first; `last` bounds it (none = the whole record).
#[logged]
pub async fn events(State(e): State<Arc<Engine>>, Path(slug): Path<String>, Query(q): Query<LastQuery>) -> ApiResult<Json<Value>> {
    let o = org(&e, &slug)?;
    let client = e.db.get().await?;
    let last = q.last.unwrap_or(100_000).clamp(1, 100_000);
    let rows = client
        .query("SELECT to_jsonb(e) FROM ot.events e WHERE org_id = $1 ORDER BY id DESC LIMIT $2", &[&o.id, &last])
        .await?;
    let total: i64 = client.query_one("SELECT count(*) FROM ot.events WHERE org_id = $1", &[&o.id]).await?.get(0);
    let mut events: Vec<Value> = rows.iter().map(|r| compute::event_entry(&r.get::<_, Value>(0))).collect();
    events.reverse();
    Ok(Json(json!({ "total": total, "events": events })))
}

#[logged]
pub async fn history(State(e): State<Arc<Engine>>, Path((slug, nid)): Path<(String, String)>) -> ApiResult<Json<Value>> {
    let o = org(&e, &slug)?;
    let a = agent(&e, &o, &nid).await?;
    let client = e.db.get().await?;
    let items: Vec<Value> = compute::agent_history(&client, a.id).await?.into_iter().map(|(_, v)| v).collect();
    Ok(Json(json!({ "items": items })))
}

/// The full record of one seat (archived seats arrive summarized).
#[logged]
pub async fn detail(State(e): State<Arc<Engine>>, Path((slug, nid)): Path<(String, String)>) -> ApiResult<Json<Value>> {
    let o = org(&e, &slug)?;
    let a = agent(&e, &o, &nid).await?;
    let client = e.db.get().await?;
    let raws = compute::agents(&client, o.id, &[a.id]).await?;
    let Some(raw) = raws.get(&a.id) else { return Err(ApiError::not_found("that agent is gone")) };
    let org_row = compute::org_row(&client, o.id).await?;
    let held = compute::audiences_held(&**client, o.id).await?;
    let chain: Vec<Value> = client
        .query(
            "WITH RECURSIVE chain(id, parent_id, scope, depth) AS (
               SELECT id, parent_id, scope, 0 FROM ot.agents WHERE id = $1
               UNION ALL SELECT x.id, x.parent_id, x.scope, c.depth + 1 FROM ot.agents x JOIN chain c ON x.id = c.parent_id
                WHERE c.depth < 1024)
             SELECT scope FROM chain ORDER BY depth DESC",
            &[&a.id],
        )
        .await?
        .iter()
        .map(|r| r.get(0))
        .collect();
    drop(client);
    let settings = crate::feed::groups::effective_settings(&org_row["settings"], &e.settings.defaults());
    let mut eff = scope::org_ceiling(&settings["dirs"]);
    for s in &chain {
        eff = scope::clamp(s, &eff);
    }
    let accounts = e.accounts.view();
    let continue_primaries = crate::runtime::freeze::primary_tiers(&e, &o.slug);
    let muse = crate::providers::muse_catalogs(&e);
    let claude = crate::providers::claude_lists(&e);
    let ctx = TreeCtx { org_settings: &settings, now: chrono::Utc::now(), accounts: &accounts, catalog: &e.catalog, continue_primaries: &continue_primaries, muse: &muse, claude: &claude, audiences_held: &held, org_slug: &o.slug };
    let mut body = agent_body(raw, &eff, a.parent_id, &ctx);
    if let Some(h) = e.agents.get(a.id) {
        let rt = h.view.load();
        if let (Some(b), Some(r)) = (body.as_object_mut(), rt.as_object()) {
            for (k, v) in r {
                b.insert(k.clone(), v.clone());
            }
        }
    }
    Ok(Json(body))
}

#[derive(Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct StatesQuery {
    pub limit: Option<i64>,
    pub before: Option<String>,
}

/// An agent's state history for node settings: spans newest first, in pages
/// by cursor, and (first page only) the time spent in each state over the
/// last 24 hours and 7 days. Every row read is one of the agent's own
/// `kind = "state"` rows, so the read never grows with inactive history.
#[logged]
pub async fn states(State(e): State<Arc<Engine>>, Path((slug, nid)): Path<(String, String)>, Query(q): Query<StatesQuery>)
    -> ApiResult<Json<Value>> {
    use crate::runtime::state_history;
    let o = org(&e, &slug)?;
    let a = agent(&e, &o, &nid).await?;
    if a.kind == "project" {
        return Err(ApiError::bad_request("State history lists an agent's states; a project has none"));
    }
    let limit = q.limit.unwrap_or(50);
    if !(1..=100).contains(&limit) {
        return Err(ApiError::bad_request("limit must be an integer from 1 to 100"));
    }
    let before = match &q.before {
        None => None,
        Some(s) => Some(s.parse::<i64>().ok().filter(|n| *n > 0)
            .ok_or_else(|| ApiError::bad_request("before must be a returned state cursor"))?),
    };
    let client = e.db.get().await?;
    let page = state_history::history_page(&client, a.id, before, limit, chrono::Utc::now()).await?;
    let out = page.http_json(&a.name);
    Ok(Json(out))
}

#[derive(Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct UsageHistoryQuery {
    pub range: Option<String>,
    pub model: Option<String>,
    pub account: Option<String>,
}

/// Per-agent (or per-project member-sum) usage history over time
/// (`GET /api/orgs/{slug}/nodes/{nid}/usage-history`).
///
/// Mirrors `GET /api/usage/history` (`24h | 7d | 30d | 90d`, default `7d`),
/// downsampled via PostgreSQL `date_bin` over `ot.turns`, with O(1) account-share
/// denominators from `ot.account_usage_hourly`. Viewer and remote-member callers
/// never receive account email addresses.
#[logged]
pub async fn usage_history(
    State(e): State<Arc<Engine>>,
    Path((slug, nid)): Path<(String, String)>,
    scope: Option<axum::Extension<crate::client_tokens::Scope>>,
    Query(q): Query<UsageHistoryQuery>,
) -> ApiResult<Json<Value>> {
    use crate::client_tokens::Scope;
    let range = q.range.as_deref().unwrap_or("7d");
    if crate::usage_history::range_secs(range).is_none() {
        return Err(ApiError::bad_request(format!("unknown range {range}")));
    }
    let o = org(&e, &slug)?;
    let a = agent(&e, &o, &nid).await?;
    let hide_emails = matches!(scope.as_ref().map(|s| &s.0), Some(Scope::Viewer { .. } | Scope::Member { full: false, .. }));
    let out = crate::agent_usage_history::query_history(
        &e,
        &a,
        range,
        q.model.as_deref(),
        q.account.as_deref(),
        hide_emails,
    )
    .await?;
    Ok(Json(out))
}

#[cfg(test)]
mod user_by_id_tests {
    use super::*;

    /// The user's own mail read back by id names its recipient, as the agent box's read does, so a link to it can offer that
    /// agent's inbox and the chat (docket mail-link-context-menus-open-in-recipient-s-inbo, bounce m782724ff17a3).
    #[test]
    fn the_users_sent_mail_names_its_recipient() {
        let sent = json!({ "uid": "m1", "sender": "@user", "recipient_kind": "agent", "recipient_name": "reader", "state": "read",
                           "kind": "message", "body": "hi", "created_at": "2026-11-28T10:00:00+00:00" });
        let row = user_mail_entry(&sent);
        assert_eq!(row["to"], "reader", "{row}");
        assert_eq!(row["unread"], false);
        let received = json!({ "uid": "m2", "sender": "reader", "recipient_kind": "user", "recipient_name": "@user", "state": "pending",
                               "kind": "message", "body": "hi", "created_at": "2026-11-28T10:00:00+00:00" });
        let row = user_mail_entry(&received);
        assert!(row.get("to").is_none(), "received mail keeps its shape: {row}");
        assert_eq!(row["unread"], true);
    }
}
