//! The Codex driver: `codex app-server`, JSON-RPC over stdio, one process
//! per active agent holding one thread (the agent's session). The agent's
//! `orgtree_*` tools are dynamic tools answered here, its approvals are
//! decided from its scope, mid-turn mail goes in with `turn/steer`, and every
//! notification is forwarded to the agent's actor as `AgentMsg::Codex`.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{anyhow, Context, Result};
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWriteExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::{mpsc, oneshot};

use crate::engine::Engine;
use crate::runtime::session_host::{self, Io};
use crate::runtime::{AgentMsg, AgentTx, Caller, Post};
use crate::winproc;

/// What one Codex process is launched with.
#[derive(Clone)]
pub struct CodexSpec {
    pub skills_root: PathBuf,
    pub exe: PathBuf,
    pub cwd: PathBuf,
    pub codex_home: Option<String>,
    pub api_key: Option<String>,
    pub model: String,
    pub effort: Option<String>,
    pub sandbox: Sandbox,
    pub instructions: String,
    pub dynamic_tools: Vec<Value>,
    /// `-c` overrides (granted MCP servers)
    pub config: Vec<String>,
    pub resume: Option<String>,
    pub may_write: bool,
    pub may_shell: bool,
    pub may_subagents: bool,
    pub env: Vec<(String, String)>,
    /// Some: ask the sign-in helper of this session of the user to start
    /// this Codex; if it cannot, start it here with this (Session 0) sandbox.
    pub host: Option<(Sandbox, u32)>,
}

impl std::fmt::Debug for CodexSpec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CodexSpec")
            .field("exe", &self.exe)
            .field("cwd", &self.cwd)
            .field("codex_home", &self.codex_home)
            .field("api_key", &self.api_key.as_ref().map(|_| "*****"))
            .field("model", &self.model)
            .field("effort", &self.effort)
            .field("sandbox", &self.sandbox)
            .field("dynamic_tools", &self.dynamic_tools.len())
            .field("config_count", &self.config.len())
            .field("resume", &self.resume)
            .field("may_write", &self.may_write)
            .field("may_shell", &self.may_shell)
            .finish()
    }
}

/// A running `codex app-server`. Dropping it ends the process tree.
pub struct CodexProc {
    pub pid: u32,
    pub process: uuid::Uuid,
    out: mpsc::UnboundedSender<String>,
    /// the agent it serves, for the kill record
    who: String,
    /// fired (or dropped) to close the process's stdin: the app-server's
    /// signal to exit by itself
    stdin_close: Option<oneshot::Sender<()>>,
    waiters: mpsc::UnboundedSender<(i64, oneshot::Sender<Value>)>,
    next: AtomicI64,
    child: Option<Child>,
    /// started by the sign-in helper in the user's session (`child` is None)
    hosted: Option<session_host::Hosted>,
    job: Option<winproc::ChildJob>,
    /// the thread: this agent's Codex session
    pub session_id: String,
    pub model: String,
    pub effort: Option<String>,
    cwd: String,
    home: PathBuf,
    rollout_path: Option<PathBuf>,
}

/// The OS sandbox and approval policy one Codex seat runs with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sandbox {
    /// read-only | workspace-write | danger-full-access
    pub mode: &'static str,
    /// on-request; never for a full-access bypassPermissions seat; untrusted for
    /// a read-only seat run without the sandbox
    pub approval: &'static str,
    /// the OS sandbox was turned off because the engine is in Session 0
    pub session0: bool,
}

/// The sandbox for a seat. In Session 0 Codex's Windows sandbox cannot start
/// its command runner (openai/codex#46412: 0xC0000142, "timed out connecting
/// runner pipe-in"), so every seat runs without it: a write-enabled seat as
/// plain danger-full-access, a read-only seat with approvalPolicy untrusted:
/// every command or patch is then an approval request (on Windows Codex runs
/// none unasked), which its policy declines, so the seat has no shell until
/// Codex runs in the user's session again (ruling 2026-10-10).
///
/// A bypassPermissions seat with write access runs danger-full-access and is
/// started with approvalPolicy never: under on-request Codex still raised MCP
/// permission prompts (an MCP server's elicitation, such as computer use asking
/// to drive an app) for a seat the user made unrestricted. Never with full
/// access makes Codex answer them itself, so those prompts are auto-accepted
/// too (USER 2026-10-29 m0677fedef18b, "Unrestricted means unrestricted";
/// DECISIONS). Every other seat keeps its policy.
#[logged]
pub fn sandbox(may_write: bool, permission_mode: &str, session0: bool) -> Sandbox {
    let mode = if !may_write {
        "read-only"
    } else if permission_mode == "bypassPermissions" {
        "danger-full-access"
    } else {
        "workspace-write"
    };
    match (session0, mode) {
        (false, _) | (true, "danger-full-access") => {
            let approval = if mode == "danger-full-access" { "never" } else { "on-request" };
            Sandbox { mode, approval, session0: false }
        }
        (true, "read-only") => Sandbox { mode: "danger-full-access", approval: "untrusted", session0: true },
        (true, _) => Sandbox { mode: "danger-full-access", approval: "on-request", session0: true },
    }
}

/// The `-c` override that makes `roots` further writable roots of a
/// workspace-write sandbox (Codex's `sandbox_workspace_write.writable_roots`);
/// `None` when there are none. Each path is a TOML basic string (a JSON
/// string is one: the same escapes).
#[logged]
pub fn writable_roots_override(roots: &[String]) -> Option<String> {
    if roots.is_empty() { return None; }
    let list: Vec<String> = roots.iter().map(|r| serde_json::to_string(r).unwrap_or_default()).collect();
    Some(format!("sandbox_workspace_write.writable_roots=[{}]", list.join(",")))
}

/// A seat's sandbox, and whether its Codex is started by the sign-in helper
/// in the user's session, where Codex's sandbox works (docket
/// windows-sign-in-credential-helper-so-git-gh-work, phase 2; every harness
/// since 2026-10-16, `session_host`). A bypassPermissions seat moves too (the
/// user, 2026-10-16 09:43Z: "Yes, all agents", superseding ruling Q1, which
/// kept it in Session 0), with its own unsandboxed setting. The session is
/// the one `session_host::wanted` chooses for the agent's preference.
#[logged]
pub fn seat_sandbox(engine: &Engine, may_write: bool, permission_mode: &str, pref: &super::session_host::Pref,
    use_id: Option<u32>) -> (Sandbox, Option<u32>) {
    let s0 = session0();
    let own = sandbox(may_write, permission_mode, false);
    match super::session_host::wanted(engine, own.mode == "danger-full-access", pref, use_id) {
        Some(session) => (own, Some(session)),
        None => (sandbox(may_write, permission_mode, s0), None),
    }
}

/// Whether the engine runs in Windows Session 0 (the boot task), where Codex's
/// sandbox cannot start (see `sandbox`). Read once; the session never changes.
/// A rig run may force it with `ORGTREE_RIG_SESSION0=1|0`.
#[logged]
pub fn session0() -> bool {
    if crate::rig::active() {
        match std::env::var("ORGTREE_RIG_SESSION0").as_deref() {
            Ok("1") => return true,
            Ok("0") => return false,
            _ => {}
        }
    }
    static SESSION0: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *SESSION0.get_or_init(own_session_is_zero)
}

#[cfg(windows)]
#[logged]
fn own_session_is_zero() -> bool {
    use windows_sys::Win32::System::RemoteDesktop::ProcessIdToSessionId;
    let mut id = u32::MAX;
    (unsafe { ProcessIdToSessionId(std::process::id(), &mut id) } != 0) && id == 0
}

