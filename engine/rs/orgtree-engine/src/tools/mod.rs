//! The agents' `orgtree_*` tools: an MCP server living inside the engine,
//! reached over each CLI's own control channel (Claude Code `mcp_message`).
//! A call names no identity: the process it came from is the caller.

pub(crate) mod control;
pub(crate) mod compaction;
pub mod defs;
pub mod usermcp;
mod mailtools;
mod pending_queue;
mod mailbatch;
mod project_inbox;
mod org_inbox;
pub(crate) use project_inbox::VISIBLE_SQL as PROJECT_MAIL_VISIBLE_SQL;
pub(crate) use mailtools::typing_peers;
mod orgview;
mod context_inspect;
mod session;
pub(crate) mod treetools;
pub(crate) mod usage;
mod apps;
mod logo;
mod block;
mod lockdown;
mod thread;
pub(crate) mod feed;
mod backup;
pub(crate) mod storage;
pub(crate) mod hub_invite;
mod next_turn;
mod portable;
pub(crate) mod result_timing;
#[cfg(test)]
mod report_folders_tests;
#[cfg(test)] mod apps_privacy_control {
    use super::*;
    #[tokio::test(flavor="current_thread")]
    async fn custom_apps_agent_tool_adapters_hide_private_arguments_before_nested_logs(){
        let capture=crate::trace::LogCapture::start().await;
        let engine=Engine::for_tests(std::path::PathBuf::new());let caller=Caller{org_id:1,org_slug:"demo".into(),agent_id:1,name:"agent".into()};
        // Invalid argument shape refuses before DB access, while every real
        // adapter and its logged descendants still see the private canary.
        let args=json!(["PRIVATE_APP_AGENT_ADAPTER_639174"]);
        for shape in [defs::MailShape::Split,defs::MailShape::Flat]{let out=handle_mcp_as(&engine,&caller,&json!({"id":1,"method":"tools/call","params":{"name":"orgtree_apps","arguments":args}}),shape).await;assert_eq!(out["result"]["isError"],true);}
        let direct=call_agent_tool(&engine,&caller,"orgtree_apps",&args,None).await;assert_eq!(direct["isError"],true);
        assert!(!call_tool(&engine,&caller,"orgtree_apps",&args,None).await.0);
        call_agent_tool(&engine,&caller,"ordinary-positive-tool",&json!(["PUBLIC_DIAGNOSTIC_POSITIVE_725"]),None).await;
        let logs=capture.finish().await;assert!(logs.contains("PUBLIC_DIAGNOSTIC_POSITIVE_725"));assert!(!logs.contains("PRIVATE_APP_AGENT_ADAPTER_639174"));
    }

    #[test]
    fn mcp_tools_list_omits_work_items_only_for_antigravity_flat_shape() {
        let req = json!({"jsonrpc": "2.0", "id": 7, "method": "tools/list"});
        let flat = mcp_handshake(&req, defs::scoped_as(&json!({}), defs::MailShape::Flat));
        let split = mcp_handshake(&req, defs::scoped_as(&json!({}), defs::MailShape::Split));
        let find_work = |resp: &Value| {
            resp["result"]["tools"]
                .as_array()
                .unwrap()
                .iter()
                .find(|c| c["name"] == "orgtree_work")
                .unwrap()
                .clone()
        };
        let flat_props = find_work(&flat)["inputSchema"]["properties"].as_object().unwrap().clone();
        let split_props = find_work(&split)["inputSchema"]["properties"].as_object().unwrap().clone();
        assert!(!flat_props.contains_key("items"));
        assert!(flat_props.contains_key("kind") && flat_props.contains_key("ref") && flat_props.contains_key("note"));
        assert!(split_props.contains_key("items"));
    }
}
#[cfg(test)]
mod caller_scope_tests;

use std::sync::Arc;

use anyhow::Result;
use serde_json::{json, Value};
use tokio_postgres::Client;

use crate::domain::UserError;
use crate::engine::Engine;
use crate::runtime::{AgentMsg, Caller};
use crate::util::boxed;


/// App inputs and returned state are opaque before ANY logged adapter runs.
#[nolog]
pub(crate) async fn tool_scope<T>(name:&str,future:impl std::future::Future<Output=T>)->T {
    if name=="orgtree_apps"{crate::trace::private_app(future).await}else{future.await}
}

/// One JSON-RPC message from the CLI → the response it gets.
#[nolog]
pub async fn handle_mcp(engine: &Arc<Engine>, caller: &Caller, msg: &Value) -> Value {
    handle_mcp_as(engine, caller, msg, defs::MailShape::Split).await
}

/// `handle_mcp`, listing the mail tools in `shape` (`defs::MailShape`: flat
/// on Antigravity).
#[nolog]
pub async fn handle_mcp_as(engine: &Arc<Engine>, caller: &Caller, msg: &Value, shape: defs::MailShape) -> Value {
    tool_scope(msg["params"]["name"].as_str().unwrap_or(""),handle_mcp_as_logged(engine,caller,msg,shape)).await
}
#[logged]
pub async fn handle_mcp_as_logged(engine: &Arc<Engine>, caller: &Caller, msg: &Value, shape: defs::MailShape) -> Value {
    if msg["method"].as_str() == Some("tools/call") {
        if let Some(id) = msg.get("id").cloned().filter(|i| !i.is_null()) {
            return json!({ "jsonrpc": "2.0", "id": id, "result": call(engine, caller, &msg["params"]).await });
        }
    }
    let cards = if msg["method"] == "tools/list" {
        match caller_tools(engine, caller).await {
            Ok(tools) => defs::scoped_as(&tools, shape),
            Err(_) => return json!({"jsonrpc":"2.0", "id":msg["id"],
                "error":{"code":-32603,"message":"Could not read the agent's tool scope"}}),
        }
    } else { Vec::new() };
    mcp_handshake(msg, cards)
}

