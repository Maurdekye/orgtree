//! Test-rig hooks: `tools/rig` runs this engine against a throwaway data
//! root (docs/rust-engine/test-rig.md). Debug builds only — a release build
//! compiles none of the hooks — and only when the rig asked for them on a rig
//! root: ORGTREE_ENGINE_SAFE_START=1, ORGTREE_ENGINE_RIG=1, the marker file
//! `.orgtree-rig-root` in the data root, and a root outside the live
//! `%APPDATA%\Orgtree v2` folder. Asked for anywhere else (or by a release
//! build), the engine refuses to start.
//!
//! In rig mode the engine never touches the user's real profile:
//! - every home-folder lookup (`~/.claude`, `~/.codex`, `~/.orgtree`, skills)
//!   resolves under `<root>\rig-home`;
//! - provider CLIs come only from ORGTREE_CLAUDE_BIN / ORGTREE_CODEX_BIN /
//!   ORGTREE_AGY_BIN (the rig's fake CLI), never from PATH or AppData;
//! - no usage probe runs (no network call, no provider CLI);
//! - `POST /api/rig/tool` calls any `orgtree_*` tool as a chosen live agent,
//!   through the same dispatcher the CLIs reach.

use std::path::PathBuf;
use std::sync::OnceLock;

use anyhow::Result;

use crate::config::Config;

/// The file the rig writes into every data root it creates.
pub const MARKER: &str = ".orgtree-rig-root";

/// Some(fake home) in rig mode; decided once, at start.
static RIG: OnceLock<Option<PathBuf>> = OnceLock::new();

#[logged]
fn requested() -> bool {
    std::env::var("ORGTREE_ENGINE_RIG").as_deref() == Ok("1")
}

/// Decide rig mode once, before anything reads a home folder. Err: rig mode
/// was asked for where it may not run; the engine must not start.
#[cfg(debug_assertions)]
#[logged]
pub fn init(cfg: &Config) -> Result<()> {
    if !requested() {
        let _ = RIG.set(None);
        return Ok(());
    }
    if std::env::var("ORGTREE_ENGINE_SAFE_START").as_deref() != Ok("1") {
        anyhow::bail!("ORGTREE_ENGINE_RIG needs ORGTREE_ENGINE_SAFE_START=1");
    }
    if !cfg.data_root.join(MARKER).is_file() {
        anyhow::bail!("ORGTREE_ENGINE_RIG: {} has no {MARKER}; only tools/rig makes rig roots", cfg.data_root.display());
    }
    let root = cfg.data_root.to_string_lossy().to_lowercase();
    if let Some(live) = dirs::data_dir().map(|d| d.join("Orgtree v2")) {
        let live = crate::config::canonical(&live).unwrap_or(live).to_string_lossy().to_lowercase();
        let sep = std::path::MAIN_SEPARATOR;
        if root == live || root.starts_with(&format!("{}{sep}", live.trim_end_matches(sep))) {
            anyhow::bail!("ORGTREE_ENGINE_RIG: {} is inside the live Orgtree data folder", cfg.data_root.display());
        }
    }
    let home = cfg.data_root.join("rig-home");
    std::fs::create_dir_all(&home)?;
    let _ = RIG.set(Some(home));
    Ok(())
}

/// Say in the log that this engine runs in rig mode (`init` runs before the log opens).
#[logged]
pub fn announce() {
    if let Some(home) = RIG.get().cloned().flatten() {
        tracing::warn!(home = %home.display(), "rig mode: fake home, rig CLIs only, no usage probes, /api/rig/tool served");
    }
}

/// A release build has no rig mode: asking for it is a refusal to start.
#[cfg(not(debug_assertions))]
#[logged]
pub fn init(_cfg: &Config) -> Result<()> {
    if requested() {
        anyhow::bail!("ORGTREE_ENGINE_RIG: this release build has no rig mode");
    }
    let _ = RIG.set(None);
    Ok(())
}

#[nolog]
pub fn active() -> bool {
    RIG.get().map(Option::is_some).unwrap_or(false)
}

