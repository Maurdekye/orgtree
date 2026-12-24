//! Claude Code driver: one long-lived `claude -p` process per active agent,
//! speaking stream-json both ways. The agent's `orgtree_*` tools are an
//! in-process MCP server on the CLI's own control channel (`mcp_message`),
//! and mid-turn mail arrives through a PostToolUse hook callback on the same
//! channel — no HTTP, no tokens, no helper processes.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{anyhow, Context, Result};
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWriteExt, BufReader};
use tokio::process::Command;
use tokio::sync::{mpsc, oneshot};

use crate::engine::Engine;
use crate::runtime::session_host::{self, Launched};
use crate::runtime::{AgentMsg, AgentTx, Caller, Post};
use crate::winproc;

#[derive(Clone)]
pub struct SpawnSpec {
    pub exe: PathBuf,
    pub cwd: PathBuf,
    pub model: String,
    pub permission_mode: String,
    pub effort: Option<String>,
    pub identity_file: PathBuf,
    pub settings_file: PathBuf,
    pub mcp_file: PathBuf,
    pub disallowed: Vec<String>,
    pub allowed: Vec<String>,
    pub add_dirs: Vec<String>,
    /// Some(id) to resume, None to start the session named `new_session`
    pub resume: Option<String>,
    pub new_session: String,
    pub env: Vec<(String, String)>,
    pub env_remove: Vec<String>,
    /// a disposable prompt-cache read (3.x working cache keeper): the resumed
    /// session is forked (`--fork-session --max-turns 1`), a PreToolUse hook
    /// denies every tool in place of the mail hook, and no orgtree tool runs
    pub keepalive: bool,
    /// the Claude login this CLI runs on, as the per-login model lists key it
    /// (`providers::claude_login_key`): its `initialize` answer is that login's
    /// own list. None for a CLI that is not on a subscription sign-in of
    /// Anthropic's (OpenRouter, a language model server, a metered API key):
    /// its answer says nothing about a Claude login.
    pub models_login: Option<String>,
    /// started by the sign-in helper in the operator's signed-in session
    /// (`session_host::wanted`), else here
    pub host: Option<u32>,
}

impl std::fmt::Debug for SpawnSpec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let env: Vec<(String, String)> = self
            .env
            .iter()
            .map(|(k, v)| {
                let secret = ["KEY", "TOKEN", "SECRET", "PASSWORD", "CREDENTIAL"].iter().any(|w| k.to_ascii_uppercase().contains(w));
                (k.clone(), if secret { "*****".to_string() } else { v.clone() })
            })
            .collect();
        f.debug_struct("SpawnSpec")
            .field("exe", &self.exe)
            .field("cwd", &self.cwd)
            .field("model", &self.model)
            .field("permission_mode", &self.permission_mode)
            .field("effort", &self.effort)
            .field("disallowed", &self.disallowed)
            .field("allowed", &self.allowed)
            .field("add_dirs", &self.add_dirs)
            .field("resume", &self.resume)
            .field("new_session", &self.new_session)
            .field("env", &env)
            .field("env_remove", &self.env_remove)
            .field("keepalive", &self.keepalive)
            .field("models_login", &self.models_login)
            .field("host", &self.host)
            .finish()
    }
}

/// A running Claude process. Dropping it ends the process tree.
pub struct ClaudeProc {
    pub pid: u32,
    pub process: uuid::Uuid,
    stdin: mpsc::UnboundedSender<String>,
    /// fired (or dropped) to close the process's stdin: its signal to exit
    stdin_close: Option<oneshot::Sender<()>>,
    waiters: mpsc::UnboundedSender<(String, oneshot::Sender<Value>)>,
    child: Option<Launched>,
    job: Option<winproc::ChildJob>,
    pub session_id: String,
    /// the model it was started with (`--model`)
    pub model: String,
}

static REQ: AtomicU64 = AtomicU64::new(1);

#[cfg(test)]
mod fast_mode_tests {
    use super::*;

