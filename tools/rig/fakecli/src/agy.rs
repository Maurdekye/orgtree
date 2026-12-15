//! The Antigravity stand-in: `agy -p= --input-format stream-json
//! --output-format stream-json`, as the engine drives it (src/runtime/agy.rs).
//! One process serves many turns: every `{"event":"user"}` line on stdin is a
//! turn, answered with `init` (first turn), `step_update`s and a `result`.
//! Like the real CLI it works from the agent's folder: `orgtree_*` tools go
//! to the workspace plugin's MCP server (`orgtree-engine mcp-bridge --pipe`,
//! read from `.agents/plugins/orgtree/mcp_config.json`), every tool call
//! passes the PreToolUse hooks and every model invocation ends with the
//! PostInvocation hooks from `.agents/hooks.json` (the rights hook and the
//! mid-turn mail hook), run as commands with their JSON on stdin.
//!
//! Steps, besides the shared ones (text, tool, poll_mail, sleep_ms, hang,
//! exit, raw):
//!   {"error": "..."}                         the turn ends with status ERROR
//!   {"result": {"status": "...", "error": "..."}}   end the turn with that result
//!   {"usage": {"input": 1200, "cached": 900, "output": 80}}   the next responses' tokens
//!   {"init_model": "..."}                    as a first step: init names this model
//!
//! `agy [--log-file <f>] models` prints the account's registry as the real
//! CLI does (`<id>` TAB `<label>` rows after a banner): `agy-models.txt` in the
//! fake's folder verbatim (an empty file: signed out, no rows), else the
//! registry measured 2026-10-01 without the conditional Gemini 4 models.
//! `agy-auth.json` `"models"` scripts AGY 1.5.9's file sign-in answers
//! (measured 2026-11-16): `"signed_out"` (the banner and "Error: Please sign
//! in ..."), `"prompt"` (an OAuth prompt that never ends) or `"unknown"`.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use super::{iso_now, now_ms, pick_for};

pub const VERSION: &str = "1.99.0 (Antigravity fake)";

pub fn version_string() -> String {
    let (_, v) = auth_fixture();
    if let Some(ver) = v["version"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
        if ver.contains(' ') {
            ver.to_string()
        } else {
            format!("{ver} (Antigravity fake)")
        }
    } else {
        VERSION.to_string()
    }
}

pub(super) fn auth_fixture() -> (Option<PathBuf>, Value) {
    let dir = std::env::var("ORGTREE_FAKECLI_DIR").ok().map(PathBuf::from);
    let value = dir.as_ref().and_then(|d| std::fs::read(d.join("agy-auth.json")).ok())
        .and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(json!({}));
    (dir, value)
}

pub(super) fn session_store_dir(dir: Option<&Path>, cwd: &Path) -> PathBuf {
    match dir {
        Some(d) => d.join("agy-sessions"),
        None => cwd.join(".agy-fake-sessions"),
    }
}

pub(super) fn record_print_session(dir: Option<&Path>, cwd: &Path, sid: &str, prompt: &str, reply: &str) {
    let store = session_store_dir(dir, cwd);
    let _ = std::fs::create_dir_all(&store);
    let path = store.join(format!("{sid}.json"));
    let mut doc = super::load_json(&path).unwrap_or_else(|| json!({
        "sessionId": sid,
        "cwd": cwd.to_string_lossy(),
        "history": []
    }));
    if let Some(arr) = doc["history"].as_array_mut() {
        arr.push(json!({"role": "user", "text": prompt}));
        if !reply.is_empty() {
            arr.push(json!({"role": "assistant", "text": reply}));
        }
    }
    super::save_json(&path, &doc);
}

pub(super) fn auth_log(kind: &str) {
    auth_log_with(kind, &[]);
}

