//! Antigravity ACP (`agy acp`) driver on top of the shared `runtime/acp.rs`
//! JSON-RPC transport.
//!
//! One `agy acp` process per agent, holding one session, started without
//! `--process-per-session`. Follows the measured Antigravity CLI 1.5.30 wire
//! contract (`agy-acp-probe-handoff.md`):
//! - Minimum CLI version `MIN_AGY_ACP_VERSION = (1, 5, 30)` + `initialize`
//!   handshake gate (`protocolVersion == 1`, `agentInfo.name == "Antigravity ACP Server"`,
//!   `sessionCapabilities` contains `resume` and `close`).
//! - Orgtree + granted MCP servers are attached via `mcpServers` in `session/new`,
//!   `session/resume`, and `session/load` (lazy mode, no duplicate workspace plugin).
//! - Full-rights seats pass `--dangerously-skip-permissions`; narrowed seats omit
//!   it and enforce rights at BOTH the v2 PreToolUse hook and the
//!   `session/request_permission` backstop (`bridge::AgyRightsPolicy`).
//! - Mid-turn steering sends a second `session/prompt` strictly one-at-a-time;
//!   the immediate non-error, non-cancelled answer to the older prompt is the
//!   Rule 2 delivery receipt.
//! - `authenticate` and `session/list` are NEVER called. `available_commands_update`
//!   and `_meta.antigravity.tier` are never logged.

use std::future::Future;
use std::path::Path;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{anyhow, ensure, Result};
use serde_json::{json, Map, Value};
use tokio::sync::{mpsc, oneshot, watch};
use tokio_util::sync::CancellationToken;

use crate::bridge::AgyRightsPolicy;
use crate::engine::Engine;
use crate::providers::agy_auth::{self, Stamp};
use crate::providers::catalog;
use crate::runtime::acp;
use crate::runtime::agy::{self, AgySpec};
use crate::runtime::{AgentMsg, AgentTx, Caller, Post};
use crate::util::gist;

/// Minimum Antigravity CLI version admitted to the ACP driver (USER mb1692e8efe19).
pub const MIN_AGY_ACP_VERSION: (u64, u64, u64) = (1, 5, 30);

/// Canonical sign-in refusal string matching `runtime/agy.rs` and `recovery.rs`.
pub const AUTH_REFUSED_MSG: &str = "Antigravity sign-in required; background authentication stopped";

const DEFAULT_CANCEL_GRACE: Duration = Duration::from_secs(10);
const MCP_OBSERVE_WAIT: Duration = Duration::from_secs(5);
const MCP_OBSERVE_SETTLE: Duration = Duration::from_millis(50);

/// Handshake capabilities negotiated with `agy acp`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Capabilities {
    pub version: String,
    pub load_session: bool,
    pub image: bool,
    pub audio: bool,
}

/// Parsed view of ACP `configOptions` returned by `session/new`, `session/resume`,
/// `session/load`, `session/set_config_option`, and `config_option_update`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ConfigSnapshot {
    pub current_model: Option<String>,
    pub current_effort: Option<String>,
    pub has_thought_level: bool,
    pub offered_efforts: Vec<String>,
    pub offered_models: Vec<String>,
}

/// Outcome of a completed Antigravity ACP turn once all prompts have settled.
#[derive(Clone, Debug)]
pub struct TurnOutcome {
    pub stop_reason: String,
    pub prompt_usages: Vec<Value>,
}

/// Typed events emitted from an `AgyAcpProc` session worker to the owning actor.
/// Never logged via `Debug` (frames/tool inputs/thoughts are private).
pub enum SessionEvent {
    /// A `session/update` notification during an active turn (`available_commands_update`
    /// and benign control updates are already filtered out).
    Update { turn: String, update: Value },
    /// Positive Rule 2 delivery receipt for steering batch `steer_id`.
    SteerAccepted { turn: String, steer_id: String, older_usage: Option<Value> },
    /// Rule 3 refusal: steering prompt answered with a JSON-RPC error or was
    /// rejected before reaching the wire.
    SteerRefused { turn: String, steer_id: String, reason: String },
    /// Rule 1: every prompt of `turn` has settled.
    TurnFinished {
        turn: String,
        result: Result<TurnOutcome>,
        ambiguous_steer: Option<String>,
    },
    /// Backstop `session/request_permission` rejected a tool call on a narrowed seat.
    PermissionDenied { tool: String, arg: Value, reason: String },
    /// One or more content/tool updates arrived while no turn was running.
    UnsolicitedUpdate { count: u64, kind: String },
    /// Interactive sign-in prompt or auth refusal detected mid-session.
    AuthRefused { reason: String },
    /// Process / JSON-RPC transport stream ended.
    Ended(String),
}

/// Classification of `AgyAcpProc::spawn` and in-place `select_model_and_effort` failures.
pub enum SpawnError {
    /// ACP could not carry this launch; caller increments the 3-failure latch,
    /// emits one notice, and falls back to `stream-json`.
    Fallback(String),
    /// Hard error that must NOT fall back silently (auth refusal, model pin
    /// refusal, hook installation failure, or `PlacementPending`).
    Fatal(anyhow::Error),
}

enum WorkerCmd {
    StartPrompt {
        turn: String,
        blocks: Vec<Value>,
        fallback_text: String,
        has_media: bool,
    },
    Steer {
        turn: String,
        steer_id: String,
        text: String,
        media: Vec<Value>,
        reply: oneshot::Sender<Result<()>>,
    },
}

/// Parse a semantic version triple `(major, minor, patch)` from CLI version
/// strings such as `"1.5.30"`, `"v1.5.30"`, `"agy 1.5.30 (dev)"`, or `"1.5.30-rc.1"`.
#[nolog]
pub fn parse_semver(raw: &str) -> Option<(u64, u64, u64)> {
    for token in raw.split_whitespace() {
        let trimmed = token.trim_start_matches(['v', 'V']);
        let core = trimmed.split(['-', '+', '(', ')']).next().unwrap_or("");
        let mut parts = core.split('.');
        let (Some(a), Some(b), Some(c)) = (parts.next(), parts.next(), parts.next()) else {
            continue;
        };
        if let (Ok(major), Ok(minor), Ok(patch)) = (a.parse::<u64>(), b.parse::<u64>(), c.parse::<u64>()) {
            return Some((major, minor, patch));
        }
    }
    None
}

/// Whether `raw` meets `MIN_AGY_ACP_VERSION`.
#[nolog]
pub fn version_eligible(raw: &str) -> bool {
    parse_semver(raw).is_some_and(|v| v >= MIN_AGY_ACP_VERSION)
}

/// Installed Antigravity CLI version for ACP eligibility checks.
/// In rig mode, skips the mtime/size cache so per-proof `agy-auth.json`
/// `"version"` overrides take effect immediately.
#[nolog]
pub async fn installed_version(engine: &Engine, exe: &Path) -> Option<String> {
    if crate::rig::active() {
        agy_auth::version(exe).await
    } else {
        agy_auth::version_cached(engine, exe).await
    }
}

/// Effective Antigravity transport (`"acp"` or `"stream-json"`) for a seat.
/// Claude-family tiers on Antigravity stay pinned to `"stream-json"` until a
/// separate canary is approved (`m2a3ea7cfc5d2` #2b).
#[nolog]
pub fn effective_transport(engine: &Engine, tier: &str, extra: &Value) -> &'static str {
    effective_transport_for_in(&engine.catalog, &engine.settings, tier, extra)
}

#[nolog]
pub fn effective_transport_for_in(
    cat: &catalog::Catalog,
    settings: &crate::settings::AppSettings,
    tier: &str,
    extra: &Value,
) -> &'static str {
    if cat.antigravity_claude(tier) {
        return "stream-json";
    }
    match extra.get("antigravity_transport").and_then(Value::as_str) {
        Some("acp") => "acp",
        Some("stream-json") => "stream-json",
        _ => settings.antigravity_transport(),
    }
}

#[cfg(test)]
#[nolog]
pub fn effective_transport_for(settings: &crate::settings::AppSettings, tier: &str, extra: &Value) -> &'static str {
    effective_transport_for_in(catalog::shipped(), settings, tier, extra)
}

/// Whether a Google seat is eligible for native `/compact` via Antigravity ACP
/// (effective transport is `"acp"` and installed CLI meets `MIN_AGY_ACP_VERSION`).
#[nolog]
pub async fn compaction_eligible(engine: &Engine, tier: &str, extra: &Value) -> bool {
    if effective_transport(engine, tier, extra) != "acp" {
        return false;
    }
    let exe = match engine.providers.agy_path() {
        Some(p) => p,
        None => match tokio::task::spawn_blocking(crate::providers::locate_agy).await.ok().flatten() {
            Some((p, _)) => p,
            None => return false,
        },
    };
    installed_version(engine, &exe).await.is_some_and(|v| version_eligible(&v))
}

/// Grace period after `session/cancel` before escalating to `stop_gracefully`
/// with a durable `codex_kills` record.
#[nolog]
pub fn cancel_grace() -> Duration {
    if crate::rig::active() {
        if let Some(ms) = std::env::var("ORGTREE_RIG_AGY_ACP_CANCEL_GRACE_MS")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
        {
            return Duration::from_millis(ms.clamp(100, 30_000));
        }
    }
    DEFAULT_CANCEL_GRACE
}

/// Whether an error text indicates Antigravity authentication is required.
#[nolog]
pub fn is_auth_error(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.contains("auth_required")
        || lower.contains("authentication required")
        || lower.contains("sign-in required")
        || lower.contains("not authenticated")
        || lower.contains("unauthenticated")
        || agy_auth::auth_prompt(text.as_bytes())
}

