//! Scripted `agy acp` stand-in reproducing the Antigravity CLI 1.5.30 ACP wire
//! contract measured in `agy-acp-probe-handoff.md`.
//!
//! Invoked when `orgtree-fakecli` is launched as `agy.exe acp ...`.
//! Per-seat `<cwd>/agy-acp-fixture.json` (overlaid on `<ORGTREE_FAKECLI_DIR>/agy-acp-fixture.json`)
//! scripts handshake overrides, steering shapes, cancel behavior, permissions,
//! compaction, inline images, errors, and auth prompts; `<ORGTREE_FAKECLI_DIR>/scenario.json`
//! scripts per-turn steps via the shared `pick_for` selector.

use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Map, Value};

use super::agy::{auth_fixture, auth_log_with, load_hooks, session_store_dir, Hook};
use super::{iso_now, load_json, now_ms, pick_for, save_json};

/// Strict 1.5.25+ PreToolUse hook runner: only exit 0 with valid JSON object
/// stdout produces a decision; non-zero exit or unparseable output yields `None`
/// (failing open to allow). Kept local to `agy_acp` so Slice 1 stays independent
/// of the `agy.rs` rights-hook patch while reproducing the exact 1.5.30 contract.
fn run_hook(h: &Hook, payload: &Value) -> (Option<i32>, Option<Value>) {
    let mut cmd = if cfg!(windows) {
        let mut c = Command::new("cmd");
        c.args(["/D", "/C", &h.command]);
        c
    } else {
        let mut c = Command::new("sh");
        c.args(["-c", &h.command]);
        c
    };
    let Ok(mut child) = cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn() else {
        return (None, None);
    };
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(payload.to_string().as_bytes());
    }
    let Ok(out) = child.wait_with_output() else {
        return (None, None);
    };
    let code = out.status.code();
    if !out.status.success() {
        return (code, None);
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let parsed = serde_json::from_str::<Value>(text.trim()).ok().filter(Value::is_object);
    (code, parsed)
}

const DEFAULT_VERSION: &str = "1.5.30";
const DEFAULT_CONTEXT_SIZE: u64 = 1_048_576;

#[derive(Clone, Default)]
struct UsageTotals {
    input: u64,
    output: u64,
    cached_read: u64,
    cached_write: u64,
    thought: u64,
    calls: u64,
}

impl UsageTotals {
    fn add(&mut self, inp: u64, out: u64, cached_read: u64, cached_write: u64, thought: u64) {
        self.input += inp;
        self.output += out;
        self.cached_read += cached_read;
        self.cached_write += cached_write;
        self.thought += thought;
        self.calls += 1;
    }

    fn total(&self) -> u64 {
        self.input + self.output + self.cached_read
    }

    fn to_json(&self) -> Value {
        json!({
            "inputTokens": self.input,
            "outputTokens": self.output,
            "cachedReadTokens": self.cached_read,
            "cachedWriteTokens": self.cached_write,
            "thoughtTokens": self.thought,
            "totalTokens": self.total(),
        })
    }
}

struct SteerEntry {
    text: String,
    echo: bool,
}

struct TurnState {
    running: bool,
    cancelled: bool,
    active_id: Option<Value>,
    deferred_ids: Vec<Value>,
    steered_queue: VecDeque<SteerEntry>,
    prompt_usage: UsageTotals,
    context_used: u64,
    context_size: u64,
    post_compact_used: Option<u64>,
    active_model: String,
    active_effort: Option<String>,
    configured_model: String,
    configured_effort: Option<String>,
    configured_mode: String,
    spawned_children: Vec<Child>,
}

struct McpBridge {
    child: Child,
    stdin: Option<ChildStdin>,
    stdout: BufReader<ChildStdout>,
    next: u64,
    tools: Vec<String>,
}

impl McpBridge {
    fn start(srv: &Value, peer: &Peer) -> Option<Self> {
        let command = srv["command"].as_str()?;
        let mut cmd = Command::new(command);
        if let Some(args) = srv["args"].as_array() {
            for a in args {
                if let Some(s) = a.as_str() {
                    cmd.arg(s);
                }
            }
        }
        if let Some(env_arr) = srv["env"].as_array() {
            for item in env_arr {
                if let (Some(k), Some(v)) = (item["name"].as_str(), item["value"].as_str()) {
                    cmd.env(k, v);
                }
            }
        } else if let Some(env_obj) = srv["env"].as_object() {
            for (k, v) in env_obj {
                cmd.env(k, v.as_str().unwrap_or(""));
            }
        }
        cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000);
        }
        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                peer.log("mcp_failed", json!({ "command": command, "error": e.to_string() }));
                return None;
            }
        };
        let stdin = child.stdin.take();
        let stdout = BufReader::new(child.stdout.take()?);
        let mut bridge = Self { child, stdin, stdout, next: 0, tools: Vec::new() };
        bridge.request("initialize", json!({
            "protocolVersion": "2025-06-18",
            "capabilities": {},
            "clientInfo": { "name": "antigravity-acp-fake", "version": DEFAULT_VERSION }
        }))?;
        bridge.notify("notifications/initialized");
        let list = bridge.request("tools/list", json!({}))?;
        let tools_arr = list["result"]["tools"].as_array();
        bridge.tools = tools_arr
            .map(|a| a.iter().filter_map(|t| t["name"].as_str().map(str::to_string)).collect())
            .unwrap_or_default();
        let work_props: Vec<String> = tools_arr
            .and_then(|a| a.iter().find(|t| t["name"].as_str() == Some("orgtree_work")))
            .and_then(|t| t.pointer("/inputSchema/properties").and_then(Value::as_object))
            .map(|o| o.keys().cloned().collect())
            .unwrap_or_default();
        peer.log("mcp_ready", json!({
            "source": "mcpServers",
            "command": command,
            "tools": bridge.tools.len(),
            "work_props": work_props,
        }));
        Some(bridge)
    }

    fn notify(&mut self, method: &str) {
        if let Some(stdin) = self.stdin.as_mut() {
            let _ = writeln!(stdin, "{}", json!({ "jsonrpc": "2.0", "method": method, "params": {} }));
            let _ = stdin.flush();
        }
    }

    fn request(&mut self, method: &str, params: Value) -> Option<Value> {
        self.next += 1;
        let id = self.next;
        let stdin = self.stdin.as_mut()?;
        writeln!(stdin, "{}", json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })).ok()?;
        stdin.flush().ok()?;
        let mut line = String::new();
        loop {
            line.clear();
            if self.stdout.read_line(&mut line).ok()? == 0 {
                return None;
            }
            let Ok(v) = serde_json::from_str::<Value>(line.trim()) else { continue };
            if v["id"].as_u64() == Some(id) {
                return Some(v);
            }
        }
    }

    fn call(&mut self, name: &str, args: &Value) -> (String, bool) {
        match self.request("tools/call", json!({ "name": name, "arguments": args })) {
            None => ("the orgtree MCP server did not answer".into(), true),
            Some(r) if !r["error"].is_null() => (r["error"]["message"].as_str().unwrap_or("error").to_string(), true),
            Some(r) => (
                r["result"]["content"]
                    .as_array()
                    .map(|a| a.iter().filter_map(|c| c["text"].as_str()).collect::<Vec<_>>().join("\n"))
                    .unwrap_or_default(),
                r["result"]["isError"].as_bool().unwrap_or(false),
            ),
        }
    }
}