pub(super) fn auth_log_with(kind: &str, raw: &[String]) {
    let (dir, _) = auth_fixture();
    if let Some(dir) = dir {
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("agy-auth-calls.jsonl")) {
            let flag = |name: &str| raw.iter().position(|a| a == name).and_then(|i| raw.get(i + 1)).cloned();
            let mut rec = json!({
                "kind": kind,
                "pid": std::process::id(),
                "home": std::env::var("USERPROFILE").unwrap_or_default(),
                "force_file": std::env::var("AGY_CLI_FORCE_FILE_TOKEN_STORAGE").unwrap_or_default(),
                "appdata": std::env::var("APPDATA").unwrap_or_default(),
                "localappdata": std::env::var("LOCALAPPDATA").unwrap_or_default(),
            });
            if let Ok(hd) = std::env::var("HOMEDRIVE") { rec["homedrive"] = json!(hd); }
            if let Ok(hp) = std::env::var("HOMEPATH") { rec["homepath"] = json!(hp); }
            if let Some(gd) = flag("--gemini-dir") { rec["gemini_dir"] = json!(gd); }
            if let Some(ad) = flag("--app-data-dir") { rec["app_data_dir"] = json!(ad); }
            let _ = writeln!(f, "{rec}");
        }
    }
}

fn synthetic_home_identity() -> Option<String> {
    let home = std::env::var("USERPROFILE").ok().filter(|s| !s.is_empty())
        .or_else(|| std::env::var("HOME").ok().filter(|s| !s.is_empty()))?;
    let base = Path::new(&home);
    if let Ok(raw) = std::fs::read_to_string(base.join(".gemini").join("rig-agy-identity")) {
        let s = raw.trim().to_string();
        if !s.is_empty() {
            return Some(s);
        }
    }
    if std::env::var("AGY_CLI_FORCE_FILE_TOKEN_STORAGE").as_deref() == Ok("true") {
        let tok = base.join(".gemini").join("antigravity-cli").join("antigravity-oauth-token");
        if let Ok(raw) = std::fs::read_to_string(tok) {
            if let Ok(v) = serde_json::from_str::<Value>(&raw) {
                if let Some(id) = v["rig_identity"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
                    return Some(id.to_string());
                }
            }
        }
    }
    None
}

pub fn login_status(raw: &[String]) -> i32 {
    auth_log_with("login_status", raw);
    let (_, v) = auth_fixture();
    let mode = v["login_status"].as_str().or_else(|| v["check"].as_str()).unwrap_or("ok");
    match mode {
        "reject" | "signed_out" => {
            println!("Not signed in");
            1
        }
        "prompt" => {
            eprint!("Enter the authorization code:");
            let _ = std::io::stderr().flush();
            std::thread::sleep(Duration::from_secs(60));
            1
        }
        "hang" => {
            std::thread::sleep(Duration::from_secs(60));
            1
        }
        "unsupported" => {
            println!("unknown status");
            0
        }
        _ => {
            let own = synthetic_home_identity();
            let shared = v["identity"].as_str().map(str::trim).filter(|s| !s.is_empty());
            println!("Authenticated as {}", own.as_deref().or(shared).unwrap_or("rig-user@example.invalid"));
            0
        }
    }
}

pub fn auth_check() -> i32 {
    auth_log("check");
    let (_, v) = auth_fixture();
    match v["check"].as_str().unwrap_or("ok") {
        "reject" => 1,
        "prompt" => { eprint!("Enter the authorization code:"); let _ = std::io::stderr().flush(); std::thread::sleep(Duration::from_secs(60)); 1 }
        "hang" => { std::thread::sleep(Duration::from_secs(60)); 1 }
        "unsupported" => { println!("unknown environment action"); 0 }
        "silent" => 0,
        // Real AGY 1.3.5 signed in (measured 2026-10-14): exit 0 and this line.
        // Like real AGY 1.3.5 (measured 2026-10-16), the sign-in does not
        // follow USERPROFILE: every home names the same account, unless a
        // proof writes `<USERPROFILE>\.gemini\rig-agy-identity` to model an
        // AGY that keeps a home's own sign-in. That shared sign-in is named by
        // agy-auth.json `identity` (a proof signs in as another account
        // there: the engine's own USERPROFILE may be the real user's home,
        // which a proof must never write).
        _ => {
            let own = std::env::var("USERPROFILE").ok()
                .and_then(|h| std::fs::read_to_string(Path::new(&h).join(".gemini").join("rig-agy-identity")).ok())
                .map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
            let shared = v["identity"].as_str().map(str::trim).filter(|s| !s.is_empty());
            println!("Already authenticated as {}", own.as_deref().or(shared).unwrap_or("rig-user@example.invalid"));
            0
        }
    }
}

