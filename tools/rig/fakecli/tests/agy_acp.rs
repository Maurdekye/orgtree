use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let nonce = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
        let path = std::env::temp_dir().join(format!("orgtree-fakecli-acp-{tag}-{}-{nonce}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn copy_as(dir: &Path, stem: &str) -> PathBuf {
    let src = PathBuf::from(env!("CARGO_BIN_EXE_orgtree-fakecli"));
    let name = if cfg!(windows) { format!("{stem}.exe") } else { stem.to_string() };
    let dst = dir.join(name);
    std::fs::copy(&src, &dst).unwrap();
    dst
}

struct Harness {
    child: Child,
    stdin: Option<ChildStdin>,
    rx: mpsc::Receiver<Value>,
}

impl Harness {
    fn spawn(exe: &Path, args: &[&str], cwd: &Path, fake_dir: &Path, agent: &str) -> Self {
        let mut cmd = Command::new(exe);
        cmd.args(args)
            .current_dir(cwd)
            .env("ORGTREE_FAKECLI_DIR", fake_dir)
            .env("ORGTREE_AGENT", agent)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = cmd.spawn().unwrap();
        let stdin = child.stdin.take();
        let stdout = child.stdout.take().unwrap();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let reader = BufReader::new(stdout);
            for line in reader.lines() {
                let Ok(line) = line else { break };
                if let Ok(v) = serde_json::from_str::<Value>(line.trim()) {
                    let _ = tx.send(v);
                }
            }
        });
        Self { child, stdin, rx }
    }

    fn send(&mut self, v: Value) {
        let stdin = self.stdin.as_mut().unwrap();
        writeln!(stdin, "{v}").unwrap();
        stdin.flush().unwrap();
    }

    fn recv(&self, wait: Duration) -> Value {
        self.rx.recv_timeout(wait).expect("timed out waiting for fake agy acp frame")
    }

    fn recv_for_id(&self, id: &str, wait: Duration) -> (Vec<Value>, Value) {
        let mut updates = Vec::new();
        let deadline = std::time::Instant::now() + wait;
        loop {
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            let msg = self.rx.recv_timeout(left).unwrap_or_else(|_| panic!("timed out waiting for response id={id}"));
            if msg.get("method").is_none() && msg["id"].as_str() == Some(id) {
                return (updates, msg);
            }
            updates.push(msg);
        }
    }

    fn close(mut self) -> i32 {
        self.stdin.take();
        self.child.wait().unwrap().code().unwrap_or(-1)
    }
}

