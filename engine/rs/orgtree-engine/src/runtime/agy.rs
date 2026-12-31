//! The Antigravity driver: `agy -p= --input-format stream-json
//! --output-format stream-json`, kept running with its input open so one
//! process serves many turns (`--conversation <id>` resumes after a
//! restart). The agent's tools reach it as a workspace MCP plugin pointing
//! at `orgtree-engine mcp-bridge` over a private named pipe (a Unix socket
//! on macOS and Linux; see bridge.rs); a narrowed
//! seat's scope is enforced by a PreToolUse hook (the CLI runs with
//! `--dangerously-skip-permissions`, because print mode cannot prompt).
//! Mid-turn mail reaches a running turn through the CLI's invocation hooks
//! (`orgtree-engine agy-steer`, as in 3.x); interrupt ends the process tree.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{anyhow, Context, Result};
use serde_json::{json, Map, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::Command;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::engine::Engine;
use crate::runtime::session_host::{self, Launched};
use crate::runtime::{AgentMsg, AgentTx, Caller, Post};
use crate::winproc;

/// Shell, command/task control, daemon scheduling, script execution, and OS
/// actuation tools (audited against Antigravity CLI 1.5.30 + legacy Cortex).
/// `manage_task` pairs with `run_command` (send_input/kill); `schedule` creates
/// persistent daemon crons/timers cancelled via `manage_task`; `run_workflow`
/// runs Python scripts; `desktop` actuates the host GUI.
const TOOLS_BASH: &[&str] = &[
    "run_command", "manage_task", "schedule", "run_workflow", "desktop",
    "send_command_input", "notebook_execution", "execute_notebook", "shell_exec", "command_status", "read_terminal",
];
/// File-editing and persistent disk/state-mutating tools (Antigravity 1.5.30
/// `oneharness` names `write_file`/`edit_file` plus legacy Cortex names).
const TOOLS_EDIT: &[&str] = &[
    "write_file", "edit_file", "generate_image", "memory_write", "memory_delete", "desktop",
    "write_to_file", "replace_file_content", "multi_replace_file_content", "sed_file",
    "notebook_edit", "edit_notebook", "delete_directory", "move", "git_commit", "write_blob", "clipboard",
];
/// Web search, remote marketplace, and browser tools (1.5.30 + legacy Cortex).
const TOOLS_WEB: &[&str] = &[
    "search_web", "webview_browser", "search_marketplace",
    "read_url_content", "open_browser_url", "read_browser_page", "list_browser_pages", "click_browser_pixel",
    "capture_browser_screenshot", "capture_browser_console_logs", "execute_browser_javascript", "browser_input",
    "browser_press_key", "browser_get_dom", "browser_click_element", "browser_select_option", "browser_refresh_page",
    "browser_resize_window", "browser_scroll", "browser_scroll_down", "browser_scroll_up", "browser_mouse_wheel",
    "browser_mouse_down", "browser_mouse_up", "browser_move_mouse", "browser_drag_pixel_to_pixel",
    "browser_list_network_requests", "browser_get_network_request", "browser_subagent",
];
/// Subagent, workflow, and swarm orchestration tools (1.5.30 + legacy).
const TOOLS_SUBAGENT: &[&str] = &[
    "invoke_subagent", "define_subagent", "manage_subagents", "send_message",
    "run_workflow", "swarm", "post_message", "read_board", "swarm_wait", "swarm_manage",
    "browser_subagent",
];
/// Verified read-only and non-mutating built-in tools allowed when edit is off
/// (or on a plan-mode seat). Unknown or renamed tools outside this allowlist
/// (and outside granted MCP servers) are denied by `default_deny` so future CLI
/// renames cannot silently bypass edit-off. `exit_plan_mode` is intentionally
/// omitted.
const TOOLS_READONLY_ALLOW: &[&str] = &[
    "read_file", "list_directory", "search_files", "search_transcript",
    "view_file", "view_file_outline", "view_code_item", "view_content_chunk",
    "grep_search", "list_dir", "find_by_name", "find", "find_all_references",
    "code_search", "read_notebook",
    "memory_read", "memory_search", "retrieve_memory", "computer_sandbox_read",
    "update_steps", "update_focus", "finish", "ask_question", "enter_plan_mode",
    "list_plugin_accounts", "list_permissions", "wait", "wait_5_seconds",
];
/// Read-only web tools permitted on edit-off seats only when `spec.web` is on.
const TOOLS_WEB_READONLY_ALLOW: &[&str] = &[
    "search_web", "read_url_content", "read_browser_page", "list_browser_pages", "search_marketplace",
];
const WRAPPER_FAIL_CLOSED_JSON: &str =
    r#"{"decision":"deny","reason":"orgtree: permission hook failed to run - refusing the call rather than guessing"}"#;
/// how a denial by our hook reads in a tool step's error
pub const HOOK_DENIED: &str = "tool call denied by pre-tool hook: orgtree:";
/// Antigravity-only per-MCP-tool-call timeout in seconds (300 s).
pub const MCP_TOOL_TIMEOUT_S: u64 = 300;
/// Antigravity-only in-flight silence ceiling (300 s) for `read_file`,
/// `write_file`, `edit_file` and `orgtree_*` calls. `run_command` keeps the
/// ordinary turn idle limit so foreground builds are not cut off early.
pub const TOOL_CEILING_S: u64 = 300;
/// Short grace past `MCP_TOOL_TIMEOUT_S` so an engine-side MCP timeout error
/// reaches `agy` before the in-flight tool ceiling stops the CLI process.
pub const MCP_REPLY_GRACE_S: u64 = 5;

/// Bounded per-MCP-tool timeout for Antigravity seats (300 s, or
/// `ORGTREE_RIG_AGY_MCP_TIMEOUT_MS` in rig mode).
#[nolog]
pub fn mcp_tool_timeout() -> Duration {
    if crate::rig::active() {
        if let Some(ms) = std::env::var("ORGTREE_RIG_AGY_MCP_TIMEOUT_MS")
            .ok()
            .and_then(|s| s.trim().parse::<u64>().ok())
            .filter(|&n| n >= 50 && n <= MCP_TOOL_TIMEOUT_S * 1000)
        {
            return Duration::from_millis(ms);
        }
    }
    Duration::from_secs(MCP_TOOL_TIMEOUT_S)
}

/// Fallback display name when an Antigravity tool step omits `tool_name` and
/// no prior name was observed for that call id (never left blank).
pub const UNNAMED_TOOL: &str = "an unnamed tool";

/// Human-readable Antigravity tool name for stall reports and resume prompts.
/// Never returns an empty/blank string.
#[nolog]
pub fn display_tool_name(name: &str) -> std::borrow::Cow<'_, str> {
    let trimmed = name.trim();
    let s = trimmed.strip_prefix("default_api:").unwrap_or(trimmed).trim();
    if s.is_empty() {
        return std::borrow::Cow::Borrowed(UNNAMED_TOOL);
    }
    if let Some(rest) = s.strip_prefix("mcp__orgtree__") {
        let rest = rest.trim();
        if rest.is_empty() {
            return std::borrow::Cow::Borrowed(UNNAMED_TOOL);
        }
        return if rest.starts_with("orgtree_") {
            std::borrow::Cow::Borrowed(rest)
        } else {
            std::borrow::Cow::Owned(format!("orgtree_{rest}"))
        };
    }
    if let Some(rest) = s.strip_prefix("mcp_orgtree_orgtree_") {
        let rest = rest.trim();
        if rest.is_empty() {
            return std::borrow::Cow::Borrowed(UNNAMED_TOOL);
        }
        return std::borrow::Cow::Owned(format!("orgtree_{rest}"));
    }
    std::borrow::Cow::Borrowed(s)
}

/// Resolve the tool name and input for an Antigravity `tool` step update.
/// If a progress update omits `tool_name` (or sends blank/whitespace), preserve
/// `prev_name` for that call id; otherwise fall back to `UNNAMED_TOOL` so the
/// name is never blank. Also preserves an already-unwrapped `call_mcp_tool`
/// target when a partial update omits wrapper parameters.
#[nolog]
pub fn resolve_agy_tool_call(
    raw_name: Option<&str>,
    raw_params: &Value,
    prev_name: Option<&str>,
) -> (String, Value) {
    let explicit = raw_name.map(str::trim).filter(|s| !s.is_empty());
    let prev = prev_name.map(str::trim).filter(|s| !s.is_empty());
    match explicit {
        Some(raw) => {
            let (name, input) = crate::runtime::convo::unwrap_tool_call(raw, raw_params);
            let base = name.strip_prefix("default_api:").unwrap_or(&name);
            let base = base.rsplit("__").next().unwrap_or(base);
            if base.eq_ignore_ascii_case("call_mcp_tool") {
                if let Some(known) = prev.filter(|s| *s != UNNAMED_TOOL) {
                    return (known.to_string(), input);
                }
            }
            let resolved = if name.trim().is_empty() {
                prev.unwrap_or(UNNAMED_TOOL).to_string()
            } else {
                name
            };
            (resolved, input)
        }
        None => (prev.unwrap_or(UNNAMED_TOOL).to_string(), raw_params.clone()),
    }
}

/// In-flight silence ceiling (seconds) for an active Antigravity tool call,
/// or `None` for tools that keep the ordinary `turn_idle_s` limit (e.g. `run_command`).
#[nolog]
pub fn bounded_tool_ceiling_s(name: &str, turn_idle_s: u64) -> Option<u64> {
    let base = name.strip_prefix("default_api:").unwrap_or(name);
    let is_file = matches!(base, "read_file" | "write_file" | "edit_file");
    let is_orgtree = base.starts_with("orgtree_")
        || base.starts_with("mcp__orgtree__")
        || base.rsplit("__").next().is_some_and(|b| b.starts_with("orgtree_"));
    if !is_file && !is_orgtree {
        return None;
    }
    let configured = if crate::rig::active() {
        std::env::var("ORGTREE_RIG_AGY_TOOL_CEILING_S")
            .ok()
            .and_then(|s| s.trim().parse::<u64>().ok())
            .filter(|&n| n >= 1 && n <= TOOL_CEILING_S)
            .unwrap_or(TOOL_CEILING_S)
    } else {
        TOOL_CEILING_S
    };
    let limit = if is_orgtree && configured == TOOL_CEILING_S {
        configured + MCP_REPLY_GRACE_S
    } else {
        configured
    };
    Some(if turn_idle_s > 0 { limit.min(turn_idle_s) } else { limit })
}

/// Antigravity-only Go / Windows CLI transport and stream errors. Kept strictly
/// scoped to the Antigravity lane so Claude and Codex error classification
/// stays byte-identical to 4.6.8.
#[nolog]
pub fn looks_like_agy_connection_failure(blob: &str) -> bool {
    let b = blob.to_lowercase();
    [
        "dial tcp",
        "proxyconnect tcp",
        "no such host",
        "wsasend",
        "wsarecv",
        "connectex:",
        "forcibly closed by the remote host",
        "connection was aborted",
        "the stream was interrupted",
        "tls: failed to verify certificate",
        "x509:",
        "certificate has expired or is not yet valid",
        "certificate signed by unknown authority",
        "i/o timeout",
        "context deadline exceeded",
    ]
    .iter()
    .any(|p| b.contains(p))
}

/// Whether an Antigravity error is a mid-stream / API `INVALID_ARGUMENT (code 400)`
/// rejection (excluding input-length refusals, which stay terminal).
#[nolog]
pub fn is_agy_invalid_argument_400(err: &str) -> bool {
    if crate::runtime::prompt::input_length_refusal(err) {
        return false;
    }
    let b = err.to_lowercase();
    b.contains("invalid_argument") && b.contains("400")
}

/// Whether an Antigravity error is an API `NOT_FOUND (code 404)` rejection:
/// live 2026-12-18 a turn's request named a server-side entity that no longer
/// existed, and the same conversation went on cleanly when asked again.
#[nolog]
pub fn is_agy_not_found_404(err: &str) -> bool {
    let b = err.to_lowercase();
    b.contains("not_found") && b.contains("404")
}

/// The Antigravity API errors that get the one-time automatic resume on the
/// same conversation (`plan_agy_400_resume`): `INVALID_ARGUMENT (400)` and
/// `NOT_FOUND (404)`. Every other status stays terminal.
#[nolog]
pub fn is_agy_resumable_api_error(err: &str) -> bool {
    is_agy_invalid_argument_400(err) || is_agy_not_found_404(err)
}

/// An Antigravity API error that the CLI rendered as the turn's last assistant
/// text instead of failing the request, `⚠ <STATUS> (code <NNN>): <message>`
/// (live 2026-12-18: "⚠ NOT_FOUND (code 404): Requested entity was not
/// found.", followed by a plain `end_turn`). Returns the error without its
/// warning sign; None for any other last line.
#[nolog]
pub fn agy_api_error_in_text(text: &str) -> Option<String> {
    let last = text.lines().rev().map(str::trim).find(|l| !l.is_empty())?;
    let rest = last.strip_prefix('\u{26a0}')?.trim_start_matches('\u{fe0f}').trim_start();
    let (status, after) = rest.split_once(" (code ")?;
    if status.is_empty() || !status.bytes().all(|b| b.is_ascii_uppercase() || b == b'_') {
        return None;
    }
    let (code, after) = after.split_once(')')?;
    if code.len() != 3 || !code.bytes().all(|b| b.is_ascii_digit()) || !after.starts_with(':') {
        return None;
    }
    Some(rest.to_string())
}

/// Whether `body` carries the Antigravity Go CLI's own HTTP/network error shape
/// (`Post "https://...": ...` or `dial tcp ...` / `read tcp ...` / `wsarecv:`)
/// alongside a recognized connection, timeout or certificate error. Bare words
/// like `x509` or `certificate` in prose do not match.
#[nolog]
fn is_agy_cli_connection_error_form(body: &str) -> bool {
    if !(looks_like_agy_connection_failure(body) || crate::runtime::recovery::looks_like_connection_failure(body)) {
        return false;
    }
    let has_go_http = ["Post \"https://", "Get \"https://", "Put \"https://", "Head \"https://", "Delete \"https://", "Patch \"https://"]
        .iter()
        .any(|prefix| body.find(prefix).is_some_and(|i| body[i + prefix.len()..].contains("\": ")));
    if has_go_http {
        return true;
    }
    let low = body.to_ascii_lowercase();
    ["dial tcp ", "dial tcp:", "proxyconnect tcp:", "read tcp ", "write tcp ", "wsarecv:", "wsasend:"]
        .iter()
        .any(|p| low.contains(p))
}

