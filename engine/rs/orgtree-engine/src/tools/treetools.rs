//! The agents' tree tools: the same operations the canvas runs, with the
//! calling agent as the actor (downward only, enforced in `domain::ops`).

use std::sync::Arc;

use anyhow::Result;
use serde_json::{json, Value};

use super::{arg_str, me, Done};
use crate::domain::ops::{self, Actor};
use crate::engine::Engine;
use crate::runtime::Caller;

/// Run `op` with the tool's arguments (old argument names mapped).
#[logged]
pub async fn run(engine: &Arc<Engine>, caller: &Caller, args: &Value, op: &str) -> Result<Done> {
    let Some(org) = engine.orgs.by_id(caller.org_id) else {
        crate::refuse!(NotFound, "organization not open");
    };
    let client = engine.db.get().await?;
    let me = me(&client, caller).await?;
    drop(client);
    let mut req = args.clone();
    if !req.is_object() {
        req = json!({});
    }
    req["op"] = json!(op);
    match op {
        "retool" if args.get("tier").is_some_and(|t| !t.is_null()) => {
            crate::refuse!(BadRequest, "to change tier, use orgtree_switch_model with node, tier and optional destination account");
        }
        "hire" => {
            req["_caller_generation"] = json!(me.generation);
            if arg_str(args, "hire_type") == Some("superior") {
                // No target means the authenticated ID, not a name that can be
                // renamed/reused between this lookup and the op transaction.
                req["above"] = arg_str(args, "target").or_else(|| arg_str(args, "parent")).map_or(Value::Null, |t| json!(t));
            } else if let Some(t) = arg_str(args, "target").or_else(|| arg_str(args, "parent")) {
                req["parent"] = json!(t);
            } else {
                req["parent"] = json!(me.name);
            }
        }
        "rehire" => {
            if let Some(t) = arg_str(args, "target") {
                req["parent"] = json!(t);
            }
        }
        "move" if args.get("moves").map(|m| m.is_array()).unwrap_or(false) => req["op"] = json!("moves"),
        "create_project" => match arg_str(args, "action") {
            Some("create") => {
                if arg_str(args, "parent").is_none() && arg_str(args,"above").is_none() {
                    req["parent"] = json!(me.name);
                }
            }
            Some("describe") => {
                req["op"] = json!("set_description");
                req["node"] = args.get("name").cloned().unwrap_or(Value::Null);
            }
            // project slots (domain/slots.rs): release yours, or see them
            Some("release_slot") => {
                req["op"] = json!("slot_release");
            }
            Some("slots") => {
                req["op"] = json!("slot_status");
                req["node"] = args.get("name").cloned().unwrap_or(Value::Null);
            }
            Some("settings" | "configure" | "unqueue_slot" | "purge_waiting" | "presentations" | "read_presentation"
                 | "dead_letters" | "retry_dead_letter" | "drop_dead_letter") => {
                req["op"] = json!(match arg_str(args,"action").unwrap() {
                    "settings" => "project_settings", "configure" => "configure_project", "unqueue_slot" => "slot_unqueue",
                    "purge_waiting" => "purge_mail_queue", "dead_letters" => "dead_letters",
                    "retry_dead_letter" => "dead_letter_retry", "drop_dead_letter" => "dead_letter_drop", _ => "project_presentations",
                });
                req["node"] = args.get("name").cloned().unwrap_or(Value::Null);
            }
            Some("broadcast") => return project_broadcast(engine, caller, args).await,
            // firing a project's event runs tool-side, like broadcast, so
            // the caller gets the true delivered count (the canvas op
            // fire_project_event reaches the same listeners::fire)
            Some("fire_event") => return project_fire_event(engine, caller, args).await,
            Some("listeners") => {
                req["op"] = json!("project_listeners");
                req["node"] = args.get("name").cloned().unwrap_or(Value::Null);
            }
            // the unacked jobs held in a project, and a superior's take-back of one (id) or of a holder's all (agent): the desk's own op
            Some("held_jobs") => {
                req["op"] = json!("held_jobs");
                req["node"] = args.get("name").cloned().unwrap_or(Value::Null);
            }
            Some("take_back") => req = take_back_request(args)?,
            _ => crate::refuse!(BadRequest, "orgtree_project takes create, describe, settings, configure, slots, release_slot, unqueue_slot, purge_waiting, dead_letters, retry_dead_letter, drop_dead_letter, broadcast, fire_event, listeners, presentations, read_presentation, held_jobs or take_back. If these actions/tools are missing in your CLI, start a fresh CLI; running clients retain their startup tool schemas."),
        },
        _ => {}
    }
    let slots = op == "create_project" && arg_str(args,"action") == Some("slots");
    let own_slots = slots && !crate::domain::tool_groups::enabled(&super::caller_tools(engine,caller).await?,"team");
    let actor = Actor::Agent { id: me.id, name: me.name.clone() };
    // Keep the large canonical operation future off nested tool-call frames.
    // Default-stack Windows debug engines otherwise overflow before polling it.
    let out = Box::pin(ops::run(engine, &org, actor, &req)).await?;
    let out = if own_slots { own_slot_status(out,&me.name) } else { out };
    let out = if slots { without_claim_dogs(out) } else { out };
    Ok(Done { text: serde_json::to_string_pretty(&out).unwrap_or_default(), card: None, blocks: vec![] })
}