/// Usage/version fixtures exercise the actual guarded process path, not a
/// canned engine reading. No real auth, browser or network exists here.
pub fn background_control(raw: &[String]) -> bool {
    let usage = raw.iter().any(|a| a == "/usage");
    let version = raw.first().is_some_and(|s| s == "--version");
    let (_, v) = auth_fixture();
    if usage || version { auth_log(if usage { "usage" } else { "version" }); }
    let runtime = raw.iter().any(|a| a == "-p=");
    if runtime { auth_log("runtime"); }
    if (usage && v["usage"] == "prompt") || (runtime && v["runtime"] == "prompt") {
        // Split and unterminated, to catch line-only prompt watchers.
        eprint!("Enter the author"); let _ = std::io::stderr().flush();
        std::thread::sleep(Duration::from_millis(20));
        eprint!("ization code:"); let _ = std::io::stderr().flush();
        std::thread::sleep(Duration::from_secs(60));
        return true;
    }
    if !usage { return false; }
    // `usage_groups` in agy-auth.json replaces the default groups (the shape
    // real /usage prints, e.g. Argon's own gemini-argon-wtu-weekly bucket)
    let groups = v.get("usage_groups").filter(|g| g.is_array()).cloned().unwrap_or_else(|| json!([{"name":"Gemini","buckets":[
            {"id":"session","name":"Session","remaining_fraction":0.75,"window":"5h"}]}]));
    println!("{}", json!({"event":"result","result":{"status":"SUCCESS","conversation_id":"","num_turns":0,
        "usage":{"input_tokens":0,"output_tokens":0,"thinking_tokens":0,"cache_read_tokens":0,"total_tokens":0},
        "command":{"name":"usage","data":{"groups":groups}}}}));
    true
}

struct Agy {
    out: Mutex<std::io::Stdout>,
    log: Mutex<Option<std::fs::File>>,
    agent: String,
    dir: Option<PathBuf>,
    cwd: PathBuf,
    model: String,
    conversation: String,
    resumed: bool,
}

impl Agy {
    fn log(&self, kind: &str, mut v: Value) {
        if let Some(o) = v.as_object_mut() {
            o.insert("ts".into(), json!(iso_now()));
            o.insert("pid".into(), json!(std::process::id()));
            o.insert("kind".into(), json!(kind));
            o.insert("mode".into(), json!("agy"));
        }
        if let Ok(mut g) = self.log.lock() {
            if let Some(f) = g.as_mut() {
                let _ = f.write_all(format!("{v}\n").as_bytes());
            }
        }
    }

    fn emit(&self, v: Value) {
        if let Ok(mut out) = self.out.lock() {
            let _ = writeln!(out, "{v}");
            let _ = out.flush();
        }
        self.log("send", json!({ "line": v }));
    }

    fn step(&self, step: Value) {
        self.emit(json!({ "event": "step_update", "step_update": step }));
    }
}

// ------------------------------------------------------------ the workspace

/// The orgtree tools through the workspace plugin's MCP server, as the CLI
/// launches it.
struct Mcp {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next: u64,
    tools: Vec<String>,
}