/// A turn-ending error step that Antigravity ACP (`sendStepUpdatesForGen`)
/// emitted as a standalone `\n⚠ <msg>\n` chunk directly before `end_turn`.
/// Returns `Some` only for the exact generic termination notice (ordinary turn
/// error, no automatic retry) or the CLI's own Go HTTP/network error shape
/// (which enters P34 `connection_freeze`). Multi-line chunks, prose, and quoted
/// errors inside an agent's answer return `None`.
#[nolog]
pub fn agy_acp_error_chunk(chunk: &str) -> Option<String> {
    let inner = chunk.strip_prefix("\r\n").or_else(|| chunk.strip_prefix('\n'))?;
    let inner = inner.strip_suffix("\r\n").or_else(|| inner.strip_suffix('\n'))?;
    if inner.contains('\n') || inner.contains('\r') {
        return None;
    }
    let rest = inner.strip_prefix('\u{26a0}')?.trim_start_matches('\u{fe0f}');
    let body = rest.strip_prefix(' ')?.trim();
    if body.is_empty() {
        return None;
    }
    if body == "Agent execution terminated due to error." {
        return Some(format!("Antigravity ACP error ended the turn: {body}"));
    }
    if is_agy_cli_connection_error_form(body) {
        return Some(format!("Antigravity ACP connection error ended the turn: {body}"));
    }
    None
}

/// How an Antigravity ACP turn that the CLI answered ends: its stop reason,
/// an API error left as the last assistant text of an `end_turn`, and a
/// standalone CLI `\n⚠ ...\n` error chunk directly before `end_turn` are turn
/// errors; `end_turn` (and `cancelled` when Orgtree interrupted it) is a clean
/// finish otherwise.
#[nolog]
pub fn acp_stop_error(
    stop_reason: &str,
    interrupted: bool,
    last_text: Option<&str>,
    last_chunk: Option<&str>,
) -> Option<String> {
    match stop_reason {
        "end_turn" => last_text
            .and_then(agy_api_error_in_text)
            .map(|e| format!("Antigravity API error ended the turn: {e}"))
            .or_else(|| last_chunk.and_then(agy_acp_error_chunk)),
        "cancelled" if interrupted => None,
        other => Some(format!("Antigravity ACP turn stopped: {other}")),
    }
}

/// Whether a trailing Antigravity error is eligible for soft end-of-turn
/// classification once the turn has already settled cleanly.
#[nolog]
pub fn is_soft_post_final_error(err: &str) -> bool {
    if crate::runtime::recovery::looks_like_connection_failure(err) || looks_like_agy_connection_failure(err) {
        return true;
    }
    is_agy_resumable_api_error(err)
}

/// Complete predicate for classifying a trailing Antigravity error as a soft
/// end-of-turn instead of a false `REPORT STALLED` (or a wasted P34 retry).
/// Strictly Antigravity-only: requires a fresh `orgtree_status` `done`/`idle`
/// after the latest delivered input, a completed final assistant answer after
/// the last tool (with zero open/unfinished responses), zero open tools, and
/// no pending mid-turn steer mail.
#[allow(clippy::too_many_arguments)]
#[nolog]
pub fn is_soft_trailing_end(
    agy: bool,
    stopped_or_ended: bool,
    is_limit: bool,
    open_tools: usize,
    open_responses: usize,
    pending_steer: bool,
    status_for_input: Option<&str>,
    final_text_after_tools: bool,
    err: &str,
) -> bool {
    agy && !stopped_or_ended
        && !is_limit
        && open_tools == 0
        && open_responses == 0
        && !pending_steer
        && matches!(status_for_input, Some("done" | "idle"))
        && final_text_after_tools
        && is_soft_post_final_error(err)
}

/// What one Antigravity process is launched with.
#[derive(Clone)]
pub struct AgySpec {
    pub exe: PathBuf,
    pub cwd: PathBuf,
    pub model: String,
    pub effort: Option<String>,
    pub conversation: Option<String>,
    pub identity: String,
    /// where the standing notes begin in `identity`: they start their own
    /// numbered rule part (user 2026-10-15 12:41Z, D2)
    pub notes_from: usize,
    /// granted MCP servers (registry entries), besides orgtree's own
    pub servers: Map<String, Value>,
    /// tool switches and write rights from the agent's scope
    pub bash: bool,
    pub edit: bool,
    pub web: bool,
    pub subagents: bool,
    pub env: Vec<(String, String)>,
    pub turn_timeout_s: u64,
    /// started by the sign-in helper in the operator's signed-in session
    /// (`session_host::wanted`), else here
    pub host: Option<u32>,
    /// the Antigravity sign-in it runs on (`agy_auth::login_of`): the
    /// user's own, or a registered account's folder
    pub login: crate::providers::agy_auth::Login,
}

impl std::fmt::Debug for AgySpec {
    #[nolog]
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgySpec").field("exe", &self.exe).field("cwd", &self.cwd)
            .field("model", &self.model).field("effort", &self.effort).field("account", &self.login.account())
            .field("env", &"<redacted>").field("servers", &self.servers.len()).finish()
    }
}

/// A running `agy` process. Dropping it ends the process tree and its tool pipe.
pub struct AgyProc {
    pub pid: u32,
    pub process: uuid::Uuid,
    stdin: mpsc::UnboundedSender<String>,
    child: Option<Launched>,
    job: Option<Arc<winproc::ChildJob>>,
    pipe: CancellationToken,
    pub model: String,
    pub auth_stamp: crate::providers::agy_auth::Stamp,
    /// launched on the user's own (default) sign-in, not a profile login
    pub primary: bool,
    /// the durable kill record's name for it
    who: String,
    /// Home selected at launch, never an actor's later account binding.
    pub history_home: Option<PathBuf>,
    pub conversation: Option<String>,
    pub thinking_warned: bool,
}

impl Drop for AgyProc {
    fn drop(&mut self) {
        self.pipe.cancel();
    }
}

/// Environment variables scrubbed from every Antigravity launch so ambient
/// provider keys, engine tokens and sibling CLI configs never leak to `agy`
/// or its MCP children.
#[nolog]
pub(crate) fn is_scrubbed_env_key(k: &str) -> bool {
    let up = k.to_ascii_uppercase();
    up.starts_with("ANTHROPIC_")
        || up.starts_with("CLAUDE_CODE_")
        || matches!(
            up.as_str(),
            "CLAUDECODE"
                | "OPENAI_API_KEY"
                | "GEMINI_API_KEY"
                | "GOOGLE_API_KEY"
                | "GOOGLE_GEMINI_BASE_URL"
                | "GOOGLE_APPLICATION_CREDENTIALS"
                | "AGY_ADC_AUTH"
                | "AGY_CLI_CDE_AUTH_ACTION"
                | "JETSKI_OAUTH_TOKEN"
                | "VSCODE_APPDATA"
                | "VSCODE_PORTABLE"
                | "ORGTREE_V2_TOKEN"
                | "ORGTREE_DATA"
                | "ELECTRON_RUN_AS_NODE"
                | "CODEX_HOME"
        )
}

/// Complete scrubbed environment for launching `agy acp` (whose ACP transport
/// calls `env_clear()` and needs the full inherited-minus-scrubbed env list).
/// Deduplicates keys ASCII-case-insensitively so Windows case variants (e.g.
/// `UserProfile` vs `USERPROFILE`, `AppData` vs `APPDATA`) never collide.
#[nolog]
pub(crate) fn scrubbed_env(spec: &AgySpec) -> Vec<(String, String)> {
    let profile = spec.login != crate::providers::agy_auth::Login::Primary;
    let mut map: BTreeMap<String, (String, String)> = BTreeMap::new();
    for (k, v) in std::env::vars() {
        if is_scrubbed_env_key(&k) {
            continue;
        }
        if profile && crate::providers::agy_auth::is_profile_scrubbed_key(&k) {
            continue;
        }
        map.insert(k.to_ascii_uppercase(), (k, v));
    }
    map.insert("AGY_CLI_DISABLE_AUTO_UPDATE".into(), ("AGY_CLI_DISABLE_AUTO_UPDATE".into(), "true".into()));
    for (k, v) in &spec.env {
        map.insert(k.to_ascii_uppercase(), (k.clone(), v.clone()));
    }
    for (k, v) in spec.login.env() {
        map.insert(k.to_ascii_uppercase(), (k, v));
    }
    map.into_values().collect()
}

/// The `agy` command a spec starts, wherever it runs (`session_host::spawn`).
#[nolog]
fn command(spec: &AgySpec) -> Command {
    let mut cmd = Command::new(&spec.exe);
    cmd.arg("-p=")
        .args(["--input-format", "stream-json", "--output-format", "stream-json"])
        .arg("--add-dir")
        .arg(&spec.cwd)
        .args(["--model", &spec.model]);
    if let Some(e) = &spec.effort {
        cmd.args(["--effort", e]);
    }
    if let Some(c) = &spec.conversation {
        cmd.args(["--conversation", c]);
    }
    cmd.arg("--dangerously-skip-permissions");
    if spec.turn_timeout_s > 0 {
        cmd.arg("--print-timeout").arg(format!("{}s", spec.turn_timeout_s));
    }
    cmd.current_dir(&spec.cwd)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    // one credential per spawn: the CLI signs in from the OS keyring, and
    // its MCP children inherit whatever is not scrubbed here
    for (k, _) in std::env::vars() {
        if is_scrubbed_env_key(&k) {
            cmd.env_remove(&k);
        }
    }
    cmd.env("AGY_CLI_DISABLE_AUTO_UPDATE", "true");
    for (k, v) in &spec.env {
        cmd.env(k, v);
    }
    // a registered account's folder, after everything inherited or passed
    crate::providers::agy_auth::configure(&mut cmd);
    spec.login.apply(&mut cmd);
    winproc::own_group(&mut cmd);
    cmd
}

#[logged]
impl AgyProc {
    #[nolog]
    pub async fn spawn(engine: Arc<Engine>, spec: AgySpec, caller: Caller, actor: AgentTx) -> Result<AgyProc> {
        let auth_stamp = crate::providers::agy_auth::preflight_for(&engine, &spec.exe, &spec.login).await?;
        let pipe = CancellationToken::new();
        // Antigravity tool profile (`MailShape::Flat`): flat mail tools plus
        // `orgtree_work` without batch `items` (Gemini 4 aborts mid-stream with
        // 400 on batch evidence items; server-side `items` stays supported).
        // Antigravity seats bound each MCP call at 300 s (other harnesses pass None).
        let pipe_name = crate::bridge::serve_with_timeout(
            engine.clone(), caller.clone(), pipe.clone(), crate::tools::defs::MailShape::Flat, Some(mcp_tool_timeout()),
        )?;
        write_workspace(&spec, &pipe_name, &engine.cfg.data_root)?;
        if let crate::providers::agy_auth::Login::Profile { home, .. } = &spec.login {
            if home.is_dir() {
                crate::providers::agy_auth::ensure_profile_dirs(home);
            }
        }
        if let Some(failure) = crate::providers::agy_auth::blocked_for(&engine, &spec.login) { return Err(failure.into()); }
        let process = uuid::Uuid::new_v4();
        let (started, hosted) = session_host::spawn(&engine, spec.host, false, caller.agent_id, "Antigravity", |_| {
            let mut cmd=command(&spec);
            cmd.env("ORGTREE_INTERRUPT_PIPE",&pipe_name).env("ORGTREE_INTERRUPT_PROCESS",process.to_string());
            Ok(cmd)
        })
            .await
            .with_context(|| format!("could not start {}", spec.exe.display()))?;
        let session_host::Started { io, launched: child, job, pid } = started;
        let job = job.map(Arc::new);
        tracing::info!(agent = caller.agent_id, pid, %process, provider = "Agy", hosted, "CLI started");
        let session_host::Io { mut stdin, stdout, stderr } = io;
        let (tx, mut rx) = mpsc::unbounded_channel::<String>();
        tokio::spawn(async move {
            while let Some(line) = rx.recv().await {
                if stdin.write_all(line.as_bytes()).await.is_err()
                    || stdin.write_all(b"\n").await.is_err()
                    || stdin.flush().await.is_err()
                {
                    break;
                }
            }
        });
        let client = crate::trace::agent_client(caller.agent_id, &caller.name);
        let proc_span = crate::trace::request(&client);
        let auth = RuntimeAuth { engine, stamp: auth_stamp, login: spec.login.clone(), job: job.clone(), actor: actor.clone(), process,
            rejected: CancellationToken::new() };
        let stderr_auth = auth.clone();
        tokio::spawn(tracing::Instrument::instrument(
            async move {
                guarded_lines(stderr, &stderr_auth, |line| {
                    let l = String::from_utf8_lossy(line);
                    if !l.trim().is_empty() {
                        tracing::info!("agy stderr (pid {pid}): {}", crate::util::gist(&l, 600));
                    }
                    true
                }).await;
            },
            proc_span.clone(),
        ));
        tokio::spawn(tracing::Instrument::instrument(
            async move {
                guarded_lines(stdout, &auth, |line| {
                    let Ok(v) = serde_json::from_slice::<Value>(line) else { return true };
                    crate::rig::stream_probe("stdout", "agy", &v);
                    !v.is_object() || actor.post(AgentMsg::Agy(process, v))
                }).await;
                let _ = actor.post(AgentMsg::ProcExited { process, reason: "stdout closed".into() });
            },
            proc_span,
        ));
        let history_home = match &spec.login {
            crate::providers::agy_auth::Login::Primary => crate::rig::home_dir(),
            crate::providers::agy_auth::Login::Profile { home, .. } => Some(home.clone()),
        };
        let primary = spec.login == crate::providers::agy_auth::Login::Primary;
        let who = format!("agent {} (#{})", caller.name, caller.agent_id);
        Ok(AgyProc { pid, process, stdin: tx, child: Some(child), job, pipe, model: spec.model, auth_stamp, primary, who,
            history_home, conversation: spec.conversation, thinking_warned: false })
    }

    /// One prompt; the process answers with a `result` and waits for the next.
    pub fn send_user(&self, text: &str) -> bool {
        self.stdin.send(json!({ "event": "user", "message": { "role": "user", "content": text } }).to_string()).is_ok()
    }

    /// Interrupt: there is no gentler way than ending the process tree.
    pub fn interrupt(&self) -> bool {
        match &self.job {
            Some(j) => {
                j.terminate();
                true
            }
            None => false,
        }
    }

    pub async fn kill(&mut self) {
        self.pipe.cancel();
        if let Some(job) = &self.job {
            job.terminate();
        }
        if let Some(mut c) = self.child.take() {
            c.start_kill();
            let _ = c.wait_exit(self.pid, self.process, "termination requested", Duration::from_secs(5)).await;
        }
    }

    pub async fn close(&mut self) {
        self.close_with_reason("Antigravity close requested").await;
    }