/// The in-process server's answers that run nothing (every method but
/// `tools/call`): the handshake and the tool list. A prompt-cache keepalive
/// answers with these, so its request lists exactly the real turn's tools.
#[logged]
pub fn mcp_handshake(msg: &Value, cards: Vec<Value>) -> Value {
    let id = msg.get("id").cloned();
    let method = msg["method"].as_str().unwrap_or("");
    let Some(id) = id.filter(|i| !i.is_null()) else {
        // notifications (initialized, cancelled) need no answer
        return json!({ "jsonrpc": "2.0", "id": 0, "result": {} });
    };
    let result = match method {
        "initialize" => Ok(json!({
            "protocolVersion": msg.pointer("/params/protocolVersion").and_then(Value::as_str).unwrap_or("2025-06-18"),
            "capabilities": { "tools": { "listChanged": false } },
            "serverInfo": { "name": "orgtree", "version": env!("CARGO_PKG_VERSION") },
        })),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({ "tools": cards })),
        "resources/list" => Ok(json!({ "resources": [] })),
        "prompts/list" => Ok(json!({ "prompts": [] })),
        other => Err(json!({ "code": -32601, "message": format!("method not found: {other}") })),
    };
    match result {
        Ok(r) => json!({ "jsonrpc": "2.0", "id": id, "result": r }),
        Err(e) => json!({ "jsonrpc": "2.0", "id": id, "error": e }),
    }
}

#[logged]
async fn call(engine: &Arc<Engine>, caller: &Caller, params: &Value) -> Value {
    let started = std::time::Instant::now();
    let result = call_inner(engine, caller, params).await;
    result_timing::finish(result, started.elapsed())
}

#[logged]
async fn call_inner(engine: &Arc<Engine>, caller: &Caller, params: &Value) -> Value {
    // a renamed tool's old name is a hidden alias (defs::canonical)
    let name = defs::canonical(params["name"].as_str().unwrap_or(""));
    // a tool's arguments are a JSON object: anything else is refused here,
    // before a handler writes into it (writing a key into an array or a
    // string panics)
    let mut args = match params.get("arguments") {
        None | Some(Value::Null) => json!({}),
        Some(a) if a.is_object() => a.clone(),
        Some(_) => {
            return json!({ "content": [{ "type": "text", "text": format!("{name}: the arguments must be a JSON object") }], "isError": true });
        }
    };
    let raw_args = args.clone();
    if name == "orgtree_send_file" && args["delivery_id"].as_str().filter(|s| !s.is_empty()).is_none() {
        use sha2::{Digest, Sha256};
        let id = match params.pointer("/_meta/claudecode~1toolUseId").and_then(Value::as_str) {
            Some(call) => format!("f{}", hex::encode(Sha256::digest(format!("{}:{}:{call}", caller.org_id, caller.agent_id).as_bytes()))),
            None => crate::util::uid("f"),
        };
        args["delivery_id"] = json!(id);
    }
    let tool_use = params.pointer("/_meta/claudecode~1toolUseId").and_then(Value::as_str).map(str::to_string);
    let started = std::time::Instant::now();
    let out = dispatch(engine, caller, name, &args).await;
    // the call ended, sent or refused: its typing heartbeats are over (its
    // block ending has usually stopped them already)
    if matches!(name, "orgtree_message" | "orgtree_send_notice") {
        if let Some(t) = &tool_use {
            crate::net::typing::stop(engine, t);
        }
    }
    let ms = started.elapsed().as_millis();
    if ms > 2000 {
        tracing::info!(agent = %caller.name, tool = name, ms, "slow tool call");
    }
    match out {
        Ok(Done { text, card, blocks }) => {
            if let Some(mut card) = card {
                let tid = match tool_use {
                    Some(tid) => tid,
                    None => {
                        if let Some(obj) = card.as_object_mut() {
                            obj.insert("_mcp_tool".into(), json!(name));
                            obj.insert("_mcp_text".into(), json!(text));
                            obj.insert("_mcp_args".into(), raw_args);
                        }
                        format!("mcp-card:{name}:{}", crate::util::uid("c"))
                    }
                };
                if let Some(h) = engine.agents.get(caller.agent_id) {
                    h.send(AgentMsg::ToolCard(tid, card));
                }
            }
            let mut content = vec![json!({ "type": "text", "text": text })];
            content.extend(blocks);
            json!({ "content": content })
        }
        Err(e) => {
            let text = match e.downcast_ref::<UserError>() {
                Some(u) => u.to_string(),
                None => {
                    tracing::warn!(agent = %caller.name, tool = name, error = %format!("{e:#}"), "tool failed");
                    format!("{name} failed inside the engine: {e:#}")
                }
            };
            let text = if name == "orgtree_send_file" {
                format!("{text}\nIf delivery is uncertain, retry with delivery_id={}", args["delivery_id"].as_str().unwrap_or(""))
            } else { text };
            json!({ "content": [{ "type": "text", "text": text }], "isError": true })
        }
    }
}

/// A tool call from a driver without MCP, preserving its content blocks.
#[nolog]
pub async fn call_agent_tool(engine: &Arc<Engine>, caller: &Caller, name: &str, args: &Value, tool_use: Option<&str>) -> Value {
    tool_scope(name,call_agent_tool_logged(engine,caller,name,args,tool_use)).await
}
#[logged]
pub async fn call_agent_tool_logged(engine: &Arc<Engine>, caller: &Caller, name: &str, args: &Value, tool_use: Option<&str>) -> Value {
    let mut params = json!({ "name": name, "arguments": args });
    if let Some(t) = tool_use {
        params["_meta"] = json!({ "claudecode/toolUseId": t });
    }
    call(engine, caller, &params).await
}

