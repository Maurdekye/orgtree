//! One agent's desk: its conversation, mail from the user, turn controls,
//! files, and its scope.

use std::collections::HashMap;
use std::path::{Path as FsPath, PathBuf};
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::header;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Map, Value};
use tokio::sync::oneshot;

use crate::domain::mail::{self, From, Outgoing};
use crate::domain::scope;
use crate::domain::settings_notice::{self, ceiling_of, effective_below, scope_only, Side};
use crate::domain::node_kind::require_turn_runtime;
use crate::engine::Engine;
use crate::changes::{self, Change};
use crate::http::error::{ApiError, ApiResult};
use crate::http::orgs::org;
use crate::orgs::OrgHandle;
use crate::runtime::{self, actor::LiveView, convo, freeze, AgentMsg};
use crate::util::{gist, iso, uid};

#[derive(Debug, serde::Serialize)]
pub struct Agent {
    pub id: i64,
    pub name: String,
    pub state: String,
    pub parent_id: Option<i64>,
    pub kind: String,
}

#[logged]
pub async fn agent(engine: &Engine, org: &OrgHandle, nid: &str) -> ApiResult<Agent> {
    let client = engine.db.get().await?;
    let r = client
        .query_opt(
            "SELECT id, name, state, parent_id, kind FROM ot.agents WHERE org_id = $1 AND name = $2 AND state <> 'deleted'",
            &[&org.id, &nid],
        )
        .await?;
    match r {
        Some(r) => Ok(Agent { id: r.get(0), name: r.get(1), state: r.get(2), parent_id: r.get(3), kind: r.get(4) }),
        None => Err(ApiError::not_found(format!("no agent named {nid} in {}", org.slug))),
    }
}

/// Ask an agent's actor (started on demand) and wait for its answer.
#[logged]
async fn ask(engine: &Arc<Engine>, org_id: i64, agent_id: i64, make: impl FnOnce(oneshot::Sender<Value>) -> AgentMsg) -> ApiResult<Value> {
    let (tx, rx) = oneshot::channel();
    if !runtime::actor(engine, org_id, agent_id).send(make(tx)) {
        return Err(ApiError::unavailable("the agent's runtime is stopping"));
    }
    match tokio::time::timeout(std::time::Duration::from_secs(60), rx).await {
        Ok(Ok(v)) => Ok(v),
        _ => Err(ApiError::unavailable("the agent did not answer in time")),
    }
}

// ------------------------------------------------------------ chat

#[derive(Deserialize, Debug)]
pub struct ChatQuery {
    last: Option<i64>,
    before: Option<String>,
    after: Option<String>,
}

// The JSON response includes private transcript text and thinking. HTTP
// middleware still records request/response metadata without this body.
#[nolog]
pub async fn chat(
    State(e): State<Arc<Engine>>,
    Path((slug, nid)): Path<(String, String)>,
    Query(q): Query<ChatQuery>,
) -> ApiResult<Json<Value>> {
    let org = org(&e, &slug)?;
    let a = agent(&e, &org, &nid).await?;
    // the live half only exists while an actor runs; never start one to read
    let live = match e.agents.get(a.id) {
        Some(h) => {
            let (tx, rx) = oneshot::channel();
            if h.send(AgentMsg::Live(tx)) {
                tokio::time::timeout(std::time::Duration::from_secs(3), rx).await.ok().and_then(Result::ok)
            } else {
                None
            }
        }
        None => None,
    };
    let live = live.unwrap_or_else(|| LiveView { draft_epoch: format!("{}.idle:0", e.boot.id), ..LiveView::default() });
    // an agent imported from 3.x gets its earlier history the first time
    if let Err(err) = crate::runtime::history::ensure(&e, a.id).await {
        tracing::warn!(agent = a.id, error = %format!("{err:#}"), "earlier history could not be imported");
    }
    let client = e.db.get().await?;
    let before = q.before.as_deref().and_then(|b| b.parse::<i64>().ok());
    let after = q.after.as_deref().and_then(convo::parse_after);
    let page = convo::read(&client, a.id, q.last.unwrap_or(300), before, after).await?;
    let r = client
        .query_one(
            "SELECT occupancy, occupancy_est, last_error, session_id FROM ot.agents WHERE id = $1",
            &[&a.id],
        )
        .await?;
    let pending = client
        .query(
            &format!("SELECT to_jsonb(m), count(*) OVER () FROM ot.mail m
                      WHERE recipient_agent_id = $1 AND state IN {} AND ((m.sender NOT LIKE '@org:%' AND m.sender NOT LIKE '@net:%'
                        AND COALESCE(m.ev->>'variant','') <> 'runtime.external_unroutable'
                        AND m.extra->>'transfer_failure' IS NULL)
                        OR NOT EXISTS (SELECT 1 FROM ot.orgs inbox_org WHERE inbox_org.id=m.org_id
                            AND inbox_org.settings->'org_inbox_enabled'='false'::jsonb)) ORDER BY id LIMIT 200", mail::UNREAD_STATES),
            &[&a.id],
        )
        .await?;
    drop(client);
    let pending_count = pending.first().map(|r| r.get::<_, i64>(1)).unwrap_or(0);
    let pending_mail: Vec<Value> = pending
        .iter()
        .map(|row| {
            let m: Value = row.get(0);
            let mut p = crate::feed::compute::mail_entry(&m);
            if m["state"].as_str() == Some("delivering") {
                p["stage"] = json!("turn");
            } else if live.busy {
                p["stage"] = json!("steer");
            } else if !m["notice"].as_bool().unwrap_or(false) && e.agents.get(a.id).is_some() {
                p["stage"] = json!("queued");
            }
            p
        })
        .collect();
    let last_error: Option<String> = live.last_error.clone().or_else(|| r.get(2));
    let mut out = json!({
        "after": page.after,
        "incremental": page.incremental,
        "windowed": true,
        "before": page.before,
        "has_older": page.has_older,
        "conversation_id": format!("a{}", a.id),
        "transient": live.transient,
        "busy": live.busy,
        "turn_started_at": live.turn_started_at,
        "turn_activity": live.turn_activity,
        "queued": 0,
        "responding": live.busy,
        "mcp_readiness_waiting": live.mcp_waiting,
        "mcp_readiness_state": live.mcp_state,
        "mcp_readiness_reason": live.mcp_reason,
        "last_error": last_error,
        "occupancy": live.context.map(|c|c.used).or_else(||r.get::<_, Option<i32>>(0).map(i64::from)),
        "occupancy_estimated": if live.context.is_some() {false} else {r.get::<_, bool>(1)},
        "context_window": live.context.and_then(|c|c.window),
        "tool_tokens": live.tool_tokens,
        "shell_output": live.shell_output,
        "messages": page.messages,
        "draft_epoch": live.draft_epoch,
        "live": [],
        "init": if live.init.is_null() { Value::Null } else { live.init.clone() },
        "mail_pending": pending_count,
        "mail_stranded": 0,
        "pending_mail": pending_mail,
    });
    if page.incremental {
        out["message_updates"] = json!(page.updates);
    }
    Ok(Json(out))
}

// ------------------------------------------------------------ mail from the user

#[derive(Deserialize, Default, Debug)]
pub struct MessageBody {
    #[serde(default)]
    text: String,
    #[serde(default)]
    attachments: Vec<String>,
    reply_to: Option<Value>,
    replies: Option<Vec<Value>>,
    target: Option<Value>,
    targets: Option<Vec<Value>>,
    client_op: Option<String>,
    #[serde(default)]
    notice: bool,
    #[serde(default)]
    urgent: bool,
    #[serde(default)]
    urgent_reason: Option<String>,
    /// Where the user typed it, when the agent is told: `dm` is a new message
    /// typed in the user's chats (USER 2026-11-23 m79c022311f95); `desk` is
    /// written on the agent's desk (USER 2026-11-25 m05cea69c12e9). Any other
    /// value, and an older window that sends none, is ordinary mail.
    #[serde(default)]
    surface: Option<String>,
    /// Messages of the user's own mailbox to forward with this mail, named by
    /// identity only: `{kind: "mail" | "ask", id}`. The engine reads their
    /// text, files, senders and times from its own rows (`domain/forward.rs`;
    /// USER 2026-11-29 mb59e62f8fe56). `text` is then the user's note.
    #[serde(default)]
    forward: Vec<Value>,
    /// With `forward`: answer what would be forwarded, and which files are
    /// gone, and send nothing (the picker's check before Send).
    #[serde(default)]
    forward_check: bool,
}

/// Whether a user's message is marked as typed in their chats (the DM panel).
/// Only a NEW message is: a reply already says what it answers, and a notice
/// expects no reply (USER 2026-11-23 m034b5c83b8f2, "all accepted").
#[nolog]
fn dm_panel_mark(surface: Option<&str>, notice: bool, reply: bool) -> bool {
    surface == Some("dm") && !notice && !reply
}

/// Whether a user's message is marked as written on the agent's desk, where
/// the agent's answer is its turn text (USER 2026-11-25 15:06:22Z
/// m05cea69c12e9). Replies too: a desk reply is read on the desk. Never a notice.
#[nolog]
fn desk_mark(surface: Option<&str>, notice: bool) -> bool {
    surface == Some("desk") && !notice
}

#[logged]
pub async fn message(
    State(e): State<Arc<Engine>>,
    Path((slug, nid)): Path<(String, String)>,
    Json(b): Json<MessageBody>,
) -> ApiResult<Json<Value>> {
    let org = org(&e, &slug)?;
    let a = agent(&e, &org, &nid).await?;
    let text = b.text.trim_end().to_string();
    let to_project = crate::domain::projects::is_project(&**e.db.get().await?, a.id).await?;
    // a forward is mail whatever its note says: "/compact" under a forwarded message is a note
    if !b.forward.is_empty() {
        return forward_message(&e, &org, &a, b, to_project).await;
    }
    // slash commands go to the CLI as typed; a project has none
    if is_cli_command(&text, &b.attachments, to_project) {
        let cmd = text.clone();
        let r = ask(&e, org.id, a.id, move |tx| AgentMsg::Command(cmd, tx)).await?;
        if r["started"].as_bool().unwrap_or(false) {
            return Ok(Json(json!({ "accepted": true, "command": true, "compacting": text == "/compact" })));
        }
        return Err(ApiError::conflict(r["reason"].as_str().unwrap_or("the command could not start").to_string()));
    }
    let mut out = Outgoing::new(From::User, &a.name, &text);
    out.notice = b.notice;
    out.urgent = b.urgent;
    out.urgent_reason = b.urgent_reason;
    out.client_op = b.client_op.filter(|s| !s.is_empty() && s.len() <= 200);
    out.attachments = user_attachments(&b.attachments)?;
    out.reply_to = match (&b.target, &b.reply_to) {
        (Some(t), _) => resolve_target(&e, &org, t, None).await?,
        (None, Some(r)) if r.is_object() && r.get("selection").is_some() => resolve_target(&e,&org,r,Some(a.id)).await?,
        (None, Some(r)) if r.is_object() => Some(r.clone()),
        _ => None,
    };
    if b.targets.is_some() && (b.target.is_some() || b.reply_to.is_some() || b.replies.is_some()) {
        return Err(ApiError::bad_request("use targets or the legacy reply fields, not both"));
    }
    if let Some(targets)=&b.targets {
        if targets.is_empty() || targets.len()>crate::domain::replies::MAX_REPLIES { return Err(ApiError::bad_request("targets needs 1 to 50 qualified messages")); }
        for target in targets {
            if let Some(q)=resolve_target(&e,&org,target,Some(a.id)).await? { out.replies.push(q); }
        }
    } else if let Some(replies)=&b.replies {
        if replies.is_empty() || replies.len()>crate::domain::replies::MAX_REPLIES || replies.iter().any(|q| !q.is_object()) { return Err(ApiError::bad_request("replies needs 1 to 50 qualified messages")); }
        // Durable source identities are revalidated by the existing legacy
        // event-context path; mailbox identities resolve server-side.
        for q in replies {
            if q.get("source_event_ref").is_some() || q["target"].get("source_event_ref").is_some() { out.replies.push(resolve_event_reply(&e,&org,&a.name,q).await?); }
            else if let Some(q)=resolve_target(&e,&org,q,Some(a.id)).await? { out.replies.push(q); }
        }
        if b.reply_to.as_ref().is_some_and(|q| replies.first().is_none_or(|first| q != first)) { return Err(ApiError::bad_request("reply_to must match the first replies target")); }
    }
    out.dm_panel = dm_panel_mark(b.surface.as_deref(), b.notice, out.reply_to.is_some() || !out.replies.is_empty());
    out.desk = desk_mark(b.surface.as_deref(), b.notice);
    let sent = mail::send(&e, org.id, out).await?;
    let halted = sent.delivery.contains("is halted");
    // the user writing to a project grants it an audience to the user, after
    // the delivery committed; a failed grant leaves the mail delivered
    let audience = if to_project { Some(project_audience(&e, org.id, a.id).await) } else { None };
    Ok(Json(json!({
        "accepted": true, "id": sent.uid, "ref": format!("@mail:{}", sent.uid),
        "deferred": sent.deferred, "delivery": sent.delivery, "recipient_state": sent.recipient_state,
        "halted": halted, "notice": b.notice, "dnd_held": sent.dnd_held, "audience_grant": audience,
        "steering": !sent.dnd_held && e.agents.get(a.id).map(|h| h.view.load().get("busy").and_then(Value::as_bool).unwrap_or(false)).unwrap_or(false),
    })))
}

/// The user forwards messages of their own mailbox to this agent or project:
/// one new mail from the user that carries their copies (`domain/forward.rs`).
/// It is ordinary user mail in every other way: it wakes the agent unless it
/// is a notice, it is a job in a project's queue, and it grants what any user
/// mail grants.
#[logged]
pub(crate) async fn forward_message(e: &Arc<Engine>, org: &Arc<OrgHandle>, a: &Agent, b: MessageBody, to_project: bool) -> ApiResult<Json<Value>> {
    use crate::domain::forward;
    if b.target.is_some() || b.targets.is_some() || b.reply_to.is_some() || b.replies.is_some() {
        return Err(ApiError::bad_request("a forward is a new message: it cannot also be a reply"));
    }
    let sources = forward::resolve(e, org, &b.forward).await?;
    if b.forward_check {
        return Ok(Json(json!({ "accepted": false, "check": true, "forward": forward::preview(e, &sources) })));
    }
    let note = b.text.trim_end().to_string();
    let own = user_attachments(&b.attachments)?;
    let staged = forward::stage(e, org, a.id, &a.name, sources).await?;
    let mut out = Outgoing::new(From::User, &a.name, &forward::compose_body(&staged.items, &note));
    out.notice = b.notice;
    out.urgent = b.urgent;
    out.urgent_reason = b.urgent_reason.clone();
    out.client_op = b.client_op.clone().filter(|s| !s.is_empty() && s.len() <= 200);
    out.attachments = own.into_iter().chain(staged.attachments.iter().cloned()).collect();
    out.forward = Some(json!({ "note": note, "items": staged.items }));
    // a forward from the chats is a new message typed there: the agent answers by mail
    out.dm_panel = dm_panel_mark(b.surface.as_deref(), b.notice, false);
    out.desk = desk_mark(b.surface.as_deref(), b.notice);
    let sent = match mail::send(e, org.id, out).await {
        Ok(sent) => sent,
        Err(error) => {
            // a forward that was not sent leaves no copies in the destination's folder
            forward::discard(e, &staged).await;
            return Err(error.into());
        }
    };
    let halted = sent.delivery.contains("is halted");
    let audience = if to_project { Some(project_audience(e, org.id, a.id).await) } else { None };
    Ok(Json(json!({
        "accepted": true, "id": sent.uid, "ref": format!("@mail:{}", sent.uid),
        "deferred": sent.deferred, "delivery": sent.delivery, "recipient_state": sent.recipient_state,
        "halted": halted, "notice": b.notice, "dnd_held": sent.dnd_held, "audience_grant": audience,
        "forwarded": staged.items.len(), "missing": staged.missing,
        "steering": !sent.dnd_held && e.agents.get(a.id).map(|h| h.view.load().get("busy").and_then(Value::as_bool).unwrap_or(false)).unwrap_or(false),
    })))
}

/// Whether a user's message is a command for the agent's CLI rather than mail:
/// one line starting with "/", no attachments, to an agent. A project runs no
/// CLI and its actor answers no command (runtime/actor.rs `spawn`), so there
/// the same line is ordinary mail for its queue (desk parity G19).
#[nolog]
fn is_cli_command(text: &str, attachments: &[String], to_project: bool) -> bool {
    !to_project && text.starts_with('/') && !text.contains('\n') && attachments.is_empty()
}

#[cfg(test)]
mod cli_command_tests {
    use super::is_cli_command;

    #[test]
    fn a_one_line_slash_message_to_an_agent_is_a_command_for_its_cli() {
        assert!(is_cli_command("/compact", &[], false), "positive control: the agent's command");
        assert!(!is_cli_command("/compact\nand more", &[], false), "two lines are mail");
        assert!(!is_cli_command("/compact", &["u0123456789ab-notes.txt".to_string()], false),
            "a staged file makes it mail");
        assert!(!is_cli_command("compact", &[], false), "no slash, no command");
    }

    #[test]
    fn a_slash_message_to_a_project_is_mail_for_its_queue() {
        // desk parity G19 (coordinator ruling A4, 2026-10-19): a project runs
        // no CLI and its actor answers no command, so the command branch
        // answered the user "the agent did not answer in time"
        assert!(!is_cli_command("/compact", &[], true));
        assert!(!is_cli_command("/deploy the docs after the review", &[], true));
    }
}

/// The staged uploads a user's message carries, as mail attachments (at most
/// 20; the upload's `u…-` prefix is dropped from the shown name).
#[logged]
fn user_attachments(paths: &[String]) -> ApiResult<Vec<Value>> {
    let mut out = Vec::new();
    for p in paths.iter().take(20) {
        let path = PathBuf::from(p);
        let Ok(meta) = std::fs::metadata(&path) else {
            return Err(ApiError::bad_request(format!("attachment {p} no longer exists; upload it again")));
        };
        let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| p.clone());
        let name = name.split_once('-').filter(|(pre, _)| pre.starts_with('u') && pre.len() == 13).map(|(_, n)| n.to_string()).unwrap_or(name);
        out.push(json!({ "name": name, "path": p, "bytes": meta.len() }));
    }
    Ok(out)
}