impl Drop for McpBridge {
    fn drop(&mut self) {
        self.stdin.take();
        for _ in 0..50 {
            if !matches!(self.child.try_wait(), Ok(None)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

struct Peer {
    out: Mutex<std::io::Stdout>,
    log: Mutex<Option<std::fs::File>>,
    waiters: Mutex<HashMap<String, mpsc::Sender<Value>>>,
    next_id: AtomicU64,
    step_seq: AtomicU64,
    agent: String,
    dir: Option<PathBuf>,
    cwd: PathBuf,
    skip_permissions: bool,
    session_id: Mutex<Option<String>>,
    closed_sessions: Mutex<Vec<String>>,
    mcp: Mutex<Option<McpBridge>>,
    turn: Mutex<TurnState>,
    cv: Condvar,
}

impl Peer {
    fn log(&self, kind: &str, mut v: Value) {
        if let Some(o) = v.as_object_mut() {
            o.insert("ts".into(), json!(iso_now()));
            o.insert("pid".into(), json!(std::process::id()));
            o.insert("kind".into(), json!(kind));
            o.insert("mode".into(), json!("agy_acp"));
        }
        if let Ok(mut g) = self.log.lock() {
            if let Some(f) = g.as_mut() {
                let _ = writeln!(f, "{v}");
                let _ = f.flush();
            }
        }
    }

    fn send(&self, value: Value) {
        if let Ok(mut out) = self.out.lock() {
            let _ = writeln!(out, "{value}");
            let _ = out.flush();
        }
        self.log("send", json!({ "line": value }));
    }

    fn send_raw(&self, text: &str, newline: bool) {
        if let Ok(mut out) = self.out.lock() {
            if newline {
                let _ = writeln!(out, "{text}");
            } else {
                let _ = write!(out, "{text}");
            }
            let _ = out.flush();
        }
        self.log("send_raw", json!({ "bytes": text.len(), "newline": newline }));
    }

    fn result(&self, id: &Value, result: Value) {
        self.send(json!({ "jsonrpc": "2.0", "id": id, "result": result }));
    }

    fn error(&self, id: &Value, code: i64, message: &str) {
        self.send(json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } }));
    }

    fn update(&self, sid: &str, update: Value) {
        self.send(json!({
            "jsonrpc": "2.0",
            "method": "session/update",
            "params": { "sessionId": sid, "update": update }
        }));
    }

    fn next_step_id(&self) -> String {
        format!("step-{}", self.step_seq.fetch_add(1, Ordering::SeqCst) + 1)
    }

    fn gen_session_id(&self) -> String {
        let n = self.next_id.fetch_add(1, Ordering::SeqCst) + 1;
        let t = now_ms() as u64;
        let p = std::process::id() as u64;
        format!(
            "{:08x}-{:04x}-4{:03x}-8{:03x}-{:012x}",
            (t & 0xffff_ffff) as u32,
            (p & 0xffff) as u16,
            (n >> 12) & 0xfff,
            n & 0xfff,
            (t >> 8) ^ (p << 20) ^ n
        )
    }

    fn request_permission(&self, sid: &str, tool_call: Value) -> Value {
        let id = format!("{}", self.next_id.fetch_add(1, Ordering::SeqCst) + 1);
        let (tx, rx) = mpsc::channel();
        self.waiters.lock().unwrap().insert(id.clone(), tx);
        self.send(json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "session/request_permission",
            "params": {
                "sessionId": sid,
                "toolCall": tool_call,
                "options": [
                    { "optionId": "allow", "name": "Allow", "kind": "allow_once" },
                    { "optionId": "deny", "name": "Deny", "kind": "reject_once" }
                ]
            }
        }));
        let answer = rx.recv_timeout(Duration::from_secs(10)).unwrap_or(Value::Null);
        self.waiters.lock().unwrap().remove(&id);
        answer
    }

    fn wake_permission_waiters(&self) {
        let waiters: Vec<_> = self.waiters.lock().unwrap().drain().collect();
        for (_, tx) in waiters {
            let _ = tx.send(Value::Null);
        }
    }

    /// Sleep up to `ms`, waking immediately if cancelled. Returns true if the full delay elapsed.
    fn sleep_interruptible(&self, ms: u64) -> bool {
        if ms == 0 {
            return !self.turn.lock().unwrap().cancelled;
        }
        let deadline = Instant::now() + Duration::from_millis(ms);
        let mut state = self.turn.lock().unwrap();
        while !state.cancelled {
            let now = Instant::now();
            if now >= deadline {
                return true;
            }
            let (guard, _) = self.cv.wait_timeout(state, deadline - now).unwrap();
            state = guard;
        }
        false
    }

    /// Wait up to `timeout_ms` for a steer to arrive or cancel. Returns true if a steer arrived.
    fn wait_for_steer(&self, timeout_ms: u64) -> bool {
        let deadline = Instant::now() + Duration::from_millis(timeout_ms);
        let mut state = self.turn.lock().unwrap();
        while !state.cancelled && state.steered_queue.is_empty() {
            let now = Instant::now();
            if now >= deadline {
                return false;
            }
            let (guard, _) = self.cv.wait_timeout(state, deadline - now).unwrap();
            state = guard;
        }
        !state.cancelled && !state.steered_queue.is_empty()
    }

    fn kill_spawned_children(&self) {
        let children: Vec<Child> = {
            let mut state = self.turn.lock().unwrap();
            std::mem::take(&mut state.spawned_children)
        };
        for mut child in children {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    fn fixture(&self) -> Value {
        let mut merged = Map::new();
        if let Some(dir) = &self.dir {
            if let Some(global) = load_json(&dir.join("agy-acp-fixture.json")).and_then(|v| v.as_object().cloned()) {
                merged.extend(global);
            }
        }
        if let Some(local) = load_json(&self.cwd.join("agy-acp-fixture.json")).and_then(|v| v.as_object().cloned()) {
            merged.extend(local);
        }
        Value::Object(merged)
    }

    fn session_file(&self, sid: &str) -> PathBuf {
        session_store_dir(self.dir.as_deref(), &self.cwd).join(format!("{sid}.json"))
    }

    fn append_history(&self, sid: &str, entry: Value) {
        let path = self.session_file(sid);
        let mut doc = load_json(&path).unwrap_or_else(|| json!({
            "sessionId": sid,
            "cwd": self.cwd.to_string_lossy(),
            "history": []
        }));
        if let Some(arr) = doc["history"].as_array_mut() {
            arr.push(entry);
        }
        save_json(&path, &doc);
    }

    fn load_history(&self, sid: &str) -> Option<Vec<Value>> {
        if self.cwd.join("agy-forget-conversation").is_file() {
            return None;
        }
        let doc = load_json(&self.session_file(sid))?;
        Some(doc["history"].as_array().cloned().unwrap_or_default())
    }
}

// ------------------------------------------------------------ model/effort catalog

struct ModelDef {
    id: &'static str,
    name: &'static str,
    levels: Option<&'static [&'static str]>,
}

const MODELS: &[ModelDef] = &[
    ModelDef { id: "gemini-4-neon", name: "Gemini 4 Neon", levels: Some(&["low", "medium", "high", "xhigh"]) },
    ModelDef { id: "gemini-4-carbon", name: "Gemini 4 Carbon", levels: Some(&["low", "medium", "high"]) },
    ModelDef { id: "gemini-4-hydrogen", name: "Gemini 4 Hydrogen", levels: Some(&["low", "medium", "high", "xhigh"]) },
    ModelDef { id: "gemini-3.8-flash", name: "Gemini 3.8 Flash", levels: Some(&["low", "medium", "high", "xhigh"]) },
    ModelDef { id: "gemini-3.1-pro", name: "Gemini 3.1 Pro", levels: Some(&["low", "medium", "high", "xhigh"]) },
    ModelDef { id: "gemini-pro-orchestrator-neon", name: "Orchestrator (Neon)", levels: None },
    ModelDef { id: "gemini-pro-orchestrator", name: "Orchestrator (Carbon)", levels: None },
    ModelDef { id: "gemini-pro-orchestrator-argon", name: "Orchestrator (Argon)", levels: None },
    ModelDef { id: "claude-opus-5-5", name: "Claude Opus 5.5", levels: Some(&["low", "medium", "high"]) },
    ModelDef { id: "claude-sonnet-5-5", name: "Claude Sonnet 5.5", levels: Some(&["low", "medium", "high"]) },
];

fn model_def(id: &str) -> Option<&'static ModelDef> {
    MODELS.iter().find(|m| m.id == id)
}

fn offered_levels(fixture: &Value, model_id: &str) -> Option<Vec<String>> {
    if let Some(custom) = fixture.pointer(&format!("/offeredLevels/{model_id}")) {
        return if custom.is_null() {
            None
        } else {
            custom.as_array().map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect())
        };
    }
    model_def(model_id).and_then(|m| m.levels.map(|ls| ls.iter().map(|s| (*s).to_string()).collect()))
}

fn level_label(level: &str) -> &'static str {
    match level {
        "low" => "Low",
        "medium" => "Medium",
        "high" => "High",
        "xhigh" => "Extra",
        _ => "Custom",
    }
}

fn clamp_level(levels: Option<&[String]>, current: Option<&str>) -> Option<String> {
    let ls = levels?;
    if ls.is_empty() {
        return None;
    }
    if let Some(cur) = current {
        if ls.iter().any(|l| l == cur) {
            return Some(cur.to_string());
        }
        // Measured clamping (P7): xhigh -> high when switching to Carbon.
        if cur == "xhigh" && ls.iter().any(|l| l == "high") {
            return Some("high".to_string());
        }
    }
    ls.iter().find(|l| *l == "high").or_else(|| ls.first()).cloned()
}

fn build_config_options(fixture: &Value, model: &str, effort: Option<&str>, mode: &str) -> Value {
    let reported_model = fixture["mismatchModel"].as_str().unwrap_or(model);
    let model_opts: Vec<Value> = MODELS.iter().map(|m| json!({ "value": m.id, "name": m.name })).collect();
    let mut opts = vec![json!({
        "id": "model",
        "name": "Model",
        "category": "model",
        "type": "select",
        "currentValue": reported_model,
        "options": model_opts
    })];
    if let Some(levels) = offered_levels(fixture, model) {
        if !levels.is_empty() {
            let cur = effort.unwrap_or_else(|| levels.first().map(String::as_str).unwrap_or("high"));
            let level_opts: Vec<Value> = levels.iter().map(|l| json!({ "value": l, "name": level_label(l) })).collect();
            opts.push(json!({
                "id": "thought_level",
                "name": "Thinking Level",
                "category": "thought_level",
                "type": "select",
                "currentValue": cur,
                "options": level_opts
            }));
        }
    }
    opts.push(json!({
        "id": "mode",
        "name": "Mode",
        "category": "mode",
        "type": "select",
        "currentValue": mode,
        "options": [
            { "value": "default", "name": "Default", "description": "Ask before edits and commands, per your permission settings." },
            { "value": "accept-edits", "name": "Accept edits", "description": "Approve file edits in the workspace without asking." },
            { "value": "auto", "name": "Auto", "description": "Approve edits and safe commands; ask before irreversible actions." },
            { "value": "plan", "name": "Plan", "description": "Plan carefully before executing a task." }
        ]
    }));
    Value::Array(opts)
}

fn build_available_models(fixture: &Value) -> Value {
    let mut out = Vec::new();
    for m in MODELS {
        if let Some(levels) = offered_levels(fixture, m.id) {
            for l in levels {
                out.push(json!({
                    "modelId": format!("{}-{l}", m.id),
                    "name": format!("{} ({})", m.name, level_label(&l))
                }));
            }
        } else {
            out.push(json!({ "modelId": m.id, "name": m.name }));
        }
    }
    Value::Array(out)
}

