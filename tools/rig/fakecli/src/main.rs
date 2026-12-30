//! orgtree-fakecli: a scripted stand-in for the Claude Code CLI, launched by
//! the engine exactly like the real one (`ORGTREE_CLAUDE_BIN`, set by
//! tools/rig). It speaks stream-json both ways and the control channel
//! (initialize, the in-process `orgtree` MCP server through `mcp_message`,
//! PostToolUse `hook_callback`s, interrupt), and plays a per-agent script.
//!
//! Environment (inherited from the rig's engine):
//!   ORGTREE_FAKECLI_DIR   scenario.json lives here; log/<agent>.jsonl and
//!                         state/<agent>.json are written here
//!   ORGTREE_FAKECLI_HOME  the rig's fake home (session transcripts go under
//!                         <home>/.claude/projects unless CLAUDE_CONFIG_DIR is set)
//!   ORGTREE_AGENT         set by the engine: which agent this process serves
//!
//! The scenario format is documented in docs/rust-engine/test-rig.md.

use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{json, Map, Value};

mod agy;
mod agy_acp;
mod codex;
mod muse;
mod acp;
mod skills_probe;

const VERSION: &str = "2.1.999 (Claude Code fake)";

fn now_ms() -> u128 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0)
}

/// RFC 3339 UTC timestamp, millisecond precision.
fn iso_now() -> String {
    let ms = now_ms() as i64;
    let (secs, milli) = (ms.div_euclid(1000), ms.rem_euclid(1000));
    let days = secs.div_euclid(86_400);
    let tod = secs.rem_euclid(86_400);
    // civil-from-days (Howard Hinnant)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{milli:03}Z", tod / 3600, (tod % 3600) / 60, tod % 60)
}

/// Claude Code's folder name for a working directory under `projects/`.
fn project_dir(cwd: &Path) -> String {
    cwd.to_string_lossy().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect()
}

#[derive(Default, Clone, Debug)]
struct Args {
    model: String,
    permission_mode: String,
    resume: Option<String>,
    session_id: Option<String>,
    /// `--fork-session` (with `--resume`): continue on a new session id
    fork: bool,
    max_turns: Option<u32>,
    effort: Option<String>,
    add_dirs: Vec<String>,
    append_system_prompt_file: Option<String>,
    /// `--disallowed-tools`: left out of the tool list, as the CLI does
    disallowed: Vec<String>,
    unknown: Vec<String>,
}

fn parse_args(raw: &[String]) -> Args {
    let mut a = Args { model: "claude-fake".into(), permission_mode: "default".into(), ..Default::default() };
    let mut i = 0;
    while i < raw.len() {
        let k = raw[i].as_str();
        let val = |i: usize| raw.get(i + 1).cloned().unwrap_or_default();
        match k {
            "--model" => { a.model = val(i); i += 1; }
            "--permission-mode" => { a.permission_mode = val(i); i += 1; }
            "--resume" => { a.resume = Some(val(i)); i += 1; }
            "--session-id" => { a.session_id = Some(val(i)); i += 1; }
            "--fork-session" => { a.fork = true; }
            "--max-turns" => { a.max_turns = val(i).parse().ok(); i += 1; }
            "--effort" => { a.effort = Some(val(i)); i += 1; }
            "--add-dir" => { a.add_dirs.push(val(i)); i += 1; }
            "--append-system-prompt-file" => { a.append_system_prompt_file = Some(val(i)); i += 1; }
            "--disallowed-tools" => {
                a.disallowed.extend(val(i).split(',').map(str::trim).filter(|t| !t.is_empty()).map(str::to_string));
                i += 1;
            }
            "--input-format" | "--output-format" | "--settings" | "--mcp-config"
            | "--allowedTools" => { i += 1; }
            "-p" | "--print" | "--include-partial-messages" | "--verbose" | "--strict-mcp-config" => {}
            other => a.unknown.push(other.to_string()),
        }
        i += 1;
    }
    a
}

enum Msg {
    Init,
    Prompt(String),
    /// a background task ended while no turn ran: hand it over (a turn of the CLI's own)
    Background,
    Eof,
}

/// Everything the reader thread and the turn runner share.
struct Cli {
    out: Mutex<std::io::Stdout>,
    log: Mutex<Option<std::fs::File>>,
    waiters: Mutex<HashMap<String, mpsc::Sender<Value>>>,
    /// (hook event, callback id, matcher) as `initialize` registered them
    hook_ids: Mutex<Vec<(String, String, Option<String>)>>,
    interrupted: AtomicBool,
    seq: AtomicU64,
    agent: String,
    session: String,
    model: String,
    cwd: PathBuf,
    dir: Option<PathBuf>,
    /// the main loop's inbox, for background tasks ending while no turn runs
    wake: Mutex<Option<mpsc::Sender<Msg>>>,
    /// a turn (the client's or the CLI's own) is running
    turn_running: AtomicBool,
    /// background tasks running: their `background_tasks_changed` rows
    bg_live: Mutex<Vec<Value>>,
    /// background tasks ended whose notification no turn has taken yet:
    /// {task, tool, miss}; `miss` ones are not taken by the turn running when
    /// they ended (its last model step had begun)
    bg_pending: Mutex<Vec<Value>>,
    /// the effort level the model is called with: `--effort`, then each
    /// `apply_flag_settings {effortLevel}`, as the real CLI changes it in place
    effort: Mutex<Option<String>>,
}

impl Cli {
    fn next(&self) -> u64 {
        self.seq.fetch_add(1, Ordering::Relaxed) + 1
    }

    fn uuid(&self) -> String {
        let n = self.next();
        let t = now_ms() as u64;
        let p = std::process::id() as u64;
        format!("{:08x}-{:04x}-4{:03x}-8{:03x}-{:012x}", (t & 0xffff_ffff) as u32, (p & 0xffff) as u16, (n >> 12) & 0xfff, n & 0xfff, (t >> 8) ^ (p << 20) ^ n)
    }

    fn log(&self, kind: &str, mut v: Value) {
        if let Some(o) = v.as_object_mut() {
            o.insert("ts".into(), json!(iso_now()));
            o.insert("pid".into(), json!(std::process::id()));
            o.insert("kind".into(), json!(kind));
        }
        if let Ok(mut g) = self.log.lock() {
            if let Some(f) = g.as_mut() {
                let _ = writeln!(f, "{v}");
                let _ = f.flush();
            }
        }
    }

    /// One stream-json line to the engine.
    fn send(&self, v: &Value) {
        if let Ok(mut out) = self.out.lock() {
            let _ = writeln!(out, "{v}");
            let _ = out.flush();
        }
        self.log("send", json!({ "line": v }));
    }

    /// A stream line carrying the session id and a uuid.
    fn emit(&self, mut v: Value) {
        if let Some(o) = v.as_object_mut() {
            o.entry("session_id").or_insert(json!(self.session));
            o.entry("uuid").or_insert(json!(self.uuid()));
        }
        self.send(&v);
    }

    fn stream(&self, event: Value) {
        self.emit(json!({ "type": "stream_event", "event": event, "parent_tool_use_id": null }));
    }