#[derive(Deserialize, Default, Debug)]
pub struct BroadcastBody {
    #[serde(default)]
    text: String,
    #[serde(default)]
    attachments: Vec<String>,
    #[serde(default)]
    notice: bool,
    #[serde(default)]
    urgent: bool,
    #[serde(default)]
    urgent_reason: Option<String>,
    #[serde(default)]
    targets: Option<Vec<Value>>,
}

/// The project desk's message box (user 2026-10-18 07:33Z): one send from
/// the user to live agent children, passing through live nested projects but
/// never descending below an agent recipient (user 2026-10-23 09:42Z),
/// with the same attachments and notice flag. As an agent's list send does
/// (tools/mailtools.rs), it is one delivery per recipient through the
/// ordinary mail admission, and each recipient's outcome is reported; no
/// transaction spans the deliveries. Shared ancestors get one passive forwarded
/// user notice for this logical send, regardless of its recipient count.
#[logged]
pub async fn broadcast(
    State(e): State<Arc<Engine>>,
    Path((slug, nid)): Path<(String, String)>,
    Json(b): Json<BroadcastBody>,
) -> ApiResult<Json<Value>> {
    let org = org(&e, &slug)?;
    let a = agent(&e, &org, &nid).await?;
    let client = e.db.get().await?;
    if !crate::domain::projects::is_project(&**client, a.id).await? {
        return Err(ApiError::bad_request(format!("{nid} is not a project: write to an agent from its own desk")));
    }
    let members = crate::domain::projects::members(&**client, a.id).await?;
    drop(client);
    let mut replies_by_recipient = HashMap::new();
    if let Some(targets) = &b.targets {
        if targets.is_empty() || targets.len() > crate::domain::replies::MAX_REPLIES {
            return Err(ApiError::bad_request("targets needs 1 to 50 qualified messages"));
        }
        // Resolve every recipient's reply context before the first delivery.
        // Mail and transcript references are recipient-scoped; the durable
        // target helpers perform the same authorization as /message.
        for to in &members {
            let recipient = agent(&e, &org, to).await?;
            let mut replies = Vec::with_capacity(targets.len());
            for target in targets {
                if target.get("source_event_ref").is_some() {
                    replies.push(resolve_event_reply(&e, &org, &recipient.name, target).await?);
                } else if let Some(reply) = resolve_target(&e, &org, target, Some(recipient.id)).await? {
                    replies.push(reply);
                }
            }
            replies_by_recipient.insert(to.clone(), replies);
        }
    }
    let text = b.text.trim_end().to_string();
    let attachments = user_attachments(&b.attachments)?;
    if text.trim().is_empty() && attachments.is_empty() {
        return Err(ApiError::bad_request("the message is empty"));
    }
    if members.is_empty() {
        return Err(ApiError::conflict(format!("no live agent works under project {}", a.name)));
    }
    let mut sent = Vec::new();
    let mut refused = Vec::new();
    let mut notices = crate::domain::runtime_notices::ForwardedUserNotices::default();
    crate::domain::dnd::validate_urgent(b.urgent,b.urgent_reason.as_deref(),true,false)?;
    // one id for this send: its copies are one megaphone send in the user's chats
    let mark = megaphone_mark(a.id, &a.name, &crate::util::uid("g"), members.len());
    for to in &members {
        let mut out = project_broadcast_message(to, &text, b.notice, &attachments);
        out.megaphone = Some(mark.clone());
        out.replies = replies_by_recipient.remove(to).unwrap_or_default();
        if b.urgent {
            let c=e.db.get().await?;
            let on:bool=c.query_one("SELECT coalesce((SELECT ot.agent_dnd(id) FROM ot.agents WHERE org_id=$1 AND name=$2),false)",&[&org.id,to]).await?.get(0);
            if on {out.urgent=true;out.urgent_reason=b.urgent_reason.clone();}
        }
        let urgent=out.urgent;
        match mail::send_with_notices(&e, org.id, out, &mut notices).await {
            Ok(s) => sent.push(json!({ "to": to, "id": s.uid, "delivery": s.delivery, "deferred": s.deferred, "dnd_held":s.dnd_held, "urgent":urgent, "urgent_ignored":b.urgent && !urgent })),
            Err(err) => refused.push(json!({ "to": to, "why": err.to_string() })),
        }
    }
    // at least one committed delivery: the project gets its audience to the user
    let audience = if sent.is_empty() { None } else { Some(project_audience(&e, org.id, a.id).await) };
    Ok(Json(json!({ "accepted": !sent.is_empty(), "project": a.name, "sent": sent, "refused": refused, "notice": b.notice,
                    "audience_grant": audience })))
}

#[nolog]
fn project_broadcast_message(to: &str, text: &str, notice: bool, attachments: &[Value]) -> Outgoing {
    let mut out = Outgoing::new(From::User, to, text);
    // Project contact, not independent direct contact with every recipient.
    // Ancestor forwarding remains enabled; only personal grants are suppressed.
    out.grant_reply_audience = false;
    out.notice = notice;
    out.attachments = attachments.to_vec();
    out
}

/// What every copy of one megaphone send carries: the project it was sent
/// through, one id shared by the copies of that send, and how many agents it
/// reached for (USER 2026-11-23 mb52269db6058).
#[nolog]
fn megaphone_mark(project: i64, name: &str, send: &str, to: usize) -> Value {
    json!({ "id": project, "name": name, "send": send, "to": to })
}

#[cfg(test)]
mod project_user_contact_tests {
    use super::*;

    #[test]
    fn every_megaphone_copy_names_its_project_and_its_send() {
        assert_eq!(megaphone_mark(7, "crew", "g1", 3), json!({ "id": 7, "name": "crew", "send": "g1", "to": 3 }));
    }

    #[test]
    fn broadcast_is_user_mail_without_a_personal_grant() {
        let out = project_broadcast_message("member", "hello", false, &[]);
        assert!(matches!(out.from, From::User));
        assert!(!out.grant_reply_audience, "project fan-out must not grant members personal user access");
    }

    #[test]
    fn broadcast_body_accepts_qualified_targets() {
        let body: BroadcastBody = serde_json::from_value(json!({
            "text": "about this plan",
            "targets": [{ "kind": "document", "org": "demo", "id": "plan-1" }]
        })).unwrap();
        assert_eq!(body.targets, Some(vec![json!({ "kind": "document", "org": "demo", "id": "plan-1" })]));
    }
    #[test]
    fn broadcast_keeps_delivery_metadata_and_direct_mail_keeps_granting() {
        let attachments = [json!({"name":"synthetic.txt"})];
        let out = project_broadcast_message("member", "hello", true, &attachments);
        assert_eq!(out.to,"member");
        assert_eq!(out.body,"hello");
        assert!(out.notice);
        assert_eq!(out.attachments,attachments);
        assert!(out.wake);
        assert!(Outgoing::new(From::User,"member","direct").grant_reply_audience);
    }
}

/// Grant a project the user's audience after the user's mail to it was
/// delivered (`audiences::grant_user_audience_to_project`). A failure does
/// not undo the delivery: it is reported as "delivered but audience grant failed".
#[logged]
async fn project_audience(e: &Arc<Engine>, org_id: i64, project: i64) -> Value {
    match crate::domain::audiences::grant_user_audience_to_project(e, org_id, project).await {
        Ok(()) => json!({ "granted": true }),
        Err(err) => {
            tracing::warn!(project, error = %format!("{err:#}"), "granting a project the user's audience failed");
            json!({ "granted": false, "error": format!("delivered but audience grant failed: {err:#}") })
        }
    }
}