/// Legacy primary text view used by the synthetic rig's JSON-aware endpoint.
/// Real harnesses use MCP blocks or call_agent_tool, including the final timing block.
#[nolog]
pub async fn call_tool(engine: &Arc<Engine>, caller: &Caller, name: &str, args: &Value, tool_use: Option<&str>) -> (bool, String) {
    tool_scope(name,call_tool_logged(engine,caller,name,args,tool_use)).await
}
#[logged]
pub async fn call_tool_logged(engine: &Arc<Engine>, caller: &Caller, name: &str, args: &Value, tool_use: Option<&str>) -> (bool, String) {
    let r = call_agent_tool(engine, caller, name, args, tool_use).await;
    let text = r["content"]
        .as_array()
        .and_then(|a| a.first())
        .and_then(|c| c["text"].as_str())
        .unwrap_or_default().to_owned();
    (!r["isError"].as_bool().unwrap_or(false), text)
}

/// A tool's answer: text for the agent, and optionally a card for its chip.
#[derive(Debug, serde::Serialize)]
pub struct Done {
    pub text: String,
    pub card: Option<Value>,
    /// further MCP content blocks after the text (an image `orgtree_read_scratch` read)
    pub blocks: Vec<Value>,
}

#[logged]
impl Done {
    pub fn text(s: impl Into<String>) -> Result<Done> {
        Ok(Done { text: s.into(), card: None, blocks: vec![] })
    }
    pub fn json(v: &Value) -> Result<Done> {
        Ok(Done { text: serde_json::to_string_pretty(v).unwrap_or_default(), card: None, blocks: vec![] })
    }
}

/// Every handler's future is built through `boxed`, in a frame of its own:
/// awaited inline, a debug build reserved slots for all of them in this poll
/// frame (636 KB), and a project create through the tool path overflowed the
/// 2 MiB engine worker stack (docs/rust-engine/tool-cards.md#stack-safety).
#[logged]
async fn dispatch(engine: &Arc<Engine>, caller: &Caller, name: &str, args: &Value) -> Result<Done> {
    // status and session need no group: every agent has them
    if crate::domain::tool_groups::required(name).is_some_and(|groups| !groups.is_empty()) {
        let tools = caller_tools(engine, caller).await?;
        if !crate::domain::tool_groups::allows_call(&tools, name, args) {
            crate::refuse!(Forbidden, "{name} is disabled by your Orgtree tool group scope");
        }
    }
    match name {
        "orgtree_apps" => boxed(|| apps::run(engine, caller, args)).await,
        "orgtree_org_logo" => boxed(|| logo::run(engine, caller, args)).await,
        "orgtree_block" => boxed(|| block::run(engine, caller, args)).await,
        "orgtree_lockdown" => boxed(|| lockdown::run(engine, caller, args)).await,
        "orgtree_thread" => boxed(|| thread::run(engine, caller, args)).await,
        "orgtree_react" => boxed(|| mailtools::react(engine, caller, args)).await,
        "orgtree_feed" => boxed(|| feed::run(engine, caller, args)).await,
        "orgtree_hub_invite" => boxed(|| hub_invite::run(engine, caller, args)).await,
        "orgtree_backup" => boxed(|| backup::run(engine, caller, args)).await,
        "orgtree_storage" => boxed(|| storage::run(engine, caller, args)).await,
        "orgtree_message" => boxed(|| mailtools::message(engine, caller, args, false)).await,
        "orgtree_send_notice" => boxed(|| mailtools::message(engine, caller, args, true)).await,
        "orgtree_status" => boxed(|| mailtools::status(engine, caller, args)).await,
        "orgtree_next_turn" => boxed(|| next_turn::run(engine, caller, args)).await,
        "orgtree_session" => boxed(|| session::run(engine, caller, args)).await,
        "orgtree_transfers" => boxed(|| mailtools::transfers(engine, caller, args)).await,
        "orgtree_inbox" => boxed(|| mailtools::inbox(engine, caller, args)).await,
        "orgtree_chart" => boxed(|| orgview::chart(engine, caller, args)).await,
        "orgtree_state_inspect" => boxed(|| orgview::state_inspect(engine, caller, args)).await,
        "orgtree_context_inspect" => boxed(|| context_inspect::run(engine, caller, args)).await,
        "orgtree_usage" => boxed(|| usage::usage(engine, caller, args)).await,
        "orgtree_list_tiers" => boxed(|| orgview::list_tiers(engine, args)).await,
        "orgtree_list_orgs" => boxed(|| orgview::list_orgs(engine, caller)).await,
        "orgtree_read_transcript" => boxed(|| orgview::read_transcript(engine, caller, args)).await,
        "orgtree_read_reply_source" => boxed(|| orgview::read_reply_source(engine, caller, args)).await,
        "orgtree_files" => boxed(|| orgview::files(engine, caller, args)).await,
        "orgtree_read_scratch" => boxed(|| orgview::read_scratch(engine, caller, args)).await,
        "orgtree_interrupt" => boxed(|| control::interrupt(engine, caller, args)).await,
        "orgtree_halt" => boxed(|| control::halt(engine, caller, args, true)).await,
        "orgtree_unhalt" => boxed(|| control::halt(engine, caller, args, false)).await,
        "orgtree_thaw" => boxed(|| control::thaw(engine, caller, args)).await,
        "orgtree_continue_on" => boxed(|| control::continue_on(engine, caller, args)).await,
        "orgtree_account_mark" => boxed(|| control::account_mark(engine, caller, args)).await,
        "orgtree_ask" | "orgtree_request_credits" | "orgtree_request_scope" | "orgtree_withdraw_ask" => {
            boxed(|| ask_tool(engine, caller, name, args)).await
        }
        "orgtree_present" | "orgtree_send_file" => boxed(|| doc_tool(engine, caller, name, args)).await,
        "orgtree_watchdog" => boxed(|| dog_tool(engine, caller, args)).await,
        "orgtree_work" => boxed(|| work_tool(engine, caller, args)).await,
        "orgtree_staff" => {
            let Some(org) = engine.orgs.by_id(caller.org_id) else {
                crate::refuse!(NotFound, "organization not open");
            };
            let client = engine.db.get().await?;
            let m = me(&client, caller).await?;
            drop(client);
            Done::json(&boxed(|| crate::domain::staffing::staff(engine, &org, (m.id, m.name.as_str(), m.generation), args)).await?)
        }
        "orgtree_audience" => boxed(|| audience_tool(engine, caller, args)).await,
        "orgtree_hire" => boxed(|| treetools::run(engine, caller, args, "hire")).await,
        "orgtree_project" => boxed(|| treetools::run(engine, caller, args, "create_project")).await,
        "orgtree_reorder" => boxed(|| treetools::run(engine, caller, args, "reorder")).await,
        "orgtree_rehire" => boxed(|| treetools::run(engine, caller, args, "rehire")).await,
        "orgtree_retire" => boxed(|| treetools::run(engine, caller, args, "retire")).await,
        "orgtree_dissolve" => boxed(|| treetools::run(engine, caller, args, "dissolve")).await,
        "orgtree_move" => boxed(|| treetools::run(engine, caller, args, "move")).await,
        "orgtree_rename" => boxed(|| treetools::run(engine, caller, args, "rename")).await,
        "orgtree_reallocate" => boxed(|| treetools::run(engine, caller, args, "reallocate")).await,
        "orgtree_switch_model" => boxed(|| treetools::run(engine, caller, args, "switch_model")).await,
        "orgtree_cheap_compact" => boxed(|| treetools::run(engine, caller, args, "cheap_compact")).await,
        "orgtree_compact" => boxed(|| compaction::run(engine, caller, args)).await,
        "orgtree_retool" => boxed(|| treetools::run(engine, caller, args, "retool")).await,
        "orgtree_fast_defaults" => boxed(|| treetools::run(engine, caller, args, "fast_defaults")).await,
        "orgtree_swap" => boxed(|| treetools::run(engine, caller, args, "swap")).await,
        "orgtree_self_subjugate" => boxed(|| treetools::run(engine, caller, args, "self_subjugate")).await,
        "orgtree_export" => boxed(|| portable::export(engine, caller, args)).await,
        "orgtree_import" => boxed(|| portable::import(engine, caller, args)).await,
        "orgtree_duplicate" => boxed(|| portable::duplicate(engine, caller, args)).await,
        other if other.starts_with("orgtree_") => {
            crate::refuse!(Unprocessable, "{other} is not available in this engine build yet")
        }
        other => crate::refuse!(NotFound, "unknown tool {other}"),
    }
}

