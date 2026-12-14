//! The agent-tool bridge for CLIs that can only launch MCP servers as
//! processes (Antigravity). `orgtree-engine mcp-bridge --pipe <name>` is a
//! stdio MCP server that relays JSON-RPC lines to the engine over a named
//! pipe (Windows) or a Unix domain socket (macOS, Linux; `<name>` is then the
//! socket's path); either is created per agent process with an unguessable
//! name, and that name is what identifies the agent. The engine side answers
//! with the same tools the in-process MCP server serves.
//!
//! A socket lives in a private folder of this engine's (0700, the socket
//! 0600, only this user's processes are answered): `<data>/bridge` when the
//! path fits a socket address, else one named after the data folder under
//! `$XDG_RUNTIME_DIR` or `$TMPDIR`. It goes when its agent process does or
//! the engine stops; the engine clears what a killed run left at its start.
//!
//! Also `orgtree-engine agy-hook <rights.json>`: Antigravity's PreToolUse hook
//! for a narrowed seat — it reads the pending call on stdin and denies the
//! tools the seat's scope closed (and, on edit-off / plan-mode seats, any tool
//! outside the verified read-only + granted-MCP allowlist). It never guesses:
//! missing/unreadable/malformed rights files, unreadable stdin, missing tool
//! names, and internal panics all exit `0` with `{"decision":"deny", ...}` so
//! Antigravity 1.5.25+'s fail-open workspace hook runner still blocks the call.

use std::process::ExitCode;
use std::sync::Arc;

use anyhow::Result;
use serde_json::{json, Value};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio_util::sync::CancellationToken;

use crate::engine::Engine;
use crate::runtime::Caller;
use crate::tools::defs::MailShape;

/// `mcp-bridge --pipe <name>`: relay stdio to the engine's pipe.
pub fn run(args: &[String]) -> ExitCode {
    let pipe = args.windows(2).find(|w| w[0] == "--pipe").map(|w| w[1].clone());
    let Some(pipe) = pipe else {
        eprintln!("usage: orgtree-engine mcp-bridge --pipe <name>");
        return ExitCode::from(2);
    };
    let rt = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("orgtree mcp-bridge: {e}");
            return ExitCode::from(1);
        }
    };
    rt.block_on(relay(pipe))
}

async fn relay(name: String) -> ExitCode {
    match relay_io(&name, tokio::io::stdin(), tokio::io::stdout()).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("orgtree mcp-bridge: cannot reach the engine ({e})");
            ExitCode::from(1)
        }
    }
}

/// Reach the engine at `name`, then copy `input` to it and its answers to
/// `output` until either side closes.
#[logged]
async fn relay_io<R: AsyncRead + Unpin, W: AsyncWrite + Unpin>(name: &str, input: R, output: W) -> std::io::Result<()> {
    let conn = connect(name).await?;
    let (mut from_engine, mut to_engine) = tokio::io::split(conn);
    let (mut input, mut output) = (input, output);
    tokio::select! {
        _ = tokio::io::copy(&mut input, &mut to_engine) => {}
        _ = tokio::io::copy(&mut from_engine, &mut output) => {}
    }
    Ok(())
}

/// Open the engine's named pipe, waiting briefly while every instance is busy.
#[cfg(windows)]
#[logged]
async fn connect(name: &str) -> std::io::Result<tokio::net::windows::named_pipe::NamedPipeClient> {
    use tokio::net::windows::named_pipe::ClientOptions;
    const ERROR_PIPE_BUSY: i32 = 231;
    let mut tries = 0;
    loop {
        match ClientOptions::new().open(name) {
            Ok(p) => return Ok(p),
            Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY) && tries < 100 => {
                tries += 1;
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            }
            Err(e) => return Err(e),
        }
    }
}

/// Connect to the engine's socket, waiting briefly while its backlog is full
/// (EAGAIN on Linux, ECONNREFUSED on macOS), as on PIPE_BUSY on Windows.
#[cfg(unix)]
#[logged]
async fn connect(path: &str) -> std::io::Result<tokio::net::UnixStream> {
    use std::io::ErrorKind;
    let mut tries = 0;
    loop {
        match tokio::net::UnixStream::connect(path).await {
            Ok(s) => return Ok(s),
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::ConnectionRefused) && tries < 100 => {
                tries += 1;
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            }
            Err(e) => return Err(e),
        }
    }
}

/// Ordinary bridge callers do not need launch-readiness observation; the
/// mail tools are listed in `shape`.
#[logged]
pub fn serve(engine: Arc<Engine>, caller: Caller, cancel: CancellationToken, shape: MailShape) -> Result<String> {
    serve_observed_with_timeout(engine, caller, cancel, None, shape, None)
}

/// Like `serve`, with a bounded per-`tools/call` timeout (used by Antigravity
/// seats only; other harnesses pass `None`).
#[logged]
pub fn serve_with_timeout(engine: Arc<Engine>, caller: Caller, cancel: CancellationToken, shape: MailShape,
                          tool_timeout: Option<std::time::Duration>) -> Result<String> {
    serve_observed_with_timeout(engine, caller, cancel, None, shape, tool_timeout)
}

/// Serve this agent's tools on a fresh named pipe until `cancel`, the mail
/// tools in `shape`; returns its name.
#[cfg(windows)]
#[logged]
pub fn serve_observed(engine: Arc<Engine>, caller: Caller, cancel: CancellationToken, ready: Option<tokio::sync::watch::Sender<bool>>,
                      shape: MailShape) -> Result<String> {
    serve_observed_with_timeout(engine, caller, cancel, ready, shape, None)
}

#[cfg(windows)]
#[logged]
pub fn serve_observed_with_timeout(engine: Arc<Engine>, caller: Caller, cancel: CancellationToken, ready: Option<tokio::sync::watch::Sender<bool>>,
                                   shape: MailShape, tool_timeout: Option<std::time::Duration>) -> Result<String> {
    use tokio::net::windows::named_pipe::ServerOptions;
    let name = format!(r"\\.\pipe\orgtree-mcp-{}", crate::util::random_hex(16));
    // a CLI the sign-in helper hosts in the user's session connects too,
    // whatever this engine's rights (`create_user_pipe`)
    let first = crate::winproc::create_user_pipe(ServerOptions::new().first_pipe_instance(true).reject_remote_clients(true), &name)?;
    let pipe_name = name.clone();
    tokio::spawn(async move {
        let mut server = first;
        loop {
            tokio::select! {
                r = server.connect() => if r.is_err() { break },
                _ = cancel.cancelled() => break,
            }
            let conn = server;
            server = match crate::winproc::create_user_pipe(ServerOptions::new().reject_remote_clients(true), &pipe_name) {
                Ok(s) => s,
                Err(_) => break,
            };
            tokio::spawn(connection(engine.clone(), caller.clone(), conn, cancel.clone(), ready.clone(), shape, tool_timeout));
        }
    });
    Ok(name)
}

/// Serve this agent's tools on a fresh Unix socket until `cancel` (or the
/// engine stops), the mail tools in `shape`; returns its path.
#[cfg(unix)]
#[logged]
pub fn serve_observed(engine: Arc<Engine>, caller: Caller, cancel: CancellationToken, ready: Option<tokio::sync::watch::Sender<bool>>,
                      shape: MailShape) -> Result<String> {
    serve_observed_with_timeout(engine, caller, cancel, ready, shape, None)
}