#[cfg(not(windows))]
#[logged]
fn own_session_is_zero() -> bool {
    false
}

/// Preserve the selected level, as 3.x did; staffing filters by model/list.
#[logged]
pub fn codex_effort(level: &str) -> String {
    level.into()
}

#[logged]
impl CodexProc {
    #[nolog]
    pub async fn spawn(engine: Arc<Engine>, mut spec: CodexSpec, caller: Caller, actor: AgentTx) -> Result<CodexProc> {
        // one credential per spawn: never an inherited key, home or the engine's own secrets
        let mut env: Vec<(String, String)> = std::env::vars()
            .filter(|(k, _)| {
                !(k.starts_with("ANTHROPIC_")
                    || k.starts_with("CLAUDE_CODE_")
                    || ["CLAUDECODE", "OPENAI_API_KEY", "CODEX_HOME", "ORGTREE_ACCOUNT_ID", "ORGTREE_V2_TOKEN", "ORGTREE_DATA",
                        "ELECTRON_RUN_AS_NODE"]
                        .contains(&k.as_str()))
            })
            .collect();
        if let Some(h) = &spec.codex_home {
            env.push(("CODEX_HOME".into(), h.clone()));
        }
        if let Some(k) = &spec.api_key {
            env.push(("OPENAI_API_KEY".into(), k.clone()));
        }
        env.extend(spec.env.iter().cloned());
        if !spec.may_write || !spec.may_subagents {
            let scoped_config = super::tool_policy::codex_scoped_catalog(
                &spec.exe, &spec.cwd, &spec.config, &env, spec.may_write, spec.may_subagents,
            ).await?;
            spec.config.extend(scoped_config);
        }
        let mut started: Option<(Io, session_host::Hosted)> = None;
        if let Some((fallback, session)) = spec.host {
            let mut args = spec.config.clone();
            args.push("app-server".into());
            let hosted = match (spec.exe.to_str(), spec.cwd.to_str()) {
                (Some(exe), Some(cwd)) => session_host::start_hosted(&engine, session, exe, &args, cwd, &env).await,
                _ => Err("host-invalid".to_string()),
            };
            match hosted {
                Ok(h) => started = Some(h),
                Err(code) => {
                    if engine.credential_bridge.placement_pending(session) {
                        tracing::info!(agent=caller.agent_id,session,
                            "host lease temporarily missing; deferring CLI start during placement debounce");
                        return Err(session_host::PlacementPending.into());
                    }
                    tracing::warn!(agent = caller.agent_id, reason = %code,
                        "the sign-in helper could not start Codex; starting it in Session 0 without the OS sandbox");
                    spec.sandbox = fallback;
                }
            }
        }
        let (io, child, hosted, job, pid) = match started {
            Some((io, h)) => {
                let job = h.job();
                let pid = h.pid;
                tracing::info!(agent = caller.agent_id, pid, sandbox = spec.sandbox.mode,
                    "Codex started by the sign-in helper in the user's session");
                (io, None, Some(h), job, pid)
            }
            None => {
                let mut cmd = Command::new(&spec.exe);
                // `-c` overrides are global options: they precede the subcommand
                cmd.args(&spec.config).arg("app-server");
                cmd.current_dir(&spec.cwd).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped())
                    .stderr(std::process::Stdio::piped())
                    .kill_on_drop(true);
                cmd.env_clear().envs(env.iter().map(|(k, v)| (k, v)));
                winproc::no_window(&mut cmd);
                winproc::own_group(&mut cmd);
                let mut child = cmd.spawn().with_context(|| format!("could not start {}", spec.exe.display()))?;
                let job = winproc::child_job(&child);
                let pid = child.id().unwrap_or(0);
                let io = Io {
                    stdin: Box::new(child.stdin.take().ok_or_else(|| anyhow!("no stdin"))?),
                    stdout: Box::new(child.stdout.take().ok_or_else(|| anyhow!("no stdout"))?),
                    stderr: Box::new(child.stderr.take().ok_or_else(|| anyhow!("no stderr"))?),
                };
                (io, Some(child), None, job, pid)
            }
        };
        env.iter_mut().for_each(|(_, v)| v.clear());
        let process = uuid::Uuid::new_v4();
        tracing::info!(agent = caller.agent_id, pid, %process, provider = "Codex", "CLI started");
        if spec.sandbox.session0 {
            tracing::info!(agent = caller.agent_id, pid, sandbox = spec.sandbox.mode, approval = spec.sandbox.approval,
                "Codex OS sandbox disabled: the engine runs in Session 0 (openai/codex#46412)");
        }
        let Io { mut stdin, stdout, stderr } = io;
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
                if stdin.write_all(line.as_bytes()).await.is_err()
                    || stdin.write_all(b"\n").await.is_err()
                    || stdin.flush().await.is_err()
                {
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
                        tracing::info!("codex stderr (pid {pid}): {}", crate::util::gist(&l, 600));
                    }
                }
            },
            proc_span.clone(),
        ));
        let who = format!("agent {} (#{})", caller.name, caller.agent_id);
        let (wtx, wrx) = mpsc::unbounded_channel();
        let policy = Policy { may_write: spec.may_write, may_shell: spec.may_shell };
        tokio::spawn(tracing::Instrument::instrument(read_stdout(engine, stdout, caller, actor, process, tx.clone(), wrx, policy), proc_span));
        let mut proc = CodexProc {
            pid,
            process,
            out: tx,
            who,
            stdin_close: Some(stdin_close),
            waiters: wtx,
            next: AtomicI64::new(1),
            child,
            hosted,
            job,
            session_id: String::new(),
            model: spec.model.clone(),
            effort: spec.effort.clone(),
            cwd: spec.cwd.to_string_lossy().to_string(),
            home: spec.codex_home.as_ref().map(PathBuf::from).unwrap_or_else(default_home),
            rollout_path: None,
        };
        // a Codex that fails to open still ends gracefully, not by drop
        if let Err(e) = proc.open(&spec).await {
            proc.close().await;
            return Err(e);
        }
        Ok(proc)
    }

    async fn open(&mut self, spec: &CodexSpec) -> Result<()> {
        self.request(
            "initialize",
            json!({ "clientInfo": { "name": "orgtree", "title": "Orgtree", "version": env!("CARGO_PKG_VERSION") },
                    "capabilities": { "experimentalApi": true } }),
            Duration::from_secs(60),
        )
        .await
        .context("the Codex app-server did not initialize")?;
        self.notify("initialized", json!({}));
        // Installed app-server 0.160.0 exposes this native roots API. Set it
        // before thread start/resume; never mutate a running turn's skill set.
        self.request("skills/extraRoots/set", json!({"extraRoots":[spec.skills_root]}), Duration::from_secs(30))
            .await.context("Codex could not load the shared skills directory")?;
        // the agent's thread: resumed when it has one, else a new one
        let mut thread: Option<String> = None;
        if let Some(tid) = &spec.resume {
            match self
                .request(
                    "thread/resume",
                    json!({ "threadId": tid, "model": spec.model, "sandbox": spec.sandbox.mode, "approvalPolicy": spec.sandbox.approval,
                            "developerInstructions": spec.instructions, "dynamicTools": spec.dynamic_tools }),
                    Duration::from_secs(120),
                )
                .await
            {
                Ok(r) => {
                    thread = thread_id_of(&r);
                    self.rollout_path = r.pointer("/thread/path").and_then(Value::as_str).map(PathBuf::from);
                }
                Err(e) => tracing::warn!(thread = %tid, error = %format!("{e:#}"), "the Codex thread could not be resumed; starting a new one"),
            }
        }
        let thread = match thread {
            Some(t) => t,
            None => {
                let r = self
                    .request(
                        "thread/start",
                        json!({ "model": spec.model, "cwd": self.cwd, "sandbox": spec.sandbox.mode, "approvalPolicy": spec.sandbox.approval,
                                "developerInstructions": spec.instructions, "dynamicTools": spec.dynamic_tools }),
                        Duration::from_secs(120),
                    )
                    .await
                .context("thread/start")?;
                self.rollout_path = r.pointer("/thread/path").and_then(Value::as_str).map(PathBuf::from);
                thread_id_of(&r).ok_or_else(|| anyhow!("thread/start returned no thread id"))?
            }
        };
        self.session_id = thread;
        Ok(())
    }

    /// Stored privately with a chip; lookup happens only when it is expanded.
    pub fn input_source(&self, tool: &str) -> Value {
        json!({ "home": self.home, "path": self.rollout_path, "thread": self.session_id, "call_id": tool })
    }

    #[nolog]
    fn send(&self, v: &Value) -> bool {
        self.out.send(v.to_string()).is_ok()
    }

    #[nolog]
    pub fn notify(&self, method: &str, params: Value) -> bool {
        self.send(&json!({ "jsonrpc": "2.0", "method": method, "params": params }))
    }

    /// A request and its result (or the server's error, or a timeout).
    #[nolog] // thread/start and thread/resume carry private global instructions
    pub async fn request(&self, method: &str, params: Value, timeout: Duration) -> Result<Value> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        if self.waiters.send((id, tx)).is_err() {
            return Err(anyhow!("the Codex process is gone"));
        }
        if !self.send(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })) {
            return Err(anyhow!("the Codex process is gone"));
        }
        match tokio::time::timeout(timeout, rx).await {
            Ok(Ok(resp)) => match resp.get("error").filter(|e| !e.is_null()) {
                Some(e) => Err(anyhow!("{method}: {}", e["message"].as_str().map(str::to_string).unwrap_or_else(|| e.to_string()))),
                None => Ok(resp.get("result").cloned().unwrap_or(Value::Null)),
            },
            Ok(Err(_)) => Err(anyhow!("the Codex process closed")),
            Err(_) => Err(anyhow!("{method}: no answer within {timeout:?}")),
        }
    }

    /// Start a turn on the thread; returns the turn id.
    pub async fn start_turn(&self, text: &str, images: Vec<Value>, service_tier: Option<&str>) -> Result<String> {
        let mut input = vec![json!({ "type": "text", "text": text })];
        input.extend(images);
        let mut params = json!({ "threadId": self.session_id, "input": input, "model": self.model,
            "effort": self.effort, "cwd": self.cwd, "summary": "auto" });
        if let Some(tier) = service_tier { params["serviceTierForTurn"] = json!(tier); }
        let r = self
            .request(
                "turn/start",
                params,
                Duration::from_secs(120),
            )
            .await?;
        Ok(r.pointer("/turn/id").or_else(|| r.get("turnId")).and_then(Value::as_str).unwrap_or("").to_string())
    }

    /// Mid-turn input; an error means it did not reach the turn.
    pub async fn steer(&self, turn_id: &str, text: &str, media: Vec<Value>) -> Result<()> {
        let mut input = vec![json!({ "type": "text", "text": text })];
        input.extend(media);
        self.request(
            "turn/steer",
            json!({ "threadId": self.session_id, "expectedTurnId": turn_id, "input": input }),
            Duration::from_secs(30),
        )
        .await
        .map(|_| ())
    }

    /// The conversation as it was before `turn_id`, as a thread of its own; returns its id. Codex has no way to take
    /// one item back out of a thread.
    pub async fn fork_before(&self, turn_id: &str) -> Result<String> {
        let r = self
            .request("thread/fork", json!({ "threadId": self.session_id, "beforeTurnId": turn_id, "excludeTurns": true }), Duration::from_secs(30))
            .await?;
        thread_id_of(&r).filter(|id| *id != self.session_id).ok_or_else(|| anyhow!("thread/fork returned no new thread"))
    }

    /// Ask the server to stop the turn (the answer arrives as `turn/completed`).
    pub fn interrupt(&self, turn_id: &str) -> bool {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        self.send(&json!({ "jsonrpc": "2.0", "id": id, "method": "turn/interrupt",
                           "params": { "threadId": self.session_id, "turnId": turn_id } }))
    }

    /// Stop it now (halt, stop, a cancelled keepalive): still graceful
    /// first, with a shorter wait than `close`.
    pub async fn kill(&mut self) {
        self.end(Duration::from_secs(3), "termination requested").await;
    }

    /// Close its input and give it a moment; kill if it lingers.
    pub async fn close(&mut self) {
        self.end(Duration::from_secs(5), "close requested").await;
    }

    /// Never a forced end first (docket
    /// urgent-orgtree-s-hard-killing-of-codex-processes): its stdin closes,
    /// it gets `grace` to exit by itself, and only then are its job and the
    /// process terminated, logged as a hard termination.
    async fn end(&mut self, grace: Duration, reason: &str) {
        let (tx, _) = mpsc::unbounded_channel();
        self.out = tx;
        if let Some(close) = self.stdin_close.take() {
            let _ = close.send(());
        }
        if let Some(h) = self.hosted.take() {
            let started = std::time::Instant::now();
            let status = h.wait_exit(self.process, reason, grace).await;
            let waited = started.elapsed().as_millis() as u64;
            if !status.starts_with("exit status unavailable") {
                crate::codex_kills::graceful(self.pid, &self.who, reason, waited);
            } else {
                crate::codex_kills::force(self.pid, true, &self.who, &format!("{reason} (hosted by the sign-in helper)"), true, waited);
                if let Some(job) = &self.job {
                    job.terminate();
                }
                h.kill().await;
                let _ = h.wait_exit(self.process, "close required termination", Duration::from_secs(1)).await;
            }
        }
        if let Some(mut c) = self.child.take() {
            let status = super::stop_gracefully(&mut c, self.job.as_ref(), &self.who, reason, grace).await;
            tracing::info!(pid = self.pid, process = %self.process, reason, %status, "CLI exit observation");
        }
    }

    pub async fn exit_status(&mut self, reason: &str) -> String {
        if let Some(h) = &self.hosted {
            return h.wait_exit(self.process, reason, Duration::from_secs(1)).await;
        }
        super::exit_status(&mut self.child, self.pid, self.process, reason).await
    }

    /// Started by the sign-in helper in the user's session.
    pub fn hosted(&self) -> bool {
        self.hosted.is_some()
    }

    /// The user's session the sign-in helper started it in.
    pub fn hosted_in(&self) -> Option<u32> {
        self.hosted.as_ref().map(|h| h.session)
    }

    /// The sign-in helper that started it.
    pub fn host(&self) -> Option<crate::runtime::session_host::Host> {
        self.hosted.as_ref().map(|h| h.host())
    }

    pub fn alive(&mut self) -> bool {
        if let Some(h) = &self.hosted {
            return h.alive();
        }
        match self.child.as_mut() {
            Some(c) => matches!(c.try_wait(), Ok(None)),
            None => false,
        }
    }
}