/// Opt-in timing only on synthetic roots. Never log model prose or credentials.
#[nolog]
pub fn stream_probe(stage: &str, agent: &str, value: &serde_json::Value) {
    #[cfg(debug_assertions)]
    {
        static ENABLED: OnceLock<bool> = OnceLock::new();
        if !active() || !*ENABLED.get_or_init(|| std::env::var("ORGTREE_RIG_STREAM_PROBE").as_deref() == Ok("1")) { return; }
        let event = value.get("event").filter(|v| v.is_object()).unwrap_or(value);
        let params = value.get("params").unwrap_or(value);
        let candidate = if value["type"] == "node_stream" && matches!(value["kind"].as_str(), Some("delta" | "thinking")) {
            Some((value["kind"].as_str().unwrap_or(""), &value["text"]))
        } else if event["type"] == "content_block_delta" {
            match event["delta"]["type"].as_str() {
                Some("text_delta") => Some(("delta", &event["delta"]["text"])),
                Some("thinking_delta") => Some(("thinking", &event["delta"]["thinking"])),
                _ => None,
            }
        } else { match value["method"].as_str() {
            Some("item/agentMessage/delta") => Some(("delta", &params["delta"])),
            Some("item/reasoning/summaryTextDelta" | "item/reasoning/textDelta") => Some(("thinking", &params["delta"])),
            Some("item/delta") => Some((if params["field"] == "text" { "delta" } else { "thinking" }, &params["delta"])),
            Some("session/update") => match params["update"]["sessionUpdate"].as_str() {
                Some("agent_message_chunk") => Some(("delta", &params["update"]["content"]["text"])),
                Some("agent_thought_chunk") => Some(("thinking", &params["update"]["content"]["text"])),
                _ => None,
            },
            _ => value.get("step_update").filter(|s| s["step_type"] == "agent_response")
                .map(|s| ("delta", &s["text_delta"])),
        }};
        if let Some((kind, text)) = candidate.filter(|(_, t)| t.as_str().is_some_and(|s| !s.is_empty())) {
            let at_us = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_micros() as u64;
            tracing::info!(stage, agent, kind, at_us, bytes = text.as_str().unwrap().len(), "rig stream cadence");
        }
    }
    #[cfg(not(debug_assertions))]
    let _ = (stage, agent, value);
}

/// Engine-level hub parity proof. Transport remains offline in rig mode.
#[cfg(debug_assertions)]
#[logged]
pub async fn hub_mail(
    axum::extract::State(e): axum::extract::State<std::sync::Arc<crate::engine::Engine>>,
    axum::Json(b): axum::Json<serde_json::Value>,
) -> crate::http::error::ApiResult<axum::Json<serde_json::Value>> {
    use serde_json::json;
    use crate::http::error::ApiError;
    if !active() { return Err(ApiError::not_found("no route: rig mode is off")); }
    let o = crate::http::orgs::org(&e, b["org"].as_str().unwrap_or(""))?;
    let result = match b["op"].as_str().unwrap_or("") {
        "outgoing" => crate::net::rig_outgoing(&e, o.id, b["kind"].as_str().unwrap_or("message"), b["body"].as_str().unwrap_or("payload proof"), b.get("replies")).await?,
        "transfer" => crate::net::rig_transfer(&e,o.id,&b).await?,
        "inbound" => json!({"fresh":crate::domain::orginbox::deliver_inbound_replies(
            &e, o.id, "@net:peer.rig", b["body"].as_str().unwrap_or("hub proof"), vec![],
            b["id"].as_str().unwrap_or("proof"), "rig-hub", &crate::domain::replies::incoming(b["reply_to"].as_str(),b.get("meta")),
        ).await?}),
        "receipts" => crate::net::rig_read_receipts(&e, o.id),
        _ => return Err(ApiError::not_found("unknown hub proof operation")),
    };
    Ok(axum::Json(result))
}

/// A rig run that hosts its own mail hub (`ORGTREE_RIG_HUB=1`, `rig up
/// --hub`): the engine hosts the hub binary the rig named inside the run (on
/// the run's cluster and data root, on a port the rig chose), and its network
/// mail reaches that loopback hub and nothing else. Without it a rig run's
/// network mail stays off. False outside rig mode.
#[nolog]
pub fn hub() -> bool {
    active() && std::env::var("ORGTREE_RIG_HUB").as_deref() == Ok("1")
}

/// Whether a run may reach this hub address: any address outside rig mode; in a
/// rig run that has a hub (`hub`) the one it hosts, and the loopback hubs its
/// script started itself (`ORGTREE_RIG_HUBS`, comma-separated).
#[nolog]
pub fn reaches(hosted: Option<&str>, addr: &str) -> bool {
    if !active() {
        return true;
    }
    hub() && (hosted == Some(addr) || std::env::var("ORGTREE_RIG_HUBS").is_ok_and(|list| listed(&list, addr)))
}