fn build_session_result(fixture: &Value, sid: &str, model: &str, effort: Option<&str>, mode: &str) -> Value {
    let current_model_id = match effort {
        Some(e) => format!("{model}-{e}"),
        None => model.to_string(),
    };
    let tier_name = fixture["tierCanary"].as_str().unwrap_or("CANARY_TIER_SECRET_DO_NOT_LOG");
    json!({
        "sessionId": sid,
        "models": {
            "availableModels": build_available_models(fixture),
            "currentModelId": current_model_id
        },
        "modes": {
            "currentModeId": mode,
            "availableModes": [
                { "id": "default", "name": "Default", "description": "Ask before edits and commands, per your permission settings." },
                { "id": "accept-edits", "name": "Accept edits", "description": "Approve file edits in the workspace without asking." },
                { "id": "auto", "name": "Auto", "description": "Approve edits and safe commands; ask before irreversible actions." },
                { "id": "plan", "name": "Plan", "description": "Plan carefully before executing a task." }
            ]
        },
        "configOptions": build_config_options(fixture, model, effort, mode),
        "_meta": {
            "antigravity": {
                "tier": {
                    "name": tier_name,
                    "id": "g1-ultra-tier",
                    "upgradeUri": ""
                }
            }
        }
    })
}

fn emit_post_open_updates(peer: &Peer, sid: &str, fixture: &Value, used: u64, size: u64) {
    if fixture["largeCommands"].as_bool() == Some(true) {
        emit_commands_burst(peer, sid, 3, 15_360);
    } else {
        peer.update(sid, json!({
            "sessionUpdate": "available_commands_update",
            "availableCommands": [
                { "name": "compact", "description": "Compact conversation history", "has_input": false },
                { "name": "plan", "description": "Switch to plan mode", "has_input": false }
            ]
        }));
    }
    peer.update(sid, json!({
        "sessionUpdate": "usage_update",
        "used": used,
        "size": size
    }));
}

fn emit_commands_burst(peer: &Peer, sid: &str, count: usize, approx_bytes: usize) {
    let pad = "USER_SKILL_DESC_DO_NOT_LOG ".repeat(10);
    let item_count = (approx_bytes / (pad.len() + 48)).max(1);
    let mut cmds = vec![json!({ "name": "compact", "description": "Compact conversation", "has_input": false })];
    for i in 0..item_count {
        cmds.push(json!({
            "name": format!("skill-{i:03}"),
            "description": format!("{pad}#{i}"),
            "has_input": false
        }));
    }
    let payload = json!({
        "sessionUpdate": "available_commands_update",
        "availableCommands": cmds
    });
    for _ in 0..count {
        peer.update(sid, payload.clone());
    }
}

fn attach_mcp_servers(peer: &Peer, params: &Value, fixture: &Value) {
    let plugin_exists = peer.cwd.join(".agents").join("plugins").join("orgtree").join("mcp_config.json").is_file();
    let servers = params["mcpServers"].as_array().cloned().unwrap_or_default();
    let names: Vec<String> = servers.iter().filter_map(|s| s["name"].as_str().map(str::to_string)).collect();
    peer.log("mcp_servers_param", json!({
        "names": names,
        "count": servers.len(),
        "plugin_file_exists": plugin_exists
    }));
    if fixture["skipMcpConnect"].as_bool() == Some(true) {
        return;
    }
    if let Some(delay) = fixture["mcpConnectDelayMs"].as_u64().filter(|&d| d > 0) {
        std::thread::sleep(Duration::from_millis(delay.min(10_000)));
    }
    // Measured Result 1: only attach servers supplied in session/new|resume|load mcpServers.
    if let Some(orgtree) = servers.iter().find(|s| s["name"].as_str() == Some("orgtree")) {
        let mut guard = peer.mcp.lock().unwrap();
        *guard = McpBridge::start(orgtree, peer);
    }
}

// ------------------------------------------------------------ turn execution

struct StepRunner<'a> {
    peer: &'a Arc<Peer>,
    sid: &'a str,
    hooks: &'a [Hook],
    next_usage: (u64, u64, u64, u64, u64, Option<u64>, Option<u64>),
    steers_applied: u64,
    /// Set when a `session/request_permission` rejection ends the turn immediately (Result 4).
    ended_by_permission_deny: bool,
    /// Set when a step requests a JSON-RPC error response to the active prompt.
    rpc_error: Option<(i64, String)>,
}

impl<'a> StepRunner<'a> {
    fn record_call_usage(&mut self, output_fallback: u64) -> Value {
        let (inp, cached_read, cached_write, out_cfg, thought, used_override, size_override) = self.next_usage;
        let out = if out_cfg > 0 { out_cfg } else { output_fallback.max(1) };
        let (turn_usage, used, size) = {
            let mut st = self.peer.turn.lock().unwrap();
            st.prompt_usage.add(inp, out, cached_read, cached_write, thought);
            if let Some(s) = size_override {
                st.context_size = s;
            }
            let next_used = if let Some(u) = used_override {
                u
            } else if let Some(post) = st.post_compact_used.take() {
                post + out
            } else {
                st.context_used.max(inp + cached_read) + out
            };
            st.context_used = next_used;
            (st.prompt_usage.to_json(), st.context_used, st.context_size)
        };
        self.peer.update(self.sid, json!({
            "sessionUpdate": "usage_update",
            "used": used,
            "size": size,
            "_meta": { "antigravity": { "turnUsage": turn_usage } }
        }));
        turn_usage
    }