fn thread_id_of(r: &Value) -> Option<String> {
    r.pointer("/thread/id").or_else(|| r.get("threadId")).and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_string)
}

/// Only the measured pre-shell runner failure, never arbitrary command stderr.
#[logged]
pub fn runner_startup_failed(item: &Value, completed: bool) -> bool {
    completed
        && item["type"].as_str() == Some("commandExecution")
        && item["status"].as_str() == Some("failed")
        && item["source"].as_str() == Some("unifiedExecStartup")
        && item.get("processId") == Some(&Value::Null)
        && item["durationMs"].as_u64() == Some(0)
        && item["aggregatedOutput"].as_str()
            == Some("Failed to create unified exec process: timed out after 15000ms connecting runner pipe-in")
}

/// The actor reads effective authority afresh; these messages never run commands.
#[logged]
pub fn runner_startup_hint(can_retry: bool, authority_known: bool) -> &'static str {
    if can_retry {
        "Orgtree: Codex's Windows sandbox runner failed before the shell process started \
         (runner pipe-in timeout). Your current Orgtree scope permits shell commands and writes. \
         Retry the SAME failed command once, preserving its arguments and working directory, \
         with exec_command sandbox_permissions=\"require_escalated\" and a justification \
         identifying the runner startup failure. This uses the normal approval gate; your \
         permission mode has not changed. If that retry fails, report the error and stop \
         retrying. Orgtree has not replayed the command."
    } else if authority_known {
        "Orgtree: Codex's Windows sandbox runner failed before the shell process started \
         (runner pipe-in timeout). Your current Orgtree scope does not permit an outside-sandbox \
         command retry. Report this startup failure to your superior; do not retry outside the \
         sandbox. Orgtree has not replayed the command."
    } else {
        "Orgtree: Codex's Windows sandbox runner failed before the shell process started \
         (runner pipe-in timeout). Orgtree could not confirm your current shell and write \
         authority, so no outside-sandbox retry is authorized. Report this startup failure \
         to your superior. Orgtree has not replayed the command."
    }
}