// ------------------------------------------------------------ shared helpers

/// Read the current ancestor ceiling as well as the caller's own switches.
/// A stale process cannot keep a capability removed by retooling its parent.
#[logged]
async fn caller_tools(engine: &Engine, caller: &Caller) -> Result<Value> {
    let client = engine.db.get().await?;
    caller_tools_in(&**client, caller).await
}

#[logged]
pub(super) async fn caller_tools_in<C: tokio_postgres::GenericClient + Sync>(client: &C, caller: &Caller) -> Result<Value> {
    let rows = crate::domain::projects::scope_ancestor_rows(client, caller.agent_id, caller.org_id).await?;
    let Some(top) = rows.first() else { crate::refuse!(Forbidden, "agent scope is unavailable"); };
    if top.get::<_, Option<i64>>(1).is_some() {
        crate::refuse!(Forbidden, "agent scope ancestry is incomplete");
    }
    let mut tools = json!({"mcp":["*"]});
    for row in rows {
        if row.get::<_, &str>(3)=="project" { continue; }
        let scope: Value = row.get(0);
        tools = crate::domain::scope::clamp_tools(&scope["tools"], &tools);
    }
    Ok(tools)
}

/// The caller's own row, read fresh.
#[derive(Debug, serde::Serialize)]
pub struct Me {
    pub id: i64,
    pub org_id: i64,
    pub name: String,
    pub superior_id: Option<i64>,
    pub generation: i32,
    pub visibility: String,
}

#[logged]
pub async fn me(client: &Client, caller: &Caller) -> Result<Me> {
    let r = client
        .query_one("SELECT a.id,a.org_id,a.name,r.superior_id,a.generation FROM ot.agents a JOIN ot.agent_reporting r ON r.id=a.id WHERE a.id=$1", &[&caller.agent_id])
        .await?;
    let visibility = effective_visibility(client, caller.agent_id).await?;
    Ok(Me { id: r.get(0), org_id: r.get(1), name: r.get(2), superior_id: r.get(3), generation: r.get(4), visibility })
}

/// How much of the org an agent may see: the narrowest visibility along its
/// chain (D-021, 3.x `capability_scope`), so a superior narrowed after the
/// hire, or a move under a narrower one, narrows it too.
#[logged]
pub async fn effective_visibility(client: &Client, agent_id: i64) -> Result<String> {
    let rows = client
        .query(
            "WITH RECURSIVE up(id, parent_id, vis, kind, org_id) AS (
               SELECT id, parent_id, scope->>'org_visibility', kind, org_id FROM ot.agents WHERE id = $1
               UNION
               SELECT a.id, a.parent_id, a.scope->>'org_visibility', a.kind, a.org_id
                 FROM ot.agents a JOIN up u ON a.id = u.parent_id WHERE a.org_id=u.org_id)
             SELECT vis,parent_id,kind FROM up",
            &[&agent_id],
        )
        .await?;
    if !rows.iter().any(|r| r.get::<_, Option<i64>>(1).is_none()) {
        crate::refuse!(Forbidden, "agent scope ancestry is incomplete");
    }
    Ok(crate::domain::scope::narrowest_visibility(rows.iter().filter(|r| r.get::<_, &str>(2)=="agent")
        .map(|r| r.get::<_, Option<&str>>(0))).to_string())
}

