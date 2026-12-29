//! Agent Client Protocol v1 over newline-delimited JSON-RPC. Harness-specific
//! configuration belongs in its launcher, not in this transport. The connection
//! task owns the pending calls; all queues, frames and waits are bounded.
//!
//! A loaded or resumed session may replay its transcript before answering
//! session/load or session/resume. Suppress that replay here, before it can
//! become new actor transcript rows. Whether mid-turn steering is sent as a
//! concurrent prompt is an adapter decision: the transport supports bounded
//! concurrent pending requests. Client requests fail closed unless the supplied
//! approval policy handles them explicitly. This is an approval boundary, not
//! an operating-system sandbox.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use anyhow::{anyhow, Context, Result};
use serde_json::{json, Value};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::process::Command;
use tokio::sync::{mpsc, oneshot};
use tokio_util::sync::CancellationToken;

const MAX_FRAME: usize = 8 * 1024 * 1024;
/// What is sent may hold a delivery's pictures and recordings in base64 (Antigravity 1.6.1 reads 22 MB in one line).
const MAX_SENT_FRAME: usize = 24 * 1024 * 1024;
const MAX_PENDING: usize = 32;
const QUEUE: usize = 512;
const MAX_STDERR_BUF: usize = 64 * 1024;
const PARTIAL_OVERLAP: usize = 128;
const ERROR_DETAIL_MAX_BYTES: usize = 600;

/// A policy returns an ACP result, not a JSON-RPC envelope. It must reject
/// unknown methods, sessions, tools and missing permission information.
pub type Approval = Arc<dyn Fn(&str, &Value) -> Result<Value> + Send + Sync>;

/// Inspects child stderr bytes: complete lines (`complete = true`, without
/// CR/LF) and bounded partial chunks (`complete = false`) so unterminated
/// interactive sign-in prompts are caught immediately. Return `Some(reason)` to
/// abort the ACP connection with that terminal reason.
pub type StderrObserver = Arc<dyn Fn(&[u8], bool) -> Option<String> + Send + Sync>;

/// Inspects non-JSON stdout bytes (complete non-JSON lines or bounded partial
/// chunks that cannot start a JSON object). Implementations must never log raw
/// stdout text. Return `Some(reason)` to replace `"ACP malformed JSON"`.
pub type NonJsonInspector = Arc<dyn Fn(&[u8]) -> Option<String> + Send + Sync>;

pub struct Spec {
    pub exe: PathBuf,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    pub env: Vec<(String, String)>,
    pub who: String,
    pub approval: Approval,
    /// the engine and agent when the sign-in helper starts it in the
    /// operator's signed-in session (`session_host::wanted`); None: here
    pub host: Option<(Arc<crate::engine::Engine>, i64, u32)>,
    /// Include a bounded 600-byte gist of JSON-RPC error detail for first-party
    /// CLIs whose recovery classifies on error text. Keep false for OpenCode
    /// and third-party providers whose errors can contain credentials.
    pub error_detail: bool,
    /// Agent/harness label passed to `crate::rig::stream_probe`.
    pub probe_label: &'static str,
    /// Optional stderr observer (e.g. sign-in prompt guard + bounded gist).
    pub on_stderr: Option<StderrObserver>,
    /// Optional non-JSON stdout inspector (e.g. map sign-in prompt to refusal).
    pub on_non_json: Option<NonJsonInspector>,
}

#[derive(Clone)]
struct PumpOpts {
    error_detail: bool,
    probe_label: &'static str,
    on_non_json: Option<NonJsonInspector>,
    consumer_timeout: Duration,
}

#[nolog]
impl PumpOpts {
    fn standard() -> Self {
        Self {
            error_detail: false,
            probe_label: "opencode",
            on_non_json: None,
            consumer_timeout: Duration::from_secs(5),
        }
    }
}

/// Neither raw frames nor stderr are logged: provider errors and tool arguments
/// may contain credentials. Actor consumers apply their normal transcript policy.
pub enum Event {
    Notification(Value),
    Ended(String),
}

enum Control {
    Call { id: String, method: String, params: Value, reply: oneshot::Sender<Result<Value>> },
    Notify { method: String, params: Value },
    Forget(String),
}

struct Pending {
    method: String,
    session: Option<String>,
    reply: oneshot::Sender<Result<Value>>,
}

#[derive(Clone)]
pub struct Client {
    tx: mpsc::Sender<Control>,
    next: Arc<AtomicU64>,
}

#[nolog] // request payloads, including MCP credentials, are never diagnostic data
impl Client {
    pub async fn request(&self, method: &str, params: Value, wait: Duration) -> Result<Value> {
        let id = format!("orgtree-{}", self.next.fetch_add(1, Ordering::Relaxed));
        let (reply, rx) = oneshot::channel();
        self.tx.try_send(Control::Call { id: id.clone(), method: method.into(), params, reply })
            .map_err(|_| anyhow!("ACP connection is closed or its request queue is full"))?;
        match tokio::time::timeout(wait, rx).await {
            Ok(Ok(result)) => result,
            Ok(Err(_)) => Err(anyhow!("ACP connection closed before answering {method}")),
            Err(_) => {
                // Expired requests cannot consume unbounded pending slots.
                let _ = self.tx.try_send(Control::Forget(id));
                Err(TimedOut { method: method.into(), seconds: wait.as_secs() }.into())
            }
        }
    }

    pub fn notify(&self, method: &str, params: Value) -> Result<()> {
        self.tx.try_send(Control::Notify { method: method.into(), params })
            .map_err(|_| anyhow!("ACP connection is closed or its request queue is full"))
    }
}

pub struct Process {
    pub pid: u32,
    pub process: uuid::Uuid,
    pub client: Client,
    child: Option<super::session_host::Launched>,
    job: Option<crate::winproc::ChildJob>,
    stop: CancellationToken,
    io: Option<tokio::task::JoinHandle<()>>,
    stderr: Option<tokio::task::JoinHandle<()>>,
    who: String,
}