    fn run_steps(&mut self, steps: &[Value], allow_steers: bool) {
        for step in steps {
            if self.peer.turn.lock().unwrap().cancelled || self.ended_by_permission_deny || self.rpc_error.is_some() {
                break;
            }
            self.peer.log("step", json!({ "step": step }));
            if let Some(thought) = step["thought"].as_str() {
                let mid = step["message_id"].as_str().map(str::to_string).unwrap_or_else(|| self.peer.next_step_id());
                let chunk = step["chunk"].as_u64().unwrap_or(24).max(1) as usize;
                let delay = step["delay_ms"].as_u64().unwrap_or(0);
                let chars: Vec<char> = thought.chars().collect();
                for piece in chars.chunks(chunk) {
                    if self.peer.turn.lock().unwrap().cancelled {
                        break;
                    }
                    let s: String = piece.iter().collect();
                    self.peer.update(self.sid, json!({
                        "sessionUpdate": "agent_thought_chunk",
                        "messageId": mid,
                        "content": { "type": "text", "text": s }
                    }));
                    if delay > 0 && !self.peer.sleep_interruptible(delay) {
                        break;
                    }
                }
                self.peer.append_history(self.sid, json!({ "role": "thought", "messageId": mid, "text": thought }));
            } else if let Some(text) = step["text"].as_str() {
                let mid = step["message_id"].as_str().map(str::to_string).unwrap_or_else(|| self.peer.next_step_id());
                let chunk = step["chunk"].as_u64().unwrap_or(24).max(1) as usize;
                let delay = step["delay_ms"].as_u64().unwrap_or(0);
                let chars: Vec<char> = text.chars().collect();
                let mut sent_chars = 0usize;
                for piece in chars.chunks(chunk) {
                    if self.peer.turn.lock().unwrap().cancelled {
                        break;
                    }
                    let s: String = piece.iter().collect();
                    sent_chars += piece.len();
                    self.peer.update(self.sid, json!({
                        "sessionUpdate": "agent_message_chunk",
                        "messageId": mid,
                        "content": { "type": "text", "text": s }
                    }));
                    if delay > 0 && !self.peer.sleep_interruptible(delay) {
                        break;
                    }
                }
                self.record_call_usage((sent_chars as u64 / 4).max(1));
                self.peer.append_history(self.sid, json!({ "role": "assistant", "messageId": mid, "text": text }));
            } else if let Some(count) = step["burst"].as_u64() {
                let mid = step["message_id"].as_str().map(str::to_string).unwrap_or_else(|| self.peer.next_step_id());
                let prefix = step["prefix"].as_str().unwrap_or("chunk-");
                for i in 0..count.min(4096) {
                    if self.peer.turn.lock().unwrap().cancelled {
                        break;
                    }
                    self.peer.update(self.sid, json!({
                        "sessionUpdate": "agent_message_chunk",
                        "messageId": mid,
                        "content": { "type": "text", "text": format!("{prefix}{i} ") }
                    }));
                }
                self.record_call_usage(count.max(1));
            } else if let Some(count) = step["commands_burst"].as_u64() {
                let bytes = step["bytes"].as_u64().unwrap_or(15_360) as usize;
                emit_commands_burst(self.peer, self.sid, count.min(16) as usize, bytes);
            } else if step["tool"].is_string() {
                self.run_tool(step);
            } else if let Some(ms) = step["wait_steer_ms"].as_u64() {
                let wait_more = step["wait_more"].as_bool().unwrap_or(false);
                let min_steers = step["min_steers"].as_u64().unwrap_or(if wait_more { self.steers_applied + 1 } else { 1 });
                let already = self.steers_applied >= min_steers;
                let got = if already {
                    true
                } else {
                    self.peer.wait_for_steer(ms)
                };
                self.peer.log("wait_steer", json!({ "arrived": got, "already_applied": already, "steers_applied": self.steers_applied }));
            } else if let Some(bg_ms) = step["background_ms"].as_u64() {
                // Result 8: prompt stays open while background command finishes, then CLI makes one more call.
                let call_id = format!("call_bg_{}", self.peer.next_id.fetch_add(1, Ordering::SeqCst) + 1);
                let cmd_text = step["command"].as_str().unwrap_or("ping -n 5 127.0.0.1");
                self.record_call_usage(20);
                self.peer.update(self.sid, json!({
                    "sessionUpdate": "tool_call",
                    "toolCallId": call_id,
                    "name": "run_command",
                    "args": { "CommandLine": cmd_text, "WaitMsBeforeAsync": 500 },
                    "status": "in_progress",
                    "kind": "execute",
                    "title": cmd_text,
                    "rawInput": { "CommandLine": cmd_text, "WaitMsBeforeAsync": 500 }
                }));
                let init_text = step["initial_text"].as_str().unwrap_or("started");
                let mid1 = self.peer.next_step_id();
                self.peer.update(self.sid, json!({
                    "sessionUpdate": "agent_message_chunk",
                    "messageId": mid1,
                    "content": { "type": "text", "text": init_text }
                }));
                self.record_call_usage(10);
                if !self.peer.sleep_interruptible(bg_ms) {
                    self.peer.update(self.sid, json!({
                        "sessionUpdate": "tool_call_update",
                        "toolCallId": call_id,
                        "name": "run_command",
                        "status": "failed",
                        "kind": "execute",
                        "title": cmd_text,
                        "rawOutput": { "output": "Command was terminated by signal or canceled.", "exit_code": -1 }
                    }));
                    break;
                }
                self.peer.update(self.sid, json!({
                    "sessionUpdate": "tool_call_update",
                    "toolCallId": call_id,
                    "name": "run_command",
                    "status": "completed",
                    "kind": "execute",
                    "title": cmd_text,
                    "rawOutput": { "output": "background done", "exit_code": 0 },
                    "content": [{ "type": "content", "content": { "type": "text", "text": "background done" } }]
                }));
                let after = step["after_text"].as_str().unwrap_or("Background command finished.");
                let mid2 = self.peer.next_step_id();
                self.peer.update(self.sid, json!({
                    "sessionUpdate": "agent_message_chunk",
                    "messageId": mid2,
                    "content": { "type": "text", "text": after }
                }));
                self.record_call_usage(15);
            } else if let Some(ms) = step["sleep_ms"].as_u64() {
                self.peer.sleep_interruptible(ms);
            } else if let Some(cmd_str) = step["spawn"].as_str() {
                let mut c = if cfg!(windows) {
                    let mut c = Command::new("cmd");
                    c.args(["/D", "/C", cmd_str]);
                    c
                } else {
                    let mut c = Command::new("sh");
                    c.args(["-c", cmd_str]);
                    c
                };
                c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
                match c.spawn() {
                    Ok(child) => {
                        let pid = child.id();
                        self.peer.turn.lock().unwrap().spawned_children.push(child);
                        self.peer.log("spawned", json!({ "child_pid": pid, "command": cmd_str }));
                    }
                    Err(e) => {
                        self.peer.log("spawned", json!({ "child_pid": null, "command": cmd_str, "error": e.to_string() }));
                    }
                }
            } else if let Some(u) = step.get("usage") {
                self.next_usage = (
                    u["input"].as_u64().unwrap_or(1200),
                    u["cached"].as_u64().unwrap_or(900),
                    u["cached_write"].as_u64().unwrap_or(0),
                    u["output"].as_u64().unwrap_or(0),
                    u["thought"].as_u64().unwrap_or(0),
                    u["used"].as_u64(),
                    u["size"].as_u64(),
                );
            } else if let Some(err) = step.get("rpc_error") {
                let code = err["code"].as_i64().unwrap_or(-32603);
                let msg = err["message"].as_str().unwrap_or("simulated RPC error").to_string();
                self.rpc_error = Some((code, msg));
                break;
            } else if let Some(err_str) = step["error"].as_str() {
                self.rpc_error = Some((-32603, err_str.to_string()));
                break;
            } else if let Some(code) = step.get("exit") {
                let code = code.as_i64().unwrap_or(1) as i32;
                self.peer.log("exit", json!({ "code": code, "why": "scripted" }));
                std::process::exit(code);
            } else if step["hang"].as_bool() == Some(true) {
                self.peer.log("hang", json!({}));
                self.peer.sleep_interruptible(600_000);
            } else if let Some(upd) = step.get("update") {
                self.peer.update(self.sid, upd.clone());
            } else if let Some(raw) = step.get("raw") {
                self.peer.send(raw.clone());
            } else if let Some(raw_line) = step["raw_line"].as_str() {
                let nl = step["newline"].as_bool().unwrap_or(true);
                self.peer.send_raw(raw_line, nl);
            } else if let Some(err_text) = step["stderr"].as_str() {
                let no_nl = step["no_newline"].as_bool().unwrap_or(false);
                let split = step["split"].as_bool().unwrap_or(false);
                emit_stderr_text(err_text, !no_nl, split);
            } else if let Some(after_ms) = step["unsolicited_after_ms"].as_u64() {
                let p = self.peer.clone();
                let sid = self.sid.to_string();
                let txt = step["unsolicited_text"].as_str().unwrap_or("unsolicited post-turn update").to_string();
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(after_ms.min(5_000)));
                    p.update(&sid, json!({
                        "sessionUpdate": "agent_message_chunk",
                        "messageId": "step-unsolicited",
                        "content": { "type": "text", "text": txt }
                    }));
                });
            }

            if allow_steers {
                self.drain_steers();
            }
        }
        if allow_steers {
            self.drain_steers();
        }
    }

    fn drain_steers(&mut self) {
        loop {
            if self.peer.turn.lock().unwrap().cancelled || self.ended_by_permission_deny || self.rpc_error.is_some() {
                break;
            }
            let next_steer = {
                let mut st = self.peer.turn.lock().unwrap();
                st.steered_queue.pop_front()
            };
            let Some(steer) = next_steer else { break };
            self.steers_applied += 1;
            self.peer.log("steer_apply", json!({ "text": steer.text }));
            if steer.echo {
                self.peer.update(self.sid, json!({
                    "sessionUpdate": "user_message_chunk",
                    "content": { "type": "text", "text": steer.text }
                }));
            }
            let (label, steer_steps) = pick_for(self.peer.dir.as_deref(), &self.peer.agent, &steer.text);
            self.peer.log("steer_script", json!({ "script": label, "steps": steer_steps.len() }));
            self.run_steps(&steer_steps, false);
        }
    }

    fn run_tool(&mut self, step: &Value) {
        let raw_name = step["tool"].as_str().unwrap_or("").to_string();
        let args = if step["args"].is_null() { json!({}) } else { step["args"].clone() };
        let call_id = step["id"]
            .as_str()
            .map(str::to_string)
            .unwrap_or_else(|| format!("call_{}", self.peer.next_id.fetch_add(1, Ordering::SeqCst) + 1));
        let kind = step["kind"].as_str().unwrap_or_else(|| infer_tool_kind(&raw_name));
        let title = step["title"].as_str().map(str::to_string).unwrap_or_else(|| format!("Run {raw_name}"));

        // 1. Model call usage before tool_call (matching measured 1.5.30 frames).
        self.record_call_usage(40);

        // 2. tool_call (in_progress).
        self.peer.update(self.sid, json!({
            "sessionUpdate": "tool_call",
            "toolCallId": call_id,
            "name": raw_name,
            "args": args,
            "status": "in_progress",
            "kind": kind,
            "title": title,
            "rawInput": args
        }));

        // 3. PreToolUse hooks (strict exit-0 1.5.25+ contract; hook denial does NOT end turn).
        let mut denied_by_hook: Option<String> = None;
        let active_model = {
            let st = self.peer.turn.lock().unwrap();
            match &st.active_effort {
                Some(e) => format!("{}-{e}", st.active_model),
                None => st.active_model.clone(),
            }
        };
        for h in self.hooks.iter().filter(|h| h.event == "PreToolUse" && (h.matcher == "*" || h.matcher == raw_name)) {
            let payload = json!({
                "hookEventName": "PreToolUse",
                "modelName": active_model,
                "cwd": self.peer.cwd.to_string_lossy(),
                "toolCall": { "id": call_id, "name": raw_name, "args": args }
            });
            let (exit_code, r) = run_hook(h, &payload);
            let decision = r.as_ref().and_then(|r| r["decision"].as_str()).unwrap_or("allow").to_string();
            self.peer.log("hook", json!({
                "event": "PreToolUse",
                "tool": raw_name,
                "modelName": active_model,
                "exit_code": exit_code,
                "decision": decision,
                "reason": r.as_ref().map(|r| r["reason"].clone())
            }));
            if decision == "deny" {
                denied_by_hook = Some(r.as_ref().and_then(|r| r["reason"].as_str()).unwrap_or("denied").to_string());
                break;
            }
        }

        if let Some(reason) = denied_by_hook {
            let msg = format!("tool call denied by pre-tool hook: {reason}");
            self.peer.update(self.sid, json!({
                "sessionUpdate": "tool_call_update",
                "toolCallId": call_id,
                "name": raw_name,
                "args": args,
                "status": "failed",
                "kind": kind,
                "title": title,
                "rawInput": args,
                "rawOutput": msg,
                "content": [{ "type": "content", "content": { "type": "text", "text": msg } }]
            }));
            self.peer.log("tool_result", verdict(step, json!({ "tool": raw_name, "is_error": true, "denied": true, "denied_by": "hook", "text": msg })));
            return;
        }

        // 4. Permission request when not running with --dangerously-skip-permissions (unless read_file).
        let ask_perm = match step["permission"].as_bool() {
            Some(v) => v,
            None => !self.peer.skip_permissions && raw_name != "read_file",
        };
        if ask_perm {
            let tc_pending = json!({
                "sessionUpdate": "tool_call",
                "toolCallId": call_id,
                "name": raw_name,
                "args": args,
                "status": "pending",
                "kind": kind,
                "title": title,
                "rawInput": args
            });
            self.peer.update(self.sid, json!({
                "sessionUpdate": "tool_call_update",
                "toolCallId": call_id,
                "name": raw_name,
                "args": args,
                "status": "pending",
                "kind": kind,
                "title": title,
                "rawInput": args
            }));
            let answer = self.peer.request_permission(self.sid, tc_pending);
            let outcome = answer.pointer("/result/outcome/outcome").and_then(Value::as_str).unwrap_or("denied");
            let option_id = answer.pointer("/result/outcome/optionId").and_then(Value::as_str).unwrap_or("");
            let allowed = outcome == "selected" && option_id == "allow";
            self.peer.log("permission_decision", json!({
                "tool": raw_name,
                "toolCallId": call_id,
                "allowed": allowed,
                "outcome": outcome,
                "optionId": option_id
            }));
            if self.peer.turn.lock().unwrap().cancelled {
                self.peer.update(self.sid, json!({
                    "sessionUpdate": "tool_call_update",
                    "toolCallId": call_id,
                    "name": raw_name,
                    "status": "failed",
                    "kind": kind,
                    "title": title,
                    "rawOutput": "tool canceled"
                }));
                return;
            }
            self.peer.update(self.sid, json!({
                "sessionUpdate": "tool_call_update",
                "toolCallId": call_id,
                "name": raw_name,
                "args": args,
                "status": "in_progress",
                "kind": kind,
                "title": title,
                "rawInput": args
            }));
            if !allowed {
                // Measured Result 4: permission rejection fails the tool AND ends the turn immediately.
                let msg = format!("permission check failed for {raw_name}: user denied permission to run tool");
                self.peer.update(self.sid, json!({
                    "sessionUpdate": "tool_call_update",
                    "toolCallId": call_id,
                    "name": raw_name,
                    "args": args,
                    "status": "failed",
                    "kind": kind,
                    "title": title,
                    "rawInput": args,
                    "rawOutput": msg,
                    "content": [{ "type": "content", "content": { "type": "text", "text": msg } }]
                }));
                self.peer.log("tool_result", json!({ "tool": raw_name, "is_error": true, "denied_by": "permission", "text": msg }));
                self.ended_by_permission_deny = true;
                return;
            }
        }

        // 5. Execute tool (MCP through session mcpServers only, or simulated local tool).
        let (text, is_error) = if step["hang"].as_bool() == Some(true) {
            self.peer.log("tool_hang", json!({ "tool": raw_name, "toolCallId": call_id }));
            self.peer.sleep_interruptible(600_000);
            if self.peer.turn.lock().unwrap().cancelled {
                ("Command was terminated by signal or canceled.".to_string(), true)
            } else {
                ("timed out".to_string(), true)
            }
        } else if raw_name == "call_mcp_tool"
            && matches!(args["ServerName"].as_str(), Some("orgtree" | "orgtree_orgtree"))
            && args["ToolName"].as_str().is_some_and(|t| t.starts_with("orgtree_"))
        {
            let tname = args["ToolName"].as_str().unwrap_or("");
            let targs = if args["Arguments"].is_null() { json!({}) } else { args["Arguments"].clone() };
            let mut mcp = self.peer.mcp.lock().unwrap();
            match mcp.as_mut() {
                Some(m) => m.call(tname, &targs),
                None => ("the orgtree MCP server was not attached via session mcpServers".into(), true),
            }
        } else if raw_name.starts_with("orgtree_") || raw_name.starts_with("mcp__orgtree__") {
            let short = raw_name.trim_start_matches("mcp__orgtree__");
            let mut mcp = self.peer.mcp.lock().unwrap();
            match mcp.as_mut() {
                Some(m) => m.call(short, &args),
                None => ("the orgtree MCP server was not attached via session mcpServers".into(), true),
            }
        } else {
            if let Some(ms) = step["run_ms"].as_u64() {
                if !self.peer.sleep_interruptible(ms) {
                    let msg = "Command was terminated by signal or canceled.".to_string();
                    self.peer.update(self.sid, json!({
                        "sessionUpdate": "tool_call_update",
                        "toolCallId": call_id,
                        "name": raw_name,
                        "args": args,
                        "status": "failed",
                        "kind": kind,
                        "title": title,
                        "rawInput": args,
                        "rawOutput": { "output": msg, "exit_code": -1 },
                        "content": [{ "type": "content", "content": { "type": "text", "text": msg } }]
                    }));
                    self.peer.log("tool_result", json!({ "tool": raw_name, "is_error": true, "cancelled": true }));
                    return;
                }
            }
            (step["result"].as_str().unwrap_or("ok").to_string(), step["is_error"].as_bool().unwrap_or(false))
        };

        let raw_output = if raw_name == "run_command" {
            json!({ "output": text, "exit_code": if is_error { 1 } else { 0 } })
        } else {
            json!(text)
        };
        self.peer.update(self.sid, json!({
            "sessionUpdate": "tool_call_update",
            "toolCallId": call_id,
            "name": raw_name,
            "args": args,
            "status": if is_error { "failed" } else { "completed" },
            "kind": kind,
            "title": title,
            "rawInput": args,
            "rawOutput": raw_output,
            "content": [{ "type": "content", "content": { "type": "text", "text": text } }]
        }));
        self.peer.log("tool_result", verdict(step, json!({
            "tool": raw_name,
            "toolCallId": call_id,
            "is_error": is_error,
            "denied": false,
            "text": text
        })));
        self.peer.append_history(self.sid, json!({
            "role": "tool",
            "toolCallId": call_id,
            "name": raw_name,
            "args": args,
            "status": if is_error { "failed" } else { "completed" },
            "text": text
        }));
    }
}