/// What the agent's scope lets Codex do on its own.
#[derive(Clone, Copy, Debug)]
struct Policy {
    may_write: bool,
    may_shell: bool,
}

#[logged]
async fn read_stdout(
    engine: Arc<Engine>,
    stdout: Box<dyn AsyncRead + Unpin + Send>,
    caller: Caller,
    actor: AgentTx,
    process: uuid::Uuid,
    writer: mpsc::UnboundedSender<String>,
    mut waiters_rx: mpsc::UnboundedReceiver<(i64, oneshot::Sender<Value>)>,
    policy: Policy,
) {
    let requests_stop = tokio_util::sync::CancellationToken::new();
    let _requests_guard = requests_stop.clone().drop_guard();
    let mut reader = BufReader::with_capacity(1 << 16, stdout);
    let mut buf: Vec<u8> = Vec::new();
    // owned only by this task: request id â†’ its waiter
    let mut waiters: HashMap<i64, oneshot::Sender<Value>> = HashMap::new();
    let mut waiters_open = true;
    let reason = loop {
        let got = tokio::select! {
            w = waiters_rx.recv(), if waiters_open => {
                if let Some((id, tx)) = w { waiters.insert(id, tx); } else { waiters_open = false; }
                continue;
            }
            n = reader.read_until(b'\n', &mut buf) => n,
        };
        match got {
            Ok(0) => break "stdout EOF".to_string(),
            Err(e) => break format!("stdout read failed: {e}"),
            Ok(_) => {}
        }
        let parsed = serde_json::from_slice::<Value>(&buf);
        buf.clear();
        let Ok(v) = parsed else { continue };
        crate::rig::stream_probe("stdout", "codex", &v);
        let has_id = v.get("id").map(|i| !i.is_null()).unwrap_or(false);
        match (has_id, v.get("method").and_then(Value::as_str)) {
            (true, None) => {
                while let Ok((wid, tx)) = waiters_rx.try_recv() {
                    waiters.insert(wid, tx);
                }
                if let Some(tx) = v["id"].as_i64().and_then(|id| waiters.remove(&id)) {
                    let _ = tx.send(v);
                }
            }
            (true, Some(method)) => {
                let method = method.to_string();
                let id = v["id"].clone();
                let params = v["params"].clone();
                let (engine, caller, writer, actor) = (engine.clone(), caller.clone(), writer.clone(), actor.clone());
                let requests_stop = requests_stop.clone();
                // every server request (a tool call, an approval) is its own request
                let span = crate::trace::request(&crate::trace::agent_client(caller.agent_id, &caller.name));
                tokio::spawn(tracing::Instrument::instrument(
                    async move {
                        let result = if method == "mcpServer/elicitation/request" {
                            Ok(super::elicitation::request(&engine,&caller,&params,&requests_stop).await)
                        } else if method == "item/tool/requestUserInput" {
                            let reply = super::native_questions::request(&engine,&caller,super::native_questions::Harness::Codex,&params,process,&requests_stop).await;
                            Ok(super::native_questions::codex_response(&params,&reply))
                        } else { answer(&engine, &caller, &actor, &method, &params, policy, process).await };
                        let reply = match result {
                            Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
                            Err(e) => json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": e.to_string() } }),
                        };
                        let _ = writer.send(reply.to_string());
                    },
                    span,
                ));
            }
            (false, Some(_)) => {
                if !actor.post(AgentMsg::Codex(process, v)) {
                    break "actor closed".to_string();
                }
            }
            _ => {}
        }
    };
    requests_stop.cancel();
    let _ = actor.post(AgentMsg::ProcExited { process, reason });
}

/// A request from the app-server: an `orgtree_*` tool call, or an approval.
#[nolog]
async fn answer(engine: &Arc<Engine>, caller: &Caller, actor: &AgentTx, method: &str, params: &Value, policy: Policy, process: uuid::Uuid) -> Result<Value> {
    crate::tools::tool_scope(if method=="item/tool/call"{params["tool"].as_str().unwrap_or("")}else{""},answer_logged(engine,caller,actor,method,params,policy,process)).await
}
#[logged]
async fn answer_logged(engine: &Arc<Engine>, caller: &Caller, actor: &AgentTx, method: &str, params: &Value, policy: Policy, process: uuid::Uuid) -> Result<Value> {
    match method {
        "item/tool/call" => {
            let tool = params["tool"].as_str().unwrap_or("");
            let call_id = params["callId"].as_str().map(str::to_string);
            let args = if params["arguments"].is_object() { params["arguments"].clone() } else { json!({}) };
            let result = crate::tools::call_agent_tool(engine, caller, tool, &args, call_id.as_deref()).await;
            Ok(crate::tools::result_timing::codex_result(&result))
        }
        m if m.ends_with("requestApproval") || m == "applyPatchApproval" || m == "execCommandApproval" => {
            let file = m.contains("fileChange") || m == "applyPatchApproval";
            let allow = if file { policy.may_write } else { policy.may_shell && policy.may_write };
            if !allow {
                // the actor books what was declined on its turn
                let what = if file {
                    json!({ "tool": "apply_patch", "arg": params["grantRoot"].as_str().or(params["itemId"].as_str()).unwrap_or("") })
                } else {
                    json!({ "tool": "exec_command", "arg": crate::util::gist(params["command"].as_str().unwrap_or(""), 90) })
                };
                let _ = actor.post(AgentMsg::Codex(process, json!({ "method": "orgtree/denied", "params": what })));
            }
            if m == "item/permissions/requestApproval" {
                return Ok(json!({ "permissions": {}, "scope": "turn" }));
            }
            Ok(json!({ "decision": if allow { "accept" } else { "decline" } }))
        }
        "item/tool/requestUserInput" => Err(anyhow!("orgtree agents ask the user with orgtree_ask")),
        other => Err(anyhow!("orgtree declines {other}")),
    }
}