impl Mcp {
    fn start(agy: &Agy) -> Option<Mcp> {
        let cfg_path = agy.cwd.join(".agents").join("plugins").join("orgtree").join("mcp_config.json");
        let cfg: Value = serde_json::from_slice(&std::fs::read(&cfg_path).ok()?).ok()?;
        let srv = &cfg["mcpServers"]["orgtree"];
        let command = srv["command"].as_str()?;
        let mut cmd = Command::new(command);
        cmd.args(srv["args"].as_array().map(|a| a.iter().filter_map(Value::as_str).collect::<Vec<_>>()).unwrap_or_default());
        if let Some(env) = srv["env"].as_object() {
            for (k, v) in env {
                cmd.env(k, v.as_str().unwrap_or(""));
            }
        }
        cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                agy.log("mcp_failed", json!({ "command": command, "error": e.to_string() }));
                return None;
            }
        };
        let stdin = child.stdin.take()?;
        let stdout = BufReader::new(child.stdout.take()?);
        let mut mcp = Mcp { child, stdin, stdout, next: 0, tools: Vec::new() };
        mcp.request("initialize", json!({ "protocolVersion": "2025-06-18", "capabilities": {},
                                           "clientInfo": { "name": "antigravity-fake", "version": VERSION } }))?;
        mcp.notify("notifications/initialized");
        let list = mcp.request("tools/list", json!({}))?;
        let tools_arr = list["result"]["tools"].as_array();
        mcp.tools = tools_arr
            .map(|a| a.iter().filter_map(|t| t["name"].as_str().map(str::to_string)).collect())
            .unwrap_or_default();
        let work_props: Vec<String> = tools_arr
            .and_then(|a| a.iter().find(|t| t["name"].as_str() == Some("orgtree_work")))
            .and_then(|t| t.pointer("/inputSchema/properties").and_then(Value::as_object))
            .map(|o| o.keys().cloned().collect())
            .unwrap_or_default();
        agy.log("mcp_ready", json!({ "command": command, "tools": mcp.tools.len(), "work_props": work_props }));
        Some(mcp)
    }

    fn notify(&mut self, method: &str) {
        let _ = writeln!(self.stdin, "{}", json!({ "jsonrpc": "2.0", "method": method, "params": {} }));
        let _ = self.stdin.flush();
    }

    /// One request and its response (notifications in between are skipped).
    fn request(&mut self, method: &str, params: Value) -> Option<Value> {
        self.next += 1;
        let id = self.next;
        writeln!(self.stdin, "{}", json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })).ok()?;
        self.stdin.flush().ok()?;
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

impl Drop for Mcp {
    fn drop(&mut self) {
        let _ = self.child.kill();
    }
}

/// One hook command from `.agents/hooks.json`.
pub(super) struct Hook {
    pub(super) event: String,
    pub(super) matcher: String,
    pub(super) command: String,
}

pub(super) fn load_hooks(cwd: &Path) -> Vec<Hook> {
    let Some(doc) = std::fs::read(cwd.join(".agents").join("hooks.json")).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok())
    else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for group in doc.as_object().map(|o| o.values().collect::<Vec<_>>()).unwrap_or_default() {
        for (event, entries) in group.as_object().into_iter().flatten() {
            for entry in entries.as_array().into_iter().flatten() {
                // {matcher, hooks: [...]} or a hook itself
                let matcher = entry["matcher"].as_str().unwrap_or("*").to_string();
                let hooks = entry["hooks"].as_array().cloned().unwrap_or_else(|| vec![entry.clone()]);
                for h in hooks {
                    if let Some(c) = h["command"].as_str() {
                        out.push(Hook { event: event.clone(), matcher: matcher.clone(), command: c.to_string() });
                    }
                }
            }
        }
    }
    out
}