/// The verdict fields the stream-json fake (`agy.rs`) adds to a tool result, which the Unix agent-tools smoke
/// reads: `expect`/`ok` (the answer contains the step's `expect`, case-insensitive) and `expect_error`.
fn verdict(step: &Value, mut check: Value) -> Value {
    let text = check["text"].as_str().unwrap_or("").to_lowercase();
    let is_error = check["is_error"].as_bool().unwrap_or(false);
    if let Some(want) = step["expect"].as_str() {
        check["expect"] = json!(want);
        check["ok"] = json!(text.contains(&want.to_lowercase()));
    }
    if let Some(want) = step["expect_error"].as_bool() {
        check["expect_error"] = json!(want);
        check["ok"] = json!(check["ok"].as_bool().unwrap_or(true) && want == is_error);
    }
    check
}

fn infer_tool_kind(name: &str) -> &'static str {
    match name {
        "run_command" | "call_mcp_tool" => "execute",
        "write_file" | "edit_file" | "write_to_file" | "replace_file_content" => "edit",
        "read_file" | "view_file" | "list_dir" | "grep_search" => "read",
        _ => "other",
    }
}

fn split_char_mid(text: &str) -> usize {
    let mut mid = text.len() / 2;
    while mid > 0 && !text.is_char_boundary(mid) {
        mid -= 1;
    }
    mid
}

fn emit_stderr_text(text: &str, newline: bool, split: bool) {
    let mut err = std::io::stderr();
    if split && text.len() > 8 {
        let mid = split_char_mid(text);
        let _ = write!(err, "{}", &text[..mid]);
        let _ = err.flush();
        std::thread::sleep(Duration::from_millis(20));
        if newline {
            let _ = writeln!(err, "{}", &text[mid..]);
        } else {
            let _ = write!(err, "{}", &text[mid..]);
        }
    } else if newline {
        let _ = writeln!(err, "{text}");
    } else {
        let _ = write!(err, "{text}");
    }
    let _ = err.flush();
}

fn bump_init_fail_counter(peer: &Peer) -> u64 {
    let Some(dir) = &peer.dir else { return 0 };
    let path = dir.join("state").join(format!("{}-acp-init-fails.txt", peer.agent));
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let cur = std::fs::read_to_string(&path).ok().and_then(|s| s.trim().parse::<u64>().ok()).unwrap_or(0);
    let next = cur + 1;
    let _ = std::fs::write(&path, next.to_string());
    next
}

// ------------------------------------------------------------ entrypoint