    fn respond(&self, request_id: &str, response: Value) {
        self.send(&json!({ "type": "control_response",
                           "response": { "subtype": "success", "request_id": request_id, "response": response } }));
    }

    /// A control request to the engine and its response (None on timeout).
    fn request(&self, request: Value, timeout: Duration) -> Option<Value> {
        let id = format!("fake_{}", self.next());
        let (tx, rx) = mpsc::channel();
        self.waiters.lock().unwrap().insert(id.clone(), tx);
        self.send(&json!({ "type": "control_request", "request_id": id, "request": request }));
        let got = rx.recv_timeout(timeout).ok();
        self.waiters.lock().unwrap().remove(&id);
        if got.is_none() {
            self.log("timeout", json!({ "request_id": id }));
        }
        got
    }

    /// Sleep in small slices; false when an interrupt arrived meanwhile.
    fn pause(&self, ms: u64) -> bool {
        let until = Instant::now() + Duration::from_millis(ms);
        while Instant::now() < until {
            if self.interrupted.load(Ordering::SeqCst) {
                return false;
            }
            std::thread::sleep(Duration::from_millis(ms.min(50)));
        }
        !self.interrupted.load(Ordering::SeqCst)
    }

    fn path(&self, sub: &str) -> Option<PathBuf> {
        self.dir.as_ref().map(|d| d.join(sub))
    }
}

// ------------------------------------------------------------ scenario

fn load_json(p: &Path) -> Option<Value> {
    serde_json::from_slice(&std::fs::read(p).ok()?).ok()
}

fn save_json(p: &Path, v: &Value) {
    if let Some(parent) = p.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let tmp = p.with_extension("tmp");
    if std::fs::write(&tmp, serde_json::to_vec_pretty(v).unwrap_or_default()).is_ok() {
        let _ = std::fs::rename(&tmp, p);
    }
}

fn matches(rule: &Value, prompt: &str) -> bool {
    let low = prompt.to_lowercase();
    let all = |v: &Value| -> bool {
        match v {
            Value::Null => true,
            Value::String(s) => low.contains(&s.to_lowercase()),
            Value::Array(a) => a.iter().filter_map(Value::as_str).all(|s| low.contains(&s.to_lowercase())),
            _ => true,
        }
    };
    let none = |v: &Value| -> bool {
        match v {
            Value::Null => true,
            Value::String(s) => !low.contains(&s.to_lowercase()),
            Value::Array(a) => a.iter().filter_map(Value::as_str).all(|s| !low.contains(&s.to_lowercase())),
            _ => true,
        }
    };
    all(&rule["match"]) && none(&rule["unless"])
}

/// Pick this turn's script: the agent's turns first, then `default`'s, in
/// order; the first whose `match` fits the prompt and whose `times` is not
/// used up. Returns (where it came from, steps).
fn pick(cli: &Cli, prompt: &str) -> (String, Vec<Value>) {
    pick_for(cli.dir.as_deref(), &cli.agent, prompt)
}

/// `pick` for any process kind: the scenario folder and the agent's name.
fn pick_for(dir: Option<&Path>, agent: &str, prompt: &str) -> (String, Vec<Value>) {
    let fallback = || ("builtin".to_string(), vec![json!({ "text": "OK." })]);
    let Some(dir) = dir.map(Path::to_path_buf) else { return fallback() };
    let Some(scn) = load_json(&dir.join("scenario.json")) else { return fallback() };
    let state_file = dir.join("state").join(format!("{agent}.json"));
    let mut state = load_json(&state_file).unwrap_or_else(|| json!({}));
    let lists = [("agent", scn.pointer(&format!("/agents/{agent}/turns")).cloned()), ("default", scn.pointer("/default/turns").cloned())];
    for (whose, list) in lists {
        let Some(list) = list.and_then(|l| l.as_array().cloned()) else { continue };
        for (i, t) in list.iter().enumerate() {
            if !matches(t, prompt) {
                continue;
            }
            let key = format!("{whose}:{i}");
            let used = state["used"][&key].as_u64().unwrap_or(0);
            let times = t["times"].as_u64().or_else(|| t["once"].as_bool().filter(|b| *b).map(|_| 1));
            if times.map(|n| used >= n).unwrap_or(false) {
                continue;
            }
            state["used"][&key] = json!(used + 1);
            state["turns"] = json!(state["turns"].as_u64().unwrap_or(0) + 1);
            save_json(&state_file, &state);
            let label = t["name"].as_str().map(str::to_string).unwrap_or(key);
            return (label, t["steps"].as_array().cloned().unwrap_or_default());
        }
    }
    state["turns"] = json!(state["turns"].as_u64().unwrap_or(0) + 1);
    save_json(&state_file, &state);
    fallback()
}

// ------------------------------------------------------------ one turn

struct Turn {
    started: Instant,
    texts: Vec<String>,
    calls: u64,
    usage: Value,
    cost: f64,
    result: Option<Map<String, Value>>,
}

fn default_usage(first: bool, out_chars: usize) -> Value {
    let write = if first { 2400 } else { 0 };
    json!({
        "input_tokens": 120, "cache_creation_input_tokens": write, "cache_read_input_tokens": 18_000,
        "output_tokens": (out_chars / 4).max(1),
        "cache_creation": { "ephemeral_1h_input_tokens": write, "ephemeral_5m_input_tokens": 0 },
        "service_tier": "standard",
    })
}

fn message(cli: &Cli, id: &str, content: Value, usage: &Value) -> Value {
    json!({ "id": id, "type": "message", "role": "assistant", "model": cli.model, "content": content,
            "stop_reason": null, "stop_sequence": null, "usage": usage })
}

fn emit_text(cli: &Cli, turn: &mut Turn, kind: &str, text: &str, chunk: usize, delay: u64) -> bool {
    turn.calls += 1;
    let id = format!("msg_fake_{}", cli.next());
    let usage = turn.usage.clone();
    cli.stream(json!({ "type": "message_start", "message": message(cli, &id, json!([]), &usage) }));
    let (block, delta_type, field) = if kind == "thinking" {
        (json!({ "type": "thinking", "thinking": "", "signature": "" }), "thinking_delta", "thinking")
    } else {
        (json!({ "type": "text", "text": "" }), "text_delta", "text")
    };
    cli.stream(json!({ "type": "content_block_start", "index": 0, "content_block": block }));
    let chars: Vec<char> = text.chars().collect();
    for piece in chars.chunks(chunk.max(1)) {
        let s: String = piece.iter().collect();
        cli.stream(json!({ "type": "content_block_delta", "index": 0, "delta": { "type": delta_type, field: s } }));
        if delay > 0 && !cli.pause(delay) {
            return false;
        }
    }
    cli.stream(json!({ "type": "content_block_stop", "index": 0 }));
    let content = if kind == "thinking" {
        json!([{ "type": "thinking", "thinking": text, "signature": "fake-signature" }])
    } else {
        json!([{ "type": "text", "text": text }])
    };
    cli.emit(json!({ "type": "assistant", "message": message(cli, &id, content, &usage), "parent_tool_use_id": null }));
    cli.stream(json!({ "type": "message_delta", "delta": { "stop_reason": "end_turn", "stop_sequence": null },
                       "usage": { "output_tokens": (text.len() / 4).max(1) } }));
    cli.stream(json!({ "type": "message_stop" }));
    if kind != "thinking" {
        turn.texts.push(text.to_string());
    }
    true
}