/// The agent's `orgtree_*` tools as Codex dynamic tools.
#[logged]
pub fn dynamic_tools(tools: &Value) -> Vec<Value> {
    crate::tools::defs::scoped(tools)
        .into_iter()
        .map(|t| json!({ "type": "function", "name": t["name"], "description": t["description"], "inputSchema": t["inputSchema"] }))
        .collect()
}

/// The Codex home a launch without `CODEX_HOME` uses.
#[logged]
pub fn default_home() -> std::path::PathBuf {
    crate::rig::home_dir().unwrap_or_else(|| std::path::PathBuf::from(".")).join(".codex")
}

/// A thread's rollout file under `home/sessions` (its path below `sessions`).
#[logged]
pub(crate) fn find_rollout(home: &std::path::Path, thread: &str) -> Option<(std::path::PathBuf, std::path::PathBuf)> {
    let root = home.join("sessions");
    let suffix = format!("{thread}.jsonl");
    let mut stack = vec![(root.clone(), 0usize)];
    while let Some((dir, depth)) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for e in entries.flatten() {
            let path = e.path();
            if path.is_dir() {
                if depth < 4 {
                    stack.push((path, depth + 1));
                }
            } else if path.file_name().and_then(|n| n.to_str()).map(|n| n.ends_with(&suffix)).unwrap_or(false) {
                let rel = path.strip_prefix(&root).map(|p| p.to_path_buf()).unwrap_or_default();
                return Some((path, rel));
            }
        }
    }
    None
}

/// Read only the matching tool arguments from the provider's own transcript.
/// Never return other records (prompts, credentials or tool results).
#[logged]
pub fn original_tool_input(source: &Value) -> Option<Value> {
    use std::io::BufRead;
    let call_id = source["call_id"].as_str()?;
    let path = source["path"].as_str().map(PathBuf::from).filter(|p| p.is_file())
        .or_else(|| find_rollout(std::path::Path::new(source["home"].as_str()?), source["thread"].as_str()?).map(|p| p.0))?;
    let file = std::fs::File::open(path).ok()?;
    for line in std::io::BufReader::new(file).lines() {
        let line = line.ok()?;
        // Avoid parsing the many unrelated transcript records.
        if !line.contains(call_id) { continue; }
        let Ok(record) = serde_json::from_str::<Value>(&line) else { continue };
        let item = &record["payload"];
        if record["type"] != "response_item" || item["call_id"].as_str() != Some(call_id) { continue; }
        match item["type"].as_str()? {
            "function_call" => return Some(item["arguments"].as_str()
                .and_then(|s| serde_json::from_str(s).ok()).unwrap_or_else(|| item["arguments"].clone())),
            "custom_tool_call" => return item.get("input").cloned(),
            "local_shell_call" => return item.get("action").cloned(),
            _ => {},
        }
    }
    None
}

/// Make sure `thread/resume` under `home` finds the thread: when its rollout
/// lives under another Codex home (the agent moved to another account),
/// copy it over. False when it exists nowhere.
#[logged]
pub fn ensure_rollout(thread: &str, home: Option<&str>, others: &[std::path::PathBuf]) -> bool {
    let target = home.map(std::path::PathBuf::from).unwrap_or_else(default_home);
    if find_rollout(&target, thread).is_some() {
        return true;
    }
    let mut homes = vec![default_home()];
    for o in others {
        if !homes.contains(o) {
            homes.push(o.clone());
        }
    }
    for h in homes.iter().filter(|h| **h != target) {
        if let Some((from, rel)) = find_rollout(h, thread) {
            let to = target.join("sessions").join(rel);
            if let Some(parent) = to.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            if std::fs::copy(&from, &to).is_ok() {
                tracing::info!(from = %from.display(), to = %to.display(), "carried a Codex thread to another account");
                return true;
            }
        }
    }
    false
}

/// 0.179.0 resumes from the latest matching update or compaction, ahead of
/// session_meta. Borrow just the array so a rewrite cannot reserialize history,
/// even history embedded in the same (potentially very large) compacted row.
#[nolog]
fn rollout_override<'a>(line: &'a str, thread: &str) -> Option<&'a str> {
    use serde::Deserialize;
    use serde_json::value::RawValue;

    #[derive(Deserialize)]
    struct Row<'a> {
        #[serde(rename = "type")]
        kind: &'a str,
        #[serde(borrow)]
        payload: &'a RawValue,
    }
    #[derive(Deserialize)]
    struct Compacted<'a> {
        #[serde(borrow)]
        resume_metadata: Metadata<'a>,
    }
    #[derive(Deserialize)]
    struct Metadata<'a> {
        #[serde(borrow)]
        dynamic_tools: Update<'a>,
    }
    #[derive(Deserialize)]
    struct Update<'a> {
        thread_id: &'a str,
        #[serde(borrow)]
        tools: &'a RawValue,
    }

    let row: Row<'_> = serde_json::from_str(line).ok()?;
    let update: Update<'_> = match row.kind {
        "dynamic_tools_updated" => serde_json::from_str(row.payload.get()).ok()?,
        "compacted" => serde_json::from_str::<Compacted<'_>>(row.payload.get()).ok()?.resume_metadata.dynamic_tools,
        _ => return None,
    };
    let tools = update.tools.get();
    (update.thread_id == thread && tools.starts_with('[')).then_some(tools)
}

/// Refresh the header for older clients and the effective override, if any.
/// Earlier snapshots, other threads, ordinals and unrelated records stay intact.
#[logged]
pub fn sync_rollout_tools(thread: &str, home: Option<&str>, cards: &[Value]) -> bool {
    use std::io::{BufRead, Read, Seek, SeekFrom, Write};
    let target = home.map(PathBuf::from).unwrap_or_else(default_home);
    let Some((path, _)) = find_rollout(&target, thread) else { return false };
    let Ok(file) = std::fs::File::open(&path) else { return false };
    let mut reader = std::io::BufReader::new(file);
    let mut first = String::new();
    if reader.read_line(&mut first).is_err() {
        return false;
    }
    let body = first.trim_end_matches(['\r', '\n']);
    let ending = &first[body.len()..];
    let Ok(mut meta) = serde_json::from_str::<Value>(body) else { return false };
    if meta["type"] != "session_meta" || !meta["payload"].is_object() || meta["payload"]["id"].as_str() != Some(thread) {
        return false;
    }
    let wanted = Value::Array(cards.to_vec());
    let header_changed = meta["payload"]["dynamic_tools"] != wanted;
    let mut offset = first.len() as u64;
    let mut replacement = None;
    let mut line = Vec::new();
    loop {
        line.clear();
        match reader.read_until(b'\n', &mut line) {
            Ok(0) => break,
            Ok(n) => {
                if let Ok(text) = std::str::from_utf8(&line) {
                    if text.contains("dynamic_tools") {
                        if let Some(raw) = rollout_override(text, thread) {
                            let start = offset + (raw.as_ptr() as usize - text.as_ptr() as usize) as u64;
                            // A later already-current override supersedes any stale one.
                            replacement = (serde_json::from_str::<Value>(raw).ok().as_ref() != Some(&wanted))
                                .then_some((start, start + raw.len() as u64));
                        }
                    }
                }
                offset += n as u64;
            }
            Err(_) => return false,
        }
    }
    if !header_changed && replacement.is_none() {
        return false;
    }
    // beside the rollout, then renamed over it: a crash leaves the old thread
    let tmp = path.with_file_name(format!(".{}.orgtree-{}", path.file_name().and_then(|n| n.to_str()).unwrap_or("rollout"),
        crate::util::random_hex(4)));
    let written = (|| -> std::io::Result<()> {
        let mut out = std::io::BufWriter::new(std::fs::File::create(&tmp)?);
        let mut pos = 0;
        if header_changed {
            meta["payload"]["dynamic_tools"] = wanted.clone();
            serde_json::to_writer(&mut out, &meta)?;
            out.write_all(ending.as_bytes())?;
            pos = first.len() as u64;
        }
        reader.seek(SeekFrom::Start(pos))?;
        if let Some((start, end)) = replacement {
            let copied = std::io::copy(&mut reader.by_ref().take(start - pos), &mut out)?;
            if copied != start - pos {
                return Err(std::io::Error::other("rollout shortened during sync"));
            }
            serde_json::to_writer(&mut out, &wanted)?;
            reader.seek(SeekFrom::Start(end))?;
        }
        std::io::copy(&mut reader, &mut out)?;
        out.into_inner().map_err(|e| e.into_error())?.sync_all()?;
        drop(reader);
        std::fs::rename(&tmp, &path)
    })();
    match written {
        Ok(()) => {
            tracing::info!(thread, cards = cards.len(), "gave a resumed Codex thread the current Orgtree tool cards");
            true
        }
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            tracing::warn!(thread, error = %e, "could not give a resumed Codex thread the current Orgtree tool cards");
            false
        }
    }
}