/// `addr` is on the list and is plain `http://127.0.0.1:<port>`, whatever else the list says.
#[nolog]
fn listed(list: &str, addr: &str) -> bool {
    let loopback = addr.strip_prefix("http://127.0.0.1:").is_some_and(|port| port.parse::<u16>().is_ok_and(|p| p > 0));
    loopback && list.split(',').any(|a| a.trim() == addr)
}

/// A rig run that stands in for the boot task's engine
/// (`ORGTREE_RIG_BOOT_ISOLATED=1`, `rig up --boot-isolated`): the credential
/// context reports the S4U isolation, so CLIs get the credential bridge's
/// adapters and a signed-in broker can serve them. False outside rig mode.
#[nolog]
pub fn boot_isolated() -> bool {
    active() && std::env::var("ORGTREE_RIG_BOOT_ISOLATED").as_deref() == Ok("1")
}

/// A rig run that asked for the restart path (`ORGTREE_RIG_RECOVER=1`):
/// what a safe start holds back (waking agents at start, re-arming every
/// watchdog, watchdog mail that wakes) runs there as it does for real; only
/// fake CLIs can run in rig mode.
#[nolog]
pub fn recovers() -> bool {
    active() && std::env::var("ORGTREE_RIG_RECOVER").as_deref() == Ok("1")
}

/// A rig run that asked for warming (`ORGTREE_RIG_WARMING=1`): the CLIs a
/// safe start does not start ahead of a turn are warmed as the product warms
/// them (`runtime::warm_all`, App settings' "keep agent processes warm"), so
/// a proof can see where they start. Only fake CLIs run in rig mode. False
/// outside rig mode.
#[nolog]
pub fn warms() -> bool {
    active() && std::env::var("ORGTREE_RIG_WARMING").as_deref() == Ok("1")
}

/// A rig run that asked for the automatic wakes (`ORGTREE_RIG_REMINDERS=1`):
/// the reminder sweep a safe start holds back (working checkups, idle docket
/// reminders, abandoned docket recovery) runs, every
/// `ORGTREE_RIG_REMINDER_SWEEP_S` seconds (1 to 60, else the product's 20)
/// so a proof need not wait a minute for each sweep. None outside rig mode.
#[logged]
pub fn reminder_sweep_s() -> Option<u64> {
    if !active() || std::env::var("ORGTREE_RIG_REMINDERS").as_deref() != Ok("1") {
        return None;
    }
    let every = std::env::var("ORGTREE_RIG_REMINDER_SWEEP_S").ok().and_then(|s| s.trim().parse::<u64>().ok());
    Some(every.filter(|n| (1..=60).contains(n)).unwrap_or(20))
}

/// A rig run's pause between an automatic wake's reservation and its mail
/// (`ORGTREE_RIG_REMINDER_PAUSE_MS`, up to 30 s), so a proof can put real
/// work in the window a lost idle race needs. None outside rig mode.
#[logged]
pub fn reminder_pause() -> Option<std::time::Duration> {
    if reminder_sweep_s().is_none() {
        return None;
    }
    let ms = std::env::var("ORGTREE_RIG_REMINDER_PAUSE_MS").ok().and_then(|s| s.trim().parse::<u64>().ok())?;
    Some(std::time::Duration::from_millis(ms.min(30_000)))
}

/// Every home-folder lookup: the rig's fake home in rig mode, else the
/// user's profile folder.
#[logged]
pub fn home_dir() -> Option<PathBuf> {
    // Unit tests may isolate template/preset reads without initializing an engine.
    // This override does not exist in normal debug or release binaries.
    #[cfg(test)]
    if let Some(home) = std::env::var_os("ORGTREE_TEST_HOME") { return Some(PathBuf::from(home)); }
    match RIG.get().cloned().flatten() {
        Some(home) => Some(home),
        None => dirs::home_dir(),
    }
}

/// A provider CLI in rig mode: only the one the rig named, if it exists.
#[logged]
pub fn cli_bin(var: &str) -> Option<(PathBuf, String)> {
    let p = PathBuf::from(std::env::var(var).ok()?);
    p.is_file().then(|| (p, "rig".to_string()))
}