#[nolog]
impl Process {
    pub async fn spawn(spec: Spec) -> Result<(Self, mpsc::Receiver<Event>)> {
        let build = |_| {
            let mut command = Command::new(&spec.exe);
            command.args(&spec.args).current_dir(&spec.cwd).env_clear()
                .envs(spec.env.iter().map(|(k, v)| (k, v)))
                .stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped()).kill_on_drop(true);
            crate::winproc::no_window(&mut command);
            crate::winproc::own_group(&mut command);
            Ok(command)
        };
        let started = match &spec.host {
            Some((engine, agent, session)) => super::session_host::spawn(engine, Some(*session), true, *agent, "ACP harness", build).await.map(|(s, _)| s),
            None => build(false).and_then(super::session_host::spawn_local),
        };
        let super::session_host::Started { io, launched, job, pid } = started.context("could not start ACP harness")?;
        let process = uuid::Uuid::new_v4();
        let super::session_host::Io { stdin, stdout, stderr } = io;
        let child = launched;
        let stop = CancellationToken::new();
        let (abort_tx, abort_rx) = oneshot::channel::<String>();
        let opts = PumpOpts {
            error_detail: spec.error_detail,
            probe_label: if spec.probe_label.is_empty() { "opencode" } else { spec.probe_label },
            on_non_json: spec.on_non_json,
            ..PumpOpts::standard()
        };
        let (client, events, io) = connection_with(stdout, stdin, spec.approval, stop.clone(), opts, abort_rx);
        let stderr_stop = stop.clone();
        let stderr_obs = spec.on_stderr;
        let stderr = tokio::spawn(async move {
            drain_stderr(stderr, stderr_obs, stderr_stop, abort_tx).await;
        });
        Ok((Self { pid, process, client, child: Some(child), job, stop,
            io: Some(io), stderr: Some(stderr), who: spec.who }, events))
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

    pub async fn exit_status(&mut self, reason: &str) -> String {
        super::session_host::exit_status(&mut self.child, self.pid, self.process, reason).await
    }

    pub async fn close(&mut self) {
        self.close_with_reason("ACP close requested").await;
    }

    /// Graceful-first close with a caller-supplied durable stop reason.
    pub async fn close_with_reason(&mut self, reason: &str) {
        // Cancelling the connection drops stdin BEFORE the graceful child wait.
        self.stop.cancel();
        if let Some(io) = self.io.take() { let _ = io.await; }
        if let Some(mut child) = self.child.take() {
            child.stop_gracefully(self.job.as_ref(), &self.who, reason, Duration::from_secs(5)).await;
        }
        if let Some(stderr) = self.stderr.take() { let _ = stderr.await; }
    }
}

impl Drop for Process {
    fn drop(&mut self) { self.stop.cancel(); }
}

#[nolog]
async fn drain_stderr<R: AsyncRead + Unpin>(
    mut stream: R,
    observer: Option<StderrObserver>,
    stop: CancellationToken,
    abort: oneshot::Sender<String>,
) {
    let mut chunk = [0u8; 4096];
    let Some(obs) = observer else {
        // Drain without retaining or logging arbitrary stderr.
        loop {
            tokio::select! {
                biased;
                _ = stop.cancelled() => break,
                read = stream.read(&mut chunk) => match read {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {}
                },
            }
        }
        return;
    };
    let mut pending = Vec::new();
    loop {
        tokio::select! {
            biased;
            _ = stop.cancelled() => break,
            read = stream.read(&mut chunk) => match read {
                Ok(0) | Err(_) => {
                    if !pending.is_empty() {
                        let line = pending.strip_suffix(b"\r").unwrap_or(&pending);
                        if let Some(reason) = obs(line, true) {
                            let _ = abort.send(reason);
                        }
                    }
                    break;
                }
                Ok(n) => {
                    let prev_len = pending.len();
                    pending.extend_from_slice(&chunk[..n]);
                    let mut search_from = prev_len;
                    while let Some(rel) = pending[search_from..].iter().position(|&b| b == b'\n') {
                        let end = search_from + rel;
                        let line = pending[..end].strip_suffix(b"\r").unwrap_or(&pending[..end]);
                        if let Some(reason) = obs(line, true) {
                            let _ = abort.send(reason);
                            return;
                        }
                        pending.drain(..=end);
                        search_from = 0;
                    }
                    if !pending.is_empty() {
                        let win_start = if search_from == 0 { 0 } else { prev_len.saturating_sub(PARTIAL_OVERLAP) };
                        if let Some(reason) = obs(&pending[win_start..], false) {
                            let _ = abort.send(reason);
                            return;
                        }
                        if pending.len() > MAX_STDERR_BUF {
                            let drop_prefix = pending.len() - PARTIAL_OVERLAP;
                            pending.drain(..drop_prefix);
                        }
                    }
                }
            },
        }
    }
}

#[nolog]
fn connection_with<R, W>(
    read: R,
    write: W,
    approval: Approval,
    stop: CancellationToken,
    opts: PumpOpts,
    abort_rx: oneshot::Receiver<String>,
) -> (Client, mpsc::Receiver<Event>, tokio::task::JoinHandle<()>)
where R: AsyncRead + Unpin + Send + 'static, W: AsyncWrite + Unpin + Send + 'static {
    let (tx, rx) = mpsc::channel(QUEUE);
    let (events, receiver) = mpsc::channel(QUEUE);
    let io = tokio::spawn(async move {
        let reason = pump(read, write, rx, &events, approval, stop, opts, abort_rx).await;
        if reason == "ACP event consumer stalled" {
            let _ = events.try_send(Event::Ended(reason));
        } else {
            let _ = tokio::time::timeout(Duration::from_millis(250), events.send(Event::Ended(reason))).await;
        }
    });
    (Client { tx, next: Arc::new(AtomicU64::new(1)) }, receiver, io)
}

enum FrameOutcome {
    Line(Vec<u8>),
    Eof,
    Oversize,
    IoError,
    Custom(String),
}

struct FrameReader<R> {
    read: R,
    buf: Vec<u8>,
    scanned: usize,
    eof: bool,
}

#[nolog]
impl<R: AsyncRead + Unpin> FrameReader<R> {
    fn new(read: R) -> Self {
        Self { read, buf: Vec::new(), scanned: 0, eof: false }
    }