    /// Graceful-first shutdown: close stdin and wait up to 5 s, writing a
    /// durable graceful-exit or forced-kill record before terminating the job.
    pub async fn close_with_reason(&mut self, reason: &str) {
        let (tx, _) = mpsc::unbounded_channel();
        self.stdin = tx;
        if let Some(mut c) = self.child.take() {
            let started = std::time::Instant::now();
            let status = c.wait_exit(self.pid, self.process, reason, Duration::from_secs(5)).await;
            let waited = started.elapsed().as_millis() as u64;
            if status.starts_with("exit status unavailable") {
                // graceful first; a forced end goes to the durable kill record
                crate::codex_kills::force(self.pid, self.job.is_some(), &self.who, reason, true, waited);
                if let Some(job) = &self.job {
                    job.terminate();
                }
                c.start_kill();
                let _ = c.wait_exit(self.pid, self.process, "close required termination", Duration::from_secs(1)).await;
            } else {
                crate::codex_kills::graceful(self.pid, &self.who, reason, waited);
            }
        }
        self.pipe.cancel();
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

#[derive(Clone)]
struct RuntimeAuth {
    engine: Arc<Engine>,
    stamp: crate::providers::agy_auth::Stamp,
    login: crate::providers::agy_auth::Login,
    job: Option<Arc<winproc::ChildJob>>,
    actor: AgentTx,
    process: uuid::Uuid,
    rejected: CancellationToken,
}

impl RuntimeAuth {
    #[nolog]
    fn inspect(&self, bytes: &[u8]) -> bool {
        if self.rejected.is_cancelled() { return false; }
        if !crate::providers::agy_auth::auth_prompt(bytes) { return true; }
        self.rejected.cancel();
        let _ = crate::providers::agy_auth::handle_runtime_auth_output(&self.engine, &self.login, self.stamp, bytes);
        let _ = self.actor.post(AgentMsg::Agy(self.process, json!({"event":"result","result":{
            "status":"ERROR","error":"Antigravity sign-in required; background authentication stopped"}})));
        // Queue the specific refusal before killing: otherwise the other pipe
        // can report EOF first and classify this as a transient network death.
        if let Some(job) = &self.job { job.terminate(); }
        crate::providers::agy_auth::spawn_wake_if_newly_held(&self.engine, &self.login);
        false
    }
}

/// Read chunks so a prompt without a trailing newline is stopped too. Prompt
/// bytes are inspected before either the trace or the model transcript sees them.
#[nolog]
async fn guarded_lines(mut stream: impl tokio::io::AsyncRead + Unpin, auth: &RuntimeAuth,
    mut line: impl FnMut(&[u8]) -> bool) {
    let mut pending = Vec::new();
    let mut chunk = vec![0u8; 4096];
    loop {
        let n = match stream.read(&mut chunk).await { Ok(0) | Err(_) => break, Ok(n) => n };
        let prev_len = pending.len();
        pending.extend_from_slice(&chunk[..n]);
        let mut search_from = prev_len;
        while let Some(rel) = pending[search_from..].iter().position(|b| *b == b'\n') {
            let end = search_from + rel;
            if !auth.inspect(&pending[..end]) || !line(&pending[..end]) { return; }
            pending.drain(..=end);
            search_from = 0;
        }
        // Inspect partial (no-newline) data in O(n) rather than O(n^2) so
        // multi-MiB stream lines never stall CPU:
        // - JSON objects only match auth_prompt when complete/parseable;
        // - plain-text interactive prompts (max needle <= 30 B) are caught
        //   across chunk boundaries with a 128-byte overlap.
        let is_json = pending.iter().find(|b| !b.is_ascii_whitespace()) == Some(&b'{');
        if is_json {
            if pending.len() <= 16 * 1024 && !auth.inspect(&pending) { return; }
        } else if !pending.is_empty() {
            let win_start = if search_from == 0 { 0 } else { prev_len.saturating_sub(128) };
            let mut tail = &pending[win_start..];
            while let Some(&b) = tail.first() {
                if b.is_ascii_whitespace() || b == b'{' {
                    tail = &tail[1..];
                } else {
                    break;
                }
            }
            if !tail.is_empty() && !auth.inspect(tail) { return; }
        }
        if pending.len() > 4 * 1024 * 1024 {
            tracing::warn!(bytes = pending.len(), "Antigravity stream line exceeded 4 MiB guard; closing stream reader");
            return;
        }
    }
    if !pending.is_empty() && auth.inspect(&pending) { line(&pending); }
}

/// Mirrors Antigravity's `customizations.sanitizeMcpNameComponent`: ASCII
/// `[A-Za-z0-9_-]` kept, other characters replaced with `_`.
#[nolog]
fn sanitize_mcp_component(name: &str) -> String {
    name.chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' })
        .collect()
}

/// The v2 PreToolUse rights policy written to `.agents/orgtree-rights.json` for
/// a narrowed seat, or `None` for a full-rights seat.
///
/// Explicit deny maps + prefix denies cover bash/edit/web/subagent switches
/// with capability-specific reasons; when `spec.edit` is false (edit-off or
/// plan-mode), `default_deny` additionally denies every tool outside the
/// verified read-only built-ins and explicitly granted MCP servers so renamed
/// or newly introduced mutating tools cannot silently slip through.
#[logged]
pub(crate) fn rights_policy(spec: &AgySpec) -> Option<Value> {
    if spec.bash && spec.edit && spec.web && spec.subagents {
        return None;
    }
    let mut deny = BTreeMap::new();
    let rules: [(bool, &[&str], &str); 5] = [
        (spec.bash, TOOLS_BASH, "this agent has no shell rights (bash is off in its orgtree scope) — do not retry the command"),
        (spec.edit, TOOLS_EDIT, "this agent has no file-editing rights (edit is off in its orgtree scope, or it is on a plan-mode seat) — do not retry the write"),
        (spec.web, TOOLS_WEB, "this agent has no web rights (web access is off in its orgtree scope) — do not retry the fetch"),
        (spec.subagents, TOOLS_SUBAGENT, "this agent may not run subagents (subagents are off in its orgtree scope) — do the work in this turn instead"),
        (spec.edit, TOOLS_BASH, "this agent may not change files (edit is off in its orgtree scope, or it is on a plan-mode seat), and this CLI has no verified read-only shell — so the terminal is closed too. Read with read_file, view_file, grep_search, list_dir and find_by_name"),
    ];
    for (allowed, names, reason) in rules {
        if !allowed {
            for n in names {
                deny.entry(n.to_string()).or_insert_with(|| reason.to_string());
            }
        }
    }
    let mut deny_prefixes = Vec::new();
    if !spec.web {
        let reason = "this agent has no web rights (web access is off in its orgtree scope) — do not retry the fetch";
        deny_prefixes.push(json!({ "prefix": "browser_", "reason": reason }));
        deny_prefixes.push(json!({ "prefix": "webview_browser", "reason": reason }));
    }
    if !spec.subagents {
        let reason = "this agent may not run subagents (subagents are off in its orgtree scope) — do the work in this turn instead";
        deny_prefixes.push(json!({ "prefix": "swarm_", "reason": reason }));
    }
    let mut doc = Map::new();
    doc.insert("version".into(), json!(2));
    doc.insert("deny".into(), json!(deny));
    if !deny_prefixes.is_empty() {
        doc.insert("deny_prefixes".into(), Value::Array(deny_prefixes));
    }
    if !spec.edit {
        doc.insert(
            "default_deny".into(),
            json!(
                "this agent may not change files (edit is off in its orgtree scope, or it is on a plan-mode seat), and tool '{tool}' is not on the verified read-only allowlist — refusing the call rather than guessing"
            ),
        );
        let mut allow: BTreeSet<String> = TOOLS_READONLY_ALLOW.iter().map(|s| (*s).to_string()).collect();
        if spec.web {
            allow.extend(TOOLS_WEB_READONLY_ALLOW.iter().map(|s| (*s).to_string()));
        }
        let mut allow_prefixes: BTreeSet<String> = ["orgtree_", "mcp__orgtree__", "mcp_orgtree_orgtree_"]
            .iter()
            .map(|s| (*s).to_string())
            .collect();
        let mut allow_mcp_servers: BTreeSet<String> = ["orgtree", "orgtree_orgtree"]
            .iter()
            .map(|s| (*s).to_string())
            .collect();
        for name in spec.servers.keys() {
            let trimmed = name.trim();
            if trimmed.is_empty() {
                continue;
            }
            let san = sanitize_mcp_component(trimmed);
            let under = san.replace('-', "_");
            allow_mcp_servers.insert(trimmed.to_string());
            allow_mcp_servers.insert(format!("orgtree_{trimmed}"));
            if san.chars().any(|c| c != '_') {
                allow_mcp_servers.insert(san.clone());
                allow_mcp_servers.insert(format!("orgtree_{san}"));
                allow_prefixes.insert(format!("mcp_{san}_"));
                allow_prefixes.insert(format!("mcp_orgtree_{san}_"));
            }
            if under.chars().any(|c| c != '_') {
                allow_mcp_servers.insert(under.clone());
                allow_mcp_servers.insert(format!("orgtree_{under}"));
                allow_prefixes.insert(format!("mcp_{under}_"));
                allow_prefixes.insert(format!("mcp_orgtree_{under}_"));
            }
            allow_prefixes.insert(format!("mcp__{trimmed}__"));
        }
        doc.insert("allow".into(), json!(allow.into_iter().collect::<Vec<_>>()));
        doc.insert("allow_prefixes".into(), json!(allow_prefixes.into_iter().collect::<Vec<_>>()));
        doc.insert("allow_mcp_servers".into(), json!(allow_mcp_servers.into_iter().collect::<Vec<_>>()));
    }
    Some(Value::Object(doc))
}

/// Shell wrapper for `.agents/orgtree-rights.{cmd,sh}`: if the engine binary
/// fails to start or exits non-zero, emit exit 0 + `{"decision":"deny",...}` so
/// Antigravity 1.5.25+'s workspace PreToolUse runner stays fail-closed.
#[nolog]
fn rights_wrapper_body(exe: &str, deny_file: &Path) -> String {
    if cfg!(windows) {
        format!(
            "@echo off\r\nset \"ERRORLEVEL=\"\r\n\"{exe}\" agy-hook \"%~dp0orgtree-rights.json\"\r\nif %ERRORLEVEL% neq 0 (\r\n  echo {WRAPPER_FAIL_CLOSED_JSON}\r\n  exit /b 0\r\n)\r\n"
        )
    } else {
        // the deny file by its full path: the wrapper may run from a copy elsewhere (sh_command)
        format!(
            "#!/bin/sh\nif ! {} agy-hook {}; then\n  printf '%s\\n' '{WRAPPER_FAIL_CLOSED_JSON}'\n  exit 0\nfi\n",
            sh_quote(exe),
            sh_quote(&deny_file.to_string_lossy())
        )
    }
}

/// `path` as one unquoted cmd token (carets for `& ^ ( )`), or None.
fn cmd_token(path: &str) -> Option<String> {
    if path.is_empty() || path.chars().any(|c| " \t\",;=%!".contains(c)) {
        return None;
    }
    Some(path.chars().map(|c| if "&^()".contains(c) { format!("^{c}") } else { c.to_string() }).collect())
}

/// The hooks.json command for the wrapper at `path`. The CLI hands it to cmd
/// through Go's argument escaping, so it may hold no quote and no space: the
/// path itself or its 8.3 alias, else the turn must not run unenforced.
/// Elsewhere see `sh_command`.
fn hook_command(path: &Path, data_root: &Path) -> Result<String> {
    if !cfg!(windows) {
        return sh_command(path, data_root);
    }
    let plain = path.to_string_lossy().to_string();
    if let Some(t) = cmd_token(&plain) {
        return Ok(t);
    }
    if let Some(t) = winproc::short_path(path).and_then(|s| cmd_token(&s.to_string_lossy())) {
        return Ok(t);
    }
    Err(anyhow!(
        "cannot install the orgtree rights hook for this agent: no cmd command line reaches {plain} (a space or one of , ; = % ! \
         and no 8.3 alias without it). Refusing to start the turn — a narrowed seat whose hook does not run would get full tool \
         access. Put Orgtree's data on a path without those characters, or enable 8.3 names on that volume."
    ))
}

/// The hooks.json command for the wrapper at `path` on macOS and Linux, where
/// the CLI runs it through a shell as it does through cmd on Windows
/// (inferred): the path itself when a shell takes it as one word, else a copy
/// in a private folder of this engine's whose path it does (a wrapper names
/// every path it uses, so it runs from anywhere), else the turn must not run
/// unenforced. Data folders have spaces there ("Orgtree v2").
#[cfg(unix)]
#[logged]
fn sh_command(path: &Path, data_root: &Path) -> Result<String> {
    use sha2::{Digest, Sha256};
    use std::os::unix::fs::PermissionsExt;
    let plain = path.to_string_lossy().to_string();
    if crate::bridge::shell_safe(&plain) {
        return Ok(plain);
    }
    let Some(dir) = crate::bridge::shell_safe_dir(data_root) else {
        return Err(anyhow!(
            "cannot install the orgtree hooks for this agent: a shell would split {plain} (a space or another character it treats \
             specially), and no private folder under $XDG_RUNTIME_DIR, $TMPDIR or /tmp is free of them. Refusing to start the turn \
             — a narrowed seat whose hook does not run would get full tool access."
        ));
    };
    let copy = dir.join(format!("orgtree-hook-{}.sh", hex::encode(&Sha256::digest(plain.as_bytes())[..8])));
    std::fs::copy(path, &copy)?;
    std::fs::set_permissions(&copy, std::fs::Permissions::from_mode(0o700))?;
    Ok(copy.to_string_lossy().to_string())
}

#[cfg(not(unix))]
#[logged]
fn sh_command(path: &Path, _data_root: &Path) -> Result<String> {
    Ok(path.to_string_lossy().to_string())
}

/// `s` as one POSIX shell word: single-quoted, any `'` closed, escaped and reopened.
#[logged]
fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

pub const IDENTITY_RULE_PREFIX: &str = "orgtree-identity-";
const IDENTITY_RULE_HEADER: &str = "---\ntrigger: always_on\ndescription: Orgtree generated agent identity; read all numbered parts together\n---\n<!-- orgtree:generated-identity:v1 -->\n";
// Native rules are truncated at 24,000 bytes, including expanded includes.
const IDENTITY_PART_BYTES: usize = 23_000;

/// Resolve trusted location aliases (e.g. macOS /var), but never resolve the
/// managed workspace leaf itself: a junction there must still be refused.
#[nolog]
fn identity_output_root(cwd: &Path) -> Result<PathBuf> {
    let absolute = if cwd.is_absolute() { cwd.to_path_buf() } else { std::env::current_dir()?.join(cwd) };
    let parent = absolute.parent().ok_or_else(|| anyhow!("identity workspace has no parent"))?;
    let name = absolute.file_name().ok_or_else(|| anyhow!("identity workspace has no name"))?;
    let root = std::fs::canonicalize(parent)?.join(name);
    validate_identity_output(&root, &root)?;
    Ok(root)
}

/// Reject redirects at/below the anchored workspace, before any output I/O.
/// Native read manifests are separate; trusted ancestors are already resolved.
#[nolog]
fn validate_identity_output(root: &Path, path: &Path) -> Result<()> {
    let relative = path.strip_prefix(root)?;
    anyhow::ensure!(relative.components().all(|c| matches!(c, std::path::Component::Normal(_))),
        "identity rule output escapes workspace");
    let mut checked = root.to_path_buf();
    for component in std::iter::once(None).chain(relative.components().map(Some)) {
        if let Some(component) = component { checked.push(component.as_os_str()); }
        let meta = match std::fs::symlink_metadata(&checked) {
            Ok(meta) => meta,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e.into()),
        };
        #[cfg(windows)]
        let linked = {
            use std::os::windows::fs::MetadataExt;
            meta.file_attributes() & 0x400 != 0
        };
        #[cfg(not(windows))]
        let linked = meta.file_type().is_symlink();
        anyhow::ensure!(!linked, "identity rule output contains a link");
    }
    Ok(())
}

#[nolog] // contains private identity text
fn write_identity_rules(cwd: &Path, identity: &str, notes_from: usize) -> Result<()> {
    let root = identity_output_root(cwd)?;
    let rules = root.join(".agents/rules");
    validate_identity_output(&root, &rules)?;
    std::fs::create_dir_all(&rules)?;
    validate_identity_output(&root, &rules)?;
    let mut old = Vec::new();
    for entry in std::fs::read_dir(&rules)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.starts_with(IDENTITY_RULE_PREFIX) || !name.ends_with(".md") { continue; }
        validate_identity_output(&root, &entry.path())?;
        let meta = std::fs::symlink_metadata(entry.path())?;
        if !meta.is_file() || meta.file_type().is_symlink()
            || !std::fs::read_to_string(entry.path())?.starts_with(IDENTITY_RULE_HEADER) {
            return Err(anyhow!("identity rule path is not engine-owned: {}", entry.path().display()));
        }
        old.push(entry.path());
    }
    // the engine's rules, then the standing notes, each from a fresh part
    let mut split = notes_from.min(identity.len());
    while !identity.is_char_boundary(split) { split -= 1; }
    let (head, notes) = identity.split_at(split);
    let mut part = 0;
    for section in [head, notes] {
        if section.is_empty() && (part > 0 || !notes.is_empty()) { continue; }
        let mut rest = section;
        loop {
            let mut end = rest.len().min(IDENTITY_PART_BYTES);
            while !rest.is_char_boundary(end) { end -= 1; }
            let path = rules.join(format!("{IDENTITY_RULE_PREFIX}{part:04}.md"));
            validate_identity_output(&root, &path)?;
            let content = format!("{IDENTITY_RULE_HEADER}{}", &rest[..end]);
            if std::fs::read(&path).ok().as_deref() != Some(content.as_bytes()) {
                std::fs::write(&path, content)?;
            }
            old.retain(|p| p != &path);
            part += 1;
            rest = &rest[end..];
            if rest.is_empty() { break; }
        }
    }
    for path in old {
        validate_identity_output(&root, &path)?;
        std::fs::remove_file(path)?;
    }
    Ok(())
}