/// Whether a hook's matcher covers a tool, as Claude Code applies it to these
/// matchers: none, empty or `*` covers every tool, otherwise `|`-separated tool
/// names. The engine's native-question hook (`AskUserQuestion|ExitPlanMode`)
/// must never see any other call: it would refuse it as a question.
fn matcher_hits(matcher: Option<&str>, tool: &str) -> bool {
    match matcher.map(str::trim) {
        None | Some("") | Some("*") => true,
        Some(m) => m.split('|').any(|alt| alt.trim() == tool),
    }
}

/// How long a call runs when its step names no `run_ms`: the scenario's
/// `"tool_ms": [min, max]` (none without it), drawn from `"tool_seed"`, the
/// agent, its turn and the call's place in that turn, so a retake of the same
/// scenario times every call the same.
fn tool_latency(cli: &Cli, call: u64) -> Option<u64> {
    let dir = cli.dir.as_deref()?;
    let scn = load_json(&dir.join("scenario.json"))?;
    let range = scn["tool_ms"].as_array()?;
    let (lo, hi) = (range.first()?.as_u64()?, range.get(1)?.as_u64()?);
    if hi <= lo {
        return Some(lo);
    }
    let turns = load_json(&dir.join("state").join(format!("{}.json", cli.agent)))
        .and_then(|s| s["turns"].as_u64())
        .unwrap_or(0);
    let mut x = scn["tool_seed"].as_u64().unwrap_or(1) ^ (turns << 32) ^ call;
    for b in cli.agent.bytes() {
        x = (x ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
    }
    // splitmix64
    let mut z = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^= z >> 31;
    Some(lo + z % (hi - lo + 1))
}

/// One tool use: announced, run (orgtree tools through the engine's MCP
/// server; any other tool answers from the script), hooked, answered.
/// Returns the hook's additional context (mid-turn mail), if any.
fn tool_use(cli: &Cli, turn: &mut Turn, step: &Value) -> Option<String> {
    turn.calls += 1;
    let name = step["tool"].as_str().unwrap_or("Bash").to_string();
    let orgtree = name.starts_with("orgtree_") || name.starts_with("mcp__orgtree__");
    let short = name.trim_start_matches("mcp__orgtree__").to_string();
    let full = if orgtree { format!("mcp__orgtree__{short}") } else { name.clone() };
    let args = if step["args"].is_null() { json!({}) } else { step["args"].clone() };
    let tid = step["id"].as_str().map(str::to_string).unwrap_or_else(|| format!("toolu_fake_{}", cli.next()));
    let id = format!("msg_fake_{}", cli.next());
    let usage = turn.usage.clone();
    cli.stream(json!({ "type": "message_start", "message": message(cli, &id, json!([]), &usage) }));
    cli.stream(json!({ "type": "content_block_start", "index": 0,
                       "content_block": { "type": "tool_use", "id": tid, "name": full, "input": {} } }));
    cli.stream(json!({ "type": "content_block_delta", "index": 0,
                       "delta": { "type": "input_json_delta", "partial_json": args.to_string() } }));
    cli.stream(json!({ "type": "content_block_stop", "index": 0 }));
    cli.emit(json!({ "type": "assistant", "parent_tool_use_id": null,
                     "message": message(cli, &id, json!([{ "type": "tool_use", "id": tid, "name": full, "input": args }]), &usage) }));
    cli.stream(json!({ "type": "message_delta", "delta": { "stop_reason": "tool_use", "stop_sequence": null },
                       "usage": { "output_tokens": 40 } }));
    cli.stream(json!({ "type": "message_stop" }));
    // PreToolUse: a hook may deny the tool before it runs (the engine's keepalive denies every one)
    let ids = cli.hook_ids.lock().unwrap().clone();
    for (_, cb, _) in ids.iter().filter(|(e, _, m)| e == "PreToolUse" && matcher_hits(m.as_deref(), &full)) {
        let input = json!({ "session_id": cli.session, "cwd": cli.cwd, "hook_event_name": "PreToolUse",
                            "tool_name": full, "tool_input": args });
        let resp = cli.request(json!({ "subtype": "hook_callback", "callback_id": cb, "input": input, "tool_use_id": tid }),
                               Duration::from_secs(60));
        let out = resp.as_ref().map(|r| r["response"]["hookSpecificOutput"].clone()).unwrap_or(Value::Null);
        if out["permissionDecision"].as_str() == Some("deny") {
            let why = out["permissionDecisionReason"].as_str().unwrap_or("denied by a PreToolUse hook").to_string();
            cli.log("tool_denied", json!({ "tool": short, "args": args, "reason": why }));
            cli.emit(json!({ "type": "user", "parent_tool_use_id": null,
                             "message": { "role": "user", "content": [{ "type": "tool_result", "tool_use_id": tid,
                                                                          "content": [{ "type": "text", "text": why }],
                                                                          "is_error": true }] } }));
            return None;
        }
    }
    // how long the call runs: the step's run_ms, else the scenario's seeded tool_ms range
    if let Some(ms) = step["run_ms"].as_u64().or_else(|| tool_latency(cli, turn.calls)) {
        cli.pause(ms);
    }
    let (text, is_error) = if orgtree {
        let rpc = json!({ "jsonrpc": "2.0", "id": cli.next(), "method": "tools/call",
                          "params": { "name": short, "arguments": args, "_meta": { "claudecode/toolUseId": tid } } });
        match cli.request(json!({ "subtype": "mcp_message", "server_name": "orgtree", "message": rpc }), Duration::from_secs(300)) {
            None => ("the orgtree MCP server did not answer".to_string(), true),
            Some(resp) if resp["subtype"] == "error" => (resp["error"].as_str().unwrap_or("error").to_string(), true),
            Some(resp) => {
                let r = &resp["response"]["mcp_response"];
                if !r["error"].is_null() {
                    (r["error"]["message"].as_str().unwrap_or("error").to_string(), true)
                } else {
                    let text = r["result"]["content"]
                        .as_array()
                        .map(|a| a.iter().filter_map(|c| c["text"].as_str()).collect::<Vec<_>>().join("\n"))
                        .unwrap_or_default();
                    (text, r["result"]["isError"].as_bool().unwrap_or(false))
                }
            }
        }
    } else {
        (step["result"].as_str().unwrap_or("ok").to_string(), step["is_error"].as_bool().unwrap_or(false))
    };
    let mut check = json!({ "tool": short, "args": args, "is_error": is_error, "text": text });
    if let Some(want) = step["expect"].as_str() {
        check["expect"] = json!(want);
        check["ok"] = json!(text.to_lowercase().contains(&want.to_lowercase()));
    }
    if let Some(want) = step["expect_error"].as_bool() {
        check["expect_error"] = json!(want);
        check["ok"] = json!(check["ok"].as_bool().unwrap_or(true) && want == is_error);
    }
    cli.log("tool_result", check);
    // PostToolUse: the engine hands waiting mail over here
    let mut context = None;
    for (_, cb, _) in ids.into_iter().filter(|(e, _, m)| e != "PreToolUse" && matcher_hits(m.as_deref(), &full)) {
        let input = json!({ "session_id": cli.session, "cwd": cli.cwd, "hook_event_name": "PostToolUse",
                            "tool_name": full, "tool_input": args, "tool_response": { "text": text } });
        let resp = cli.request(json!({ "subtype": "hook_callback", "callback_id": cb, "input": input, "tool_use_id": tid }),
                               Duration::from_secs(60));
        let extra = resp
            .as_ref()
            .and_then(|r| r.pointer("/response/hookSpecificOutput/additionalContext"))
            .and_then(Value::as_str)
            .map(str::to_string);
        if let Some(t) = extra.filter(|t| !t.is_empty()) {
            cli.log("hook_mail", json!({ "tool_use_id": tid, "text": t }));
            context = Some(t);
        }
    }
    // what the CLI prints between a call and its result (a background task's start)
    for line in step["before_result"].as_array().into_iter().flatten() {
        cli.emit(line.clone());
    }
    cli.emit(json!({ "type": "user", "parent_tool_use_id": null,
                     "message": { "role": "user", "content": [{ "type": "tool_result", "tool_use_id": tid,
                                                                  "content": [{ "type": "text", "text": text }],
                                                                  "is_error": is_error }] },
                     "tool_use_result": { "text": text } }));
    context
}

fn finish(cli: &Cli, turn: &mut Turn, state_cost: &mut f64) {
    let ms = turn.started.elapsed().as_millis() as u64;
    *state_cost += turn.cost;
    let mut res = Map::new();
    res.insert("type".into(), json!("result"));
    res.insert("subtype".into(), json!("success"));
    res.insert("is_error".into(), json!(false));
    res.insert("duration_ms".into(), json!(ms));
    res.insert("duration_api_ms".into(), json!(ms));
    res.insert("num_turns".into(), json!(turn.calls.max(1)));
    res.insert("result".into(), json!(turn.texts.last().cloned().unwrap_or_default()));
    res.insert("stop_reason".into(), json!("end_turn"));
    res.insert("session_id".into(), json!(cli.session));
    res.insert("total_cost_usd".into(), json!(*state_cost));
    res.insert("usage".into(), turn.usage.clone());
    res.insert("permission_denials".into(), json!([]));
    if let Some(over) = turn.result.take() {
        for (k, v) in over {
            if k == "text" {
                res.insert("result".into(), v);
            } else {
                res.insert(k, v);
            }
        }
    }
    cli.emit(Value::Object(res));
}

/// The CLI's config folder: `CLAUDE_CONFIG_DIR`, else the fake home's `.claude`.
/// An environment switch as the CLI reads one: 1, true, yes or on.
fn env_on(name: &str) -> bool {
    std::env::var(name).map(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes" | "on")).unwrap_or(false)
}

/// The CLI's global config: `<CLAUDE_CONFIG_DIR>/.claude.json`, else `~/.claude.json`.
fn global_config() -> Option<PathBuf> {
    match std::env::var("CLAUDE_CONFIG_DIR").ok().filter(|s| !s.is_empty()) {
        Some(d) => Some(PathBuf::from(d).join(".claude.json")),
        None => std::env::var("ORGTREE_FAKECLI_HOME").ok().filter(|s| !s.is_empty()).map(|h| PathBuf::from(h).join(".claude.json")),
    }
}

/// The CLI's Windows PowerShell tool gate (2.1.292): CLAUDE_CODE_USE_POWERSHELL_TOOL
/// decides when set; otherwise (Git Bash installed) the server-side flag
/// `tengu_cobalt_ridge`, default off. Flags come from the flag service unless
/// telemetry is off (CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC, DISABLE_TELEMETRY,
/// DO_NOT_TRACK); then only CLAUDE_CODE_GB_DISK_CACHE_WHEN_TELEMETRY_OFF lets
/// the CLI read the copy cached in its global config. The rig has no flag
/// service: that cached copy stands in for it.
fn powershell_tool() -> bool {
    if std::env::var("CLAUDE_CODE_USE_POWERSHELL_TOOL").is_ok() {
        return env_on("CLAUDE_CODE_USE_POWERSHELL_TOOL");
    }
    let telemetry_off = std::env::var("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC").is_ok_and(|v| !v.is_empty())
        || std::env::var("DISABLE_TELEMETRY").is_ok_and(|v| !v.is_empty())
        || env_on("DO_NOT_TRACK");
    if telemetry_off && !env_on("CLAUDE_CODE_GB_DISK_CACHE_WHEN_TELEMETRY_OFF") {
        return false;
    }
    global_config()
        .and_then(|p| std::fs::read(p).ok())
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .and_then(|v| v["cachedGrowthBookFeatures"]["tengu_cobalt_ridge"].as_bool())
        .unwrap_or(false)
}

fn config_base() -> Option<PathBuf> {
    std::env::var("CLAUDE_CONFIG_DIR")
        .ok()
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var("ORGTREE_FAKECLI_HOME").ok().filter(|s| !s.is_empty()).map(|h| PathBuf::from(h).join(".claude")))
}

fn transcript(cli: &Cli, role: &str, text: &str) {
    let Some(base) = config_base() else { return };
    let dir = base.join("projects").join(project_dir(&cli.cwd));
    let _ = std::fs::create_dir_all(&dir);
    let line = if role == "user" {
        json!({ "type": "user", "message": { "role": "user", "content": text }, "sessionId": cli.session,
                "uuid": cli.uuid(), "timestamp": iso_now(), "cwd": cli.cwd })
    } else {
        json!({ "type": "assistant", "message": { "role": "assistant", "model": cli.model,
                                                  "content": [{ "type": "text", "text": text }] },
                "sessionId": cli.session, "uuid": cli.uuid(), "timestamp": iso_now(), "cwd": cli.cwd })
    };
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(dir.join(format!("{}.jsonl", cli.session))) {
        let _ = writeln!(f, "{line}");
    }
}

/// A `{"spawn": "<command>"}` step: start the command through a shell (cmd
/// on Windows, sh elsewhere) and leave it running, in this process's group
/// and session as a real CLI's tool child would be. What to log as
/// `spawned` (the child's pid is `child_pid`: every log line's `pid` is
/// this process's own).
pub fn spawn_shell(command: &str) -> Value {
    let mut c = if cfg!(windows) {
        let mut c = std::process::Command::new("cmd");
        c.args(["/D", "/C", command]);
        c
    } else {
        let mut c = std::process::Command::new("sh");
        c.args(["-c", command]);
        c
    };
    c.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    match c.spawn() {
        Ok(child) => json!({ "child_pid": child.id(), "command": command }),
        Err(e) => json!({ "child_pid": null, "command": command, "error": e.to_string() }),
    }
}

// ------------------------------------------------------------ background tasks

/// Where the CLI writes a background task's output (Claude Code 2.1.292):
/// `<temp>/claude/<project>/<session>/tasks/<task>.output`.
fn task_file(cli: &Cli, task: &str) -> PathBuf {
    std::env::temp_dir().join("claude").join(project_dir(&cli.cwd)).join(&cli.session).join("tasks").join(format!("{task}.output"))
}

/// A `{"bg": {...}}` step: a call run in the background as Claude Code
/// 2.1.292 reports one (measured 2026-10-14): the call, the live set
/// (`background_tasks_changed`) and `task_started` (`is_backgrounded`), then
/// the call's result naming the task and its output file. The task ends
/// `finish_ms` later on a thread of its own (`bg_finish`).
fn bg_step(cli: &Arc<Cli>, turn: &mut Turn, step: &Value) {
    let bg = &step["bg"];
    let task = bg["task"].as_str().map(str::to_string).unwrap_or_else(|| format!("bfake{}", cli.next()));
    let tool = bg["id"].as_str().map(str::to_string).unwrap_or_else(|| format!("toolu_fake_{}", cli.next()));
    let agent = bg["agent"].as_bool() == Some(true);
    let command = bg["command"].as_str().unwrap_or("sleep 5").to_string();
    let file = task_file(cli, &task);
    let row = json!({ "task_id": task, "task_type": if agent { "local_agent" } else { "local_bash" }, "description": command });
    let live = {
        let mut l = cli.bg_live.lock().unwrap();
        l.push(row.clone());
        l.clone()
    };
    let (name, mut args, text) = if agent {
        ("Agent", json!({ "description": command, "prompt": command, "run_in_background": true }),
         format!("Async agent launched successfully. agentId: {task}"))
    } else {
        if let Some(parent) = file.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(&file, "");
        ("Bash", json!({ "command": command, "run_in_background": true }),
         format!("Command running in background with ID: {task}. Output is being written to: {}. You will be notified when it \
                  completes. To check interim output, use Read on that file path.", file.display()))
    };
    if let Some(d) = bg["description"].as_str() {
        args["description"] = json!(d);
    }
    let call = json!({ "tool": name, "id": tool, "args": args, "result": text, "before_result": [
        { "type": "system", "subtype": "background_tasks_changed", "tasks": live },
        { "type": "system", "subtype": "task_started", "task_id": task, "tool_use_id": tool, "description": command,
          "is_backgrounded": true, "task_type": row["task_type"] },
    ] });
    tool_use(cli, turn, &call);
    cli.log("bg_started", json!({ "task": task, "tool": tool, "file": file, "agent": agent }));
    let finish_ms = bg["finish_ms"].as_u64().unwrap_or(3000);
    let (cli, spec) = (cli.clone(), bg.clone());
    std::thread::spawn(move || bg_finish(&cli, &task, &tool, &command, &file, agent, &spec, finish_ms));
}

/// A background task's end, `finish_ms` after it started: its output file,
/// then `task_updated`, `task_notification` and the live set (the order
/// measured on 2.1.292), then the hand-over: a turn running takes it at its
/// next step (unless `miss_running_turn`: it ended during that turn's last
/// model step), else the CLI starts a turn of its own (`own_turn`).
#[allow(clippy::too_many_arguments)]
fn bg_finish(cli: &Arc<Cli>, task: &str, tool: &str, command: &str, file: &Path, agent: bool, spec: &Value, finish_ms: u64) {
    std::thread::sleep(Duration::from_millis(finish_ms));
    let status = spec["status"].as_str().unwrap_or("completed").to_string();
    let code = spec["exit_code"].as_i64().unwrap_or(if status == "completed" { 0 } else { 1 });
    if !agent {
        let _ = std::fs::write(file, spec["output"].as_str().unwrap_or("done"));
    }
    let summary = match (agent, status.as_str()) {
        (true, s) => format!("Agent \"{command}\" {s}"),
        (false, "completed") => format!("Background command \"{command}\" completed (exit code {code})"),
        (false, "failed") => format!("Background command \"{command}\" failed with exit code {code}"),
        (false, s) => format!("Background command \"{command}\" was {s}"),
    };
    let live = {
        let mut l = cli.bg_live.lock().unwrap();
        l.retain(|r| r["task_id"].as_str() != Some(task));
        l.clone()
    };
    cli.emit(json!({ "type": "system", "subtype": "task_updated", "task_id": task,
                     "patch": { "status": status, "end_time": now_ms() as u64 } }));
    cli.emit(json!({ "type": "system", "subtype": "task_notification", "task_id": task, "tool_use_id": tool, "status": status,
                     "output_file": if agent { String::new() } else { file.to_string_lossy().to_string() }, "summary": summary }));
    cli.emit(json!({ "type": "system", "subtype": "background_tasks_changed", "tasks": live }));
    let miss = spec["miss_running_turn"].as_bool() == Some(true);
    let running = {
        // queued and checked under one lock: a turn starting now takes it
        let mut pending = cli.bg_pending.lock().unwrap();
        pending.push(json!({ "task": task, "tool": tool, "miss": miss }));
        cli.turn_running.load(Ordering::SeqCst)
    };
    cli.log("bg_finished", json!({ "task": task, "status": status, "running": running, "miss": miss }));
    if !running {
        if let Some(tx) = cli.wake.lock().unwrap().as_ref() {
            let _ = tx.send(Msg::Background);
        }
    }
}

/// Mark a turn running (or not), in step with `bg_finish`'s check.
fn set_turn_running(cli: &Cli, on: bool) {
    let _pending = cli.bg_pending.lock().unwrap();
    cli.turn_running.store(on, Ordering::SeqCst);
}

/// The running turn takes the background notifications waiting: all of them
/// at its start, else all but those that ended during a last model step.
fn take_bg(cli: &Cli, how: &str, all: bool) {
    let taken: Vec<Value> = {
        let mut p = cli.bg_pending.lock().unwrap();
        let (take, keep): (Vec<Value>, Vec<Value>) = p.drain(..).partition(|n| all || n["miss"] != true);
        *p = keep;
        take
    };
    for n in taken {
        cli.log("bg_delivered", json!({ "task": n["task"], "into": "turn", "how": how }));
    }
}

/// A turn the CLI starts by itself to hand the model the background
/// notifications no turn took (measured on 2.1.292: 40-110 ms after the
/// notification, or right after the turn that missed it). Interrupted at its
/// `system init`, as the engine does, it ends with `[Request interrupted by
/// user]` and `error_during_execution` with no usage, and the notification
/// stays in the session (taken once). Not interrupted within 400 ms, it makes
/// a model step and answers.
fn own_turn(cli: &Arc<Cli>, tools: &[String], native: &[String]) {
    let taken: Vec<Value> = std::mem::take(&mut *cli.bg_pending.lock().unwrap());
    if taken.is_empty() {
        return;
    }
    set_turn_running(cli, true);
    cli.interrupted.store(false, Ordering::SeqCst);
    let tasks: Vec<Value> = taken.iter().map(|n| n["task"].clone()).collect();
    cli.log("own_turn", json!({ "tasks": tasks }));
    let mut tool_names: Vec<Value> = native.iter().map(|t| json!(t)).collect();
    tool_names.extend(tools.iter().map(|t| json!(format!("mcp__orgtree__{t}"))));
    cli.emit(json!({ "type": "system", "subtype": "init", "cwd": cli.cwd, "tools": tool_names,
                     "mcp_servers": [{ "name": "orgtree", "status": "connected" }], "model": cli.model,
                     "permissionMode": "default", "slash_commands": ["compact"], "apiKeySource": "none",
                     "claude_code_version": VERSION, "output_style": "default", "agents": [], "skills": [], "plugins": [] }));
    let how = if cli.pause(400) {
        let mut turn = Turn { started: Instant::now(), texts: vec![], calls: 0, usage: default_usage(false, 40), cost: 0.004, result: None };
        emit_text(cli, &mut turn, "text", "Background task completed.", 24, 0);
        finish(cli, &mut turn, &mut 0.0);
        "the CLI's own turn ran"
    } else {
        cli.emit(json!({ "type": "user", "parent_tool_use_id": null,
                         "message": { "role": "user", "content": [{ "type": "text", "text": "[Request interrupted by user]" }] } }));
        cli.emit(json!({ "type": "result", "subtype": "error_during_execution", "is_error": true, "duration_ms": 10,
                         "duration_api_ms": 0, "num_turns": 2, "result": "", "stop_reason": null, "session_id": cli.session,
                         "total_cost_usd": 0, "permission_denials": [],
                         "usage": { "input_tokens": 0, "cache_creation_input_tokens": 0, "cache_read_input_tokens": 0, "output_tokens": 0 } }));
        "into an interrupted turn of the CLI's own"
    };
    for t in tasks {
        cli.log("bg_delivered", json!({ "task": t, "into": "own", "how": how }));
    }
    set_turn_running(cli, false);
}

fn run_turn(cli: &Arc<Cli>, prompt: &str, tools: &[String], native: &[String], first: &mut bool, cost: &mut f64) {
    cli.interrupted.store(false, Ordering::SeqCst);
    set_turn_running(cli, true);
    take_bg(cli, "into the client's turn", true);
    let (script, steps) = pick(cli, prompt);
    let effort = cli.effort.lock().unwrap().clone();
    cli.log("turn", json!({ "script": script, "prompt": prompt, "steps": steps.len(), "effort": effort }));
    transcript(cli, "user", prompt);
    let mut tool_names: Vec<Value> = native.iter().map(|t| json!(t)).collect();
    tool_names.extend(tools.iter().map(|t| json!(format!("mcp__orgtree__{t}"))));
    cli.emit(json!({ "type": "system", "subtype": "init", "cwd": cli.cwd, "tools": tool_names,
                     "mcp_servers": [{ "name": "orgtree", "status": "connected" }], "model": cli.model,
                     "permissionMode": "default", "slash_commands": ["compact"], "apiKeySource": "none",
                     "claude_code_version": VERSION, "output_style": "default", "agents": [], "skills": [], "plugins": [] }));
    let mut turn = Turn { started: Instant::now(), texts: vec![], calls: 0, usage: default_usage(*first, 200), cost: 0.0125, result: None };
    *first = false;
    for step in &steps {
        if cli.interrupted.load(Ordering::SeqCst) {
            break;
        }
        // a model step begins: it takes the background notifications waiting
        take_bg(cli, "into the running turn", false);
        cli.log("step", json!({ "step": step }));
        if let Some(t) = step["text"].as_str() {
            let delay = step["delay_ms"].as_u64().unwrap_or(0);
            let chunk = step["chunk"].as_u64().unwrap_or(24) as usize;
            if !emit_text(cli, &mut turn, "text", t, chunk, delay) {
                break;
            }
        } else if let Some(t) = step["thinking"].as_str() {
            if !emit_text(cli, &mut turn, "thinking", t, 32, step["delay_ms"].as_u64().unwrap_or(0)) {
                break;
            }
        } else if step.get("tool").is_some() {
            tool_use(cli, &mut turn, step);
        } else if step.get("bg").is_some() {
            bg_step(cli, &mut turn, step);
        } else if let Some(p) = step.get("poll_mail") {
            // tool boundaries until the engine hands mail over (or time runs out)
            let every = p["every_ms"].as_u64().unwrap_or(2000);
            let until = Instant::now() + Duration::from_millis(p["timeout_ms"].as_u64().unwrap_or(30_000));
            let mut got = false;
            while Instant::now() < until && !got {
                if !cli.pause(every) {
                    break;
                }
                let s = json!({ "tool": "Bash", "args": { "command": "sleep 1", "description": "fake poll" }, "result": "" });
                got = tool_use(cli, &mut turn, &s).is_some();
            }
            cli.log("poll_mail", json!({ "delivered": got }));
        } else if let Some(ms) = step["sleep_ms"].as_u64() {
            if !cli.pause(ms) {
                break;
            }
        } else if let Some(c) = step["spawn"].as_str() {
            cli.log("spawned", spawn_shell(c));
        } else if let Some(code) = step.get("exit") {
            let code = code.as_i64().unwrap_or(1) as i32;
            cli.log("exit", json!({ "code": code, "why": "scripted" }));
            std::process::exit(code);
        } else if step["hang"].as_bool() == Some(true) {
            cli.log("hang", json!({}));
            while cli.pause(1000) {}
        } else if let Some(u) = step.get("usage") {
            if let (Some(cur), Some(add)) = (turn.usage.as_object_mut(), u.as_object()) {
                for (k, v) in add {
                    cur.insert(k.clone(), v.clone());
                }
            }
            if let Some(c) = step["cost_usd"].as_f64() {
                turn.cost = c;
            }
        } else if let Some(r) = step.get("result") {
            turn.result = r.as_object().cloned();
            break;
        } else if let Some(sys) = step.get("system").and_then(Value::as_object) {
            let mut v = json!({ "type": "system" });
            for (k, val) in sys {
                v[k] = val.clone();
            }
            cli.emit(v);
        } else if let Some(info) = step.get("rate_limit") {
            cli.emit(json!({ "type": "rate_limit_event", "rate_limit_info": info }));
        } else if let Some(raw) = step.get("raw") {
            cli.emit(raw.clone());
        } else {
            cli.log("unknown_step", json!({ "step": step }));
        }
    }
    if cli.interrupted.load(Ordering::SeqCst) {
        turn.result = Some(
            json!({ "subtype": "error_during_execution", "is_error": true, "text": "", "stop_reason": null })
                .as_object()
                .cloned()
                .unwrap(),
        );
        cli.log("interrupted", json!({}));
    }
    if let Some(t) = turn.texts.last() {
        transcript(cli, "assistant", t);
    }
    finish(cli, &mut turn, cost);
    set_turn_running(cli, false);
    cli.log("turn_end", json!({ "script": script, "ms": turn.started.elapsed().as_millis() as u64 }));
}

// ------------------------------------------------------------ the process

fn prompt_text(v: &Value) -> String {
    match &v["message"]["content"] {
        Value::String(s) => s.clone(),
        Value::Array(a) => a.iter().filter_map(|b| b["text"].as_str()).collect::<Vec<_>>().join("\n"),
        _ => String::new(),
    }
}

fn reader(cli: Arc<Cli>, tx: mpsc::Sender<Msg>) {
    let stdin = std::io::stdin();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let Ok(v) = serde_json::from_str::<Value>(&line) else {
            cli.log("recv_raw", json!({ "line": line }));
            continue;
        };
        cli.log("recv", json!({ "line": v }));
        match v["type"].as_str() {
            Some("control_response") => {
                let id = v["response"]["request_id"].as_str().unwrap_or("").to_string();
                if let Some(w) = cli.waiters.lock().unwrap().remove(&id) {
                    let _ = w.send(v["response"].clone());
                }
            }
            Some("control_request") => {
                let id = v["request_id"].as_str().unwrap_or("").to_string();
                let req = &v["request"];
                match req["subtype"].as_str() {
                    Some("initialize") => {
                        // a proof can make the CLI slow to start, as a real one
                        // is under load: an `initialize-delay-ms` file in the
                        // fake CLI's folder delays this answer
                        if let Some(ms) = std::env::var("ORGTREE_FAKECLI_DIR").ok().filter(|s| !s.is_empty())
                            .and_then(|d| std::fs::read_to_string(Path::new(&d).join("initialize-delay-ms")).ok())
                            .and_then(|s| s.trim().parse::<u64>().ok())
                        {
                            std::thread::sleep(Duration::from_millis(ms.min(60_000)));
                        }
                        let mut ids = Vec::new();
                        if let Some(hooks) = req["hooks"].as_object() {
                            for (event, list) in hooks.iter().filter_map(|(e, l)| l.as_array().map(|l| (e, l))) {
                                for m in list {
                                    let matcher = m["matcher"].as_str().map(str::to_string);
                                    for cb in m["hookCallbackIds"].as_array().cloned().unwrap_or_default() {
                                        if let Some(s) = cb.as_str() {
                                            ids.push((event.clone(), s.to_string(), matcher.clone()));
                                        }
                                    }
                                }
                            }
                        }
                        *cli.hook_ids.lock().unwrap() = ids;
                        cli.respond(&id, json!({ "commands": [], "output_style": "default",
                                                 "available_output_styles": ["default"], "models": [],
                                                 "account": { "subscriptionType": "fake" } }));
                        let _ = tx.send(Msg::Init);
                    }
                    Some("interrupt") => {
                        cli.interrupted.store(true, Ordering::SeqCst);
                        cli.respond(&id, json!({}));
                    }
                    Some("apply_flag_settings") => {
                        if let Some(level) = req["settings"]["effortLevel"].as_str() {
                            *cli.effort.lock().unwrap() = Some(level.to_string());
                        }
                        cli.respond(&id, json!({}));
                    }
                    Some("mcp_status") => {
                        cli.respond(&id, json!({ "mcpServers": [{ "name": "orgtree", "status": "connected" }] }));
                    }
                    _ => cli.respond(&id, json!({})),
                }
            }
            Some("user") => {
                let _ = tx.send(Msg::Prompt(prompt_text(&v)));
            }
            _ => {}
        }
    }
    let _ = tx.send(Msg::Eof);
}