/// Run one hook with `payload` on stdin; returns `(exit_code, parsed_json)`.
/// Mirrors Antigravity 1.5.25+'s workspace PreToolUse contract: only exit 0
/// with valid JSON produces a decision; non-zero exit or unparseable stdout
/// yields `None` (which fails open to allow).
/// Through a shell, as the real CLI does: cmd on Windows, sh elsewhere (so a
/// command a shell would split fails here as it would there).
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

// ------------------------------------------------------------ one turn

struct Turn<'a> {
    agy: &'a Agy,
    hooks: &'a [Hook],
    index: i64,
    text: String,
    usage: (i64, i64, i64),
}

impl Turn<'_> {
    fn next_index(&mut self) -> i64 {
        self.index += 1;
        self.index
    }

    /// The end of a model invocation: the PostInvocation hooks may hand the
    /// running turn a message (mid-turn mail). True when one did.
    fn invocation_end(&mut self) -> bool {
        let mut got = false;
        for h in self.hooks.iter().filter(|h| h.event == "PostInvocation") {
            let (_, Some(r)) = run_hook(h, &json!({ "event": "PostInvocation" })) else { continue };
            for inj in r["injectSteps"].as_array().into_iter().flatten() {
                if let Some(text) = inj["userMessage"].as_str() {
                    self.agy.log("hook_mail", json!({ "text": text, "termination": r["terminationBehavior"] }));
                    let i = self.next_index();
                    self.agy.step(json!({ "step_index": i, "step_type": "user_input", "state": "DONE", "user_input": { "text": text } }));
                    got = true;
                }
            }
        }
        got
    }

    fn respond(&mut self, text: &str, chunk: usize, delay: u64) {
        let i = self.next_index();
        let chars: Vec<char> = text.chars().collect();
        for piece in chars.chunks(chunk.max(1)) {
            let s: String = piece.iter().collect();
            self.agy.step(json!({ "step_index": i, "step_type": "agent_response", "state": "ACTIVE", "text_delta": s }));
            if delay > 0 {
                std::thread::sleep(Duration::from_millis(delay));
            }
        }
        let (inp, cached, out) = self.usage;
        let out = if out > 0 { out } else { (text.len() as i64 / 4).max(1) };
        self.agy.step(json!({ "step_index": i, "step_type": "agent_response", "state": "DONE",
                              "usage": { "input_tokens": inp, "cache_read_tokens": cached, "output_tokens": out, "thinking_tokens": 0 } }));
        self.text.push_str(text);
        self.invocation_end();
    }

    fn tool(&mut self, step: &Value, mcp: &mut Option<Mcp>) {
        let raw_name = step["tool"].as_str().unwrap_or("").to_string();
        let name = raw_name.trim_start_matches("mcp__orgtree__").to_string();
        let args = if step["args"].is_null() { json!({}) } else { step["args"].clone() };
        let i = self.next_index();
        self.agy.step(json!({ "step_index": i, "step_type": "tool", "state": "ACTIVE", "tool_name": name, "tool_info": { "parameters": args } }));
        // the PreToolUse hooks decide first, as in the CLI
        let mut denied: Option<String> = None;
        for h in self.hooks.iter().filter(|h| h.event == "PreToolUse" && (h.matcher == "*" || h.matcher == raw_name)) {
            let (exit_code, r) = run_hook(h, &json!({ "toolCall": { "name": raw_name, "args": args } }));
            let decision = r.as_ref().and_then(|r| r["decision"].as_str()).unwrap_or("allow").to_string();
            self.agy.log("hook", json!({ "event": "PreToolUse", "tool": raw_name, "exit_code": exit_code, "decision": decision, "reason": r.as_ref().map(|r| r["reason"].clone()) }));
            if decision == "deny" {
                denied = Some(r.as_ref().and_then(|r| r["reason"].as_str()).unwrap_or("denied").to_string());
                break;
            }
        }
        let (text, is_error) = if let Some(reason) = &denied {
            (format!("tool call denied by pre-tool hook: {reason}"), true)
        } else if step["hang"].as_bool() == Some(true) {
            self.agy.log("tool_hang", json!({ "tool": name, "step_index": i }));
            loop {
                std::thread::sleep(Duration::from_secs(1));
            }
        } else if name == "call_mcp_tool"
            && matches!(args["ServerName"].as_str(), Some("orgtree" | "orgtree_orgtree"))
            && args["ToolName"].as_str().is_some_and(|t| t.starts_with("orgtree_"))
        {
            if mcp.is_none() {
                *mcp = Mcp::start(self.agy);
            }
            let tname = args["ToolName"].as_str().unwrap_or("");
            let targs = if args["Arguments"].is_null() { json!({}) } else { args["Arguments"].clone() };
            match mcp.as_mut() {
                Some(m) => m.call(tname, &targs),
                None => ("the orgtree MCP server could not be started".into(), true),
            }
        } else if name.starts_with("orgtree_") {
            if mcp.is_none() {
                *mcp = Mcp::start(self.agy);
            }
            match mcp.as_mut() {
                Some(m) => m.call(&name, &args),
                None => ("the orgtree MCP server could not be started".into(), true),
            }
        } else {
            if let Some(ms) = step["run_ms"].as_u64() {
                std::thread::sleep(Duration::from_millis(ms));
            }
            (step["result"].as_str().unwrap_or("ok").to_string(), step["is_error"].as_bool().unwrap_or(false))
        };
        let info = if is_error {
            json!({ "parameters": args, "error": { "message": text } })
        } else {
            json!({ "parameters": args, "result": text })
        };
        self.agy.step(json!({ "step_index": i, "step_type": "tool", "state": if is_error { "ERROR" } else { "DONE" },
                              "tool_name": name, "tool_info": info }));
        let mut check = json!({ "tool": name, "args": args, "is_error": is_error, "text": text, "denied": denied.is_some() });
        if let Some(want) = step["expect"].as_str() {
            check["expect"] = json!(want);
            check["ok"] = json!(text.to_lowercase().contains(&want.to_lowercase()));
        }
        if let Some(want) = step["expect_error"].as_bool() {
            check["expect_error"] = json!(want);
            check["ok"] = json!(check["ok"].as_bool().unwrap_or(true) && want == is_error);
        }
        self.agy.log("tool_result", check);
        self.invocation_end();
    }
}