/// A usage reading in rig mode, instead of a probe: the rig's canned
/// `<root>\rig-home\rig-usage\<lane>@<folder>.json` for the login whose
/// folder (Claude config folder, Codex home) is named `<folder>`, else
/// `<lane>.json`, else "unavailable". None outside rig mode (probe as usual).
#[nolog]
pub fn usage(lane: &str, profile: Option<&str>) -> Option<serde_json::Value> {
    let home = RIG.get().cloned().flatten()?;
    let dir = home.join("rig-usage");
    // one line per reading asked for, so a rig check can time the usage loop
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("calls.log")) {
        use std::io::Write;
        let _ = writeln!(f, "{} {lane}", chrono::Utc::now().timestamp_millis());
    }
    let named = profile
        .and_then(|p| std::path::Path::new(p).file_name().map(|n| dir.join(format!("{lane}@{}.json", n.to_string_lossy()))));
    let canned = named
        .into_iter()
        .chain(std::iter::once(dir.join(format!("{lane}.json"))))
        .find_map(|p| std::fs::read(p).ok().and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok()));
    Some(canned.unwrap_or_else(|| serde_json::json!({ "available": false, "error": NO_PROBE })))
}

const NO_PROBE: &str = "rig mode: no usage probe";

/// Rig mode: the least time between two Claude usage attempts of one login,
/// in milliseconds, from the bare integer in
/// `<root>\rig-home\rig-usage\claude-attempt-floor-ms`. Production holds a
/// login to one attempt a minute (usage.rs `CLAUDE_ATTEMPT_EVERY`), so a proof
/// that plays several canned readings of one login in a row (a success, a
/// rejection, a success again) sets it to 0 and the engine reads each one.
/// None outside rig mode or without the file: the production floor.
#[nolog]
pub fn claude_attempt_floor() -> Option<std::time::Duration> {
    let home = RIG.get().cloned().flatten()?;
    let text = std::fs::read_to_string(home.join("rig-usage").join("claude-attempt-floor-ms")).ok()?;
    text.trim().parse::<u64>().ok().map(std::time::Duration::from_millis)
}

/// Whether a rig reading is a canned one (usage history records it) rather
/// than the stand-in for a lane the rig run gave no reading.
#[nolog]
pub fn canned_reading(v: &serde_json::Value) -> bool {
    v["error"] != NO_PROBE
}

/// Codex usage over HTTPS in rig mode: the URL in
/// `<root>/rig-home/rig-usage/openai-http.json` (`{"url": "http://127.0.0.1:..."}`),
/// a proof's loopback stand-in for chatgpt.com's `/wham/usage`. With it the
/// Codex lane takes the real read (auth.json, HTTP, app-server fallback)
/// instead of a canned reading. None outside rig mode or without the file.
#[logged]
pub fn codex_usage_url() -> Option<String> {
    let home = RIG.get().cloned().flatten()?;
    let b = std::fs::read(home.join("rig-usage").join("openai-http.json")).ok()?;
    serde_json::from_slice::<serde_json::Value>(&b).ok()?["url"].as_str().map(str::to_string)
}

/// The OpenRouter key check in rig mode: what
/// `<root>\rig-home\rig-usage\openrouter-key@<lane>.json` (one key's own,
/// e.g. `openrouter-key@openrouter-2.json`), else `openrouter-key.json`, says
/// — `{"status": 200, "data": {...}}` (the key is accepted) or
/// `{"status": 401}` (refused) — and no network when there is no such file.
/// None outside rig mode (the real check).
#[nolog] // canned provider documents can contain arbitrary private fields
pub fn openrouter_key(lane: &str) -> Option<std::result::Result<serde_json::Map<String, serde_json::Value>, (bool, String)>> {
    let home = RIG.get().cloned().flatten()?;
    let dir = home.join("rig-usage");
    let canned = [dir.join(format!("openrouter-key@{lane}.json")), dir.join("openrouter-key.json")]
        .iter()
        .find_map(|p| std::fs::read(p).ok())
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok());
    Some(match canned {
        None => Err((false, "rig mode: no network".into())),
        Some(v) => match v["status"].as_u64() {
            Some(200) => v["data"].as_object().cloned().ok_or_else(|| (false, "rig mode: the canned key check has no data".into())),
            Some(401 | 403) => Err((true, crate::openrouter::KEY_REFUSED.into())),
            other => Err((false, format!("openrouter.ai answered {} for the key check", other.unwrap_or(0)))),
        },
    })
}