/// Validate the ACP `initialize` response against the measured 1.5.30 contract.
#[nolog]
pub fn compatible(init: &Value) -> Result<Capabilities> {
    ensure!(init["protocolVersion"] == 1, "Antigravity ACP did not negotiate protocolVersion 1");
    let name = init.pointer("/agentInfo/name").and_then(Value::as_str).unwrap_or("");
    ensure!(name == "Antigravity ACP Server", "unexpected ACP server name '{name}'");
    let version = init
        .pointer("/agentInfo/version")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| anyhow!("Antigravity ACP initialize response omitted agentInfo.version"))?;
    ensure!(
        version_eligible(version),
        "Antigravity CLI {version} is below minimum ACP version {}.{}.{}",
        MIN_AGY_ACP_VERSION.0,
        MIN_AGY_ACP_VERSION.1,
        MIN_AGY_ACP_VERSION.2
    );
    let caps = &init["agentCapabilities"];
    let sess = caps
        .get("sessionCapabilities")
        .or_else(|| caps.get("session_capabilities"))
        .and_then(Value::as_object)
        .ok_or_else(|| anyhow!("Antigravity ACP initialize response omitted sessionCapabilities"))?;
    let has_cap = |k: &str| sess.get(k).is_some_and(|v| !v.is_null() && *v != json!(false));
    ensure!(has_cap("resume"), "Antigravity ACP does not advertise sessionCapabilities.resume");
    ensure!(has_cap("close"), "Antigravity ACP does not advertise sessionCapabilities.close");
    let load_session = caps["loadSession"] == true || caps["load_session"] == true;
    let image = caps.pointer("/promptCapabilities/image") == Some(&json!(true))
        || caps.pointer("/prompt_capabilities/image") == Some(&json!(true));
    let audio = caps.pointer("/promptCapabilities/audio") == Some(&json!(true))
        || caps.pointer("/prompt_capabilities/audio") == Some(&json!(true));
    Ok(Capabilities {
        version: version.to_string(),
        load_session,
        image,
        audio,
    })
}

/// Parse ACP `configOptions` from either a wrapper object `{"configOptions":[...]}`
/// or a bare JSON array.
#[nolog]
pub fn parse_config_options(val: &Value) -> ConfigSnapshot {
    let arr = val
        .get("configOptions")
        .and_then(Value::as_array)
        .or_else(|| val.as_array());
    let mut snap = ConfigSnapshot::default();
    let Some(items) = arr else {
        return snap;
    };
    for opt in items {
        let id = opt["id"].as_str().unwrap_or("");
        let cur = opt["currentValue"].as_str().map(str::to_string);
        let values: Vec<String> = opt["options"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|o| o["value"].as_str().map(str::to_string))
            .collect();
        match id {
            "model" => {
                snap.current_model = cur;
                snap.offered_models = values;
            }
            "thought_level" => {
                snap.has_thought_level = true;
                snap.current_effort = cur;
                snap.offered_efforts = values;
            }
            _ => {}
        }
    }
    snap
}

/// Build the `mcpServers` array passed to `session/new`, `session/resume`, and
/// `session/load`. Always attaches Orgtree's `mcp-bridge` first (lazy mode) and
/// translates granted external stdio/HTTP MCP servers.
#[nolog]
pub fn mcp_servers_param(pipe: &str, granted: &Map<String, Value>) -> Result<Vec<Value>> {
    let exe = std::env::current_exe()?.to_string_lossy().to_string();
    let mut out = vec![json!({
        "name": "orgtree",
        "command": exe,
        "args": ["mcp-bridge", "--pipe", pipe],
        "env": []
    })];
    for (name, srv) in granted {
        if name == "orgtree" {
            continue;
        }
        if let Some(command) = srv["command"].as_str() {
            let args: Vec<Value> = srv["args"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|v| v.is_string())
                .cloned()
                .collect();
            let env = kv_pairs(srv.get("env"));
            out.push(json!({
                "name": name,
                "command": command,
                "args": args,
                "env": env
            }));
        } else if let Some(url) = srv["url"].as_str() {
            let headers = kv_pairs(srv.get("headers"));
            out.push(json!({
                "name": name,
                "type": "http",
                "url": url,
                "headers": headers
            }));
        }
    }
    Ok(out)
}

#[nolog]
fn kv_pairs(v: Option<&Value>) -> Vec<Value> {
    match v {
        Some(Value::Array(arr)) => arr
            .iter()
            .filter(|e| e["name"].is_string() && e["value"].is_string())
            .cloned()
            .collect(),
        Some(Value::Object(obj)) => obj
            .iter()
            .filter_map(|(k, v)| v.as_str().map(|s| json!({ "name": k, "value": s })))
            .collect(),
        _ => Vec::new(),
    }
}

/// Backstop evaluator for `session/request_permission` on narrowed seats.
/// Reuses `bridge::AgyRightsPolicy` plus ACP `toolCall.kind` fallback and picks
/// only `allow_once` / `reject_once` options.
#[derive(Clone)]
struct AgyAcpApproval {
    narrowed: bool,
    bash: bool,
    edit: bool,
    policy: Option<Arc<AgyRightsPolicy>>,
    actor: AgentTx,
    process: Arc<Mutex<Option<uuid::Uuid>>>,
}

#[nolog]
impl AgyAcpApproval {
    fn answer(&self, method: &str, params: &Value) -> Result<Value> {
        ensure!(method == "session/request_permission", "unsupported ACP client method");
        let options = params["options"].as_array().map(Vec::as_slice).unwrap_or_default();
        let allow_id = options
            .iter()
            .find(|o| o["kind"].as_str() == Some("allow_once"))
            .and_then(|o| o["optionId"].as_str());
        let reject_id = options
            .iter()
            .find(|o| o["kind"].as_str() == Some("reject_once"))
            .and_then(|o| o["optionId"].as_str());
        let select = |id: Option<&str>| match id {
            Some(oid) => json!({ "outcome": { "outcome": "selected", "optionId": oid } }),
            None => json!({ "outcome": { "outcome": "cancelled" } }),
        };

        if !self.narrowed {
            return match allow_id {
                Some(_) => Ok(select(allow_id)),
                None => Ok(select(reject_id)),
            };
        }

        let verdict = self.evaluate_narrowed(params);
        match verdict {
            Ok(()) => match allow_id {
                Some(_) => Ok(select(allow_id)),
                None => Ok(select(reject_id)),
            },
            Err((tool, arg, reason)) => {
                if let Some(pid) = *self.process.lock().unwrap() {
                    let _ = self.actor.post(AgentMsg::AgyAcp(
                        pid,
                        SessionEvent::PermissionDenied { tool, arg, reason },
                    ));
                }
                Ok(select(reject_id))
            }
        }
    }

    fn evaluate_narrowed(&self, params: &Value) -> std::result::Result<(), (String, Value, String)> {
        let tc = &params["toolCall"];
        let raw_name = tc["name"].as_str().map(str::trim).filter(|s| !s.is_empty());
        let kind = tc["kind"].as_str().unwrap_or("");
        let raw_input = tc
            .get("rawInput")
            .filter(|v| !v.is_null())
            .or_else(|| tc.get("args"))
            .cloned()
            .unwrap_or_else(|| json!({}));
        let display_tool = raw_name
            .map(|n| agy::resolve_agy_tool_call(Some(n), &raw_input, None).0)
            .unwrap_or_else(|| agy::UNNAMED_TOOL.to_string());

        // 1. Evaluate the exact shared v2 PreToolUse rights policy first so
        //    allowed MCP calls (e.g. call_mcp_tool ServerName=orgtree whose
        //    ACP kind may be "execute") and specific capability refusal reasons
        //    match PreToolUse identically.
        let Some(policy) = &self.policy else {
            return Err((
                display_tool,
                raw_input,
                "narrowed Antigravity ACP seat has no rights policy loaded — refusing call".into(),
            ));
        };
        let Some(name) = raw_name else {
            return Err((
                display_tool,
                raw_input,
                "permission request omitted tool name on a narrowed seat — refusing call".into(),
            ));
        };
        if let Err(reason) = policy.check(Some(name), params) {
            return Err((display_tool, raw_input, reason));
        }

        // 2. Kind-based defense-in-depth for non-MCP tools whose names might
        //    not appear in a bash-off/edit-off explicit deny list.
        let is_mcp_call = matches!(name, "call_mcp_tool" | "list_resources" | "read_resource")
            || name.starts_with("orgtree_")
            || name.starts_with("mcp__")
            || name.starts_with("mcp_");
        if !is_mcp_call {
            if !self.bash && kind == "execute" {
                return Err((
                    display_tool,
                    raw_input,
                    "this agent has no shell rights (bash is off in its orgtree scope) — do not retry the command".into(),
                ));
            }
            if !self.edit && matches!(kind, "edit" | "delete" | "execute") {
                return Err((
                    display_tool,
                    raw_input,
                    "this agent has no file-editing rights (edit is off in its orgtree scope, or it is on a plan-mode seat) — do not retry the write".into(),
                ));
            }
        }
        Ok(())
    }
}