const LEGACY_CLOSINGS: &[&str] = &[
    "Your scratch folder is your own: keep a CLAUDE.md there as standing notes — it is loaded automatically every turn and survives compaction. ",
    "Your scratch folder is your own: keep a CLAUDE.md there as standing notes. It is delivered to you at the start of every session and survives compaction; editing it restarts your process, so the notes you add apply from your next turn. ",
    "Your scratch folder is your own: keep a CLAUDE.md there as standing notes. It is delivered to you at the start of every session and survives compaction; notes you add apply from your next session. ",
];

/// Coordinator's 2026-10-15 ruling: an exact generated envelope may be backed
/// up even though authored text INSIDE it cannot be distinguished. No trimming:
/// any extra bytes before/after the envelope exclude the file from migration.
#[nolog]
fn legacy_identity_envelope(text: &str) -> bool {
    let Some(rest) = text.strip_prefix("You are \"") else { return false; };
    let Some((name, rest)) = rest.split_once("\", an agent in the organization \"") else { return false; };
    let Some((org, _)) = rest.split_once("\" (orgtree). ") else { return false; };
    if [name, org].iter().any(|s| s.is_empty() || s.contains(['\"', '\r', '\n'])) { return false; }
    LEGACY_CLOSINGS.iter().any(|ending| text.ends_with(ending))
        || (text.contains("\n\n[TEAM NOTES - ") && text.ends_with("[END TEAM NOTES]"))
        || (text.contains("\n\n[ORG SHARED NOTES - ") && text.ends_with("[END ORG SHARED NOTES]"))
}

/// Called only after the old CLI has stopped, never during a turn. Ambiguous
/// nonmatching notes stay native; all migrated bytes survive in a unique backup.
#[logged]
pub fn migrate_generated_identity(cwd: &Path) -> Result<bool> {
    let root = identity_output_root(cwd)?;
    let path = root.join("AGENTS.md");
    let meta = match std::fs::symlink_metadata(&path) {
        Ok(meta) => meta,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e.into()),
    };
    if !meta.is_file() || meta.file_type().is_symlink() { return Ok(false); }
    // Native leaf symlinks remain native; only regular migration candidates
    // undergo output validation. The scratch ancestors were checked above.
    validate_identity_output(&root, &path)?;
    let bytes = std::fs::read(&path)?;
    if !std::str::from_utf8(&bytes).is_ok_and(legacy_identity_envelope) { return Ok(false); }
    let backup = root.join(format!("AGENTS.generated-identity-{}.bak", uuid::Uuid::new_v4()));
    move_generated_identity(&root, &path, &backup, bytes.len())?;
    Ok(true)
}

#[logged] // paths only, never the identity or notes
fn move_generated_identity(root: &Path, source: &Path, backup: &Path, bytes: usize) -> Result<()> {
    validate_identity_output(root, source)?;
    validate_identity_output(root, backup)?;
    std::fs::rename(source, backup)?;
    tracing::info!(source = %source.display(), backup = %backup.display(), bytes,
        reason = "exact generated preamble and closing envelope", "preserved legacy generated agy identity outside native notes");
    Ok(())
}

/// Refresh `.agents/rules/orgtree-identity-*.md` for an already-running
/// Antigravity ACP seat (e.g. after an in-place model switch).
#[nolog]
pub(crate) fn write_identity_rules_for(cwd: &Path, identity: &str, notes_from: usize) -> Result<()> {
    write_identity_rules(cwd, identity, notes_from)
}

#[derive(Clone, Copy)]
pub(crate) struct WorkspaceMode {
    pub include_mcp_plugin: bool,
    pub include_steering_hooks: bool,
}

/// Everything the CLI discovers in the agent's folder: the identity
/// (always_on rules), the tools (a workspace plugin for stream-json; omitted
/// and cleaned on ACP so `mcpServers` in `session/new` is the sole bridge),
/// the rights hook (for a narrowed seat), and steering hooks (stream-json only).
#[logged]
fn write_workspace(spec: &AgySpec, pipe: &str, data_root: &Path) -> Result<()> {
    write_workspace_with(
        spec,
        Some(pipe),
        data_root,
        WorkspaceMode { include_mcp_plugin: true, include_steering_hooks: true },
    )
}

/// Prepare an Antigravity ACP workspace: keeps identity rules and the v2
/// PreToolUse rights hook, omits steering hooks and the duplicate workspace
/// MCP plugin, and cleans stale files left behind by earlier stream-json runs.
#[logged]
pub(crate) fn write_workspace_acp(spec: &AgySpec, data_root: &Path) -> Result<()> {
    write_workspace_with(
        spec,
        None,
        data_root,
        WorkspaceMode { include_mcp_plugin: false, include_steering_hooks: false },
    )
}

#[logged]
fn write_workspace_with(spec: &AgySpec, pipe: Option<&str>, data_root: &Path, mode: WorkspaceMode) -> Result<()> {
    let cwd = &spec.cwd;
    std::fs::create_dir_all(cwd)?;
    write_identity_rules(cwd, &spec.identity, spec.notes_from)?;
    let agents = cwd.join(".agents");
    std::fs::create_dir_all(&agents)?;
    let plugin = agents.join("plugins").join("orgtree");
    let exe = std::env::current_exe()?.to_string_lossy().to_string();
    if mode.include_mcp_plugin {
        let pipe = pipe.ok_or_else(|| anyhow!("Antigravity workspace plugin requires an MCP bridge pipe"))?;
        std::fs::create_dir_all(&plugin)?;
        std::fs::write(plugin.join("plugin.json"), json!({ "name": "orgtree" }).to_string())?;
        let mut servers = Map::new();
        servers.insert(
            "orgtree".into(),
            json!({ "command": exe, "args": ["mcp-bridge", "--pipe", pipe], "env": { "GEMINI_API_KEY": "", "GOOGLE_API_KEY": "" } }),
        );
        for (name, srv) in &spec.servers {
            if let Some(command) = srv.get("command").and_then(Value::as_str) {
                let mut env = json!({ "GEMINI_API_KEY": "", "GOOGLE_API_KEY": "" });
                if let Some(e) = srv.get("env").and_then(Value::as_object) {
                    for (k, v) in e {
                        env[k] = json!(v.as_str().map(str::to_string).unwrap_or_else(|| v.to_string()));
                    }
                }
                let args: Vec<String> = srv
                    .get("args")
                    .and_then(Value::as_array)
                    .map(|a| a.iter().map(|x| x.as_str().map(str::to_string).unwrap_or_else(|| x.to_string())).collect())
                    .unwrap_or_default();
                servers.insert(name.clone(), json!({ "command": command, "args": args, "env": env }));
            } else if let Some(url) = srv.get("url").and_then(Value::as_str) {
                let mut entry = json!({ "serverUrl": url });
                if let Some(h) = srv.get("headers").filter(|h| h.is_object()) {
                    entry["headers"] = h.clone();
                }
                servers.insert(name.clone(), entry);
            }
        }
        std::fs::write(plugin.join("mcp_config.json"), serde_json::to_vec_pretty(&json!({ "mcpServers": servers }))?)?;
    } else {
        // ACP passes Orgtree + granted MCP servers in `session/new|resume|load`.
        // Remove any stale workspace plugin so `agy acp` never spawns a late duplicate bridge.
        let _ = std::fs::remove_file(plugin.join("mcp_config.json"));
        let _ = std::fs::remove_file(plugin.join("plugin.json"));
        let _ = std::fs::remove_dir(&plugin);
    }
    let hooks = agents.join("hooks.json");
    let deny_file = agents.join("orgtree-rights.json");
    let wrapper = agents.join(if cfg!(windows) { "orgtree-rights.cmd" } else { "orgtree-rights.sh" });
    let mut doc = Map::new();
    if let Some(policy) = rights_policy(spec) {
        std::fs::write(&deny_file, serde_json::to_vec_pretty(&policy)?)?;
        std::fs::write(&wrapper, rights_wrapper_body(&exe, &deny_file))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755));
        }
        // resolved before hooks.json is written, so a refusal never leaves an unenforced seat behind
        let command = hook_command(
            &std::fs::canonicalize(&wrapper).map(|p| crate::config::strip_verbatim(&p)).unwrap_or(wrapper.clone()),
            data_root,
        )?;
        doc.insert(
            "orgtree-rights".into(),
            json!({ "PreToolUse": [{ "matcher": "*", "hooks": [{ "type": "command", "command": command, "timeout": 20 }] }] }),
        );
    } else {
        for p in [&deny_file, &wrapper] {
            let _ = std::fs::remove_file(p);
        }
    }
    if mode.include_steering_hooks {
        // mid-turn mail: the invocation hooks hand a waiting message to the CLI
        match steering_hooks(&agents, &exe, data_root) {
            Ok(steer) => {
                doc.insert("orgtree-steering".into(), steer);
            }
            Err(e) => tracing::warn!(error = %format!("{e:#}"), "mid-turn mail for this agent waits for its next turn"),
        }
    } else {
        // ACP steers natively via `session/prompt`; clean stale stream-json steering files.
        let steer_folder = agents.join("steer");
        for f in ["pending.json", "claimed.json", "emitted.json", "emitted.tmp", "pending.tmp"] {
            let _ = std::fs::remove_file(steer_folder.join(f));
        }
        for stage in ["pre", "post"] {
            let _ = std::fs::remove_file(agents.join(format!("orgtree-steer-{stage}.cmd")));
            let _ = std::fs::remove_file(agents.join(format!("orgtree-steer-{stage}.sh")));
        }
    }
    if doc.is_empty() {
        let _ = std::fs::remove_file(&hooks);
    } else {
        std::fs::write(&hooks, serde_json::to_vec_pretty(&Value::Object(doc))?)?;
    }
    Ok(())
}

/// The agent's private steer folder (the engine's handoff to the hook).
#[logged]
pub fn steer_dir(cwd: &Path) -> PathBuf {
    cwd.join(".agents").join("steer")
}

/// PreInvocation and PostInvocation hooks running `orgtree-engine agy-steer`,
/// with the steer folder cleared of any earlier process's handoff.
#[logged]
fn steering_hooks(agents: &Path, exe: &str, data_root: &Path) -> Result<Value> {
    let dir = agents.join("steer");
    std::fs::create_dir_all(&dir)?;
    for f in ["pending.json", "claimed.json", "emitted.json", "emitted.tmp", "pending.tmp"] {
        let _ = std::fs::remove_file(dir.join(f));
    }
    let mut events = Map::new();
    for (stage, event) in [("pre", "PreInvocation"), ("post", "PostInvocation")] {
        let wrapper = agents.join(format!("orgtree-steer-{stage}{}", if cfg!(windows) { ".cmd" } else { ".sh" }));
        if cfg!(windows) {
            let body = if stage == "pre" {
                format!(
                    "@echo off\r\nif \"%ORGTREE_AGY_STEER_DIR%\"==\"\" (echo {{}}&exit /b 0)\r\nif not exist \"%ORGTREE_AGY_STEER_DIR%\\pending.json\" (echo {{}}&exit /b 0)\r\n\"{exe}\" agy-steer pre\r\n"
                )
            } else {
                format!("@echo off\r\n\"{exe}\" agy-steer {stage}\r\n")
            };
            std::fs::write(&wrapper, body)?;
        } else {
            let body = if stage == "pre" {
                format!(
                    "#!/bin/sh\n[ -n \"$ORGTREE_AGY_STEER_DIR\" ] && [ -f \"$ORGTREE_AGY_STEER_DIR/pending.json\" ] || {{ printf '{{}}\\n'; exit 0; }}\nexec {} agy-steer pre\n",
                    sh_quote(exe)
                )
            } else {
                format!("#!/bin/sh\nexec {} agy-steer {stage}\n", sh_quote(exe))
            };
            std::fs::write(&wrapper, body)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755));
            }
        }
        let command = hook_command(
            &std::fs::canonicalize(&wrapper).map(|p| crate::config::strip_verbatim(&p)).unwrap_or(wrapper.clone()),
            data_root,
        )?;
        events.insert(event.into(), json!([{ "type": "command", "command": command, "timeout": 20 }]));
    }
    Ok(Value::Object(events))
}