/// Plural event targets carry identity keys; the quoted bytes and sender are
/// derived from the durable event, not trusted from operator input.
#[logged]
pub(crate) async fn resolve_event_reply(e:&Engine,org:&OrgHandle,recipient:&str,q:&Value) -> ApiResult<Value> {
    if let Some((identity,selector))=crate::domain::reply_sources::wrapper(q)? {
        if identity["source_event_ref"]["agent"].as_str()!=Some(recipient) { return Err(ApiError::bad_request("reply source belongs to another transcript")); }
        return Ok(crate::domain::reply_sources::load(e,org,&crate::domain::reply_sources::Reader::User,identity,&selector.part()).await?.capture(&selector)?);
    }
    let source=&q["source_event_ref"];
    if source["org"].as_str()!=Some(org.slug.as_str()) { return Err(ApiError::bad_request("reply source belongs to another organization")); }
    let name=source["agent"].as_str().ok_or_else(|| ApiError::bad_request("reply source needs its agent"))?;
    if name!=recipient { return Err(ApiError::bad_request("reply source belongs to another transcript")); }
    let generation=source["generation"].as_i64().and_then(|n| i32::try_from(n).ok()).ok_or_else(|| ApiError::bad_request("reply source needs its generation"))?;
    let client=e.db.get().await?;
    if let Some(id)=source["eventId"].as_str().and_then(|s| s.strip_prefix("mail:")) {
        if q["mail_id"].as_str()!=Some(id) { return Err(ApiError::bad_request("mail card identity must match its source")); }
        let row=client.query_opt("SELECT m.sender,m.body FROM ot.mail m JOIN ot.agents a ON a.id=m.recipient_agent_id WHERE a.org_id=$1 AND a.name=$2 AND a.generation=$3 AND m.uid=$4 AND ((m.sender NOT LIKE '@org:%' AND m.sender NOT LIKE '@net:%' AND COALESCE(m.ev->>'variant','') <> 'runtime.external_unroutable' AND m.extra->>'transfer_failure' IS NULL) OR NOT EXISTS(SELECT 1 FROM ot.orgs o WHERE o.id=m.org_id AND o.settings->'org_inbox_enabled'='false'::jsonb))",&[&org.id,&name,&generation,&id]).await?;
        let Some(row)=row else { return Err(ApiError::not_found("that mail card is unavailable for this desk generation")); };
        return Ok(json!({"source_event_ref":source,"mail_id":id,"sender":row.get::<_,String>(0),"quoted_context":gist(&row.get::<_,String>(1),4000)}));
    }
    let seq=source["eventId"].as_str().and_then(|s| s.strip_prefix('e')).and_then(|s| s.parse::<i64>().ok()).ok_or_else(|| ApiError::bad_request("reply source needs a durable event id"))?;
    let row=client.query_opt("SELECT c.body FROM ot.convo c JOIN ot.agents a ON a.id=c.agent_id WHERE a.org_id=$1 AND a.name=$2 AND a.generation=$3 AND c.seq=$4",&[&org.id,&name,&generation,&seq]).await?;
    let Some(row)=row else { return Err(ApiError::not_found("that reply event is no longer available for this generation")); };
    let body:Value=row.get(0);
    let (sender,text)=crate::domain::replies::event_context(&body,name,q["mail_id"].as_str())?;
    let mut snapshot=json!({"source_event_ref":source,"quoted_context":gist(&text,4000),"sender":sender});
    if let Some(id)=q["mail_id"].as_str() { snapshot["mail_id"]=json!(id); }
    Ok(snapshot)
}

/// `{kind, org, box, node?, id}` (object identity only) → the reply snapshot.
#[logged]
pub(crate) async fn resolve_target(e: &Engine, org: &OrgHandle, t: &Value, transcript_agent: Option<i64>) -> ApiResult<Option<Value>> {
    if let Some((identity,selector))=crate::domain::reply_sources::wrapper(t)? {
        let source=crate::domain::reply_sources::load(e,org,&crate::domain::reply_sources::Reader::User,identity,&selector.part()).await?;
        if let Some(agent)=transcript_agent {
            let client=e.db.get().await?;
            if let Some(event)=identity.get("source_event_ref") {
                let generation=event["generation"].as_i64().and_then(|n|i32::try_from(n).ok()).unwrap_or(0);
                let matches:bool=client.query_one("SELECT EXISTS(SELECT 1 FROM ot.agents WHERE org_id=$1 AND id=$2 AND name=$3 AND generation=$4)", &[&org.id,&agent,&event["agent"].as_str().unwrap_or(""),&generation]).await?.get(0);
                if !matches { return Err(ApiError::bad_request("reply source belongs to another transcript")); }
            } else if identity.is_string() || identity["kind"]=="mail" {
                let id=identity.as_str().or_else(||identity["id"].as_str()).unwrap_or("").trim().trim_start_matches("@mail:");
                let matches:bool=client.query_one("SELECT EXISTS(SELECT 1 FROM ot.mail WHERE org_id=$1 AND uid=$2 AND (recipient_agent_id=$3 OR sender_agent_id=$3))", &[&org.id,&id,&agent]).await?.get(0);
                if !matches { return Err(ApiError::bad_request("reply source belongs to another conversation")); }
            }
        }
        return Ok(Some(source.capture(&selector)?));
    }
    if t["org"].as_str().is_some_and(|s| s!=org.slug) { return Err(ApiError::bad_request("reply target belongs to another organization")); }
    let kind = t["kind"].as_str().unwrap_or("");
    let id = t["id"].as_str().unwrap_or("");
    let client = e.db.get().await?;
    match kind {
        "mail" => {
            let r = client
                .query_opt("SELECT uid, sender, created_at, body, extra FROM ot.mail m WHERE org_id = $1 AND uid = $2 AND ((m.sender NOT LIKE '@org:%' AND m.sender NOT LIKE '@net:%'
                        AND COALESCE(m.ev->>'variant','') <> 'runtime.external_unroutable'
                        AND m.extra->>'transfer_failure' IS NULL)
                        OR NOT EXISTS (SELECT 1 FROM ot.orgs inbox_org WHERE inbox_org.id=m.org_id
                            AND inbox_org.settings->'org_inbox_enabled'='false'::jsonb))
                        AND ($3::bigint IS NULL OR recipient_agent_id=$3 OR sender_agent_id=$3)", &[&org.id, &id, &transcript_agent])
                .await?;
            let Some(r) = r else { return Err(ApiError::not_found("the message being answered no longer exists")) };
            // a reply to a forward quotes the user's note or the forwarded text, never the frame an agent reads
            let body = crate::domain::forward::gist_source(&r.get::<_, String>(3), &r.get::<_, Option<Value>>(4).unwrap_or(Value::Null));
            Ok(Some(json!({ "id": r.get::<_, String>(0), "from": r.get::<_, String>(1), "at": iso(r.get(2)),
                            "gist": gist(&body, 600), "kind": "mail" })))
        }
        "document" => {
            let r = client.query_opt("SELECT slug, node_name, at, title FROM ot.documents WHERE org_id = $1 AND id = ot.document_ref($1, $2)", &[&org.id, &id]).await?;
            let Some(r) = r else { return Err(ApiError::not_found("that document no longer exists")) };
            Ok(Some(json!({ "id": r.get::<_, String>(0), "from": r.get::<_, String>(1), "at": iso(r.get(2)),
                            "gist": format!("document: {}", r.get::<_, String>(3)), "kind": "document" })))
        }
        "work_item" => {
            let slug = t["slug"].as_str().unwrap_or("");
            let r = client.query_opt("SELECT slug, title, updated_at FROM ot.work_items WHERE org_id = $1 AND slug = $2", &[&org.id, &slug]).await?;
            let Some(r) = r else { return Err(ApiError::not_found("that docket item no longer exists")) };
            Ok(Some(json!({ "id": r.get::<_, String>(0), "from": "docket", "at": iso(r.get(2)),
                            "gist": format!("docket item {}: {}", r.get::<_, String>(0), r.get::<_, String>(1)), "kind": "work_item" })))
        }
        other => Err(ApiError::bad_request(format!("cannot reply to a {other}"))),
    }
}

// Unsend a pending own-agent or project message sent by @user, mirroring
// Hubchat 1.7.0 cancel-send refusal wording (cb019ed src/lib/cancelsend.ts)
// while returning the untruncated body, any missing attachment names/paths,
// and atomically reopening a pure-question ask when its answer mail is unsent.
#[nolog]
pub async fn retract(
    State(e): State<Arc<Engine>>,
    Path((slug, nid, mid)): Path<(String, String, String)>,
) -> ApiResult<Json<Value>> {
    let org = org(&e, &slug)?;
    let a = agent(&e, &org, &nid).await?;
    let mut client = e.db.get().await?;
    let tx = client.transaction().await?;
    let row = tx
        .query_opt(
            "SELECT id, sender, state, body, attachments, COALESCE(read_at, delivered_at), now()
               FROM ot.mail
              WHERE uid = $1 AND recipient_agent_id = $2
              FOR UPDATE",
            &[&mid, &a.id],
        )
        .await?;
    let Some(row) = row else {
        return Err(ApiError::conflict("That message isn't yours to unsend, or no longer exists"));
    };
    let mail_id: i64 = row.get(0);
    let sender: String = row.get(1);
    let state: String = row.get(2);
    let body: String = row.get(3);
    let attachments: Value = row.get(4);
    let read_at: Option<chrono::DateTime<chrono::Utc>> = row.get(5);
    let now: chrono::DateTime<chrono::Utc> = row.get(6);
    if sender != "@user" {
        return Err(ApiError::conflict("That message isn't yours to unsend, or no longer exists"));
    }
    if state != "pending" {
        return Err(match state.as_str() {
            "retracted" => ApiError::conflict("Already unsent"),
            "delivered" | "read" if a.kind != "project" => {
                let mut extra = json!({
                    "reason": "already_read",
                    "now": now.timestamp_millis(),
                });
                if let Some(at) = read_at {
                    extra["read_at"] = json!(crate::util::iso(at));
                }
                ApiError::conflict("Already read, so it can't be unsent").with(extra)
            }
            _ => ApiError::conflict("Already delivered, so it can't be unsent")
                .with(json!({ "reason": "already_delivered" })),
        });
    }

    let mut reopened_ask: Option<(String, Option<Value>, bool)> = None;
    if let Some(ar) = tx
        .query_opt(
            "SELECT uid, kind, body, rev, answer, work_items
               FROM ot.asks
              WHERE org_id = $1 AND agent_id = $2 AND answer_mail = $3
              FOR UPDATE",
            &[&org.id, &a.id, &mid],
        )
        .await?
    {
        let ask_uid: String = ar.get(0);
        let ask_kind: String = ar.get(1);
        let ask_body: Value = ar.get(2);
        let ask_rev: i32 = ar.get(3);
        let ask_answer: Option<Value> = ar.get(4);
        let ask_work_items: Vec<String> = ar.get(5);
        let parts = crate::domain::asks::Parts::of(&ask_body);
        if ask_kind == "elicitation"
            || parts.credit.is_some()
            || parts.scope.is_some()
            || parts.questions.is_empty()
        {
            return Err(ApiError::conflict("Credit, scope and permission decisions can't be unsent"));
        }
        // Match domain::asks::settle lock direction (ot.asks -> ot.agents) so concurrent
        // unsend of two answered asks on the same agent serializes cleanly.
        tx.execute("SELECT 1 FROM ot.agents WHERE id = $1 FOR NO KEY UPDATE", &[&a.id]).await?;
        let other_open = tx
            .query_opt(
                "SELECT uid FROM ot.asks WHERE agent_id = $1 AND status = 'open' ORDER BY id DESC LIMIT 1 FOR UPDATE",
                &[&a.id],
            )
            .await?;
        if other_open.is_some() {
            return Err(ApiError::conflict("A newer request is already open, so this answer can't be unsent"));
        }
        let next_rev = ask_rev + 1;
        let (next_kind, next_body) = crate::domain::asks::compose(&ask_uid, next_rev, &parts);
        tx.execute(
            "UPDATE ot.asks
                SET status = 'open',
                    kind = $2,
                    body = $3,
                    rev = $4,
                    resolved_at = NULL,
                    reason = NULL,
                    answer = NULL,
                    answer_mail = NULL,
                    answered_via = NULL
              WHERE uid = $1",
            &[&ask_uid, &next_kind, &next_body, &next_rev],
        )
        .await?;
        let touches_docket = !ask_work_items.is_empty()
            || !crate::domain::asks::attached_tabs(&parts.questions).is_empty();
        reopened_ask = Some((ask_uid, ask_answer, touches_docket));
    }

    tx.execute("UPDATE ot.mail SET state = 'retracted' WHERE id = $1", &[&mail_id]).await?;
    tx.commit().await?;
    drop(client);

    let (missing_attachments, missing_paths): (Vec<String>, Vec<String>) =
        tokio::task::spawn_blocking(move || {
            let mut names = Vec::new();
            let mut paths = Vec::new();
            for att in attachments.as_array().into_iter().flatten() {
                if att["transfer_removed"] == true {
                    continue;
                }
                let path = att["path"].as_str().unwrap_or("");
                if path.is_empty() || !std::path::Path::new(path).is_file() {
                    let name = att["name"].as_str().filter(|s| !s.is_empty()).unwrap_or(path);
                    if !name.is_empty() {
                        names.push(name.to_string());
                    }
                    if !path.is_empty() {
                        paths.push(path.to_string());
                    }
                }
            }
            (names, paths)
        })
        .await
        .map_err(anyhow::Error::from)?;

    let mut note = vec![Change::Mailbox(a.id), Change::UserMail];
    let mut out = json!({ "retracted": mid, "body": body });
    if !missing_attachments.is_empty() {
        out["missing_attachments"] = json!(missing_attachments);
    }
    if !missing_paths.is_empty() {
        out["missing_paths"] = json!(missing_paths);
    }
    if let Some((ask_uid, ask_answer, touches_docket)) = reopened_ask {
        note.push(Change::Asks);
        note.push(Change::Agent(a.id));
        if touches_docket {
            note.push(Change::Docket);
        }
        out["reopened_ask"] = json!({ "id": ask_uid, "answer": ask_answer });
    }
    changes::notify(&e, &org, note);
    Ok(Json(out))
}

// ------------------------------------------------------------ turn controls

/// User batch control: resolve and validate the entire set before asking any
/// actor, then overlap all stop/settle waits (the same admission order as F05).
#[logged]
pub async fn halt_batch(engine: &Arc<Engine>, org: &OrgHandle, args: &Value, on: bool) -> ApiResult<Value> {
    let Some(values) = args["nodes"].as_array().filter(|v| !v.is_empty()) else {
        return Err(ApiError::bad_request("nodes must be a nonempty list of agent names"));
    };
    let mut targets: Vec<Agent> = Vec::new();
    for value in values {
        let Some(name) = value.as_str().filter(|name| !name.is_empty()) else {
            return Err(ApiError::bad_request("every node must be an agent name"));
        };
        if targets.iter().any(|a| a.name == name) { continue; }
        let a = agent(engine, org, name).await?;
        require_turn_runtime(&a.kind, &a.name)?;
        if a.state != "live" {
            return Err(ApiError::conflict(format!("{} is not live", a.name)));
        }
        targets.push(a);
    }
    let targets: Vec<(i64, String)> = targets.into_iter().map(|a| (a.id, a.name)).collect();
    Ok(crate::tools::control::halt_targets(engine, org.id, &targets, on, false).await?)
}