/// Per-turn Antigravity ACP usage accumulator:
/// - Tracks `usage_update.used` and `.size` for live occupancy and the 230k reset.
/// - Computes per-call pricing bands from successive `turnUsage` diffs, resetting
///   on any counter decrease or `SteerAccepted`.
/// - Finalizes exact turn totals from the sum of answered prompts' `usage`
///   objects (Handoff §4.6: `outputTokens` ALREADY includes `thoughtTokens`).
#[derive(Clone, Debug, Default)]
pub struct AgyAcpUsage {
    last_turn_usage: Option<(i64, i64, i64, i64)>,
    delta_input: i64,
    delta_cached_read: i64,
    delta_cached_write: i64,
    delta_output: i64,
    band_cost: f64,
    pub last_used: Option<i64>,
    pub max_used: i64,
    pub context_window: Option<i64>,
    pub total_thought_tokens: i64,
}

#[nolog]
impl AgyAcpUsage {
    /// Observe one `usage_update` frame using the active catalog. Returns `(used, size)` if present.
    pub fn observe_update_with(&mut self, cat: &catalog::Catalog, update: &Value, model: &str, priced: bool) -> (Option<i64>, Option<i64>) {
        let used = update["used"].as_i64().filter(|n| *n >= 0);
        let size = update["size"].as_i64().filter(|n| *n > 0);
        if let Some(u) = used {
            self.last_used = Some(u);
            if u > self.max_used {
                self.max_used = u;
            }
        }
        if let Some(s) = size {
            self.context_window = Some(s);
        }
        if let Some(tu) = update.pointer("/_meta/antigravity/turnUsage").filter(|v| v.is_object()) {
            let inp = tu["inputTokens"].as_i64().unwrap_or(0).max(0);
            let cr = tu["cachedReadTokens"].as_i64().unwrap_or(0).max(0);
            let cw = tu["cachedWriteTokens"].as_i64().unwrap_or(0).max(0);
            let out = tu["outputTokens"].as_i64().unwrap_or(0).max(0);
            let (di, dcr, dcw, dout) = match self.last_turn_usage {
                Some((pi, pcr, pcw, pout)) if inp >= pi && cr >= pcr && cw >= pcw && out >= pout => {
                    (inp - pi, cr - pcr, cw - pcw, out - pout)
                }
                _ => (inp, cr, cw, out),
            };
            self.last_turn_usage = Some((inp, cr, cw, out));
            self.delta_input += di;
            self.delta_cached_read += dcr;
            self.delta_cached_write += dcw;
            self.delta_output += dout;
            if priced && (di > 0 || dcr > 0 || dcw > 0 || dout > 0) {
                let band = used.unwrap_or(di + dcr + dcw);
                self.band_cost += agy::request_cost_in_band_with(cat, model, di + dcw, dcr, dout, band);
            }
        }
        (used, size)
    }

    #[cfg(test)]
    pub fn observe_update(&mut self, update: &Value, model: &str, priced: bool) -> (Option<i64>, Option<i64>) {
        self.observe_update_with(catalog::shipped(), update, model, priced)
    }

    /// Steering takeover restarts CLI `turnUsage` from zero (Handoff §4.6).
    pub fn on_steer_accepted(&mut self) {
        self.last_turn_usage = None;
    }

    /// Snapshot current turn usage for live context / mid-turn crash fallback.
    pub fn current_value(&self) -> Value {
        let mut obj = json!({
            "input": self.delta_input,
            "cached": self.delta_cached_read,
            "cache_write": self.delta_cached_write,
            "output": self.delta_output,
            "cost": self.band_cost,
        });
        if let Some(u) = self.last_used {
            obj["last_prompt"] = json!(u);
        }
        if let Some(w) = self.context_window {
            obj["context_window"] = json!(w);
        }
        obj
    }

    /// Finalize turn usage from the exact sum of answered prompts' `usage` objects
    /// plus any per-call band pricing already computed from `turnUsage` diffs, using the active catalog.
    pub fn finalize_with(&mut self, cat: &catalog::Catalog, prompt_usages: &[Value], model: &str, priced: bool) -> Value {
        let mut sum_i = 0i64;
        let mut sum_cr = 0i64;
        let mut sum_cw = 0i64;
        let mut sum_out = 0i64;
        let mut sum_thought = 0i64;
        let mut saw_prompt_usage = false;
        for u in prompt_usages {
            if !u.is_object() {
                continue;
            }
            saw_prompt_usage = true;
            sum_i += u["inputTokens"].as_i64().unwrap_or(0).max(0);
            sum_cr += u["cachedReadTokens"].as_i64().unwrap_or(0).max(0);
            sum_cw += u["cachedWriteTokens"].as_i64().unwrap_or(0).max(0);
            sum_out += u["outputTokens"].as_i64().unwrap_or(0).max(0);
            sum_thought += u["thoughtTokens"].as_i64().unwrap_or(0).max(0);
        }
        self.total_thought_tokens = sum_thought;
        let (inp, cr, cw, out, cost) = if saw_prompt_usage && (sum_i > 0 || sum_cr > 0 || sum_cw > 0 || sum_out > 0) {
            let rem_i = (sum_i - self.delta_input).max(0);
            let rem_cr = (sum_cr - self.delta_cached_read).max(0);
            let rem_cw = (sum_cw - self.delta_cached_write).max(0);
            let rem_out = (sum_out - self.delta_output).max(0);
            let total_cost = if priced {
                let extra = if rem_i > 0 || rem_cr > 0 || rem_cw > 0 || rem_out > 0 {
                    let band = self.max_used.max(sum_i + sum_cr + sum_cw);
                    agy::request_cost_in_band_with(cat, model, rem_i + rem_cw, rem_cr, rem_out, band)
                } else {
                    0.0
                };
                self.band_cost + extra
            } else {
                0.0
            };
            (sum_i, sum_cr, sum_cw, sum_out, total_cost)
        } else {
            (
                self.delta_input,
                self.delta_cached_read,
                self.delta_cached_write,
                self.delta_output,
                if priced { self.band_cost } else { 0.0 },
            )
        };
        let mut obj = json!({
            "input": inp,
            "cached": cr,
            "cache_write": cw,
            "output": out,
            "cost": cost,
        });
        if let Some(u) = self.last_used {
            obj["last_prompt"] = json!(u);
        } else if inp + cr + cw > 0 {
            obj["last_prompt"] = json!(inp + cr + cw);
        }
        if let Some(w) = self.context_window {
            obj["context_window"] = json!(w);
        }
        obj
    }

    #[cfg(test)]
    pub fn finalize(&mut self, prompt_usages: &[Value], model: &str, priced: bool) -> Value {
        self.finalize_with(catalog::shipped(), prompt_usages, model, priced)
    }
}

/// Live `agy acp` process owned by an agent actor.
pub struct AgyAcpProc {
    pub process: uuid::Uuid,
    pub pid: u32,
    pub session_id: String,
    pub lost_session: bool,
    pub resumed: bool,
    pub model: String,
    pub effort: Option<String>,
    pub auth_stamp: Stamp,
    pub primary: bool,
    pub caps: Capabilities,
    pub mcp_observed: bool,
    offered_efforts: Arc<Mutex<Vec<String>>>,
    inner: acp::Process,
    pipe: CancellationToken,
    active: Arc<AtomicBool>,
    commands: mpsc::Sender<WorkerCmd>,
    worker: Option<tokio::task::JoinHandle<()>>,
}

/// CLI arguments passed to `agy acp`: primary launches keep the exact existing
/// argv, while isolated secondary profiles additionally pass `--app-data-dir
/// antigravity-cli --gemini-dir <home>/.gemini`.
#[nolog]
pub(crate) fn acp_cli_args(spec: &AgySpec, narrowed: bool) -> Vec<String> {
    let cwd_str = spec.cwd.to_string_lossy().to_string();
    let mut args = vec!["acp".to_string(), "--add-dir".to_string(), cwd_str];
    if let crate::providers::agy_auth::Login::Profile { home, .. } = &spec.login {
        args.push("--app-data-dir".to_string());
        args.push("antigravity-cli".to_string());
        args.push("--gemini-dir".to_string());
        args.push(home.join(".gemini").to_string_lossy().to_string());
    }
    if !narrowed {
        args.push("--dangerously-skip-permissions".to_string());
    }
    args
}