/// The silence after which a turn on a model the login's own list LACKS is stopped. Such a model is offered
/// anyway (Hydrogen, user 2026-11-13 m6258781910ea), and a request the provider never answers must not wait out
/// the ordinary silence limit (ten minutes by default, or none).
pub const UNLISTED_MODEL_IDLE_S: u64 = 120;

/// The silence limit of a turn on an unlisted model: the shorter of the user's and `UNLISTED_MODEL_IDLE_S`,
/// which also applies when the user turned the silence limit off (0).
#[nolog]
pub fn unlisted_idle_s(limit: u64) -> u64 {
    if limit == 0 { UNLISTED_MODEL_IDLE_S } else { limit.min(UNLISTED_MODEL_IDLE_S) }
}

/// The plain reason a failed Antigravity turn gets when the account cannot run its model, with what happened
/// kept in brackets; None when nothing says so (the error stays as it is). Two kinds of evidence: the login's
/// own confirmed model list does not include the model (`listed` Some(false)), or the error itself names a
/// model and refuses it. Signed-out and unknown lists (`listed` None) are not evidence.
#[nolog]
pub fn unavailable_model_error(display: &str, model: &str, listed: Option<bool>, error: &str) -> Option<String> {
    let said = error.to_ascii_lowercase();
    let names_model = said.contains("model") || said.contains(&model.to_ascii_lowercase());
    let refuses = ["not found", "not available", "unavailable", "unknown", "not supported", "unsupported", "no access",
        "not have access", "permission", "not enabled", "does not exist", "invalid", "404", "403"].iter().any(|w| said.contains(w));
    match listed {
        Some(false) => Some(format!(
            "{display} ({model}) is not available on this Antigravity account: the account's model list does not include it. ({error})")),
        _ if names_model && refuses => Some(format!("{display} ({model}) is not available on this Antigravity account. ({error})")),
        _ => None,
    }
}

/// Dollars for one model request (Google bills prompt tokens above 200K at
/// the long-context rate on its pro-class models), using the active catalog.
#[logged]
pub fn request_cost_with(
    cat: &crate::providers::catalog::Catalog,
    model: &str,
    input: i64,
    cached: i64,
    output: i64,
) -> f64 {
    request_cost_in_band_with(cat, model, input, cached, output, input + cached)
}

/// Dollars for one model request priced in the given context band (`context_tokens`,
/// e.g. `usage_update.used` or `input + cached`), using the active catalog.
#[logged]
pub fn request_cost_in_band_with(
    cat: &crate::providers::catalog::Catalog,
    model: &str,
    input: i64,
    cached: i64,
    output: i64,
    context_tokens: i64,
) -> f64 {
    cat.agy_request_cost_in_band(model, input, cached, output, context_tokens)
}

#[cfg(test)]
#[nolog]
pub fn request_cost(model: &str, input: i64, cached: i64, output: i64) -> f64 {
    request_cost_with(crate::providers::catalog::shipped(), model, input, cached, output)
}

#[cfg(test)]
#[nolog]
pub fn request_cost_in_band(model: &str, input: i64, cached: i64, output: i64, context_tokens: i64) -> f64 {
    request_cost_in_band_with(crate::providers::catalog::shipped(), model, input, cached, output, context_tokens)
}

#[cfg(test)]
mod unavailable_model_tests {
    use super::{unavailable_model_error, unlisted_idle_s, UNLISTED_MODEL_IDLE_S};

    const H: (&str, &str) = ("Gemini Hydrogen 4", "gemini-4-hydrogen");

    /// USER 2026-11-13 m6258781910ea: a Hydrogen turn on an account without access fails with a clear "not
    /// available on this account", whatever words the CLI used.
    #[test]
    fn an_unlisted_model_fails_with_a_plain_reason_and_keeps_what_happened() {
        for said in ["the Antigravity turn ended error", "INTERNAL: request failed", "the turn produced nothing for too long and was stopped",
                     "model pin refused: the session is serving gemini-3.8-flash, not gemini-4-hydrogen"] {
            let got = unavailable_model_error(H.0, H.1, Some(false), said).expect(said);
            assert_eq!(got, format!("Gemini Hydrogen 4 (gemini-4-hydrogen) is not available on this Antigravity account: \
the account's model list does not include it. ({said})"));
        }
    }

    #[test]
    fn a_refusal_that_names_the_model_is_plain_even_without_a_confirmed_list() {
        for said in ["Model gemini-4-hydrogen not found", "404: requested model does not exist", "You do not have access to this model",
                     "unsupported model: gemini-4-hydrogen", "gemini-4-hydrogen is not enabled for this project"] {
            for listed in [None, Some(true)] {
                let got = unavailable_model_error(H.0, H.1, listed, said).expect(said);
                assert_eq!(got, format!("Gemini Hydrogen 4 (gemini-4-hydrogen) is not available on this Antigravity account. ({said})"));
            }
        }
    }

    /// Controls: other failures of a listed (or not yet known) model keep their own words.
    #[test]
    fn other_failures_keep_their_own_words() {
        for said in ["Antigravity sign-in required; background authentication stopped", "RESOURCE_EXHAUSTED: quota", "network unreachable",
                     "the turn ran past its time limit and was stopped", "tool call failed: file not found", "interrupted"] {
            assert_eq!(unavailable_model_error(H.0, H.1, None, said), None, "{said}");
            assert_eq!(unavailable_model_error(H.0, H.1, Some(true), said), None, "{said}");
        }
    }

    #[test]
    fn an_unlisted_model_never_waits_out_a_long_or_absent_silence_limit() {
        assert_eq!(UNLISTED_MODEL_IDLE_S, 120);
        assert_eq!(unlisted_idle_s(600), 120);
        assert_eq!(unlisted_idle_s(0), 120, "a silence limit turned off still ends an unlisted model's wait");
        assert_eq!(unlisted_idle_s(45), 45, "a shorter limit of the user's own stands");
    }
}

#[cfg(test)]
mod hydrogen_cost_tests {
    use super::request_cost;

    /// Hydrogen's price is an ESTIMATE until Google publishes it (user 2026-11-13 md16909f83245 "Estimate"):
    /// $1.50 per million input as the user gave it, cached at the usual tenth, output guessed at Flash's 5x ratio.
    #[test]
    fn hydrogen_turns_are_priced_at_the_estimate() {
        let million = 1_000_000;
        assert!((request_cost("gemini-4-hydrogen", million, 0, 0) - 1.50).abs() < 1e-9);
        assert!((request_cost("gemini-4-hydrogen", 0, million, 0) - 0.15).abs() < 1e-9);
        assert!((request_cost("gemini-4-hydrogen", 0, 0, million) - 7.50).abs() < 1e-9);
        assert!((request_cost("gemini-4-hydrogen-high", million, 0, 0) - 1.50).abs() < 1e-9, "an effort-suffixed id is the same model");
        // no long-context surcharge is known for it, and the others are unchanged
        assert!((request_cost("gemini-4-hydrogen", 300_000, 0, 0) - 0.45).abs() < 1e-9);
        assert!((request_cost("gemini-3.8-flash", million, 0, 0) - 0.75).abs() < 1e-9);
        assert!((request_cost("gemini-4-carbon", million, 0, 0) - 4.00).abs() < 1e-9);
        assert!((request_cost("gemini-4-carbon", 100_000, 0, 0) - 0.20).abs() < 1e-9);
    }
}

#[cfg(test)]
mod workspace_notes_tests {
    use super::*;