    /// Cancel-safe bounded newline reader. When `inspector` is present, non-JSON
    /// partial chunks without a trailing newline are inspected immediately so an
    /// interactive sign-in prompt on stdout never blocks until request timeout.
    async fn next_line(&mut self, inspector: Option<&NonJsonInspector>) -> FrameOutcome {
        let mut chunk = [0u8; 8192];
        loop {
            if let Some(rel) = self.buf[self.scanned..].iter().position(|&b| b == b'\n') {
                let end = self.scanned + rel;
                if end > MAX_FRAME {
                    return FrameOutcome::Oversize;
                }
                let mut line: Vec<u8> = self.buf.drain(..=end).collect();
                line.pop(); // '\n'
                if line.last() == Some(&b'\r') { line.pop(); }
                self.scanned = 0;
                return FrameOutcome::Line(line);
            }
            if self.eof {
                if self.buf.is_empty() {
                    return FrameOutcome::Eof;
                }
                let mut line = std::mem::take(&mut self.buf);
                if line.last() == Some(&b'\r') { line.pop(); }
                self.scanned = 0;
                return FrameOutcome::Line(line);
            }
            let n = match self.read.read(&mut chunk).await {
                Ok(0) => { self.eof = true; continue; }
                Ok(n) => n,
                Err(_) => return FrameOutcome::IoError,
            };
            let prev_len = self.buf.len();
            self.buf.extend_from_slice(&chunk[..n]);
            if let Some(rel) = self.buf[prev_len..].iter().position(|&b| b == b'\n') {
                let end = prev_len + rel;
                if end > MAX_FRAME {
                    return FrameOutcome::Oversize;
                }
                let mut line: Vec<u8> = self.buf.drain(..=end).collect();
                line.pop();
                if line.last() == Some(&b'\r') { line.pop(); }
                self.scanned = 0;
                return FrameOutcome::Line(line);
            }
            self.scanned = self.buf.len();
            if self.buf.len() > MAX_FRAME {
                return FrameOutcome::Oversize;
            }
            if let Some(inspect) = inspector {
                let first_non_ws = self.buf.iter().copied().find(|b| !b.is_ascii_whitespace());
                if matches!(first_non_ws, Some(b) if b != b'{') {
                    let win_start = prev_len.saturating_sub(PARTIAL_OVERLAP);
                    if let Some(reason) = inspect(&self.buf[win_start..]) {
                        return FrameOutcome::Custom(reason);
                    }
                }
            }
        }
    }
}

#[nolog]
fn bounded_detail(text: &str, max_bytes: usize) -> String {
    let flat = crate::util::gist(text, max_bytes);
    if flat.len() <= max_bytes {
        return flat;
    }
    let mut end = max_bytes.saturating_sub(3);
    while end > 0 && !flat.is_char_boundary(end) {
        end -= 1;
    }
    let mut out = flat[..end].to_string();
    out.push('…');
    out
}

/// A request got no answer in time, as a type of its own: that says nothing about whether the program works.
#[derive(Debug)]
pub struct TimedOut { method: String, seconds: u64 }

#[nolog]
impl TimedOut {
    /// Whether `e` is the timeout of `method`.
    pub fn on(e: &anyhow::Error, method: &str) -> bool { e.downcast_ref::<Self>().is_some_and(|t| t.method == method) }
}
#[nolog]
impl std::fmt::Display for TimedOut {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "ACP {} did not answer within {} seconds", self.method, self.seconds)
    }
}
impl std::error::Error for TimedOut {}

/// The provider refused a request and named its thinking level: the numeric text as for any other error, and a type of
/// its own so that a caller can say so in Orgtree's words. The provider's text stays out, it can contain keys.
#[derive(Debug)]
pub struct ThinkingRefused(String);

#[nolog]
impl std::fmt::Display for ThinkingRefused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str(&self.0) }
}
impl std::error::Error for ThinkingRefused {}

/// OpenCode names a request the provider answered 4xx `provider.invalid-request` (measured, 2.0.28 and 2.6.6).
#[nolog]
fn thinking_refused(err: &Value) -> bool {
    let said = err["message"].as_str().unwrap_or("").to_lowercase();
    err["data"]["errorName"] == "provider.invalid-request" && ["reasoning", "thinking", "effort"].iter().any(|w| said.contains(w))
}

#[nolog]
fn format_rpc_error(method: &str, err: &Value, include_detail: bool) -> anyhow::Error {
    let code = err["code"].as_i64().unwrap_or(-32603);
    if !include_detail {
        // Keep classification numeric; provider text can contain keys.
        let text = format!("ACP {method} failed (JSON-RPC code {code})");
        return if thinking_refused(err) { ThinkingRefused(text).into() } else { anyhow!(text) };
    }
    let msg = err["message"].as_str().map(str::trim).filter(|s| !s.is_empty());
    let extra = err.get("data").and_then(|d| {
        d.as_str()
            .or_else(|| d["details"].as_str())
            .or_else(|| d["message"].as_str())
            .or_else(|| d["reason"].as_str())
    }).map(str::trim).filter(|s| !s.is_empty());
    let combined = match (msg, extra) {
        (Some(m), Some(e)) if !m.contains(e) => Some(format!("{m}: {e}")),
        (Some(m), _) => Some(m.to_string()),
        (None, Some(e)) => Some(e.to_string()),
        (None, None) => None,
    };
    match combined.map(|s| bounded_detail(&s, ERROR_DETAIL_MAX_BYTES)).filter(|s| !s.is_empty()) {
        Some(detail) => anyhow!("ACP {method} failed (JSON-RPC code {code}): {detail}"),
        None => anyhow!("ACP {method} failed (JSON-RPC code {code})"),
    }
}

#[nolog]
async fn frame<W: AsyncWrite + Unpin>(write: &mut W, value: Value) -> Result<()> {
    let mut bytes = serde_json::to_vec(&value)?;
    if bytes.len() > MAX_SENT_FRAME { return Err(anyhow!("ACP outgoing frame too large")); }
    bytes.push(b'\n');
    tokio::time::timeout(Duration::from_secs(5), async {
        write.write_all(&bytes).await?;
        write.flush().await
    }).await.context("ACP input stalled")??;
    Ok(())
}

