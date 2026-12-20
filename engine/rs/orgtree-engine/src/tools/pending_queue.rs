//! The addressed agent copy is the unit of descendant queue access. Never
//! claim a hub read, acknowledge a project job or change a sibling copy.
use anyhow::Result;
use serde_json::{json, Value};
use tokio_postgres::Transaction;

use super::{mailtools::mail_chunk, need_str, Done};
use crate::{
    changes::{self, Change},
    domain::{mail::shown_kind, projects, tool_groups, UserError},
    engine::Engine,
    runtime::Caller,
    util::{gist, iso},
};

const DENIED: &str = "node must be a descendant agent in your organization";

/// Lock root first and check every edge *after* acquiring the locks. The
/// recursive snapshot can have gone stale while waiting for a move.
#[logged]
async fn descendant(tx: &Transaction<'_>, caller: &Caller, name: &str) -> Result<i64> {
    let Some(row) = tx
        .query_opt(
            "SELECT a.id FROM ot.agents a JOIN ot.orgs o ON a.org_id=o.id
         WHERE o.id=$1 AND o.slug=$2 AND a.name=$3 AND a.state<>'deleted' AND a.kind='agent'",
            &[&caller.org_id, &caller.org_slug, &name],
        )
        .await?
    else {
        crate::refuse!(Forbidden, "{DENIED}")
    };
    let target: i64 = row.get(0);
    let path = projects::locked_ancestor_rows(
        tx,
        target,
        "a.id, a.parent_id, a.org_id, a.name, a.kind, a.state",
    )
    .await?;
    let mut previous = None;
    let mut found = false;
    for a in path {
        let id: i64 = a.get(0);
        if a.get::<_, Option<i64>>(1) != previous || a.get::<_, i64>(2) != caller.org_id {
            crate::refuse!(Forbidden, "{DENIED}");
        }
        if id == caller.agent_id {
            found = id != target
                && a.get::<_, &str>(3) == caller.name
                && a.get::<_, &str>(4) == "agent"
                && a.get::<_, &str>(5) == "live";
        }
        if id == target
            && (a.get::<_, &str>(3) != name
                || a.get::<_, &str>(4) != "agent"
                || a.get::<_, &str>(5) == "deleted")
        {
            crate::refuse!(Forbidden, "{DENIED}");
        }
        previous = Some(id);
    }
    if !found
        || previous != Some(target)
        || !tool_groups::allows(&super::caller_tools_in(tx, caller).await?, "orgtree_inbox")
    {
        crate::refuse!(Forbidden, "{DENIED}");
    }
    Ok(target)
}