#[cfg(unix)]
#[logged]
pub fn serve_observed_with_timeout(engine: Arc<Engine>, caller: Caller, cancel: CancellationToken, ready: Option<tokio::sync::watch::Sender<bool>>,
                                   shape: MailShape, tool_timeout: Option<std::time::Duration>) -> Result<String> {
    let name = format!("orgtree-mcp-{}", crate::util::random_hex(8));
    let mut refused = Vec::new();
    for dir in socket_dirs(&engine.cfg.data_root) {
        let path = dir.join(&name);
        match listen(&dir, &path) {
            Ok((listener, text)) => {
                tokio::spawn(accept(engine, caller, listener, path, cancel, ready, shape, tool_timeout));
                return Ok(text);
            }
            Err(e) => refused.push(format!("{}: {e:#}", dir.display())),
        }
    }
    anyhow::bail!("no folder can hold the tool bridge's socket ({})", refused.join("; "))
}

/// A socket address holds a path of fewer bytes than this (its NUL ends it).
#[cfg(unix)]
const SUN_PATH: usize = if cfg!(any(target_os = "linux", target_os = "android")) { 108 } else { 104 };

/// The folders a socket of this engine's may live in, best first: its data
/// folder, then the user's runtime and temp folders (named after the data
/// folder, so engines with different data folders never share one).
#[cfg(unix)]
#[logged]
pub(crate) fn socket_dirs(data_root: &std::path::Path) -> Vec<std::path::PathBuf> {
    use sha2::{Digest, Sha256};
    use std::os::unix::ffi::OsStrExt;
    use std::path::PathBuf;
    let tag = hex::encode(&Sha256::digest(data_root.as_os_str().as_bytes())[..4]);
    let mut dirs = vec![data_root.join("bridge")];
    if let Some(run) = std::env::var_os("XDG_RUNTIME_DIR").filter(|v| !v.is_empty()) {
        dirs.push(PathBuf::from(run).join(format!("orgtree-{tag}")));
    }
    let tmp = std::env::var_os("TMPDIR").filter(|v| !v.is_empty()).map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/tmp"));
    dirs.push(tmp.join(format!("orgtree-{}-{tag}", unsafe { libc::geteuid() })));
    dirs
}

/// Whether a POSIX shell takes `s` as one word: nothing it splits on, quotes,
/// expands or globs.
#[cfg(unix)]
#[logged]
pub(crate) fn shell_safe(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || "/._-+,:@%".contains(c))
}

/// The first of this engine's private folders (`socket_dirs`) whose path a
/// shell takes as one word, for the CLI hooks that run through one.
#[cfg(unix)]
#[logged]
pub(crate) fn shell_safe_dir(data_root: &std::path::Path) -> Option<std::path::PathBuf> {
    socket_dirs(data_root).into_iter().find(|d| d.to_str().is_some_and(shell_safe) && private_dir(d).is_ok())
}

/// `dir` as a private folder of this user's: created 0700 when missing (its
/// parent must exist); an existing one must be a real folder this user owns,
/// and loses any group or other access.
#[cfg(unix)]
#[logged]
fn private_dir(dir: &std::path::Path) -> Result<()> {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
    match std::fs::DirBuilder::new().mode(0o700).create(dir) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e.into()),
    }
    let meta = std::fs::symlink_metadata(dir)?;
    anyhow::ensure!(meta.is_dir(), "it is not a folder");
    anyhow::ensure!(meta.uid() == unsafe { libc::geteuid() }, "another user owns it");
    if meta.mode() & 0o077 != 0 {
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

/// Bind the socket `path` in the private folder `dir`, the socket 0600;
/// returns the listener and the path as the text the CLI is given.
#[cfg(unix)]
#[logged]
pub(crate) fn listen(dir: &std::path::Path, path: &std::path::Path) -> Result<(tokio::net::UnixListener, String)> {
    use std::os::unix::fs::PermissionsExt;
    let text = path.to_str().ok_or_else(|| anyhow::anyhow!("the path is not UTF-8"))?.to_string();
    anyhow::ensure!(text.len() < SUN_PATH, "the path is {} bytes; a socket address holds {}", text.len(), SUN_PATH - 1);
    private_dir(dir)?;
    let listener = tokio::net::UnixListener::bind(path)?;
    if let Err(e) = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)) {
        let _ = std::fs::remove_file(path);
        return Err(e.into());
    }
    Ok((listener, text))
}

/// Answer this agent's connections until `cancel` or the engine stops; the
/// socket file goes with the listener.
#[cfg(unix)]
#[logged]
async fn accept(engine: Arc<Engine>, caller: Caller, listener: tokio::net::UnixListener, path: std::path::PathBuf, cancel: CancellationToken,
                ready: Option<tokio::sync::watch::Sender<bool>>, shape: MailShape, tool_timeout: Option<std::time::Duration>) {
    struct Unlink(std::path::PathBuf);
    impl Drop for Unlink {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }
    let _unlink = Unlink(path);
    let me = unsafe { libc::geteuid() };
    loop {
        let r = tokio::select! {
            r = listener.accept() => r,
            _ = cancel.cancelled() => break,
            _ = engine.shutdown.cancelled() => break,
        };
        match r {
            // the folder admits only this user; any other peer is refused all the same
            Ok((conn, _)) if conn.peer_cred().map(|c| c.uid()).ok() == Some(me) => {
                tokio::spawn(connection(engine.clone(), caller.clone(), conn, cancel.clone(), ready.clone(), shape, tool_timeout));
            }
            Ok(_) => {}
            // a peer that left before it was accepted, or no file handles to spare: keep serving
            Err(_) => tokio::time::sleep(std::time::Duration::from_millis(50)).await,
        }
    }
}