/// `-c` overrides attaching granted MCP servers (quoted TOML names when needed).
#[nolog]
pub fn mcp_overrides(servers: &serde_json::Map<String, Value>) -> (Vec<String>, Vec<String>) {
    let bare = |s: &str| !s.is_empty() && s.chars().next().map(|c| c.is_ascii_alphanumeric() || c == '_').unwrap_or(false)
        && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    let toml = |v: &Value| serde_json::to_string(&v.as_str().map(str::to_string).unwrap_or_else(|| v.to_string())).unwrap_or_default();
    let mut out = Vec::new();
    let mut attached = Vec::new();
    for (name, srv) in servers {
        if name.is_empty() || !(srv.get("command").is_some() || srv.get("url").is_some()) {
            continue;
        }
        let key = if bare(name) { name.clone() } else { serde_json::to_string(name).unwrap_or_default() };
        for field in ["command", "args", "env", "url", "headers"] {
            let Some(val) = srv.get(field) else { continue };
            let rendered = match field {
                "args" => match val.as_array() {
                    Some(a) => format!("[{}]", a.iter().map(toml).collect::<Vec<_>>().join(", ")),
                    None => continue,
                },
                "env" | "headers" => match val.as_object() {
                    Some(o) => format!(
                        "{{{}}}",
                        o.iter().map(|(k, v)| format!("{} = {}", serde_json::to_string(k).unwrap_or_default(), toml(v))).collect::<Vec<_>>().join(", ")
                    ),
                    None => continue,
                },
                _ => toml(val),
            };
            out.push("-c".to_string());
            let field = if field == "headers" { "http_headers" } else { field };
            out.push(format!("mcp_servers.{key}.{field}={rendered}"));
        }
        // headless: a prompt would read as a rejection, so this server's tools are pre-approved
        out.push("-c".to_string());
        out.push(format!("mcp_servers.{key}.default_tools_approval_mode=\"approve\""));
        attached.push(name.clone());
    }
    (out, attached)
}

/// How long a short-lived app-server gets to exit by itself once its stdin
/// closes, before it is terminated (docket
/// urgent-orgtree-s-hard-killing-of-codex-processes: a codex killed with a
/// call in flight to lsass is the public trigger of lsass's RPCRT4 crash).
pub const PROBE_GRACE: Duration = Duration::from_secs(5);

/// A short-lived app-server's read of one login: (account, rate limits).
/// Only the fallback now: `usage::codex` reads the same limits over HTTPS.
#[nolog]
pub async fn probe(exe: &std::path::Path, home: Option<&str>) -> Result<(Value, Value)> {
    let mut cmd = Command::new(exe);
    cmd.arg("app-server")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true);
    for (k, _) in std::env::vars() {
        if k.starts_with("ANTHROPIC_")
            || k.starts_with("CLAUDE_CODE_")
            || ["CLAUDECODE", "OPENAI_API_KEY", "CODEX_HOME", "ORGTREE_V2_TOKEN", "ORGTREE_DATA", "ELECTRON_RUN_AS_NODE"].contains(&k.as_str())
        {
            cmd.env_remove(&k);
        }
    }
    if let Some(h) = home {
        cmd.env("CODEX_HOME", h);
    }
    winproc::no_window(&mut cmd);
    winproc::own_group(&mut cmd);
    let mut child = cmd.spawn().with_context(|| format!("could not start {}", exe.display()))?;
    let job = winproc::child_job(&child);
    // from here on nothing returns before stop_gracefully: dropping the child
    // (kill_on_drop) or its job (kill-on-close) would be a hard kill
    let (mut stdin, stdout) = (child.stdin.take(), child.stdout.take());
    let frames = [
        json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize",
                "params": { "clientInfo": { "name": "orgtree", "title": "Orgtree", "version": env!("CARGO_PKG_VERSION") },
                            "capabilities": { "experimentalApi": true } } }),
        json!({ "jsonrpc": "2.0", "method": "initialized", "params": {} }),
        json!({ "jsonrpc": "2.0", "id": 2, "method": "account/read", "params": { "refreshToken": false } }),
        json!({ "jsonrpc": "2.0", "id": 3, "method": "account/rateLimits/read", "params": null }),
    ];
    let work = async {
        let (Some(input), Some(stdout)) = (stdin.as_mut(), stdout) else { return Err(anyhow!("the Codex app-server has no stdio")) };
        for f in frames {
            input.write_all(format!("{f}\n").as_bytes()).await?;
        }
        input.flush().await?;
        let mut lines = BufReader::new(stdout).lines();
        let (mut account, mut limits): (Option<Value>, Option<Result<Value>>) = (None, None);
        while let Ok(Some(l)) = lines.next_line().await {
            let Ok(v) = serde_json::from_str::<Value>(&l) else { continue };
            match v["id"].as_i64() {
                Some(2) => account = Some(v["result"]["account"].clone()),
                Some(3) => {
                    limits = Some(match v.get("error").filter(|e| !e.is_null()) {
                        Some(e) => Err(anyhow!("{}", e["message"].as_str().unwrap_or("account/rateLimits/read failed"))),
                        None => Ok(v["result"].clone()),
                    })
                }
                _ => {}
            }
            if account.is_some() && limits.is_some() {
                break;
            }
        }
        Ok::<_, anyhow::Error>((account, limits))
    };
    let got = tokio::time::timeout(Duration::from_secs(25), work).await;
    drop(stdin);
    let reason = match &got {
        Ok(Ok(_)) => "probe answered",
        Ok(Err(_)) => "probe failed",
        Err(_) => "probe timed out",
    };
    let who = format!("usage probe ({})", home.unwrap_or("default login"));
    crate::runtime::stop_gracefully(&mut child, job.as_ref(), &who, reason, PROBE_GRACE).await;
    drop(job);
    let (account, limits) = got.unwrap_or_else(|_| Err(anyhow!("the Codex app-server did not answer in time")))?;
    let limits = limits.ok_or_else(|| anyhow!("the Codex app-server closed without answering"))??;
    Ok((account.unwrap_or(Value::Null), limits))
}