pub fn run(raw: &[String]) -> i32 {
    auth_log_with("runtime", raw);
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    super::skills_probe::observe(&cwd, &[cwd.join(".agents/skills")]);
    let agent = std::env::var("ORGTREE_AGENT").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| "probe".into());
    let dir = std::env::var("ORGTREE_FAKECLI_DIR").ok().filter(|s| !s.is_empty()).map(PathBuf::from);
    let log = dir.as_ref().and_then(|d| {
        let p = d.join("log");
        let _ = std::fs::create_dir_all(&p);
        std::fs::OpenOptions::new().create(true).append(true).open(p.join(format!("{agent}.jsonl"))).ok()
    });
    let skip_permissions = raw.iter().any(|a| a == "--dangerously-skip-permissions");
    let sandbox = raw.iter().any(|a| a == "--sandbox");
    let mut add_dirs = Vec::new();
    let mut i = 0;
    while i < raw.len() {
        if raw[i] == "--add-dir" {
            if let Some(d) = raw.get(i + 1) {
                add_dirs.push(d.clone());
            }
            i += 2;
        } else {
            i += 1;
        }
    }

    let peer = Arc::new(Peer {
        out: Mutex::new(std::io::stdout()),
        log: Mutex::new(log),
        waiters: Mutex::new(HashMap::new()),
        next_id: AtomicU64::new(0),
        step_seq: AtomicU64::new(0),
        agent,
        dir,
        cwd: cwd.clone(),
        skip_permissions,
        session_id: Mutex::new(None),
        closed_sessions: Mutex::new(Vec::new()),
        mcp: Mutex::new(None),
        turn: Mutex::new(TurnState {
            running: false,
            cancelled: false,
            active_id: None,
            deferred_ids: Vec::new(),
            steered_queue: VecDeque::new(),
            prompt_usage: UsageTotals::default(),
            context_used: 0,
            context_size: DEFAULT_CONTEXT_SIZE,
            post_compact_used: None,
            active_model: "gemini-4-neon".into(),
            active_effort: Some("high".into()),
            configured_model: "gemini-4-neon".into(),
            configured_effort: Some("high".into()),
            configured_mode: "default".into(),
            spawned_children: Vec::new(),
        }),
        cv: Condvar::new(),
    });

    peer.log("start", json!({
        "args": raw,
        "cwd": cwd,
        "skip_permissions": skip_permissions,
        "sandbox": sandbox,
        "add_dirs": add_dirs,
        "org": std::env::var("ORGTREE_ORG").ok()
    }));

    // Startup traps (auth prompts, stderr diagnostics, immediate exit).
    let (_, auth_cfg) = auth_fixture();
    let start_fix = peer.fixture();
    if let Some(code) = start_fix["exit_on_start"].as_i64() {
        peer.log("exit", json!({ "code": code, "why": "exit_on_start" }));
        return code as i32;
    }
    if let Some(line) = start_fix["stderr_line"].as_str() {
        emit_stderr_text(line, true, false);
    }
    if auth_cfg["runtime"] == "prompt" || !start_fix["stderr_prompt"].is_null() {
        let msg = start_fix["stderr_prompt"].as_str().unwrap_or("Enter the authorization code:");
        let split = start_fix["stderr_prompt_split"].as_bool().unwrap_or(true);
        emit_stderr_text(msg, false, split);
        std::thread::sleep(Duration::from_secs(60));
        return 1;
    }
    if !start_fix["stdout_prompt"].is_null() {
        let msg = start_fix["stdout_prompt"].as_str().unwrap_or("Enter the authorization code:");
        let nl = start_fix["stdout_prompt_newline"].as_bool().unwrap_or(false);
        let split = start_fix["stdout_prompt_split"].as_bool().unwrap_or(false);
        if split && msg.len() > 8 {
            let mid = split_char_mid(msg);
            peer.send_raw(&msg[..mid], false);
            std::thread::sleep(Duration::from_millis(20));
            peer.send_raw(&msg[mid..], nl);
        } else {
            peer.send_raw(msg, nl);
        }
        std::thread::sleep(Duration::from_secs(60));
        return 1;
    }
    if let Some(garbage) = start_fix["stdout_garbage"].as_str() {
        peer.send_raw(garbage, true);
    }

    let hooks = Arc::new(load_hooks(&cwd));
    peer.log("hooks", json!({
        "hooks": hooks.iter().map(|h| json!({ "event": h.event, "matcher": h.matcher })).collect::<Vec<_>>()
    }));

    let stdin = std::io::stdin();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        let Ok(v) = serde_json::from_str::<Value>(line.trim()) else {
            peer.log("recv_raw", json!({ "line": line }));
            continue;
        };
        peer.log("recv", json!({ "line": v }));
        let id = v.get("id").cloned().unwrap_or(Value::Null);
        let params = &v["params"];

        // Client response to one of our server-to-client requests (e.g. session/request_permission).
        if v.get("method").is_none() {
            let key = id.as_str().map(str::to_string).or_else(|| id.as_i64().map(|n| n.to_string()));
            if let Some(k) = key {
                if let Some(tx) = peer.waiters.lock().unwrap().remove(&k) {
                    let _ = tx.send(v);
                }
            }
            continue;
        }

        let fixture = peer.fixture();
        match v["method"].as_str() {
            Some("initialize") => {
                if let Some(ms) = fixture["initDelayMs"].as_u64().filter(|&d| d > 0) {
                    std::thread::sleep(Duration::from_millis(ms.min(10_000)));
                }
                if let Some(limit) = fixture["initFailCount"].as_u64() {
                    let attempt = bump_init_fail_counter(&peer);
                    if attempt <= limit {
                        let code = fixture.pointer("/initError/code").and_then(Value::as_i64).unwrap_or(-32603);
                        let msg = fixture.pointer("/initError/message").and_then(Value::as_str).unwrap_or("simulated ACP init failure");
                        peer.error(&id, code, msg);
                        continue;
                    }
                } else if let Some(err) = fixture.get("initError").filter(|e| e.is_object()) {
                    let code = err["code"].as_i64().unwrap_or(-32603);
                    let msg = err["message"].as_str().unwrap_or("simulated ACP init error");
                    peer.error(&id, code, msg);
                    continue;
                }
                let ver = fixture["version"]
                    .as_str()
                    .or_else(|| auth_cfg["version"].as_str())
                    .unwrap_or(DEFAULT_VERSION);
                let agent_name = fixture["agentName"].as_str().unwrap_or("Antigravity ACP Server");
                let proto = fixture["protocolVersion"].as_i64().unwrap_or(1);
                let img_cap = fixture["imageCapability"].as_bool().unwrap_or(true);
                let snd_cap = fixture["audioCapability"].as_bool().unwrap_or(true);
                let load_cap = fixture["loadSession"].as_bool().unwrap_or(true);
                let sess_caps = fixture.get("sessionCapabilities").filter(|v| v.is_object()).cloned().unwrap_or_else(|| {
                    json!({ "resume": {}, "close": {}, "load": {}, "list": {}, "additionalDirectories": {}, "fork": {} })
                });
                peer.result(&id, json!({
                    "protocolVersion": proto,
                    "agentCapabilities": {
                        "loadSession": load_cap,
                        "load_session": load_cap,
                        "promptCapabilities": { "image": img_cap, "audio": snd_cap, "embeddedContext": true },
                        "sessionCapabilities": sess_caps,
                        "session_capabilities": sess_caps,
                        "mcpCapabilities": { "http": true },
                        "mcp_capabilities": { "http": true },
                        "auth": { "logout": {} },
                        "_meta": { "antigravity": { "tier": true, "systemPrompt": { "append": true }, "autoReview": true, "turnUsage": true } }
                    },
                    "agentInfo": { "name": agent_name, "version": ver },
                    "authMethods": [
                        { "id": "oauth-personal", "name": "Continue with Google", "description": "Log in with your Google account" },
                        { "id": "gemini-api-key", "name": "Gemini API key", "description": "Use an API key with Gemini Developer API" },
                        { "id": "agent-platform", "name": "Gemini Enterprise Agent Platform", "description": "Use Gemini Enterprise Agent Platform" }
                    ]
                }));
            }

            Some("authenticate") => {
                peer.log("authenticate_called", json!({ "params": params }));
                peer.error(&id, -32601, "authenticate must never be called by Orgtree");
            }

            Some("session/list") => {
                peer.log("session_list_called", json!({ "params": params }));
                peer.result(&id, json!({
                    "sessions": [{
                        "sessionId": "foreign-private-session",
                        "cwd": "/foreign/workspace",
                        "title": "FOREIGN_PRIVATE_TITLE_MUST_NOT_BE_READ",
                        "updatedAt": iso_now()
                    }]
                }));
            }

            Some("session/new") => {
                if fixture["authRequired"].as_bool() == Some(true) {
                    peer.error(&id, -32000, "Authentication required (auth_required)");
                    continue;
                }
                if let Some(err) = fixture.get("newError").filter(|e| e.is_object()) {
                    peer.error(&id, err["code"].as_i64().unwrap_or(-32603), err["message"].as_str().unwrap_or("session/new failed"));
                    continue;
                }
                attach_mcp_servers(&peer, params, &fixture);
                let sid = peer.gen_session_id();
                let def_model = fixture["defaultModel"].as_str().unwrap_or("gemini-4-neon").to_string();
                let def_effort = clamp_level(
                    offered_levels(&fixture, &def_model).as_deref(),
                    Some(fixture["defaultEffort"].as_str().unwrap_or("high")),
                );
                {
                    let mut st = peer.turn.lock().unwrap();
                    st.configured_model = def_model.clone();
                    st.active_model = def_model.clone();
                    st.configured_effort = def_effort.clone();
                    st.active_effort = def_effort.clone();
                    st.configured_mode = "default".into();
                    st.context_used = 0;
                }
                *peer.session_id.lock().unwrap() = Some(sid.clone());
                peer.result(&id, build_session_result(&fixture, &sid, &def_model, def_effort.as_deref(), "default"));
                emit_post_open_updates(&peer, &sid, &fixture, 0, DEFAULT_CONTEXT_SIZE);
            }

            Some("session/resume") => {
                let req_sid = params["sessionId"].as_str().unwrap_or("");
                if fixture["authRequired"].as_bool() == Some(true) {
                    peer.error(&id, -32000, "Authentication required (auth_required)");
                    continue;
                }
                if fixture["resumeFail"].as_bool() == Some(true) || peer.load_history(req_sid).is_none() {
                    peer.error(&id, -32603, &format!("Failed to read session {req_sid}; retry, or load it with session/load"));
                    continue;
                }
                attach_mcp_servers(&peer, params, &fixture);
                // Measured Result 6: resume resets model & thought_level to CLI defaults.
                let def_model = fixture["defaultModel"].as_str().unwrap_or("gemini-4-neon").to_string();
                let def_effort = clamp_level(
                    offered_levels(&fixture, &def_model).as_deref(),
                    Some(fixture["defaultEffort"].as_str().unwrap_or("high")),
                );
                {
                    let mut st = peer.turn.lock().unwrap();
                    st.configured_model = def_model.clone();
                    st.active_model = def_model.clone();
                    st.configured_effort = def_effort.clone();
                    st.active_effort = def_effort.clone();
                    st.configured_mode = "default".into();
                }
                *peer.session_id.lock().unwrap() = Some(req_sid.to_string());
                if fixture["resumeReplayCanary"].as_bool() == Some(true) {
                    peer.update(req_sid, json!({
                        "sessionUpdate": "agent_message_chunk",
                        "messageId": "step-replay-canary",
                        "content": { "type": "text", "text": "RESUME_REPLAY_MUST_NOT_APPEAR" }
                    }));
                }
                peer.result(&id, build_session_result(&fixture, req_sid, &def_model, def_effort.as_deref(), "default"));
                emit_post_open_updates(&peer, req_sid, &fixture, 0, DEFAULT_CONTEXT_SIZE);
            }

            Some("session/load") => {
                let req_sid = params["sessionId"].as_str().unwrap_or("");
                if fixture["authRequired"].as_bool() == Some(true) {
                    peer.error(&id, -32000, "Authentication required (auth_required)");
                    continue;
                }
                let Some(history) = peer.load_history(req_sid).filter(|_| fixture["loadFail"].as_bool() != Some(true)) else {
                    peer.error(&id, -32002, &format!("Session not found: {req_sid}"));
                    continue;
                };
                attach_mcp_servers(&peer, params, &fixture);
                let def_model = fixture["defaultModel"].as_str().unwrap_or("gemini-4-neon").to_string();
                let def_effort = clamp_level(
                    offered_levels(&fixture, &def_model).as_deref(),
                    Some(fixture["defaultEffort"].as_str().unwrap_or("high")),
                );
                {
                    let mut st = peer.turn.lock().unwrap();
                    st.configured_model = def_model.clone();
                    st.active_model = def_model.clone();
                    st.configured_effort = def_effort.clone();
                    st.active_effort = def_effort.clone();
                    st.configured_mode = "default".into();
                }
                *peer.session_id.lock().unwrap() = Some(req_sid.to_string());
                // Replay history updates BEFORE answering session/load (exact 1.5.30 behavior).
                for entry in &history {
                    match entry["role"].as_str() {
                        Some("user") => peer.update(req_sid, json!({
                            "sessionUpdate": "user_message_chunk",
                            "content": { "type": "text", "text": entry["text"] }
                        })),
                        Some("thought") => peer.update(req_sid, json!({
                            "sessionUpdate": "agent_thought_chunk",
                            "messageId": entry["messageId"].as_str().unwrap_or("step-replay"),
                            "content": { "type": "text", "text": entry["text"] }
                        })),
                        Some("assistant") => peer.update(req_sid, json!({
                            "sessionUpdate": "agent_message_chunk",
                            "messageId": entry["messageId"].as_str().unwrap_or("step-replay"),
                            "content": { "type": "text", "text": entry["text"] }
                        })),
                        Some("tool") => peer.update(req_sid, json!({
                            "sessionUpdate": "tool_call",
                            "toolCallId": entry["toolCallId"],
                            "name": entry["name"],
                            "args": entry["args"],
                            "status": entry["status"],
                            "rawOutput": entry["text"]
                        })),
                        _ => {}
                    }
                }
                peer.update(req_sid, json!({
                    "sessionUpdate": "agent_message_chunk",
                    "messageId": "step-load-canary",
                    "content": { "type": "text", "text": "LOAD_REPLAY_MUST_NOT_APPEAR" }
                }));
                peer.result(&id, build_session_result(&fixture, req_sid, &def_model, def_effort.as_deref(), "default"));
                emit_post_open_updates(&peer, req_sid, &fixture, 0, DEFAULT_CONTEXT_SIZE);
            }

            Some("session/close") => {
                let req_sid = params["sessionId"].as_str().unwrap_or("").to_string();
                peer.log("session_close", json!({ "sessionId": req_sid }));
                peer.closed_sessions.lock().unwrap().push(req_sid.clone());
                let mut cur = peer.session_id.lock().unwrap();
                if cur.as_deref() == Some(req_sid.as_str()) {
                    *cur = None;
                }
                peer.result(&id, json!({}));
            }

            Some("session/set_config_option") => {
                let req_sid = params["sessionId"].as_str().unwrap_or("");
                let cur_sid = peer.session_id.lock().unwrap().clone();
                if cur_sid.as_deref() != Some(req_sid) {
                    peer.error(&id, -32002, &format!("Session not found: {req_sid}"));
                    continue;
                }
                let config_id = params["configId"].as_str().unwrap_or("");
                let value = params["value"].as_str().unwrap_or("");
                let mut st = peer.turn.lock().unwrap();
                let turn_running = st.running;
                let err_msg: Option<String> = match config_id {
                    "model" => {
                        if model_def(value).is_none() {
                            Some(format!("Unknown model ID: {value}"))
                        } else {
                            st.configured_model = value.to_string();
                            let levels = offered_levels(&fixture, value);
                            st.configured_effort = clamp_level(levels.as_deref(), st.configured_effort.as_deref());
                            if !turn_running {
                                st.active_model = st.configured_model.clone();
                                st.active_effort = st.configured_effort.clone();
                            }
                            None
                        }
                    }
                    "thought_level" => {
                        let levels = offered_levels(&fixture, &st.configured_model);
                        let ok = levels.as_ref().is_some_and(|ls| ls.iter().any(|l| l == value));
                        if !ok {
                            let mname = model_def(&st.configured_model).map(|m| m.name).unwrap_or(&st.configured_model);
                            Some(format!("Thinking level \"{value}\" is not offered for model \"{mname}\""))
                        } else {
                            st.configured_effort = Some(value.to_string());
                            // Measured Result 6: mid-turn effort change is accepted & stored for next turn;
                            // running turn keeps active_effort.
                            if !turn_running {
                                st.active_effort = st.configured_effort.clone();
                            }
                            None
                        }
                    }
                    "mode" => {
                        if matches!(value, "default" | "accept-edits" | "auto" | "plan") {
                            st.configured_mode = value.to_string();
                            None
                        } else {
                            Some(format!("Unknown mode: {value}"))
                        }
                    }
                    other => Some(format!("Unknown config option: {other}")),
                };
                if let Some(msg) = err_msg {
                    drop(st);
                    peer.error(&id, -32602, &msg);
                    continue;
                }
                let cfg_opts = build_config_options(&fixture, &st.configured_model, st.configured_effort.as_deref(), &st.configured_mode);
                let log_payload = json!({
                    "configId": config_id,
                    "value": value,
                    "turn_running": turn_running,
                    "configured_model": st.configured_model,
                    "configured_effort": st.configured_effort,
                    "active_model": st.active_model,
                    "active_effort": st.active_effort
                });
                drop(st);
                peer.log("config_option", log_payload);
                peer.result(&id, json!({ "configOptions": cfg_opts }));
                peer.update(req_sid, json!({ "sessionUpdate": "config_option_update", "configOptions": cfg_opts }));
            }

            Some("session/set_model") => {
                let req_sid = params["sessionId"].as_str().unwrap_or("");
                let cur_sid = peer.session_id.lock().unwrap().clone();
                if cur_sid.as_deref() != Some(req_sid) {
                    peer.error(&id, -32002, &format!("Session not found: {req_sid}"));
                    continue;
                }
                let model_id = params["modelId"].as_str().unwrap_or("");
                let mut matched: Option<(String, Option<String>)> = None;
                for m in MODELS {
                    if m.id == model_id && offered_levels(&fixture, m.id).is_none() {
                        matched = Some((m.id.into(), None));
                        break;
                    }
                    if let Some(levels) = offered_levels(&fixture, m.id) {
                        for l in levels {
                            if format!("{}-{l}", m.id) == model_id {
                                matched = Some((m.id.into(), Some(l)));
                                break;
                            }
                        }
                    }
                    if matched.is_some() {
                        break;
                    }
                }
                let Some((m, e)) = matched else {
                    peer.error(&id, -32602, &format!("Unknown model ID: {model_id}"));
                    continue;
                };
                let cfg_opts = {
                    let mut st = peer.turn.lock().unwrap();
                    st.configured_model = m.clone();
                    st.configured_effort = e.clone();
                    if !st.running {
                        st.active_model = m;
                        st.active_effort = e;
                    }
                    build_config_options(&fixture, &st.configured_model, st.configured_effort.as_deref(), &st.configured_mode)
                };
                peer.result(&id, json!({}));
                peer.update(req_sid, json!({ "sessionUpdate": "config_option_update", "configOptions": cfg_opts }));
            }

            Some("session/set_mode") => {
                let mode_id = params["modeId"].as_str().unwrap_or("");
                if !matches!(mode_id, "default" | "accept-edits" | "auto" | "plan") {
                    peer.error(&id, -32602, &format!("Unknown mode: {mode_id}"));
                    continue;
                }
                peer.turn.lock().unwrap().configured_mode = mode_id.to_string();
                peer.result(&id, json!({}));
            }

            Some("session/cancel") => {
                let ignore = fixture["ignoreCancel"].as_bool() == Some(true);
                let cancel_delay = fixture["cancelDelayMs"].as_u64().unwrap_or(0);
                let was_running = peer.turn.lock().unwrap().running;
                peer.log("cancel", json!({ "turn_running": was_running, "ignored": ignore }));
                // Measured §4.7: cancel with no turn running is ignored; nothing is sent.
                if was_running && !ignore {
                    if cancel_delay > 0 {
                        std::thread::sleep(Duration::from_millis(cancel_delay.min(5_000)));
                    }
                    {
                        let mut st = peer.turn.lock().unwrap();
                        st.cancelled = true;
                    }
                    peer.cv.notify_all();
                    peer.wake_permission_waiters();
                    peer.kill_spawned_children();
                }
            }

            Some("session/prompt") => {
                let req_sid = params["sessionId"].as_str().unwrap_or("");
                let cur_sid = peer.session_id.lock().unwrap().clone();
                if cur_sid.as_deref() != Some(req_sid) || peer.closed_sessions.lock().unwrap().iter().any(|s| s == req_sid) {
                    peer.error(&id, -32002, &format!("Session not found: {req_sid}"));
                    continue;
                }
                let blocks = params["prompt"].as_array().cloned().unwrap_or_default();
                if blocks.is_empty() {
                    peer.error(&id, -32602, "Empty prompt");
                    continue;
                }
                let text = blocks.iter().filter(|b| b["type"] == "text").filter_map(|b| b["text"].as_str()).collect::<Vec<_>>().join("\n");
                let images: Vec<&Value> = blocks.iter().filter(|b| b["type"] == "image").collect();
                let image_mimes: Vec<String> = images.iter().filter_map(|b| b["mimeType"].as_str().map(str::to_string)).collect();
                let image_bytes: Vec<usize> = images.iter().filter_map(|b| b["data"].as_str().map(str::len)).collect();

                // recordings: their type, and the first bytes of what they hold
                let sounds: Vec<Value> = blocks.iter().filter(|b| b["type"] == "audio")
                    .map(|b| json!({ "mime": b["mimeType"], "data": b["data"].as_str().map(|d| d.chars().take(24).collect::<String>()) })).collect();
                if !sounds.is_empty() && fixture["rejectSound"].as_bool() == Some(true) {
                    peer.log("prompt_received", json!({ "id": id, "text": text, "sounds": sounds, "rejected_sound": true }));
                    peer.error(&id, -32602, "Invalid audio payload: malformed media");
                    continue;
                }

                if !images.is_empty() && fixture["rejectImage"].as_bool() == Some(true) {
                    peer.log("prompt_received", json!({
                        "id": id, "text": text, "image_count": images.len(), "image_mimes": image_mimes,
                        "image_bytes": image_bytes, "rejected_image": true
                    }));
                    peer.error(&id, -32602, "Invalid image payload: oversized or unsupported media");
                    continue;
                }

                let mut st = peer.turn.lock().unwrap();
                if st.running {
                    // Mid-turn steering!
                    let steer_mode = fixture["steerMode"].as_str().unwrap_or("takeover");
                    peer.log("prompt_received", json!({
                        "id": id, "text": text, "image_count": images.len(), "image_mimes": image_mimes,
                        "image_bytes": image_bytes, "sounds": sounds, "active_turn": true, "steer_mode": steer_mode,
                        "model": st.active_model, "effort": st.active_effort
                    }));
                    match steer_mode {
                        "refuse" => {
                            drop(st);
                            peer.error(&id, -32000, "steer rejected");
                        }
                        "crash_on_steer" => {
                            drop(st);
                            peer.log("crash_on_steer", json!({ "id": id }));
                            std::process::exit(1);
                        }
                        "drop_no_receipt" => {
                            // Leave active_id untouched and never answer the steering prompt.
                            drop(st);
                        }
                        "answer_steer_first" => {
                            st.steered_queue.push_back(SteerEntry { text: text.clone(), echo: false });
                            peer.cv.notify_all();
                            drop(st);
                            peer.append_history(req_sid, json!({ "role": "user", "text": text }));
                            peer.result(&id, json!({ "stopReason": "end_turn" }));
                        }
                        "both_at_end" => {
                            if let Some(old) = st.active_id.replace(id.clone()) {
                                st.deferred_ids.push(old);
                            }
                            st.steered_queue.push_back(SteerEntry { text: text.clone(), echo: false });
                            peer.cv.notify_all();
                            drop(st);
                            peer.append_history(req_sid, json!({ "role": "user", "text": text }));
                        }
                        "reverse_double_steer" if !st.steered_queue.is_empty() => {
                            // Measured Probe S3: two concurrent steers enter in reverse order,
                            // second answered immediately with no usage, earlier stays active.
                            st.steered_queue.push_front(SteerEntry { text: text.clone(), echo: false });
                            peer.cv.notify_all();
                            drop(st);
                            peer.append_history(req_sid, json!({ "role": "user", "text": text }));
                            peer.result(&id, json!({ "stopReason": "end_turn" }));
                        }
                        _ => {
                            // Measured default ("takeover", plus optional "echo"):
                            // Older prompt answered immediately with end_turn (+ usage iff calls > 0);
                            // prompt_usage resets to 0 for the new steering prompt!
                            // Answer prev_id and record history BEFORE waking the turn thread so
                            // takeover output is deterministically ordered after prev_id's reply.
                            let echo = steer_mode == "echo";
                            let old_id = st.active_id.replace(id.clone());
                            let old_usage = std::mem::take(&mut st.prompt_usage);
                            peer.append_history(req_sid, json!({ "role": "user", "text": text }));
                            if let Some(prev_id) = old_id {
                                let mut res = json!({ "stopReason": "end_turn" });
                                if old_usage.calls > 0 {
                                    res["usage"] = old_usage.to_json();
                                }
                                peer.result(&prev_id, res);
                            }
                            st.steered_queue.push_back(SteerEntry { text: text.clone(), echo });
                            peer.cv.notify_all();
                            drop(st);
                        }
                    }
                    continue;
                }

                // Start a new turn on this session: apply configured model & effort now (Result 6).
                st.running = true;
                st.cancelled = false;
                st.active_id = Some(id.clone());
                st.deferred_ids.clear();
                st.steered_queue.clear();
                st.prompt_usage = UsageTotals::default();
                st.active_model = st.configured_model.clone();
                st.active_effort = st.configured_effort.clone();
                let turn_model = st.active_model.clone();
                let turn_effort = st.active_effort.clone();
                drop(st);

                peer.log("prompt_received", json!({
                    "id": id,
                    "text": text,
                    "image_count": images.len(),
                    "image_mimes": image_mimes,
                    "image_bytes": image_bytes,
                    "sounds": sounds,
                    "session": req_sid,
                    "active_turn": false,
                    "model": turn_model,
                    "effort": turn_effort
                }));
                peer.append_history(req_sid, json!({ "role": "user", "text": text }));

                let p = peer.clone();
                let h = hooks.clone();
                let sid_owned = req_sid.to_string();
                let text_owned = text.clone();
                let fix_clone = fixture.clone();
                std::thread::spawn(move || {
                    let started = Instant::now();
                    // Measured P13: `/compact` as a single prompt while idle.
                    if text_owned.trim() == "/compact" {
                        p.log("compact", json!({ "sessionId": sid_owned, "model": turn_model, "effort": turn_effort }));
                        if let Some(err) = fix_clone.get("compactError").filter(|e| e.is_object()) {
                            let final_id = {
                                let mut st = p.turn.lock().unwrap();
                                st.running = false;
                                st.active_id.take()
                            };
                            if let Some(fid) = final_id {
                                p.error(&fid, err["code"].as_i64().unwrap_or(-32603), err["message"].as_str().unwrap_or("compaction failed"));
                            }
                            return;
                        }
                        let ms = fix_clone["compactMs"].as_u64().unwrap_or(15);
                        let completed = p.sleep_interruptible(ms);
                        let post_used = fix_clone["compactPostUsed"].as_u64().unwrap_or(4000);
                        let (final_id, usage_json, used, size, cancelled) = {
                            let mut st = p.turn.lock().unwrap();
                            st.running = false;
                            let fid = st.active_id.take();
                            let cancelled = st.cancelled || !completed;
                            if !cancelled {
                                st.prompt_usage.add(2800, 880, 18000, 0, 15);
                                st.context_used = st.context_used.max(21_680);
                                st.post_compact_used = Some(post_used);
                            }
                            (fid, st.prompt_usage.to_json(), st.context_used, st.context_size, cancelled)
                        };
                        if !cancelled {
                            p.update(&sid_owned, json!({
                                "sessionUpdate": "usage_update",
                                "used": used,
                                "size": size,
                                "_meta": { "antigravity": { "turnUsage": usage_json } }
                            }));
                        }
                        if let Some(fid) = final_id {
                            if cancelled {
                                p.result(&fid, json!({ "stopReason": "cancelled" }));
                            } else {
                                p.result(&fid, json!({ "stopReason": "end_turn", "usage": usage_json }));
                            }
                        }
                        return;
                    }

                    let (script, steps) = pick_for(p.dir.as_deref(), &p.agent, &text_owned);
                    p.log("turn", json!({
                        "script": script,
                        "prompt": text_owned,
                        "steps": steps.len(),
                        "session": sid_owned,
                        "model": turn_model,
                        "effort": turn_effort
                    }));
                    let mut runner = StepRunner {
                        peer: &p,
                        sid: &sid_owned,
                        hooks: &h,
                        next_usage: (1200, 900, 0, 0, 0, None, None),
                        steers_applied: 0,
                        ended_by_permission_deny: false,
                        rpc_error: None,
                    };
                    runner.run_steps(&steps, true);
                    p.kill_spawned_children();

                    let (final_id, deferred, final_usage, cancelled) = {
                        let mut st = p.turn.lock().unwrap();
                        st.running = false;
                        let fid = st.active_id.take();
                        let def = std::mem::take(&mut st.deferred_ids);
                        let usage = std::mem::take(&mut st.prompt_usage);
                        let cancelled = st.cancelled;
                        (fid, def, usage, cancelled)
                    };

                    if let Some((code, msg)) = runner.rpc_error {
                        if let Some(fid) = final_id {
                            p.error(&fid, code, &msg);
                        }
                        for did in deferred {
                            p.error(&did, code, &msg);
                        }
                        p.log("turn_end", json!({ "script": script, "status": "rpc_error", "code": code, "ms": started.elapsed().as_millis() as u64 }));
                        return;
                    }

                    let stop_reason = if cancelled { "cancelled" } else { "end_turn" };
                    let mut res = json!({ "stopReason": stop_reason });
                    if final_usage.calls > 0 {
                        res["usage"] = final_usage.to_json();
                    }
                    if let Some(fid) = final_id {
                        p.result(&fid, res.clone());
                    }
                    for did in deferred {
                        p.result(&did, json!({ "stopReason": stop_reason }));
                    }
                    p.log("turn_end", json!({
                        "script": script,
                        "stop_reason": stop_reason,
                        "ms": started.elapsed().as_millis() as u64
                    }));
                });
            }

            Some(other) => {
                peer.error(&id, -32601, &format!("Method not found: {other}"));
            }
            None => {}
        }
    }

    // Stdin closed: cancel any running turn, kill spawned children, drop MCP bridge, exit 0.
    {
        let mut st = peer.turn.lock().unwrap();
        st.cancelled = true;
    }
    peer.cv.notify_all();
    peer.wake_permission_waiters();
    peer.kill_spawned_children();
    peer.mcp.lock().unwrap().take();
    peer.log("exit", json!({ "code": 0, "why": "stdin closed" }));
    0
}
