//! orgtree_context_inspect: read an agent's starting context, attributed
//! (USER 2026-11-29 18:55:26Z m1774e8cba50e; design answers 19:01Z). Self
//! and descendants only, the read_transcript rule; projects have no context.
//! The assembly is the agent actor's (`runtime::context_inspect`); this tool
//! checks the arguments and access and pages the result.

use std::sync::Arc;

use anyhow::{anyhow, Result};
use serde_json::{json, Value};

use super::{downward, me, target, Done};
use crate::engine::Engine;
use crate::runtime::context_inspect::{self as ci};
use crate::runtime::{self, AgentMsg, Caller};

const KEYS: &[&str] = &["node", "view", "part", "segment", "chunk", "cursor", "limit", "text"];
const LIMIT_DEFAULT: usize = 200;
const LIMIT_MAX: usize = 500;
/// with text=true a page carries at most this many segments
const TEXT_LIMIT_MAX: usize = 20;

/// The parsed request. Every refusal names the field.
#[derive(Debug, PartialEq)]
pub struct Ask {
    pub node: Option<String>,
    pub last_sent: bool,
    pub part: Option<String>,
    pub segment: Option<String>,
    pub chunk: usize,
    pub offset: usize,
    pub limit: usize,
    pub text: bool,
}

#[nolog]
pub fn parse(args: &Value) -> Result<Ask> {
    let Some(obj) = args.as_object() else { crate::refuse!(BadRequest, "arguments must be an object") };
    if let Some(k) = obj.keys().find(|k| !KEYS.contains(&k.as_str())) {
        crate::refuse!(BadRequest, "unknown argument {k}; orgtree_context_inspect takes {}", KEYS.join(", "));
    }
    let s = |k: &str| -> Result<Option<String>> {
        match &args[k] {
            Value::Null => Ok(None),
            Value::String(v) if !v.trim().is_empty() => Ok(Some(v.trim().to_string())),
            _ => crate::refuse!(BadRequest, "{k} must be a non-empty string"),
        }
    };
    let n = |k: &str| -> Result<Option<usize>> {
        match &args[k] {
            Value::Null => Ok(None),
            v => v.as_u64().map(|x| Some(x as usize)).ok_or_else(|| crate::domain::user_err(
                crate::domain::UserError::BadRequest, &format!("{k} must be a whole number of 0 or more"))),
        }
    };
    let last_sent = match s("view")?.as_deref() {
        None | Some("now") => false,
        Some("last_sent") => true,
        Some(v) => crate::refuse!(BadRequest, "view must be now or last_sent, not {v}"),
    };
    let part = s("part")?;
    if let Some(p) = &part {
        if !ci::PARTS.contains(&p.as_str()) { crate::refuse!(BadRequest, "part must be one of {}", ci::PARTS.join(", ")); }
    }
    let text = match &args["text"] { Value::Null => false, Value::Bool(b) => *b, _ => crate::refuse!(BadRequest, "text must be true or false") };
    let segment = s("segment")?;
    if segment.is_some() && (text || args.get("cursor").is_some() || args.get("limit").is_some()) {
        crate::refuse!(BadRequest, "segment reads one segment (with chunk); cursor, limit and text page the index");
    }
    if segment.is_none() && args.get("chunk").is_some() { crate::refuse!(BadRequest, "chunk needs segment"); }
    let offset = match s("cursor")? {
        None => 0,
        Some(c) => c.parse::<usize>().map_err(|_| crate::domain::user_err(crate::domain::UserError::BadRequest, "cursor must be a next_cursor this tool returned"))?,
    };
    let max = if text { TEXT_LIMIT_MAX } else { LIMIT_MAX };
    let limit = n("limit")?.unwrap_or(if text { TEXT_LIMIT_MAX } else { LIMIT_DEFAULT });
    if limit == 0 || limit > max { crate::refuse!(BadRequest, "limit must be 1 to {max}{}", if text { " with text=true" } else { "" }); }
    Ok(Ask { node: s("node")?, last_sent, part, segment, chunk: n("chunk")?.unwrap_or(0), offset, limit, text })
}