/// An agent of the caller's org by name (any state but deleted).
#[derive(Debug, serde::Serialize)]
pub struct Target {
    pub id: i64,
    pub name: String,
    pub state: String,
    pub parent_id: Option<i64>,
    pub kind: String,
}

#[logged]
pub async fn target(client: &Client, org_id: i64, name: &str) -> Result<Target> {
    let name = name.trim().trim_start_matches('@');
    let r = client
        .query_opt(
            "SELECT id, name, state, parent_id, kind FROM ot.agents WHERE org_id = $1 AND name = $2 AND state <> 'deleted'",
            &[&org_id, &name],
        )
        .await?;
    match r {
        Some(r) => Ok(Target { id: r.get(0), name: r.get(1), state: r.get(2), parent_id: r.get(3), kind: r.get(4) }),
        None => crate::refuse!(NotFound, "no agent named {name} in this organization"),
    }
}

/// Is `node` strictly below `ancestor`?
#[logged]
pub async fn is_descendant(client: &Client, ancestor: i64, node: i64) -> Result<bool> {
    let r = client
        .query_one(
            "WITH RECURSIVE up(id, parent_id, org_id) AS (
               SELECT id, parent_id, org_id FROM ot.agents WHERE id = $2
               UNION SELECT a.id, a.parent_id, a.org_id FROM ot.agents a JOIN up ON a.id = up.parent_id
                WHERE a.org_id = up.org_id AND a.id <> $2)
             SELECT EXISTS (SELECT 1 FROM up WHERE id = $1 AND id <> $2)",
            &[&ancestor, &node],
        )
        .await?;
    Ok(r.get(0))
}

/// Refuse unless `t` is strictly below the caller.
#[logged]
pub async fn downward(client: &Client, me: &Me, t: &Target, verb: &str) -> Result<()> {
    if t.id == me.id {
        crate::refuse!(Forbidden, "you cannot {verb} yourself");
    }
    if !is_descendant(client, me.id, t.id).await? {
        crate::refuse!(Forbidden, "you can only {verb} your reports and their reports; {} is not below you", t.name);
    }
    Ok(())
}

/// The agent ids the caller may see (`None` = everyone).
#[logged]
pub async fn visible(client: &Client, me: &Me) -> Result<Option<std::collections::HashSet<i64>>> {
    let mut set = std::collections::HashSet::new();
    set.insert(me.id);
    match me.visibility.as_str() {
        "full" => return Ok(None),
        "self" => {
            // its own reports, as 3.x's roster names them for self visibility
            let rows = client
                .query("SELECT id FROM ot.agents WHERE org_id=$1 AND state<>'deleted'
                    AND (id IN (SELECT ot.reports_of($1,$2)) OR (kind='project' AND parent_id=$2))", &[&me.org_id, &me.id])
                .await?;
            set.extend(rows.iter().map(|r| r.get::<_, i64>(0)));
            return Ok(Some(set));
        }
        _ => {}
    }
    // team: superior, peers, reports
    let rows = client
        .query(
            "SELECT id FROM ot.agent_reporting WHERE org_id=$1 AND state<>'deleted'
               AND (id=$2 OR superior_id=$3 OR superior_id IS NOT DISTINCT FROM $2)",
            &[&me.org_id, &me.superior_id, &me.id],
        )
        .await?;
    for r in rows {
        set.insert(r.get(0));
    }
    // Keep structural project context visible as before; it confers no agent relation.
    let projects=client.query("SELECT p.id FROM ot.agents p JOIN ot.agents me ON me.id=$2
        WHERE p.org_id=$1 AND p.kind='project' AND p.state<>'deleted'
          AND (p.id=me.parent_id OR p.parent_id=me.id OR p.parent_id IS NOT DISTINCT FROM me.parent_id)", &[&me.org_id,&me.id]).await?;
    set.extend(projects.iter().map(|r|r.get::<_,i64>(0)));
    if me.visibility == "subtree" {
        let rows = client
            .query(
                "WITH RECURSIVE down(id, org_id) AS (
                   SELECT id, org_id FROM ot.agents WHERE id = $1
                   UNION SELECT a.id, a.org_id FROM ot.agents a JOIN down d ON a.parent_id = d.id
                    WHERE a.org_id=d.org_id AND a.state <> 'deleted')
                 SELECT id FROM down",
                &[&me.id],
            )
            .await?;
        for r in rows {
            set.insert(r.get(0));
        }
    }
    Ok(Some(set))
}

#[logged]
pub fn arg_str<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
    args.get(key).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty())
}

#[logged]
pub fn need_str<'a>(args: &'a Value, key: &str) -> Result<&'a str> {
    match arg_str(args, key) {
        Some(s) => Ok(s),
        None => crate::refuse!(BadRequest, "`{key}` is required"),
    }
}

/// Attract mode running (with the "refuse questions to the user" setting on) refuses a NEW
/// question to the user. Withdrawing is not a question, and a question routed to the superior
/// is not user-facing; open questions are untouched. USER 2026-11-03 13:10:58Z m46c12a448a66.
#[nolog]
fn attract_gate(rooms: &crate::feed::rooms::Rooms, tool: &str, asks_user: bool) -> Result<()> {
    if asks_user && tool != "orgtree_withdraw_ask" && rooms.attract_refusing() {
        crate::refuse!(Forbidden, "Attract mode is running, so questions to the user are refused; message the user on Hubchat instead (@net address from org.md)");
    }
    Ok(())
}