#[cfg(test)]
mod sandbox_tests {
    use super::sandbox;

    #[test]
    fn interactive_session_keeps_the_sandbox() {
        assert_eq!((sandbox(true, "acceptEdits", false).mode, sandbox(true, "acceptEdits", false).approval), ("workspace-write", "on-request"));
        assert_eq!(sandbox(false, "acceptEdits", false).mode, "read-only");
        assert_eq!(sandbox(true, "bypassPermissions", false).mode, "danger-full-access");
        assert!(!sandbox(true, "acceptEdits", false).session0);
    }

    #[test]
    fn session0_turns_the_sandbox_off() {
        let w = sandbox(true, "acceptEdits", true);
        assert_eq!((w.mode, w.approval, w.session0), ("danger-full-access", "on-request", true));
        let r = sandbox(false, "acceptEdits", true);
        assert_eq!((r.mode, r.approval, r.session0), ("danger-full-access", "untrusted", true));
        let p = sandbox(true, "plan", true);
        assert_eq!(p.mode, "danger-full-access");
        // bypass already ran unsandboxed: nothing changes in the sandbox, nothing to log (and it is never asked, below)
        let b = sandbox(true, "bypassPermissions", true);
        assert_eq!((b.mode, b.approval, b.session0), ("danger-full-access", "never", false));
    }

    /// thread/start and thread/resume send `spec.sandbox.approval` unchanged, so this policy is what Codex is told.
    #[test]
    fn a_full_access_bypass_seat_is_never_asked() {
        for session0 in [false, true] {
            let b = sandbox(true, "bypassPermissions", session0);
            assert_eq!((b.mode, b.approval, b.session0), ("danger-full-access", "never", false), "session0={session0}");
        }
    }

    #[test]
    fn every_other_seat_keeps_its_approval_policy() {
        // no write access is read-only whatever the permission mode, bypass included
        for pm in ["default", "acceptEdits", "plan", "bypassPermissions"] {
            let r = sandbox(false, pm, false);
            assert_eq!((r.mode, r.approval, r.session0), ("read-only", "on-request", false), "read-only {pm}");
            // the Session 0 read-only fallback still declines every command and patch
            let r0 = sandbox(false, pm, true);
            assert_eq!((r0.mode, r0.approval, r0.session0), ("danger-full-access", "untrusted", true), "session 0 read-only {pm}");
        }
        for pm in ["default", "acceptEdits", "plan"] {
            let w = sandbox(true, pm, false);
            assert_eq!((w.mode, w.approval, w.session0), ("workspace-write", "on-request", false), "write {pm}");
            let w0 = sandbox(true, pm, true);
            assert_eq!((w0.mode, w0.approval, w0.session0), ("danger-full-access", "on-request", true), "session 0 write {pm}");
        }
    }
}

#[cfg(test)]
mod elicitation_stream_tests {
    use super::*;
    use tokio::io::AsyncWriteExt;

    /// A fake app-server's request must stay answerable while its unrelated
    /// notifications keep flowing; disconnect must cancel, not invent consent.
    #[tokio::test]
    async fn elicitation_stream_waits_for_human_without_blocking_and_cancels_on_disconnect() {
        let engine = Engine::for_tests(PathBuf::from("S:/orgtree/build/compaction-cmds-sol/elicit-test"));
        let caller = Caller { org_id:1, org_slug:"fixture".into(), agent_id:7, name:"fixture".into() };
        let (actor, mut events) = mpsc::unbounded_channel();
        let (writer, mut responses) = mpsc::unbounded_channel();
        let (_waiters, waiting) = mpsc::unbounded_channel();
        let (mut fake, reader) = tokio::io::duplex(8192);
        let process = uuid::Uuid::new_v4();
        let task = tokio::spawn(read_stdout(engine,Box::new(reader),caller,actor,process,writer,waiting,
            Policy {may_write:true,may_shell:true}));
        fake.write_all(b"{\"jsonrpc\":\"2.0\",\"id\":\"elicit-7\",\"method\":\"mcpServer/elicitation/request\",\"params\":{\"serverName\":\"fake-browser\",\"threadId\":\"thread-1\",\"turnId\":null,\"mode\":\"form\",\"message\":\"Allow opening the synthetic page?\",\"requestedSchema\":{\"type\":\"object\",\"properties\":{\"allow\":{\"type\":\"boolean\"}},\"required\":[\"allow\"]}}}\n").await.unwrap();
        assert!(tokio::time::timeout(Duration::from_millis(80),responses.recv()).await.is_err(),
            "a human permission request must not receive an automatic refusal or approval");
        fake.write_all(b"{\"method\":\"thread/status/changed\",\"params\":{\"threadId\":\"thread-1\"}}\n").await.unwrap();
        assert!(matches!(tokio::time::timeout(Duration::from_secs(2),events.recv()).await.unwrap(),
            Some(crate::runtime::Envelope { msg:AgentMsg::Codex(p,v), .. }) if p==process && v["method"]=="thread/status/changed"));
        drop(fake);
        task.await.unwrap();
        let response:Value=serde_json::from_str(&tokio::time::timeout(Duration::from_secs(2),responses.recv()).await.unwrap().unwrap()).unwrap();
        assert_eq!(response["id"],"elicit-7");
        assert_eq!(response["result"]["action"],"cancel");
        assert!(response.get("error").is_none());
    }
}

#[cfg(test)]
mod fast_mode_tests {
    use super::*;

    #[tokio::test]
    async fn fast_mode_sends_turn_override_without_changing_thread_or_model() {
        for tier in [Some("priority"),Some("default"),None] {
            let (out,mut sent)=mpsc::unbounded_channel::<String>();
            let (waiters,mut replies)=mpsc::unbounded_channel::<(i64,oneshot::Sender<Value>)>();
            let proc=CodexProc { pid:0,process:uuid::Uuid::nil(),out,who:"fixture".into(),stdin_close:None,waiters,
                next:AtomicI64::new(1),child:None,hosted:None,job:None,session_id:"same-thread".into(),model:"same-model".into(),
                effort:Some("high".into()),cwd:"fixture".into(),home:PathBuf::new(),rollout_path:None };
            let response=async {
                let frame:Value=serde_json::from_str(&sent.recv().await.unwrap()).unwrap();
                assert_eq!(frame["method"],"turn/start");
                assert_eq!(frame["params"]["threadId"],"same-thread");
                assert_eq!(frame["params"]["model"],"same-model");
                assert_eq!(frame["params"]["effort"],"high");
                assert!(frame["params"].get("serviceTier").is_none());
                assert_eq!(frame["params"].get("serviceTierForTurn").and_then(Value::as_str),tier);
                let (_,reply)=replies.recv().await.unwrap();
                reply.send(json!({"result":{"turn":{"id":"next"}}})).unwrap();
            };
            let (started,())=tokio::join!(proc.start_turn("hello",vec![],tier),response);
            assert_eq!(started.unwrap(),"next");
        }
    }
}

#[cfg(test)]
mod tool_result_timing_tests {
    use super::*;