/// Shape one page (or one segment) of the actor's full result.
#[nolog]
pub fn page(full: &Value, ask: &Ask) -> Result<Value> {
    let items: Vec<&Value> = full["items"].as_array().map(|a| a.iter().collect()).unwrap_or_default();
    if let Some(id) = &ask.segment {
        let Some(item) = items.iter().find(|i| i["id"] == id.as_str()) else {
            crate::refuse!(NotFound, "no segment {id} in this view; read the index for the ids");
        };
        let text: Vec<char> = item["text"].as_str().unwrap_or("").chars().collect();
        let chunks = text.len().div_ceil(ci::CHUNK_CHARS).max(1);
        if ask.chunk >= chunks { crate::refuse!(BadRequest, "chunk must be below {chunks} for segment {id}"); }
        let body: String = text.iter().skip(ask.chunk * ci::CHUNK_CHARS).take(ci::CHUNK_CHARS).collect();
        let mut meta = (*item).clone();
        if let Some(o) = meta.as_object_mut() { o.remove("text"); }
        return Ok(json!({"segment": meta, "chunk": ask.chunk, "chunks": chunks, "text": body}));
    }
    let chosen: Vec<&Value> = items.into_iter().filter(|i| ask.part.as_deref().is_none_or(|p| i["part"] == p)).collect();
    let rows: Vec<Value> = chosen.iter().skip(ask.offset).take(ask.limit).map(|i| {
        let mut v = (*i).clone();
        if !ask.text { if let Some(o) = v.as_object_mut() { o.remove("text"); } }
        v
    }).collect();
    let next = (ask.offset + rows.len() < chosen.len()).then(|| (ask.offset + rows.len()).to_string());
    let mut out = json!({
        "view": if ask.last_sent { "last_sent" } else { "now" },
        "harness": full["harness"], "provider": full["provider"], "model": full["model"], "tier": full["tier"],
        "session_id": full["session_id"], "generation": full["generation"],
        "exact": full["exact"], "legend": ci::legend(), "totals": full["totals"], "duplicates": full["duplicates"],
        "segments": rows, "next_cursor": next, "segment_count": chosen.len(),
        "notes": [
            "approx_tokens is characters/4, not a provider count",
            "visible=false: the text is the harness's own, or not exactly what the model is shown; note says which",
            "read one segment's full text with segment=<id> (chunk=N for long ones)",
        ],
    });
    if ask.offset == 0 && !ask.last_sent { out["instruction_files"] = full["manifest"].clone(); }
    if ask.last_sent { out["last_sent"] = full["last_sent"].clone(); }
    Ok(out)
}