fn claude(raw: &[String]) -> i32 {
    let args = parse_args(raw);
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    skills_probe::observe(&cwd, &args.add_dirs.iter().map(|p| PathBuf::from(p).join(".claude/skills")).collect::<Vec<_>>());
    let agent = std::env::var("ORGTREE_AGENT")
        .ok()
        .filter(|s| !s.is_empty())
        .or_else(|| cwd.file_name().map(|n| n.to_string_lossy().to_string()))
        .unwrap_or_else(|| "agent".into());
    let dir = std::env::var("ORGTREE_FAKECLI_DIR").ok().filter(|s| !s.is_empty()).map(PathBuf::from);
    let log = dir.as_ref().and_then(|d| {
        let p = d.join("log");
        let _ = std::fs::create_dir_all(&p);
        std::fs::OpenOptions::new().create(true).append(true).open(p.join(format!("{agent}.jsonl"))).ok()
    });
    let resumed = args.resume.clone().or(args.session_id.clone()).unwrap_or_else(|| format!("fake-{}", now_ms()));
    // --fork-session: like the real CLI, a copy of the resumed transcript under a new id
    let session = if args.fork && args.resume.is_some() { format!("fork-{}-{}", now_ms(), std::process::id()) } else { resumed.clone() };
    let cli = Arc::new(Cli {
        out: Mutex::new(std::io::stdout()),
        log: Mutex::new(log),
        waiters: Mutex::new(HashMap::new()),
        hook_ids: Mutex::new(Vec::new()),
        interrupted: AtomicBool::new(false),
        seq: AtomicU64::new(0),
        agent: agent.clone(),
        session: session.clone(),
        model: args.model.clone(),
        cwd: cwd.clone(),
        dir,
        wake: Mutex::new(None),
        turn_running: AtomicBool::new(false),
        bg_live: Mutex::new(Vec::new()),
        bg_pending: Mutex::new(Vec::new()),
        effort: Mutex::new(args.effort.clone()),
    });
    // the CLI's own tools, as its init event lists them
    let native: Vec<String> = ["Task", "Bash", "PowerShell", "Glob", "Grep", "Read", "Edit", "Write", "TodoWrite"]
        .iter()
        .filter(|t| **t != "PowerShell" || powershell_tool())
        .filter(|t| !args.disallowed.iter().any(|d| d == *t))
        .map(|t| t.to_string())
        .collect();
    let env_of = |k: &str| std::env::var(k).ok();
    cli.log("start", json!({ "args": raw, "cwd": cwd, "session": session, "resumed": args.resume.is_some(),
                              "tools": native,
                              // like the real CLI, the cwd's CLAUDE.md is read once, at process start
                              "claude_md": std::fs::read_to_string(cwd.join("CLAUDE.md")).ok(),
                              // Current engine identity uses this file, not CLAUDE.md.
                              "append_system_prompt": args.append_system_prompt_file.as_ref().and_then(|p|std::fs::read_to_string(p).ok()),
                              "env": { "CLAUDE_CODE_USE_POWERSHELL_TOOL": env_of("CLAUDE_CODE_USE_POWERSHELL_TOOL"),
                                       "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC": env_of("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC"),
                                       "CLAUDE_CODE_GB_DISK_CACHE_WHEN_TELEMETRY_OFF": env_of("CLAUDE_CODE_GB_DISK_CACHE_WHEN_TELEMETRY_OFF"),
                                       "ORGTREE_NODE": env_of("ORGTREE_NODE"),
                                       // a gateway seat's endpoint and WHICH key it got: only the
                                       // key's last 6 characters, never the key (rig keys are fake)
                                       "ANTHROPIC_BASE_URL": env_of("ANTHROPIC_BASE_URL"),
                                       "auth_token_tail": env_of("ANTHROPIC_AUTH_TOKEN").map(|t| {
                                           let c: Vec<char> = t.chars().collect();
                                           c[c.len().saturating_sub(6)..].iter().collect::<String>()
                                       }) },
                              "forked_from": if args.fork { args.resume.clone() } else { None }, "max_turns": args.max_turns,
                              "model": args.model, "permission_mode": args.permission_mode, "effort": args.effort,
                              "add_dirs": args.add_dirs, "unknown_args": args.unknown,
                              "org": std::env::var("ORGTREE_ORG").ok(),
                              "config_dir_set": std::env::var("CLAUDE_CONFIG_DIR").is_ok(),
                              "config_dir": std::env::var("CLAUDE_CONFIG_DIR").ok(),
                              "api_key_set": std::env::var("ANTHROPIC_API_KEY").map(|k| !k.is_empty()).unwrap_or(false),
                              "oauth_token_set": std::env::var("CLAUDE_CODE_OAUTH_TOKEN").is_ok() }));
    // like the real CLI: --resume finds its transcript under this config folder or fails
    if let Some(sid) = &args.resume {
        if let Some(base) = config_base() {
            let file = base.join("projects").join(project_dir(&cwd)).join(format!("{sid}.jsonl"));
            if !file.is_file() {
                eprintln!("No conversation found with session ID: {sid}");
                cli.log("exit", json!({ "code": 1, "why": "no transcript for --resume", "looked": file }));
                return 1;
            }
            if session != *sid {
                let _ = std::fs::copy(&file, file.with_file_name(format!("{session}.jsonl")));
            }
        }
    }
    let (tx, rx) = mpsc::channel();
    *cli.wake.lock().unwrap() = Some(tx.clone());
    {
        let cli = cli.clone();
        std::thread::spawn(move || reader(cli, tx));
    }
    let state_file = cli.path("state").map(|d| d.join(format!("{agent}.json")));
    let mut cost = state_file
        .as_ref()
        .and_then(|p| load_json(p))
        .and_then(|s| s["cost"][&session].as_f64())
        .unwrap_or(0.0);
    let mut first = args.resume.is_none();
    let mut tools: Vec<String> = Vec::new();
    for msg in rx {
        match msg {
            Msg::Init => {
                // the real CLI connects its SDK MCP servers right after initialize
                let rpc = |method: &str, id: Option<u64>| {
                    let mut m = json!({ "jsonrpc": "2.0", "method": method, "params": {} });
                    if let Some(i) = id {
                        m["id"] = json!(i);
                    }
                    if method == "initialize" {
                        m["params"] = json!({ "protocolVersion": "2025-06-18", "capabilities": {},
                                              "clientInfo": { "name": "orgtree-fakecli", "version": "0.1.0" } });
                    }
                    json!({ "subtype": "mcp_message", "server_name": "orgtree", "message": m })
                };
                let _ = cli.request(rpc("initialize", Some(cli.next())), Duration::from_secs(30));
                let _ = cli.request(rpc("notifications/initialized", None), Duration::from_secs(30));
                let mut work_props: Vec<String> = Vec::new();
                if let Some(r) = cli.request(rpc("tools/list", Some(cli.next())), Duration::from_secs(30)) {
                    let tools_arr = r["response"]["mcp_response"]["result"]["tools"].as_array();
                    tools = tools_arr
                        .map(|a| a.iter().filter_map(|t| t["name"].as_str().map(str::to_string)).collect())
                        .unwrap_or_default();
                    work_props = tools_arr
                        .and_then(|a| a.iter().find(|t| t["name"].as_str() == Some("orgtree_work")))
                        .and_then(|t| t.pointer("/inputSchema/properties").and_then(Value::as_object))
                        .map(|o| o.keys().cloned().collect())
                        .unwrap_or_default();
                }
                cli.log("mcp_ready", json!({ "tools": tools.len(), "work_props": work_props }));
            }
            Msg::Prompt(text) => {
                run_turn(&cli, &text, &tools, &native, &mut first, &mut cost);
                if let Some(p) = &state_file {
                    let mut s = load_json(p).unwrap_or_else(|| json!({}));
                    s["cost"][&session] = json!(cost);
                    save_json(p, &s);
                }
                // notifications that ended during the turn's last model step
                own_turn(&cli, &tools, &native);
            }
            Msg::Background => own_turn(&cli, &tools, &native),
            Msg::Eof => {
                // like the real CLI (2.1.292): background tasks still running when
                // its input ends are waited for and handed over before it exits
                let running = cli.bg_live.lock().unwrap().len();
                if running > 0 {
                    cli.log("drain", json!({ "running": running }));
                    while !cli.bg_live.lock().unwrap().is_empty() {
                        std::thread::sleep(Duration::from_millis(50));
                    }
                    std::thread::sleep(Duration::from_millis(50));
                    own_turn(&cli, &tools, &native);
                }
                break;
            }
        }
    }
    cli.log("exit", json!({ "code": 0, "why": "stdin closed" }));
    0
}