#[logged]
pub async fn interrupt(State(e): State<Arc<Engine>>, Path((slug, nid)): Path<(String, String)>) -> ApiResult<Json<Value>> {
    let org = org(&e, &slug)?;
    let a = agent(&e, &org, &nid).await?;
    require_turn_runtime(&a.kind, &a.name)?;
    if e.agents.get(a.id).is_none() {
        return Ok(Json(json!({ "interrupted": false, "reason": "no turn is running" })));
    }
    Ok(Json(ask(&e, org.id, a.id, AgentMsg::Interrupt).await?))
}

#[derive(Deserialize, Debug)]
pub struct DndBody { dnd: bool }

#[logged]
pub async fn dnd(State(e): State<Arc<Engine>>, Path((slug,nid)): Path<(String,String)>, Json(body): Json<DndBody>) -> ApiResult<Json<Value>> {
    let org=org(&e,&slug)?;
    let a=agent(&e,&org,&nid).await?;
    require_turn_runtime(&a.kind,&a.name)?;
    Ok(Json(crate::domain::dnd::set(&e,org.id,a.id,body.dnd,true).await?))
}

#[logged]
pub async fn halt(State(e): State<Arc<Engine>>, Path((slug, nid)): Path<(String, String)>) -> ApiResult<Json<Value>> {
    let org = org(&e, &slug)?;
    let a = agent(&e, &org, &nid).await?;
    require_turn_runtime(&a.kind, &a.name)?;
    if a.state != "live" {
        return Err(ApiError::conflict(format!("{} is not live", a.name)));
    }
    Ok(Json(ask(&e, org.id, a.id, AgentMsg::Halt).await?))
}

#[logged]
pub async fn unhalt(State(e): State<Arc<Engine>>, Path((slug, nid)): Path<(String, String)>) -> ApiResult<Json<Value>> {
    let org = org(&e, &slug)?;
    let a = agent(&e, &org, &nid).await?;
    require_turn_runtime(&a.kind, &a.name)?;
    Ok(Json(ask(&e, org.id, a.id, AgentMsg::Unhalt).await?))
}

#[derive(Deserialize, Debug)]
pub struct HarnessQuery {
    tier: Option<String>,
}

/// The agent settings Model tab's Harness row (`harnesses::seat_row`):
/// `?tier=` is the model chosen in the tab.
#[logged]
pub async fn harness(State(e): State<Arc<Engine>>, Path((slug, nid)): Path<(String, String)>, Query(q): Query<HarnessQuery>) -> ApiResult<Json<Value>> {
    let org = org(&e, &slug)?;
    let a = agent(&e, &org, &nid).await?;
    require_turn_runtime(&a.kind, &a.name)?;
    Ok(Json(crate::harnesses::seat_row(&e, a.id, q.tier.as_deref()).await?))
}

#[derive(Deserialize, Debug)]
pub struct HireHarnessQuery {
    tier: Option<String>,
    account: Option<String>,
}

/// The hire dialog's Harness row (`harnesses::hire_row`): `?tier=` is the
/// draft's model and `?account=` the account it names, if any.
#[logged]
pub async fn hire_harness(State(e): State<Arc<Engine>>, Path(slug): Path<String>, Query(q): Query<HireHarnessQuery>) -> ApiResult<Json<Value>> {
    let _org = org(&e, &slug)?;
    let account = q.account.as_deref().map(str::trim).filter(|a| !a.is_empty());
    Ok(Json(crate::harnesses::hire_row(&e, q.tier.as_deref().unwrap_or("").trim(), account)))
}

/// Read the same effective harness the actor uses without starting a process.
/// The POST still rechecks turn/session/admission state when the user acts.
#[logged]
pub async fn compact_capability(State(e): State<Arc<Engine>>, Path((slug,nid)):Path<(String,String)>) -> ApiResult<Json<Value>> {
    let org=org(&e,&slug)?;
    let a=agent(&e,&org,&nid).await?;
    require_turn_runtime(&a.kind, &a.name)?;
    Ok(Json(crate::domain::compaction::node_capability(&e, a.id).await?))
}

#[logged]
pub async fn compact(State(e): State<Arc<Engine>>, Path((slug, nid)): Path<(String, String)>) -> ApiResult<Json<Value>> {
    let org = org(&e, &slug)?;
    let a = agent(&e, &org, &nid).await?;
    require_turn_runtime(&a.kind, &a.name)?;
    let r = ask(&e, org.id, a.id, |tx| AgentMsg::Command("/compact".into(), tx)).await?;
    Ok(Json(json!({ "started": r["started"].as_bool().unwrap_or(false), "reason": r["reason"] })))
}

#[derive(Deserialize, Debug)]
pub struct ProcessBody {
    action: String,
}

#[logged]
pub async fn process(
    State(e): State<Arc<Engine>>,
    Path((slug, nid)): Path<(String, String)>,
    Json(b): Json<ProcessBody>,
) -> ApiResult<Json<Value>> {
    let org = org(&e, &slug)?;
    let a = agent(&e, &org, &nid).await?;
    require_turn_runtime(&a.kind, &a.name)?;
    if b.action != "start" && b.action != "stop" {
        return Err(ApiError::bad_request("action must be start or stop"));
    }
    if b.action == "stop" && e.agents.get(a.id).is_none() {
        return Ok(Json(json!({ "ok": true, "action": "stop", "already": true, "paused": false, "proc_warm": false, "proc_live": false })));
    }
    let action = b.action.clone();
    Ok(Json(ask(&e, org.id, a.id, move |tx| AgentMsg::Process { action, reply: tx }).await?))
}

#[logged]
pub async fn unstick(State(e): State<Arc<Engine>>, Path((slug, nid)): Path<(String, String)>) -> ApiResult<Json<Value>> {
    let org = org(&e, &slug)?;
    let a = agent(&e, &org, &nid).await?;
    require_turn_runtime(&a.kind, &a.name)?;
    let client = e.db.get().await?;
    let r = client.query_one("SELECT frozen IS NOT NULL, limit_locked FROM ot.agents WHERE id = $1", &[&a.id]).await?;
    drop(client);
    let mut released = Vec::new();
    if r.get::<_, bool>(0) {
        released.push("frozen");
    }
    if r.get::<_, bool>(1) {
        released.push("limit_locked");
    }
    let thawed = freeze::thaw(&e, org.id, a.id, false).await?;
    if thawed {
        if let Err(error) = runtime::recovery::forget_hard_fail(&e, a.id).await {
            tracing::warn!(agent=a.id, error=%format!("{error:#}"), "manual thaw could not reset stalled report");
        }
    }
    if !thawed && r.get::<_, bool>(1) {
        let client = e.db.get().await?;
        client.execute("UPDATE ot.agents SET limit_locked = false, row_version = row_version + 1 WHERE id = $1", &[&a.id]).await?;
        changes::notify(&e, &org, vec![Change::Agent(a.id)]);
        if let Err(error) = runtime::recovery::forget_hard_fail(&e, a.id).await {
            tracing::warn!(agent=a.id, error=%format!("{error:#}"), "manual thaw wake could not reset stalled report");
        }
        runtime::wake(&e, org.id, a.id);
    }
    Ok(Json(json!({ "released": released, "status": if released.is_empty() { "nothing to release" } else { "released" } })))
}

#[derive(Deserialize, Debug)]
pub struct ContinueBody {
    account: String,
}

#[logged]
pub async fn continue_on(
    State(e): State<Arc<Engine>>,
    Path((slug, nid)): Path<(String, String)>,
    Json(b): Json<ContinueBody>,
) -> ApiResult<Json<Value>> {
    let org = org(&e, &slug)?;
    let a = agent(&e, &org, &nid).await?;
    require_turn_runtime(&a.kind, &a.name)?;
    Ok(Json(freeze::continue_on(&e, org.id, a.id, &b.account, "continue on another account (user)").await?))
}

#[logged]
pub async fn resume(State(e): State<Arc<Engine>>, Path(slug): Path<String>) -> ApiResult<Json<Value>> {
    let org = org(&e, &slug)?;
    let resumed = freeze::resume_org(&e, org.id).await?;
    Ok(Json(json!({ "resumed": resumed })))
}

#[logged]
pub async fn remote_control(Path((_slug, _nid)): Path<(String, String)>) -> ApiResult<Json<Value>> {
    Err(ApiError::unprocessable("remote control is not part of Orgtree 4"))
}