#[nolog] // the result carries private prompt and notes text
pub async fn run(engine: &Arc<Engine>, caller: &Caller, args: &Value) -> Result<Done> {
    let ask = parse(args)?;
    let client = engine.db.get().await?;
    let me = me(&client, caller).await?;
    let t = target(&client, me.org_id, ask.node.as_deref().unwrap_or(&me.name)).await?;
    if t.kind == crate::domain::projects::KIND {
        crate::refuse!(BadRequest, "{} is a project: it runs no turns and has no starting context", t.name);
    }
    if t.id != me.id { downward(&client, &me, &t, "inspect the starting context of").await?; }
    if t.state != "live" {
        crate::refuse!(BadRequest, "{} is {}: it has no next launch to inspect; read its transcript instead", t.name, t.state);
    }
    drop(client);
    let (tx, rx) = tokio::sync::oneshot::channel();
    if !runtime::actor(engine, me.org_id, t.id).send(AgentMsg::Context { last_sent: ask.last_sent, reply: tx }) {
        return Err(anyhow!("{}'s runtime is stopping; its starting context is unavailable", t.name));
    }
    let full = tokio::time::timeout(std::time::Duration::from_secs(60), rx).await
        .map_err(|_| anyhow!("{}'s runtime did not answer in time", t.name))?
        .map_err(|_| anyhow!("{}'s runtime stopped before answering", t.name))??;
    let mut out = page(&full, &ask)?;
    out["node"] = json!(t.name);
    out["access"] = if t.id == me.id { json!({"via": "self"}) } else { json!({"via": "chart", "note": format!("{} is your descendant", t.name)}) };
    Done::json(&out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn full() -> Value {
        let items: Vec<Value> = (1..=5).map(|n| json!({"id": format!("sp.{n}"), "part": "system_prompt", "text": "x".repeat(n * 10)}))
            .chain([json!({"id": "tool.1", "part": "tools", "text": "y".repeat(ci::CHUNK_CHARS + 3)})]).collect();
        json!({"items": items, "exact": true, "totals": {}, "duplicates": [], "manifest": [], "last_sent": {"files": []}})
    }

    #[test]
    fn arguments_are_checked_by_name() {
        let ok = parse(&json!({})).unwrap();
        assert_eq!((ok.node, ok.last_sent, ok.limit, ok.text), (None, false, LIMIT_DEFAULT, false));
        assert!(parse(&json!({"view": "last_sent"})).unwrap().last_sent);
        for (bad, says) in [
            (json!({"view": "then"}), "view must be now or last_sent"),
            (json!({"part": "mail"}), "part must be one of system_prompt, tools, envelope"),
            (json!({"nodes": ["a"]}), "unknown argument nodes"),
            (json!({"segment": "sp.1", "text": true}), "segment reads one segment"),
            (json!({"chunk": 1}), "chunk needs segment"),
            (json!({"text": true, "limit": 21}), "limit must be 1 to 20 with text=true"),
            (json!({"limit": 0}), "limit must be 1 to 500"),
            (json!({"cursor": "x"}), "cursor must be a next_cursor"),
            (json!({"node": ""}), "node must be a non-empty string"),
        ] {
            let e = format!("{:#}", parse(&bad).unwrap_err());
            assert!(e.contains(says), "{bad}: {e}");
        }
    }

    #[test]
    fn the_index_pages_without_text_and_a_segment_reads_in_chunks() {
        let ask = parse(&json!({"limit": 2})).unwrap();
        let p = page(&full(), &ask).unwrap();
        assert_eq!(p["segments"].as_array().unwrap().len(), 2);
        assert!(p["segments"][0].get("text").is_none(), "the index carries no text");
        assert_eq!(p["next_cursor"], "2");
        assert_eq!(p["segment_count"], 6);
        let p2 = page(&full(), &parse(&json!({"limit": 2, "cursor": "4"})).unwrap()).unwrap();
        assert_eq!(p2["segments"][1]["id"], "tool.1");
        assert!(p2["next_cursor"].is_null());
        let tools = page(&full(), &parse(&json!({"part": "tools", "text": true})).unwrap()).unwrap();
        assert_eq!(tools["segments"].as_array().unwrap().len(), 1);
        assert!(tools["segments"][0]["text"].as_str().is_some());
        let s = page(&full(), &parse(&json!({"segment": "tool.1", "chunk": 1})).unwrap()).unwrap();
        assert_eq!((s["chunks"].as_u64(), s["text"].as_str().map(str::len)), (Some(2), Some(3)));
        assert!(s["segment"].get("text").is_none());
        assert!(format!("{:#}", page(&full(), &parse(&json!({"segment": "tool.1", "chunk": 2})).unwrap()).unwrap_err()).contains("chunk must be below 2"));
        assert!(format!("{:#}", page(&full(), &parse(&json!({"segment": "env.9"})).unwrap()).unwrap_err()).contains("no segment env.9"));
        assert!(page(&full(), &parse(&json!({"view": "last_sent"})).unwrap()).unwrap()["last_sent"].is_object());
    }
}