/// orgtree_ask / request_credits / request_scope / withdraw_ask.
#[logged]
async fn ask_tool(engine: &Arc<Engine>, caller: &Caller, name: &str, args: &Value) -> Result<Done> {
    use crate::domain::asks;
    let Some(org) = engine.orgs.by_id(caller.org_id) else {
        crate::refuse!(NotFound, "organization not open");
    };
    let a = asks::asker(engine, caller.org_id, caller.agent_id).await?;
    attract_gate(&org.rooms, name, a.may_ask_user)?;
    let text = match name {
        "orgtree_ask" => asks::ask(engine, &org, &a, args).await?,
        "orgtree_request_credits" => {
            let Some(n) = args["new_limit"].as_f64() else {
                crate::refuse!(BadRequest, "new_limit is the requested new total grant");
            };
            asks::request_credits(engine, &org, &a, n, args["reason"].as_str().unwrap_or("")).await?
        }
        "orgtree_request_scope" => {
            let items = args["items"].as_array().cloned().unwrap_or_default();
            asks::request_scope(engine, &org, &a, &items, args["reason"].as_str().unwrap_or("")).await?
        }
        _ => asks::withdraw(engine, &org, a.id).await?,
    };
    Done::text(text)
}

/// orgtree_present / orgtree_send_file.
#[logged]
async fn doc_tool(engine: &Arc<Engine>, caller: &Caller, name: &str, args: &Value) -> Result<Done> {
    use crate::domain::docs;
    let Some(org) = engine.orgs.by_id(caller.org_id) else {
        crate::refuse!(NotFound, "organization not open");
    };
    let p = docs::presenter(engine, &org, caller.agent_id).await?;
    let (text, card) = if name == "orgtree_present" {
        docs::present(engine, &org, &p, args).await?
    } else {
        docs::send_file(engine, &org, &p, args).await?
    };
    Ok(Done { text, card: Some(card), blocks: vec![] })
}

/// orgtree_watchdog.
/// Configure only the connection-notification flag; never coerce a missing
/// or malformed value into false. Resolution/authority remain runtime-owned.
#[nolog]
fn watchdog_configure_args(args: &Value) -> Result<(&str, Option<&str>)> {
    let Some(id) = args["id"].as_str().map(str::trim).filter(|s| !s.is_empty()) else {
        crate::refuse!(BadRequest, "configure needs the watchdog id (see list)");
    };
    // connection_messages is required unless project_delivery or a field to edit is given (the runtime refuses an empty configure too)
    let alone = args.get("project_delivery").is_none_or(Value::is_null) && !crate::runtime::watchdogs::configure_edits(args);
    let mode = crate::domain::watchdogs::connection_messages_arg(args, alone)?;
    Ok((id, mode))
}

/// `owner` is a create field (watchdog on behalf W1): other actions take the watchdog id.
#[nolog]
pub(crate) fn watchdog_owner_guard(args: &Value) -> Result<()> {
    if args.get("owner").is_some_and(|v| !v.is_null()) && args["action"].as_str().unwrap_or("") != "create" {
        crate::refuse!(BadRequest, "owner is a create field; other actions take the watchdog id (owner/id)");
    }
    Ok(())
}

#[cfg(test)]
mod watchdog_configure_tests {
    use super::*;

    #[test]
    fn connection_messages_configure_accepts_all_three_modes() {
        for mode in ["notice", "wake", "off"] {
            assert!(watchdog_configure_args(&json!({"id":"owner/dog","connection_messages":mode})).is_ok());
        }
        for value in [Value::Null, json!(true), json!(0), json!("silent"), json!([])] {
            assert!(watchdog_configure_args(&json!({"id":"dog","connection_messages":value})).is_err());
        }
        assert!(watchdog_configure_args(&json!({"id":"dog","connection_messages":"notice","notify_on_connect":false})).is_err());
    }

    #[test]
    fn watchdog_configure_accepts_true_false_and_qualified_handles() {
        for enabled in [true, false] {
            let args = json!({"id":" owner/dog ", "notify_on_connect":enabled});
            assert_eq!(watchdog_configure_args(&args).unwrap(), ("owner/dog", Some(if enabled { "notice" } else { "off" })));
        }
    }

    #[test]
    fn watchdog_configure_rejects_missing_or_non_boolean_flags() {
        assert!(watchdog_configure_args(&json!({"id":"dog"})).is_err());
        for value in [Value::Null, json!("true"), json!("false"), json!(0), json!(1), json!([]), json!({})] {
            assert!(watchdog_configure_args(&json!({"id":"dog","notify_on_connect":value})).is_err());
        }
    }

    /// CE21: the TOOL guard lets a configure that edits behaviour or target fields through (no connection_messages needed).
    #[test]
    fn watchdog_configure_accepts_edit_fields_without_connection_messages() {
        for args in [
            json!({"id":"worker/dog","target":"echo AFTER","pattern":"AFTER","interval_s":15}),
            json!({"id":"sock","hello":["hi"]}),
            json!({"id":"sock","pattern":"news"}),
            json!({"id":"dog","interval_s":30}),
            json!({"id":"dog","fire_actions":[]}),
            json!({"id":"dog","kind":"command"}),
        ] {
            let (id, mode) = watchdog_configure_args(&args).unwrap_or_else(|e| panic!("{args}: {e:#}"));
            assert_eq!(mode, None, "{args}");
            assert!(!id.is_empty());
        }
        // an edit may carry connection_messages too
        assert_eq!(watchdog_configure_args(&json!({"id":"sock","hello":["hi"],"connection_messages":"wake"})).unwrap(), ("sock", Some("wake")));
        // null edit fields do not count as edits
        assert!(watchdog_configure_args(&json!({"id":"dog","target":null})).is_err());
    }

    /// CE21: the guards that must stay: an empty configure and a bad id are still refused, an edit does not excuse them.
    #[test]
    fn watchdog_configure_edit_keeps_the_empty_and_id_guards() {
        assert!(watchdog_configure_args(&json!({"id":"dog"})).is_err(), "nothing to configure");
        for value in [Value::Null, json!(""), json!(" 	 "), json!(1), json!(false), json!([])] {
            assert!(watchdog_configure_args(&json!({"id":value,"target":"x"})).is_err());
        }
        assert!(watchdog_configure_args(&json!({"target":"x"})).is_err());
        // malformed connection_messages still refused alongside an edit
        assert!(watchdog_configure_args(&json!({"id":"dog","target":"x","connection_messages":"silent"})).is_err());
    }