#[logged]
pub async fn mention_seen(
    State(e): State<Arc<Engine>>,
    Path((slug, nid)): Path<(String, String)>,
    body: Option<Json<Value>>,
) -> ApiResult<Json<Value>> {
    let org = org(&e, &slug)?;
    let a = agent(&e, &org, &nid).await?;
    let want_id = body
        .as_ref()
        .and_then(|Json(v)| v.get("id"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty());
    let client = e.db.get().await?;
    let changed = if let Some(mid) = want_id {
        client
            .execute(
                "UPDATE ot.agents
                    SET extra = coalesce(extra, '{}'::jsonb) - 'user_mention',
                        row_version = row_version + 1
                  WHERE id = $1 AND extra->'user_mention'->>'id' = $2",
                &[&a.id, &mid],
            )
            .await?
    } else {
        client
            .execute(
                "UPDATE ot.agents
                    SET extra = coalesce(extra, '{}'::jsonb) - 'user_mention',
                        row_version = row_version + 1
                  WHERE id = $1 AND extra ? 'user_mention'",
                &[&a.id],
            )
            .await?
    };
    drop(client);
    if changed > 0 {
        changes::notify(&e, &org, vec![Change::Agent(a.id)]);
    }
    Ok(Json(json!({ "seen": changed > 0 })))
}

// ------------------------------------------------------------ scope

#[logged]
pub async fn set_scope(
    State(e): State<Arc<Engine>>,
    Path((slug, nid)): Path<(String, String)>,
    Json(b): Json<Value>,
) -> ApiResult<Json<Value>> {
    let org = org(&e, &slug)?;
    let Some(fields) = b.as_object() else {
        return Err(ApiError::bad_request("the body must be a JSON object"));
    };
    // a settings save is a retool entry of the user's undo history
    let mut step = json!({ "op": "scope", "node": nid });
    for (k, v) in fields {
        if k != "op" && k != "node" {
            step[k] = v.clone();
        }
    }
    Ok(Json(super::undo::single(&e, &org, step).await?))
}

/// What a user scope save reads before its transaction, never inside it. The
/// save itself runs in the undo history's gesture runner (`set_scope`); what
/// the chain above does not hold is raised on the way up (the user grants it).
#[logged]
pub(crate) async fn prepare_user_scope(e: &Arc<Engine>, org: &Arc<OrgHandle>, nid: &str, b: &Value) -> anyhow::Result<()> {
    // a Muse seat's level or version is judged by its own login's catalog:
    // read stale logins before the transaction, never inside it
    if !b["effort"].is_null() || !b["model_version"].is_null() {
        let muse = {
            let client = e.db.get().await?;
            client.query_opt("SELECT tier FROM ot.agents WHERE org_id = $1 AND name = $2 AND state <> 'deleted' LIMIT 1", &[&org.id, &nid])
                .await?.is_some_and(|r| e.catalog.is_muse(&r.get::<_, String>(0)))
        };
        if muse {
            crate::providers::muse_logins_refresh(e, &org.slug).await;
        }
    }
    Ok(())
}

pub(crate) struct ScopeEffects {
    notice_ids: Vec<i64>,
    fields: Vec<String>,
    agent_id: i64,
    subtree: Vec<i64>,
    /// the levels the agent resolved to before and after the save, when the
    /// request set or cleared its effort
    effort_change: Option<(String, String)>,
    structural: bool,
    org_folders_changed: bool,
    out: Value,
}

/// The settings of an agent a save may say it was based on (`domain/expect.rs`), beside `charter`,
/// `team_charter` and `peer_mail`: each as `configured_scope` shows it to a window.
const SCOPE_FIELDS: &[&str] = &["add_dirs", "tools", "org_visibility", "permission_mode", "effort", "model_version", "fast_mode",
    "account_fallback", "auto_cheap_compact", "session"];

/// Shared mutation path for direct user edits and atomic request approvals.
#[logged]
pub(crate) async fn apply_user_scope_in_tx(
    e: &Engine, org: &Arc<OrgHandle>, tx: &tokio_postgres::Transaction<'_>, nid: &str, b: &Value,
    approved_dirs: Option<&[Value]>,
) -> anyhow::Result<ScopeEffects> {
    apply_user_scope_in_tx_with_pre_clamp(e, org, tx, nid, b, approved_dirs, None).await
}

/// Same mutation path when an earlier `switch_model` step in the same
/// transactional gesture clamped stored explicit effort: compare `expect.effort`
/// against the pre-switch effort so a stale draft matching the clamp target
/// still refuses with 409 and rolls back the switch.
#[logged]
pub(crate) async fn apply_user_scope_in_tx_with_pre_clamp(
    e: &Engine, org: &Arc<OrgHandle>, tx: &tokio_postgres::Transaction<'_>, nid: &str, b: &Value,
    approved_dirs: Option<&[Value]>, pre_clamp_effort: Option<&str>,
) -> anyhow::Result<ScopeEffects> {
    // What the edit started from, when the window says so (`domain/expect.rs`). It is taken out of
    // the body here, so nothing below sees it and the recorded change does not carry it.
    let (stripped, expect) = crate::domain::expect::split(b)
        .map_err(|why| anyhow::Error::new(crate::domain::UserError::BadRequest(why)))?;
    let b = &stripped;
    // Same order as org-folder settings/revocation: org before agent rows.
    // Approval acquires this before opening its card or changing credits too.
    // Settings are non-key columns. Serialize their writers without blocking
    // org FK KEY SHARE checks from node/event writers holding agent rows.
    let stored: Value = tx.query_one("SELECT settings FROM ot.orgs WHERE id = $1 FOR NO KEY UPDATE", &[&org.id]).await?.get(0);
    let a = {
        let r = tx
            .query_opt(
                "SELECT id, name, state, parent_id, kind FROM ot.agents WHERE org_id = $1 AND name = $2 AND state <> 'deleted'",
                &[&org.id, &nid],
            )
            .await?;
        match r {
            Some(r) => Agent { id: r.get(0), name: r.get(1), state: r.get(2), parent_id: r.get(3), kind: r.get(4) },
            None => crate::refuse!(NotFound, "no agent named {nid}"),
        }
    };
    let row = tx
        .query_one("SELECT scope, charter, team_charter, tier, account, pending_account->>'account',kind, pending_switch->>'tier' FROM ot.agents WHERE id = $1 FOR UPDATE", &[&a.id])
        .await?;
    if row.get::<_,String>(6)=="project" && !b.as_object().is_some_and(|o|
        o.contains_key("peer_mail") && o.keys().all(|k|matches!(k.as_str(),"op"|"node"|"peer_mail"))) {
        crate::refuse!(BadRequest,"project scope accepts only peer_mail; use project settings for project policy");
    }
    let peer_mail = b.get("peer_mail").map(|value| value.as_bool()
        .ok_or_else(|| anyhow::Error::new(crate::domain::UserError::BadRequest("peer_mail must be a boolean".into())))).transpose()?;
    let before: Value = row.get(0);
    let (old_charter, old_team): (Option<String>, Option<String>) = (row.get(1), row.get(2));
    // Compared under the row lock this save writes under: when a field is no longer what the edit
    // started from, nothing is written and the answer says what is stored, who changed it and when.
    if let Some(expect) = &expect {
        let configured = scope::normalize(&before);
        // each field as the tree shows it to a window: `charter`, `team_charter`, `peer_mail`, else `configured_scope`
        let shown = |field: &str| -> Option<Value> {
            Some(match field {
                "charter" => json!(old_charter),
                "team_charter" => json!(old_team),
                "peer_mail" => json!(crate::domain::peer_mail::enabled(&configured)),
                "effort" => match pre_clamp_effort {
                    Some(level) => json!(level),
                    None => configured.get("effort").cloned().unwrap_or(Value::Null),
                },
                key if SCOPE_FIELDS.contains(&key) => configured.get(key).cloned().unwrap_or(Value::Null),
                _ => return None,
            })
        };
        let mut changed = crate::domain::expect::differing(expect, shown)
            .map_err(|why| anyhow::Error::new(crate::domain::UserError::BadRequest(why)))?;
        if !changed.is_empty() {
            for field in &mut changed {
                field.by = crate::domain::expect::agent_changed_by(tx, a.id, &field.field).await?;
            }
            return Err(anyhow::Error::new(crate::domain::expect::refusal(&format!("agent:{}", a.name), changed)));
        }
    }
    // A speed-only save is node-local and never reconfigures a warm process.
    if let Some(value) = b.get("fast_mode").filter(|_| b.as_object().is_some_and(|o|
        o.keys().all(|k| matches!(k.as_str(), "op" | "node" | "fast_mode")))) {
        let enabled = crate::providers::fast_mode::validate_next_turn(&e.providers.state.load(), &row.get::<_,String>(3),
            before["model_version"].as_str(), row.get::<_,Option<String>>(7).as_deref(), value)?;
        let mut next = before.clone();
        next["fast_mode"] = json!(enabled);
        tx.execute("UPDATE ot.agents SET scope=$2, row_version=row_version+1 WHERE id=$1", &[&a.id,&next]).await?;
        tx.execute("INSERT INTO ot.events(org_id,op,actor,subject_agent_id,detail,via) VALUES($1,'scope','@user',$2,$3,$4)",
            &[&org.id,&a.id,&json!({"node":a.name,"change":{"fast_mode":enabled}}),&crate::caller::via()]).await?;
        let notice_ids=crate::domain::lifecycle::record(tx,org.id,"retool","@user",Some(a.id),
            &json!({"notice":settings_notice::parts(scope_only(&before),scope_only(&next))})).await?;
        return Ok(ScopeEffects { agent_id:a.id,subtree:vec![a.id],notice_ids,fields:vec!["fast_mode".into()],
            effort_change:None,structural:false,org_folders_changed:false,out:json!({"ok":true,"cascaded":[]}) });
    }
    // A node-local policy is not a permission grant. Preserve a project's
    // transparent scope and do not cascade default tools up to its ancestors.
    if let Some(enabled) = peer_mail.filter(|_| b.as_object().is_some_and(|o|
        o.keys().all(|k| matches!(k.as_str(), "op" | "node" | "peer_mail")))) {
        let next = crate::domain::peer_mail::with_setting(&before,enabled);
        tx.execute("UPDATE ot.agents SET scope=$2, row_version=row_version+1 WHERE id=$1", &[&a.id,&next]).await?;
        tx.execute("INSERT INTO ot.events(org_id,op,actor,subject_agent_id,detail,via) VALUES($1,'scope','@user',$2,$3,$4)",
            &[&org.id,&a.id,&json!({"node":a.name,"change":{"peer_mail":enabled}}),&crate::caller::via()]).await?;
        let notice_ids=crate::domain::lifecycle::record(tx,org.id,"retool","@user",Some(a.id),
            &json!({"notice":settings_notice::parts(scope_only(&before),scope_only(&next))})).await?;
        return Ok(ScopeEffects { agent_id:a.id,subtree:vec![a.id],notice_ids,fields:vec!["peer_mail".into()],
            effort_change:None,structural:false,org_folders_changed:false,out:json!({"ok":true,"peer_mail":enabled,"cascaded":[]}) });
    }
    crate::domain::tool_groups::validate(&b["tools"])?;
    // what the agents below see before this save, for their notices
    let ceiling_before = ceiling_of(tx, a.parent_id, &crate::feed::groups::effective_settings(&stored, &e.settings.defaults())).await?;
    let below_before = effective_below(tx, a.id, &before, &ceiling_before).await?;
    let mut sc = scope::normalize(&before);
    let obj = sc.as_object_mut().unwrap();
    if let Some(enabled) = peer_mail { obj.insert("peer_mail".into(),json!(enabled)); }
    let effort_saved = b.get("effort").is_some();
    if let Some(d) = b.get("add_dirs").filter(|v| v.is_array()) {
        obj.insert("add_dirs".into(), scope::normalize(&json!({ "add_dirs": d }))["add_dirs"].clone());
    }
    if let Some(t) = b.get("tools").filter(|v| v.is_object()) {
        let mut cur = obj.get("tools").cloned().unwrap_or_else(scope::default_tools);
        crate::settings::deep_merge(&mut cur, t);
        obj.insert("tools".into(), scope::normalize_tools(&cur));
    }
    if let Some(v) = b.get("org_visibility").and_then(Value::as_str) {
        if !scope::VIS_LEVELS.contains(&v) {
            crate::refuse!(BadRequest, "unknown visibility {v}");
        }
        obj.insert("org_visibility".into(), json!(v));
    }
    if let Some(v) = b.get("permission_mode").and_then(Value::as_str) {
        if !scope::PM_LEVELS.contains(&v) {
            crate::refuse!(BadRequest, "unknown permission mode {v}");
        }
        obj.insert("permission_mode".into(), json!(v));
    }
    // a Muse seat's own login and exact model (its version as this save leaves it);
    // an account change queued behind a running turn is the login the next
    // turn runs on, so that one is asked (as retool asks the account it names,
    // and with none named the same one: `accounts::next_turn_login`)
    let tier: String = row.get(3);
    let login = crate::accounts::next_turn_login(row.get::<_, Option<String>>(4).as_deref(), row.get::<_, Option<String>>(5).as_deref());
    let version: Option<String> = match b.get("model_version") {
        Some(v) => v.as_str().filter(|s| !s.is_empty() && *s != crate::providers::catalog::LATEST).map(str::to_string),
        None => before.get("model_version").and_then(Value::as_str).map(str::to_string),
    };
    let view = e.accounts.view();
    let seat_login = login.as_deref().and_then(|id| view.get(id)).filter(|a| a.provider == crate::providers::catalog::MUSE);
    if let Some(value) = b.get("fast_mode") {
        let enabled = crate::providers::fast_mode::validate_next_turn(&e.providers.state.load(), &tier, version.as_deref(),
            row.get::<_,Option<String>>(7).as_deref(), value)?;
        obj.insert("fast_mode".into(), json!(enabled));
    }
    if let Some(v) = b.get("effort") {
        let level = v.as_str().unwrap_or("").to_string();
        // the agent's own harness and model name its levels (user 2026-10-12)
        crate::providers::check_effort_on(e, &tier, version.as_deref(), seat_login, &level)?;
        if level.is_empty() {
            obj.remove("effort");
        } else {
            obj.insert("effort".into(), json!(level));
        }
    }
    if let Some(v) = b.get("model_version") {
        if e.catalog.antigravity_claude(&tier) && v.as_str().is_some_and(|s| !s.is_empty() && s != crate::providers::catalog::LATEST) {
            crate::refuse!(BadRequest, "Antigravity Claude tiers are fixed at 5.5 and have no version choice");
        }
        // a Muse pin must be a model the seat's own login offers
        if e.catalog.is_muse(&tier) && version.is_some() {
            match crate::providers::muse_offer(e, seat_login, &e.catalog.model_for(&tier, version.as_deref())) {
                crate::providers::MuseOffer::Offered(_) => {}
                crate::providers::MuseOffer::NotOffered(why) => crate::refuse!(Conflict, "{why}, so it cannot be pinned"),
                crate::providers::MuseOffer::Unknown(why) => crate::refuse!(Conflict, "{why}: the version is not pinned on a login whose catalog is unknown; try again in a moment"),
            }
        }
        // "latest" (or empty) follows the tier's newest version and is stored as nothing (USER 2026-11-18)
        match v.as_str().filter(|s| !s.is_empty() && *s != crate::providers::catalog::LATEST) {
            Some(s) => obj.insert("model_version".into(), json!(s)),
            None => obj.remove("model_version"),
        };
    }
    if b.get("clear_account_fallback").and_then(Value::as_bool).unwrap_or(false) {
        obj.remove("account_fallback");
    } else if let Some(v) = b.get("account_fallback").and_then(Value::as_bool) {
        obj.insert("account_fallback".into(), json!(v));
    }
    if let Some(v) = b.get("auto_cheap_compact").filter(|v| v.is_object()) {
        if v.as_object().map(|o| o.is_empty()).unwrap_or(true) {
            obj.remove("auto_cheap_compact");
        } else {
            // 3.x FR-24b: only enabled and occ (kept within 5–95%); a write
            // naming neither leaves the override as it is
            match crate::settings::cheap_compact(v, &Value::Null, false) {
                Ok(Some(keep)) => {
                    obj.insert("auto_cheap_compact".into(), keep);
                }
                Ok(None) => {}
                Err(why) => crate::refuse!(Unprocessable, "{why}"),
            }
        }
    }
    // the agent's preference over the user's Windows sessions (the user,
    // 2026-10-16 12:08Z-12:13Z): kept only when it is not the default
    if let Some(v) = b.get("session") {
        match crate::runtime::session_host::parse_pref(v) {
            Ok(p) => match crate::runtime::session_host::pref_value(&p) {
                Value::Null => {
                    obj.remove("session");
                }
                stored => {
                    obj.insert("session".into(), stored);
                }
            },
            Err(why) => crate::refuse!(Unprocessable, "{why}"),
        }
    }
    // A model_version pin saved without an explicit effort clamps an
    // unsupported stored explicit effort to the closest supported level.
    let effort_adjusted = if !effort_saved && b.get("model_version").is_some() {
        let clamp_login = login.as_deref().and_then(|id| view.get(id));
        crate::providers::clamp_explicit_effort_on(e, &tier, version.as_deref(), clamp_login, &mut sc)
    } else {
        None
    };
    // A batch passes exactly the approved folders, including reapproval of a
    // retained clamped grant. A desktop whole-list save contributes only its
    // actual additions/upgrades, never unrelated latent configured scope.
    let granted_dirs = approved_dirs.map(<[Value]>::to_vec)
        .unwrap_or_else(|| if b.get("add_dirs").is_some_and(Value::is_array) {
            scope::folder_additions(&scope::normalize(&before)["add_dirs"], &sc["add_dirs"])
        } else { Vec::new() });
    let settings = crate::feed::groups::effective_settings(&stored, &e.settings.defaults());
    let raised = scope::raise(&json!({ "add_dirs": settings["dirs"] }), &json!({ "add_dirs": granted_dirs }));
    let org_folders_changed = !granted_dirs.is_empty() && raised["add_dirs"] != settings["dirs"];
    if org_folders_changed {
        let mut next = stored;
        next["dirs"] = raised["add_dirs"].clone();
        tx.execute("UPDATE ot.orgs SET settings=$2, row_version=row_version+1 WHERE id=$1", &[&org.id, &next]).await?;
    }
    // 3.x compared the levels the agent resolves to, not the stored values:
    // a cleared level falls back to the org default
    let effort_change = if effort_saved {
        let stored: Value = tx.query_one("SELECT settings FROM ot.orgs WHERE id = $1", &[&org.id]).await?.get(0);
        let settings = crate::feed::groups::effective_settings(&stored, &e.settings.defaults());
        let level = |s: &Value| crate::providers::catalog::effective_effort(s, &settings);
        Some((level(&before), level(&sc)))
    } else {
        effort_adjusted.clone()
    };
    let charter = b.get("charter").and_then(Value::as_str).map(str::to_string);
    let team_charter = b.get("team_charter").and_then(Value::as_str).map(str::to_string);
    tx.execute(
        "UPDATE ot.agents SET scope = $2, charter = coalesce($3, charter), team_charter = coalesce($4, team_charter),
                row_version = row_version + 1 WHERE id = $1",
        &[&a.id, &sc, &charter, &team_charter],
    )
    .await?;
    // a grant the chain above does not hold is raised on the way up (the
    // user grants it; every ancestor gets at least as much)
    let (cascaded, raised) = cascade_up(&tx, a.parent_id, &sc).await?;
    // What this save really changed. `change` is what was sent, and an older window sends its whole form, the
    // unchanged instructions included: whose a field's value is, is read from `changed` (`domain/expect.rs`).
    let was = scope::normalize(&before);
    let mut really_changed: Vec<&str> = SCOPE_FIELDS.iter().copied().filter(|key| was.get(*key) != sc.get(*key)).collect();
    if crate::domain::peer_mail::enabled(&was) != crate::domain::peer_mail::enabled(&sc) {
        really_changed.push("peer_mail");
    }
    if charter.as_deref().is_some_and(|text| text != old_charter.as_deref().unwrap_or("")) {
        really_changed.push("charter");
    }
    if team_charter.as_deref().is_some_and(|text| text != old_team.as_deref().unwrap_or("")) {
        really_changed.push("team_charter");
    }
    tx.execute(
        "INSERT INTO ot.events (org_id, op, actor, subject_agent_id, detail, via) VALUES ($1, 'scope', '@user', $2, $3, $4)",
        &[&org.id, &a.id, &json!({ "node": a.name, "change": b, "changed": really_changed, "cascaded": cascaded }), &crate::caller::via()],
    )
    .await?;
    // what this save changed, from the stored before and after: the dialog
    // sends its whole form, the unchanged instructions included (USER
    // 2026-10-30 mc5d2672d3cc9, @coordinator-opus macb41248ab05)
    let mut notice = settings_notice::parts(
        Side { scope: &before, charter: old_charter.as_deref(), team_charter: old_team.as_deref() },
        Side { scope: &sc, charter: charter.as_deref().or(old_charter.as_deref()), team_charter: team_charter.as_deref().or(old_team.as_deref()) });
    if let Some((was, now)) = &effort_change {
        settings_notice::add_value(&mut notice, "effort", Some(was.as_str()), Some(now.as_str()));
    }
    let team_diff = notice.get("team_charter").cloned();
    let mut notice_ids=crate::domain::lifecycle::record(&tx,org.id,"retool","@user",Some(a.id),&json!({"notice":notice})).await?;
    // each ancestor raised to cover the grant, and each agent below whose
    // effective scope or standing charter this save changed, is told too
    for (id, parts) in raised {
        notice_ids.extend(crate::domain::lifecycle::record(&tx,org.id,"retool","@user",Some(id),&json!({"notice":parts,"cascade_for":a.name})).await?);
    }
    let stored_after: Value = tx.query_one("SELECT settings FROM ot.orgs WHERE id = $1", &[&org.id]).await?.get(0);
    let ceiling_after = ceiling_of(&tx, a.parent_id, &crate::feed::groups::effective_settings(&stored_after, &e.settings.defaults())).await?;
    let below_after = effective_below(&tx, a.id, &sc, &ceiling_after).await?;
    notice_ids.extend(settings_notice::notify_below(&tx, org.id, "@user", a.id, &a.name, &below_before, &below_after, team_diff.as_ref()).await?);
    // Org expansion can unmask retained scope on other branches. Otherwise
    // refresh from the highest raised ancestor, not just the edited child.
    let subtree: Vec<i64> = if org_folders_changed {
        tx.query("SELECT id FROM ot.agents WHERE org_id=$1 AND state='live' ORDER BY id", &[&org.id]).await?
    } else {
        tx.query(
            "WITH RECURSIVE down(id, depth) AS (SELECT id, 0 FROM ot.agents WHERE org_id=$1 AND name=$2 UNION ALL
               SELECT c.id, d.depth + 1 FROM ot.agents c JOIN down d ON c.parent_id = d.id WHERE d.depth < 1024 AND c.state = 'live')
             SELECT id FROM down",
            &[&org.id, &cascaded.last().map(String::as_str).unwrap_or(nid)],
        )
        .await?
    }.iter()
        .map(|r| r.get(0))
        .collect();
    let mut fields: Vec<String> = b.as_object().map(|o|o.keys().filter(|k|["charter","team_charter","tools","add_dirs","effort","account","account_fallback","org_visibility","permission_mode","tier","session","peer_mail","fast_mode"].contains(&k.as_str())).cloned().collect()).unwrap_or_default();
    if effort_adjusted.is_some() && !fields.iter().any(|k| k == "effort") {
        fields.push("effort".into());
    }
    let mut out = json!({ "ok": true, "cascaded": cascaded });
    if let Some((from_e, to_e)) = &effort_adjusted {
        out["effort_adjusted"] = json!({ "from": from_e, "to": to_e });
    }
    Ok(ScopeEffects {
        agent_id: a.id, subtree, effort_change, notice_ids,
        fields,
        structural: b.as_object().map(|o| o.keys().any(|k| k != "effort" && k != "fast_mode")).unwrap_or(false),
        org_folders_changed,
        out,
    })
}