/// At the engine's start: remove the sockets a killed earlier run of it left
/// in its folders (only this user's private ones), and the hook copies its
/// agents had there (`runtime::agy::sh_command` writes them again).
#[cfg(unix)]
#[logged]
pub fn clear_stale(data_root: &std::path::Path) {
    use std::os::unix::fs::MetadataExt;
    let me = unsafe { libc::geteuid() };
    for dir in socket_dirs(data_root) {
        let Ok(meta) = std::fs::symlink_metadata(&dir) else { continue };
        if !meta.is_dir() || meta.uid() != me {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with("orgtree-mcp-") || name.starts_with("orgtree-hook-") || name.starts_with("orgtree-mail-") {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
}

/// Format the MCP `isError: true` response returned when an Antigravity tool
/// call exceeds its bounded engine timeout.
#[nolog]
fn timeout_tool_response(id: &Value, tool: &str, limit: std::time::Duration, elapsed: std::time::Duration) -> Value {
    let shown = if limit.subsec_nanos() == 0 {
        format!("{}s", limit.as_secs())
    } else {
        format!("{:.1}s", limit.as_secs_f64())
    };
    let result = crate::tools::result_timing::finish(
        json!({
            "content": [{
                "type": "text",
                "text": format!("{tool} timed out after {shown} waiting for the Orgtree engine; the action may still have taken effect — check the current state before retrying.")
            }],
            "isError": true
        }),
        elapsed,
    );
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

/// One CLI-side MCP session: each request answered as its own request, the
/// mail tools listed in `shape`.
async fn connection<S>(engine: Arc<Engine>, caller: Caller, conn: S, cancel: CancellationToken, ready: Option<tokio::sync::watch::Sender<bool>>,
                       shape: MailShape, tool_timeout: Option<std::time::Duration>)
where
    S: AsyncRead + AsyncWrite + Send + 'static,
{
    connection_with(engine, caller, conn, cancel, ready, shape, tool_timeout, |engine, caller, msg, shape| async move {
        crate::tools::handle_mcp_as(&engine, &caller, &msg, shape).await
    }).await;
}

async fn connection_with<S, F, Fut>(
    engine: Arc<Engine>,
    caller: Caller,
    conn: S,
    cancel: CancellationToken,
    ready: Option<tokio::sync::watch::Sender<bool>>,
    shape: MailShape,
    tool_timeout: Option<std::time::Duration>,
    handle_mcp: F,
)
where
    S: AsyncRead + AsyncWrite + Send + 'static,
    F: Fn(Arc<Engine>, Caller, Value, MailShape) -> Fut + Send + Sync + 'static,
    Fut: std::future::Future<Output = Value> + Send + 'static,
{
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let (read, mut write) = tokio::io::split(conn);
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<(String, Option<&'static str>)>();
    let handle_mcp = Arc::new(handle_mcp);
    tokio::spawn(async move {
        let mut initialized = false;
        while let Some((line, observed)) = rx.recv().await {
            if write.write_all(line.as_bytes()).await.is_err() || write.write_all(b"\n").await.is_err() || write.flush().await.is_err() {
                break;
            }
            // Observe only successful responses actually flushed to this
            // launch's MCP connection, never a request merely received.
            if observed == Some("initialize") { initialized = true; }
            if initialized && observed == Some("tools/list") {
                if let Some(ready) = &ready { let _ = ready.send(true); }
            }
        }
    });
    let mut lines = BufReader::new(read).lines();
    loop {
        let line = tokio::select! {
            l = lines.next_line() => l,
            _ = cancel.cancelled() => break,
        };
        let Ok(Some(line)) = line else { break };
        let Ok(msg) = serde_json::from_str::<Value>(&line) else { continue };
        // notifications (initialized, cancelled) need no answer
        if msg.get("id").map(Value::is_null).unwrap_or(true) {
            continue;
        }
        let (engine, caller, tx, handle_mcp) = (engine.clone(), caller.clone(), tx.clone(), handle_mcp.clone());
        let span = crate::trace::request(&crate::trace::agent_client(caller.agent_id, &caller.name));
        tokio::spawn(tracing::Instrument::instrument(
            async move {
                let resp = if msg["method"]=="orgtree/interruptBoundary" {
                    let value=if let Some(process)=msg["params"]["process"].as_str().and_then(|s|uuid::Uuid::parse_str(s).ok()) {
                        crate::tools::control::ask_actor(&engine,caller.org_id,caller.agent_id,
                            |reply|crate::runtime::AgentMsg::InterruptBoundary{process,reply}).await
                    } else {json!({"interrupted":false})};
                    json!({"jsonrpc":"2.0","id":msg["id"],"result":value})
                } else if msg["method"].as_str() == Some("tools/call") {
                    if let Some(limit) = tool_timeout {
                        let started = std::time::Instant::now();
                        let tool = msg.pointer("/params/name").and_then(Value::as_str).unwrap_or("unknown").to_string();
                        let caller_name = caller.name.clone();
                        let (done_tx, done_rx) = tokio::sync::oneshot::channel();
                        let msg_bg = msg.clone();
                        let tool_bg = tool.clone();
                        let caller_bg = caller_name.clone();
                        let call_span = tracing::Span::current();
                        tokio::spawn(tracing::Instrument::instrument(
                            async move {
                                let resp = handle_mcp(engine, caller, msg_bg, shape).await;
                                if done_tx.send(resp).is_err() {
                                    tracing::info!(
                                        agent = %caller_bg,
                                        tool = %tool_bg,
                                        elapsed_ms = started.elapsed().as_millis() as u64,
                                        "detached timed-out Antigravity MCP tool call finished in background"
                                    );
                                }
                            },
                            call_span,
                        ));
                        match tokio::time::timeout(limit, done_rx).await {
                            Ok(Ok(resp)) => resp,
                            Ok(Err(_)) => {
                                tracing::warn!(agent = %caller_name, tool = %tool,
                                    "Antigravity MCP tool handler exited without replying");
                                json!({
                                    "jsonrpc": "2.0",
                                    "id": msg["id"],
                                    "result": crate::tools::result_timing::finish(
                                        json!({
                                            "content": [{ "type": "text", "text": format!("{tool} failed inside the engine before replying") }],
                                            "isError": true
                                        }),
                                        started.elapsed(),
                                    )
                                })
                            }
                            Err(_) => {
                                tracing::warn!(agent = %caller_name, tool = %tool, timeout_ms = limit.as_millis() as u64,
                                    "Antigravity MCP tool call timed out; handler detached to finish in background");
                                timeout_tool_response(&msg["id"], &tool, limit, started.elapsed())
                            }
                        }
                    } else {
                        handle_mcp(engine, caller, msg.clone(), shape).await
                    }
                } else {
                    handle_mcp(engine, caller, msg.clone(), shape).await
                };
                let observed = if resp.get("error").is_none() && resp.get("result").is_some() {
                    match msg["method"].as_str() {
                        Some("initialize") => Some("initialize"),
                        Some("tools/list") => Some("tools/list"),
                        _ => None,
                    }
                } else { None };
                let _ = tx.send((resp.to_string(), observed));
            },
            span,
        ));
    }
}

/// `agy-steer pre|post`: Antigravity's invocation hook for mid-turn mail (as
/// in 3.x). It claims the handoff the engine left in this agent's private
/// steer folder (`ORGTREE_AGY_STEER_DIR`), hands it to the CLI as a user
/// step (after an invocation also forcing the run to continue), and leaves a
/// receipt the engine commits the delivery on.
pub fn steer(args: &[String]) -> ExitCode {
    use std::io::{Read, Write};
    let mut raw = Vec::new();
    let _ = std::io::stdin().read_to_end(&mut raw);
    if args.first().map(String::as_str)==Some("post") { held_invocation_boundary(); }
    let nothing = || {
        println!("{{}}");
        ExitCode::SUCCESS
    };
    let Some(dir) = std::env::var_os("ORGTREE_AGY_STEER_DIR").map(std::path::PathBuf::from) else { return nothing() };
    let (pending, claimed) = (dir.join("pending.json"), dir.join("claimed.json"));
    if std::fs::rename(&pending, &claimed).is_err() {
        return nothing();
    }
    let msg: Value = std::fs::read(&claimed).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(Value::Null);
    let (Some(id), Some(text)) = (msg["id"].as_str(), msg["text"].as_str()) else {
        let _ = std::fs::remove_file(&claimed);
        return nothing();
    };
    let mut out = json!({ "injectSteps": [{ "userMessage": text }] });
    if args.first().map(String::as_str) == Some("post") {
        out["terminationBehavior"] = json!("force_continue");
    }
    println!("{out}");
    let _ = std::io::stdout().flush();
    let tmp = dir.join("emitted.tmp");
    if std::fs::write(&tmp, json!({ "id": id, "at": crate::util::now_iso() }).to_string()).is_ok() {
        let _ = std::fs::rename(&tmp, dir.join("emitted.json"));
    }
    let _ = std::fs::remove_file(&claimed);
    ExitCode::SUCCESS
}

/// The existing owned PostInvocation hook remains blocked until the actor has
/// considered the queued interrupt. No mail is claimed before this check.
#[nolog]
fn held_invocation_boundary() {
    let (Ok(pipe),Ok(process))=(std::env::var("ORGTREE_INTERRUPT_PIPE"),std::env::var("ORGTREE_INTERRUPT_PROCESS")) else {return};
    let Ok(rt)=tokio::runtime::Builder::new_current_thread().enable_all().build() else {return};
    rt.block_on(async {
        use tokio::io::{AsyncBufReadExt,AsyncWriteExt,BufReader};
        let _=tokio::time::timeout(std::time::Duration::from_secs(5),async {
            let mut conn=connect(&pipe).await?;
            let request=json!({"jsonrpc":"2.0","id":1,"method":"orgtree/interruptBoundary","params":{"process":process}});
            conn.write_all(format!("{request}\n").as_bytes()).await?;
            conn.flush().await?;
            let mut line=String::new();
            BufReader::new(conn).read_line(&mut line).await?;
            Ok::<(),std::io::Error>(())
        }).await;
    });
}

const HOOK_REFUSING: &str = " - refusing the call rather than guessing";
const HOOK_PANIC_JSON: &str = r#"{"decision":"deny","reason":"orgtree: this agent's permission hook hit an internal error - refusing the call rather than guessing"}"#;

pub struct AgyRightsPolicy {
    deny: std::collections::BTreeMap<String, String>,
    deny_prefixes: Vec<(String, String)>,
    default_deny: Option<String>,
    allow: Vec<String>,
    allow_prefixes: Vec<String>,
    allow_mcp_servers: Vec<String>,
}

#[nolog]
impl AgyRightsPolicy {
    pub fn parse_value(val: &Value) -> std::result::Result<Self, String> {
        parse_hook_policy_value(val)
    }

    /// Evaluate a tool call against this rights policy. Returns `Ok(())` when
    /// permitted, or `Err(reason)` (without the `"orgtree: "` prefix) when denied.
    pub fn check(&self, tool_name: Option<&str>, payload_or_args: &Value) -> std::result::Result<(), String> {
        let Some(n) = tool_name.map(normalize_hook_tool_name).filter(|s| !s.is_empty()) else {
            return Err(format!("this agent's permission hook found no tool name in the call it was given{HOOK_REFUSING}"));
        };
        // 1. Explicit exact tool deny (preserves specific capability refusal reason).
        if let Some(reason) = self.deny.get(n) {
            return Err(reason.clone());
        }
        // 2. Explicit prefix deny (e.g. `browser_*`, `webview_browser*`, `swarm_*`).
        if let Some((_, reason)) = self.deny_prefixes.iter().find(|(p, _)| n.starts_with(p.as_str())) {
            return Err(reason.clone());
        }
        // 3. Default-deny allowlist mode (used on edit-off / plan-mode seats so
        //    renamed or newly introduced mutating tools cannot silently slip through).
        if let Some(default_reason) = &self.default_deny {
            if matches!(n, "call_mcp_tool" | "list_resources" | "read_resource") {
                return match hook_mcp_server_name(payload_or_args) {
                    Some(srv) if self.allow_mcp_servers.iter().any(|allowed| allowed == srv) => Ok(()),
                    Some(srv) => Err(format!(
                        "this agent may not call ungranted MCP server '{srv}' via '{n}' on an edit-off or plan-mode seat{HOOK_REFUSING}"
                    )),
                    None => Err(format!(
                        "this agent's permission hook found no MCP ServerName on '{n}'{HOOK_REFUSING}"
                    )),
                };
            }
            if self.allow.iter().any(|allowed| allowed == n) {
                return Ok(());
            }
            if self.allow_prefixes.iter().any(|p| n.starts_with(p.as_str()) && n.len() > p.len()) {
                return Ok(());
            }
            return Err(default_reason.replace("{tool}", n));
        }
        Ok(())
    }
}

#[nolog]
fn hook_deny_value(reason: impl std::fmt::Display) -> Value {
    json!({ "decision": "deny", "reason": format!("orgtree: {reason}") })
}

#[nolog]
fn normalize_hook_tool_name(raw: &str) -> &str {
    let trimmed = raw.trim();
    trimmed.strip_prefix("default_api:").map(str::trim).unwrap_or(trimmed)
}

#[nolog]
fn parse_string_list(obj: &serde_json::Map<String, Value>, key: &str) -> std::result::Result<Vec<String>, String> {
    let Some(val) = obj.get(key) else { return Ok(Vec::new()) };
    let Some(arr) = val.as_array() else {
        return Err(format!("rights field {key:?} is not an array"));
    };
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        let Some(s) = item.as_str().map(str::trim).filter(|s| !s.is_empty()) else {
            return Err(format!("rights field {key:?} contains a non-string or empty entry"));
        };
        out.push(s.to_string());
    }
    Ok(out)
}

#[nolog]
fn parse_hook_policy(bytes: &[u8]) -> std::result::Result<AgyRightsPolicy, String> {
    let val = serde_json::from_slice::<Value>(bytes).map_err(|_| "rights file is not valid JSON".to_string())?;
    parse_hook_policy_value(&val)
}

#[nolog]
fn parse_hook_policy_value(val: &Value) -> std::result::Result<AgyRightsPolicy, String> {
    let Some(obj) = val.as_object() else {
        return Err("rights file top-level value is not a JSON object".to_string());
    };
    if let Some(ver) = obj.get("version") {
        if ver.as_u64() != Some(2) {
            return Err(format!("unsupported rights policy version {ver}"));
        }
        let Some(deny_obj) = obj.get("deny").and_then(Value::as_object) else {
            return Err("rights policy v2 is missing a 'deny' object".to_string());
        };
        let mut deny = std::collections::BTreeMap::new();
        for (k, v) in deny_obj {
            let Some(reason) = v.as_str().map(str::trim).filter(|s| !s.is_empty()) else {
                return Err(format!("rights policy 'deny' entry {k:?} has an invalid reason"));
            };
            deny.insert(k.clone(), reason.to_string());
        }
        let mut deny_prefixes = Vec::new();
        if let Some(prefixes_val) = obj.get("deny_prefixes") {
            let Some(arr) = prefixes_val.as_array() else {
                return Err("rights policy 'deny_prefixes' is not an array".to_string());
            };
            for item in arr {
                let prefix = item.get("prefix").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty());
                let reason = item.get("reason").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty());
                match (prefix, reason) {
                    (Some(p), Some(r)) => deny_prefixes.push((p.to_string(), r.to_string())),
                    _ => return Err("rights policy 'deny_prefixes' entry is invalid".to_string()),
                }
            }
        }
        let default_deny = match obj.get("default_deny") {
            None | Some(Value::Null) => None,
            Some(v) => match v.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                Some(s) => Some(s.to_string()),
                None => return Err("rights policy 'default_deny' must be a non-empty string".to_string()),
            },
        };
        let allow = parse_string_list(obj, "allow")?;
        let allow_prefixes = parse_string_list(obj, "allow_prefixes")?;
        let allow_mcp_servers = parse_string_list(obj, "allow_mcp_servers")?;
        if deny.is_empty() && deny_prefixes.is_empty() && default_deny.is_none() {
            return Err("rights policy has no active rules".to_string());
        }
        return Ok(AgyRightsPolicy { deny, deny_prefixes, default_deny, allow, allow_prefixes, allow_mcp_servers });
    }
    // Legacy v1 flat map (`{ "<tool>": "<reason>" }`): must be non-empty and
    // contain only non-empty string reasons; `{}` fails closed.
    if obj.is_empty() {
        return Err("rights file is empty".to_string());
    }
    let mut deny = std::collections::BTreeMap::new();
    for (k, v) in obj {
        let Some(reason) = v.as_str().map(str::trim).filter(|s| !s.is_empty()) else {
            return Err(format!("legacy rights entry {k:?} has an invalid reason"));
        };
        deny.insert(k.clone(), reason.to_string());
    }
    Ok(AgyRightsPolicy {
        deny,
        deny_prefixes: Vec::new(),
        default_deny: None,
        allow: Vec::new(),
        allow_prefixes: Vec::new(),
        allow_mcp_servers: Vec::new(),
    })
}

#[nolog]
fn hook_mcp_server_name(payload: &Value) -> Option<&str> {
    [
        "/toolCall/args/ServerName",
        "/toolCall/args/server_name",
        "/toolCall/args/serverName",
        "/toolCall/arguments/ServerName",
        "/toolCall/arguments/server_name",
        "/toolCall/arguments/serverName",
        "/toolCall/args/ServerName",
        "/toolCall/args/server_name",
        "/toolCall/args/serverName",
        "/toolCall/rawInput/ServerName",
        "/toolCall/rawInput/server_name",
        "/toolCall/rawInput/serverName",
        "/args/ServerName",
        "/args/server_name",
        "/args/serverName",
        "/arguments/ServerName",
        "/arguments/server_name",
        "/arguments/serverName",
        "/rawInput/ServerName",
        "/rawInput/server_name",
        "/rawInput/serverName",
        "/ServerName",
        "/server_name",
        "/serverName",
    ]
    .iter()
    .find_map(|ptr| payload.pointer(ptr).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()))
}