    #[tokio::test]
    async fn fast_mode_control_preserves_conversation_and_surfaces_refusal() {
        for (enabled,success) in [(true,true),(false,true),(true,false)] {
            let (stdin,mut sent)=mpsc::unbounded_channel::<String>();
            let (waiters,mut replies)=mpsc::unbounded_channel::<(String,oneshot::Sender<Value>)>();
            let proc=ClaudeProc { pid:0,process:uuid::Uuid::nil(),stdin,stdin_close:None,waiters,child:None,job:None,session_id:"same-session".into(),model:String::new() };
            let response=async {
                let frame:Value=serde_json::from_str(&sent.recv().await.unwrap()).unwrap();
                assert_eq!(frame["type"],"control_request");
                assert_eq!(frame["request"],json!({"subtype":"apply_flag_settings","settings":{"fastMode":enabled}}));
                let (_,reply)=replies.recv().await.unwrap();
                reply.send(if success { json!({"subtype":"success"}) } else { json!({"subtype":"error","error":"not eligible"}) }).unwrap();
            };
            let (applied,())=tokio::join!(proc.set_fast_mode(enabled),response);
            assert_eq!(applied.is_ok(),success);
            if !success { assert!(applied.unwrap_err().to_string().contains("not eligible")); }
            assert_eq!(proc.session_id,"same-session");
        }
    }
}

#[cfg(test)]
mod mcp_source_tests {
    use super::*;

    /// Claude Code reads the MCP servers in the user's own settings unless it is told not to. Orgtree's
    /// line for other programs is written there and acts as the user, so no agent may start without
    /// the flag: a new session, a resumed one or a cache read.
    #[test]
    fn every_agents_claude_is_given_its_servers_by_orgtree_alone() {
        for (resume, keepalive) in [(None, false), (Some("s-1"), false), (Some("s-1"), true)] {
            let spec = SpawnSpec { exe: "claude".into(), cwd: ".".into(), model: "sonnet".into(), permission_mode: "default".into(), effort: None,
                identity_file: "identity.md".into(), settings_file: "settings.json".into(), mcp_file: "servers.json".into(),
                disallowed: vec![], allowed: vec![], add_dirs: vec![], resume: resume.map(str::to_string), new_session: "s-2".into(),
                env: vec![], env_remove: vec![], keepalive, models_login: None, host: None };
            let command = command(&spec);
            let args: Vec<_> = command.as_std().get_args().map(|arg| arg.to_string_lossy().to_string()).collect();
            let at = args.iter().position(|arg| arg == "--strict-mcp-config").expect("the user's own MCP servers are left out");
            assert_eq!(args[at + 1..at + 3], ["--mcp-config", "servers.json"]);
            assert_eq!(args.iter().filter(|arg| *arg == "--mcp-config").count(), 1);
        }
    }
}

#[logged]
fn req_id(prefix: &str) -> String {
    format!("{prefix}_{}", REQ.fetch_add(1, Ordering::Relaxed))
}