    #[test]
    fn watchdog_configure_rejects_missing_blank_or_non_string_ids() {
        assert!(watchdog_configure_args(&json!({"notify_on_connect":false})).is_err());
        for value in [Value::Null, json!(""), json!(" \t "), json!(1), json!(false), json!([])] {
            assert!(watchdog_configure_args(&json!({"id":value,"notify_on_connect":true})).is_err());
        }
    }
}

// Inline fair_queue results contain full mail bodies.
#[nolog]
async fn dog_tool(engine: &Arc<Engine>, caller: &Caller, args: &Value) -> Result<Done> {
    use crate::runtime::watchdogs;
    watchdog_owner_guard(args)?;
    let action = args["action"].as_str().unwrap_or("");
    let v = match action {
        "create" => watchdogs::create(engine, caller.org_id, caller.agent_id, args).await?,
        "list" => watchdogs::list(engine, caller.agent_id, args).await?,
        "configure" => {
            let (id, _) = watchdog_configure_args(args)?;
            watchdogs::configure(engine, caller.org_id, Some(caller.agent_id), id, args).await?
        }
        "pause" | "resume" | "remove" => {
            let Some(id) = args["id"].as_str().map(str::trim).filter(|s| !s.is_empty()) else {
                crate::refuse!(BadRequest, "{action} needs the watchdog id (see list)");
            };
            watchdogs::act(engine, caller.org_id, Some(caller.agent_id), id, action, args["reason"].as_str()).await?
        }
        // write on a websocket dog's live connection (docs/rust-engine/websocket-watchdogs.md)
        "send" => {
            let Some(id) = args["id"].as_str().map(str::trim).filter(|s| !s.is_empty()) else {
                crate::refuse!(BadRequest, "send needs the websocket/MQTT watchdog's id (see list) and message; MQTT also needs topic");
            };
            watchdogs::send(engine, caller.org_id, Some(caller.agent_id), id, &args).await?
        }
        other => crate::refuse!(BadRequest, "action must be create, list, pause, resume, remove, send or configure (not {other:?})"),
    };
    if v["resolved"]==true {
        if let Some(items)=v["messages"].as_array() {
            return mailtools::inbox_read_done(&v,items,caller.agent_id,false);
        }
    }
    Done::json(&v)
}

/// orgtree_audience.
#[logged]
async fn audience_tool(engine: &Arc<Engine>, caller: &Caller, args: &Value) -> Result<Done> {
    use crate::domain::audiences;
    use crate::domain::ops::Actor;
    let Some(org) = engine.orgs.by_id(caller.org_id) else {
        crate::refuse!(NotFound, "organization not open");
    };
    let me = Actor::Agent { id: caller.agent_id, name: caller.name.clone() };
    let s = |k: &str| args[k].as_str().map(str::trim).filter(|v| !v.is_empty());
    let reason = s("reason").unwrap_or("");
    // thread links are not audiences (USER 2026-12-03 m3bdf028e3871, plan section 4.4): orgtree_thread is the only way to bind
    if ["target", "from"].iter().any(|k| s(*k).is_some_and(|v| v.trim_start_matches('@').starts_with("thread:"))) {
        crate::refuse!(BadRequest, "thread links are not audiences: use orgtree_thread (action=grant, revoke, request or deny, with peer=<@net:address> thread=<name> agent=<name>)");
    }
    let v = match args["action"].as_str().unwrap_or("") {
        "request" => {
            let Some(t) = s("target") else {
                crate::refuse!(BadRequest, "request needs a target: an agent, user, or extern");
            };
            audiences::request(engine, &org, (caller.agent_id, caller.name.as_str()), s("from"), t, reason).await?
        }
        "grant" => {
            let target = s("target");
            let grantee = match s("from").or(s("grantee")) {
                Some(g) => g,
                None if target.map(|t| matches!(audiences::party(Some(t)).as_str(), audiences::EXTERN | audiences::EXTERN_WEAK)).unwrap_or(false) => caller.name.as_str(),
                None => crate::refuse!(BadRequest, "grant needs from: the agent that receives the audience"),
            };
            audiences::grant(engine, &org, &me, grantee, target, reason).await?
        }
        "deny" => {
            let Some(r) = s("from") else {
                crate::refuse!(BadRequest, "deny needs from: the agent whose request you decline");
            };
            audiences::deny(engine, &org, &me, r, s("target")).await?
        }
        "revoke" => {
            let Some(g) = s("grantee").or(s("from")) else {
                crate::refuse!(BadRequest, "revoke needs grantee: who holds the audience");
            };
            audiences::revoke(engine, &org, &me, g, s("target")).await?
        }
        "forward" => crate::refuse!(
            Unprocessable,
            "requests no longer climb the chain: each goes straight to whom it names, who grants or denies it"
        ),
        other => crate::refuse!(BadRequest, "action must be request, grant, deny or revoke (not {other:?})"),
    };
    Done::json(&v)
}

/// orgtree_work.
#[logged]
async fn work_tool(engine: &Arc<Engine>, caller: &Caller, args: &Value) -> Result<Done> {
    use crate::domain::docket::Who;
    let Some(org) = engine.orgs.by_id(caller.org_id) else {
        crate::refuse!(NotFound, "organization not open");
    };
    let client = engine.db.get().await?;
    let m = me(&client, caller).await?;
    drop(client);
    let who = Who::Agent { id: m.id, name: m.name.clone(), generation: m.generation };
    work_with(engine, &org, &who, args).await
}