#[nolog]
impl AgyAcpProc {
    pub async fn spawn(
        engine: Arc<Engine>,
        spec: AgySpec,
        caller: Caller,
        actor: AgentTx,
        auth_stamp: Stamp,
    ) -> std::result::Result<Self, SpawnError> {
        // 1. CLI version pre-gate (>= 1.5.30).
        let ver = installed_version(&engine, &spec.exe).await;
        match ver.as_deref() {
            Some(v) if version_eligible(v) => {}
            Some(v) => {
                return Err(SpawnError::Fallback(format!(
                    "Antigravity CLI {v} is below minimum ACP version {}.{}.{}",
                    MIN_AGY_ACP_VERSION.0, MIN_AGY_ACP_VERSION.1, MIN_AGY_ACP_VERSION.2
                )));
            }
            None => {
                return Err(SpawnError::Fallback(
                    "Antigravity CLI version could not be read for ACP gate".into(),
                ));
            }
        }

        // 2. Write ACP workspace files (identity rules + v2 rights hook when
        //    narrowed; omit & remove stale workspace MCP plugin and steering hooks).
        //    Hook installation failure on a narrowed seat is fatal, never a silent fallback.
        agy::write_workspace_acp(&spec, &engine.cfg.data_root).map_err(SpawnError::Fatal)?;

        // 3. Parse shared v2 rights policy for the `session/request_permission` backstop.
        let narrowed = !(spec.bash && spec.edit && spec.web && spec.subagents);
        let rights_policy = match agy::rights_policy(&spec) {
            Some(doc) => Some(Arc::new(
                AgyRightsPolicy::parse_value(&doc)
                    .map_err(|e| SpawnError::Fatal(anyhow!("invalid Antigravity ACP rights policy: {e}")))?,
            )),
            None => None,
        };

        // 4. Start the Orgtree MCP bridge pipe with Antigravity's bounded tool timeout
        //    and readiness watch channel.
        let pipe = CancellationToken::new();
        let startup_pipe = pipe.clone().drop_guard();
        let (ready_tx, ready_rx) = watch::channel(false);
        let pipe_name = crate::bridge::serve_observed_with_timeout(
            engine.clone(),
            caller.clone(),
            pipe.clone(),
            Some(ready_tx),
            crate::tools::defs::MailShape::Flat,
            Some(agy::mcp_tool_timeout()),
        )
        .map_err(|e| SpawnError::Fallback(format!("Orgtree MCP bridge could not start: {e:#}")))?;
        let mcp_servers = mcp_servers_param(&pipe_name, &spec.servers)
            .map_err(|e| SpawnError::Fallback(format!("MCP server configuration for ACP failed: {e:#}")))?;

        // 5. Build scrubbed environment and CLI args.
        if let crate::providers::agy_auth::Login::Profile { home, .. } = &spec.login {
            if home.is_dir() {
                agy_auth::ensure_profile_dirs(home);
            }
        }
        let env = agy::scrubbed_env(&spec);
        let cwd_str = spec.cwd.to_string_lossy().to_string();
        let args = acp_cli_args(&spec, narrowed);
        let who = format!("agent {} (#{})", caller.name, caller.agent_id);
        let host = spec.host.map(|session| (engine.clone(), caller.agent_id, session));
        let process_slot: Arc<Mutex<Option<uuid::Uuid>>> = Arc::new(Mutex::new(None));

        let approval_handler = AgyAcpApproval {
            narrowed,
            bash: spec.bash,
            edit: spec.edit,
            policy: rights_policy,
            actor: actor.clone(),
            process: process_slot.clone(),
        };

        // Auth guards for stderr and non-JSON stdout.
        let auth_rejected = CancellationToken::new();
        let stderr_obs: acp::StderrObserver = {
            let engine = engine.clone();
            let login = spec.login.clone();
            let rej = auth_rejected.clone();
            let who = who.clone();
            Arc::new(move |bytes, complete| {
                if agy_auth::auth_prompt(bytes) {
                    if !rej.is_cancelled() {
                        rej.cancel();
                        let _ = agy_auth::handle_runtime_auth_output(&engine, &login, auth_stamp, bytes);
                        agy_auth::spawn_wake_if_newly_held(&engine, &login);
                    }
                    return Some(AUTH_REFUSED_MSG.to_string());
                }
                if complete && !bytes.is_empty() {
                    let s = String::from_utf8_lossy(bytes);
                    let trimmed = s.trim();
                    if !trimmed.is_empty() {
                        tracing::info!(who = %who, stderr = %gist(trimmed, 300), "Antigravity ACP stderr");
                    }
                }
                None
            })
        };
        let non_json_obs: acp::NonJsonInspector = {
            let engine = engine.clone();
            let login = spec.login.clone();
            let rej = auth_rejected.clone();
            Arc::new(move |bytes| {
                if agy_auth::auth_prompt(bytes) {
                    if !rej.is_cancelled() {
                        rej.cancel();
                        let _ = agy_auth::handle_runtime_auth_output(&engine, &login, auth_stamp, bytes);
                        agy_auth::spawn_wake_if_newly_held(&engine, &login);
                    }
                    return Some(AUTH_REFUSED_MSG.to_string());
                }
                None
            })
        };

        let acp_spec = acp::Spec {
            exe: spec.exe.clone(),
            args,
            cwd: spec.cwd.clone(),
            env,
            who,
            approval: Arc::new(move |method, params| approval_handler.answer(method, params)),
            host,
            error_detail: true,
            probe_label: "agy_acp",
            on_stderr: Some(stderr_obs),
            on_non_json: Some(non_json_obs),
        };

        let (mut inner, events) = match acp::Process::spawn(acp_spec).await {
            Ok(pair) => pair,
            Err(e) => {
                pipe.cancel();
                if e.is::<crate::runtime::session_host::PlacementPending>() {
                    return Err(SpawnError::Fatal(e));
                }
                return Err(SpawnError::Fallback(format!("could not start `agy acp`: {e:#}")));
            }
        };
        *process_slot.lock().unwrap() = Some(inner.process);

        // 6. Initialize handshake, open/resume/load session, wait for MCP bridge,
        //    and pin model + thought_level.
        let init_res: std::result::Result<(Capabilities, String, bool, bool, ConfigSnapshot), SpawnError> = async {
            let init = inner
                .client
                .request(
                    "initialize",
                    json!({
                        "protocolVersion": 1,
                        "clientCapabilities": {},
                        "clientInfo": { "name": "Orgtree", "version": env!("CARGO_PKG_VERSION") }
                    }),
                    Duration::from_secs(30),
                )
                .await
                .map_err(|e| classify_startup_err(&engine, &spec.login, auth_stamp, &auth_rejected, "initialize", e))?;
            if auth_rejected.is_cancelled() {
                return Err(SpawnError::Fatal(anyhow!(AUTH_REFUSED_MSG)));
            }
            let caps = compatible(&init).map_err(|e| SpawnError::Fallback(format!("{e:#}")))?;

            let mut lost_session = false;
            let mut resumed = false;
            let (session_id, open_resp) = if let Some(prev_sid) = spec.conversation.as_deref() {
                match inner
                    .client
                    .request(
                        "session/resume",
                        json!({ "sessionId": prev_sid, "cwd": cwd_str, "mcpServers": mcp_servers }),
                        Duration::from_secs(30),
                    )
                    .await
                {
                    Ok(resp) => {
                        resumed = true;
                        (prev_sid.to_string(), resp)
                    }
                    Err(resume_err) => {
                        if let SpawnError::Fatal(f) = classify_startup_err(
                            &engine, &spec.login, auth_stamp, &auth_rejected, "session/resume", resume_err,
                        ) {
                            return Err(SpawnError::Fatal(f));
                        }
                        // Fallback 1: session/load (replay is suppressed by transport).
                        let loaded = if caps.load_session {
                            match inner
                                .client
                                .request(
                                    "session/load",
                                    json!({ "sessionId": prev_sid, "cwd": cwd_str, "mcpServers": mcp_servers }),
                                    Duration::from_secs(30),
                                )
                                .await
                            {
                                Ok(resp) => Some(resp),
                                Err(load_err) => {
                                    if let SpawnError::Fatal(f) = classify_startup_err(
                                        &engine, &spec.login, auth_stamp, &auth_rejected, "session/load", load_err,
                                    ) {
                                        return Err(SpawnError::Fatal(f));
                                    }
                                    None
                                }
                            }
                        } else {
                            None
                        };
                        if let Some(resp) = loaded {
                            resumed = true;
                            (prev_sid.to_string(), resp)
                        } else {
                            // Fallback 2: session/new + handoff note.
                            lost_session = true;
                            let resp = inner
                                .client
                                .request(
                                    "session/new",
                                    json!({ "cwd": cwd_str, "mcpServers": mcp_servers }),
                                    Duration::from_secs(30),
                                )
                                .await
                                .map_err(|e| classify_startup_err(&engine, &spec.login, auth_stamp, &auth_rejected, "session/new", e))?;
                            let sid = resp["sessionId"]
                                .as_str()
                                .filter(|s| !s.is_empty())
                                .ok_or_else(|| SpawnError::Fallback("Antigravity ACP session/new returned no sessionId".into()))?
                                .to_string();
                            (sid, resp)
                        }
                    }
                }
            } else {
                let resp = inner
                    .client
                    .request(
                        "session/new",
                        json!({ "cwd": cwd_str, "mcpServers": mcp_servers }),
                        Duration::from_secs(30),
                    )
                    .await
                    .map_err(|e| classify_startup_err(&engine, &spec.login, auth_stamp, &auth_rejected, "session/new", e))?;
                let sid = resp["sessionId"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| SpawnError::Fallback("Antigravity ACP session/new returned no sessionId".into()))?
                    .to_string();
                (sid, resp)
            };

            if auth_rejected.is_cancelled() {
                return Err(SpawnError::Fatal(anyhow!(AUTH_REFUSED_MSG)));
            }

            // Wait for Orgtree's MCP bridge to observe initialize + tools/list.
            let mcp_observed = wait_for_tools(ready_rx, MCP_OBSERVE_WAIT, MCP_OBSERVE_SETTLE).await;
            if !mcp_observed {
                return Err(SpawnError::Fallback(
                    "the Orgtree MCP bridge could not be attached or did not list its tools".into(),
                ));
            }

            // Select model first, then thought_level (every session/new|resume|load resets
            // model & thought_level to CLI defaults). Verify model pin via readback.
            let snap = select_model_and_effort_rpc(
                &inner.client,
                &session_id,
                &spec.model,
                spec.effort.as_deref(),
                Some(&open_resp),
            )
            .await?;

            Ok((caps, session_id, lost_session, resumed, snap))
        }
        .await;

        let (caps, session_id, lost_session, resumed, snap) = match init_res {
            Ok(v) => v,
            Err(e) => {
                let why = match &e {
                    SpawnError::Fallback(r) => format!("Antigravity ACP startup fallback: {}", gist(r, 120)),
                    SpawnError::Fatal(err) => format!("Antigravity ACP startup failed: {}", gist(&format!("{err:#}"), 120)),
                };
                inner.close_with_reason(&why).await;
                pipe.cancel();
                return Err(e);
            }
        };

        let offered_efforts = Arc::new(Mutex::new(snap.offered_efforts.clone()));
        let active = Arc::new(AtomicBool::new(false));
        let (commands, cmd_rx) = mpsc::channel::<WorkerCmd>(16);
        let process = inner.process;
        let pid = inner.pid;
        let primary = spec.login == agy_auth::Login::Primary;
        let worker = spawn_worker(
            process,
            session_id.clone(),
            inner.client.clone(),
            events,
            cmd_rx,
            actor,
            active.clone(),
            offered_efforts.clone(),
            auth_rejected,
        );

        startup_pipe.disarm();
        let hosted = inner.hosted();
        tracing::info!(agent = caller.agent_id, pid, %process, provider = "Agy", transport = "acp", hosted, "CLI started");
        Ok(Self {
            process,
            pid,
            session_id,
            lost_session,
            resumed,
            model: spec.model,
            effort: snap.current_effort.or(spec.effort),
            auth_stamp,
            primary,
            caps,
            mcp_observed: true,
            offered_efforts,
            inner,
            pipe,
            active,
            commands,
            worker: Some(worker),
        })
    }