/// `orgtree_project take_back` as the desk's `mail_take_back` op: `id` takes one held job, `agent` all of one holder's jobs, never both
/// (agent take-back spec §3). The op checks the rights and the reason.
#[nolog]
pub(crate) fn take_back_request(args: &Value) -> Result<Value> {
    let (id, agent) = (arg_str(args, "id"), arg_str(args, "agent"));
    if id.is_some() == agent.is_some() {
        crate::refuse!(BadRequest, "take_back takes id (one held job) or agent (all of one holder's jobs), not both");
    }
    let mut req = json!({ "op": "mail_take_back", "node": args.get("name").cloned().unwrap_or(Value::Null) });
    if let Some(id) = id {
        req["mail"] = json!(id);
    }
    if let Some(agent) = agent {
        req["holder"] = json!(agent);
    }
    if let Some(reason) = args.get("reason") {
        req["reason"] = reason.clone();
    }
    Ok(req)
}

/// Project reach is already checked. Members without team see all holders
/// and the whole line, but only their own lease IDs (user 2026-10-18 17:46Z).
#[nolog]
fn own_slot_status(mut status: Value, agent: &str) -> Value {
    for key in ["holders","line","history"] {
        if let Some(rows) = status[key].as_array_mut() {
            for row in rows {
                let own = row["agent"].as_str() == Some(agent);
                if let Some(row) = row.as_object_mut() {
                    row.remove("slot");
                    if !own { row.remove("lease"); }
                }
            }
        }
    }
    status["held"] = json!(status["holders"].as_array().map_or(0,Vec::len));
    status["own_only"] = json!(false);
    status
}

/// A lease's claim dog is the project desk's Watchdog column (user
/// 2026-10-20 06:22Z); the tool's slots output stays as it was. The line
/// keeps the dog it always named.
#[nolog]
fn without_claim_dogs(mut status: Value) -> Value {
    for key in ["holders","history"] {
        if let Some(rows) = status[key].as_array_mut() {
            for row in rows {
                if let Some(row) = row.as_object_mut() { row.remove("dog"); }
            }
        }
    }
    status
}

#[cfg(test)]
mod slot_release_projection_tests {
    use super::*;

    #[test]
    fn member_state_shows_line_and_holders_but_hides_foreign_leases() {
        let out=own_slot_status(json!({"project":"build","slots":2,"held":2,
            "holders":[{"agent":"me","lease":"mine","slot":37},{"agent":"other","lease":"theirs","slot":2}],
            "line":[{"agent":"other","position":1},{"agent":"me","position":2}],
            "history":[{"agent":"me","lease":"old","slot":37},{"agent":"other","lease":"secret","slot":2}]}),"me");
        assert_eq!(out,json!({"project":"build","slots":2,"held":2,"own_only":false,
            "holders":[{"agent":"me","lease":"mine"},{"agent":"other"}],
            "line":[{"agent":"other","position":1},{"agent":"me","position":2}],
            "history":[{"agent":"me","lease":"old"},{"agent":"other"}]}));
    }

    #[test]
    fn members_without_a_hold_still_see_other_holders_without_leases() {
        let out=own_slot_status(json!({"project":"build","slots":1,"held":1,
            "holders":[{"agent":"other","lease":"theirs"}],"line":[],"history":[]}),"me");
        assert_eq!(out["holders"],json!([{"agent":"other"}]));
        assert_eq!(out["held"],1);
        assert_eq!(out["own_only"],false);
    }

    #[test]
    fn the_claim_dogs_stay_on_the_desk() {
        let out=without_claim_dogs(json!({"project":"build","slots":1,
            "holders":[{"agent":"me","lease":"mine","dog":{"id":"me/claim","name":"claim","kind":"slot"}}],
            "line":[{"agent":"other","position":1,"dog":"wait"}],
            "history":[{"agent":"me","lease":"old","dog":null}]}));
        assert_eq!(out,json!({"project":"build","slots":1,
            "holders":[{"agent":"me","lease":"mine"}],
            "line":[{"agent":"other","position":1,"dog":"wait"}],
            "history":[{"agent":"me","lease":"old"}]}));
    }
}