fn run_turn(agy: &Agy, hooks: &[Hook], mcp: &mut Option<Mcp>, prompt: &str, first: &mut bool) {
    let (script, steps) = pick_for(agy.dir.as_deref(), &agy.agent, prompt);
    agy.log("turn", json!({ "script": script, "prompt": prompt, "steps": steps.len(), "conversation": agy.conversation }));
    let started = Instant::now();
    if *first {
        *first = false;
        let model = steps.first().and_then(|s| s["init_model"].as_str()).unwrap_or(&agy.model).to_string();
        let tools: Vec<&str> = vec!["run_command", "view_file", "write_to_file", "grep_search", "list_dir"];
        agy.emit(json!({ "event": "init", "conversation_id": agy.conversation,
                         "init": { "model": model, "cwd": agy.cwd, "tools": tools, "resumed": agy.resumed } }));
    }
    let mut turn = Turn { agy, hooks, index: 0, text: String::new(), usage: (1200, 900, 0) };
    turn.agy.step(json!({ "step_index": 0, "step_type": "user_input", "state": "DONE", "user_input": { "text": prompt } }));
    let mut result = json!({ "status": "SUCCESS" });
    let mut hang_after_result = false;
    for step in &steps {
        agy.log("step", json!({ "step": step }));
        if step.get("init_model").is_some() {
            continue;
        }
        if let Some(t) = step["text"].as_str() {
            turn.respond(t, step["chunk"].as_u64().unwrap_or(24) as usize, step["delay_ms"].as_u64().unwrap_or(0));
        } else if step["tool"].is_string() {
            turn.tool(step, mcp);
        } else if let Some(p) = step.get("poll_mail") {
            let every = p["every_ms"].as_u64().unwrap_or(500);
            let until = Instant::now() + Duration::from_millis(p["timeout_ms"].as_u64().unwrap_or(30_000));
            let mut got = false;
            while Instant::now() < until && !got {
                std::thread::sleep(Duration::from_millis(every));
                got = turn.invocation_end();
            }
            agy.log("poll_mail", json!({ "delivered": got }));
        } else if let Some(ms) = step["sleep_ms"].as_u64() {
            std::thread::sleep(Duration::from_millis(ms));
        } else if let Some(c) = step["spawn"].as_str() {
            agy.log("spawned", crate::spawn_shell(c));
        } else if let Some(code) = step.get("exit") {
            let code = code.as_i64().unwrap_or(1) as i32;
            agy.log("exit", json!({ "code": code, "why": "scripted" }));
            std::process::exit(code);
        } else if step["hang"].as_bool() == Some(true) {
            agy.log("hang", json!({}));
            loop {
                std::thread::sleep(Duration::from_secs(1));
            }
        } else if let Some(u) = step.get("usage") {
            turn.usage = (u["input"].as_i64().unwrap_or(1200), u["cached"].as_i64().unwrap_or(900), u["output"].as_i64().unwrap_or(0));
        } else if let Some(e) = step.get("error") {
            result = json!({ "status": "ERROR", "error": e.as_str().map(str::to_string).unwrap_or_else(|| e.to_string()) });
            hang_after_result = step["hang_after_result"].as_bool().unwrap_or(false);
            break;
        } else if let Some(r) = step.get("result") {
            result = r.clone();
            hang_after_result = step["hang_after_result"].as_bool().unwrap_or(false);
            break;
        } else if let Some(raw) = step.get("raw") {
            agy.emit(raw.clone());
        } else {
            agy.log("unknown_step", json!({ "step": step }));
        }
    }
    if result["response"].is_null() {
        result["response"] = json!(turn.text);
    }
    result["conversation_id"] = json!(agy.conversation);
    record_print_session(agy.dir.as_deref(), &agy.cwd, &agy.conversation, prompt, &turn.text);
    agy.emit(json!({ "event": "result", "result": result }));
    agy.log("turn_end", json!({ "script": script, "status": result["status"], "ms": started.elapsed().as_millis() as u64 }));
    if hang_after_result {
        agy.log("hang_after_result", json!({}));
        loop {
            std::thread::sleep(Duration::from_secs(1));
        }
    }
}