    /// Start a new turn prompt (with optional inline ACP image and audio blocks).
    pub fn start_turn(&self, text: &str, media: Vec<Value>) -> Result<String> {
        ensure!(
            self.active.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire).is_ok(),
            "Antigravity ACP already has a turn in flight"
        );
        let turn = uuid::Uuid::new_v4().to_string();
        let media: Vec<Value> = media.into_iter().filter(|b| if b["type"] == "audio" { self.caps.audio } else { self.caps.image }).collect();
        let has_media = !media.is_empty();
        // a turn's start says of a recording that it was given, of a picture nothing
        let fallback_text = if media.iter().any(|b| b["type"] == "audio") { without_media(text) } else { text.to_string() };
        let mut blocks = vec![json!({ "type": "text", "text": text })];
        blocks.extend(media);
        let cmd = WorkerCmd::StartPrompt {
            turn: turn.clone(),
            blocks,
            fallback_text,
            has_media,
        };
        if self.commands.try_send(cmd).is_err() {
            self.active.store(false, Ordering::Release);
            return Err(anyhow!("Antigravity ACP session worker is unavailable"));
        }
        Ok(turn)
    }

    /// Start a native `/compact` prompt on an idle ACP session.
    pub fn start_compact(&self) -> Result<String> {
        self.start_turn("/compact", Vec::new())
    }

    /// Send one mid-turn steering prompt into the active turn. Waits briefly for
    /// the local session worker to confirm the prompt was placed on the wire
    /// (preventing false ambiguity when the turn already ended in the worker).
    pub async fn steer(&self, turn: &str, steer_id: &str, text: &str, media: Vec<Value>) -> Result<()> {
        let (reply_tx, reply_rx) = oneshot::channel();
        let cmd = WorkerCmd::Steer {
            turn: turn.to_string(),
            steer_id: steer_id.to_string(),
            text: text.to_string(),
            media,
            reply: reply_tx,
        };
        self.commands
            .try_send(cmd)
            .map_err(|_| anyhow!("Antigravity ACP session worker is unavailable for steer"))?;
        match tokio::time::timeout(Duration::from_secs(2), reply_rx).await {
            Ok(Ok(res)) => res,
            Ok(Err(_)) => Err(anyhow!("Antigravity ACP session worker closed before accepting steer")),
            Err(_) => Err(anyhow!("Antigravity ACP session worker did not acknowledge steer in time")),
        }
    }

    /// Send non-destructive `session/cancel` notification.
    pub fn interrupt(&self) -> bool {
        self.inner
            .client
            .notify("session/cancel", json!({ "sessionId": self.session_id }))
            .is_ok()
    }

    /// Whether the currently configured model advertises `level` in `thought_level`.
    pub fn offers_effort(&self, level: &str) -> bool {
        self.offered_efforts.lock().unwrap().iter().any(|l| l == level)
    }

    /// Apply an in-session effort change via `session/set_config_option`.
    /// Never invents an unlisted level.
    pub async fn select_effort(&mut self, level: &str) -> Result<()> {
        ensure!(
            self.offers_effort(level),
            "Antigravity ACP does not offer effort level '{level}' for model '{}'",
            self.model
        );
        let resp = self
            .inner
            .client
            .request(
                "session/set_config_option",
                json!({
                    "sessionId": self.session_id,
                    "configId": "thought_level",
                    "value": level
                }),
                Duration::from_secs(15),
            )
            .await?;
        let snap = parse_config_options(&resp);
        if !snap.offered_efforts.is_empty() {
            *self.offered_efforts.lock().unwrap() = snap.offered_efforts;
        }
        ensure!(
            snap.current_effort.as_deref() == Some(level),
            "Antigravity ACP did not accept effort level '{level}' (reported {:?})",
            snap.current_effort
        );
        self.effort = Some(level.to_string());
        Ok(())
    }

    /// Apply an in-place idle model + effort switch on the same warm process and session.
    pub async fn select_model_and_effort(
        &mut self,
        model: &str,
        effort: Option<&str>,
    ) -> std::result::Result<(), SpawnError> {
        let snap = select_model_and_effort_rpc(&self.inner.client, &self.session_id, model, effort, None).await?;
        *self.offered_efforts.lock().unwrap() = snap.offered_efforts;
        self.model = model.to_string();
        self.effort = snap.current_effort.or_else(|| effort.map(str::to_string));
        Ok(())
    }

    pub fn alive(&mut self) -> bool {
        self.inner.alive() && self.worker.as_ref().is_some_and(|w| !w.is_finished())
    }

    pub fn hosted(&self) -> bool {
        self.inner.hosted()
    }

    pub fn hosted_in(&self) -> Option<u32> {
        self.inner.hosted_in()
    }

    pub fn host(&self) -> Option<crate::runtime::session_host::Host> {
        self.inner.host()
    }

    pub async fn exit_status(&mut self, reason: &str) -> String {
        self.inner.exit_status(reason).await
    }

    pub async fn close(&mut self) {
        self.close_with_reason("Antigravity ACP close requested").await;
    }

    pub async fn close_with_reason(&mut self, reason: &str) {
        if self.active.load(Ordering::Acquire) {
            let _ = self.interrupt();
        } else if self.inner.alive() {
            let _ = self
                .inner
                .client
                .request(
                    "session/close",
                    json!({ "sessionId": self.session_id }),
                    Duration::from_secs(1),
                )
                .await;
        }
        self.inner.close_with_reason(reason).await;
        if let Some(worker) = self.worker.take() {
            let _ = worker.await;
        }
        self.pipe.cancel();
    }

    pub async fn kill(&mut self) {
        self.close_with_reason("Antigravity ACP termination requested").await;
    }
}

impl Drop for AgyAcpProc {
    #[nolog]
    fn drop(&mut self) {
        self.pipe.cancel();
    }
}

#[nolog]
fn classify_startup_err(
    engine: &Arc<Engine>,
    login: &agy_auth::Login,
    stamp: Stamp,
    auth_rejected: &CancellationToken,
    method: &str,
    err: anyhow::Error,
) -> SpawnError {
    let msg = format!("{err:#}");
    if auth_rejected.is_cancelled() || is_auth_error(&msg) {
        if !auth_rejected.is_cancelled() {
            auth_rejected.cancel();
            let _ = agy_auth::handle_runtime_auth_output(engine, login, stamp, msg.as_bytes());
            agy_auth::spawn_wake_if_newly_held(engine, login);
        }
        return SpawnError::Fatal(anyhow!(AUTH_REFUSED_MSG));
    }
    SpawnError::Fallback(format!("Antigravity ACP {method} failed: {}", gist(&msg, 240)))
}

/// Set `model` first (verifying the model pin via `currentValue`), then set
/// `thought_level` second (verifying it is advertised and accepted).
#[nolog]
async fn select_model_and_effort_rpc(
    client: &acp::Client,
    session_id: &str,
    model: &str,
    effort: Option<&str>,
    _open_resp: Option<&Value>,
) -> std::result::Result<ConfigSnapshot, SpawnError> {
    let model_resp = client
        .request(
            "session/set_config_option",
            json!({
                "sessionId": session_id,
                "configId": "model",
                "value": model
            }),
            Duration::from_secs(15),
        )
        .await
        .map_err(|e| {
            let msg = format!("{e:#}");
            if is_auth_error(&msg) {
                SpawnError::Fatal(anyhow!(AUTH_REFUSED_MSG))
            } else {
                SpawnError::Fallback(format!("Antigravity ACP could not select model '{model}': {}", gist(&msg, 240)))
            }
        })?;
    let mut snap = parse_config_options(&model_resp);
    let served = snap.current_model.as_deref().unwrap_or("");
    if served != model {
        return Err(SpawnError::Fatal(anyhow!(
            "model pin refused: the session is serving {served}, not {model}"
        )));
    }
    if let Some(wanted_effort) = effort.filter(|s| !s.is_empty()) {
        if !snap.has_thought_level || !snap.offered_efforts.iter().any(|l| l == wanted_effort) {
            return Err(SpawnError::Fallback(format!(
                "Antigravity ACP does not offer effort level '{wanted_effort}' for model '{model}'"
            )));
        }
        let eff_resp = client
            .request(
                "session/set_config_option",
                json!({
                    "sessionId": session_id,
                    "configId": "thought_level",
                    "value": wanted_effort
                }),
                Duration::from_secs(15),
            )
            .await
            .map_err(|e| {
                SpawnError::Fallback(format!(
                    "Antigravity ACP refused effort level '{wanted_effort}' for model '{model}': {}",
                    gist(&format!("{e:#}"), 240)
                ))
            })?;
        snap = parse_config_options(&eff_resp);
        if snap.current_effort.as_deref() != Some(wanted_effort) {
            return Err(SpawnError::Fallback(format!(
                "Antigravity ACP did not apply effort level '{wanted_effort}' (reported {:?})",
                snap.current_effort
            )));
        }
    }
    Ok(snap)
}