/// Fire a project's event to its armed `project_listener` watchdogs
/// (`orgtree_project action=fire_event`): project reach, then the one
/// delivery path; the result names who received it.
#[logged]
async fn project_fire_event(engine: &Arc<Engine>, caller: &Caller, args: &Value) -> Result<Done> {
    let client = engine.db.get().await?;
    let name = super::need_str(args, "name")?;
    let Some(project) = crate::domain::projects::by_name(&**client, caller.org_id, name).await? else {
        crate::refuse!(NotFound, "no project named {} whose event you could fire", name.trim_start_matches('@'));
    };
    crate::domain::projects::require_reach(&**client, caller.agent_id, &project, "fire its event").await?;
    if project.state != "live" {
        crate::refuse!(Conflict, "project {} is retired; its event cannot be fired", project.name);
    }
    drop(client);
    let fired = crate::util::boxed(|| crate::domain::listeners::fire(engine, caller.org_id, project.id, &caller.name, arg_str(args, "body"))).await?;
    Done::json(&json!({ "project": fired.project, "delivered": fired.delivered.len(),
                         "delivered_to": fired.delivered, "dogs": fired.dogs }))
}

/// Megaphone convenience; ordinary message scope, reach and attachment rules apply to EVERY send.
#[logged]
async fn project_broadcast(engine: &Arc<Engine>, caller: &Caller, args: &Value) -> Result<Done> {
    if !crate::domain::tool_groups::allows(&super::caller_tools(engine,caller).await?, "orgtree_message") {
        crate::refuse!(Forbidden,"project broadcast needs your messaging tool group");
    }
    let client=engine.db.get().await?;
    let project=crate::domain::projects::by_name(&**client,caller.org_id,super::need_str(args,"name")?).await?
        .ok_or_else(|| anyhow::anyhow!("no such project"))?;
    crate::domain::projects::require_reach(&**client,caller.agent_id,&project,"broadcast").await?;
    if project.state!="live" { crate::refuse!(Conflict,"project {} is retired",project.name); }
    let through:i64=client.query_one("SELECT coalesce(max(id),0) FROM ot.agents WHERE org_id=$1",&[&caller.org_id]).await?.get(0);
    drop(client);
    let mut after=0i64;
    let mut outcomes=Vec::new();
    loop {
        let client=engine.db.get().await?;
        let rows=crate::domain::projects::broadcast_members(&**client,project.id,
            crate::domain::projects::BroadcastPage::Tool{after,through}).await?;
        drop(client);
        if rows.is_empty() { break; }
        for (id,to) in rows {
            after=id;
            let letter=project_broadcast_letter(args,&to);
            match super::mailtools::project_broadcast_to(engine,caller,&letter).await {
                Ok(d)=>outcomes.push(json!({"to":to,"sent":true,"detail":d.text,"mail":d.card})),
                Err(e)=>outcomes.push(json!({"to":to,"sent":false,"error":e.to_string()})),
            }
        }
    }
    Done::json(&json!({"project":project.name,"outcomes":outcomes}))
}

/// Delegate all validation and per-recipient DND/reply/attachment authority to
/// the ordinary message handler. Missing fields stay absent, not null.
#[nolog]
fn project_broadcast_letter(args:&Value,to:&str)->Value {
    let mut metadata=json!({"to":to});
    for key in ["notice","attachments","urgent","urgent_reason","reply_to","replies"] {
        if let Some(value)=args.get(key) {metadata[key]=value.clone()}
    }
    json!({"metadata":metadata,"body":args["body"]})
}

#[cfg(test)]
mod project_agent_tool_tests {
    use super::*;
    #[test]
    fn project_tools_broadcast_forwards_metadata_without_impersonation() {
        let args=json!({"name":"build","body":"result","notice":true,"attachments":["proof.txt"],
            "urgent":true,"urgent_reason":"deadline","reply_to":"m1","replies":["m1","m2"],"from":"user"});
        let letter=project_broadcast_letter(&args,"worker");
        assert_eq!(letter,json!({"metadata":{"to":"worker","notice":true,"attachments":["proof.txt"],"urgent":true,
            "urgent_reason":"deadline","reply_to":"m1","replies":["m1","m2"]},"body":"result"}));
        assert_eq!(project_broadcast_letter(&json!({"body":"x"}),"a"),json!({"metadata":{"to":"a"},"body":"x"}));
    }
}