pub fn run(raw: &[String]) -> i32 {
    if raw.iter().any(|a| a == "models") {
        return models(raw);
    }
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    super::skills_probe::observe(&cwd, &[cwd.join(".agents/skills")]);
    let agent = std::env::var("ORGTREE_AGENT").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| "probe".into());
    let dir = std::env::var("ORGTREE_FAKECLI_DIR").ok().filter(|s| !s.is_empty()).map(PathBuf::from);
    let arg = |name: &str| raw.iter().position(|a| a == name).and_then(|i| raw.get(i + 1)).cloned();
    let log = dir.as_ref().and_then(|d| {
        let p = d.join("log");
        let _ = std::fs::create_dir_all(&p);
        std::fs::OpenOptions::new().create(true).append(true).open(p.join(format!("{agent}.jsonl"))).ok()
    });
    // A proof models a conversation the CLI cannot resume with a file named
    // `agy-forget-conversation` in the working folder: the CLI then answers on a new one, as a
    // real one does whose store no longer holds the id it was given.
    let given = arg("--conversation").filter(|_| !std::path::Path::new(&cwd).join("agy-forget-conversation").is_file());
    let agy = Agy {
        out: Mutex::new(std::io::stdout()),
        log: Mutex::new(log),
        agent,
        dir,
        cwd: cwd.clone(),
        model: arg("--model").unwrap_or_else(|| "gemini-3.8-flash".into()),
        conversation: given.clone().unwrap_or_else(|| format!("conv-{:x}-{:x}", now_ms(), std::process::id())),
        resumed: given.is_some(),
    };
    agy.log("start", json!({ "args": raw, "cwd": cwd, "model": agy.model, "conversation": agy.conversation, "resumed": agy.resumed,
                             "steer_dir": std::env::var("ORGTREE_AGY_STEER_DIR").ok(), "org": std::env::var("ORGTREE_ORG").ok() }));
    let hooks = load_hooks(&cwd);
    agy.log("hooks", json!({ "hooks": hooks.iter().map(|h| json!({ "event": h.event, "matcher": h.matcher })).collect::<Vec<_>>() }));
    let mut mcp: Option<Mcp> = None;
    let mut first = true;
    let stdin = std::io::stdin();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        let Ok(v) = serde_json::from_str::<Value>(line.trim()) else {
            agy.log("recv_raw", json!({ "line": line }));
            continue;
        };
        agy.log("recv", json!({ "line": v }));
        if v["event"] == "user" {
            let text = v["message"]["content"].as_str().map(str::to_string).unwrap_or_else(|| v["message"]["content"].to_string());
            run_turn(&agy, &hooks, &mut mcp, &text, &mut first);
        }
    }
    agy.log("exit", json!({ "code": 0, "why": "stdin closed" }));
    0
}