/// How long the rig's canned OpenRouter key check for `lane` takes to
/// answer (`"delay_ms"` in the same file; a proof's slow provider). The
/// answer itself is read before the wait, as a real request is sent before
/// its reply. None outside rig mode or without one.
#[logged]
pub fn openrouter_key_delay(lane: &str) -> Option<std::time::Duration> {
    let home = RIG.get().cloned().flatten()?;
    let dir = home.join("rig-usage");
    [dir.join(format!("openrouter-key@{lane}.json")), dir.join("openrouter-key.json")]
        .iter()
        .find_map(|p| std::fs::read(p).ok())
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
        .and_then(|v| v["delay_ms"].as_u64())
        .map(std::time::Duration::from_millis)
}

/// The OpenRouter catalog in rig mode: what
/// `<root>\rig-home\rig-usage\openrouter-models.json` holds, the body of
/// `GET /api/v1/models` (`{"data": [...]}`), and no network when there is no
/// such file. None outside rig mode (the real catalog).
#[logged]
pub fn openrouter_models() -> Option<std::result::Result<serde_json::Value, String>> {
    let home = RIG.get().cloned().flatten()?;
    Some(
        std::fs::read(home.join("rig-usage").join("openrouter-models.json"))
            .ok()
            .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
            .ok_or_else(|| "rig mode: no network".to_string()),
    )
}

#[cfg(debug_assertions)]
pub use routes::tool;

#[cfg(debug_assertions)]
mod routes {
    use std::sync::Arc;

    use axum::extract::State;
    use axum::Json;
    use serde::Deserialize;
    use serde_json::{json, Value};

    use crate::engine::Engine;
    use crate::http::error::{ApiError, ApiResult};
    use crate::runtime::Caller;

    #[derive(Deserialize, Debug)]
    pub struct ToolCall {
        org: String,
        agent: String,
        tool: String,
        #[serde(default)]
        args: Value,
        /// stands in for the CLI's tool-use id (`orgtree_send_file` keys its delivery on it)
        tool_use_id: Option<String>,
    }

    /// One `orgtree_*` tool call as a live agent, exactly as its CLI's
    /// `mcp_message` would make it: `{ok, text, json}` (`json` when the
    /// answer parses). Served only in rig mode.
    #[logged]
    pub async fn tool(State(e): State<Arc<Engine>>, Json(b): Json<ToolCall>) -> ApiResult<Json<Value>> {
        if !super::active() {
            return Err(ApiError::not_found("no route: rig mode is off"));
        }
        let o = crate::http::orgs::org(&e, &b.org)?;
        let client = e.db.get().await?;
        let row = client
            .query_opt("SELECT id, name FROM ot.agents WHERE org_id = $1 AND name = $2 AND state = 'live'", &[&o.id, &b.agent])
            .await?
            .ok_or_else(|| ApiError::not_found(format!("no live agent named {} in {}", b.agent, o.slug)))?;
        drop(client);
        let caller = Caller { org_id: o.id, org_slug: o.slug.clone(), agent_id: row.get(0), name: row.get(1) };
        let span = crate::trace::request_from(&crate::trace::agent_client(caller.agent_id, &caller.name), crate::trace::current_rq().as_deref());
        let args = if b.args.is_null() { json!({}) } else { b.args.clone() };
        let (ok, text) = tracing::Instrument::instrument(
            crate::tools::call_tool(&e, &caller, &b.tool, &args, b.tool_use_id.as_deref()),
            span,
        )
        .await;
        let parsed = serde_json::from_str::<Value>(&text).ok();
        Ok(Json(json!({ "ok": ok, "text": text, "json": parsed })))
    }
}

#[cfg(test)]
mod reach_tests {
    #[test]
    #[nolog]
    fn a_script_can_only_list_loopback_hubs() {
        let list = "http://127.0.0.1:7401, http://127.0.0.1:7402,https://hub.example.com,http://10.0.0.5:7370,http://127.0.0.1:7403/x";
        assert!(super::listed(list, "http://127.0.0.1:7401"));
        assert!(super::listed(list, "http://127.0.0.1:7402"));
        for other in ["http://127.0.0.1:7404", "https://hub.example.com", "http://10.0.0.5:7370", "http://127.0.0.1:7403/x", ""] {
            assert!(!super::listed(list, other), "{other}");
        }
    }
}