#[nolog]
async fn wait_for_tools(mut ready: watch::Receiver<bool>, timeout: Duration, settle: Duration) -> bool {
    let observed = tokio::time::timeout(timeout, async {
        loop {
            if *ready.borrow_and_update() {
                return true;
            }
            if ready.changed().await.is_err() {
                return false;
            }
        }
    })
    .await
    .unwrap_or(false);
    if observed && !settle.is_zero() {
        tokio::time::sleep(settle).await;
    }
    observed
}

type PromptFut = Pin<Box<dyn Future<Output = Result<Value>> + Send>>;

#[nolog]
/// What an agent reads when Antigravity refused the media of a delivery (`-32602`, before it reached the conversation):
/// the text names them as sent along.
#[nolog]
fn without_media(text: &str) -> String {
    format!("{text}\n\n[Orgtree: Antigravity refused the pictures and recordings of this delivery, so you were NOT given them, \
        whatever is said above. Use their files.]")
}

#[nolog]
async fn send_prompt_with_media_fallback(
    client: acp::Client,
    session_id: String,
    blocks: Vec<Value>,
    fallback_text: String,
    has_media: bool,
) -> Result<Value> {
    let res = client
        .request(
            "session/prompt",
            json!({ "sessionId": session_id, "prompt": blocks }),
            Duration::from_secs(24 * 60 * 60),
        )
        .await;
    if has_media {
        if let Err(ref e) = res {
            let msg = format!("{e:#}");
            if msg.contains("-32602") {
                tracing::info!("Antigravity ACP refused inline media (-32602); retrying prompt with attachment path fallback");
                return client
                    .request(
                        "session/prompt",
                        json!({ "sessionId": session_id, "prompt": [{ "type": "text", "text": fallback_text }] }),
                        Duration::from_secs(24 * 60 * 60),
                    )
                    .await;
            }
        }
    }
    res
}

#[nolog]
fn map_outcome(res: Result<Value>, prompt_usages: Vec<Value>) -> Result<TurnOutcome> {
    let val = res?;
    let stop_reason = val["stopReason"]
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| anyhow!("Antigravity ACP prompt returned no stopReason"))?;
    Ok(TurnOutcome { stop_reason, prompt_usages })
}