/// Publish only after the transaction owning the scope change commits.
#[logged]
pub(crate) async fn apply_scope_effects(e: &Arc<Engine>, org: &Arc<OrgHandle>, fx: ScopeEffects) -> Value {
    let ScopeEffects { agent_id, subtree, effort_change, structural, org_folders_changed, mut out, notice_ids, fields } = fx;
    crate::runtime::watchdogs::events::emit(e,crate::runtime::watchdogs::events::event("agent.settings.changed",crate::runtime::watchdogs::events::Scope::Agent(org.id,agent_id),json!({"agent_id":agent_id,"fields":fields})));
    let mut ch: Vec<Change> = subtree.iter().map(|id| Change::Agent(*id)).collect();
    ch.extend(notice_ids.iter().copied().map(Change::Mailbox));
    ch.push(Change::Events);
    ch.push(Change::History(agent_id));
    if org_folders_changed { ch.push(Change::Org); }
    changes::notify(&e, &org, ch);
    crate::runtime::notify_running_many(&e, notice_ids);
    if structural {
        for id in &subtree {
            if let Some(h) = e.agents.get(*id) {
                h.send(AgentMsg::Reconfigured);
            }
        }
    }
    if let Some((previous, level)) = effort_change {
        out["effort_delivery"] = runtime::deliver_effort(e, agent_id, &previous, &level).await;
    }
    out
}