/// The Claude command a spec starts, wherever it runs (`session_host::spawn`).
#[nolog]
fn command(spec: &SpawnSpec) -> Command {
    let mut cmd = Command::new(&spec.exe);
    cmd.arg("-p")
        .args(["--input-format", "stream-json", "--output-format", "stream-json"])
        .arg("--include-partial-messages")
        .arg("--verbose")
        .args(["--model", &spec.model])
        .args(["--permission-mode", &spec.permission_mode])
        .arg("--append-system-prompt-file")
        .arg(&spec.identity_file)
        .arg("--settings")
        .arg(&spec.settings_file)
        .arg("--strict-mcp-config")
        .arg("--mcp-config")
        .arg(&spec.mcp_file);
    if let Some(e) = &spec.effort {
        cmd.args(["--effort", e]);
    }
    if !spec.disallowed.is_empty() {
        cmd.arg("--disallowed-tools").arg(spec.disallowed.join(","));
    }
    if !spec.allowed.is_empty() {
        cmd.arg("--allowedTools").arg(spec.allowed.join(","));
    }
    for d in &spec.add_dirs {
        cmd.arg("--add-dir").arg(d);
    }
    match &spec.resume {
        Some(sid) => {
            cmd.args(["--resume", sid]);
            if spec.keepalive {
                cmd.args(["--fork-session", "--max-turns", "1"]);
            }
        }
        None => {
            cmd.args(["--session-id", &spec.new_session]);
        }
    }
    cmd.current_dir(&spec.cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    // Inherit no host Claude session or credential override. Authorized
    // account settings below are applied only after this cleanup (3.x clean_env).
    // Inspect names only; never log environment values.
    for (key, _) in std::env::vars_os() {
        let name = key.to_string_lossy().to_ascii_uppercase();
        if name.starts_with("CLAUDE_CODE_") || name == "CLAUDECODE" {
            cmd.env_remove(key);
        }
    }
    for k in &spec.env_remove {
        cmd.env_remove(k);
    }
    for (k, v) in &spec.env {
        cmd.env(k, v);
    }
    winproc::no_window(&mut cmd);
    winproc::own_group(&mut cmd);
    cmd
}

#[logged]
impl ClaudeProc {
    #[nolog]
    pub async fn spawn(
        engine: Arc<Engine>,
        spec: SpawnSpec,
        caller: Caller,
        actor: AgentTx,
    ) -> Result<ClaudeProc> {
        Self::spawn_as(engine, spec, caller, actor, uuid::Uuid::new_v4()).await
    }

    /// `spawn` under a process id chosen by the caller: an actor that
    /// launches off its loop knows which process's lines to hold until the
    /// CLI is its own (`Actor::launch_idle`).
    #[nolog]
    pub async fn spawn_as(
        engine: Arc<Engine>,
        spec: SpawnSpec,
        caller: Caller,
        actor: AgentTx,
        process: uuid::Uuid,
    ) -> Result<ClaudeProc> {
        let session_id = spec.resume.clone().unwrap_or_else(|| spec.new_session.clone());
        let (started, hosted) = session_host::spawn(&engine, spec.host, false, caller.agent_id, "Claude", |_| Ok(command(&spec)))
            .await
            .with_context(|| format!("could not start {}", spec.exe.display()))?;
        let session_host::Started { io, launched, job, pid } = started;
        tracing::info!(agent = caller.agent_id, pid, %process, provider = "Claude", hosted, "CLI started");
        let session_host::Io { mut stdin, stdout, stderr } = io;
        let child = launched;
        let (tx, mut rx) = mpsc::unbounded_channel::<String>();
        // the stdout reader keeps a sender too, so the channel never closes
        // while the process lives: closing stdin needs its own signal
        let (stdin_close, mut close_rx) = oneshot::channel::<()>();
        tokio::spawn(async move {
            loop {
                let line = tokio::select! {
                    biased;
                    _ = &mut close_rx => break,
                    line = rx.recv() => match line { Some(l) => l, None => break },
                };
                if stdin.write_all(line.as_bytes()).await.is_err() {
                    break;
                }
                if !line.ends_with('\n') && stdin.write_all(b"\n").await.is_err() {
                    break;
                }
                if stdin.flush().await.is_err() {
                    break;
                }
            }
            drop(stdin);
        });
        let client = crate::trace::agent_client(caller.agent_id, &caller.name);
        let proc_span = crate::trace::request(&client);
        tokio::spawn(tracing::Instrument::instrument(
            async move {
                let mut lines = BufReader::new(stderr).lines();
                while let Ok(Some(l)) = lines.next_line().await {
                    if !l.trim().is_empty() {
                        tracing::info!("claude stderr (pid {pid}): {l}");
                    }
                }
            },
            proc_span.clone(),
        ));
        let (wtx, wrx) = mpsc::unbounded_channel();
        let writer = tx.clone();
        let keepalive = spec.keepalive;
        tokio::spawn(tracing::Instrument::instrument(read_stdout(engine.clone(), stdout, caller, actor, process, writer, wrx, keepalive), proc_span));
        let proc = ClaudeProc { pid, process, stdin: tx, stdin_close: Some(stdin_close), waiters: wtx, child: Some(child), job, session_id,
                                model: spec.model.clone() };
        // Register the in-process MCP server and the mail hook before any turn
        // (a keepalive: the same server, so the request lists the same tools,
        // and a hook that denies every tool instead of the mail hook).
        let hooks = if keepalive {
            json!({ "PreToolUse": [{ "matcher": null, "hookCallbackIds": [KEEPALIVE_DENY] }] })
        } else {
            json!({ "PostToolUse": [{ "matcher": null, "hookCallbackIds": ["orgtree_mail"] }],
                "PreToolUse": [{"matcher":"AskUserQuestion|ExitPlanMode","hookCallbackIds":["orgtree_native_question"],"timeout":360}] })
        };
        let init = proc
            .request(json!({ "subtype": "initialize", "hooks": hooks, "sdkMcpServers": ["orgtree"] }), Duration::from_secs(60))
            .await;
        match &init {
            // the answer carries the models this login may select: the evidence a conditional Claude tier
            // (Mythos) is offered on, kept per login (`providers::claude_login_seen`)
            Ok(answer) => {
                if let Some(login) = &spec.models_login {
                    crate::providers::claude_login_seen(&engine, login, answer);
                }
            }
            Err(e) => tracing::warn!(error = %e, "claude initialize did not answer"),
        }
        Ok(proc)
    }

    #[nolog]
    fn write(&self, v: &Value) -> bool {
        self.stdin.send(v.to_string()).is_ok()
    }

    /// A control request and its response (or timeout).
    pub async fn request(&self, request: Value, timeout: Duration) -> Result<Value> {
        let id = req_id("ot");
        let (tx, rx) = oneshot::channel();
        if self.waiters.send((id.clone(), tx)).is_err() {
            return Err(anyhow!("the Claude process is gone"));
        }
        if !self.write(&json!({ "type": "control_request", "request_id": id, "request": request })) {
            return Err(anyhow!("the Claude process is gone"));
        }
        match tokio::time::timeout(timeout, rx).await {
            Ok(Ok(v)) => Ok(v),
            Ok(Err(_)) => Err(anyhow!("the Claude process closed")),
            Err(_) => Err(anyhow!("no answer within {timeout:?}")),
        }
    }

    /// A user message with no session id (the keepalive's one prompt, as 3.x
    /// `_user_event` wrote it: a forked process names its own session).
    pub fn send_plain(&self, text: &str) -> bool {
        self.write(&json!({ "type": "user", "message": { "role": "user", "content": [{ "type": "text", "text": text }] } }))
    }

    /// Start a turn (or queue a follow-up, if one is running) with this text
    /// and optional image blocks.
    pub fn send_user(&self, text: &str, images: Vec<Value>) -> bool {
        let mut content = vec![json!({ "type": "text", "text": text })];
        content.extend(images);
        self.write(&json!({
            "type": "user",
            "message": { "role": "user", "content": content },
            "parent_tool_use_id": null,
            "session_id": self.session_id,
        }))
    }

    pub fn interrupt(&self) -> bool {
        self.write(&json!({ "type": "control_request", "request_id": req_id("int"),
                            "request": { "subtype": "interrupt" } }))
    }

    /// The running turn's next model call uses this effort level.
    pub fn set_effort(&self, level: &str) -> bool {
        self.write(&json!({ "type": "control_request", "request_id": req_id("eff"),
                            "request": { "subtype": "apply_flag_settings", "settings": { "effortLevel": level } } }))
    }

    /// An idle CLI's next model call uses this effort level, acknowledged:
    /// the CLI changes it in place, with no restart.
    pub async fn apply_effort(&self, level: &str) -> Result<()> {
        let response = self.request(json!({ "subtype": "apply_flag_settings", "settings": { "effortLevel": level } }), Duration::from_secs(5)).await?;
        if response["subtype"] == "error" {
            return Err(anyhow!("effort refused: {}", response["error"].as_str().unwrap_or("provider rejected settings")));
        }
        Ok(())
    }

    pub async fn mcp_status(&self) -> Option<Value> {
        self.request(json!({ "subtype": "mcp_status" }), Duration::from_secs(10)).await.ok()
    }

    /// Apply only flag settings: `/fast` can switch models and is never used.
    pub async fn set_fast_mode(&self, enabled: bool) -> Result<()> {
        let response = self.request(json!({ "subtype": "apply_flag_settings", "settings": { "fastMode": enabled } }), Duration::from_secs(15)).await?;
        if response["subtype"] == "error" {
            return Err(anyhow!("fast mode refused: {}", response["error"].as_str().unwrap_or("provider rejected settings")));
        }
        if response["subtype"] != "success" { return Err(anyhow!("fast mode control returned an invalid response")); }
        Ok(())
    }

    pub async fn kill(&mut self) {
        if let Some(job) = &self.job {
            job.terminate();
        }
        if let Some(mut c) = self.child.take() {
            c.start_kill();
            let _ = c.wait_exit(self.pid, self.process, "termination requested", Duration::from_secs(5)).await;
        }
    }

    /// Ask the process to exit by closing its input; kill if it lingers.
    pub async fn close(&mut self) {
        let (tx, _) = mpsc::unbounded_channel();
        self.stdin = tx;
        if let Some(close) = self.stdin_close.take() {
            let _ = close.send(());
        }
        if let Some(mut c) = self.child.take() {
            let status = c.wait_exit(self.pid, self.process, "close requested", Duration::from_secs(5)).await;
            if status.starts_with("exit status unavailable") {
                if let Some(job) = &self.job {
                    job.terminate();
                }
                c.start_kill();
                let _ = c.wait_exit(self.pid, self.process, "close required termination", Duration::from_secs(1)).await;
            }
        }
    }

    pub async fn exit_status(&mut self, reason: &str) -> String {
        session_host::exit_status(&mut self.child, self.pid, self.process, reason).await
    }

    pub fn alive(&mut self) -> bool {
        self.child.as_mut().is_some_and(|c| c.alive())
    }

    /// Started by the sign-in helper in the user's session.
    pub fn hosted(&self) -> bool {
        self.child.as_ref().is_some_and(|c| c.hosted())
    }

    /// The user's session the sign-in helper started it in.
    pub fn hosted_in(&self) -> Option<u32> {
        self.child.as_ref().and_then(|c| c.session())
    }

    /// The sign-in helper that started it.
    pub fn host(&self) -> Option<crate::runtime::session_host::Host> {
        self.child.as_ref().and_then(|c| c.host())
    }
}

#[logged]
async fn read_stdout(
    engine: Arc<Engine>,
    stdout: Box<dyn AsyncRead + Unpin + Send>,
    caller: Caller,
    actor: AgentTx,
    process: uuid::Uuid,
    writer: mpsc::UnboundedSender<String>,
    mut waiters_rx: mpsc::UnboundedReceiver<(String, oneshot::Sender<Value>)>,
    keepalive: bool,
) {
    let mut lines = BufReader::with_capacity(1 << 16, stdout).lines();
    // owned only by this task: request id -> its waiter
    let mut waiters: std::collections::HashMap<String, oneshot::Sender<Value>> = std::collections::HashMap::new();
    let mut waiters_open = true;
    let requests_stop = tokio_util::sync::CancellationToken::new();
    let _requests_guard = requests_stop.clone().drop_guard();
    let reason = loop {
        let line = tokio::select! {
            w = waiters_rx.recv(), if waiters_open => {
                if let Some((id, tx)) = w { waiters.insert(id, tx); } else { waiters_open = false; }
                continue;
            }
            l = lines.next_line() => match l {
                Ok(Some(l)) => l,
                Ok(None) => break "stdout EOF".to_string(),
                Err(e) => break format!("stdout read failed: {e}"),
            },
        };
        if line.trim().is_empty() {
            continue;
        }
        let Ok(v) = serde_json::from_str::<Value>(&line) else {
            tracing::debug!(agent = %caller.name, "non-JSON claude output: {}", crate::util::gist(&line, 200));
            continue;
        };
        crate::rig::stream_probe("stdout", &caller.name, &v);
        match v["type"].as_str() {
            Some("control_response") => {
                let resp = &v["response"];
                let id = resp["request_id"].as_str().unwrap_or("").to_string();
                // a registration may still be in flight: drain them first
                while let Ok((wid, tx)) = waiters_rx.try_recv() {
                    waiters.insert(wid, tx);
                }
                if let Some(tx) = waiters.remove(&id) {
                    let _ = tx.send(resp.clone());
                }
            }
            Some("control_request") => {
                let id = v["request_id"].as_str().unwrap_or("").to_string();
                let req = v["request"].clone();
                let writer = writer.clone();
                let engine = engine.clone();
                let caller = caller.clone();
                let actor = actor.clone();
                let stop = requests_stop.clone();
                // every control request (tool call, hook) is its own request
                let span = crate::trace::request(&crate::trace::agent_client(caller.agent_id, &caller.name));
                tokio::spawn(tracing::Instrument::instrument(async move {
                    let response = if keepalive { Ok(answer_keepalive(&engine, &caller, &req).await) } else { answer_control(&engine, &caller, &actor, process, &req, &stop).await };
                    let line = match response {
                        Ok(r) => json!({ "type": "control_response",
                                         "response": { "subtype": "success", "request_id": id, "response": r } }),
                        Err(e) => json!({ "type": "control_response",
                                          "response": { "subtype": "error", "request_id": id, "error": e.to_string() } }),
                    };
                    let _ = writer.send(line.to_string());
                }, span));
            }
            Some("control_cancel_request") => {}
            _ => {
                if !actor.post(AgentMsg::Claude(process, v)) {
                    break "actor closed".to_string();
                }
            }
        }
    };
    let _ = actor.post(AgentMsg::ProcExited { process, reason });
}

#[nolog] // Native question answers must never enter call/return diagnostics.
async fn answer_control(
    engine: &Arc<Engine>,
    caller: &Caller,
    actor: &AgentTx,
    process: uuid::Uuid,
    req: &Value,
    stop: &tokio_util::sync::CancellationToken,
) -> Result<Value> {
    match req["subtype"].as_str() {
        Some("mcp_message") => {
            let server = req["server_name"].as_str().unwrap_or("");
            if server != "orgtree" {
                return Err(anyhow!("unknown in-process MCP server {server}"));
            }
            let resp = crate::tools::handle_mcp(engine, caller, &req["message"]).await;
            Ok(json!({ "mcp_response": resp }))
        }
        Some("hook_callback") if req["callback_id"] == "orgtree_native_question" ||
            (req["input"]["hook_event_name"] == "PreToolUse" && matches!(req["input"]["tool_name"].as_str(),Some("AskUserQuestion"|"ExitPlanMode"))) => {
            let tool = req["input"]["tool_name"].as_str().unwrap_or("");
            let plan = tool == "ExitPlanMode";
            let harness = if plan {super::native_questions::Harness::ClaudePlan} else {super::native_questions::Harness::Claude};
            let reply = super::native_questions::request(engine,caller,harness,&req["input"]["tool_input"],process,stop).await;
            let verdict = super::native_questions::claude_response(&req["input"]["tool_input"],plan,&reply);
            let mut hook = json!({"hookEventName":"PreToolUse",
                "permissionDecision":if verdict["behavior"] == "allow" {"allow"} else {"deny"},
                "permissionDecisionReason":reply.reason});
            if let Some(updated) = verdict.get("updatedInput") {hook["updatedInput"] = updated.clone();}
            Ok(json!({"hookSpecificOutput":hook}))
        }
        Some("hook_callback") => {
            let (tx, rx) = oneshot::channel();
            let mut input = req["input"].clone();
            // The SDK callback envelope carries this separately from hook input.
            // Preserve it for the held PostToolUse parallel-call guard.
            if let (Some(id), Some(fields)) = (req["tool_use_id"].as_str(), input.as_object_mut()) {
                fields.insert("tool_use_id".into(), json!(id));
            }
            let _ = actor.post(AgentMsg::Hook { process, input, reply: tx });
            let out = tokio::time::timeout(Duration::from_secs(30), rx).await.ok().and_then(Result::ok);
            Ok(out.unwrap_or_else(|| json!({})))
        }
        Some("can_use_tool") if matches!(req["tool_name"].as_str(),Some("AskUserQuestion"|"ExitPlanMode")) => {
            let plan = req["tool_name"] == "ExitPlanMode";
            let harness = if plan {super::native_questions::Harness::ClaudePlan} else {super::native_questions::Harness::Claude};
            let reply = super::native_questions::request(engine,caller,harness,&req["input"],process,stop).await;
            Ok(super::native_questions::claude_response(&req["input"],plan,&reply))
        }
        Some("can_use_tool") => Ok(json!({ "behavior": "allow", "updatedInput": req["input"] })),
        other => Err(anyhow!("unsupported control request {other:?}")),
    }
}

/// The keepalive's PreToolUse hook callback id.
const KEEPALIVE_DENY: &str = "orgtree_keepalive_deny";
const KEEPALIVE_DENIED: &str = "Automated prompt-cache keepalive: tool execution is disabled.";

/// A keepalive's control requests (3.x `cachedeny.py`, fail closed): the MCP
/// handshake and tool list are answered as for a real turn, so the request
/// keeps the real turn's prefix; a tool call, a hook or a permission prompt
/// is refused, so nothing runs on this machine.
#[logged]
async fn answer_keepalive(engine: &Arc<Engine>, caller: &Caller, req: &Value) -> Value {
    match req["subtype"].as_str() {
        Some("mcp_message") => {
            let msg = &req["message"];
            let resp = match msg["method"].as_str() {
                Some("tools/call") => json!({ "jsonrpc": "2.0", "id": msg["id"],
                    "result": { "content": [{ "type": "text", "text": KEEPALIVE_DENIED }], "isError": true } }),
                _ => crate::tools::handle_mcp(engine, caller, msg).await,
            };
            json!({ "mcp_response": resp })
        }
        Some("hook_callback") => json!({ "hookSpecificOutput": { "hookEventName": "PreToolUse",
            "permissionDecision": "deny", "permissionDecisionReason": KEEPALIVE_DENIED } }),
        Some("can_use_tool") => json!({ "behavior": "deny", "message": KEEPALIVE_DENIED }),
        _ => json!({}),
    }
}

/// Files a Claude process reads at start; rewritten before every spawn.
#[nolog] // identity includes private global instructions; MCP may hold credentials
pub fn write_launch_files(
    scratch: &Path,
    identity: &str,
    settings: &Value,
    mcp: &Value,
) -> Result<(PathBuf, PathBuf, PathBuf)> {
    std::fs::create_dir_all(scratch)?;
    let id = scratch.join(".orgtree-identity.md");
    let st = scratch.join(".orgtree-settings.json");
    let mc = scratch.join(".orgtree-mcp.json");
    std::fs::write(&id, identity)?;
    std::fs::write(&st, serde_json::to_vec_pretty(settings)?)?;
    std::fs::write(&mc, serde_json::to_vec_pretty(mcp)?)?;
    Ok((id, st, mc))
}

/// Claude Code's folder name for a working directory under `projects/`.
#[logged]
pub fn project_dir(cwd: &Path) -> String {
    cwd.to_string_lossy().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect()
}

/// The config folder a CLI without `CLAUDE_CONFIG_DIR` uses.
#[logged]
pub fn default_config_dir() -> PathBuf {
    crate::rig::home_dir().unwrap_or_else(|| PathBuf::from(".")).join(".claude")
}

/// Make sure `--resume <session>` from `cwd` under `config_dir` finds its
/// transcript: if it is not where that CLI looks, copy it there from any
/// other project folder or account. False when it exists nowhere.
#[logged]
pub fn ensure_session(cwd: &Path, session: &str, config_dir: Option<&str>, others: &[String]) -> bool {
    let file = format!("{session}.jsonl");
    let root = config_dir.map(PathBuf::from).unwrap_or_else(default_config_dir);
    let target = root.join("projects").join(project_dir(cwd)).join(&file);
    if target.is_file() {
        return true;
    }
    let mut roots = vec![root.clone(), default_config_dir()];
    for o in others {
        let p = PathBuf::from(o);
        if !roots.contains(&p) {
            roots.push(p);
        }
    }
    for r in roots {
        let Ok(entries) = std::fs::read_dir(r.join("projects")) else { continue };
        for e in entries.flatten() {
            let candidate = e.path().join(&file);
            if candidate.is_file() && candidate != target {
                if let Some(parent) = target.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                if std::fs::copy(&candidate, &target).is_ok() {
                    tracing::info!(from = %candidate.display(), to = %target.display(), "carried a session transcript");
                    return true;
                }
            }
        }
    }
    false
}

#[cfg(test)]
mod tool_result_timing_tests {
    use super::*;

    #[tokio::test]
    async fn tool_result_timing_claude_control_keeps_final_text_block() {
        let engine = Engine::for_tests(PathBuf::from("unused-tool-result-timing"));
        let caller = Caller { org_id:1, org_slug:"fixture".into(), agent_id:7, name:"fixture".into() };
        let (actor, _rx) = tokio::sync::mpsc::unbounded_channel();
        let result = answer_control(&engine, &caller, &actor, uuid::Uuid::nil(),
            &json!({"subtype":"mcp_message", "server_name":"orgtree", "message":{
                "jsonrpc":"2.0", "id":73, "method":"tools/call", "params":{
                    "name":"orgtree_chart", "arguments":[]}}}), &tokio_util::sync::CancellationToken::new()).await.unwrap();
        assert_eq!(result["mcp_response"]["id"],73);
        assert_eq!(result["mcp_response"]["result"]["isError"],true);
        let content = result["mcp_response"]["result"]["content"].as_array().unwrap();
        assert_eq!(content.len(),2);
        assert_eq!(content[0]["text"],"orgtree_chart: the arguments must be a JSON object");
        crate::tools::result_timing::assert_time_line(content[1]["text"].as_str().unwrap());
    }
}