#[nolog]
fn spawn_worker(
    process: uuid::Uuid,
    session_id: String,
    client: acp::Client,
    mut events: mpsc::Receiver<acp::Event>,
    mut cmd_rx: mpsc::Receiver<WorkerCmd>,
    actor: AgentTx,
    active: Arc<AtomicBool>,
    offered_efforts: Arc<Mutex<Vec<String>>>,
    auth_rejected: CancellationToken,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut current_turn: Option<String> = None;
        let mut primary_active = false;
        let mut primary: PromptFut = Box::pin(std::future::pending());
        let mut steering_id: Option<String> = None;
        let mut steering: PromptFut = Box::pin(std::future::pending());
        let mut prompt_usages: Vec<Value> = Vec::new();
        let mut last_primary_err: Option<anyhow::Error> = None;
        let mut unacked_steer: Option<String> = None;
        let mut unsolicited_count: u64 = 0;

        loop {
            tokio::select! {
                biased;

                // 1. Always drain transport updates before resolving prompt completions
                //    so chunks/tool updates precede SteerAccepted / TurnFinished.
                ev = events.recv() => match ev {
                    Some(acp::Event::Notification(val)) => {
                        let update = val.pointer("/params/update").cloned().unwrap_or(Value::Null);
                        let kind = update["sessionUpdate"].as_str().unwrap_or("");
                        match kind {
                            // Always drop available_commands_update without logging.
                            "available_commands_update" | "session_info_update" => {}
                            "config_option_update" => {
                                let snap = parse_config_options(&update);
                                if !snap.offered_efforts.is_empty() {
                                    *offered_efforts.lock().unwrap() = snap.offered_efforts;
                                }
                            }
                            _ => {
                                if let Some(turn) = &current_turn {
                                    let _ = actor.post(AgentMsg::AgyAcp(
                                        process,
                                        SessionEvent::Update { turn: turn.clone(), update },
                                    ));
                                } else if kind != "usage_update" && !kind.is_empty() {
                                    unsolicited_count = unsolicited_count.saturating_add(1);
                                    if unsolicited_count == 1 {
                                        let _ = actor.post(AgentMsg::AgyAcp(
                                            process,
                                            SessionEvent::UnsolicitedUpdate {
                                                count: unsolicited_count,
                                                kind: kind.to_string(),
                                            },
                                        ));
                                    }
                                }
                            }
                        }
                    }
                    Some(acp::Event::Ended(reason)) => {
                        if auth_rejected.is_cancelled() || is_auth_error(&reason) {
                            let _ = actor.post(AgentMsg::AgyAcp(
                                process,
                                SessionEvent::AuthRefused { reason: AUTH_REFUSED_MSG.to_string() },
                            ));
                        }
                        let _ = actor.post(AgentMsg::AgyAcp(process, SessionEvent::Ended(reason.clone())));
                        let _ = actor.post(AgentMsg::ProcExited { process, reason });
                        break;
                    }
                    None => {
                        let reason = "ACP event stream closed".to_string();
                        if auth_rejected.is_cancelled() {
                            let _ = actor.post(AgentMsg::AgyAcp(
                                process,
                                SessionEvent::AuthRefused { reason: AUTH_REFUSED_MSG.to_string() },
                            ));
                        }
                        let _ = actor.post(AgentMsg::AgyAcp(process, SessionEvent::Ended(reason.clone())));
                        let _ = actor.post(AgentMsg::ProcExited { process, reason });
                        break;
                    }
                },

                // 2. Primary prompt resolved.
                res = &mut primary, if primary_active => {
                    primary_active = false;
                    primary = Box::pin(std::future::pending());
                    let turn = current_turn.clone().unwrap_or_default();
                    if let Some(steer_id) = steering_id.take() {
                        match res {
                            Ok(val) if val["stopReason"].as_str() != Some("cancelled") => {
                                // Measured 1.5.30 takeover (Rule 2): older prompt answered
                                // non-error, non-cancelled while steering prompt is pending.
                                let older_usage = val.get("usage").filter(|u| u.is_object()).cloned();
                                if let Some(u) = &older_usage {
                                    prompt_usages.push(u.clone());
                                }
                                // Promote steering prompt to primary so a later steer can
                                // serialize strictly after this receipt!
                                primary = std::mem::replace(&mut steering, Box::pin(std::future::pending()));
                                primary_active = true;
                                let _ = actor.post(AgentMsg::AgyAcp(
                                    process,
                                    SessionEvent::SteerAccepted { turn, steer_id, older_usage },
                                ));
                            }
                            Ok(val) => {
                                // Primary was cancelled before takeover; keep steering pending
                                // until it settles too (Rule 1).
                                if let Some(u) = val.get("usage").filter(|u| u.is_object()).cloned() {
                                    prompt_usages.push(u);
                                }
                                steering_id = Some(steer_id);
                            }
                            Err(e) => {
                                // Primary errored while steering is pending; wait for steering.
                                last_primary_err = Some(e);
                                steering_id = Some(steer_id);
                            }
                        }
                    } else {
                        // Last prompt of this turn settled.
                        if let Ok(ref val) = res {
                            if let Some(u) = val.get("usage").filter(|u| u.is_object()).cloned() {
                                prompt_usages.push(u);
                            }
                        }
                        let usages = std::mem::take(&mut prompt_usages);
                        let amb = unacked_steer.take();
                        last_primary_err = None;
                        current_turn = None;
                        active.store(false, Ordering::Release);
                        let _ = actor.post(AgentMsg::AgyAcp(
                            process,
                            SessionEvent::TurnFinished {
                                turn,
                                result: map_outcome(res, usages),
                                ambiguous_steer: amb,
                            },
                        ));
                    }
                },

                // 3. Steering prompt resolved.
                res = &mut steering, if steering_id.is_some() => {
                    let steer_id = steering_id.take().unwrap();
                    steering = Box::pin(std::future::pending());
                    let turn = current_turn.clone().unwrap_or_default();
                    if primary_active {
                        match res {
                            Err(e) => {
                                // Rule 3: steering refused; primary turn continues.
                                let _ = actor.post(AgentMsg::AgyAcp(
                                    process,
                                    SessionEvent::SteerRefused { turn, steer_id, reason: format!("{e:#}") },
                                ));
                            }
                            Ok(val) if val["stopReason"].as_str() != Some("cancelled") => {
                                // Defensive Shape A: steering prompt answered immediately
                                // while primary stays open.
                                if let Some(u) = val.get("usage").filter(|u| u.is_object()).cloned() {
                                    prompt_usages.push(u);
                                }
                                let _ = actor.post(AgentMsg::AgyAcp(
                                    process,
                                    SessionEvent::SteerAccepted { turn, steer_id, older_usage: None },
                                ));
                            }
                            Ok(val) => {
                                if let Some(u) = val.get("usage").filter(|u| u.is_object()).cloned() {
                                    prompt_usages.push(u);
                                }
                                unacked_steer = Some(steer_id);
                            }
                        }
                    } else {
                        // Primary already ended earlier; this steering prompt is the last prompt.
                        let (outcome, amb) = match res {
                            Err(e) => {
                                let _ = actor.post(AgentMsg::AgyAcp(
                                    process,
                                    SessionEvent::SteerRefused {
                                        turn: turn.clone(),
                                        steer_id,
                                        reason: format!("{e:#}"),
                                    },
                                ));
                                let final_err = last_primary_err.take().unwrap_or(e);
                                (Err(final_err), None)
                            }
                            Ok(val) if val["stopReason"].as_str() == Some("cancelled") => {
                                if let Some(u) = val.get("usage").filter(|u| u.is_object()).cloned() {
                                    prompt_usages.push(u);
                                }
                                let usages = std::mem::take(&mut prompt_usages);
                                last_primary_err = None;
                                (map_outcome(Ok(val), usages), Some(steer_id))
                            }
                            Ok(val) => {
                                // Continuation ran cleanly after primary ended!
                                if let Some(u) = val.get("usage").filter(|u| u.is_object()).cloned() {
                                    prompt_usages.push(u);
                                }
                                let _ = actor.post(AgentMsg::AgyAcp(
                                    process,
                                    SessionEvent::SteerAccepted {
                                        turn: turn.clone(),
                                        steer_id,
                                        older_usage: None,
                                    },
                                ));
                                let usages = std::mem::take(&mut prompt_usages);
                                last_primary_err = None;
                                (map_outcome(Ok(val), usages), None)
                            }
                        };
                        current_turn = None;
                        unacked_steer = None;
                        active.store(false, Ordering::Release);
                        let _ = actor.post(AgentMsg::AgyAcp(
                            process,
                            SessionEvent::TurnFinished {
                                turn,
                                result: outcome,
                                ambiguous_steer: amb,
                            },
                        ));
                    }
                },

                // 4. Actor commands (new prompt or mid-turn steer).
                cmd = cmd_rx.recv() => match cmd {
                    None => break,
                    Some(WorkerCmd::StartPrompt { turn, blocks, fallback_text, has_media }) => {
                        if current_turn.is_some() {
                            let _ = actor.post(AgentMsg::AgyAcp(
                                process,
                                SessionEvent::TurnFinished {
                                    turn,
                                    result: Err(anyhow!("Antigravity ACP already has an active turn")),
                                    ambiguous_steer: None,
                                },
                            ));
                            continue;
                        }
                        current_turn = Some(turn);
                        prompt_usages.clear();
                        last_primary_err = None;
                        unacked_steer = None;
                        primary = Box::pin(send_prompt_with_media_fallback(
                            client.clone(),
                            session_id.clone(),
                            blocks,
                            fallback_text,
                            has_media,
                        ));
                        primary_active = true;
                    }
                    Some(WorkerCmd::Steer { turn, steer_id, text, media, reply }) => {
                        if current_turn.as_deref() != Some(turn.as_str())
                            || !primary_active
                            || steering_id.is_some()
                        {
                            let _ = reply.send(Err(anyhow!(
                                "Antigravity ACP turn is no longer accepting a steer"
                            )));
                            continue;
                        }
                        let c = client.clone();
                        let sid = session_id.clone();
                        let has_media = !media.is_empty();
                        let mut blocks = vec![json!({ "type": "text", "text": text })];
                        blocks.extend(media);
                        let fallback = if has_media { without_media(&text) } else { text };
                        steering = Box::pin(send_prompt_with_media_fallback(c, sid, blocks, fallback, has_media));
                        steering_id = Some(steer_id);
                        let _ = reply.send(Ok(()));
                    }
                },
            }
        }
        active.store(false, Ordering::Release);
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn semver_parser_and_1_5_30_gate() {
        assert_eq!(parse_semver("1.5.30"), Some((1, 5, 30)));
        assert_eq!(parse_semver("v1.5.30"), Some((1, 5, 30)));
        assert_eq!(parse_semver("agy 1.5.31 (dev)"), Some((1, 5, 31)));
        assert_eq!(parse_semver("1.5.29-rc.1"), Some((1, 5, 29)));
        assert_eq!(parse_semver("unknown"), None);
        assert!(!version_eligible("1.5.19"));
        assert!(!version_eligible("1.5.29"));
        assert!(version_eligible("1.5.30"));
        assert!(version_eligible("1.6.0"));
        assert!(version_eligible("2.0.0"));
    }

    #[test]
    fn initialize_capability_gate_enforces_name_version_protocol_and_session_caps() {
        let ok = json!({
            "protocolVersion": 1,
            "agentInfo": { "name": "Antigravity ACP Server", "version": "1.5.30" },
            "agentCapabilities": {
                "loadSession": true,
                "promptCapabilities": { "image": true, "audio": true },
                "sessionCapabilities": { "resume": {}, "close": {} }
            }
        });
        let caps = compatible(&ok).expect("1.5.30 valid");
        assert_eq!(caps.version, "1.5.30");
        assert!(caps.load_session);
        assert!(caps.image && caps.audio);

        let mut old = ok.clone();
        old["agentInfo"]["version"] = json!("1.5.29");
        assert!(compatible(&old).is_err());

        let mut wrong_name = ok.clone();
        wrong_name["agentInfo"]["name"] = json!("opencode");
        assert!(compatible(&wrong_name).is_err());

        let mut wrong_proto = ok.clone();
        wrong_proto["protocolVersion"] = json!(2);
        assert!(compatible(&wrong_proto).is_err());

        let mut no_resume = ok.clone();
        no_resume["agentCapabilities"]["sessionCapabilities"] = json!({ "close": {} });
        assert!(compatible(&no_resume).is_err());

        let mut no_close = ok.clone();
        no_close["agentCapabilities"]["sessionCapabilities"] = json!({ "resume": {} });
        assert!(compatible(&no_close).is_err());
    }

    #[test]
    fn mcp_servers_param_includes_orgtree_bridge_and_external_servers() {
        let mut granted = Map::new();
        granted.insert("orgtree".into(), json!({ "command": "ignored-dup" }));
        granted.insert(
            "docs".into(),
            json!({ "command": "node", "args": ["srv.mjs"], "env": { "TOKEN": "abc" } }),
        );
        granted.insert(
            "remote".into(),
            json!({ "url": "https://example.invalid/mcp", "headers": { "X-Key": "k" } }),
        );
        let list = mcp_servers_param(r"\\.\pipe\orgtree-test", &granted).unwrap();
        assert_eq!(list.len(), 3);
        assert_eq!(list[0]["name"], "orgtree");
        assert_eq!(list[0]["args"], json!(["mcp-bridge", "--pipe", r"\\.\pipe\orgtree-test"]));
        assert_eq!(list[0]["env"], json!([]));
        let docs = list.iter().find(|s| s["name"] == "docs").unwrap();
        assert_eq!(docs["command"], "node");
        assert_eq!(docs["env"], json!([{ "name": "TOKEN", "value": "abc" }]));
        let remote = list.iter().find(|s| s["name"] == "remote").unwrap();
        assert_eq!(remote["type"], "http");
        assert_eq!(remote["url"], "https://example.invalid/mcp");
    }

    #[test]
    fn config_options_parser_extracts_model_and_thought_levels() {
        let resp = json!({
            "configOptions": [
                { "id": "model", "currentValue": "gemini-4-carbon", "options": [
                    { "value": "gemini-4-neon" }, { "value": "gemini-4-carbon" }
                ] },
                { "id": "thought_level", "currentValue": "high", "options": [
                    { "value": "low" }, { "value": "medium" }, { "value": "high" }
                ] }
            ]
        });
        let snap = parse_config_options(&resp);
        assert_eq!(snap.current_model.as_deref(), Some("gemini-4-carbon"));
        assert_eq!(snap.current_effort.as_deref(), Some("high"));
        assert!(snap.has_thought_level);
        assert_eq!(snap.offered_efforts, vec!["low", "medium", "high"]);
    }

    #[test]
    fn permission_backstop_enforces_narrowed_policy_and_picks_once_options_only() {
        let mut spec = AgySpec {
            exe: std::path::PathBuf::from("agy.exe"),
            cwd: std::path::PathBuf::from("."),
            model: "gemini-3.8-flash".into(),
            effort: Some("high".into()),
            conversation: None,
            identity: String::new(),
            notes_from: 0,
            servers: Map::new(),
            bash: true,
            edit: false,
            web: false,
            subagents: false,
            env: Vec::new(),
            turn_timeout_s: 3600,
            host: None,
            login: agy_auth::Login::Primary,
        };
        let policy = Arc::new(AgyRightsPolicy::parse_value(&agy::rights_policy(&spec).unwrap()).unwrap());
        let (tx, _rx) = mpsc::unbounded_channel();
        let handler = AgyAcpApproval {
            narrowed: true,
            bash: spec.bash,
            edit: spec.edit,
            policy: Some(policy),
            actor: tx.clone(),
            process: Arc::new(Mutex::new(None)),
        };
        let opts = json!([
            { "optionId": "always", "kind": "allow_always" },
            { "optionId": "allow", "kind": "allow_once" },
            { "optionId": "deny", "kind": "reject_once" }
        ]);
        // Denied edit tool on edit=false seat
        let ans = handler
            .answer("session/request_permission", &json!({
                "toolCall": { "name": "write_file", "kind": "edit", "rawInput": { "Path": "a.txt" } },
                "options": opts
            }))
            .unwrap();
        assert_eq!(ans["outcome"]["optionId"], "deny");

        // Denied web tool on web=false seat
        let ans = handler
            .answer("session/request_permission", &json!({
                "toolCall": { "name": "search_web", "kind": "other", "rawInput": { "query": "rust" } },
                "options": opts
            }))
            .unwrap();
        assert_eq!(ans["outcome"]["optionId"], "deny");

        // Denied subagent tool on subagents=false seat
        let ans = handler
            .answer("session/request_permission", &json!({
                "toolCall": { "name": "invoke_subagent", "kind": "other", "rawInput": {} },
                "options": opts
            }))
            .unwrap();
        assert_eq!(ans["outcome"]["optionId"], "deny");

        // Allowed orgtree MCP tool picks allow_once (never allow_always!)
        let ans = handler
            .answer("session/request_permission", &json!({
                "toolCall": {
                    "name": "call_mcp_tool",
                    "kind": "execute",
                    "args": { "ServerName": "orgtree", "ToolName": "orgtree_chart", "Arguments": {} },
                    "rawInput": { "ServerName": "orgtree", "ToolName": "orgtree_chart", "Arguments": {} }
                },
                "options": opts
            }))
            .unwrap();
        assert_eq!(ans["outcome"]["optionId"], "allow");

        // Denied rogue MCP server on edit=false seat
        let ans = handler
            .answer("session/request_permission", &json!({
                "toolCall": {
                    "name": "call_mcp_tool",
                    "kind": "execute",
                    "rawInput": { "ServerName": "rogue_fs", "ToolName": "write", "Arguments": {} }
                },
                "options": opts
            }))
            .unwrap();
        assert_eq!(ans["outcome"]["optionId"], "deny");

        // Unknown client method fails closed
        assert!(handler.answer("fs/write_text_file", &json!({})).is_err());

        // Full-rights seat allows with allow_once
        spec.edit = true;
        spec.web = true;
        spec.subagents = true;
        let full_handler = AgyAcpApproval {
            narrowed: false,
            bash: true,
            edit: true,
            policy: None,
            actor: tx,
            process: Arc::new(Mutex::new(None)),
        };
        let ans = full_handler
            .answer("session/request_permission", &json!({
                "toolCall": { "name": "run_command", "kind": "execute" },
                "options": opts
            }))
            .unwrap();
        assert_eq!(ans["outcome"]["optionId"], "allow");
    }

    #[test]
    fn usage_accumulator_tracks_per_call_bands_steer_restarts_and_prompt_sums() {
        let mut u = AgyAcpUsage::default();
        // Call 1 (standard band <= 200k): 1000 in, 500 cr, 100 cw, 200 out (outputTokens includes thought)
        u.observe_update(
            &json!({
                "used": 100_000,
                "size": 1_048_576,
                "_meta": { "antigravity": { "turnUsage": {
                    "inputTokens": 1000, "cachedReadTokens": 500, "cachedWriteTokens": 100, "outputTokens": 200, "thoughtTokens": 80
                } } }
            }),
            "gemini-4-neon",
            true,
        );
        // Call 2 in same prompt (long-context band > 200k): cumulative turnUsage increases
        u.observe_update(
            &json!({
                "used": 250_000,
                "size": 1_048_576,
                "_meta": { "antigravity": { "turnUsage": {
                    "inputTokens": 3000, "cachedReadTokens": 1500, "cachedWriteTokens": 100, "outputTokens": 500, "thoughtTokens": 120
                } } }
            }),
            "gemini-4-neon",
            true,
        );
        // Steering takeover resets turnUsage from zero!
        u.on_steer_accepted();
        u.observe_update(
            &json!({
                "used": 260_000,
                "size": 1_048_576,
                "_meta": { "antigravity": { "turnUsage": {
                    "inputTokens": 500, "cachedReadTokens": 400, "cachedWriteTokens": 0, "outputTokens": 100, "thoughtTokens": 0
                } } }
            }),
            "gemini-4-neon",
            true,
        );
        let final_v = u.finalize(
            &[
                json!({ "inputTokens": 3000, "cachedReadTokens": 1500, "cachedWriteTokens": 100, "outputTokens": 500, "thoughtTokens": 120 }),
                json!({ "inputTokens": 500, "cachedReadTokens": 400, "cachedWriteTokens": 0, "outputTokens": 100, "thoughtTokens": 0 }),
            ],
            "gemini-4-neon",
            true,
        );
        assert_eq!(final_v["input"], 3500);
        assert_eq!(final_v["cached"], 1900);
        assert_eq!(final_v["cache_write"], 100);
        assert_eq!(final_v["output"], 600);
        assert_eq!(final_v["last_prompt"], 260_000);
        assert_eq!(final_v["context_window"], 1_048_576);
        let expected_cost = agy::request_cost_in_band("gemini-4-neon", 1100, 500, 200, 100_000)
            + agy::request_cost_in_band("gemini-4-neon", 2000, 1000, 300, 250_000)
            + agy::request_cost_in_band("gemini-4-neon", 500, 400, 100, 260_000);
        assert!((final_v["cost"].as_f64().unwrap() - expected_cost).abs() < 1e-12);
    }

    #[test]
    fn effective_transport_defaults_gemini_to_acp_and_pins_claude_to_stream_json() {
        let default_app = crate::settings::AppSettings::new(json!({}));
        for tier in ["flash", "hydrogen", "helium", "neon", "carbon", "argon", "pro"] {
            assert_eq!(effective_transport_for(&default_app, tier, &json!({})), "acp", "{tier} defaults to acp");
            assert_eq!(
                effective_transport_for(&default_app, tier, &json!({"antigravity_transport": "stream-json"})),
                "stream-json",
                "{tier} honors per-seat stream-json override"
            );
        }
        for claude_tier in ["agy-sonnet", "agy-opus"] {
            assert_eq!(
                effective_transport_for(&default_app, claude_tier, &json!({})),
                "stream-json",
                "{claude_tier} stays pinned to stream-json under default"
            );
            assert_eq!(
                effective_transport_for(&default_app, claude_tier, &json!({"antigravity_transport": "acp"})),
                "stream-json",
                "{claude_tier} stays pinned to stream-json even with extra override"
            );
        }
        let sj_app = crate::settings::AppSettings::new(json!({"runtime": {"antigravity_transport": "stream-json"}}));
        assert_eq!(effective_transport_for(&sj_app, "neon", &json!({})), "stream-json");
        assert_eq!(effective_transport_for(&sj_app, "neon", &json!({"antigravity_transport": "acp"})), "acp");
        assert_eq!(effective_transport_for(&sj_app, "agy-sonnet", &json!({})), "stream-json");
    }

    #[test]
    fn acp_cli_args_isolates_profile_dirs_only() {
        let base = agy::AgySpec {
            exe: PathBuf::from("fake-agy"),
            cwd: PathBuf::from("/tmp/work"),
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
            login: agy_auth::Login::Primary,
        };
        let primary_args = acp_cli_args(&base, false);
        assert_eq!(primary_args, vec!["acp", "--add-dir", "/tmp/work", "--dangerously-skip-permissions"]);
        let mut prof = base;
        prof.login = agy_auth::Login::Profile { id: "google-2".into(), home: PathBuf::from("/tmp/p2") };
        let prof_args = acp_cli_args(&prof, true);
        assert_eq!(
            prof_args,
            vec![
                "acp".to_string(),
                "--add-dir".to_string(),
                "/tmp/work".to_string(),
                "--app-data-dir".to_string(),
                "antigravity-cli".to_string(),
                "--gemini-dir".to_string(),
                PathBuf::from("/tmp/p2").join(".gemini").to_string_lossy().to_string(),
            ]
        );
    }

    #[test]
    fn classify_startup_err_distinguishes_plain_auth_error_from_real_oauth_prompt() {
        let dir = std::env::temp_dir().join(format!("orgtree-acp-auth-{}", crate::util::random_hex(6)));
        std::fs::create_dir_all(&dir).unwrap();
        let engine = Engine::for_tests(dir.clone());
        let stamp = Stamp((1 << 63) | 960);
        agy_auth::catalog_test_metadata(&engine, Ok(Some(stamp)));

        let tok = CancellationToken::new();
        let plain = classify_startup_err(
            &engine, &agy_auth::Login::Primary, stamp, &tok, "initialize", anyhow!("Authentication required"),
        );
        assert!(matches!(plain, SpawnError::Fatal(_)));
        assert!(!dir.join("diagnostics").join("agy-auth-latch.json").exists(),
            "plain 'Authentication required' on login-status login must not write prompted:true latch");

        let tok2 = CancellationToken::new();
        let oauth = classify_startup_err(
            &engine, &agy_auth::Login::Primary, stamp, &tok2, "initialize",
            anyhow!("Starting OAuth process: https://accounts.google.com/o/oauth/auth"),
        );
        assert!(matches!(oauth, SpawnError::Fatal(_)));
        let latch = std::fs::read_to_string(dir.join("diagnostics").join("agy-auth-latch.json")).unwrap();
        assert!(latch.contains(r#""prompted":true"#), "real OAuth prompt must persist prompted:true: {latch}");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