#[nolog]
async fn pump<R: AsyncRead + Unpin, W: AsyncWrite + Unpin>(
    read: R, mut write: W, mut commands: mpsc::Receiver<Control>, events: &mpsc::Sender<Event>,
    approval: Approval, stop: CancellationToken, opts: PumpOpts, mut abort_rx: oneshot::Receiver<String>,
) -> String {
    let mut lines = FrameReader::new(read);
    let mut pending: HashMap<String, Pending> = HashMap::new();
    let mut replay = false;
    let mut session: Option<String> = None;
    let mut abort_armed = true;
    let reason: String = loop {
        if pending.values().any(|p| p.method.starts_with("session/") && p.reply.is_closed()) {
            break "ACP session request abandoned".into();
        }
        pending.retain(|_, p| !p.reply.is_closed());
        tokio::select! {
            biased;
            _ = stop.cancelled() => break "ACP stopped".into(),
            abort = &mut abort_rx, if abort_armed => match abort {
                Ok(reason) => break reason,
                Err(_) => { abort_armed = false; }
            },
            command = commands.recv() => match command {
                None => break "ACP client closed".into(),
                Some(Control::Forget(id)) => {
                    if pending.remove(&id).is_some_and(|p| p.method.starts_with("session/")) {
                        // A timed-out prompt or load can still emit later; never
                        // reuse that ambiguous connection for a fresh turn.
                        break "ACP session request timed out".into();
                    }
                },
                Some(Control::Notify { method, params }) => {
                    if frame(&mut write, json!({"jsonrpc":"2.0","method":method,"params":params})).await.is_err() {
                        break "ACP write failed".into();
                    }
                },
                Some(Control::Call { id, method, params, reply }) => {
                    if reply.is_closed() { continue; }
                    let is_restore = matches!(method.as_str(), "session/load" | "session/resume");
                    if pending.len() >= MAX_PENDING || replay || (is_restore && !pending.is_empty()) {
                        let _ = reply.send(Err(anyhow!("ACP pending request limit or conflicting load")));
                        continue;
                    }
                    if is_restore { replay = true; }
                    let requested_session = params["sessionId"].as_str().map(str::to_owned);
                    let value = json!({"jsonrpc":"2.0","id":id,"method":method,"params":params});
                    pending.insert(id, Pending { method, session: requested_session, reply });
                    if frame(&mut write, value).await.is_err() { break "ACP write failed".into(); }
                },
            },
            outcome = lines.next_line(opts.on_non_json.as_ref()) => {
                let raw_line = match outcome {
                    FrameOutcome::Line(b) => b,
                    FrameOutcome::Eof => break "ACP stdout closed".into(),
                    FrameOutcome::Oversize | FrameOutcome::IoError => break "ACP invalid or oversized frame".into(),
                    FrameOutcome::Custom(reason) => break reason,
                };
                let line = match std::str::from_utf8(&raw_line) {
                    Ok(s) => s,
                    Err(_) => {
                        if let Some(reason) = opts.on_non_json.as_ref().and_then(|f| f(&raw_line)) {
                            break reason;
                        }
                        break "ACP invalid or oversized frame".into();
                    }
                };
                let value: Value = match serde_json::from_str(line) {
                    Ok(v) => v,
                    Err(_) => {
                        if let Some(reason) = opts.on_non_json.as_ref().and_then(|f| f(&raw_line)) {
                            break reason;
                        }
                        break "ACP malformed JSON".into();
                    }
                };
                if value["jsonrpc"] != "2.0" || !value.is_object() { break "ACP invalid JSON-RPC frame".into(); }
                crate::rig::stream_probe("stdout", opts.probe_label, &value);
                if let Some(method) = value["method"].as_str() {
                    if let Some(id) = value.get("id") {
                        if !(id.is_string() || id.is_number()) { break "ACP invalid request id".into(); }
                        let result = if replay || session.as_deref().is_none()
                            || value["params"]["sessionId"].as_str() != session.as_deref() {
                            Err(anyhow!("permissions unavailable for this session")) }
                            else { approval(method, &value["params"]) };
                        let response = match result {
                            Ok(result) => json!({"jsonrpc":"2.0","id":id,"result":result}),
                            // Deliberately omit raw error details from the wire/log.
                            Err(_) => json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":"Orgtree declines this client request"}}),
                        };
                        if frame(&mut write, response).await.is_err() { break "ACP response failed".into(); }
                    } else if !replay && method == "session/update" && session.is_some()
                        && value["params"]["sessionId"].as_str() == session.as_deref()
                    {
                        match events.try_send(Event::Notification(value)) {
                            Ok(()) => {}
                            Err(mpsc::error::TrySendError::Closed(_)) => break "ACP event consumer stalled".into(),
                            Err(mpsc::error::TrySendError::Full(ev)) => {
                                let deadline = tokio::time::Instant::now() + opts.consumer_timeout;
                                let mut failed: Option<String> = None;
                                loop {
                                    tokio::select! {
                                        biased;
                                        _ = stop.cancelled() => { failed = Some("ACP stopped".into()); break; }
                                        abort = &mut abort_rx, if abort_armed => match abort {
                                            Ok(reason) => { failed = Some(reason); break; }
                                            Err(_) => { abort_armed = false; }
                                        },
                                        permit = tokio::time::timeout_at(deadline, events.reserve()) => match permit {
                                            Ok(Ok(permit)) => { permit.send(ev); break; }
                                            _ => { failed = Some("ACP event consumer stalled".into()); break; }
                                        },
                                    }
                                }
                                if let Some(why) = failed {
                                    break why;
                                }
                            }
                        }
                    }
                } else if let Some(id) = value["id"].as_str() {
                    if let Some(call) = pending.remove(id) {
                        if matches!(call.method.as_str(), "session/load" | "session/resume") { replay = false; }
                        if value.get("error").is_none() {
                            match call.method.as_str() {
                                "session/new" => {
                                    session = value["result"]["sessionId"].as_str().filter(|s| !s.is_empty()).map(str::to_owned);
                                }
                                "session/load" | "session/resume" => {
                                    session = value["result"]["sessionId"].as_str().filter(|s| !s.is_empty()).map(str::to_owned)
                                        .or(call.session);
                                }
                                "session/close" => {
                                    session = None;
                                }
                                _ => {}
                            }
                        }
                        let result = if let Some(err) = value.get("error") {
                            Err(format_rpc_error(&call.method, err, opts.error_detail))
                        } else if let Some(result) = value.get("result") { Ok(result.clone()) }
                        else { Err(anyhow!("ACP response has no result")) };
                        let _ = call.reply.send(result);
                    }
                } else { break "ACP unsolicited invalid response".into(); }
            }
        }
    };
    for (_, call) in pending.drain() {
        let _ = call.reply.send(Err(anyhow!("{reason}")));
    }
    reason
}

/// ACP result tokens are per prompt; context usage updates are cumulative.
/// Custom provider zero cost has no pricing provenance and stays unknown.
#[nolog]
pub fn usage(result: &Value) -> Value {
    let u = &result["usage"];
    json!({"input_tokens":u["inputTokens"].as_u64(), "output_tokens":u["outputTokens"].as_u64(),
        "cache_read_input_tokens":u["cachedReadTokens"].as_u64(),
        "cache_creation_input_tokens":u["cachedWriteTokens"].as_u64(), "cost_usd":Value::Null})
}