/// Raise each ancestor's configured scope to cover `child` (tools, MCP
/// servers, folders, permission mode, visibility). Returns who changed, and
/// each one's notice parts.
#[logged]
async fn cascade_up(tx: &tokio_postgres::Transaction<'_>, mut parent: Option<i64>, child: &Value)
    -> anyhow::Result<(Vec<String>, Vec<(i64, Map<String, Value>)>)> {
    let mut changed = Vec::new();
    let mut notices = Vec::new();
    let mut depth = 0;
    while let Some(pid) = parent {
        depth += 1;
        if depth > 1024 {
            break;
        }
        let r = tx.query_one("SELECT name, scope, parent_id, kind FROM ot.agents WHERE id = $1 FOR UPDATE", &[&pid]).await?;
        parent = r.get(2);
        // Project settings are not a scope cap and must never be rewritten
        // by a grant to an agent somewhere below them.
        if r.get::<_, String>(3) == crate::domain::projects::KIND { continue; }
        let name: String = r.get(0);
        let cur = scope::normalize(&r.get::<_, Value>(1));
        let mut next = cur.clone();
        let o = next.as_object_mut().unwrap();
        // tools
        let mut tools = o.get("tools").cloned().unwrap_or_else(scope::default_tools);
        for k in ["bash", "web", "edit", "subagents"] {
            if child["tools"][k].as_bool().unwrap_or(true) && !tools[k].as_bool().unwrap_or(true) {
                tools[k] = json!(true);
            }
        }
        if child["tools"]["orgtree_disabled"] == true { tools["orgtree_disabled"] = json!(true); }
        for group in crate::domain::tool_groups::GROUPS {
            if crate::domain::tool_groups::enabled(&child["tools"], group) {
                tools["orgtree"][*group] = json!(true);
            }
        }
        let mut mcp: Vec<String> = tools["mcp"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default();
        if !mcp.iter().any(|m| m == "*") {
            for m in child["tools"]["mcp"].as_array().cloned().unwrap_or_default() {
                if let Some(s) = m.as_str() {
                    if !mcp.iter().any(|x| x == s) {
                        mcp.push(s.to_string());
                    }
                }
            }
        }
        mcp.sort();
        tools["mcp"] = json!(mcp);
        o.insert("tools".into(), tools);
        // folders: the child's must lie within the parent's
        let mut dirs = o.get("add_dirs").and_then(Value::as_array).cloned().unwrap_or_default();
        for d in child["add_dirs"].as_array().cloned().unwrap_or_default() {
            let Some(p) = d["path"].as_str() else { continue };
            let covered = dirs.iter().any(|x| {
                x["path"].as_str().map(|xp| scope::path_within(p, xp)).unwrap_or(false)
                    && (d["mode"] == "ro" || x["mode"] != "ro")
            });
            if !covered {
                dirs.retain(|x| !(x["path"].as_str().map(|xp| scope::path_within(xp, p)).unwrap_or(false)));
                dirs.push(json!({ "path": p, "mode": d["mode"].as_str().unwrap_or("rw") }));
            }
        }
        o.insert("add_dirs".into(), Value::Array(dirs));
        let cpm = child["permission_mode"].as_str().unwrap_or("acceptEdits");
        if scope::pm_rank(cpm) > scope::pm_rank(o["permission_mode"].as_str().unwrap_or("acceptEdits")) {
            o.insert("permission_mode".into(), json!(cpm));
        }
        let cv = child["org_visibility"].as_str().unwrap_or("subtree");
        if scope::vis_rank(cv) > scope::vis_rank(o["org_visibility"].as_str().unwrap_or("subtree")) {
            o.insert("org_visibility".into(), json!(cv));
        }
        if next != cur {
            tx.execute("UPDATE ot.agents SET scope = $2, row_version = row_version + 1 WHERE id = $1", &[&pid, &next]).await?;
            changed.push(name);
            notices.push((pid, settings_notice::parts(scope_only(&cur), scope_only(&next))));
        }
    }
    Ok((changed, notices))
}

// ------------------------------------------------------------ files

#[derive(Deserialize, Debug)]
pub struct UploadQuery {
    name: String,
}

#[logged]
pub async fn upload(
    State(e): State<Arc<Engine>>,
    Path((slug, nid)): Path<(String, String)>,
    Query(q): Query<UploadQuery>,
    body: Bytes,
) -> ApiResult<Json<Value>> {
    let org = org(&e, &slug)?;
    let a = agent(&e, &org, &nid).await?;
    let clean: String = q
        .name
        .chars()
        .map(|c| if c.is_alphanumeric() || ".-_ ()".contains(c) { c } else { '_' })
        .collect::<String>()
        .trim()
        .to_string();
    let clean = if clean.is_empty() { "file".to_string() } else { clean };
    let id = uid("u");
    let dir = e.cfg.path("uploads").join(&org.slug).join(&a.name);
    tokio::fs::create_dir_all(&dir).await.map_err(|err| ApiError::internal(err.to_string()))?;
    let path = dir.join(format!("{id}-{clean}"));
    tokio::fs::write(&path, &body).await.map_err(|err| ApiError::internal(err.to_string()))?;
    let p = path.to_string_lossy().to_string();
    let client = e.db.get().await?;
    client
        .execute(
            "INSERT INTO ot.uploads (id, org_id, agent_id, name, path, bytes) VALUES ($1, $2, $3, $4, $5, $6)",
            &[&id, &org.id, &a.id, &clean, &p, &(body.len() as i64)],
        )
        .await?;
    Ok(Json(json!({ "path": p, "bytes": body.len() })))
}

#[derive(Deserialize, Debug)]
pub struct FileQuery {
    path: String,
    media: Option<bool>,
}

/// The file a desk link names, canonical. A relative link sits in the agent's
/// scratch. A link stored before a Data location move (transcript rows keep
/// their paths) names the old root: only when that path is gone, the same
/// relative path under the current root is tried (`data_relocate::moved_path`).
/// The caller authorizes the returned path; nothing is rewritten.
#[nolog]
fn resolve_link_path(data_root: &FsPath, scratch: &FsPath, raw: &str) -> Option<PathBuf> {
    let given = PathBuf::from(raw);
    let path = if given.is_absolute() { given } else { scratch.join(raw) };
    if let Ok(canon) = std::fs::canonicalize(&path) {
        return Some(crate::config::strip_verbatim(&canon));
    }
    if !PathBuf::from(raw).is_absolute() {
        return None;
    }
    let moved = crate::data_relocate::moved_path(data_root, raw)?;
    std::fs::canonicalize(moved).ok().map(|canon| crate::config::strip_verbatim(&canon))
}

/// Inside one of the folders the desk may link to.
#[nolog]
fn path_in_roots(canon: &FsPath, roots: &[PathBuf]) -> bool {
    roots.iter().any(|root| scope::path_within(&canon.to_string_lossy(), &root.to_string_lossy()))
}

/// A file the desk links to: inside the org's scratch folders, the uploads,
/// the org's own folders, or a file this org's mail or deliveries name.
#[nolog]
pub async fn file(
    State(e): State<Arc<Engine>>,
    Path((slug, nid)): Path<(String, String)>,
    Query(q): Query<FileQuery>,
    headers: axum::http::HeaderMap,
) -> ApiResult<Response> {
    let org = org(&e, &slug)?;
    let a = agent(&e, &org, &nid).await?;
    let client = e.db.get().await?;
    let scratch: Option<String> = client.query_one("SELECT scratch_dir FROM ot.agents WHERE id = $1", &[&a.id]).await?.get(0);
    let scratch = scratch.map(PathBuf::from).unwrap_or_else(|| e.cfg.scratch_root(&org.slug).join(&a.name));
    let Some(canon) = resolve_link_path(&e.cfg.data_root, &scratch, &q.path) else {
        return Err(ApiError::not_found("that file does not exist"));
    };
    let settings: Value = client.query_one("SELECT settings FROM ot.orgs WHERE id = $1", &[&org.id]).await?.get(0);
    // Inbox uploads and downloaded parts share uploads/<owner>/@org-inbox.
    // Authorize against that owner, not the unrelated org in the URL. Resolve
    // the root as well as the file so spelling/relative aliases cannot bypass it.
    let mut received = None;
    if let Ok(root) = std::fs::canonicalize(e.cfg.path("uploads")) {
        let root = crate::config::strip_verbatim(&root);
        received = super::received_file::part_of(&root, &canon);
        if scope::path_within(&canon.to_string_lossy(), &root.to_string_lossy()) {
            let mut relative = canon.components().skip(root.components().count());
            let owner = relative.next().map(|c| c.as_os_str().to_string_lossy().to_string());
            let inbox = relative.next().is_some_and(|c| c.as_os_str().to_string_lossy().eq_ignore_ascii_case("@org-inbox"));
            if let Some(owner) = owner.filter(|_| inbox) {
                let row = client.query_opt("SELECT settings FROM ot.orgs WHERE slug=$1", &[&owner]).await?;
                // An orphaned inbox directory is not an ordinary upload either.
                if !row.is_some_and(|r| crate::domain::orginbox::enabled(&r.get::<_, Value>(0))) {
                    return Err(ApiError::forbidden("the organization's inbox is disabled"));
                }
            }
        }
    }
    let mut roots: Vec<PathBuf> = vec![e.cfg.scratch_root(&org.slug), e.cfg.path("uploads"), e.cfg.workspace_dir(&org.slug), scratch];
    for d in settings["dirs"].as_array().cloned().unwrap_or_default() {
        if let Some(p) = d["path"].as_str() {
            roots.push(PathBuf::from(p));
        }
    }
    let mut allowed = path_in_roots(&canon, &roots);
    if !allowed {
        let p = q.path.clone();
        let named = client
            .query_one(
                "SELECT EXISTS (SELECT 1 FROM ot.mail WHERE org_id = $1 AND attachments @> jsonb_build_array(jsonb_build_object('path', $2::text)))
                     OR EXISTS (SELECT 1 FROM ot.deliveries WHERE org_id = $1 AND path = $2)",
                &[&org.id, &p],
            )
            .await?;
        allowed = named.get(0);
    }
    if !allowed {
        return Err(ApiError::forbidden("that file is outside this organization's folders"));
    }
    // a file received through a mail hub is `<n>.part` on disk: the name it was sent under says what it is
    let name = match &received {
        Some(part) => super::received_file::recorded_name(&**client, org.id, part, &[q.path.clone(), canon.to_string_lossy().into_owned()]).await?,
        None => None,
    };
    drop(client);
    if q.media.unwrap_or(false) {
        let mut ranges = headers.get_all(header::RANGE).iter();
        let range = ranges.next().map(|r| r.to_str().unwrap_or(""));
        let range = if ranges.next().is_some() { Some("") } else { range };
        return super::media_file::serve(&canon, name.as_deref().map_or(canon.as_path(), FsPath::new), range).await.map_err(|status| {
            ApiError::new(status, if status == axum::http::StatusCode::PAYLOAD_TOO_LARGE {
                "Playback is limited to 256 MiB; download the file instead"
            } else { "Media preview unavailable; download the file instead" })
        });
    }
    let mut response = stream_download(&canon).await?;
    if let Some(name) = name {
        super::received_file::describe(response.headers_mut(), &name);
    }
    Ok(response)
}

/// The file as a STREAMED body: a delivery can be tens of GB, so it is never read
/// whole into memory. Length comes from the opened handle, and the body is bounded
/// to it even if a writer grows the file afterwards.
#[nolog]
async fn stream_download(canon: &FsPath) -> ApiResult<Response> {
    use tokio::io::AsyncReadExt;
    let file = tokio::fs::File::open(canon).await.map_err(|_| ApiError::not_found("that file could not be read"))?;
    let meta = file.metadata().await.map_err(|_| ApiError::not_found("that file could not be read"))?;
    if !meta.is_file() { return Err(ApiError::not_found("that file could not be read")); }
    let len = meta.len();
    let mime = mime_guess::from_path(canon).first_or_octet_stream();
    let name = canon.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let body = axum::body::Body::from_stream(tokio_util::io::ReaderStream::with_capacity(file.take(len), 64 * 1024));
    Ok((
        [
            (header::CONTENT_TYPE, mime.to_string()),
            (header::CONTENT_LENGTH, len.to_string()),
            (header::CONTENT_DISPOSITION, format!("inline; filename=\"{}\"", name.replace('"', ""))),
            (header::CACHE_CONTROL, "no-cache".to_string()),
        ],
        body,
    )
        .into_response())
}

#[derive(Clone, Copy, Deserialize, Debug, Default)]
#[serde(rename_all = "snake_case")]
pub enum ScratchFolderScope {
    #[default]
    Agent,
    Team,
    Shared,
}

#[derive(Deserialize, Debug, Default)]
pub struct ScratchFolderQuery {
    #[serde(default)]
    scope: ScratchFolderScope,
}

/// Personal scratch retains its stored/imported path and no-create behavior.
/// Team/shared targets use engine-owned paths and initialize missing notes
/// on demand. `_shared` is a reserved org-only identity, never an agent name.
#[logged]
pub async fn scratch_folder(
    State(e): State<Arc<Engine>>,
    Path((slug, nid)): Path<(String, String)>,
    Query(q): Query<ScratchFolderQuery>,
) -> ApiResult<Json<Value>> {
    let dir = scratch_root(&e, &slug, &nid, q.scope).await?;
    let path = dir.to_string_lossy();
    Ok(Json(match q.scope {
        ScratchFolderScope::Shared => json!({ "path": path, "scope": "shared" }),
        ScratchFolderScope::Team => json!({ "path": path, "scope": "team" }),
        ScratchFolderScope::Agent => json!({ "path": path }),
    }))
}

/// The folder a scratch-folder request is about: the one `scratch_folder` names, and the
/// one the Files panel's routes list (`http::scratch_files`).
#[logged]
pub(super) async fn scratch_root(e: &Arc<Engine>, slug: &str, nid: &str, scope: ScratchFolderScope) -> ApiResult<PathBuf> {
    let org = org(e, slug)?;
    if matches!(scope, ScratchFolderScope::Shared) {
        if nid != crate::config::ORG_NOTES_DIR {
            return Err(ApiError::unprocessable("shared scratch does not take an agent identity"));
        }
        return managed_scratch_directory(&e.cfg.data_root, &e.cfg.scratch_root(&org.slug), &e.cfg.org_notes_dir(&org.slug));
    }
    let a = agent(e, &org, nid).await?;
    if matches!(scope, ScratchFolderScope::Team) {
        let target = crate::domain::teams::workspace(&e.cfg.teams_dir(&org.slug), a.id);
        return managed_scratch_directory(&e.cfg.data_root, &e.cfg.scratch_root(&org.slug), &target);
    }
    let client = e.db.get().await?;
    let dir: Option<String> = client.query_one("SELECT scratch_dir FROM ot.agents WHERE id = $1", &[&a.id]).await?.get(0);
    drop(client);
    Ok(dir.map(PathBuf::from).unwrap_or_else(|| e.cfg.scratch_root(&org.slug).join(&a.name)))
}

/// Use the same checked initialization as org startup and CLI launch.
#[logged]
fn managed_scratch_directory(data_root: &FsPath, org_root: &FsPath, target: &FsPath) -> ApiResult<PathBuf> {
    crate::shared_notes::ensure(data_root, org_root, target).map_err(|error| ApiError::unprocessable(error.to_string()))
}

#[cfg(test)]
mod scratch_folder_tests {
    use super::managed_scratch_directory;

    fn root() -> std::path::PathBuf {
        let root = std::env::temp_dir().join(crate::util::uid("managed-scratch"));
        std::fs::create_dir(&root).unwrap();
        root
    }

    #[test]
    fn managed_scratch_creates_missing_org_team_and_shared_idempotently() {
        let root = root();
        let org = root.join("scratch/org");
        for target in [org.join("_teams/17"), org.join("_shared")] {
            let got = managed_scratch_directory(&root, &org, &target).unwrap();
            assert!(got.is_dir());
            assert_eq!(got, managed_scratch_directory(&root, &org, &target).unwrap());
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn shared_notes_bootstrap_creates_header_only_notes_for_both_folder_kinds() {
        let root = root();
        let org = root.join("scratch/org");
        for (target, expected) in [
            (org.join("_shared"), "# Shared standing notes for this organization\n"),
            (org.join("_teams/17"), "# Shared standing notes for this team\n"),
        ] {
            let dir = managed_scratch_directory(&root, &org, &target).unwrap();
            let notes = std::fs::read(dir.join("AGENTS.md")).expect("shared notes must exist before native view_file");
            assert_eq!(notes, expected.as_bytes());
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn shared_notes_bootstrap_never_overwrites_existing_notes_including_empty_files() {
        let root = root();
        let org = root.join("scratch/org");
        for target in [org.join("_shared"), org.join("_teams/17")] {
            std::fs::create_dir_all(&target).unwrap();
            for original in [b"".as_slice(), b"# Keep my notes\r\n\nopaque:\xff\0".as_slice()] {
                std::fs::write(target.join("AGENTS.md"), original).unwrap();
                managed_scratch_directory(&root, &org, &target).unwrap();
                managed_scratch_directory(&root, &org, &target).unwrap();
                assert_eq!(std::fs::read(target.join("AGENTS.md")).unwrap(), original);
            }
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn shared_notes_bootstrap_backfills_existing_folders_idempotently() {
        let root = root();
        let org = root.join("scratch/org");
        for target in [org.join("_shared"), org.join("_teams/17")] {
            std::fs::create_dir_all(&target).unwrap();
            std::fs::write(target.join("other.txt"), "untouched").unwrap();
            managed_scratch_directory(&root, &org, &target).unwrap();
            let first = std::fs::read(target.join("AGENTS.md")).expect("backfill missing notes");
            managed_scratch_directory(&root, &org, &target).unwrap();
            assert_eq!(std::fs::read(target.join("AGENTS.md")).unwrap(), first);
            assert_eq!(std::fs::read_to_string(target.join("other.txt")).unwrap(), "untouched");
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn shared_notes_bootstrap_files_support_ordinary_read_and_edit() {
        let root = root();
        let org = root.join("scratch/org");
        for target in [org.join("_shared"), org.join("_teams/17")] {
            let file = managed_scratch_directory(&root, &org, &target).unwrap().join("AGENTS.md");
            // Native view_file/write_to_file use ordinary file paths. This tests
            // filesystem access, not real-model tool choice or an installed CLI.
            assert!(std::fs::metadata(&file).unwrap().is_file());
            let mut text = std::fs::read_to_string(&file).unwrap();
            text.push_str("\nA team decision.\n");
            std::fs::write(&file, &text).unwrap();
            managed_scratch_directory(&root, &org, &target).unwrap();
            assert_eq!(std::fs::read_to_string(file).unwrap(), text);
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn managed_scratch_rejects_nonmanaged_targets_before_creation() {
        let root = root();
        let org = root.join("scratch/org");
        for local in ["agent", "_teams", "_teams/name", "_teams/0", "_teams/17/child", "_shared/child"] {
            assert!(managed_scratch_directory(&root, &org, &org.join(local)).is_err(), "{local}");
        }
        assert!(!root.join("scratch").exists());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn managed_scratch_refuses_escape_and_file_ancestors_before_creation() {
        let root = root();
        let org = root.join("scratch/org");
        assert!(managed_scratch_directory(&root, &org, &root.join("outside/new")).is_err());
        assert!(managed_scratch_directory(&root, &org, &org.join("../outside/new")).is_err());
        assert!(!root.join("scratch").exists());
        std::fs::write(root.join("scratch"), "file").unwrap();
        assert!(managed_scratch_directory(&root, &org, &org.join("_shared")).is_err());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn managed_scratch_refuses_linked_org_before_writing_its_target() {
        let root = root();
        let org = root.join("scratch/org");
        let outside = root.join("outside");
        std::fs::create_dir(root.join("scratch")).unwrap();
        std::fs::create_dir(&outside).unwrap();
        std::os::unix::fs::symlink(&outside, &org).unwrap();
        assert!(managed_scratch_directory(&root, &org, &org.join("_teams/17")).is_err());
        assert!(std::fs::read_dir(outside).unwrap().next().is_none());
        std::fs::remove_dir_all(root).unwrap();
    }
}

/// `GET /nodes/{nid}/inbox`: the agent's mailbox (pending, delivered, sent).
// Mail bodies are private, including retained history pages.
#[nolog]
pub async fn inbox(State(e): State<Arc<Engine>>, Path((slug, nid)): Path<(String, String)>, Query(q): Query<MailPageQuery>) -> ApiResult<Json<Value>> {
    let org = org(&e, &slug)?;
    let a = agent(&e, &org, &nid).await?;
    let client = e.db.get().await?;
    if let Some(ids) = q.ids.as_deref() {
        if q.before.is_some() { return Err(ApiError::bad_request("mail refresh ids cannot be combined with a cursor")); }
        return Ok(Json(crate::domain::mail_history::selected_page(&client,org.id,Some(a.id),q.folder.as_deref().unwrap_or("inbox"),ids).await?));
    }
    if let Some(folder) = q.folder.as_deref() {
        return Ok(Json(crate::domain::mail_history::agent_page(&client,org.id,a.id,folder,q.before).await?));
    }
    let rows = crate::feed::compute::agent_mailbox(&client, a.id).await?;
    drop(client);
    let mut out = Map::new();
    for k in ["pending", "delivered", "sent"] {
        out.insert(k.into(), json!([]));
    }
    for (_, v) in rows {
        let folder = v["folder"].as_str().unwrap_or("").to_string();
        if let Some(arr) = out.get_mut(&folder).and_then(Value::as_array_mut) {
            arr.push(v["mail"].clone());
        }
    }
    Ok(Json(Value::Object(out)))
}

#[derive(serde::Deserialize, Debug, Default)]
pub struct MailPageQuery { folder: Option<String>, before: Option<i64>, ids: Option<String> }

#[derive(serde::Deserialize, Debug, Default)]
pub struct ToolImgQuery {
    #[serde(default)]
    idx: i32,
}

/// Full tool input, fetched only when the user expands a transcript chip.
#[logged]
pub async fn toolinput(
    State(e): State<Arc<Engine>>,
    Path((slug, nid, seq, tool)): Path<(String, String, i64, String)>,
) -> ApiResult<Json<Value>> {
    let org = org(&e, &slug)?;
    let a = agent(&e, &org, &nid).await?;
    let client = e.db.get().await?;
    let row = client.query_opt(
        "SELECT body, tool_inputs -> $3::text, tool_native_inputs -> $3::text FROM ot.convo WHERE agent_id = $1 AND seq = $2",
        &[&a.id, &seq, &tool],
    ).await?;
    let Some(row) = row else { return Err(ApiError::not_found("The full input was not retained for this tool call.")); };
    if let Some(input) = row.get::<_, Option<Value>>(2) {
        return Ok(Json(json!({ "input": input })));
    }
    let Some(kept) = row.get::<_, Option<Value>>(1) else {
        return Err(ApiError::not_found("The full input was not retained for this tool call."));
    };
    let body: Value = row.get(0);
    drop(client);
    if let Some(source) = kept.get("codex").filter(|s| s.is_object()).cloned() {
        let original = tokio::task::spawn_blocking(move || crate::runtime::codex::original_tool_input(&source)).await.ok().flatten();
        if let Some(mut input) = original {
            crate::util::pg_json_mut(&mut input);
            let client = e.db.get().await?;
            client.execute("UPDATE ot.convo SET tool_native_inputs = tool_native_inputs || jsonb_build_object($3::text, $4::jsonb) WHERE agent_id = $1 AND seq = $2",
                &[&a.id, &seq, &tool, &input]).await?;
            return Ok(Json(json!({ "input": input })));
        }
        return Ok(Json(json!({ "input": kept["input"], "note": "Showing the provider's tool details; its original argument record is not available." })));
    }
    let chip_name = body["tools"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|c| c["id"].as_str() == Some(tool.as_str()))
        .and_then(|c| c["name"].as_str());
    let input = crate::runtime::convo::unwrap_stored_tool_input(chip_name, &kept["input"]);
    Ok(Json(json!({ "input": input })))
}

/// One indexed, authenticated call lookup. No native paths, session IDs, model
/// prompts or unrelated conversation rows can be supplied by the browser.
#[nolog]
pub async fn helpertranscript(
    State(e): State<Arc<Engine>>,
    Path((slug, nid, seq, tool)): Path<(String, String, i64, String)>,
) -> ApiResult<Json<Value>> {
    let org = org(&e, &slug)?;
    let a = agent(&e, &org, &nid).await?;
    Ok(Json(crate::runtime::live_helpers::transcript(&e,a.id,seq,&tool).await?))
}

#[nolog]
pub async fn helpers(State(e):State<Arc<Engine>>,Path((slug,nid)):Path<(String,String)>) -> ApiResult<Json<Value>> {
    let org=org(&e,&slug)?;let a=agent(&e,&org,&nid).await?;
    Ok(Json(crate::runtime::live_helpers::list(&e,a.id)))
}

/// One indexed call lookup; failed output is never serialized into feed bodies.
#[nolog]
pub async fn tooloutput(
    State(e): State<Arc<Engine>>,
    Path((slug, nid, seq, tool)): Path<(String, String, i64, String)>,
) -> ApiResult<Json<Value>> {
    let org = org(&e, &slug)?;
    let a = agent(&e, &org, &nid).await?;
    let client = e.db.get().await?;
    let row = client.query_opt(
        "SELECT tool_inputs -> $3::text -> 'failed_shell_output' FROM ot.convo WHERE agent_id = $1 AND seq = $2",
        &[&a.id, &seq, &tool],
    ).await?;
    let mut kept = row.and_then(|r| r.get::<_, Option<Value>>(0))
        .ok_or_else(|| ApiError::not_found("The full failed-shell output was not retained for this call."))?;
    if let Some(encoded) = kept["output_base64"].as_str() {
        use base64::Engine as _;
        let output = base64::engine::general_purpose::STANDARD.decode(encoded).ok().and_then(|bytes| String::from_utf8(bytes).ok())
            .ok_or_else(|| ApiError::not_found("The retained failed-shell output could not be decoded."))?;
        kept.as_object_mut().unwrap().remove("output_base64");
        kept["output"] = json!(output);
    }
    Ok(Json(kept))
}

/// `GET …/nodes/{nid}/toolimg/{tool_id}?idx=N`: an image a tool returned.
#[logged]
pub async fn toolimg(
    State(e): State<Arc<Engine>>,
    Path((slug, nid, tool)): Path<(String, String, String)>,
    Query(q): Query<ToolImgQuery>,
) -> ApiResult<axum::response::Response> {
    use axum::response::IntoResponse;
    let org = org(&e, &slug)?;
    let a = agent(&e, &org, &nid).await?;
    let client = e.db.get().await?;
    let Some(r) = client
        .query_opt("SELECT media, data FROM ot.tool_images WHERE agent_id = $1 AND tool_id = $2 AND idx = $3", &[&a.id, &tool, &q.idx])
        .await?
    else {
        return Err(ApiError::not_found("that image is not kept"));
    };
    let media: String = r.get(0);
    let data: Vec<u8> = r.get(1);
    Ok((
        [
            (axum::http::header::CONTENT_TYPE, media),
            (axum::http::header::CACHE_CONTROL, "private, max-age=31536000, immutable".to_string()),
        ],
        data,
    )
        .into_response())
}

#[cfg(test)]
mod moved_link_tests {
    use super::{path_in_roots, resolve_link_path};
    use std::path::PathBuf;

    /// A current data root with one receipt from an old root that no longer exists.
    fn moved_root() -> (PathBuf, String) {
        let now = std::env::temp_dir().join(crate::util::uid("moved-link"));
        std::fs::create_dir_all(now.join("diagnostics")).unwrap();
        let old = std::env::temp_dir().join(crate::util::uid("gone-root")).join("data").to_string_lossy().to_string();
        let receipt = serde_json::json!({ "fromRoot": old, "fromVariants": [old], "toRoot": now.to_string_lossy() });
        std::fs::write(now.join(crate::data_relocate::RECEIPT_REL_PATH), format!("{receipt}\n")).unwrap();
        (now, old)
    }

    fn file(at: PathBuf) -> PathBuf {
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(&at, b"png").unwrap();
        crate::config::strip_verbatim(&std::fs::canonicalize(&at).unwrap())
    }

    #[test]
    fn a_link_under_the_old_root_finds_the_moved_file_and_is_authorized_there() {
        let (now, old) = moved_root();
        let moved = file(now.join("uploads").join("orgtree").join("a").join("u1-shot.png"));
        let scratch = now.join("scratch").join("orgtree").join("a");
        let got = resolve_link_path(&now, &scratch, &format!(r"{old}\uploads\orgtree\a\u1-shot.png"));
        assert_eq!(got.as_deref(), Some(moved.as_path()), "mapped hit");
        assert!(path_in_roots(got.as_deref().unwrap(), &[now.join("uploads")]), "uploads authorizes it");
        std::fs::remove_dir_all(now).unwrap();
    }

    #[test]
    fn a_mapped_path_outside_the_desk_folders_is_still_refused() {
        let (now, old) = moved_root();
        let secret = file(now.join("pg").join("cluster").join("secret.png"));
        let scratch = now.join("scratch").join("orgtree").join("a");
        let got = resolve_link_path(&now, &scratch, &format!(r"{old}\pg\cluster\secret.png"));
        assert_eq!(got.as_deref(), Some(secret.as_path()));
        let roots = [now.join("scratch").join("orgtree"), now.join("uploads"), now.join("workspaces").join("orgtree"), scratch];
        assert!(!path_in_roots(got.as_deref().unwrap(), &roots), "the mapped path gets the same root check");
        std::fs::remove_dir_all(now).unwrap();
    }

    #[test]
    fn traversal_and_other_paths_are_not_mapped() {
        let (now, old) = moved_root();
        file(now.join("pg").join("secret.png"));
        let scratch = now.join("scratch").join("orgtree").join("a");
        assert_eq!(resolve_link_path(&now, &scratch, &format!(r"{old}\uploads\..\pg\secret.png")), None, "traversal (..)");
        let elsewhere = std::env::temp_dir().join(crate::util::uid("not-moved"));
        let kept = file(elsewhere.join("x.png"));
        assert_eq!(resolve_link_path(&now, &scratch, &kept.to_string_lossy()), Some(kept.clone()), "a non-old-root path is unchanged");
        assert_eq!(resolve_link_path(&now, &scratch, &elsewhere.join("missing.png").to_string_lossy()), None);
        let present = file(PathBuf::from(&old).join("uploads").join("still-here.png"));
        assert_eq!(resolve_link_path(&now, &scratch, &present.to_string_lossy()), Some(present.clone()), "an old path that exists is used as it is");
        std::fs::remove_dir_all(now).unwrap();
        std::fs::remove_dir_all(elsewhere).unwrap();
        std::fs::remove_dir_all(PathBuf::from(&old).parent().unwrap()).unwrap();
    }
}

#[cfg(test)]
mod stream_download_tests {
    use super::*;
    use http_body_util::BodyExt;

    fn temp_file(bytes: &[u8]) -> PathBuf {
        let p = std::env::temp_dir().join(uid("dl")).with_extension("bin");
        std::fs::write(&p, bytes).unwrap();
        p
    }

    /// A delivery is served as a stream: the body is not an in-memory buffer (a known exact
    /// size would mean it was read whole), yet carries the right bytes, length and headers.
    #[tokio::test]
    async fn a_download_is_streamed_not_read_whole() {
        let data: Vec<u8> = (0..200_000u32).map(|i| (i % 251) as u8).collect();
        let f = temp_file(&data);
        let r = stream_download(&f).await.unwrap();
        assert_eq!(r.headers()[header::CONTENT_LENGTH], data.len().to_string());
        assert_eq!(r.headers()[header::CACHE_CONTROL], "no-cache");
        assert!(r.headers()[header::CONTENT_DISPOSITION].to_str().unwrap().starts_with("inline; filename=\""));
        assert!(axum::body::HttpBody::size_hint(r.body()).exact().is_none(), "the body was buffered, not streamed");
        let got = r.into_body().collect().await.unwrap().to_bytes();
        assert_eq!(got.as_ref(), data.as_slice());
        let _ = std::fs::remove_file(&f);
    }

    #[tokio::test]
    async fn a_missing_file_or_a_folder_is_not_found() {
        let r = stream_download(&std::env::temp_dir().join(uid("nope"))).await;
        assert!(r.is_err());
        let d = std::env::temp_dir();
        assert!(stream_download(&d).await.is_err(), "a folder is not a download");
    }
}

#[cfg(test)]
mod forward_body_tests {
    use super::MessageBody;
    use serde_json::json;

    /// USER 2026-11-29 mb59e62f8fe56: the window names what it forwards by identity; the engine reads the rest.
    #[test]
    fn a_message_body_names_what_it_forwards_by_identity() {
        let b: MessageBody = serde_json::from_value(json!({ "text": "/compact", "forward": [{ "kind": "mail", "id": "m1" }], "forward_check": true })).unwrap();
        assert_eq!(b.forward, vec![json!({ "kind": "mail", "id": "m1" })]);
        assert!(b.forward_check);
        let plain: MessageBody = serde_json::from_value(json!({ "text": "hello" })).unwrap();
        assert!(plain.forward.is_empty() && !plain.forward_check, "an older window forwards nothing");
    }
}

#[cfg(test)]
mod dm_panel_mark_tests {
    use super::{desk_mark, dm_panel_mark};

    /// USER 2026-11-25 15:06:22Z m05cea69c12e9: mail the user wrote on the agent's desk is marked,
    /// replies included (the desk answer comes in turn text either way); a notice is not.
    #[test]
    fn desk_mail_is_marked_except_a_notice() {
        assert!(desk_mark(Some("desk"), false), "a message or reply written on the desk");
        assert!(!desk_mark(Some("desk"), true), "a notice expects no reply");
        assert!(!desk_mark(None, false), "an older window, or any other composer");
        assert!(!desk_mark(Some("dm"), false), "the chats panel has its own line");
        assert!(!desk_mark(Some("Desk"), false), "the value is exact");
    }

    #[test]
    fn only_a_new_message_typed_in_the_chats_is_marked() {
        assert!(dm_panel_mark(Some("dm"), false, false), "a new message from the DM panel");
        assert!(!dm_panel_mark(Some("dm"), true, false), "a notice expects no reply");
        assert!(!dm_panel_mark(Some("dm"), false, true), "a reply is not marked");
        assert!(!dm_panel_mark(None, false, false), "an older window, or any other composer");
        assert!(!dm_panel_mark(Some("desk"), false, false), "the desk is not the DM panel");
        assert!(!dm_panel_mark(Some("phone"), false, false), "an unknown surface is ordinary mail");
        assert!(!dm_panel_mark(Some("DM"), false, false), "the value is exact");
    }
}

#[cfg(test)]
#[path = "retract_tests.rs"]
mod retract_tests;