#[logged]
async fn page(tx: &Transaction<'_>, caller: &Caller, target: i64, args: &Value) -> Result<Value> {
    let prefix = format!("pq1:{}:{}:{target}:", caller.org_id, caller.agent_id);
    let after = match args.get("cursor") {
        None | Some(Value::Null) => 0,
        Some(v) => v
            .as_str()
            .and_then(|s| s.strip_prefix(&prefix))
            .and_then(|s| s.parse::<i64>().ok())
            .filter(|&n| n >= 0)
            .ok_or_else(|| UserError::BadRequest("invalid descendant queue cursor".into()))?,
    };
    let limit = match args.get("limit") {
        None | Some(Value::Null) => 50,
        Some(v) => v
            .as_i64()
            .filter(|n| (1..=200).contains(n))
            .ok_or_else(|| {
                UserError::BadRequest("limit must be an integer from 1 to 200".into())
            })?,
    };
    let rows = tx
        .query(
            &format!("SELECT id,uid,sender,kind,created_at,notice,urgent,extra->>'hub_thread',left(body,201)
           FROM ot.mail m WHERE {} AND org_id=$1 AND recipient_agent_id=$2 AND recipient_kind='agent'
             AND state='pending' AND id>$3 ORDER BY id LIMIT $4", super::PROJECT_MAIL_VISIBLE_SQL),
            &[&caller.org_id, &target, &after, &(limit + 1)],
        )
        .await?;
    let mut messages = vec![];
    for r in rows.iter().take(limit as usize) {
        messages.push(json!({
            "message_id":r.get::<_, &str>(1), "from":r.get::<_, &str>(2),
            "kind":shown_kind(r.get(3)), "at":iso(r.get(4)), "notice":r.get::<_, bool>(5),
            "urgent":r.get::<_, bool>(6), "thread":r.get::<_, Option<&str>>(7),
            "preview":gist(r.get(8),200),
        }));
    }
    let next = (rows.len() > messages.len())
        .then(|| format!("{prefix}{}", rows[messages.len() - 1].get::<_, i64>(0)));
    Ok(json!({"messages":messages,"next_cursor":next}))
}

#[logged]
async fn read(
    tx: &Transaction<'_>,
    org: i64,
    target: i64,
    uid: &str,
    args: &Value,
) -> Result<Value> {
    let index = match args.get("chunk_index") {
        None | Some(Value::Null) => 0,
        Some(v) => v
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .ok_or_else(|| UserError::BadRequest("expected a nonnegative chunk_index".into()))?,
    };
    let Some(r) = tx
        .query_opt(
            &format!("SELECT body,sender,kind,extra->>'hub_thread',created_at,notice,urgent
           FROM ot.mail m WHERE {} AND org_id=$1 AND recipient_agent_id=$2 AND recipient_kind='agent'
             AND uid=$3 AND state='pending'", super::PROJECT_MAIL_VISIBLE_SQL),
            &[&org, &target, &uid],
        )
        .await?
    else {
        crate::refuse!(NotFound, "no such pending delivery")
    };
    let mut item = mail_chunk(r.get(0), index)?;
    item["from"] = json!(r.get::<_, &str>(1));
    item["kind"] = json!(shown_kind(r.get(2)));
    item["thread"] = json!(r.get::<_, Option<&str>>(3));
    item["at"] = json!(iso(r.get(4)));
    item["notice"] = json!(r.get::<_, bool>(5));
    item["urgent"] = json!(r.get::<_, bool>(6));
    Ok(item)
}

#[logged]
pub(super) async fn run(engine: &Engine, caller: &Caller, args: &Value) -> Result<Done> {
    let action = need_str(args, "action")?;
    let keys: &[&str] = match action {
        "pending_list" => &["action", "node", "cursor", "limit"],
        "pending_read" => &["action", "node", "message_id", "chunk_index"],
        "pending_cancel" => &["action", "node", "message_id"],
        _ => crate::refuse!(BadRequest, "invalid descendant queue action"),
    };
    if args
        .as_object()
        .is_none_or(|a| a.keys().any(|k| !keys.contains(&k.as_str())))
    {
        crate::refuse!(BadRequest, "unexpected argument for {action}");
    }
    let node = need_str(args, "node")?;
    let mut client = engine.db.get().await?;
    let tx = client.transaction().await?;
    let target = descendant(&tx, caller, node).await?;
    let mut audit = json!({"reader":caller.agent_id});
    let mut changes = vec![Change::Events];
    let mut answer = if action == "pending_list" {
        let page = page(&tx, caller, target, args).await?;
        audit["messages"] = json!(page["messages"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| &m["message_id"])
            .collect::<Vec<_>>());
        page
    } else {
        let uid = need_str(args, "message_id")?;
        audit["message_id"] = json!(uid);
        let mut item = if action == "pending_read" {
            let body = read(&tx, caller.org_id, target, uid, args).await?;
            audit["chunk_index"] = body["chunk_index"].clone();
            body
        } else {
            // Serialize with native and explicit delivery. A claim can still
            // roll back to pending, so distinguish it from a completed turn.
            let Some(r) = tx
                .query_opt(
                    &format!(
                        "SELECT id,state,sender_agent_id FROM ot.mail m WHERE {} AND org_id=$1
                 AND recipient_agent_id=$2 AND recipient_kind='agent' AND uid=$3 FOR UPDATE",
                        super::PROJECT_MAIL_VISIBLE_SQL
                    ),
                    &[&caller.org_id, &target, &uid],
                )
                .await?
            else {
                crate::refuse!(NotFound, "no such delivery")
            };
            let status = match r.get::<_, &str>(1) {
                "pending" => {
                    tx.query_one(
                        "UPDATE ot.mail SET state='retracted'
                        WHERE id=$1 AND state='pending' RETURNING id",
                        &[&r.get::<_, i64>(0)],
                    )
                    .await?;
                    changes.extend([Change::Mailbox(target), Change::UserMail]);
                    if let Some(sender) = r.get::<_, Option<i64>>(2) {
                        changes.push(Change::Mailbox(sender));
                    }
                    "cancelled"
                }
                "delivering" => "delivering",
                "retracted" => "already_cancelled",
                _ => "already_delivered",
            };
            audit["status"] = json!(status);
            json!({"status":status})
        };
        item["message_id"] = json!(uid);
        item
    };
    answer["node"] = json!(node);
    tx.execute(
        "INSERT INTO ot.events(org_id,op,actor,subject_agent_id,detail)
                VALUES($1,$2,$3,$4,$5)",
        &[&caller.org_id, &action, &caller.name, &target, &audit],
    )
    .await?;
    tx.commit().await?;
    changes::notify_id(engine, caller.org_id, changes);
    Done::json(&answer)
}