    #[tokio::test]
    async fn tool_result_timing_codex_answer_keeps_primary_and_timing_separate() {
        let engine = Engine::for_tests(PathBuf::from("unused-tool-result-timing"));
        let caller = Caller { org_id: 1, org_slug: "fixture".into(), agent_id: 7, name: "fixture".into() };
        let (actor, _rx) = mpsc::unbounded_channel();
        let result = answer(&engine, &caller, &actor, "item/tool/call",
            &json!({"tool":"not_a_real_tool","arguments":{},"callId":"call-1"}),
            Policy { may_write: false, may_shell: false }, uuid::Uuid::nil()).await.unwrap();
        assert_eq!(result["success"], false);
        let items = result["contentItems"].as_array().unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0]["type"], "inputText");
        assert_eq!(items[0]["text"], "unknown tool not_a_real_tool");
        crate::tools::result_timing::assert_time_line(items[1]["text"].as_str().unwrap());
    }
}

#[cfg(test)]
mod rollout_tool_tests {
    use super::*;

    fn card(name: &str) -> Value {
        json!({ "type": "function", "name": name, "description": format!("probe {name}"),
                "inputSchema": { "type": "object", "properties": {}, "required": [] } })
    }

    /// a CODEX_HOME holding one thread's rollout, laid out as Codex lays it out
    fn home_with(thread: &str, first: &str, rest: &str) -> (std::path::PathBuf, std::path::PathBuf) {
        let home = std::env::temp_dir().join(format!("orgtree-rollout-tools-{}", crate::util::random_hex(8)));
        let dir = home.join("sessions").join("2026").join("10").join("18");
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join(format!("rollout-2026-10-18T13-00-00-{thread}.jsonl"));
        std::fs::write(&file, format!("{first}\n{rest}")).unwrap();
        (home, file)
    }

    fn meta(thread: &str, tools: Vec<Value>) -> String {
        json!({ "timestamp": "2026-10-18T13:00:00.000Z", "type": "session_meta",
                "payload": { "id": thread, "cwd": "C:/scratch", "base_instructions": { "text": "keep me" },
                             "dynamic_tools": tools, "history_mode": "full" } }).to_string()
    }

    const REST: &str = r#"{"type":"turn_context","payload":{"model":"m"}}
{"type":"response_item","payload":{"text":"café \u00e9"}}
"#;

    #[test]
    fn matching_header_does_not_hide_a_stale_compaction_or_later_update() {
        let old = vec![card("orgtree_message"), card("orgtree_obsolete")];
        let mut current = vec![card("orgtree_message"), card("orgtree_thread")];
        current[0]["inputSchema"]["properties"]["thread"] = json!({"type":"string"});
        for kind in ["compacted", "dynamic_tools_updated"] {
            let saved = json!({"thread_id":"t1","tools":old});
            let stale = if kind == "compacted" {
                json!({"resume_metadata":{"dynamic_tools":saved},"replacement_history":[{"keep":1}]})
            } else { saved };
            let prefix = format!("{REST}{}\r\n", json!({"type":"compacted","payload":{"resume_metadata":{
                "dynamic_tools":{"thread_id":"t1","tools":current}}}}));
            let tail = format!("\r\n{}\n{REST}", json!({"type":"dynamic_tools_updated","payload":{"thread_id":"other","tools":old}}));
            let row = json!({"ordinal":12,"type":kind,"payload":stale});
            let header = meta("t1", current.clone());
            let (home, file) = home_with("t1", &header, &format!("{prefix}{row}{tail}"));
            assert!(sync_rollout_tools("t1", home.to_str(), &current), "{kind}");
            let mut expected = row.clone();
            let target = if kind == "compacted" { &mut expected["payload"]["resume_metadata"]["dynamic_tools"] }
                else { &mut expected["payload"] };
            target["tools"] = json!(current);
            assert_eq!(std::fs::read_to_string(&file).unwrap(), format!("{header}\n{prefix}{expected}{tail}"));
            assert!(!sync_rollout_tools("t1", home.to_str(), &current));
            // The earlier compacted row will now be stale. Only the last one matters.
            assert!(sync_rollout_tools("t1", home.to_str(), &[]));
            assert!(!sync_rollout_tools("t1", home.to_str(), &[]));
            std::fs::remove_dir_all(home).unwrap();
        }
    }

    // Optional loopback app-server probe. Only accepts bytes on stdin, never a caller-supplied path.
    #[test]
    #[ignore = "manual Codex compact/resume fixture"]
    fn refresh_synthetic_rollout() {
        // The probe pipes {"fixture":"<synthetic JSONL>", "cards":[...]} to this test.
        if std::env::var("ORGTREE_CODEX_ROLLOUT_PROBE").as_deref() != Ok("1") {
            return;
        }
        let request: Value = serde_json::from_reader(std::io::stdin()).unwrap();
        let (header, rest) = request["fixture"].as_str().unwrap().split_once('\n').unwrap();
        let thread = serde_json::from_str::<Value>(header).unwrap()["payload"]["id"].as_str().unwrap().parse::<uuid::Uuid>().unwrap().to_string();
        let (home, file) = home_with(&thread, header, rest);
        assert!(sync_rollout_tools(&thread, home.to_str(), request["cards"].as_array().unwrap()));
        println!("FIXTURE={}", json!(std::fs::read_to_string(file).unwrap()));
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn a_resume_gets_the_current_cards_in_the_rollout_and_nothing_else_changes() {
        let (home, file) = home_with("t1", &meta("t1", vec![card("orgtree_status")]), REST);
        let now = vec![card("orgtree_status"), card("orgtree_project")];
        assert!(sync_rollout_tools("t1", home.to_str(), &now), "the cards differ, so the rollout is rewritten");
        let text = std::fs::read_to_string(&file).unwrap();
        let (first, rest) = text.split_once('\n').unwrap();
        let m: Value = serde_json::from_str(first).unwrap();
        assert_eq!(m["payload"]["dynamic_tools"], Value::Array(now.clone()), "the thread now carries orgtree_project");
        assert_eq!(m["payload"]["base_instructions"]["text"], "keep me", "the rest of session_meta stays");
        assert_eq!(m["type"], "session_meta");
        assert_eq!(rest, REST, "every later line is byte-identical");
        let left = std::fs::read_dir(file.parent().unwrap()).unwrap().count();
        assert_eq!(left, 1, "no temporary file is left beside the rollout");
        assert!(!sync_rollout_tools("t1", home.to_str(), &now), "the same cards again: nothing to write");
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn a_rollout_is_left_alone_when_the_cards_match_or_it_is_not_one_codex_wrote() {
        let same = vec![card("orgtree_status")];
        let (home, file) = home_with("t2", &meta("t2", same.clone()), REST);
        let before = std::fs::read(&file).unwrap();
        assert!(!sync_rollout_tools("t2", home.to_str(), &same));
        assert_eq!(std::fs::read(&file).unwrap(), before);
        assert!(!sync_rollout_tools("missing", home.to_str(), &same), "no rollout for the thread");
        let (wrong, path) = home_with("t2", &meta("t1", vec![]), REST);
        let untouched = std::fs::read(&path).unwrap();
        assert!(!sync_rollout_tools("t2", wrong.to_str(), &same));
        assert_eq!(std::fs::read(path).unwrap(), untouched);
        std::fs::remove_dir_all(wrong).unwrap();
        let (home2, file2) = home_with("t3", r#"{"type":"turn_context"}"#, REST);
        let before2 = std::fs::read(&file2).unwrap();
        assert!(!sync_rollout_tools("t3", home2.to_str(), &[card("orgtree_project")]), "line 1 is not a session_meta");
        assert_eq!(std::fs::read(&file2).unwrap(), before2);
        let _ = std::fs::remove_dir_all(&home);
        let _ = std::fs::remove_dir_all(&home2);
    }
}