/// Only the explicit allow_once/reject_once options can be selected.
#[nolog]
pub fn permission_result(params: &Value, allow: bool) -> Value {
    let kind = if allow { "allow_once" } else { "reject_once" };
    match params["options"].as_array().and_then(|options| options.iter()
        .find(|o| o["kind"] == kind).and_then(|o| o["optionId"].as_str())) {
        Some(id) => json!({"outcome":{"outcome":"selected","optionId":id}}),
        None => json!({"outcome":{"outcome":"cancelled"}}),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncBufReadExt, BufReader, DuplexStream, ReadHalf, WriteHalf};

    struct Fake {
        client: Client,
        events: mpsc::Receiver<Event>,
        read: BufReader<ReadHalf<DuplexStream>>,
        write: WriteHalf<DuplexStream>,
        stop: CancellationToken,
        task: tokio::task::JoinHandle<()>,
    }
    impl Fake {
        fn new() -> Self {
            Self::with_opts(PumpOpts::standard())
        }
        fn with_opts(opts: PumpOpts) -> Self {
            let (_abort_tx, abort_rx) = oneshot::channel();
            Self::with_opts_and_abort(opts, abort_rx)
        }
        fn with_opts_and_abort(opts: PumpOpts, abort_rx: oneshot::Receiver<String>) -> Self {
            let (ours, theirs) = tokio::io::duplex(256 * 1024);
            let (read, write) = tokio::io::split(ours);
            let stop = CancellationToken::new();
            let policy: Approval = Arc::new(|method, p| {
                if method != "session/request_permission" { return Err(anyhow!("unsupported")); }
                Ok(permission_result(p, true))
            });
            let (client, events, task) = connection_with(read, write, policy, stop.clone(), opts, abort_rx);
            let (read, write) = tokio::io::split(theirs);
            Self { client, events, read: BufReader::new(read), write, stop, task }
        }
        async fn read(&mut self) -> Value {
            let mut line = String::new();
            tokio::time::timeout(Duration::from_secs(2), self.read.read_line(&mut line)).await.unwrap().unwrap();
            serde_json::from_str(&line).unwrap()
        }
        async fn send(&mut self, v: Value) { frame(&mut self.write, v).await.unwrap(); }
        async fn opened(&mut self) {
            let c = self.client.clone();
            let request = tokio::spawn(async move { c.request("session/new", json!({}), Duration::from_secs(2)).await });
            let call = self.read().await;
            self.send(json!({"jsonrpc":"2.0","id":call["id"],"result":{"sessionId":"s"}})).await;
            request.await.unwrap().unwrap();
        }
        async fn close(self) { self.stop.cancel(); self.task.await.unwrap(); }
    }

    #[tokio::test]
    async fn acp_routes_only_current_session_and_rejects_unknown_methods() {
        let mut f = Fake::new(); f.opened().await;
        f.send(json!({"jsonrpc":"2.0","id":7,"method":"session/request_permission","params":{"sessionId":"wrong","options":[]}})).await;
        assert!(f.read().await.get("error").is_some());
        f.send(json!({"jsonrpc":"2.0","id":8,"method":"fs/write_text_file","params":{"sessionId":"s"}})).await;
        assert!(f.read().await.get("error").is_some());
        f.send(json!({"jsonrpc":"2.0","id":9,"method":"session/request_permission","params":{"sessionId":"s",
            "options":[{"kind":"allow_always","optionId":"always"},{"kind":"allow_once","optionId":"once"}]}})).await;
        assert_eq!(f.read().await["result"]["outcome"]["optionId"], "once");
        f.send(json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"wrong","update":{"text":"old"}}})).await;
        f.send(json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s","update":{"text":"new"}}})).await;
        let Event::Notification(v) = f.events.recv().await.unwrap() else { panic!("expected update") };
        assert_eq!(v["params"]["update"]["text"], "new");
        f.close().await;
    }

    #[tokio::test]
    async fn acp_load_suppresses_replay_but_delivers_next_turn() {
        let mut f = Fake::new(); f.opened().await;
        let c = f.client.clone();
        let request = tokio::spawn(async move { c.request("session/load", json!({"sessionId":"s"}), Duration::from_secs(2)).await });
        let call = f.read().await;
        f.send(json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s","update":{"text":"replay"}}})).await;
        f.send(json!({"jsonrpc":"2.0","id":call["id"],"result":{}})).await;
        request.await.unwrap().unwrap();
        f.send(json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s","update":{"text":"new"}}})).await;
        let Event::Notification(v) = f.events.recv().await.unwrap() else { panic!("expected update") };
        assert_eq!(v["params"]["update"]["text"], "new");
        f.close().await;
    }

    #[tokio::test]
    async fn acp_cancel_does_not_wait_for_prompt_response_and_close_fails_waiter() {
        let mut f = Fake::new(); f.opened().await;
        let c = f.client.clone();
        let request = tokio::spawn(async move { c.request("session/prompt", json!({"sessionId":"s"}), Duration::from_secs(2)).await });
        assert_eq!(f.read().await["method"], "session/prompt");
        f.client.notify("session/cancel", json!({"sessionId":"s"})).unwrap();
        assert_eq!(f.read().await["method"], "session/cancel");
        f.close().await;
        assert!(request.await.unwrap().is_err());
    }

    #[tokio::test]
    async fn acp_abandoned_load_closes_connection_instead_of_accepting_late_replay() {
        let mut f = Fake::new();
        let c = f.client.clone();
        let request = tokio::spawn(async move { c.request("session/load", json!({"sessionId":"s"}), Duration::from_millis(50)).await });
        f.read().await;
        assert!(request.await.unwrap().is_err());
        let ended = tokio::time::timeout(Duration::from_secs(2), f.events.recv()).await.unwrap().unwrap();
        assert!(matches!(ended, Event::Ended(_)));
        f.close().await;
    }

    #[tokio::test]
    async fn acp_malformed_oversize_and_eof_are_bounded_terminal_failures() {
        for bytes in [b"{broken}\n".to_vec(), vec![b'x'; MAX_FRAME + 2], vec![]] {
            let mut f = Fake::new();
            if bytes.is_empty() { f.write.shutdown().await.unwrap(); }
            else { let _ = f.write.write_all(&bytes).await; }
            let ended = tokio::time::timeout(Duration::from_secs(2), f.events.recv()).await.unwrap().unwrap();
            assert!(matches!(ended, Event::Ended(_)));
            f.close().await;
        }
    }

    #[test]
    fn acp_custom_cost_remains_unknown_and_cache_tokens_are_not_input_again() {
        let result = usage(&json!({"usage":{"inputTokens":12,"outputTokens":3,"cachedReadTokens":40,"totalTokens":55,"cost":0}}));
        assert_eq!(result["input_tokens"], 12);
        assert_eq!(result["cache_read_input_tokens"], 40);
        assert!(result["cost_usd"].is_null());
        assert!(usage(&json!({}))["input_tokens"].is_null());
    }

    #[tokio::test]
    async fn acp_resume_binds_session_and_suppresses_replay() {
        let mut f = Fake::new();
        let c = f.client.clone();
        let request = tokio::spawn(async move {
            c.request("session/resume", json!({"sessionId":"resumed-1","cwd":"."}), Duration::from_secs(2)).await
        });
        let call = f.read().await;
        assert_eq!(call["method"], "session/resume");
        // Any update or permission request emitted during resume must be suppressed/declined.
        f.send(json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"resumed-1","update":{"text":"replay-must-drop"}}})).await;
        f.send(json!({"jsonrpc":"2.0","id":77,"method":"session/request_permission","params":{"sessionId":"resumed-1","options":[]}})).await;
        assert!(f.read().await.get("error").is_some(), "permission request during resume must be declined");
        f.send(json!({"jsonrpc":"2.0","id":call["id"],"result":{"sessionId":"resumed-1"}})).await;
        request.await.unwrap().unwrap();
        // After resume succeeds, session must be bound for both permission requests and live updates.
        f.send(json!({"jsonrpc":"2.0","id":78,"method":"session/request_permission","params":{"sessionId":"resumed-1",
            "options":[{"kind":"allow_once","optionId":"allow"}]}})).await;
        assert_eq!(f.read().await["result"]["outcome"]["optionId"], "allow");
        f.send(json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"resumed-1","update":{"text":"live-after-resume"}}})).await;
        let Event::Notification(v) = tokio::time::timeout(Duration::from_secs(2), f.events.recv()).await.unwrap().unwrap()
            else { panic!("expected live update after session/resume") };
        assert_eq!(v["params"]["update"]["text"], "live-after-resume");
        f.close().await;
    }

    #[tokio::test]
    async fn acp_resume_error_leaves_session_unbound_and_allows_fallback() {
        let mut f = Fake::new();
        let c = f.client.clone();
        let req = tokio::spawn(async move {
            c.request("session/resume", json!({"sessionId":"missing-1","cwd":"."}), Duration::from_secs(2)).await
        });
        let call = f.read().await;
        f.send(json!({"jsonrpc":"2.0","id":call["id"],"error":{"code":-32603,"message":"Failed to read session missing-1"}})).await;
        assert!(req.await.unwrap().is_err());
        // Replay flag must be cleared so fallback session/new succeeds on the same connection.
        f.opened().await;
        f.send(json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s","update":{"text":"fallback-live"}}})).await;
        let Event::Notification(v) = tokio::time::timeout(Duration::from_secs(2), f.events.recv()).await.unwrap().unwrap()
            else { panic!("expected update after fallback session/new") };
        assert_eq!(v["params"]["update"]["text"], "fallback-live");
        f.close().await;
    }

    #[tokio::test]
    async fn acp_concurrent_prompts_resolve_in_either_order() {
        let mut f = Fake::new();
        f.opened().await;
        // Order 1 (measured AGY 1.5.30 takeover): older prompt P answered first, steer S answered at turn end.
        let c1 = f.client.clone();
        let p = tokio::spawn(async move { c1.request("session/prompt", json!({"sessionId":"s","prompt":[{"type":"text","text":"P"}]}), Duration::from_secs(2)).await });
        let call_p = f.read().await;
        let c2 = f.client.clone();
        let s = tokio::spawn(async move { c2.request("session/prompt", json!({"sessionId":"s","prompt":[{"type":"text","text":"S"}]}), Duration::from_secs(2)).await });
        let call_s = f.read().await;
        f.send(json!({"jsonrpc":"2.0","id":call_p["id"],"result":{"stopReason":"end_turn"}})).await;
        assert_eq!(p.await.unwrap().unwrap()["stopReason"], "end_turn");
        f.send(json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s","update":{"text":"after-takeover"}}})).await;
        f.send(json!({"jsonrpc":"2.0","id":call_s["id"],"result":{"stopReason":"end_turn","usage":{"inputTokens":5}}})).await;
        assert_eq!(s.await.unwrap().unwrap()["usage"]["inputTokens"], 5);
        let Event::Notification(v) = f.events.recv().await.unwrap() else { panic!("expected update") };
        assert_eq!(v["params"]["update"]["text"], "after-takeover");

        // Order 2 (defensive reverse): newer prompt S2 answered first, older P2 answered at turn end.
        let c3 = f.client.clone();
        let p2 = tokio::spawn(async move { c3.request("session/prompt", json!({"sessionId":"s","prompt":[{"type":"text","text":"P2"}]}), Duration::from_secs(2)).await });
        let call_p2 = f.read().await;
        let c4 = f.client.clone();
        let s2 = tokio::spawn(async move { c4.request("session/prompt", json!({"sessionId":"s","prompt":[{"type":"text","text":"S2"}]}), Duration::from_secs(2)).await });
        let call_s2 = f.read().await;
        f.send(json!({"jsonrpc":"2.0","id":call_s2["id"],"result":{"stopReason":"end_turn","tag":"s2"}})).await;
        assert_eq!(s2.await.unwrap().unwrap()["tag"], "s2");
        f.send(json!({"jsonrpc":"2.0","id":call_p2["id"],"result":{"stopReason":"end_turn","tag":"p2"}})).await;
        assert_eq!(p2.await.unwrap().unwrap()["tag"], "p2");
        f.close().await;
    }

    #[tokio::test]
    async fn acp_burst_of_512_updates_does_not_stall_healthy_consumer() {
        let mut f = Fake::new();
        f.opened().await;
        // Blast 600 back-to-back session/update frames while the consumer is
        // briefly busy (20 ms), exceeding both the old 64-slot queue and a 512-chunk burst.
        let mut writer = f.write;
        let sender = tokio::spawn(async move {
            for i in 0..600usize {
                frame(&mut writer, json!({"jsonrpc":"2.0","method":"session/update",
                    "params":{"sessionId":"s","update":{"sessionUpdate":"agent_message_chunk","seq":i,"content":{"type":"text","text":"x"}}}})).await.unwrap();
            }
            writer
        });
        tokio::time::sleep(Duration::from_millis(20)).await;
        let mut received = 0usize;
        while received < 600 {
            match tokio::time::timeout(Duration::from_secs(2), f.events.recv()).await.unwrap().unwrap() {
                Event::Notification(v) => {
                    assert_eq!(v["params"]["update"]["seq"], received);
                    received += 1;
                }
                Event::Ended(reason) => panic!("healthy consumer must not stall on burst, got Ended({reason}) after {received} events"),
            }
        }
        let _writer = sender.await.unwrap();
        f.stop.cancel();
        f.task.await.unwrap();
    }

    #[tokio::test]
    async fn acp_error_detail_opt_in_and_bounded_while_default_stays_numeric() {
        // Default (OpenCode): provider error text and data never leak into the error string.
        let mut numeric = Fake::new();
        numeric.opened().await;
        let c = numeric.client.clone();
        let req = tokio::spawn(async move {
            c.request("session/prompt", json!({"sessionId":"s"}), Duration::from_secs(2)).await
        });
        let call = numeric.read().await;
        numeric.send(json!({"jsonrpc":"2.0","id":call["id"],"error":{
            "code":-32602,"message":"Bearer sk-secret-must-not-leak","data":{"details":"hidden-token"}
        }})).await;
        let err = req.await.unwrap().unwrap_err().to_string();
        assert_eq!(err, "ACP session/prompt failed (JSON-RPC code -32602)");
        assert!(!err.contains("sk-secret-must-not-leak") && !err.contains("hidden-token"));
        // A refused thinking level is told apart, still without the provider's words.
        for (said, name, refused) in [
            ("reasoning_effort: Input should be 'low' or 'high' sk-secret", "provider.invalid-request", true),
            ("messages: roles must alternate", "provider.invalid-request", false),
            ("reasoning backend crashed", "provider.internal", false),
        ] {
            let c = numeric.client.clone();
            let req = tokio::spawn(async move { c.request("session/prompt", json!({"sessionId":"s"}), Duration::from_secs(2)).await });
            let call = numeric.read().await;
            numeric.send(json!({"jsonrpc":"2.0","id":call["id"],"error":{"code":-32603,"message":said,"data":{"errorName":name}}})).await;
            let err = req.await.unwrap().unwrap_err();
            assert_eq!(err.is::<ThinkingRefused>(), refused, "{said}");
            assert_eq!(err.to_string(), "ACP session/prompt failed (JSON-RPC code -32603)");
        }
        numeric.close().await;

        // Opt-in (first-party CLI): error message + distinct data detail are included and bounded to <= 600 bytes.
        let mut detailed = Fake::with_opts(PumpOpts { error_detail: true, probe_label: "agy", ..PumpOpts::standard() });
        detailed.opened().await;
        let c = detailed.client.clone();
        let req1 = tokio::spawn(async move {
            c.request("session/set_config_option", json!({"sessionId":"s"}), Duration::from_secs(2)).await
        });
        let call1 = detailed.read().await;
        detailed.send(json!({"jsonrpc":"2.0","id":call1["id"],"error":{
            "code":-32602,"message":"Thinking level \"max\" is not offered for model \"Gemini 4 Carbon\""
        }})).await;
        let err1 = req1.await.unwrap().unwrap_err().to_string();
        assert!(err1.contains("-32602") && err1.contains("Thinking level \"max\""), "got: {err1}");

        // Long multi-byte UTF-8 message is cleanly truncated to <= 600 bytes without panicking.
        let long_msg = "é".repeat(500);
        let c2 = detailed.client.clone();
        let req2 = tokio::spawn(async move {
            c2.request("session/prompt", json!({"sessionId":"s"}), Duration::from_secs(2)).await
        });
        let call2 = detailed.read().await;
        detailed.send(json!({"jsonrpc":"2.0","id":call2["id"],"error":{"code":-32603,"message":long_msg}})).await;
        let err2 = req2.await.unwrap().unwrap_err().to_string();
        let detail = err2.split_once(": ").expect("expected error detail suffix").1;
        assert!(detail.len() <= ERROR_DETAIL_MAX_BYTES, "detail len {} exceeded cap", detail.len());
        assert!(detail.ends_with('…'));
        detailed.close().await;
    }

    #[tokio::test]
    async fn acp_stderr_observer_catches_split_unterminated_prompt_and_aborts() {
        // First verify clean stderr EOF drops abort_tx without harming the connection.
        let (abort_tx, abort_rx) = oneshot::channel();
        let (stderr_read, mut stderr_write) = tokio::io::duplex(4096);
        let seen_lines = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let seen_copy = seen_lines.clone();
        let obs: StderrObserver = Arc::new(move |bytes, complete| {
            let s = String::from_utf8_lossy(bytes).to_string();
            if complete { seen_copy.lock().unwrap().push(s.clone()); }
            if s.to_ascii_lowercase().contains("authorization code:") {
                Some("Antigravity sign-in required; background authentication stopped".into())
            } else {
                None
            }
        });
        let mut f = Fake::with_opts_and_abort(PumpOpts { probe_label: "agy", ..PumpOpts::standard() }, abort_rx);
        let stderr_task = tokio::spawn(drain_stderr(stderr_read, Some(obs.clone()), f.stop.clone(), abort_tx));
        f.opened().await;
        stderr_write.write_all(b"harmless diagnostic line\n").await.unwrap();
        stderr_write.shutdown().await.unwrap();
        stderr_task.await.unwrap();
        assert_eq!(seen_lines.lock().unwrap().as_slice(), &["harmless diagnostic line".to_string()]);
        // Connection still alive after clean stderr EOF.
        f.send(json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s","update":{"text":"still-alive"}}})).await;
        let Event::Notification(v) = tokio::time::timeout(Duration::from_secs(2), f.events.recv()).await.unwrap().unwrap()
            else { panic!("connection died on clean stderr EOF") };
        assert_eq!(v["params"]["update"]["text"], "still-alive");
        f.close().await;

        // Now verify split unterminated auth prompt on stderr aborts immediately and fails pending calls.
        let (abort_tx, abort_rx) = oneshot::channel();
        let (stderr_read, mut stderr_write) = tokio::io::duplex(4096);
        let mut f2 = Fake::with_opts_and_abort(PumpOpts { probe_label: "agy", ..PumpOpts::standard() }, abort_rx);
        let stderr_task2 = tokio::spawn(drain_stderr(stderr_read, Some(obs), f2.stop.clone(), abort_tx));
        f2.opened().await;
        let c = f2.client.clone();
        let prompt = tokio::spawn(async move {
            c.request("session/prompt", json!({"sessionId":"s"}), Duration::from_secs(5)).await
        });
        let _ = f2.read().await;
        stderr_write.write_all(b"Enter the author").await.unwrap();
        stderr_write.flush().await.unwrap();
        tokio::time::sleep(Duration::from_millis(15)).await;
        stderr_write.write_all(b"ization code:").await.unwrap();
        stderr_write.flush().await.unwrap();
        let prompt_err = tokio::time::timeout(Duration::from_secs(2), prompt).await.unwrap().unwrap().unwrap_err().to_string();
        assert!(prompt_err.contains("Antigravity sign-in required"), "got: {prompt_err}");
        let Event::Ended(reason) = tokio::time::timeout(Duration::from_secs(2), f2.events.recv()).await.unwrap().unwrap()
            else { panic!("expected Ended on stderr auth abort") };
        assert!(reason.contains("Antigravity sign-in required"), "got: {reason}");
        stderr_task2.await.unwrap();
        f2.close().await;
    }

    #[tokio::test]
    async fn acp_non_json_stdout_inspector_maps_complete_and_unterminated_prompts() {
        let inspector: NonJsonInspector = Arc::new(|bytes| {
            let low = String::from_utf8_lossy(bytes).to_ascii_lowercase();
            if low.contains("authorization code:") || low.contains("please sign in") {
                Some("Antigravity sign-in required; background authentication stopped".into())
            } else {
                None
            }
        });
        // Case 1: complete non-JSON line matching inspector.
        let mut f1 = Fake::with_opts(PumpOpts { on_non_json: Some(inspector.clone()), ..PumpOpts::standard() });
        f1.write.write_all(b"Error: Please sign in to continue.\n").await.unwrap();
        let Event::Ended(r1) = tokio::time::timeout(Duration::from_secs(2), f1.events.recv()).await.unwrap().unwrap()
            else { panic!("expected Ended") };
        assert!(r1.contains("Antigravity sign-in required"), "got: {r1}");
        f1.close().await;

        // Case 2: split unterminated non-JSON prompt with no newline.
        let mut f2 = Fake::with_opts(PumpOpts { on_non_json: Some(inspector.clone()), ..PumpOpts::standard() });
        f2.write.write_all(b"Enter the author").await.unwrap();
        f2.write.flush().await.unwrap();
        tokio::time::sleep(Duration::from_millis(15)).await;
        f2.write.write_all(b"ization code:").await.unwrap();
        f2.write.flush().await.unwrap();
        let Event::Ended(r2) = tokio::time::timeout(Duration::from_secs(2), f2.events.recv()).await.unwrap().unwrap()
            else { panic!("expected Ended") };
        assert!(r2.contains("Antigravity sign-in required"), "got: {r2}");
        f2.close().await;

        // Case 3: unrecognized non-JSON line still reports ACP malformed JSON.
        let mut f3 = Fake::with_opts(PumpOpts { on_non_json: Some(inspector), ..PumpOpts::standard() });
        f3.write.write_all(b"unexpected garbage\n").await.unwrap();
        let Event::Ended(r3) = tokio::time::timeout(Duration::from_secs(2), f3.events.recv()).await.unwrap().unwrap()
            else { panic!("expected Ended") };
        assert_eq!(r3, "ACP malformed JSON");
        f3.close().await;
    }

    #[tokio::test]
    async fn acp_abandoned_steering_prompt_closes_connection() {
        let mut f = Fake::new();
        f.opened().await;
        let c1 = f.client.clone();
        let p = tokio::spawn(async move {
            c1.request("session/prompt", json!({"sessionId":"s","prompt":[{"type":"text","text":"P"}]}), Duration::from_secs(5)).await
        });
        let _ = f.read().await;
        let c2 = f.client.clone();
        let steer = tokio::spawn(async move {
            c2.request("session/prompt", json!({"sessionId":"s","prompt":[{"type":"text","text":"S"}]}), Duration::from_millis(50)).await
        });
        let _ = f.read().await;
        assert!(steer.await.unwrap().is_err());
        let p_err = tokio::time::timeout(Duration::from_secs(2), p).await.unwrap().unwrap().unwrap_err().to_string();
        assert!(p_err.contains("timed out"), "got: {p_err}");
        let Event::Ended(reason) = tokio::time::timeout(Duration::from_secs(2), f.events.recv()).await.unwrap().unwrap()
            else { panic!("expected Ended") };
        assert_eq!(reason, "ACP session request timed out");
        f.close().await;
    }

    #[tokio::test]
    async fn acp_stalled_consumer_times_out_and_ends_connection() {
        let mut f = Fake::with_opts(PumpOpts {
            probe_label: "agy",
            consumer_timeout: Duration::from_millis(60),
            ..PumpOpts::standard()
        });
        f.opened().await;
        // Fill all QUEUE slots plus overflow while never calling f.events.recv().
        let mut writer = f.write;
        let sender = tokio::spawn(async move {
            for i in 0..(QUEUE + 8) {
                if frame(&mut writer, json!({"jsonrpc":"2.0","method":"session/update",
                    "params":{"sessionId":"s","update":{"seq":i}}})).await.is_err() {
                    break;
                }
            }
        });
        tokio::time::timeout(Duration::from_secs(2), f.task).await.unwrap().unwrap();
        let _ = sender.await;
        // Drain queued notifications; the stream ends cleanly once pump exits.
        let mut count = 0usize;
        while let Some(ev) = f.events.recv().await {
            if matches!(ev, Event::Notification(_)) { count += 1; }
        }
        assert_eq!(count, QUEUE);
    }

    #[tokio::test]
    async fn acp_session_close_unbinds_session() {
        let mut f = Fake::new();
        f.opened().await;
        let c = f.client.clone();
        let close_req = tokio::spawn(async move {
            c.request("session/close", json!({"sessionId":"s"}), Duration::from_secs(2)).await
        });
        let call = f.read().await;
        assert_eq!(call["method"], "session/close");
        f.send(json!({"jsonrpc":"2.0","id":call["id"],"result":{}})).await;
        close_req.await.unwrap().unwrap();
        // Permission requests and updates for the closed session are declined/ignored.
        f.send(json!({"jsonrpc":"2.0","id":99,"method":"session/request_permission","params":{"sessionId":"s","options":[]}})).await;
        assert!(f.read().await.get("error").is_some());
        f.send(json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s","update":{"text":"after-close"}}})).await;
        f.stop.cancel();
        f.task.await.unwrap();
        let ended = f.events.recv().await.unwrap();
        assert!(matches!(ended, Event::Ended(_)));
    }
}