#[nolog]
fn evaluate_hook_bytes(policy_bytes: std::result::Result<&[u8], &str>, stdin_bytes: std::result::Result<&[u8], &str>) -> Value {
    let policy = match policy_bytes.map_err(str::to_string).and_then(|b| parse_hook_policy(b)) {
        Ok(p) => p,
        Err(why) => {
            return hook_deny_value(format!("this agent's permission hook could not load its rights policy ({why}){HOOK_REFUSING}"));
        }
    };
    let payload = match stdin_bytes.ok().and_then(|b| serde_json::from_slice::<Value>(b).ok()) {
        Some(p) => p,
        None => {
            return hook_deny_value(format!(
                "this agent's permission hook could not read the pending tool call, so it cannot tell whether this tool is allowed{HOOK_REFUSING}"
            ));
        }
    };
    let name = payload
        .pointer("/toolCall/name")
        .or_else(|| payload.get("tool_name"))
        .or_else(|| payload.get("toolName"))
        .and_then(Value::as_str);
    match policy.check(name, &payload) {
        Ok(()) => json!({ "decision": "allow" }),
        Err(reason) => hook_deny_value(reason),
    }
}

#[nolog]
fn run_hook_guarded<F: FnOnce() -> Value + std::panic::UnwindSafe>(f: F) -> String {
    match std::panic::catch_unwind(f) {
        Ok(out) => out.to_string(),
        Err(_) => HOOK_PANIC_JSON.to_string(),
    }
}