fn main() {
    let raw: Vec<String> = std::env::args().skip(1).collect();
    // started as codex.exe or agy.exe (the rig copies this binary to every
    // name), or with the app-server subcommand anywhere (`-c` overrides come first)
    let stem = std::env::args()
        .next()
        .and_then(|a0| Path::new(&a0).file_stem().map(|s| s.to_string_lossy().to_lowercase()))
        .unwrap_or_default();
    let version = matches!(raw.first().map(String::as_str), Some("--version") | Some("-v"));
    let code = if stem == "agy" && raw.is_empty() && std::env::var("AGY_CLI_CDE_AUTH_ACTION").as_deref() == Ok("check") {
        agy::auth_check()
    } else if stem == "agy" && raw.first().map(String::as_str) == Some("login") && raw.iter().any(|a| a == "--status") {
        agy::login_status(&raw)
    } else if stem == "agy" && raw.first().map(String::as_str) == Some("acp") {
        agy_acp::run(&raw)
    } else if stem == "agy" && agy::background_control(&raw) {
        0
    } else if raw.first().map(String::as_str) == Some("acp-hold") {
        // memory in use, so that ending it takes a moment, as with the real one
        let used = vec![1u8; 256 << 20];
        std::thread::sleep(std::time::Duration::from_secs(120));
        std::hint::black_box(used);
        0
    } else if raw.first().map(String::as_str) == Some("acp") {
        acp::run()
    } else if raw.iter().any(|a| a == "app-server") {
        codex::run(&raw)
    } else if stem.starts_with("muse") && raw.first().map(String::as_str) == Some("serve") {
        // `muse serve`: the engine's Muse host (an MSP session or a metadata probe)
        muse::run(&raw)
    } else if version {
        // a proof can hold the engine's start-up sign-in check open: a
        // `version-delay-ms` file in the fake CLI's folder delays the answer
        let delay = std::env::var("ORGTREE_FAKECLI_DIR").ok().filter(|s| !s.is_empty())
            .and_then(|d| std::fs::read_to_string(Path::new(&d).join("version-delay-ms")).ok())
            .and_then(|s| s.trim().parse::<u64>().ok());
        if let Some(ms) = delay {
            std::thread::sleep(Duration::from_millis(ms));
        }
        let agy_ver = agy::version_string();
        println!("{}", match stem.as_str() { "codex" => codex::VERSION, "agy" => agy_ver.as_str(), s if s.starts_with("muse") => muse::VERSION, _ => VERSION });
        0
    } else if stem == "agy" {
        agy::run(&raw)
    } else {
        claude(&raw)
    };
    std::process::exit(code);
}