/// `orgtree_work` for a caller the docket already knows (an agent, or the
/// user through the standalone user MCP endpoint): the same actions, with
/// the docket's own access rules for that `Who`.
#[logged]
pub(crate) async fn work_with(engine: &Arc<Engine>, org: &Arc<crate::orgs::OrgHandle>, who: &crate::domain::docket::Who, args: &Value) -> Result<Done> {
    use crate::domain::docket;
    let action = args["action"].as_str().unwrap_or("").trim();
    let slug = args["slug"].as_str().or(args["id"].as_str()).map(str::trim).filter(|s| !s.is_empty());
    let need = || -> Result<&str> {
        match slug {
            Some(s) => Ok(s),
            None => crate::refuse!(BadRequest, "{action} needs `slug`: the item's readable name"),
        }
    };
    let list = |k: &str| -> Vec<String> {
        match &args[k] {
            Value::Array(a) => a.iter().filter_map(|x| x.as_str()).map(|s| s.trim().trim_start_matches('@').to_string()).filter(|s| !s.is_empty()).collect(),
            Value::String(s) => s.split(',').map(|x| x.trim().trim_start_matches('@').to_string()).filter(|x| !x.is_empty()).collect(),
            _ => Vec::new(),
        }
    };
    let run = async { Ok::<Value, anyhow::Error>(match action {
        "list" => docket::agent_list(engine, org, who, args).await?,
        "get" => docket::agent_get(engine, org, who, need()?, args).await?,
        "create" => docket::create(engine, org, who, args).await?,
        "update" => docket::update(engine, org, who, args).await?,
        "accept" => docket::complete(engine, org, who, need()?, args).await?,
        "assign" => {
            let Some(owner) = args["owner"].as_str().filter(|o| !o.trim().is_empty()) else {
                crate::refuse!(BadRequest, "assign needs `owner`: you or a subordinate");
            };
            docket::assign(engine, org, who, need()?, owner).await?
        }
        "handoff" => docket::handoff(engine, org, who, need()?, args["target"].as_str(), args["reason"].as_str().unwrap_or("")).await?,
        "participants" => docket::participants(engine, org, who, need()?, &list("add"), &list("remove")).await?,
        "evidence" => docket::evidence(engine, org, who, need()?, args).await?,
        "archive" | "supersede" | "move" => docket::arrange(engine, org, who, action, need()?, args).await?,
        "delete" => docket::delete(engine, org, who, need()?).await?,
        "addendum" | "review" | "verdict" | "candidate_verdict" | "integration_verdict" | "review_verdict" | "review_request"
        | "review_grant" | "review_grants" | "review_revoke" | "decision" | "receipt" | "rangediff" | "receipts" | "artifact"
        | "artifact_read" | "grant" | "revoke" | "finding" | "dispose" | "claim" | "verify" | "check" => crate::refuse!(
            Unprocessable,
            "`{action}` is not part of the docket any more: acceptance checks, review seats and verdicts, receipts, artifacts, findings, claims and addenda were removed. Record evidence notes, and use the review / approved / done statuses (a reviewer is named with `reviewer` on update)"
        ),
        other => crate::refuse!(BadRequest, "unknown docket action {other:?} (list, get, create, update, assign, handoff, participants, evidence, archive, supersede, move, delete)"),
    }) };
    let v = match run.await {
        Ok(v) => v,
        Err(e) => return Err(slug_hint(engine, org, who, slug, e).await),
    };
    Done::json(&v)
}

/// A slug that names no item gets the nearest one the caller may read
/// (USER 2026-10-27, proposal G); every other refusal passes through.
#[logged]
async fn slug_hint(engine: &Arc<Engine>, org: &Arc<crate::orgs::OrgHandle>, who: &crate::domain::docket::Who, slug: Option<&str>, e: anyhow::Error) -> anyhow::Error {
    use crate::domain::UserError;
    let missing = match (slug, e.downcast_ref::<UserError>()) {
        (Some(slug), Some(UserError::NotFound(msg))) if msg.starts_with("no docket item named") => Some((slug, msg.clone())),
        _ => None,
    };
    let Some((slug, msg)) = missing else { return e };
    match crate::domain::docket::closest_readable_slug(engine, org, who, slug).await {
        Ok(Some(near)) => anyhow::Error::new(UserError::NotFound(format!("{msg}; did you mean {near} ({})?", crate::domain::docket::item_ref(&org.slug, &near)))),
        _ => e,
    }
}

#[cfg(test)]
mod attract_gate_tests {
    use super::*;
    use crate::feed::rooms::{Member, Rooms};

    fn running() -> Rooms {
        let rooms = Rooms::default();
        let (tx, _rx) = tokio::sync::mpsc::channel(1);
        rooms.join_org(Member { id: 1, out: tx });
        rooms.set_attract(1, Some(true));
        rooms
    }

    #[test]
    fn questions_to_the_user_are_refused_while_attract_runs() {
        let rooms = running();
        for tool in ["orgtree_ask", "orgtree_request_credits", "orgtree_request_scope"] {
            let e = attract_gate(&rooms, tool, true).unwrap_err();
            let m = e.to_string();
            assert!(matches!(e.downcast_ref::<crate::domain::UserError>(), Some(crate::domain::UserError::Forbidden(_))), "{tool}");
            assert!(m.contains("Attract mode is running, so questions to the user are refused"), "{m}");
            assert!(m.contains("message the user on Hubchat instead (@net address from org.md)"), "{m}");
        }
    }

    #[test]
    fn attract_gate_leaves_everything_else_alone() {
        let rooms = running();
        assert!(attract_gate(&rooms, "orgtree_withdraw_ask", true).is_ok(), "withdrawing an open question is not a new question");
        assert!(attract_gate(&rooms, "orgtree_ask", false).is_ok(), "a question routed to the superior is not user-facing");
        assert!(attract_gate(&Rooms::default(), "orgtree_ask", true).is_ok(), "attract stopped");
        let off = Rooms::default();
        let (tx, _rx) = tokio::sync::mpsc::channel(1);
        off.join_org(Member { id: 1, out: tx });
        off.set_attract(1, Some(false));
        assert!(attract_gate(&off, "orgtree_ask", true).is_ok(), "setting off");
    }
}