/// `agy models`: the registry rows, and a log naming the fetch.
fn models(raw: &[String]) -> i32 {
    auth_log(if raw.iter().any(|a| a == "--log-file") { "models_catalog" } else { "models" });
    match auth_fixture().1["models"].as_str() {
        Some("signed_out") => {
            println!("Fetching available models...\nError: Please sign in to view available models. Launch the CLI without arguments to sign in.");
            return 0;
        }
        Some("prompt") => {
            print!("Authentication required. Please visit the URL to log in:\nOr, paste the authorization code here and press Enter:");
            let _ = std::io::stdout().flush();
            std::thread::sleep(Duration::from_secs(60));
            return 1;
        }
        Some("unknown") => { println!("something this guard has never seen"); return 0; }
        _ => {}
    }
    const MEASURED: &str = "gemini-3.8-flash-high\tGemini 3.8 Flash (High)\ngemini-3.8-flash-low\tGemini 3.8 Flash (Low)\n\
                            gemini-3.1-pro-high\tGemini 3.1 Pro (High)\nclaude-opus-5-5-high\tClaude Opus 5.5 (High)\n";
    let dir = std::env::var("ORGTREE_FAKECLI_DIR").ok().filter(|s| !s.is_empty()).map(PathBuf::from);
    let rows = dir.as_ref().and_then(|d| std::fs::read_to_string(d.join("agy-models.txt")).ok()).unwrap_or_else(|| MEASURED.to_string());
    if let Some(log) = raw.iter().position(|a| a == "--log-file").and_then(|i| raw.get(i + 1)) {
        let line = if rows.trim().is_empty() { "Auth mode is unspecified, skipping fetchAvailableModels and returning empty response" }
                   else { "URL: https://daily-cloudcode-pa.googleapis.com/v1internal:fetchAvailableModels" };
        let _ = std::fs::write(log, format!("I0000 00:00:00.000000 1 fake.go:1] {line}\n"));
    }
    if let Some(d) = &dir {
        let p = d.join("log");
        let _ = std::fs::create_dir_all(&p);
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(p.join("agy-models.jsonl")) {
            let _ = writeln!(f, "{}", json!({ "at": iso_now(), "args": raw, "rows": rows.lines().count() }));
        }
    }
    let mut out = std::io::stdout();
    let _ = write!(out, "Fetching available models...\n{rows}");
    let _ = out.flush();
    0
}