    pub(super) fn fixture() -> (PathBuf, AgySpec) {
        let root = std::env::temp_dir().join(format!("orgtree-agy-notes-{}", crate::util::random_hex(8)));
        std::fs::create_dir_all(&root).unwrap();
        let spec = AgySpec {
            exe: PathBuf::from("unused-fake-agy"), cwd: root.join("agent"), model: "fake".into(),
            effort: None, conversation: None, identity: "Synthetic generated identity".into(), notes_from: usize::MAX,
            servers: Map::new(), bash: true, edit: true, web: true, subagents: true,
            env: vec![], turn_timeout_s: 60, host: None, login: crate::providers::agy_auth::Login::Primary,
        };
        (root, spec)
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn agy_trusted_parent_link_is_accepted_but_managed_links_are_refused() {
        let (root, mut spec) = fixture();
        let trusted = root.join("trusted");
        let alias = root.join("trusted-alias");
        let outside = root.join("outside");
        std::fs::create_dir(&trusted).unwrap();
        std::fs::create_dir(&outside).unwrap();
        spec.cwd = alias.join("agent");
        // Two links at different trust boundaries, using junctions on Windows
        // so this regression does not require symlink privileges.
        let link_directory = |target: &Path, link: &Path| {
            #[cfg(unix)]
            std::os::unix::fs::symlink(target, link).unwrap();
            #[cfg(windows)]
            {
                let link = crate::config::strip_verbatim(link).to_string_lossy().replace('/', "\\");
                let target = crate::config::strip_verbatim(target).to_string_lossy().replace('/', "\\");
                let result = std::process::Command::new("cmd")
                    .args(["/d", "/c", "mklink", "/J"]).arg(link).arg(target).output().unwrap();
                assert!(result.status.success(), "fixture junction creation failed: status={:?}, stdout={}, stderr={}",
                    result.status.code(), String::from_utf8_lossy(&result.stdout), String::from_utf8_lossy(&result.stderr));
            }
        };
        link_directory(&trusted, &alias);
        std::fs::create_dir_all(&spec.cwd).unwrap();
        let legacy = format!("You are \"ann\", an agent in the organization \"Proof\" (orgtree). {}", LEGACY_CLOSINGS[0]);
        std::fs::write(spec.cwd.join("AGENTS.md"), &legacy).unwrap();
        let migrated = migrate_generated_identity(&spec.cwd);
        let written = write_workspace(&spec, "fake-pipe", &root);
        let again = write_workspace(&spec, "fake-pipe", &root);
        let actual = std::fs::read_to_string(trusted.join("agent/.agents/rules/orgtree-identity-0000.md")).ok();
        let backups: Vec<_> = std::fs::read_dir(&spec.cwd).unwrap().flatten()
            .filter(|e| e.file_name().to_string_lossy().ends_with(".bak"))
            .map(|e| std::fs::read(e.path()).unwrap()).collect();
        let native_exists = spec.cwd.join("AGENTS.md").exists();
        let guarded = alias.join("guarded");
        std::fs::create_dir_all(guarded.join(".agents")).unwrap();
        let inside = guarded.join(".agents/rules");
        let old = outside.join("orgtree-identity-9999.md");
        let old_bytes = format!("{IDENTITY_RULE_HEADER}external rule must survive");
        std::fs::write(&old, &old_bytes).unwrap();
        link_directory(&outside, &inside);
        let refused = write_identity_rules(&guarded, &spec.identity, usize::MAX).is_err();
        let preserved = std::fs::read(&old).unwrap() == old_bytes.as_bytes();
        let external_count = std::fs::read_dir(&outside).unwrap().count();
        // Unlink both aliases before recursive cleanup, including red runs.
        for link in [&inside, &alias] {
            #[cfg(windows)]
            std::fs::remove_dir(link).unwrap();
            #[cfg(unix)]
            std::fs::remove_file(link).unwrap();
        }
        std::fs::remove_dir_all(&root).unwrap();
        assert!(matches!(migrated, Ok(true)), "trusted parent alias must allow migration: {migrated:?}");
        assert!(written.is_ok() && again.is_ok(), "trusted parent alias must allow repeated launches: {written:?}, {again:?}");
        assert_eq!(actual.as_deref(), Some(format!("{IDENTITY_RULE_HEADER}{}", spec.identity).as_str()));
        assert_eq!(backups, vec![legacy.into_bytes()]);
        assert!(!native_exists, "migrated identity must leave native notes");
        assert!(refused && preserved && external_count == 1, "managed link must not authorize external writes or cleanup");
    }

    #[cfg(any(unix, windows))]
    fn linked_rule_output(component: &str) {
        let (root, spec) = fixture();
        let outside = root.join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        let link = spec.cwd.join(component);
        std::fs::create_dir_all(link.parent().unwrap()).unwrap();
        let redirected_rules = if component == ".agents" { outside.join("rules") } else { outside.clone() };
        std::fs::create_dir_all(&redirected_rules).unwrap();
        let old_path = redirected_rules.join("orgtree-identity-9999.md");
        let old_bytes = format!("{IDENTITY_RULE_HEADER}outside old rule");
        std::fs::write(&old_path, &old_bytes).unwrap();
        std::fs::write(outside.join("canary"), "untouched").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&outside, &link).unwrap();
        #[cfg(windows)]
        {
            let link_arg = crate::config::strip_verbatim(&link).to_string_lossy().replace('/', "\\");
            let target_arg = crate::config::strip_verbatim(&outside).to_string_lossy().replace('/', "\\");
            let result = std::process::Command::new("cmd")
                .args(["/d", "/c", "mklink", "/J"]).arg(&link_arg).arg(&target_arg).output().unwrap();
            assert!(result.status.success(), "fixture junction creation failed: status={:?}, stdout={}, stderr={}",
                result.status.code(), String::from_utf8_lossy(&result.stdout), String::from_utf8_lossy(&result.stderr));
        }
        let refused = write_identity_rules(&spec.cwd, &spec.identity, usize::MAX).is_err();
        let preserved = std::fs::read(&old_path).ok().as_deref() == Some(old_bytes.as_bytes());
        let wrote = redirected_rules.join("orgtree-identity-0000.md").exists();
        let canary = std::fs::read_to_string(outside.join("canary")).unwrap();
        // Unlink explicitly before recursive fixture cleanup, including red runs.
        #[cfg(windows)]
        std::fs::remove_dir(&link).unwrap();
        #[cfg(unix)]
        std::fs::remove_file(&link).unwrap();
        std::fs::remove_dir_all(&root).unwrap();
        assert!(refused, "linked output ancestor must be refused");
        assert!(preserved, "marked external rules must not be deleted");
        assert!(!wrote, "identity must not be written outside scratch");
        assert_eq!(canary, "untouched");
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn agy_rule_output_rejects_linked_agents_directory() {
        linked_rule_output(".agents");
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn agy_rule_output_rejects_linked_rules_directory() {
        linked_rule_output(".agents/rules");
    }

    #[test]
    fn agy_workspace_preserves_standing_notes_across_starts() {
        let (root, spec) = fixture();
        std::fs::create_dir_all(&spec.cwd).unwrap();
        let notes = "# Standing memories\r\nKeep this user-authored note.\r\n";
        std::fs::write(spec.cwd.join("AGENTS.md"), notes).unwrap();
        write_workspace(&spec, "fake-pipe", &root).unwrap();
        write_workspace(&spec, "fake-pipe", &root).unwrap();
        let actual = std::fs::read_to_string(spec.cwd.join("AGENTS.md")).unwrap();
        std::fs::remove_dir_all(root).unwrap();
        assert_eq!(actual, notes, "launch must never replace standing memories with identity");
    }

    #[test]
    fn agy_workspace_identity_is_a_rule_not_own_notes() {
        let (root, spec) = fixture();
        write_workspace(&spec, "fake-pipe", &root).unwrap();
        let own_exists = spec.cwd.join("AGENTS.md").exists();
        let rule = std::fs::read_to_string(spec.cwd.join(".agents/rules/orgtree-identity-0000.md")).unwrap_or_default();
        let (own, _) = crate::runtime::startup::standing_notes(
            &crate::runtime::startup::Inputs::None, &spec.cwd, &[]);
        std::fs::remove_dir_all(root).unwrap();
        assert!(!own_exists && own.is_empty(), "generated identity must not feed back as own notes");
        assert!(rule.starts_with("---\ntrigger: always_on\n"));
        assert_eq!(rule.matches(&spec.identity).count(), 1);
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn agy_legacy_migration_rejects_linked_scratch_ancestor() {
        let (root, spec) = fixture();
        let outside = root.join("outside");
        std::fs::create_dir(&outside).unwrap();
        let legacy = format!("You are \"ann\", an agent in the organization \"Proof\" (orgtree). {}", LEGACY_CLOSINGS[0]);
        let source = outside.join("AGENTS.md");
        std::fs::write(&source, &legacy).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&outside, &spec.cwd).unwrap();
        #[cfg(windows)]
        {
            let link = crate::config::strip_verbatim(&spec.cwd).to_string_lossy().replace('/', "\\");
            let target = crate::config::strip_verbatim(&outside).to_string_lossy().replace('/', "\\");
            let result = std::process::Command::new("cmd")
                .args(["/d", "/c", "mklink", "/J"]).arg(&link).arg(&target).output().unwrap();
            assert!(result.status.success(), "fixture junction creation failed: status={:?}, stdout={}, stderr={}",
                result.status.code(), String::from_utf8_lossy(&result.stdout), String::from_utf8_lossy(&result.stderr));
        }
        let refused = migrate_generated_identity(&spec.cwd).is_err();
        let preserved = std::fs::read(&source).ok().as_deref() == Some(legacy.as_bytes());
        let backup = std::fs::read_dir(&outside).unwrap().flatten()
            .any(|e| e.file_name().to_string_lossy().ends_with(".bak"));
        #[cfg(windows)]
        std::fs::remove_dir(&spec.cwd).unwrap();
        #[cfg(unix)]
        std::fs::remove_file(&spec.cwd).unwrap();
        std::fs::remove_dir_all(&root).unwrap();
        assert!(refused, "migration must reject redirected scratch before reading or renaming");
        assert!(preserved, "external envelope bytes must remain in AGENTS.md");
        assert!(!backup, "no backup may be created outside scratch");
    }

    #[cfg(unix)]
    #[test]
    fn agy_native_notes_leaf_symlink_is_not_migrated_or_refused() {
        let (root, spec) = fixture();
        std::fs::create_dir_all(&spec.cwd).unwrap();
        let source = root.join("native-notes.md");
        let legacy = format!("You are \"ann\", an agent in the organization \"Proof\" (orgtree). {}", LEGACY_CLOSINGS[0]);
        std::fs::write(&source, &legacy).unwrap();
        let link = spec.cwd.join("AGENTS.md");
        std::os::unix::fs::symlink(&source, &link).unwrap();
        let outcome = migrate_generated_identity(&spec.cwd);
        let preserved = std::fs::read(&source).unwrap() == legacy.as_bytes();
        let link_preserved = std::fs::symlink_metadata(&link).unwrap().file_type().is_symlink();
        let backup = std::fs::read_dir(&spec.cwd).unwrap().flatten()
            .any(|e| e.file_name().to_string_lossy().ends_with(".bak"));
        std::fs::remove_file(&link).unwrap();
        std::fs::remove_dir_all(&root).unwrap();
        assert!(matches!(outcome, Ok(false)), "native leaf symlink must be skipped without launch error");
        assert!(preserved && link_preserved, "native notes and their link must remain untouched");
        assert!(!backup, "native leaf symlink must not be backed up");
    }

    #[test]
    fn agy_legacy_envelope_is_backed_up_once_and_other_notes_are_untouched() {
        let (root, spec) = fixture();
        std::fs::create_dir_all(&spec.cwd).unwrap();
        let preamble = "You are \"ann\", an agent in the organization \"Proof\" (orgtree). ";
        let legacy = format!("{preamble}Old charter, including any interior edits.{}", LEGACY_CLOSINGS[0]);
        let path = spec.cwd.join("AGENTS.md");
        std::fs::write(&path, &legacy).unwrap();
        assert!(migrate_generated_identity(&spec.cwd).unwrap());
        assert!(!path.exists());
        assert!(!migrate_generated_identity(&spec.cwd).unwrap());
        let backups: Vec<_> = std::fs::read_dir(&spec.cwd).unwrap().flatten()
            .filter(|e| e.file_name().to_string_lossy().ends_with(".bak")).collect();
        assert_eq!(backups.len(), 1);
        assert_eq!(std::fs::read_to_string(backups[0].path()).unwrap(), legacy);
        for notes in [format!("my notes\n{legacy}"), format!("{legacy}\nmy notes"),
            format!("{legacy}\n"), format!("{preamble}unrecognized ending"), "# Own memories\nkeep me".into()] {
            std::fs::write(&path, &notes).unwrap();
            assert!(!migrate_generated_identity(&spec.cwd).unwrap());
            assert_eq!(std::fs::read_to_string(&path).unwrap(), notes);
        }
        for ending in LEGACY_CLOSINGS {
            assert!(legacy_identity_envelope(&format!("{preamble}{ending}")));
        }
        assert!(legacy_identity_envelope(&format!("{preamble}\n\n[TEAM NOTES - path]\ntext\n[END TEAM NOTES]")));
        assert!(legacy_identity_envelope(&format!("{preamble}\n\n[ORG SHARED NOTES - path]\ntext\n[END ORG SHARED NOTES]")));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn agy_largest_observed_identity_has_complete_bounded_parts_without_native_legacy_duplicate() {
        let (root, mut spec) = fixture();
        std::fs::create_dir_all(&spec.cwd).unwrap();
        let prefix = "You are \"ann\", an agent in the organization \"Proof\" (orgtree). ";
        let closing = LEGACY_CLOSINGS[0];
        // Largest read-only snapshot was 56,918 bytes. This exercises byte
        // preservation, NOT the proprietary native tokenizer/aggregate budget.
        spec.identity = format!("{prefix}{}{closing}", "x".repeat(56_918 - prefix.len() - closing.len()));
        std::fs::write(spec.cwd.join("AGENTS.md"), &spec.identity).unwrap();
        assert!(migrate_generated_identity(&spec.cwd).unwrap());
        write_identity_rules(&spec.cwd, &spec.identity, spec.identity.len()).unwrap();
        let rules = spec.cwd.join(".agents/rules");
        let mut paths: Vec<_> = std::fs::read_dir(&rules).unwrap().flatten().map(|e| e.path()).collect();
        paths.sort();
        assert_eq!(paths.len(), 3);
        let parts: Vec<_> = paths.iter().map(|p| std::fs::read_to_string(p).unwrap()).collect();
        assert!(parts.iter().all(|s| s.len() < 24_000));
        assert_eq!(parts.iter().map(|s| s.strip_prefix(IDENTITY_RULE_HEADER).unwrap()).collect::<String>(), spec.identity);
        assert!(crate::runtime::startup::agy_project(&spec.cwd).is_empty());
        write_identity_rules(&spec.cwd, &spec.identity, spec.identity.len()).unwrap();
        assert_eq!(paths.iter().map(|p| std::fs::read_to_string(p).unwrap()).collect::<Vec<_>>(), parts);
        // UTF-8 boundaries and stale part cleanup after an identity shrinks.
        let unicode = "🦀".repeat(12_000);
        write_identity_rules(&spec.cwd, &unicode, unicode.len()).unwrap();
        write_identity_rules(&spec.cwd, "short identity", usize::MAX).unwrap();
        assert_eq!(std::fs::read_dir(&rules).unwrap().count(), 1);
        std::fs::remove_dir_all(root).unwrap();
    }

    /// User 2026-10-15 12:41Z (D2): on Antigravity the user-written notes are their
    /// own numbered part(s), never sharing a file with the engine's rules, so the
    /// rules are never truncated by notes growth.
    #[test]
    fn agy_notes_start_their_own_numbered_part() {
        let (root, spec) = fixture();
        let rules = "R".repeat(9_000);
        let notes = format!("\n\n[TEAM NOTES - t]\n{}\n[END TEAM NOTES]", "n".repeat(30_000));
        let identity = format!("{rules}{notes}");
        write_identity_rules(&spec.cwd, &identity, rules.len()).unwrap();
        let dir = spec.cwd.join(".agents/rules");
        let mut paths: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.path()).collect();
        paths.sort();
        let parts: Vec<String> = paths.iter().map(|p| std::fs::read_to_string(p).unwrap()).collect();
        let bodies: Vec<&str> = parts.iter().map(|s| s.strip_prefix(IDENTITY_RULE_HEADER).unwrap()).collect();
        assert_eq!(bodies.len(), 3, "one rules part and two notes parts");
        assert_eq!(bodies[0], rules, "the rules part holds the rules only");
        assert!(bodies[1].starts_with("\n\n[TEAM NOTES - t]"));
        assert!(parts.iter().all(|s| s.len() < 24_000));
        assert_eq!(bodies.concat(), identity);
        // no notes: one part, and a stale notes part is removed
        write_identity_rules(&spec.cwd, &rules, rules.len()).unwrap();
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn agy_rule_name_collision_preserves_nonengine_content() {
        let (root, spec) = fixture();
        let rules = spec.cwd.join(".agents/rules");
        std::fs::create_dir_all(&rules).unwrap();
        let path = rules.join("orgtree-identity-0000.md");
        std::fs::write(&path, "my own unrelated rule").unwrap();
        assert!(write_identity_rules(&spec.cwd, &spec.identity, spec.identity.len()).is_err());
        assert_eq!(std::fs::read_to_string(path).unwrap(), "my own unrelated rule");
        std::fs::remove_dir_all(root).unwrap();
    }
}

#[cfg(test)]
mod tool_ceiling_tests {
    use super::*;

    #[test]
    fn file_and_orgtree_tools_get_300s_ceiling_while_run_command_keeps_turn_idle() {
        for name in ["read_file", "write_file", "edit_file", "default_api:read_file"] {
            assert_eq!(bounded_tool_ceiling_s(name, 1800), Some(300), "{name}");
            assert_eq!(bounded_tool_ceiling_s(name, 0), Some(300), "{name} with idle off");
            assert_eq!(bounded_tool_ceiling_s(name, 120), Some(120), "{name} respects shorter org idle");
        }
        for name in ["orgtree_work", "orgtree_message", "mcp__orgtree__orgtree_work", "mcp__orgtree__work"] {
            assert_eq!(bounded_tool_ceiling_s(name, 1800), Some(305), "{name} allows 5s MCP reply grace");
            assert_eq!(bounded_tool_ceiling_s(name, 120), Some(120), "{name} respects shorter org idle");
        }
        for name in ["run_command", "default_api:run_command", "send_command_input", "search_web"] {
            assert_eq!(bounded_tool_ceiling_s(name, 1800), None, "{name} must keep ordinary turn idle");
        }
        assert_eq!(display_tool_name("mcp__orgtree__orgtree_work"), "orgtree_work");
        assert_eq!(display_tool_name("mcp__orgtree__work"), "orgtree_work");
        assert_eq!(display_tool_name("mcp_orgtree_orgtree_work"), "orgtree_work");
        assert_eq!(bounded_tool_ceiling_s(&display_tool_name("mcp__orgtree__work"), 1800), Some(305));
        assert_eq!(display_tool_name("default_api:read_file"), "read_file");
        assert_eq!(display_tool_name(""), UNNAMED_TOOL);
        assert_eq!(display_tool_name("   "), UNNAMED_TOOL);
        assert_eq!(display_tool_name("default_api:"), UNNAMED_TOOL);
        assert_eq!(display_tool_name("mcp__orgtree__"), UNNAMED_TOOL);
        assert_eq!(mcp_tool_timeout(), Duration::from_secs(300));
    }

    #[test]
    fn sparse_and_unnamed_tool_progress_events_preserve_known_name_and_never_leave_blank() {
        let empty = json!({});
        // Omitted name on a progress event keeps the last known tool name (preserving its ceiling).
        let (name, _) = resolve_agy_tool_call(None, &empty, Some("read_file"));
        assert_eq!(name, "read_file");
        assert_eq!(bounded_tool_ceiling_s(&display_tool_name(&name), 1800), Some(300));

        // Blank/whitespace name also keeps the last known tool name.
        let (name_ws, _) = resolve_agy_tool_call(Some("   "), &empty, Some("read_file"));
        assert_eq!(name_ws, "read_file");

        // Omitted or blank name with no known name falls back to "an unnamed tool" (never blank or "tool").
        let (unnamed_none, _) = resolve_agy_tool_call(None, &empty, None);
        assert_eq!(unnamed_none, UNNAMED_TOOL);
        let (unnamed_blank, _) = resolve_agy_tool_call(Some(""), &empty, None);
        assert_eq!(unnamed_blank, UNNAMED_TOOL);

        // A later explicit name replaces "an unnamed tool".
        let (named_later, _) = resolve_agy_tool_call(Some("write_file"), &empty, Some(UNNAMED_TOOL));
        assert_eq!(named_later, "write_file");
        assert_eq!(bounded_tool_ceiling_s(&display_tool_name(&named_later), 1800), Some(300));

        // Unwrapped call_mcp_tool survives a partial progress event with empty wrapper params.
        let (mcp_keep, _) = resolve_agy_tool_call(Some("call_mcp_tool"), &empty, Some("orgtree_work"));
        assert_eq!(mcp_keep, "orgtree_work");
        assert_eq!(bounded_tool_ceiling_s(&display_tool_name(&mcp_keep), 1800), Some(305));
    }

    #[test]
    fn agy_only_network_matcher_covers_go_windows_and_stream_errors() {
        for err in [
            r#"Post "https://daily-cloudcode-pa.googleapis.com": dial tcp: lookup daily-cloudcode-pa.googleapis.com: no such host"#,
            "wsasend: An existing connection was forcibly closed by the remote host.",
            "wsarecv: call failed",
            "The stream was interrupted.",
            "The stream was interrupted. Please continue the task you were working on.",
        ] {
            assert!(looks_like_agy_connection_failure(err), "AGY matcher must match: {err}");
            assert!(is_soft_post_final_error(err), "soft post-final must accept: {err}");
        }
        for other in [
            "API error: INVALID_ARGUMENT (code 400): bad request",
            "401 Unauthorized",
            "Permission denied",
        ] {
            assert!(!looks_like_agy_connection_failure(other), "AGY matcher must reject: {other}");
        }
    }

    #[test]
    fn soft_trailing_end_predicate_enforces_every_guard() {
        let errs = [
            "wsasend: An existing connection was forcibly closed by the remote host.",
            "dial tcp: lookup daily-cloudcode-pa.googleapis.com: no such host",
            "The stream was interrupted. Please continue the task you were working on.",
            "API error: INVALID_ARGUMENT (code 400): bad trailing request",
        ];
        for err in errs {
            assert!(is_soft_trailing_end(true, false, false, 0, 0, false, Some("done"), true, err), "done + final text: {err}");
            assert!(is_soft_trailing_end(true, false, false, 0, 0, false, Some("idle"), true, err), "idle + final text: {err}");
            // Flip each guard one at a time -> must refuse soft end-of-turn.
            assert!(!is_soft_trailing_end(false, false, false, 0, 0, false, Some("done"), true, err), "non-AGY untouched");
            assert!(!is_soft_trailing_end(true, true, false, 0, 0, false, Some("done"), true, err), "killed/interrupted");
            assert!(!is_soft_trailing_end(true, false, true, 0, 0, false, Some("done"), true, err), "usage limit");
            assert!(!is_soft_trailing_end(true, false, false, 1, 0, false, Some("done"), true, err), "open tool");
            assert!(!is_soft_trailing_end(true, false, false, 0, 1, false, Some("done"), true, err), "open unfinished response");
            assert!(!is_soft_trailing_end(true, false, false, 0, 0, true, Some("done"), true, err), "pending steer");
            assert!(!is_soft_trailing_end(true, false, false, 0, 0, false, None, true, err), "no status for latest input");
            assert!(!is_soft_trailing_end(true, false, false, 0, 0, false, Some("working"), true, err), "status working");
            assert!(!is_soft_trailing_end(true, false, false, 0, 0, false, Some("blocked"), true, err), "status blocked");
            assert!(!is_soft_trailing_end(true, false, false, 0, 0, false, Some("done"), false, err), "no final text after tool");
        }
        // Non-transport / non-400 errors stay terminal even after done + final text.
        for other in [
            "401 Unauthorized",
            "Antigravity sign-in required; background authentication stopped",
            "model pin refused: wrong model",
            "INTERNAL: unexpected crash",
        ] {
            assert!(!is_soft_trailing_end(true, false, false, 0, 0, false, Some("done"), true, other), "must not swallow: {other}");
        }
    }

    #[test]
    fn agy_invalid_argument_400_predicate_excludes_input_length_and_other_errors() {
        for matched in [
            "INVALID_ARGUMENT (code 400): Request contains an invalid argument.",
            "API error: INVALID_ARGUMENT (code 400): bad request",
            "invalid_argument: http 400",
        ] {
            assert!(is_agy_invalid_argument_400(matched), "must match AGY 400: {matched}");
        }
        for rejected in [
            "API error: INVALID_ARGUMENT (code 400): input exceeds the maximum length",
            "INVALID_ARGUMENT (code 400): input exceeds maximum length",
            "INVALID_ARGUMENT (code 400): input too long",
            "INVALID_ARGUMENT (code 400): message exceeds the maximum length",
            "API error: PERMISSION_DENIED (code 403): denied",
            "401 Unauthorized",
            "HTTP 400 bad request",
            "INVALID_ARGUMENT without status code",
            "model pin refused: wrong model",
            "Antigravity sign-in required; background authentication stopped",
        ] {
            assert!(!is_agy_invalid_argument_400(rejected), "must reject: {rejected}");
        }
    }

    // 2026-12-18: an Antigravity ACP turn ended with this assistant text and a
    // plain end_turn, and Orgtree ended it as a clean finish.
    const NOT_FOUND_TEXT: &str = "\u{26a0} NOT_FOUND (code 404): Requested entity was not found.";

    #[test]
    fn an_api_error_left_as_the_last_assistant_text_is_read_as_the_error() {
        for (text, want) in [
            (NOT_FOUND_TEXT, "NOT_FOUND (code 404): Requested entity was not found."),
            ("\u{26a0}\u{fe0f} NOT_FOUND (code 404): Requested entity was not found.\n", "NOT_FOUND (code 404): Requested entity was not found."),
            ("Checking the file.\n\n\u{26a0} INVALID_ARGUMENT (code 400): Request contains an invalid argument.", "INVALID_ARGUMENT (code 400): Request contains an invalid argument."),
            ("\u{26a0} RESOURCE_EXHAUSTED (code 429): Quota exceeded.", "RESOURCE_EXHAUSTED (code 429): Quota exceeded."),
        ] {
            assert_eq!(agy_api_error_in_text(text).as_deref(), Some(want), "{text:?}");
        }
        for text in [
            "Done.",
            "",
            // the error sign mid-answer, or the shape anywhere but the last line
            "\u{26a0} NOT_FOUND (code 404): gone.\nThen I retried and it worked.",
            "The API said NOT_FOUND (code 404): Requested entity was not found.",
            "\u{26a0} Careful: this deletes files.",
            "\u{26a0} not_found (code 404): lower case is no API status.",
            "\u{26a0} NOT_FOUND (code 4040): too long a code.",
            "\u{26a0} NOT_FOUND (code 404) without its colon",
        ] {
            assert_eq!(agy_api_error_in_text(text), None, "{text:?}");
        }
    }

    #[test]
    fn an_acp_end_turn_whose_last_text_is_an_api_error_ends_as_an_error() {
        let got = acp_stop_error("end_turn", false, Some(NOT_FOUND_TEXT), None).expect("a turn error, not a clean finish");
        assert!(got.contains("NOT_FOUND (code 404)"), "{got}");
        assert!(is_agy_resumable_api_error(&got), "gets the one automatic resume: {got}");
        assert!(!got.contains('\u{26a0}'));
        assert_eq!(acp_stop_error("end_turn", false, Some("All done."), Some("All done.")), None);
        assert_eq!(acp_stop_error("end_turn", false, None, None), None);
        assert_eq!(acp_stop_error("cancelled", true, Some(NOT_FOUND_TEXT), None), None, "Orgtree's own interrupt");
        assert_eq!(acp_stop_error("max_tokens", false, None, None).as_deref(), Some("Antigravity ACP turn stopped: max_tokens"));
        assert_eq!(acp_stop_error("cancelled", false, None, None).as_deref(), Some("Antigravity ACP turn stopped: cancelled"));
    }

    #[test]
    fn not_found_404_is_resumable_like_400_and_other_statuses_are_not() {
        for err in [
            "Antigravity API error ended the turn: NOT_FOUND (code 404): Requested entity was not found.",
            "API error: NOT_FOUND (code 404): Requested entity was not found.",
            "INVALID_ARGUMENT (code 400): Request contains an invalid argument.",
        ] {
            assert!(is_agy_resumable_api_error(err), "{err}");
            assert!(is_soft_post_final_error(err), "trailing after a finished turn stays soft: {err}");
        }
        for err in [
            "Antigravity API error ended the turn: PERMISSION_DENIED (code 403): denied",
            "Antigravity API error ended the turn: RESOURCE_EXHAUSTED (code 429): Quota exceeded.",
            "API error: INVALID_ARGUMENT (code 400): input exceeds the maximum length",
            "NOT_FOUND without status code",
            "the Antigravity turn ended error",
        ] {
            assert!(!is_agy_resumable_api_error(err), "{err}");
        }
        assert!(!is_agy_invalid_argument_400("API error: NOT_FOUND (code 404): gone"), "the 400 predicate is unchanged");
    }

    #[test]
    fn the_automatic_resume_names_the_error_it_resumes_after() {
        use crate::domain::runtime_notices::agy_resume_text;
        let after_404 = agy_resume_text("Antigravity API error ended the turn: NOT_FOUND (code 404): Requested entity was not found.");
        assert!(after_404.contains("NOT_FOUND (code 404)"), "{after_404}");
        assert!(after_404.contains("same conversation"));
        assert!(!after_404.contains("INVALID_ARGUMENT"));
        let after_400 = agy_resume_text("INVALID_ARGUMENT (code 400): Request contains an invalid argument.");
        assert!(after_400.starts_with("Your previous turn aborted mid-stream with INVALID_ARGUMENT (code 400)"), "unchanged: {after_400}");
        assert!(after_400.contains("flat orgtree_work"));
    }

    #[test]
    fn agy_connection_failure_matches_go_tls_cert_timeout_and_abort_errors() {
        for err in [
            r#"Post "https://daily-cloudcode-pa.googleapis.com/v1internal:streamGenerateContent": tls: failed to verify certificate: x509: certificate has expired or is not yet valid: current time 2026-12-30T22:19:39Z is after 2020-01-02T00:00:00Z"#,
            r#"Post "https://oauth2.googleapis.com/token": tls: failed to verify certificate: x509: certificate signed by unknown authority"#,
            r#"Post "https://oauth2.googleapis.com/token": proxyconnect tcp: dial tcp 127.0.0.1:8080: connectex: No connection could be made."#,
            r#"Post "https://daily-cloudcode-pa.googleapis.com": read tcp 10.0.0.2:1234->142.250.72.10:443: i/o timeout"#,
            r#"Post "https://daily-cloudcode-pa.googleapis.com": context deadline exceeded"#,
            r#"Post "https://daily-cloudcode-pa.googleapis.com": read tcp: An established connection was aborted by the software in your host machine."#,
        ] {
            assert!(looks_like_agy_connection_failure(err), "must match AGY connection failure: {err}");
        }
        for non_net in [
            "Agent execution terminated due to error.",
            "INVALID_ARGUMENT (code 400): bad request",
            "permission denied",
        ] {
            assert!(!looks_like_agy_connection_failure(non_net), "must not match non-network error: {non_net}");
        }
    }

    #[test]
    fn acp_end_turn_standalone_cli_error_chunk_routes_correctly_and_ignores_agent_quotes() {
        // 1. Standalone CLI connection / certificate error chunk -> enters connection_freeze.
        for chunk in [
            "\n\u{26a0} Post \"https://daily-cloudcode-pa.googleapis.com/v1internal:streamGenerateContent\": tls: failed to verify certificate: x509: certificate has expired or is not yet valid: current time 2026-12-30T22:19:39Z is after 2020-01-02T00:00:00Z\n",
            "\n\u{26a0} Post \"https://oauth2.googleapis.com/token\": dial tcp: lookup oauth2.googleapis.com: no such host\n",
            "\n\u{26a0} dial tcp 142.250.72.10:443: connectex: No connection could be made.\n",
            "\n\u{26a0} Post \"https://daily-cloudcode-pa.googleapis.com/v1internal:streamGenerateContent\": context deadline exceeded\n",
        ] {
            let err = acp_stop_error("end_turn", false, Some(chunk), Some(chunk))
                .expect("standalone CLI connection chunk must fail the turn");
            assert!(looks_like_agy_connection_failure(&err), "must classify into connection_freeze: {err}");
        }

        // 2. Standalone generic CLI termination chunk -> ordinary turn error, NO automatic retry.
        let generic_chunk = "\n\u{26a0} Agent execution terminated due to error.\n";
        let generic = acp_stop_error("end_turn", false, Some(generic_chunk), Some(generic_chunk))
            .expect("generic termination chunk must be a turn error");
        assert!(!looks_like_agy_connection_failure(&generic), "generic error must not enter connection_freeze: {generic}");
        assert!(!crate::runtime::recovery::looks_like_connection_failure(&generic), "generic error must not enter shared connection_freeze: {generic}");
        assert!(!is_agy_resumable_api_error(&generic), "generic error must not auto-resume: {generic}");

        // 3. Agent quoting errors or mentioning bare x509 in its own answer -> clean end_turn (None).
        for (full_text, last_chunk) in [
            (
                "The log showed:\n\u{26a0} Post \"https://oauth2.googleapis.com/token\": tls: failed to verify certificate: x509: certificate has expired or is not yet valid\n",
                "The log showed:\n\u{26a0} Post \"https://oauth2.googleapis.com/token\": tls: failed to verify certificate: x509: certificate has expired or is not yet valid\n",
            ),
            (
                "Here is the exact line:\n\u{26a0} Post \"https://oauth2.googleapis.com/token\": dial tcp: no such host\nThat explains the stall.",
                "That explains the stall.",
            ),
            (
                "\n\u{26a0} x509 certificate error\n",
                "\n\u{26a0} x509 certificate error\n",
            ),
            (
                "\n\u{26a0} tls: failed to verify certificate\n",
                "\n\u{26a0} tls: failed to verify certificate\n",
            ),
            (
                "\u{26a0} Post \"https://oauth2.googleapis.com/token\": dial tcp: no such host",
                "\u{26a0} Post \"https://oauth2.googleapis.com/token\": dial tcp: no such host",
            ),
            (
                "\n\u{26a0} Post \"https://example.invalid/api\": 403 Forbidden\n",
                "\n\u{26a0} Post \"https://example.invalid/api\": 403 Forbidden\n",
            ),
        ] {
            assert_eq!(
                acp_stop_error("end_turn", false, Some(full_text), Some(last_chunk)),
                None,
                "agent-quoted or non-CLI chunk must end cleanly: full={full_text:?} last={last_chunk:?}"
            );
        }
    }
}

#[cfg(test)]
mod guarded_lines_tests {
    use super::*;

    struct TempRoot(PathBuf);
    impl TempRoot {
        fn new(tag: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("orgtree-agy-{tag}-{}", crate::util::random_hex(8)));
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }
    impl Drop for TempRoot {
        fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
    }

    #[tokio::test]
    async fn oversized_stream_line_stops_reader_without_hanging() {
        let root = TempRoot::new("guarded-lines");
        let engine = Engine::for_tests(root.0.clone());
        let (tx, _rx) = mpsc::unbounded_channel();
        let auth = RuntimeAuth {
            engine,
            stamp: crate::providers::agy_auth::Stamp(0),
            login: crate::providers::agy_auth::Login::Primary,
            job: None,
            actor: tx,
            process: uuid::Uuid::new_v4(),
            rejected: CancellationToken::new(),
        };
        let mut data = b"{\"ok\":1}\n".to_vec();
        data.extend(vec![b'x'; 4 * 1024 * 1024 + 64]);
        let mut seen = Vec::new();
        guarded_lines(std::io::Cursor::new(data), &auth, |line| {
            seen.push(String::from_utf8_lossy(line).into_owned());
            true
        }).await;
        assert_eq!(seen, vec!["{\"ok\":1}"], "lines before the 4 MiB guard are delivered and the reader stops cleanly");
    }

    #[tokio::test]
    async fn plain_auth_prompt_split_across_chunk_boundary_stops_immediately() {
        let root = TempRoot::new("guarded-split");
        let engine = Engine::for_tests(root.0.clone());
        let (tx, mut rx) = mpsc::unbounded_channel();
        let auth = RuntimeAuth {
            engine,
            stamp: crate::providers::agy_auth::Stamp(0),
            login: crate::providers::agy_auth::Login::Primary,
            job: None,
            actor: tx,
            process: uuid::Uuid::new_v4(),
            rejected: CancellationToken::new(),
        };
        let mut data = vec![b'a'; 4090];
        data.extend_from_slice(b"Enter the authorization code: ");
        let mut seen = Vec::new();
        guarded_lines(std::io::Cursor::new(data), &auth, |line| {
            seen.push(String::from_utf8_lossy(line).into_owned());
            true
        }).await;
        assert!(auth.rejected.is_cancelled(), "split auth prompt without newline must cancel auth");
        assert!(seen.is_empty(), "prompt bytes must not reach line callback");
        assert!(rx.try_recv().is_ok(), "refusal error must be posted to actor");
    }

    #[tokio::test]
    async fn runtime_auth_stops_plain_auth_error_without_writing_prompted_latch() {
        let stamp = crate::providers::agy_auth::Stamp((1 << 63) | 955);

        // Plain non-prompt errors stop the process immediately without writing a latch.
        for (tag, line) in [
            ("plain-req", &b"Authentication required"[..]),
            ("plain-session", &b"Authentication required (auth_required)"[..]),
            ("plain-models", &b"Error: Please sign in to view available models. Launch the CLI without arguments to sign in."[..]),
        ] {
            let root = TempRoot::new(tag);
            let engine = Engine::for_tests(root.0.clone());
            crate::providers::agy_auth::catalog_test_metadata(&engine, Ok(Some(stamp)));
            let (tx, mut rx) = mpsc::unbounded_channel();
            let auth = RuntimeAuth {
                engine: engine.clone(),
                stamp,
                login: crate::providers::agy_auth::Login::Primary,
                job: None,
                actor: tx,
                process: uuid::Uuid::new_v4(),
                rejected: CancellationToken::new(),
            };
            assert!(!auth.inspect(line), "{tag}: must stop process immediately");
            assert!(auth.rejected.is_cancelled());
            assert!(rx.try_recv().is_ok());
            assert!(
                !root.0.join("diagnostics").join("agy-auth-latch.json").exists(),
                "{tag}: plain auth error on login-status login must not write latch"
            );
        }

        // Real fakecli/1.6.7 OAuth prompt lines arriving line-by-line each hold with prompted:true.
        for (tag, line) in [
            ("fakecli-url", &b"Authentication required. Please visit the URL to log in:"[..]),
            ("fakecli-paste", &b"Or, paste the authorization code here and press Enter:"[..]),
            ("oauth-start", &b"Starting OAuth process"[..]),
        ] {
            let root = TempRoot::new(tag);
            let engine = Engine::for_tests(root.0.clone());
            crate::providers::agy_auth::catalog_test_metadata(&engine, Ok(Some(stamp)));
            let (tx, mut rx) = mpsc::unbounded_channel();
            let auth = RuntimeAuth {
                engine: engine.clone(),
                stamp,
                login: crate::providers::agy_auth::Login::Primary,
                job: None,
                actor: tx,
                process: uuid::Uuid::new_v4(),
                rejected: CancellationToken::new(),
            };
            assert!(!auth.inspect(line), "{tag}: must stop process immediately");
            assert!(auth.rejected.is_cancelled());
            assert!(rx.try_recv().is_ok());
            let latch_bytes = std::fs::read_to_string(root.0.join("diagnostics").join("agy-auth-latch.json")).unwrap();
            assert!(latch_bytes.contains(r#""prompted":true"#), "{tag}: real OAuth prompt must persist prompted:true: {latch_bytes}");
        }
    }

    #[test]
    fn steer_pre_hook_short_circuits_without_spawning_engine_when_no_pending_mail() {
        let root = TempRoot::new("steer-fastpath");
        let agents = root.0.join(".agents");
        std::fs::create_dir_all(&agents).unwrap();
        let fake_exe = root.0.join("must-not-run-sentinel.exe");
        let hooks = steering_hooks(&agents, &fake_exe.to_string_lossy(), &root.0).unwrap();
        let pre_cmd = hooks["PreInvocation"][0]["command"].as_str().unwrap().to_string();
        let post_cmd = hooks["PostInvocation"][0]["command"].as_str().unwrap().to_string();
        let steer_dir = agents.join("steer");

        // No pending.json -> PreInvocation must output `{}` and exit 0 without executing `fake_exe`.
        let out = if cfg!(windows) {
            std::process::Command::new("cmd")
                .args(["/s", "/c", &pre_cmd])
                .env("ORGTREE_AGY_STEER_DIR", &steer_dir)
                .output()
                .unwrap()
        } else {
            std::process::Command::new("sh")
                .args(["-c", &pre_cmd])
                .env("ORGTREE_AGY_STEER_DIR", &steer_dir)
                .output()
                .unwrap()
        };
        assert!(out.status.success(), "pre hook failed without pending mail: stderr={}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "{}");

        // PostInvocation keeps invoking the engine so queued InterruptBoundary checks always run.
        let post_wrapper = agents.join(if cfg!(windows) { "orgtree-steer-post.cmd" } else { "orgtree-steer-post.sh" });
        let post_text = std::fs::read_to_string(&post_wrapper).unwrap();
        assert!(!post_cmd.is_empty() && post_text.contains("agy-steer post") && !post_text.contains("pending.json"),
            "PostInvocation must always invoke agy-steer post for InterruptBoundary");

        // With pending.json present, PreInvocation delegates to `fake_exe` (which fails because it is a sentinel).
        std::fs::write(steer_dir.join("pending.json"), b"{\"id\":\"m1\",\"text\":\"hi\"}").unwrap();
        let with_mail = if cfg!(windows) {
            std::process::Command::new("cmd")
                .args(["/s", "/c", &pre_cmd])
                .env("ORGTREE_AGY_STEER_DIR", &steer_dir)
                .output()
                .unwrap()
        } else {
            std::process::Command::new("sh")
                .args(["-c", &pre_cmd])
                .env("ORGTREE_AGY_STEER_DIR", &steer_dir)
                .output()
                .unwrap()
        };
        assert!(!with_mail.status.success(), "with pending.json present, PreInvocation must invoke the engine binary");
    }

    #[test]
    fn rights_policy_covers_1_5_30_tools_and_edit_off_default_deny() {
        let (root, mut spec) = super::workspace_notes_tests::fixture();
        let _clean1 = TempRoot(root);
        assert!(rights_policy(&spec).is_none(), "full-rights seat writes no rights policy");

        // Edit-off seat with granted external MCP server and web enabled.
        spec.edit = false;
        spec.servers.insert("my-ext".into(), json!({ "command": "ext" }));
        let pol = rights_policy(&spec).expect("edit-off seat has policy");
        assert_eq!(pol["version"], 2);
        for t in [
            "write_file", "edit_file", "write_to_file", "replace_file_content", "multi_replace_file_content",
            "sed_file", "notebook_edit", "generate_image", "memory_write", "memory_delete", "desktop",
            "run_command", "manage_task", "schedule", "run_workflow",
        ] {
            assert!(pol["deny"][t].is_string(), "edit-off must explicitly deny {t}");
        }
        assert!(pol["default_deny"].as_str().is_some_and(|s| s.contains("{tool}")), "edit-off must set default_deny");
        let allow: Vec<&str> = pol["allow"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
        for ok in ["read_file", "list_directory", "search_files", "view_file", "grep_search", "search_web"] {
            assert!(allow.contains(&ok), "edit-off + web-on should allow {ok}");
        }
        assert!(!allow.contains(&"exit_plan_mode"), "exit_plan_mode must not be on read-only allowlist");
        assert!(!allow.contains(&"write_file"));
        assert!(!allow.contains(&"edit_file"));
        let servers: Vec<&str> = pol["allow_mcp_servers"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
        for s in ["orgtree", "orgtree_orgtree", "my-ext", "orgtree_my-ext", "my_ext", "orgtree_my_ext"] {
            assert!(servers.contains(&s), "allow_mcp_servers missing {s}: {servers:?}");
        }
        let prefixes: Vec<&str> = pol["allow_prefixes"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
        for p in ["orgtree_", "mcp__orgtree__", "mcp_orgtree_orgtree_", "mcp_orgtree_my-ext_", "mcp_orgtree_my_ext_"] {
            assert!(prefixes.contains(&p), "allow_prefixes missing {p}: {prefixes:?}");
        }

        // Web-off + subagents-off + bash-off (edit-on) policies.
        let (root2, mut s2) = super::workspace_notes_tests::fixture();
        let _clean2 = TempRoot(root2);
        s2.web = false;
        s2.subagents = false;
        s2.bash = false;
        let pol2 = rights_policy(&s2).expect("narrowed seat has policy");
        assert!(pol2.get("default_deny").is_none(), "edit-on seat does not set default_deny");
        for t in [
            "run_command", "manage_task", "schedule", "run_workflow", "desktop",
            "search_web", "webview_browser", "search_marketplace",
            "invoke_subagent", "define_subagent", "manage_subagents", "send_message",
            "swarm", "post_message", "read_board", "swarm_wait", "swarm_manage",
        ] {
            assert!(pol2["deny"][t].is_string(), "narrowed policy missing deny for {t}");
        }
        let dpref: Vec<&str> = pol2["deny_prefixes"].as_array().unwrap().iter().filter_map(|v| v["prefix"].as_str()).collect();
        assert!(dpref.contains(&"browser_") && dpref.contains(&"webview_browser") && dpref.contains(&"swarm_"), "{dpref:?}");
    }

    #[test]
    fn rights_wrapper_fails_closed_with_exit_0_when_engine_binary_is_missing() {
        let root = TempRoot::new("rights-wrapper");
        let agents = root.0.join(".agents");
        std::fs::create_dir_all(&agents).unwrap();
        let deny_file = agents.join("orgtree-rights.json");
        std::fs::write(&deny_file, b"{}").unwrap();
        let wrapper = agents.join(if cfg!(windows) { "orgtree-rights.cmd" } else { "orgtree-rights.sh" });
        let missing = root.0.join("nonexistent-orgtree-engine-sentinel.exe");
        std::fs::write(&wrapper, rights_wrapper_body(&missing.to_string_lossy(), &deny_file)).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let out = if cfg!(windows) {
            std::process::Command::new("cmd")
                .args(["/D", "/C", &wrapper.to_string_lossy()])
                .output()
                .unwrap()
        } else {
            std::process::Command::new("sh")
                .args(["-c", &sh_quote(&wrapper.to_string_lossy())])
                .output()
                .unwrap()
        };
        assert!(out.status.success(), "wrapper must exit 0 on missing engine binary: status={:?} stderr={}",
            out.status.code(), String::from_utf8_lossy(&out.stderr));
        let parsed: Value = serde_json::from_str(String::from_utf8_lossy(&out.stdout).trim())
            .expect("wrapper stdout must be valid JSON");
        assert_eq!(parsed["decision"], "deny", "{parsed}");
        assert!(parsed["reason"].as_str().is_some_and(|r| r.starts_with("orgtree: ")), "{parsed}");
    }

    #[test]
    fn scrubbed_env_isolates_profile_and_scrubs_extra_auth_keys() {
        for key in [
            "JETSKI_OAUTH_TOKEN",
            "GOOGLE_APPLICATION_CREDENTIALS",
            "VSCODE_APPDATA",
            "VSCODE_PORTABLE",
            "gemini_api_key",
            "agy_adc_auth",
        ] {
            assert!(is_scrubbed_env_key(key), "{key} must be scrubbed");
        }
        let home = std::env::temp_dir().join("orgtree-agy-scrub-profile-test");
        let spec = AgySpec {
            exe: PathBuf::from("fake-agy"),
            cwd: PathBuf::from("."),
            model: "gemini-4-neon".into(),
            effort: None,
            conversation: None,
            identity: String::new(),
            notes_from: 0,
            servers: Map::new(),
            bash: true,
            edit: true,
            web: true,
            subagents: true,
            env: vec![],
            turn_timeout_s: 0,
            host: None,
            login: crate::providers::agy_auth::Login::Profile { id: "google-2".into(), home: home.clone() },
        };
        let env = scrubbed_env(&spec);
        let up_keys: Vec<String> = env.iter().map(|(k, _)| k.to_ascii_uppercase()).collect();
        let userprofile_hits: Vec<&(String, String)> = env.iter().filter(|(k, _)| k.eq_ignore_ascii_case("USERPROFILE")).collect();
        let appdata_hits: Vec<&(String, String)> = env.iter().filter(|(k, _)| k.eq_ignore_ascii_case("APPDATA")).collect();
        assert_eq!(userprofile_hits.len(), 1, "no duplicate case-variant USERPROFILE: {userprofile_hits:?}");
        assert_eq!(userprofile_hits[0].1, home.to_string_lossy());
        assert_eq!(appdata_hits.len(), 1, "no duplicate case-variant APPDATA: {appdata_hits:?}");
        assert_eq!(PathBuf::from(&appdata_hits[0].1), home.join("appdata").join("roaming"));
        assert!(env.iter().any(|(k, v)| k == "AGY_CLI_FORCE_FILE_TOKEN_STORAGE" && v == "true"));
        assert!(!up_keys.iter().any(|k| k == "JETSKI_OAUTH_TOKEN" || k == "VSCODE_APPDATA" || k == "VSCODE_PORTABLE"));
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("orgtree-agy-{tag}-{}", crate::util::random_hex(4)));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A shell runs a hook wrapper whose own path it would split (the data
    /// folder is "Orgtree v2") through its shell-safe private copy; a path it
    /// takes whole is used as it is.
    #[test]
    fn a_hook_under_a_spaced_folder_runs_through_a_shell() {
        use std::os::unix::fs::PermissionsExt;
        let root = tmp("hook");
        let data = root.join("Orgtree v2").join("data");
        let agents = data.join("scratch").join("org").join("ann").join(".agents");
        std::fs::create_dir_all(&agents).unwrap();
        let ran = root.join("ran.txt");
        let wrapper = agents.join("orgtree-rights.sh");
        std::fs::write(&wrapper, format!("#!/bin/sh\necho ran > {}\n", sh_quote(&ran.to_string_lossy()))).unwrap();
        std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755)).unwrap();
        let command = sh_command(&wrapper, &data).expect("a command");
        assert!(crate::bridge::shell_safe(&command) && command != wrapper.to_string_lossy(), "{command}");
        assert_eq!(std::fs::metadata(&command).unwrap().permissions().mode() & 0o777, 0o700);
        assert!(std::process::Command::new("sh").args(["-c", &command]).status().unwrap().success());
        assert_eq!(std::fs::read_to_string(&ran).unwrap().trim(), "ran");
        let plain = root.join("plain.sh");
        std::fs::write(&plain, "#!/bin/sh\n").unwrap();
        assert_eq!(sh_command(&plain, &data).unwrap(), plain.to_string_lossy());
        let _ = std::fs::remove_file(&command);
        let _ = std::fs::remove_dir(Path::new(&command).parent().unwrap());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A quoted word reaches the command whole, quotes and `$` inside it too.
    #[test]
    fn sh_quote_keeps_one_word() {
        let s = "it's a folder/with $HOME and `x`";
        let out = std::process::Command::new("sh").args(["-c", &format!("printf %s {}", sh_quote(s))]).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&out.stdout), s);
    }
}