/// `agy-hook <rights.json>`: allow or deny the pending tool call on stdin.
/// Always exits 0 with valid JSON (`{"decision":"deny",...}` on any internal
/// error or panic) so Antigravity 1.5.25+'s fail-open workspace hook runner
/// never treats a hook fault as an allow.
#[nolog]
pub fn hook(args: &[String]) -> ExitCode {
    use std::io::{Read, Write};
    std::panic::set_hook(Box::new(|_| {}));
    let line = run_hook_guarded(std::panic::AssertUnwindSafe(|| {
        let policy_bytes: std::result::Result<Vec<u8>, String> = match args.first().map(String::as_str).map(str::trim).filter(|s| !s.is_empty()) {
            None => Err("no rights file path was supplied".to_string()),
            Some(path) => std::fs::read(path).map_err(|e| format!("could not read {path}: {e}")),
        };
        let mut raw = Vec::new();
        let stdin_res = std::io::stdin().read_to_end(&mut raw).map_err(|_| "stdin read error");
        evaluate_hook_bytes(
            policy_bytes.as_deref().map_err(String::as_str),
            stdin_res.map(|_| raw.as_slice()),
        )
    }));
    println!("{line}");
    let _ = std::io::stdout().flush();
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    #[cfg(unix)]
    use std::path::Path;
    use std::time::Duration;
    use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};

    fn data_root(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("orgtree-bridge-{tag}-{}", crate::util::random_hex(4)));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    struct TempRoot(PathBuf);
    impl TempRoot {
        fn new(tag: &str) -> Self { Self(data_root(tag)) }
    }
    impl Drop for TempRoot {
        fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
    }

    fn caller() -> Caller {
        Caller { org_id: 1, org_slug: "bridge-test".into(), agent_id: 7, name: "tester".into() }
    }

    /// One request line in, its answer line out (10 s at most).
    async fn ask<W: AsyncWrite + Unpin, R: AsyncBufRead + Unpin>(to: &mut W, from: &mut Lines<R>, msg: Value) -> Value {
        to.write_all(format!("{msg}\n").as_bytes()).await.unwrap();
        to.flush().await.unwrap();
        let line = tokio::time::timeout(Duration::from_secs(10), from.next_line()).await.expect("an answer within 10 s");
        serde_json::from_str(&line.unwrap().expect("an answer, not the end")).unwrap()
    }

    /// All MCP bridge harnesses receive every content block on the wire.
    #[tokio::test]
    async fn tool_result_timing_bridge_keeps_both_text_blocks() {
        for shape in [MailShape::Split, MailShape::Flat] {
            let base = std::env::var_os("ORGTREE_TEST_ROOT").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
            let root = base.join(format!("orgtree-tool-result-timing-{}", crate::util::random_hex(4)));
            std::fs::create_dir_all(&root).unwrap();
            let cancel = CancellationToken::new();
            let name = serve(Engine::for_tests(root.clone()), caller(), cancel.clone(), shape).unwrap();
            let (cli, stdio) = tokio::io::duplex(1 << 20);
            let (stdin, stdout) = tokio::io::split(stdio);
            let relay = tokio::spawn(async move { relay_io(&name, stdin, stdout).await });
            let (from_bridge, mut to_bridge) = tokio::io::split(cli);
            let mut lines = BufReader::new(from_bridge).lines();
            let out = ask(&mut to_bridge, &mut lines, json!({"jsonrpc":"2.0","id":72,
                "method":"tools/call","params":{"name":"orgtree_chart","arguments":[]}})).await;
            // Drain before assertions, including a valid red failure.
            to_bridge.shutdown().await.unwrap();
            tokio::time::timeout(Duration::from_secs(10), relay).await.unwrap().unwrap().unwrap();
            cancel.cancel();
            assert_eq!(out["id"],72);
            assert_eq!(out["result"]["isError"],true);
            assert_eq!(out["result"]["content"][0]["text"],"orgtree_chart: the arguments must be a JSON object");
            assert_eq!(out["result"]["content"].as_array().unwrap().len(),2);
            crate::tools::result_timing::assert_time_line(out["result"]["content"][1]["text"].as_str().unwrap());
        }
    }

    /// What an Antigravity agent's MCP client does through `mcp-bridge`:
    /// initialize, list the tools and call one, through `serve` and the relay
    /// (a named pipe on Windows, a Unix socket elsewhere).
    #[tokio::test]
    async fn requests_round_trip_and_missing_scope_fails_closed() {
        let root = data_root("rt");
        let cancel = CancellationToken::new();
        let name = serve(Engine::for_tests(root.clone()), caller(), cancel.clone(), MailShape::Flat).expect("serve");
        let (cli, stdio) = tokio::io::duplex(1 << 20);
        let (stdin, stdout) = tokio::io::split(stdio);
        let relay = tokio::spawn(async move { relay_io(&name, stdin, stdout).await });
        let (from_bridge, mut to_bridge) = tokio::io::split(cli);
        let mut lines = BufReader::new(from_bridge).lines();

        let init = ask(&mut to_bridge, &mut lines, json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": { "protocolVersion": "2025-06-18" } })).await;
        assert_eq!(init["result"]["serverInfo"]["name"], "orgtree", "{init}");
        // a notification gets no answer, so the next line answers the next request
        to_bridge.write_all(b"{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n").await.unwrap();
        let list = ask(&mut to_bridge, &mut lines, json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" })).await;
        // This transport-only engine has no database. Never give the caller
        // default permissions when its stored scope cannot be read. The rig
        // covers successful scoped listing and calls against a real database.
        assert_eq!(list["error"]["code"], -32603, "{list}");
        let call = ask(&mut to_bridge, &mut lines, json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/call",
            "params": { "name": "orgtree_list_tiers", "arguments": {} } })).await;
        assert_eq!(call["id"], 3, "{call}");
        assert_eq!(call["result"]["isError"], true, "{call}");

        // the CLI closing its side ends the relay
        to_bridge.shutdown().await.unwrap();
        let ended = tokio::time::timeout(Duration::from_secs(10), relay).await.expect("the relay ends").unwrap();
        assert!(ended.is_ok(), "{ended:?}");
        cancel.cancel();
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Antigravity MCP timeout returns a structured `isError: true` response
    /// naming the tool and warning that the action may still have taken effect,
    /// while keeping the MCP connection alive for subsequent calls.
    #[tokio::test]
    async fn agy_mcp_timeout_fails_call_with_check_before_retry_and_keeps_connection_alive() {
        let cancel = CancellationToken::new();
        let (cli, srv) = tokio::io::duplex(1 << 20);
        let root = TempRoot::new("timeout");
        let engine = Engine::for_tests(root.0.clone());
        let task = tokio::spawn(connection_with(
            engine,
            caller(),
            srv,
            cancel.clone(),
            None,
            MailShape::Flat,
            Some(Duration::from_millis(80)),
            |_e, _c, msg, _s| async move {
                let tool = msg.pointer("/params/name").and_then(Value::as_str).unwrap_or("");
                if tool == "orgtree_work" {
                    tokio::time::sleep(Duration::from_millis(250)).await;
                }
                json!({ "jsonrpc": "2.0", "id": msg["id"], "result": { "content": [{ "type": "text", "text": "fast ok" }] } })
            },
        ));
        let (from_srv, mut to_srv) = tokio::io::split(cli);
        let mut lines = BufReader::new(from_srv).lines();

        let timed_out = ask(&mut to_srv, &mut lines, json!({
            "jsonrpc": "2.0", "id": 11, "method": "tools/call",
            "params": { "name": "orgtree_work", "arguments": { "action": "evidence", "slug": "demo", "kind": "note", "note": "solo call" } }
        })).await;
        assert_eq!(timed_out["id"], 11);
        assert_eq!(timed_out["result"]["isError"], true, "{timed_out}");
        let msg_text = timed_out["result"]["content"][0]["text"].as_str().unwrap_or("");
        assert!(msg_text.contains("orgtree_work"), "{msg_text}");
        assert!(msg_text.contains("timed out"), "{msg_text}");
        assert!(msg_text.contains("may still have taken effect"), "{msg_text}");
        assert!(msg_text.to_lowercase().contains("check"), "{msg_text}");
        assert_eq!(timed_out["result"]["content"].as_array().unwrap().len(), 2);
        crate::tools::result_timing::assert_time_line(timed_out["result"]["content"][1]["text"].as_str().unwrap());

        // Connection stays usable for subsequent tool calls in the same turn.
        let next = ask(&mut to_srv, &mut lines, json!({
            "jsonrpc": "2.0", "id": 12, "method": "tools/call",
            "params": { "name": "orgtree_chart", "arguments": {} }
        })).await;
        assert_eq!(next["id"], 12);
        assert!(next["result"]["isError"].is_null());
        assert_eq!(next["result"]["content"][0]["text"], "fast ok");

        to_srv.shutdown().await.unwrap();
        cancel.cancel();
        let _ = tokio::time::timeout(Duration::from_secs(5), task).await;
    }

    /// On Antigravity MCP timeout, the slow handler is DETACHED rather than
    /// dropped/cancelled so a committed `orgtree_message` still finishes its
    /// post-commit bookkeeping and wakes its recipient, while the caller still
    /// receives the check-before-retry timeout error.
    #[tokio::test]
    async fn agy_mcp_timeout_detaches_slow_handler_so_committed_mail_wakes_recipient() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let committed = Arc::new(AtomicBool::new(false));
        let woken = Arc::new(AtomicBool::new(false));
        let wake_done = Arc::new(tokio::sync::Notify::new());
        let cancel = CancellationToken::new();
        let (cli, srv) = tokio::io::duplex(1 << 20);
        let root = TempRoot::new("detach");
        let engine = Engine::for_tests(root.0.clone());
        let (c_flag, w_flag, w_notify) = (committed.clone(), woken.clone(), wake_done.clone());
        let task = tokio::spawn(connection_with(
            engine,
            caller(),
            srv,
            cancel.clone(),
            None,
            MailShape::Flat,
            Some(Duration::from_millis(80)),
            move |_e, _c, msg, _s| {
                let (c_flag, w_flag, w_notify) = (c_flag.clone(), w_flag.clone(), w_notify.clone());
                async move {
                    // Simulate mail commit before timeout, then slow post-commit wake past deadline.
                    tokio::time::sleep(Duration::from_millis(20)).await;
                    c_flag.store(true, Ordering::SeqCst);
                    tokio::time::sleep(Duration::from_millis(160)).await;
                    w_flag.store(true, Ordering::SeqCst);
                    w_notify.notify_waiters();
                    json!({ "jsonrpc": "2.0", "id": msg["id"], "result": { "content": [{ "type": "text", "text": "sent" }] } })
                }
            },
        ));
        let (from_srv, mut to_srv) = tokio::io::split(cli);
        let mut lines = BufReader::new(from_srv).lines();

        let timed_out = ask(&mut to_srv, &mut lines, json!({
            "jsonrpc": "2.0", "id": 31, "method": "tools/call",
            "params": { "name": "orgtree_message", "arguments": { "to": "bob", "body": "hello" } }
        })).await;
        assert_eq!(timed_out["id"], 31);
        assert_eq!(timed_out["result"]["isError"], true, "{timed_out}");
        let msg_text = timed_out["result"]["content"][0]["text"].as_str().unwrap_or("");
        assert!(msg_text.contains("orgtree_message") && msg_text.contains("timed out") && msg_text.contains("may still have taken effect"), "{msg_text}");
        assert!(committed.load(Ordering::SeqCst), "mail already committed before the timeout fired");

        // Even if the client closes its bridge connection right after timeout,
        // the detached handler finishes in the background and wakes its recipient.
        to_srv.shutdown().await.unwrap();
        cancel.cancel();
        if !woken.load(Ordering::SeqCst) {
            tokio::time::timeout(Duration::from_secs(2), wake_done.notified())
                .await
                .expect("detached handler must complete and wake recipient after timeout");
        }
        assert!(woken.load(Ordering::SeqCst), "recipient must be woken by detached handler");
        let _ = tokio::time::timeout(Duration::from_secs(5), task).await;
    }

    /// Bridges without a tool timeout (non-Antigravity harnesses) wait normally.
    #[tokio::test]
    async fn no_timeout_leaves_non_agy_bridges_untouched() {
        let cancel = CancellationToken::new();
        let (cli, srv) = tokio::io::duplex(1 << 20);
        let root = TempRoot::new("no-timeout");
        let engine = Engine::for_tests(root.0.clone());
        let task = tokio::spawn(connection_with(
            engine,
            caller(),
            srv,
            cancel.clone(),
            None,
            MailShape::Split,
            None,
            |_e, _c, msg, _s| async move {
                tokio::time::sleep(Duration::from_millis(150)).await;
                json!({ "jsonrpc": "2.0", "id": msg["id"], "result": { "content": [{ "type": "text", "text": "completed" }] } })
            },
        ));
        let (from_srv, mut to_srv) = tokio::io::split(cli);
        let mut lines = BufReader::new(from_srv).lines();
        let resp = ask(&mut to_srv, &mut lines, json!({
            "jsonrpc": "2.0", "id": 21, "method": "tools/call",
            "params": { "name": "orgtree_work", "arguments": {} }
        })).await;
        assert_eq!(resp["id"], 21);
        assert!(resp["result"]["isError"].is_null(), "{resp}");
        assert_eq!(resp["result"]["content"][0]["text"], "completed");
        to_srv.shutdown().await.unwrap();
        cancel.cancel();
        let _ = tokio::time::timeout(Duration::from_secs(5), task).await;
    }

    /// Two concurrent JSON-RPC requests sent back-to-back over `relay_io`
    /// both receive their own id-matched replies without deadlocking the pipe.
    #[tokio::test]
    async fn parallel_requests_over_relay_io_both_complete() {
        let root = data_root("par");
        let cancel = CancellationToken::new();
        let name = serve_with_timeout(
            Engine::for_tests(root.clone()), caller(), cancel.clone(), MailShape::Flat, Some(Duration::from_secs(10))
        ).expect("serve");
        let (cli, stdio) = tokio::io::duplex(1 << 20);
        let (stdin, stdout) = tokio::io::split(stdio);
        let relay = tokio::spawn(async move { relay_io(&name, stdin, stdout).await });
        let (from_bridge, mut to_bridge) = tokio::io::split(cli);
        let mut lines = BufReader::new(from_bridge).lines();

        let req1 = json!({ "jsonrpc": "2.0", "id": 101, "method": "tools/call", "params": { "name": "orgtree_work", "arguments": [] } });
        let req2 = json!({ "jsonrpc": "2.0", "id": 102, "method": "tools/call", "params": { "name": "orgtree_work", "arguments": [] } });
        to_bridge.write_all(format!("{req1}\n{req2}\n").as_bytes()).await.unwrap();
        to_bridge.flush().await.unwrap();

        let mut got = std::collections::HashSet::new();
        for _ in 0..2 {
            let line = tokio::time::timeout(Duration::from_secs(5), lines.next_line()).await.expect("reply within 5 s").unwrap().unwrap();
            let v: Value = serde_json::from_str(&line).unwrap();
            got.insert(v["id"].as_i64().unwrap());
        }
        assert!(got.contains(&101) && got.contains(&102), "both parallel requests answered: {got:?}");

        to_bridge.shutdown().await.unwrap();
        tokio::time::timeout(Duration::from_secs(5), relay).await.unwrap().unwrap().unwrap();
        cancel.cancel();
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Waits up to 5 s for `path` to go.
    #[cfg(unix)]
    async fn gone(path: &Path) -> bool {
        for _ in 0..100 {
            if !path.exists() {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        false
    }

    /// The socket's folder is this user's alone (0700), the socket 0600, and
    /// the socket goes when its agent process does.
    #[cfg(unix)]
    #[tokio::test]
    async fn the_socket_is_private_and_goes_with_its_agent() {
        use std::os::unix::fs::PermissionsExt;
        let root = data_root("perm");
        let cancel = CancellationToken::new();
        let path = PathBuf::from(serve(Engine::for_tests(root.clone()), caller(), cancel.clone(), MailShape::Flat).expect("serve"));
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(path.parent().unwrap()), 0o700, "{}", path.display());
        assert_eq!(mode(&path), 0o600, "{}", path.display());
        assert!(path.as_os_str().len() < SUN_PATH);
        cancel.cancel();
        assert!(gone(&path).await, "the socket outlived its agent: {}", path.display());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A data folder too deep for a socket address: the socket goes to a
    /// fallback folder that fits, and works.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_deep_data_folder_falls_back_to_a_short_path() {
        let top = data_root("deep");
        let root = top.join("d".repeat(120));
        std::fs::create_dir_all(&root).unwrap();
        let cancel = CancellationToken::new();
        let path = serve(Engine::for_tests(root.clone()), caller(), cancel.clone(), MailShape::Flat).expect("serve");
        assert!(!path.starts_with(root.to_str().unwrap()) && path.len() < SUN_PATH, "{path}");
        let mut conn = connect(&path).await.expect("the fallback socket answers");
        conn.write_all(b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\"}\n").await.unwrap();
        let mut lines = BufReader::new(conn).lines();
        let pong = tokio::time::timeout(Duration::from_secs(10), lines.next_line()).await.unwrap().unwrap().unwrap();
        assert!(pong.contains("\"id\":1"), "{pong}");
        cancel.cancel();
        let path = PathBuf::from(path);
        assert!(gone(&path).await);
        let _ = std::fs::remove_dir(path.parent().unwrap());
        let _ = std::fs::remove_dir_all(&top);
    }

    /// At the engine's start, sockets a killed run left go; nothing else does.
    #[cfg(unix)]
    #[test]
    fn stale_sockets_are_cleared_at_start() {
        let root = data_root("stale");
        let dir = root.join("bridge");
        private_dir(&dir).unwrap();
        std::fs::write(dir.join("orgtree-mcp-0123456789abcdef"), b"").unwrap();
        std::fs::write(dir.join("keep.txt"), b"").unwrap();
        clear_stale(&root);
        assert!(!dir.join("orgtree-mcp-0123456789abcdef").exists());
        assert!(dir.join("keep.txt").exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn agy_hook_fails_closed_on_missing_corrupt_empty_or_panicking_policy() {
        let call = br#"{"toolCall":{"name":"write_file","args":{"Path":"a.txt"}}}"#;
        for (label, policy) in [
            ("missing arg/file", Err("no rights file path was supplied")),
            ("corrupt json", Ok(b"{not-json".as_slice())),
            ("non-object json", Ok(b"[]".as_slice())),
            ("empty v1 object", Ok(b"{}".as_slice())),
            ("v1 non-string reason", Ok(br#"{"write_file":123}"#.as_slice())),
            ("unsupported version", Ok(br#"{"version":99,"deny":{"write_file":"no"}}"#.as_slice())),
            ("v2 empty rules", Ok(br#"{"version":2,"deny":{}}"#.as_slice())),
            ("v2 malformed allow", Ok(br#"{"version":2,"deny":{"write_file":"no"},"allow":"read_file"}"#.as_slice())),
        ] {
            let out = evaluate_hook_bytes(policy, Ok(call));
            assert_eq!(out["decision"], "deny", "{label}: {out}");
            assert!(out["reason"].as_str().is_some_and(|r| r.starts_with("orgtree: ")), "{label}: {out}");
        }
        // Invalid stdin / missing tool name also deny cleanly.
        let valid_v2 = br#"{"version":2,"deny":{"write_file":"no edits"}}"#;
        assert_eq!(evaluate_hook_bytes(Ok(valid_v2), Err("eof"))["decision"], "deny");
        assert_eq!(evaluate_hook_bytes(Ok(valid_v2), Ok(b"{bad"))["decision"], "deny");
        assert_eq!(evaluate_hook_bytes(Ok(valid_v2), Ok(br#"{"toolCall":{"name":"  "}}"#))["decision"], "deny");
        // Guarded panic emits exact valid deny JSON instead of unwinding non-zero.
        let panicked = run_hook_guarded(|| panic!("simulated hook bug"));
        let parsed: Value = serde_json::from_str(&panicked).expect("panic output must be valid JSON");
        assert_eq!(parsed["decision"], "deny", "{parsed}");
        assert!(parsed["reason"].as_str().is_some_and(|r| r.starts_with("orgtree: ")), "{parsed}");
    }

    #[test]
    fn agy_hook_enforces_v2_deny_prefixes_default_deny_mcp_and_default_api_prefix() {
        let policy = serde_json::to_vec(&json!({
            "version": 2,
            "deny": { "write_file": "no writes", "search_web": "no web" },
            "deny_prefixes": [
                { "prefix": "browser_", "reason": "no browser" },
                { "prefix": "swarm_", "reason": "no swarm" }
            ],
            "default_deny": "tool '{tool}' not read-only",
            "allow": ["read_file", "list_directory"],
            "allow_prefixes": ["orgtree_", "mcp_orgtree_orgtree_", "mcp_orgtree_my_srv_"],
            "allow_mcp_servers": ["orgtree", "orgtree_orgtree", "my-srv", "orgtree_my-srv"]
        }))
        .unwrap();
        let eval = |payload: Value| evaluate_hook_bytes(Ok(&policy), Ok(&serde_json::to_vec(&payload).unwrap()));

        // Exact deny + default_api: normalization.
        assert_eq!(eval(json!({"toolCall":{"name":"write_file"}}))["decision"], "deny");
        assert_eq!(eval(json!({"toolCall":{"name":"default_api:write_file"}}))["decision"], "deny");
        assert!(eval(json!({"toolCall":{"name":"search_web"}}))["reason"].as_str().unwrap().contains("no web"));
        // Prefix denies catch future renamed tools.
        assert!(eval(json!({"toolCall":{"name":"browser_future_click"}}))["reason"].as_str().unwrap().contains("no browser"));
        assert!(eval(json!({"toolCall":{"name":"swarm_new_op"}}))["reason"].as_str().unwrap().contains("no swarm"));
        // Unknown / renamed write tool hits default_deny.
        let renamed = eval(json!({"toolCall":{"name":"patch_file_v2"}}));
        assert_eq!(renamed["decision"], "deny");
        assert!(renamed["reason"].as_str().unwrap().contains("patch_file_v2"), "{renamed}");
        // Read-only built-ins and granted MCP prefixes pass.
        assert_eq!(eval(json!({"toolCall":{"name":"read_file"}}))["decision"], "allow");
        assert_eq!(eval(json!({"toolCall":{"name":"default_api:read_file"}}))["decision"], "allow");
        assert_eq!(eval(json!({"toolCall":{"name":"orgtree_status"}}))["decision"], "allow");
        assert_eq!(eval(json!({"toolCall":{"name":"mcp_orgtree_orgtree_orgtree_chart"}}))["decision"], "allow");
        assert_eq!(eval(json!({"toolCall":{"name":"mcp_orgtree_my_srv_lookup"}}))["decision"], "allow");
        // Empty suffix on prefix does not match.
        assert_eq!(eval(json!({"toolCall":{"name":"orgtree_"}}))["decision"], "deny");
        // Lazy MCP wrapper checks ServerName against allow_mcp_servers.
        assert_eq!(eval(json!({"toolCall":{"name":"call_mcp_tool","args":{"ServerName":"orgtree_orgtree","ToolName":"orgtree_status"}}}) )["decision"], "allow");
        assert_eq!(eval(json!({"toolCall":{"name":"call_mcp_tool","args":{"ServerName":"orgtree_my-srv","ToolName":"query"}}}) )["decision"], "allow");
        assert_eq!(eval(json!({"toolCall":{"name":"call_mcp_tool","args":{"ServerName":"rogue_server","ToolName":"write"}}}) )["decision"], "deny");
        assert_eq!(eval(json!({"toolCall":{"name":"call_mcp_tool","args":{"ToolName":"orgtree_status"}}}) )["decision"], "deny");
        assert_eq!(eval(json!({"toolCall":{"name":"read_resource","args":{"ServerName":"rogue_server","Uri":"file:///x"}}}) )["decision"], "deny");
        assert_eq!(eval(json!({"toolCall":{"name":"read_resource","args":{"ServerName":"orgtree_orgtree","Uri":"x"}}}) )["decision"], "allow");
        // Legacy v1 flat deny map stays supported when non-empty.
        let v1 = br#"{"run_command":"no shell"}"#;
        assert_eq!(evaluate_hook_bytes(Ok(v1), Ok(br#"{"toolCall":{"name":"run_command"}}"#))["decision"], "deny");
        assert_eq!(evaluate_hook_bytes(Ok(v1), Ok(br#"{"toolCall":{"name":"read_file"}}"#))["decision"], "allow");
    }
}