impl Drop for Harness {
    fn drop(&mut self) {
        self.stdin.take();
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn agy_acp_handshake_config_clamping_errors_and_opencode_dispatch_isolation() {
    let tmp = TempDir::new("handshake");
    let fake_dir = tmp.path().join("fake");
    let ws = tmp.path().join("ws");
    std::fs::create_dir_all(&fake_dir).unwrap();
    std::fs::create_dir_all(&ws).unwrap();

    // 1. agy.exe --version honors agy-auth.json version override.
    std::fs::write(fake_dir.join("agy-auth.json"), r#"{"version":"1.5.19"}"#).unwrap();
    let agy_exe = copy_as(tmp.path(), "agy");
    let ver_out = Command::new(&agy_exe)
        .arg("--version")
        .env("ORGTREE_FAKECLI_DIR", &fake_dir)
        .output()
        .unwrap();
    assert!(ver_out.status.success());
    assert!(String::from_utf8_lossy(&ver_out.stdout).starts_with("1.5.19"));

    // 2. Non-agy stem still dispatches `acp` to OpenCode's ACP peer (unchanged).
    let oc_exe = copy_as(tmp.path(), "opencode");
    let mut oc = Harness::spawn(&oc_exe, &["acp"], &ws, &fake_dir, "oc");
    oc.send(json!({"jsonrpc":"2.0","id":"1","method":"initialize","params":{"protocolVersion":1}}));
    let (_, init_oc) = oc.recv_for_id("1", Duration::from_secs(3));
    assert_eq!(init_oc["result"]["agentInfo"]["name"], "OpenCode");
    assert_eq!(oc.close(), 0);

    // 3. agy.exe acp handshake, large commands, tier meta, model/effort clamping and -32602 errors.
    std::fs::write(fake_dir.join("agy-auth.json"), r#"{"version":"1.5.30"}"#).unwrap();
    std::fs::write(ws.join("agy-acp-fixture.json"), r#"{"largeCommands":true}"#).unwrap();
    let mut h = Harness::spawn(&agy_exe, &["acp", "--dangerously-skip-permissions"], &ws, &fake_dir, "a1");
    h.send(json!({"jsonrpc":"2.0","id":"1","method":"initialize","params":{"protocolVersion":1}}));
    let (_, init) = h.recv_for_id("1", Duration::from_secs(3));
    assert_eq!(init["result"]["agentInfo"]["name"], "Antigravity ACP Server");
    assert_eq!(init["result"]["agentInfo"]["version"], "1.5.30");
    assert_eq!(init["result"]["agentCapabilities"]["promptCapabilities"]["image"], true);
    assert!(init["result"]["agentCapabilities"]["sessionCapabilities"]["resume"].is_object());
    assert!(init["result"]["agentCapabilities"]["sessionCapabilities"]["close"].is_object());

    h.send(json!({"jsonrpc":"2.0","id":"2","method":"session/new","params":{"cwd":ws,"mcpServers":[]}}));
    let (_, opened) = h.recv_for_id("2", Duration::from_secs(3));
    let sid = opened["result"]["sessionId"].as_str().unwrap().to_string();
    assert!(!sid.is_empty());
    assert_eq!(opened["result"]["_meta"]["antigravity"]["tier"]["name"], "CANARY_TIER_SECRET_DO_NOT_LOG");

    // 3 x ~15 KB available_commands_update + 1 usage_update right after session/new.
    let mut cmd_updates = 0usize;
    let mut saw_usage = false;
    for _ in 0..4 {
        let u = h.recv(Duration::from_secs(2));
        match u["params"]["update"]["sessionUpdate"].as_str() {
            Some("available_commands_update") => {
                assert!(u.to_string().len() > 10_000);
                cmd_updates += 1;
            }
            Some("usage_update") => {
                assert_eq!(u["params"]["update"]["size"], 1_048_576);
                saw_usage = true;
            }
            other => panic!("unexpected post-open update: {other:?}"),
        }
    }
    assert_eq!(cmd_updates, 3);
    assert!(saw_usage);

    // Select hydrogen + xhigh, then switch to carbon -> clamps xhigh to high without error.
    h.send(json!({"jsonrpc":"2.0","id":"3","method":"session/set_config_option","params":{"sessionId":sid,"configId":"model","value":"gemini-4-hydrogen"}}));
    let (_, r3) = h.recv_for_id("3", Duration::from_secs(2));
    assert_eq!(r3["result"]["configOptions"][0]["currentValue"], "gemini-4-hydrogen");

    h.send(json!({"jsonrpc":"2.0","id":"4","method":"session/set_config_option","params":{"sessionId":sid,"configId":"thought_level","value":"xhigh"}}));
    let (_, r4) = h.recv_for_id("4", Duration::from_secs(2));
    assert_eq!(r4["result"]["configOptions"][1]["currentValue"], "xhigh");

    h.send(json!({"jsonrpc":"2.0","id":"5","method":"session/set_config_option","params":{"sessionId":sid,"configId":"model","value":"gemini-4-carbon"}}));
    let (_, r5) = h.recv_for_id("5", Duration::from_secs(2));
    assert_eq!(r5["result"]["configOptions"][0]["currentValue"], "gemini-4-carbon");
    assert_eq!(r5["result"]["configOptions"][1]["currentValue"], "high");

    // Unsupported level -> -32602 with readable message.
    h.send(json!({"jsonrpc":"2.0","id":"6","method":"session/set_config_option","params":{"sessionId":sid,"configId":"thought_level","value":"max"}}));
    let (_, r6) = h.recv_for_id("6", Duration::from_secs(2));
    assert_eq!(r6["error"]["code"], -32602);
    assert!(r6["error"]["message"].as_str().unwrap().contains("not offered"));

    // Orchestrator omits thought_level completely.
    h.send(json!({"jsonrpc":"2.0","id":"7","method":"session/set_config_option","params":{"sessionId":sid,"configId":"model","value":"gemini-pro-orchestrator-neon"}}));
    let (_, r7) = h.recv_for_id("7", Duration::from_secs(2));
    let ids: Vec<&str> = r7["result"]["configOptions"].as_array().unwrap().iter().filter_map(|o| o["id"].as_str()).collect();
    assert!(!ids.contains(&"thought_level"));

    // session/close unbinds and rejects subsequent prompt with -32002.
    h.send(json!({"jsonrpc":"2.0","id":"8","method":"session/close","params":{"sessionId":sid}}));
    let (_, r8) = h.recv_for_id("8", Duration::from_secs(2));
    assert!(r8.get("result").is_some());
    h.send(json!({"jsonrpc":"2.0","id":"9","method":"session/prompt","params":{"sessionId":sid,"prompt":[{"type":"text","text":"after close"}]}}));
    let (_, r9) = h.recv_for_id("9", Duration::from_secs(2));
    assert_eq!(r9["error"]["code"], -32002);

    assert_eq!(h.close(), 0);
}

#[test]
fn agy_acp_steering_takeover_cancel_compact_image_and_resume() {
    let tmp = TempDir::new("steer");
    let fake_dir = tmp.path().join("fake");
    let ws = tmp.path().join("ws");
    std::fs::create_dir_all(&fake_dir).unwrap();
    std::fs::create_dir_all(&ws).unwrap();
    let agy_exe = copy_as(tmp.path(), "agy");

    std::fs::write(fake_dir.join("scenario.json"), json!({
        "agents": {
            "a2": {
                "turns": [
                    { "match": "steer-with-tool", "steps": [
                        { "usage": { "input": 1000, "cached": 500, "output": 50, "thought": 10 } },
                        { "tool": "run_command", "args": { "CommandLine": "echo hi" }, "run_ms": 120, "result": "hi" },
                        { "wait_steer_ms": 2000 }
                    ]},
                    { "match": "STEER-MSG", "steps": [
                        { "thought": "thinking after steer", "message_id": "step-t1" },
                        { "text": "steered-reply", "message_id": "step-a1" }
                    ]},
                    { "match": "cancel-me", "steps": [
                        { "tool": "run_command", "args": { "CommandLine": "ping" }, "run_ms": 5000, "result": "never" }
                    ]},
                    { "match": "bg-turn", "steps": [
                        { "background_ms": 80, "initial_text": "started", "after_text": "bg-done" }
                    ]},
                    { "match": "after-compact", "steps": [
                        { "text": "post-compact-ok" }
                    ]},
                    { "match": "img-prompt", "steps": [
                        { "text": "Red" }
                    ]}
                ]
            }
        }
    }).to_string()).unwrap();

    let mut h = Harness::spawn(&agy_exe, &["acp", "--dangerously-skip-permissions"], &ws, &fake_dir, "a2");
    h.send(json!({"jsonrpc":"2.0","id":"1","method":"initialize","params":{"protocolVersion":1}}));
    let _ = h.recv_for_id("1", Duration::from_secs(2));
    h.send(json!({"jsonrpc":"2.0","id":"2","method":"session/new","params":{"cwd":ws,"mcpServers":[]}}));
    let (_, opened) = h.recv_for_id("2", Duration::from_secs(2));
    let sid = opened["result"]["sessionId"].as_str().unwrap().to_string();

    // 1. Steer takeover during tool: older prompt P answered immediately WITH first call's usage;
    // turnUsage restarts from 0 for S; S answered at turn end with later calls' usage.
    h.send(json!({"jsonrpc":"2.0","id":"p1","method":"session/prompt","params":{"sessionId":sid,"prompt":[{"type":"text","text":"steer-with-tool"}]}}));
    // Wait until tool_call in_progress arrives so 1 model call has finished.
    loop {
        let u = h.recv(Duration::from_secs(2));
        if u["params"]["update"]["sessionUpdate"] == "tool_call" {
            break;
        }
    }
    h.send(json!({"jsonrpc":"2.0","id":"s1","method":"session/prompt","params":{"sessionId":sid,"prompt":[{"type":"text","text":"STEER-MSG"}]}}));
    let (_, p1_res) = h.recv_for_id("p1", Duration::from_secs(2));
    assert_eq!(p1_res["result"]["stopReason"], "end_turn");
    assert_eq!(p1_res["result"]["usage"]["inputTokens"], 1000);
    let (s1_updates, s1_res) = h.recv_for_id("s1", Duration::from_secs(3));
    assert_eq!(s1_res["result"]["stopReason"], "end_turn");
    assert!(s1_updates.iter().any(|u| u["params"]["update"]["sessionUpdate"] == "agent_thought_chunk"));
    assert!(s1_updates.iter().any(|u| u["params"]["update"]["content"]["text"] == "steered-reply"));
    // S1 usage is strictly the post-takeover calls (not double-counting P1's 1000 input tokens).
    assert_eq!(s1_res["result"]["usage"]["inputTokens"], 1000);

    // 2. Cancel during running tool -> cancelled quickly on same PID.
    h.send(json!({"jsonrpc":"2.0","id":"c1","method":"session/prompt","params":{"sessionId":sid,"prompt":[{"type":"text","text":"cancel-me"}]}}));
    loop {
        let u = h.recv(Duration::from_secs(2));
        if u["params"]["update"]["sessionUpdate"] == "tool_call" {
            break;
        }
    }
    h.send(json!({"jsonrpc":"2.0","method":"session/cancel","params":{"sessionId":sid}}));
    let (_, c1_res) = h.recv_for_id("c1", Duration::from_secs(2));
    assert_eq!(c1_res["result"]["stopReason"], "cancelled");

    // 3. Background work keeps prompt open until after_text arrives.
    h.send(json!({"jsonrpc":"2.0","id":"bg1","method":"session/prompt","params":{"sessionId":sid,"prompt":[{"type":"text","text":"bg-turn"}]}}));
    let (bg_upds, bg_res) = h.recv_for_id("bg1", Duration::from_secs(3));
    assert_eq!(bg_res["result"]["stopReason"], "end_turn");
    assert!(bg_upds.iter().any(|u| u["params"]["update"]["content"]["text"] == "started"));
    assert!(bg_upds.iter().any(|u| u["params"]["update"]["content"]["text"] == "bg-done"));

    // 4. /compact while idle -> single usage_update (no assistant text), lowers occupancy on next turn.
    h.send(json!({"jsonrpc":"2.0","id":"cmp1","method":"session/prompt","params":{"sessionId":sid,"prompt":[{"type":"text","text":"/compact"}]}}));
    let (cmp_upds, cmp_res) = h.recv_for_id("cmp1", Duration::from_secs(2));
    assert_eq!(cmp_res["result"]["stopReason"], "end_turn");
    assert!(cmp_upds.iter().all(|u| u["params"]["update"]["sessionUpdate"] != "agent_message_chunk"));
    assert!(cmp_res["result"]["usage"]["inputTokens"].as_u64().unwrap() > 0);

    h.send(json!({"jsonrpc":"2.0","id":"post1","method":"session/prompt","params":{"sessionId":sid,"prompt":[{"type":"text","text":"after-compact"}]}}));
    let (post_upds, _) = h.recv_for_id("post1", Duration::from_secs(2));
    let post_used = post_upds.iter().find_map(|u| {
        (u["params"]["update"]["sessionUpdate"] == "usage_update")
            .then(|| u["params"]["update"]["used"].as_u64())
            .flatten()
    }).unwrap();
    assert!(post_used < 5000, "expected reduced post-compact occupancy, got {post_used}");

    // 5. Inline image accepted, and rejected with -32602 when fixture sets rejectImage.
    h.send(json!({"jsonrpc":"2.0","id":"img1","method":"session/prompt","params":{"sessionId":sid,"prompt":[
        {"type":"text","text":"img-prompt"},
        {"type":"image","mimeType":"image/png","data":"AAAA"}
    ]}}));
    let (_, img1_res) = h.recv_for_id("img1", Duration::from_secs(2));
    assert_eq!(img1_res["result"]["stopReason"], "end_turn");

    std::fs::write(ws.join("agy-acp-fixture.json"), r#"{"rejectImage":true}"#).unwrap();
    h.send(json!({"jsonrpc":"2.0","id":"img2","method":"session/prompt","params":{"sessionId":sid,"prompt":[
        {"type":"text","text":"img-prompt"},
        {"type":"image","mimeType":"image/png","data":"AAAA"}
    ]}}));
    let (_, img2_res) = h.recv_for_id("img2", Duration::from_secs(2));
    assert_eq!(img2_res["error"]["code"], -32602);
    assert_eq!(h.close(), 0);

    // 6. Fresh process: session/resume succeeds (no replay, resets model/effort) and session/load replays history before result.
    std::fs::write(ws.join("agy-acp-fixture.json"), r#"{}"#).unwrap();
    let mut h2 = Harness::spawn(&agy_exe, &["acp", "--dangerously-skip-permissions"], &ws, &fake_dir, "a2");
    h2.send(json!({"jsonrpc":"2.0","id":"1","method":"initialize","params":{"protocolVersion":1}}));
    let _ = h2.recv_for_id("1", Duration::from_secs(2));
    h2.send(json!({"jsonrpc":"2.0","id":"2","method":"session/resume","params":{"sessionId":sid,"cwd":ws,"mcpServers":[]}}));
    let (res_before, res_ans) = h2.recv_for_id("2", Duration::from_secs(2));
    assert_eq!(res_ans["result"]["sessionId"], sid);
    assert!(res_before.is_empty(), "session/resume must not replay history");
    assert_eq!(res_ans["result"]["configOptions"][0]["currentValue"], "gemini-4-neon");
    assert_eq!(h2.close(), 0);

    let mut h3 = Harness::spawn(&agy_exe, &["acp", "--dangerously-skip-permissions"], &ws, &fake_dir, "a2");
    h3.send(json!({"jsonrpc":"2.0","id":"1","method":"initialize","params":{"protocolVersion":1}}));
    let _ = h3.recv_for_id("1", Duration::from_secs(2));
    h3.send(json!({"jsonrpc":"2.0","id":"2","method":"session/load","params":{"sessionId":sid,"cwd":ws,"mcpServers":[]}}));
    let (load_before, load_ans) = h3.recv_for_id("2", Duration::from_secs(2));
    assert_eq!(load_ans["result"]["sessionId"], sid);
    assert!(load_before.iter().any(|u| u["params"]["update"]["content"]["text"] == "LOAD_REPLAY_MUST_NOT_APPEAR"));
    assert_eq!(h3.close(), 0);
}

#[test]
fn agy_acp_hook_deny_continues_turn_while_permission_reject_ends_turn() {
    let tmp = TempDir::new("rights");
    let fake_dir = tmp.path().join("fake");
    let ws = tmp.path().join("ws");
    std::fs::create_dir_all(ws.join(".agents")).unwrap();
    std::fs::create_dir_all(&fake_dir).unwrap();
    let agy_exe = copy_as(tmp.path(), "agy");

    // PreToolUse hook denies write_file only, allows run_command.
    // On Windows real `agy` passes the hooks.json command through Go's `cmd /D /C`
    // arg escaping (no quotes/spaces), so invoke a relative `.cmd` wrapper just
    // like Orgtree's `runtime/agy.rs` writes.
    let hook_cmd = if cfg!(windows) {
        std::fs::write(
            ws.join(".agents").join("deny-hook.cmd"),
            "@echo off\r\necho {\"decision\":\"deny\",\"reason\":\"orgtree: edit disabled\"}\r\n",
        )
        .unwrap();
        r#".agents\deny-hook.cmd"#
    } else {
        r#"printf '{"decision":"deny","reason":"orgtree: edit disabled"}'"#
    };
    std::fs::write(ws.join(".agents").join("hooks.json"), json!({
        "hooks": {
            "PreToolUse": [{
                "matcher": "write_file",
                "hooks": [{ "type": "command", "command": hook_cmd }]
            }]
        }
    }).to_string()).unwrap();

    std::fs::write(fake_dir.join("scenario.json"), json!({
        "agents": {
            "a3": {
                "turns": [
                    { "match": "hook-deny-turn", "steps": [
                        { "tool": "write_file", "args": { "Path": "x.txt", "Content": "hi" } },
                        { "text": "continued-after-hook-deny" }
                    ]},
                    { "match": "perm-reject-turn", "steps": [
                        { "tool": "run_command", "args": { "CommandLine": "echo blocked" } },
                        { "text": "MUST_NOT_RUN_AFTER_PERM_REJECT" }
                    ]}
                ]
            }
        }
    }).to_string()).unwrap();

    // Launch WITHOUT --dangerously-skip-permissions (narrowed seat).
    let mut h = Harness::spawn(&agy_exe, &["acp"], &ws, &fake_dir, "a3");
    h.send(json!({"jsonrpc":"2.0","id":"1","method":"initialize","params":{"protocolVersion":1}}));
    let _ = h.recv_for_id("1", Duration::from_secs(2));
    h.send(json!({"jsonrpc":"2.0","id":"2","method":"session/new","params":{"cwd":ws,"mcpServers":[]}}));
    let (_, opened) = h.recv_for_id("2", Duration::from_secs(2));
    let sid = opened["result"]["sessionId"].as_str().unwrap().to_string();

    // Turn 1: hook denies write_file -> NO permission request sent, turn continues to final text!
    h.send(json!({"jsonrpc":"2.0","id":"p1","method":"session/prompt","params":{"sessionId":sid,"prompt":[{"type":"text","text":"hook-deny-turn"}]}}));
    let (u1, r1) = h.recv_for_id("p1", Duration::from_secs(3));
    assert_eq!(r1["result"]["stopReason"], "end_turn");
    assert!(!u1.iter().any(|m| m["method"] == "session/request_permission"), "hook denial must preempt permission request");
    assert!(u1.iter().any(|m| m["params"]["update"]["rawOutput"].as_str().is_some_and(|s| s.contains("denied by pre-tool hook"))));
    let u1_text: String = u1.iter()
        .filter(|m| m["params"]["update"]["sessionUpdate"] == "agent_message_chunk")
        .filter_map(|m| m["params"]["update"]["content"]["text"].as_str())
        .collect();
    assert_eq!(u1_text, "continued-after-hook-deny");

    // Turn 2: run_command passes hook -> raises session/request_permission -> client rejects -> turn ends immediately with NO trailing text!
    h.send(json!({"jsonrpc":"2.0","id":"p2","method":"session/prompt","params":{"sessionId":sid,"prompt":[{"type":"text","text":"perm-reject-turn"}]}}));
    let mut saw_perm = false;
    let mut p2_text = String::new();
    loop {
        let msg = h.recv(Duration::from_secs(3));
        if msg["method"] == "session/request_permission" {
            saw_perm = true;
            let pid = msg["id"].clone();
            h.send(json!({"jsonrpc":"2.0","id":pid,"result":{"outcome":{"outcome":"selected","optionId":"deny"}}}));
        } else if msg.get("method").is_none() && msg["id"] == "p2" {
            assert_eq!(msg["result"]["stopReason"], "end_turn");
            break;
        } else if msg["params"]["update"]["sessionUpdate"] == "agent_message_chunk" {
            if let Some(t) = msg["params"]["update"]["content"]["text"].as_str() {
                p2_text.push_str(t);
            }
        }
    }
    assert!(saw_perm, "expected session/request_permission for run_command without skip flag");
    assert!(p2_text.is_empty(), "permission rejection must end the turn immediately without further model output, got: {p2_text:?}");
    assert_eq!(h.close(), 0);
}

/// The ACP fake logs each tool result with the same verdict fields as the stream-json fake (`agy.rs`): `denied`
/// for a hook denial, and `expect`/`ok` (and `expect_error`) for a step that names its expected answer. The Unix
/// agent-tools smoke (`.github/ci/unix/smoke-json.mjs` status-verdict, noshell-verdict) reads them; without them
/// both Antigravity lanes failed on v4.13.0 once ACP became the default (CI run 50085267648).
#[test]
fn agy_acp_tool_results_carry_the_smoke_verdict_fields() {
    let tmp = TempDir::new("verdict");
    let fake_dir = tmp.path().join("fake");
    let ws = tmp.path().join("ws");
    std::fs::create_dir_all(ws.join(".agents")).unwrap();
    std::fs::create_dir_all(&fake_dir).unwrap();
    let agy_exe = copy_as(tmp.path(), "agy");
    let hook_cmd = if cfg!(windows) {
        std::fs::write(
            ws.join(".agents").join("deny-hook.cmd"),
            "@echo off\r\necho {\"decision\":\"deny\",\"reason\":\"orgtree: no shell rights\"}\r\n",
        )
        .unwrap();
        r#".agents\deny-hook.cmd"#
    } else {
        r#"printf '{"decision":"deny","reason":"orgtree: no shell rights"}'"#
    };
    std::fs::write(ws.join(".agents").join("hooks.json"), json!({
        "hooks": { "PreToolUse": [{ "matcher": "run_command", "hooks": [{ "type": "command", "command": hook_cmd }] }] }
    }).to_string()).unwrap();
    std::fs::write(fake_dir.join("scenario.json"), json!({
        "agents": { "a4": { "turns": [{ "match": "verdict-turn", "steps": [
            { "tool": "run_command", "args": { "CommandLine": "echo hi" } },
            { "tool": "view_file", "args": { "AbsolutePath": "x" }, "result": "Status recorded: done", "expect": "status recorded" },
            { "tool": "view_file", "args": { "AbsolutePath": "y" }, "result": "something else", "expect": "status recorded" },
            { "tool": "view_file", "args": { "AbsolutePath": "z" }, "result": "boom", "is_error": true, "expect_error": true },
            { "text": "done" }
        ]}]}}
    }).to_string()).unwrap();

    let mut h = Harness::spawn(&agy_exe, &["acp", "--dangerously-skip-permissions"], &ws, &fake_dir, "a4");
    h.send(json!({"jsonrpc":"2.0","id":"1","method":"initialize","params":{"protocolVersion":1}}));
    let _ = h.recv_for_id("1", Duration::from_secs(2));
    h.send(json!({"jsonrpc":"2.0","id":"2","method":"session/new","params":{"cwd":ws,"mcpServers":[]}}));
    let (_, opened) = h.recv_for_id("2", Duration::from_secs(2));
    let sid = opened["result"]["sessionId"].as_str().unwrap().to_string();
    h.send(json!({"jsonrpc":"2.0","id":"p1","method":"session/prompt","params":{"sessionId":sid,"prompt":[{"type":"text","text":"verdict-turn"}]}}));
    let (_, r1) = h.recv_for_id("p1", Duration::from_secs(5));
    assert_eq!(r1["result"]["stopReason"], "end_turn");
    assert_eq!(h.close(), 0);

    let log = std::fs::read_to_string(fake_dir.join("log").join("a4.jsonl")).unwrap();
    let results: Vec<Value> = log.lines().filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter(|v| v["kind"] == "tool_result").collect();
    assert_eq!(results.len(), 4, "{log}");
    let denied = &results[0];
    assert_eq!((denied["tool"].as_str(), denied["is_error"].as_bool(), denied["denied"].as_bool()),
        (Some("run_command"), Some(true), Some(true)), "a hook denial: {denied}");
    assert!(denied["text"].as_str().unwrap().contains("denied by pre-tool hook"), "{denied}");
    assert_eq!((results[1]["ok"].as_bool(), results[1]["expect"].as_str(), results[1]["denied"].as_bool()),
        (Some(true), Some("status recorded"), Some(false)), "the expected answer, case-insensitive: {}", results[1]);
    assert_eq!(results[2]["ok"].as_bool(), Some(false), "another answer is not ok: {}", results[2]);
    assert_eq!((results[3]["ok"].as_bool(), results[3]["expect_error"].as_bool()), (Some(true), Some(true)), "{}", results[3]);
}
