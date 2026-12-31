//! Providers: the CLIs this machine has (Claude Code, Codex, Antigravity,
//! Muse Code), the OpenRouter lane, their sign-in state, and the tiers each
//! offers. Discovery runs in the background and publishes the `providers` value.

pub mod agy_models;
mod agy_profiles;
pub mod claude_models;
pub mod catalog;
pub mod fast_mode;
pub mod agy_auth;
mod codex_models;
pub mod status_refresh;
pub mod muse_models;
pub mod mcp;
pub(crate) mod plugins;
pub(crate) mod skills;
pub use mcp::McpRegistry;
pub(crate) use mcp::jsonc;

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use arc_swap::ArcSwap;
use serde_json::{json, Value};

use crate::engine::Engine;
use crate::winproc;

#[derive(Clone, Debug, Default)]
pub struct CliStatus {
    pub installed: bool,
    pub path: Option<PathBuf>,
    pub version: Option<String>,
    pub source: String,
    pub connected: bool,
    pub email: Option<String>,
    pub kind: Option<String>,
}

#[derive(Clone)]
pub struct State {
    pub catalog: Arc<catalog::Catalog>,
    pub claude: CliStatus,
    pub codex: CliStatus,
    pub agy: CliStatus,
    /// Silent check's explicit sign-out result; transient failures remain unknown.
    pub agy_signed_out: Option<bool>,
    /// OpenRouter favorites: (tier, seat, model id, label, color, letter, display name)
    pub openrouter: Vec<(String, f64, String, String, String, String, String)>,
    /// models the Antigravity account lists (conditional tiers)
    pub agy_models: Vec<String>,
    pub agy_model_principal: Option<agy_auth::Principal>,
    pub codex_efforts: std::collections::BTreeMap<String, Vec<String>>,
    pub codex_fast_modes: std::collections::BTreeMap<String, String>,
    /// Codex models that take sound (`model/list` input modalities)
    pub codex_hears: std::collections::BTreeSet<String>,
    pub codex_efforts_error: Option<String>,
    pub muse: CliStatus,
    /// Completed OpenCode discovery requires ACP negotiation. Before that first
    /// result, admission may locate the binary; launch still negotiates ACP.
    pub opencode: CliStatus,
    /// an OpenCode that was found but cannot be used now, and why
    /// (`runtime::opencode_check`); `opencode` is then empty
    pub opencode_fault: Option<(PathBuf, crate::runtime::opencode_check::Fault)>,
    /// what the last Muse metadata host reported (schema, sign-in, catalog)
    pub muse_probe: Option<MuseDiscovery>,
    pub muse_error: Option<String>,
    /// the first sign-in check (`discover`) has landed. Until it does, a
    /// provider that reads as signed out has not been checked yet: staffing
    /// surfaces say "checking sign-ins" rather than "not signed in".
    pub probed: bool,
}

impl Default for State {
    #[nolog]
    fn default() -> Self {
        Self {
            catalog: catalog::shipped_arc(),
            claude: Default::default(),
            codex: Default::default(),
            agy: Default::default(),
            agy_signed_out: None,
            openrouter: Vec::new(),
            agy_models: Vec::new(),
            agy_model_principal: None,
            codex_efforts: Default::default(),
            codex_fast_modes: Default::default(),
            codex_hears: Default::default(),
            codex_efforts_error: None,
            muse: Default::default(),
            opencode: Default::default(),
            opencode_fault: None,
            muse_probe: None,
            muse_error: None,
            probed: false,
        }
    }
}

/// The last Muse metadata read and when it was taken.
#[derive(Clone, Debug)]
pub struct MuseDiscovery {
    pub at: chrono::DateTime<chrono::Utc>,
    pub probe: muse_models::MuseProbe,
}

#[derive(Default)]
pub struct Providers {
    status_read: status_refresh::Gate,
    pub(crate) opencode_checks: crate::runtime::opencode_check::Checks,
    pub state: ArcSwap<State>,
    pub agy_auth: agy_auth::AuthGate,
    /// Installed harness user MCP definitions, re-read when sources change
    mcp: ArcSwap<McpRegistry>,
    skills: ArcSwap<skills::Registry>,
    pub(crate) skill_retention: skills::retention::Retention,
    /// each registered Muse login's last own metadata read (account id →
    /// read): what it offers, as the login itself said (the user's own login
    /// is `State::muse_probe`)
    muse_logins: ArcSwap<std::collections::HashMap<String, MuseLoginRead>>,
    /// each Claude login's own model list, as its CLI last answered `initialize`
    /// (`CLAUDE_OWN` for the engine's own sign-in, else the account id). Memory
    /// only: empty after a restart until a CLI starts on the login again.
    claude_logins: ArcSwap<std::collections::HashMap<String, ClaudeLoginRead>>,
    agy_profiles: agy_profiles::Profiles,
    /// when `agy models` was last read: held across a read, so at most one
    /// runs and a caller arriving meanwhile reuses its answer
    agy_models_read: tokio::sync::Mutex<Option<(std::time::Instant, Option<agy_auth::Principal>)>>,
    /// the checked sign-in (login and credential) the registry was last re-read
    /// for on its own, after a sign-in change: at most one such read each
    agy_models_rechecked: std::sync::Mutex<Option<agy_auth::CatalogIdentity>>,
    /// live agents on a tier the model list doesn't hold, as this start found them (`find_missing_tiers`)
    missing_tiers: ArcSwap<Vec<Value>>,
}

/// At start: the live agents that cannot run because the model list doesn't hold their tier (one the user added to
/// `model-catalog.json` and took out again). Logged, and shown with the file's errors in App settings > Providers.
#[logged]
pub async fn find_missing_tiers(engine: &Engine) -> anyhow::Result<()> {
    let rows = engine.db.get().await?.query(
        "SELECT a.tier, o.slug, a.name FROM ot.agents a JOIN ot.orgs o ON o.id = a.org_id
          WHERE a.state = 'live' AND a.kind <> 'project' AND o.state = 'active' ORDER BY 1, 2, 3", &[]).await?;
    let found = missing_tiers_of(&engine.catalog, rows.iter().map(|r| (r.get(0), r.get(1), r.get(2))));
    for m in &found {
        tracing::warn!(tier = %m["tier"], agents = %m["agents"], "agents cannot start: their model is not in the model list");
    }
    engine.providers.missing_tiers.store(Arc::new(found));
    Ok(())
}

#[nolog]
fn missing_tiers_of(cat: &catalog::Catalog, seats: impl Iterator<Item = (String, String, String)>) -> Vec<Value> {
    let mut by: std::collections::BTreeMap<String, Vec<Value>> = Default::default();
    for (tier, org, name) in seats.filter(|(t, ..)| cat.tier_provider(t).is_none()) {
        by.entry(tier).or_default().push(json!({ "org": org, "name": name }));
    }
    by.into_iter().map(|(tier, agents)| json!({ "tier": tier, "why": cat.missing_tier(&tier), "agents": agents })).collect()
}

/// One registered Muse login's catalog as its own metadata read last saw it.
#[derive(Clone, Debug)]
pub struct MuseLoginRead {
    pub at: chrono::DateTime<chrono::Utc>,
    pub catalog: Option<muse_models::MuseCatalog>,
    pub signed_in: Option<bool>,
    /// why the read failed (the catalog is then the previous read's, if any)
    pub error: Option<String>,
}

/// One Claude login's model list as its own CLI last gave it.
#[derive(Clone, Debug)]
pub struct ClaudeLoginRead {
    pub at: chrono::DateTime<chrono::Utc>,
    pub models: claude_models::Models,
}

/// The key of the engine's own Claude sign-in in the per-login lists.
pub const CLAUDE_OWN: &str = "";

/// What a Claude login offers for one conditional tier, by its own list.
#[derive(Clone, Debug)]
pub enum ClaudeOffer {
    Offered(claude_models::Row),
    NotOffered(String),
    /// no CLI has answered on this login yet, or the list was read under another sign-in: never inferred
    Unknown(String),
}

/// What a Muse login offers for one model, by its own catalog.
#[derive(Clone, Debug)]
pub enum MuseOffer {
    Offered(muse_models::MuseModel),
    NotOffered(String),
    /// never read, or its last read failed: entitlement is not inferred
    Unknown(String),
}

#[logged]
impl Providers {
    #[nolog]
    pub fn with_catalog(catalog: Arc<catalog::Catalog>) -> Self {
        let mut p = Self::default();
        p.state = ArcSwap::from_pointee(State { catalog, ..State::default() });
        p
    }

    pub fn openrouter_tiers(&self) -> Vec<(String, f64, String)> {
        self.state.load().openrouter.iter().map(|(t, s, m, _, _, _, _)| (t.clone(), *s, m.clone())).collect()
    }
    pub fn claude_path(&self) -> Option<PathBuf> {
        self.state.load().claude.path.clone()
    }
    pub fn codex_path(&self) -> Option<PathBuf> {
        self.state.load().codex.path.clone()
    }
    pub fn agy_path(&self) -> Option<PathBuf> {
        self.state.load().agy.path.clone()
    }
    pub fn muse_path(&self) -> Option<PathBuf> {
        self.state.load().muse.path.clone()
    }

    /// The signed-in Muse account's catalog row for `model`, when its
    /// authenticated catalog offers it (never a bundled row).
    pub fn muse_model(&self, model: &str) -> Option<muse_models::MuseModel> {
        self.state.load().muse_probe.as_ref()?.probe.catalog.as_ref()?.offered(model).cloned()
    }

    /// Cached user MCP definitions. Secret-bearing; never log the result.
    #[nolog]
    pub fn mcp_registry(&self) -> Arc<McpRegistry> {
        mcp::discover(self, false)
    }

    /// Explicit rediscovery; does not touch any running process.
    #[nolog]
    pub fn refresh_mcp_registry(&self) -> Arc<McpRegistry> {
        mcp::discover(self, true)
    }

    #[nolog]
    pub fn skills_registry(&self) -> Arc<skills::Registry> { skills::discover(self, false) }

    #[nolog]
    pub fn refresh_skills_registry(&self) -> Arc<skills::Registry> { skills::discover(self, true) }

}

fn home() -> PathBuf {
    crate::rig::home_dir().unwrap_or_else(|| PathBuf::from("."))
}

#[logged]
pub fn which(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        for ext in ["exe", "cmd", "bat", ""] {
            let p = if ext.is_empty() { dir.join(name) } else { dir.join(format!("{name}.{ext}")) };
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

/// Prefer the real executable behind npm's `claude.cmd` shim.
#[logged]
pub fn locate_claude() -> Option<(PathBuf, String)> {
    if crate::rig::active() {
        return crate::rig::cli_bin("ORGTREE_CLAUDE_BIN");
    }
    if let Ok(p) = std::env::var("ORGTREE_CLAUDE_BIN") {
        let p = PathBuf::from(p);
        if p.is_file() {
            return Some((p, "env".into()));
        }
    }
    known_claude(&home(), dirs::data_dir().as_deref())
        .or_else(|| which("claude"))
        .map(|p| (p, "path".into()))
}

/// Known installs independent of the launching process's PATH.
#[nolog]
fn known_claude(profile: &Path, appdata: Option<&Path>) -> Option<PathBuf> {
    if let Some(appdata) = appdata {
        let exe = appdata.join("npm").join("node_modules").join("@anthropic-ai").join("claude-code").join("bin").join("claude.exe");
        if exe.is_file() {
            return Some(exe);
        }
    }
    let local = profile.join(".local").join("bin").join(crate::util::exe_name("claude"));
    if local.is_file() {
        return Some(local);
    }
    #[cfg(windows)]
    if let Some(appdata) = appdata {
        let shim = appdata.join("npm").join("claude.cmd");
        if shim.is_file() {
            return Some(shim);
        }
    }
    None
}

#[logged]
pub fn locate_codex() -> Option<(PathBuf, String)> {
    if crate::rig::active() {
        return crate::rig::cli_bin("ORGTREE_CODEX_BIN");
    }
    if let Ok(p) = std::env::var("ORGTREE_CODEX_BIN") {
        let p = PathBuf::from(p);
        if p.is_file() {
            return Some((p, "env".into()));
        }
    }
    if let Some(appdata) = dirs::data_dir() {
        let base = appdata.join("npm").join("node_modules").join("@openai").join("codex");
        for cand in [
            base.join("node_modules").join("@openai").join("codex-win32-x64").join("vendor").join("x86_64-pc-windows-msvc").join("codex").join("codex.exe"),
            base.join("vendor").join("x86_64-pc-windows-msvc").join("codex").join("codex.exe"),
        ] {
            if cand.is_file() {
                return Some((cand, "path".into()));
            }
        }
    }
    // PATH first: it is the user's own choice of Codex when it names one
    which("codex").or_else(|| known_codex(&home(), !cfg!(windows))).map(|p| (p, "path".into()))
}

/// Codex installs independent of the launching process's PATH, on macOS and
/// Linux: `~/.local/bin/codex` (where its installer links it), then the
/// standalone package itself. The engine's PATH is the login shell's plus the
/// usual folders, but a desktop started by another launcher (Steam) can hand
/// it less; `known_claude` does the same for Claude Code. `posix` is false on
/// Windows, which keeps its own lookups (a parameter, so both cases are tested
/// on every platform).
#[nolog]
fn known_codex(profile: &Path, posix: bool) -> Option<PathBuf> {
    if !posix {
        return None;
    }
    [
        profile.join(".local").join("bin").join("codex"),
        profile.join(".codex").join("packages").join("standalone").join("current").join("bin").join("codex"),
    ]
    .into_iter()
    .find(|p| p.is_file())
}

#[logged]
pub fn locate_agy() -> Option<(PathBuf, String)> {
    if crate::rig::active() {
        return crate::rig::cli_bin("ORGTREE_AGY_BIN");
    }
    if let Some(local) = dirs::data_local_dir() {
        let p = local.join("agy").join("bin").join("agy.exe");
        if p.is_file() {
            return Some((p, "path".into()));
        }
    }
    which("agy").map(|p| (p, "path".into()))
}

/// The Muse Code binary (never its updater launcher): the folder its
/// installer uses (`%LOCALAPPDATA%\Programs\muse`), else the folder of a
/// `muse` launcher on PATH. `ORGTREE_MUSE_BIN` names one explicitly.
#[logged]
pub fn locate_muse() -> Option<(PathBuf, String)> {
    if crate::rig::active() {
        return crate::rig::cli_bin("ORGTREE_MUSE_BIN");
    }
    if let Ok(p) = std::env::var("ORGTREE_MUSE_BIN") {
        let p = PathBuf::from(p);
        if p.is_file() {
            return Some((p, "env".into()));
        }
    }
    if let Some(local) = dirs::data_local_dir() {
        if let Some(p) = muse_models::bin_in(&local.join("Programs").join("muse")) {
            return Some((p, "path".into()));
        }
    }
    let launcher = which("muse")?;
    muse_models::bin_in(launcher.parent()?).map(|p| (p, "path".into()))
}

#[logged]
async fn version_of(path: &PathBuf) -> Option<String> {
    let mut cmd = tokio::process::Command::new(path);
    cmd.arg("--version").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    winproc::no_window(&mut cmd);
    let out = tokio::time::timeout(Duration::from_secs(20), cmd.output()).await.ok()?.ok()?;
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let v = s.split_whitespace().find(|w| w.chars().next().map(|c| c.is_ascii_digit()).unwrap_or(false))?;
    Some(v.to_string())
}

#[logged]
pub(crate) fn claude_identity(config_dir: Option<&PathBuf>) -> (bool, Option<String>) {
    let dir = config_dir.cloned().unwrap_or_else(|| home().join(".claude"));
    let creds = dir.join(".credentials.json");
    let connected = creds.is_file();
    let cfg = match config_dir {
        Some(d) => d.join(".claude.json"),
        None => home().join(".claude.json"),
    };
    let email = std::fs::read_to_string(cfg)
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| v.pointer("/oauthAccount/emailAddress").and_then(Value::as_str).map(str::to_string));
    (connected || email.is_some(), email)
}

/// The machine's own Codex home (`~/.codex`).
#[logged]
pub(crate) fn codex_default_home() -> PathBuf {
    home().join(".codex")
}

#[logged]
pub(crate) fn codex_identity(home_dir: Option<&PathBuf>) -> (bool, Option<String>, Option<String>) {
    let dir = home_dir.cloned().unwrap_or_else(|| home().join(".codex"));
    let auth = std::fs::read_to_string(dir.join("auth.json")).ok().and_then(|s| serde_json::from_str::<Value>(&s).ok());
    match auth {
        Some(a) => {
            let kind = if a.get("tokens").map(|t| !t.is_null()).unwrap_or(false) { "chatgpt" } else { "api-key" };
            let email = a
                .pointer("/tokens/id_token")
                .and_then(Value::as_str)
                .and_then(jwt_email);
            (true, email, Some(kind.to_string()))
        }
        None => (false, None, None),
    }
}

fn jwt_email(token: &str) -> Option<String> {
    use base64::Engine as _;
    let payload = token.split('.').nth(1)?;
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(payload.trim_end_matches('=')).ok()?;
    let v: Value = serde_json::from_slice(&bytes).ok()?;
    v.get("email").and_then(Value::as_str).map(str::to_string)
}

#[logged]
pub async fn discover(engine: &Arc<Engine>) {
    refresh_status(engine, status_refresh::Scope::All).await;
}

/// First enabled, signed-in registered OpenAI account's `CODEX_HOME`, used when
/// the primary `~/.codex` login is signed out or its capability probe fails.
#[logged]
fn codex_fallback_home(engine: &Engine) -> Option<(String, PathBuf)> {
    let safe = crate::mailhub::safe_start();
    let canon = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let root = safe.then(|| canon(&engine.cfg.data_root));
    engine
        .accounts
        .view()
        .all()
        .into_iter()
        .find_map(|a| {
            if a.provider != catalog::OPENAI
                || crate::accounts::is_ambient(a)
                || !a.enabled
                || a.is_apikey()
                || a.auth == "signed_out"
                || a.auth == "unauthenticated"
            {
                return None;
            }
            let dir = a.config_dir.as_deref().map(str::trim).filter(|s| !s.is_empty())?;
            if crate::accounts::ambient_dir(catalog::OPENAI, Some(dir)) {
                return None;
            }
            let path = PathBuf::from(dir);
            if let Some(root) = &root {
                if !canon(&path).starts_with(root) {
                    return None;
                }
            }
            if !codex_identity(Some(&path)).0 {
                return None;
            }
            Some((a.id.clone(), path))
        })
}

/// Probe Codex model capabilities (`efforts` and `fast_modes`): try the primary
/// `~/.codex` login when signed in; if primary is signed out or its probe fails,
/// fall back to the first enabled, signed-in registered OpenAI account
/// (`CODEX_HOME = config_dir`).
#[logged]
async fn probe_codex_capabilities(
    engine: &Engine,
    exe: &Path,
    primary_connected: bool,
) -> (codex_models::Capabilities, Option<String>) {
    let primary_err = if primary_connected {
        match codex_models::probe(exe, None).await {
            Ok(capabilities) if !capabilities.efforts.is_empty() => {
                return (capabilities, None);
            }
            Ok(_) => Some("Codex model/list returned no models".to_string()),
            Err(e) => Some(e.to_string()),
        }
    } else {
        None
    };
    if let Some((account_id, fallback_dir)) = codex_fallback_home(engine) {
        match codex_models::probe(exe, Some(&fallback_dir)).await {
            Ok(capabilities) if !capabilities.efforts.is_empty() => {
                tracing::info!(
                    account = %account_id,
                    primary_connected,
                    "Codex capability discovery used registered OpenAI account fallback"
                );
                return (capabilities, None);
            }
            Ok(_) => {
                let msg = match primary_err {
                    Some(e) => format!(
                        "Codex model capabilities unavailable: {e}; fallback {account_id}: Codex model/list returned no models"
                    ),
                    None => format!(
                        "Codex model capabilities unavailable (fallback {account_id}): Codex model/list returned no models"
                    ),
                };
                return (Default::default(), Some(msg));
            }
            Err(e) => {
                let msg = match primary_err {
                    Some(pe) => format!("Codex model capabilities unavailable: {pe}; fallback {account_id}: {e}"),
                    None => format!("Codex model capabilities unavailable (fallback {account_id}): {e}"),
                };
                return (Default::default(), Some(msg));
            }
        }
    }
    let err = match primary_err {
        Some(e) => format!("Codex model capabilities unavailable: {e}"),
        None => "Codex model capabilities unavailable: primary login is signed out".to_string(),
    };
    (Default::default(), Some(err))
}

/// Same checks as periodic discovery, shared with explicit refresh and login verification.
#[logged]
pub async fn refresh_status(engine: &Arc<Engine>, scope: status_refresh::Scope) {
    engine.providers.status_read.run(scope, || discover_status(engine, scope, false)).await;
}

/// Explicit user Refresh from App settings → Providers: permits one rate-limited
/// `agy login --status` recheck of a non-prompted `untrusted` hold on the
/// default Google login.
#[logged]
pub async fn refresh_status_forced(engine: &Arc<Engine>, scope: status_refresh::Scope) {
    engine.providers.status_read.run_forced(scope, || discover_status(engine, scope, true)).await;
}

#[logged]
async fn discover_status(engine: &Arc<Engine>, scope: status_refresh::Scope, user_forced: bool) {
    use status_refresh::Scope;
    engine.providers.skills_registry();
    let mut st = State::clone(&engine.providers.state.load());
    if scope.includes(Scope::Claude) {
        st.claude = CliStatus::default();
        if let Some((p, src)) = locate_claude() {
            let (connected, email) = claude_identity(None);
            st.claude = CliStatus {
                installed: true,
                version: version_of(&p).await,
                path: Some(p),
                source: src,
                connected,
                email,
                kind: Some("subscription".into()),
            };
        }
    }
    if scope.includes(Scope::Codex) {
        st.codex = CliStatus::default();
        st.codex_efforts.clear();
        st.codex_fast_modes.clear();
        st.codex_hears.clear();
        st.codex_efforts_error = None;
        if let Some((p, src)) = locate_codex() {
            let (connected, email, kind) = codex_identity(None);
            let (capabilities, error) = probe_codex_capabilities(engine, &p, connected).await;
            st.codex_efforts = capabilities.efforts;
            st.codex_fast_modes = capabilities.fast_modes;
            st.codex_hears = capabilities.hears;
            st.codex_efforts_error = error;
            st.codex =
                CliStatus { installed: true, version: version_of(&p).await, path: Some(p), source: src, connected, email, kind };
        }
    }
    if scope.includes(Scope::Google) {
        let was_connected = engine.providers.state.load().agy.connected;
        st.agy = CliStatus::default();
        st.agy_signed_out = None;
        if let Some((p, src)) = locate_agy() {
            // the email comes from the usage probe's own CLI log (set_agy_email)
            // or from `agy login --status` during an explicit user Refresh.
            let prev = engine.providers.state.load().agy.clone();
            // The version never depends on sign-in (Settings → Harnesses showed
            // "unknown" for every signed-out or latched install).
            let version = agy_auth::version_cached(engine, &p).await
                .or_else(|| prev.version.clone().filter(|_| prev.path.as_deref() == Some(p.as_path())));
            let (connected, signed_out, waits_windows, checked_email) = if user_forced {
                match agy_auth::user_preflight(engine, &p).await {
                    Ok((_, who)) => (true, Some(false), false, who),
                    Err(e @ agy_auth::Failure::SignedOut) => (false, Some(true), e.waits_for_sign_in(), None),
                    Err(e) => (false, None, e.waits_for_sign_in(), None),
                }
            } else {
                match agy_auth::preflight(engine, &p).await {
                    Ok(_) => (true, Some(false), false, None),
                    Err(e @ agy_auth::Failure::SignedOut) => (false, Some(true), e.waits_for_sign_in(), None),
                    Err(e) => (false, None, e.waits_for_sign_in(), None),
                }
            };
            st.agy_signed_out = signed_out;
            let now_connected = connected && agy_auth::blocked(engine).is_none();
            if !now_connected && !waits_windows {
                agy_auth::note_unhealthy(engine, &agy_auth::Login::Primary);
            }
            st.agy = CliStatus {
                installed: true,
                version,
                path: Some(p),
                source: src,
                connected: now_connected,
                email: if now_connected { checked_email.or(prev.email) } else { None },
                kind: if now_connected { prev.kind } else { None },
            };
            if now_connected {
                if user_forced && !was_connected {
                    let eng = engine.clone();
                    tokio::spawn(async move {
                        let v = crate::usage::antigravity(&eng, true).await;
                        crate::usage::publish(&eng, "google", &v);
                    });
                }
                let recovered = agy_auth::take_recovery_wake(engine, &agy_auth::Login::Primary, user_forced);
                if user_forced || recovered {
                    crate::runtime::recovery::clear_google_parked_login(engine, &agy_auth::Login::Primary).await;
                }
                if recovered {
                    crate::accounts::wake_waiting(engine, crate::accounts::Waiting::Native("google".into())).await;
                }
            }
        }
    }
    if scope.includes(Scope::Muse) {
        st.muse = CliStatus::default();
        st.muse_probe = None;
        st.muse_error = None;
        if let Some((status, found, error)) = discover_muse(engine).await {
            st.muse = status;
            st.muse_probe = found;
            st.muse_error = error;
        }
    }
    if scope == Scope::All {
        crate::runtime::opencode_check::on_provider_pass(engine).await;
        st.openrouter = openrouter_favorites(engine);
    }
    // the agy registry is read when it matters (start, and each opened model
    // choice: `refresh_agy_models`), never by this periodic pass
    let first = !engine.providers.state.load().probed;
    engine.providers.state.rcu(|current| status_refresh::merge_status(current, &st, scope));
    publish(engine);
    if scope.includes(Scope::Google) {
        agy_auth::wake_if_newly_held(engine, &agy_auth::Login::Primary).await;
    }
    claude_logins_prune(engine);
    if first && scope == Scope::All {
        refresh_agy_models(engine).await;
    }
}

/// The Muse part of discovery: the binary, then one metadata read of the
/// user's own login (catalog, sign-in and cached usage observation). A
/// failed read keeps the last good one, dated, with the failure beside it.
/// Not logged: the status carries the account label.
#[nolog]
async fn discover_muse(engine: &Arc<Engine>) -> Option<(CliStatus, Option<MuseDiscovery>, Option<String>)> {
    let (p, src) = locate_muse()?;
    let version = muse_models::installed_version(&p).or(version_of(&p).await);
    match muse_probe_with(engine, &p, None).await {
        Ok(probe) => {
            let catalog = probe.catalog.as_ref();
            tracing::info!(
                version = ?probe.server_version, fingerprint = ?probe.fingerprint,
                verified = muse_models::verified(probe.fingerprint.as_deref()), account = ?probe.account_state,
                catalog = ?catalog.map(|c| &c.source),
                offered = ?catalog.map(|c| c.models.iter().filter(|m| m.account_row).map(|m| m.id.clone()).collect::<Vec<_>>()),
                "Muse discovery"
            );
            // an unknown sign-in (the read was refused) is not "signed out"
            let connected = match probe.account_state.as_deref() {
                Some("loggedOut") => false,
                Some(_) => true,
                None => catalog.is_some_and(|c| c.source == "providerCatalog"),
            };
            let kind = match probe.account_state.as_deref() {
                Some("apiKey") => Some("api-key".to_string()),
                Some("accountLogin") => Some("subscription".to_string()),
                other => other.map(str::to_string),
            };
            crate::usage::muse_probed(engine, None, &probe).await;
            let status = CliStatus { installed: true, version, path: Some(p), source: src, connected, email: probe.label.clone(), kind };
            Some((status, Some(MuseDiscovery { at: chrono::Utc::now(), probe }), None))
        }
        Err(e) => {
            tracing::warn!(error = %format!("{e:#}"), "Muse discovery failed");
            let prev = engine.providers.state.load_full();
            let status = CliStatus { installed: true, version, path: Some(p), source: src, ..prev.muse.clone() };
            Some((status, prev.muse_probe.clone(), Some(format!("Muse capabilities unavailable: {e:#}"))))
        }
    }
}

/// One metadata read of a Muse login: the user's own (`root` None) or a
/// managed one whose config and data roots live under `root`.
#[nolog] // its answer carries the account label
pub async fn muse_probe_login(engine: &Engine, root: Option<&str>) -> anyhow::Result<muse_models::MuseProbe> {
    let exe = match engine.providers.muse_path() {
        Some(p) => p,
        None => tokio::task::spawn_blocking(locate_muse)
            .await
            .ok()
            .flatten()
            .map(|(p, _)| p)
            .ok_or_else(|| anyhow::anyhow!("Muse Code is not installed"))?,
    };
    muse_probe_with(engine, &exe, root).await
}

#[nolog]
async fn muse_probe_with(engine: &Engine, exe: &std::path::Path, root: Option<&str>) -> anyhow::Result<muse_models::MuseProbe> {
    let dir = engine.cfg.path("profiles").join("muse-discovery");
    std::fs::create_dir_all(&dir)?;
    let env = muse_models::clean_env(&muse_models::login_env(root.map(std::path::Path::new)));
    muse_models::probe(exe, &env, &dir).await
}

/// An API-key Muse login's own roots (`config`, `data`): never the user's own
/// Muse roots, where the subscription sign-in and its sessions live, so a key
/// seat neither sees that sign-in nor resumes its sessions (Codex keys get
/// their own home the same way).
#[nolog]
pub fn muse_key_root(engine: &Engine, account: &str) -> std::path::PathBuf {
    engine.cfg.path("profiles").join(format!("muse-key-{account}"))
}

/// The environment a registered Muse login runs with: a profile's own roots,
/// or an API key in its own roots. Not logged: it carries the key.
#[nolog]
pub fn muse_account_env(engine: &Engine, a: &crate::accounts::AccountInfo, key: Option<&str>) -> anyhow::Result<Vec<(String, String)>> {
    if a.is_apikey() {
        let key = key.ok_or_else(|| anyhow::anyhow!("the API-key account has no key stored"))?;
        let root = muse_key_root(engine, &a.id);
        for sub in ["config", "data"] {
            std::fs::create_dir_all(root.join(sub))?;
        }
        let mut env = muse_models::login_env(Some(&root));
        env.push(("META_API_KEY".into(), key.to_string()));
        Ok(env)
    } else {
        Ok(muse_models::login_env(a.config_dir.as_deref().map(std::path::Path::new)))
    }
}

/// A Muse API-key login's stored key, by the rule a seat's own launch reads
/// it with (the account's key, unrestricted or this org's). Not logged: it is
/// the key.
#[nolog]
pub async fn muse_stored_key(engine: &Engine, account: &str, org_slug: &str) -> Option<String> {
    let client = engine.db.get().await.ok()?;
    let row = client
        .query_opt(
            "SELECT s.secret FROM ot.account_secrets s JOIN ot.accounts ac ON ac.id = s.account_id
              WHERE ac.id = $1 AND ac.provider = 'muse' AND ac.kind = 'apikey' AND coalesce(ac.origin_org, '') IN ('', $2)",
            &[&account, &org_slug],
        )
        .await
        .ok()??;
    row.get(0)
}

/// The catalog row a Muse seat on `account` may run (None: the user's own
/// login, as discovery read it). A registered login is asked with its own
/// metadata read, a profile in its roots and a key with itself: entitlement
/// is never borrowed from another login (user 2026-10-12 19:57Z), so an API
/// key is not assumed to offer what the subscription offers.
#[nolog] // the key
pub async fn muse_model_for(engine: &Engine, account: Option<&crate::accounts::AccountInfo>, key: Option<&str>, model: &str)
    -> anyhow::Result<Option<muse_models::MuseModel>> {
    let Some(a) = account else { return Ok(engine.providers.muse_model(model)) };
    let probe = muse_login_probe(engine, a, key).await?;
    if probe.account_state.as_deref() == Some("loggedOut") {
        anyhow::bail!("the Muse account {} is not signed in", a.id);
    }
    Ok(probe.catalog.as_ref().and_then(|c| c.offered(model)).cloned())
}

/// One metadata read of a registered Muse login (a profile in its roots, a
/// key with itself), kept as that login's catalog for placement checks.
/// Not logged: it handles the key.
#[nolog]
async fn muse_login_probe(engine: &Engine, a: &crate::accounts::AccountInfo, key: Option<&str>) -> anyhow::Result<muse_models::MuseProbe> {
    let read = async {
        let exe = engine.providers.muse_path().ok_or_else(|| anyhow::anyhow!("Muse Code is not installed"))?;
        let dir = engine.cfg.path("profiles").join("muse-discovery");
        std::fs::create_dir_all(&dir)?;
        let env = muse_models::clean_env(&muse_account_env(engine, a, key)?);
        muse_models::probe(&exe, &env, &dir).await
    }
    .await;
    muse_login_seen(engine, &a.id, read.as_ref().map_err(|e| format!("{e:#}")));
    read
}

/// Keep what one registered Muse login's own read said: its catalog and
/// sign-in, or why the read failed (an earlier catalog stays, dated).
#[nolog]
pub fn muse_login_seen(engine: &Engine, account: &str, read: Result<&muse_models::MuseProbe, String>) {
    let now = chrono::Utc::now();
    let offer = |e: &Engine| e.providers.muse_logins.load().get(account).map(|r| (r.catalog.clone(), r.signed_in, r.error.is_some()));
    let before = offer(engine);
    engine.providers.muse_logins.rcu(|cur| {
        let mut next = (**cur).clone();
        let entry = match &read {
            Ok(p) => MuseLoginRead {
                at: now,
                catalog: p.catalog.clone(),
                signed_in: p.account_state.as_deref().map(|s| s != "loggedOut"),
                error: None,
            },
            Err(e) => {
                let prev = cur.get(account);
                MuseLoginRead {
                    at: prev.map(|r| r.at).unwrap_or(now),
                    catalog: prev.and_then(|r| r.catalog.clone()),
                    signed_in: prev.and_then(|r| r.signed_in),
                    error: Some(e.clone()),
                }
            }
        };
        next.insert(account.to_string(), entry);
        next
    });
    // the hire and settings surfaces read every login's offer from the
    // providers payload: a changed one is pushed to the windows at once
    if offer(engine) != before {
        publish(engine);
    }
}

/// How long a registered login's read stands for a placement check before
/// it is read again (as often as its usage is probed).
pub const MUSE_LOGIN_FRESH: Duration = Duration::from_secs(300);

/// Read a registered Muse login again unless its last good read is recent;
/// at most `FALLBACK`-style bounded (10 s). Run before a transaction that
/// will judge a placement on it, never inside one. Not logged: the key.
#[nolog]
pub async fn muse_login_refresh(engine: &Engine, a: &crate::accounts::AccountInfo, org_slug: &str) {
    if a.provider != catalog::MUSE {
        return;
    }
    let fresh = engine.providers.muse_logins.load().get(&a.id).is_some_and(|r| {
        r.error.is_none() && (chrono::Utc::now() - r.at).to_std().is_ok_and(|age| age < MUSE_LOGIN_FRESH)
    });
    if fresh {
        return;
    }
    let key = if a.is_apikey() {
        match muse_stored_key(engine, &a.id, org_slug).await {
            Some(k) => Some(k),
            None => {
                muse_login_seen(engine, &a.id, Err("its API key is not stored for this organization".into()));
                return;
            }
        }
    } else {
        None
    };
    if tokio::time::timeout(Duration::from_secs(10), muse_login_probe(engine, a, key.as_deref())).await.is_err() {
        muse_login_seen(engine, &a.id, Err("its metadata read took longer than 10 s".into()));
    }
}

/// Read every registered Muse login `org_slug` may use whose last read is
/// not recent (before staffing answers or an op's transaction).
#[logged]
pub async fn muse_logins_refresh(engine: &Engine, org_slug: &str) {
    let view = engine.accounts.view();
    let logins: Vec<crate::accounts::AccountInfo> = view.all().into_iter()
        .filter(|a| a.provider == catalog::MUSE && a.enabled && a.available_to(Some(org_slug)))
        .cloned()
        .collect();
    for a in &logins {
        muse_login_refresh(engine, a, org_slug).await;
    }
}

/// What the Muse login a seat runs on offers for `model`, by its own catalog
/// as last read (None: the user's own login, read by discovery). Never a
/// provider request: placement checks run inside transactions.
#[logged]
pub fn muse_offer(engine: &Engine, account: Option<&crate::accounts::AccountInfo>, model: &str) -> MuseOffer {
    muse_catalogs(engine).offer(account, model)
}

/// Every Muse login's catalog as last read, taken at once (the user's own
/// login's discovery and each registered login's own read): what a builder
/// with no engine at hand asks (`MuseCatalogs::offer`, as `muse_offer`).
pub struct MuseCatalogs {
    state: Arc<State>,
    logins: Arc<std::collections::HashMap<String, MuseLoginRead>>,
}

#[logged]
pub fn muse_catalogs(engine: &Engine) -> MuseCatalogs {
    MuseCatalogs { state: engine.providers.state.load_full(), logins: engine.providers.muse_logins.load_full() }
}

#[logged]
impl MuseCatalogs {
    /// What `account` (None: the user's own login) offers for `model`, by
    /// that login's own catalog: never another login's, never inferred.
    pub fn offer(&self, account: Option<&crate::accounts::AccountInfo>, model: &str) -> MuseOffer {
        let Some(a) = account else {
            let st = &self.state;
            if st.muse_probe.as_ref().and_then(|d| d.probe.account_state.as_deref()) == Some("loggedOut") {
                return MuseOffer::NotOffered("the signed-in Muse login is signed out".into());
            }
            return match st.muse_probe.as_ref().and_then(|d| d.probe.catalog.as_ref()) {
                Some(c) => match c.offered(model) {
                    Some(m) => MuseOffer::Offered(m.clone()),
                    None => MuseOffer::NotOffered(format!("the signed-in Muse account does not offer {model}")),
                },
                None => MuseOffer::Unknown(st.muse_error.clone().unwrap_or_else(|| "the signed-in Muse account has not been read yet".into())),
            };
        };
        let Some(r) = self.logins.get(&a.id) else {
            return MuseOffer::Unknown(format!("what the Muse account {} offers has not been read yet", a.id));
        };
        if r.signed_in == Some(false) {
            return MuseOffer::NotOffered(format!("the Muse account {} is not signed in", a.id));
        }
        match (&r.catalog, &r.error) {
            (Some(c), None) => match c.offered(model) {
                Some(m) => MuseOffer::Offered(m.clone()),
                None => MuseOffer::NotOffered(format!("the Muse account {} does not offer {model}", a.id)),
            },
            (_, Some(e)) => MuseOffer::Unknown(format!("what the Muse account {} offers could not be read ({e})", a.id)),
            (None, None) => MuseOffer::Unknown(format!("the Muse account {} returned no catalog", a.id)),
        }
    }
}

/// The key a Claude seat's login has in the per-login lists: the account it is bound to, or the
/// engine's own sign-in (also for a row that points at that sign-in).
#[nolog]
pub fn claude_login_key(account: Option<&crate::accounts::AccountInfo>) -> String {
    match account {
        Some(a) if a.provider == catalog::CLAUDE && !a.ambient => a.id.clone(),
        _ => CLAUDE_OWN.to_string(),
    }
}

/// Keep what a Claude CLI answered `initialize` with on the login `key`
/// (`claude_login_key`): its selectable models and the sign-in it answered under.
/// An answer without a list changes nothing. The windows hear of it when a
/// conditional tier's offer changed. Not logged: the answer names the account.
#[nolog]
pub fn claude_login_seen(engine: &Engine, key: &str, answer: &Value) {
    let Some(models) = claude_models::parse(answer) else { return };
    let offers = |m: Option<&claude_models::Models>| -> Vec<&str> {
        engine.catalog.tiers().iter().filter(|t| t.provider == catalog::CLAUDE && t.conditional && m.is_some_and(|m| m.tier_row(t).is_some()))
            .map(|t| t.tier.as_str()).collect()
    };
    let before = engine.providers.claude_logins.load().get(key).map(|r| r.models.clone());
    if before.as_ref() != Some(&models) {
        let login = if key == CLAUDE_OWN { "own sign-in" } else { key };
        tracing::info!(login, rows = models.rows.len(), conditional = ?offers(Some(&models)), "Claude model list read from the CLI");
    }
    let republish = offers(before.as_ref()) != offers(Some(&models)) || before.as_ref().map(|m| &m.identity) != Some(&models.identity);
    let entry = ClaudeLoginRead { at: chrono::Utc::now(), models };
    engine.providers.claude_logins.rcu(|cur| {
        let mut next = (**cur).clone();
        next.insert(key.to_string(), entry.clone());
        next
    });
    if republish {
        publish(engine);
    }
}

/// Drop the lists of logins that are signed out, gone, or signed in as someone
/// else than the list was read under: signing in again starts from "not read".
#[logged]
pub fn claude_logins_prune(engine: &Engine) {
    let st = engine.providers.state.load();
    let view = engine.accounts.view();
    let stale = |key: &str, r: &ClaudeLoginRead| -> bool {
        if key == CLAUDE_OWN {
            return (st.probed && !st.claude.connected) || !r.models.read_under(st.claude.email.as_deref());
        }
        match view.get(key) {
            Some(a) => a.provider != catalog::CLAUDE || claude_signed_out(a) || !r.models.read_under(a.email.as_deref()),
            None => true,
        }
    };
    if !engine.providers.claude_logins.load().iter().any(|(k, r)| stale(k.as_str(), r)) {
        return;
    }
    engine.providers.claude_logins.rcu(|cur| {
        let mut next = (**cur).clone();
        next.retain(|k, r| !stale(k.as_str(), &*r));
        next
    });
    publish(engine);
}

#[nolog]
fn claude_signed_out(a: &crate::accounts::AccountInfo) -> bool {
    a.auth == "signed_out" || a.auth == "unauthenticated"
}

/// Every Claude login's list as last read, taken at once: what a builder
/// with no engine at hand asks (`ClaudeLists::offer`, as `claude_offer`).
pub struct ClaudeLists {
    state: Arc<State>,
    logins: Arc<std::collections::HashMap<String, ClaudeLoginRead>>,
}

#[logged]
pub fn claude_lists(engine: &Engine) -> ClaudeLists {
    ClaudeLists { state: engine.providers.state.load_full(), logins: engine.providers.claude_logins.load_full() }
}

#[logged]
impl ClaudeLists {
    /// What `account` (None: the engine's own sign-in) offers for the
    /// conditional Claude tier `tier`, by that login's own list: never
    /// another login's, never inferred. A tier that is not conditional is
    /// offered by every login.
    pub fn offer(&self, account: Option<&crate::accounts::AccountInfo>, tier: &str) -> ClaudeOffer {
        let Some(t) = self.state.catalog.tier(tier).filter(|t| t.provider == catalog::CLAUDE && t.conditional) else {
            return ClaudeOffer::Offered(claude_models::Row { value: self.state.catalog.model_for(tier, None), resolved: None, efforts: None, fast: None });
        };
        let name = catalog::display_name(t, None).unwrap_or_else(|| t.model.clone());
        let key = claude_login_key(account);
        let (who, email, out) = match account.filter(|_| key != CLAUDE_OWN) {
            Some(a) => (format!("the Claude account {}", a.id), a.email.clone(), claude_signed_out(a)),
            None => ("the signed-in Claude account".to_string(), self.state.claude.email.clone(), self.state.probed && !self.state.claude.connected),
        };
        if out {
            return ClaudeOffer::NotOffered(format!("{who} is not signed in"));
        }
        let Some(read) = self.logins.get(&key) else {
            return ClaudeOffer::Unknown(format!("what {who} offers has not been read yet (Orgtree reads it when an agent starts on that login)"));
        };
        if !read.models.read_under(email.as_deref()) {
            return ClaudeOffer::Unknown(format!("what {who} offers was read under another sign-in and has not been read again yet"));
        }
        match read.models.tier_row(t) {
            Some(row) => ClaudeOffer::Offered(row.clone()),
            None => ClaudeOffer::NotOffered(format!("{who} does not offer {name}")),
        }
    }
}

/// What the Claude login a seat runs on offers for `tier` (see `ClaudeLists::offer`).
/// Never a provider request: placement checks run inside transactions.
#[logged]
pub fn claude_offer(engine: &Engine, account: Option<&crate::accounts::AccountInfo>, tier: &str) -> ClaudeOffer {
    claude_lists(engine).offer(account, tier)
}

/// Whether the engine's own Claude sign-in offers `tier` (true for a tier that is not conditional).
#[logged]
pub fn claude_offered(engine: &Engine, tier: &str) -> bool {
    matches!(claude_offer(engine, None, tier), ClaudeOffer::Offered(_))
}

/// Whether some signed-in Claude login offers `tier`: the engine's own sign-in or a registered login switched
/// on, each by its own list. True for a Claude tier that is not conditional.
#[logged]
pub fn claude_somewhere(engine: &Engine, tier: &str) -> bool {
    !engine.catalog.claude_conditional(tier) || claude_offered(engine, tier) || !claude_logins_offering(engine, tier).is_empty()
}

/// The registered Claude logins, switched on, that offer the conditional tier `tier`, by their own lists.
#[logged]
pub fn claude_logins_offering(engine: &Engine, tier: &str) -> Vec<String> {
    let lists = claude_lists(engine);
    engine.accounts.view().all().into_iter()
        .filter(|a| a.provider == catalog::CLAUDE && !a.ambient && crate::accounts::active(engine, catalog::CLAUDE, Some(a)))
        .filter(|a| matches!(lists.offer(Some(a), tier), ClaudeOffer::Offered(_)))
        .map(|a| a.id.clone())
        .collect()
}

/// Before a transaction that will judge a Muse placement on the user's own
/// login: read it once (bounded) when discovery holds no catalog for it, as
/// a turn's launch does. A failed or slow read is the check's to report.
#[logged]
pub async fn muse_own_refresh(engine: &Arc<Engine>) {
    if engine.providers.state.load().muse_probe.as_ref().is_none_or(|d| d.probe.catalog.is_none())
        && tokio::time::timeout(Duration::from_secs(10), refresh_muse(engine)).await.is_err()
    {
        tracing::info!("Muse's own login: its metadata read took longer than 10 s");
    }
}

/// The effort names the seat's own login and model expose (`effort_names`
/// for every provider but Muse, whose names are the row of the exact model,
/// its pinned version included, in the catalog of the login it runs on).
#[logged]
pub fn effort_names_on(engine: &Engine, tier: &str, version: Option<&str>, account: Option<&crate::accounts::AccountInfo>) -> Option<Vec<String>> {
    if engine.catalog.claude_conditional(tier) {
        // the levels the login's own row names, in Claude Code's order; a row that names none, or a login not
        // read yet, takes the tier's configured Claude set
        if let ClaudeOffer::Offered(claude_models::Row { efforts: Some(levels), .. }) = claude_offer(engine, account.filter(|a| a.provider == catalog::CLAUDE), tier) {
            if !levels.is_empty() {
                return Some(catalog::EFFORTS.iter().filter(|e| levels.iter().any(|l| l == *e)).map(|e| e.to_string()).collect());
            }
        }
    }
    if !engine.catalog.is_muse(tier) {
        let st = engine.providers.state.load();
        return match version {
            Some(_) => model_effort_names(&st, tier, &engine.catalog.model_for(tier, version)),
            None => effort_names(&st, tier),
        };
    }
    match muse_offer(engine, account.filter(|a| a.provider == catalog::MUSE), &engine.catalog.model_for(tier, version)) {
        MuseOffer::Offered(row) => Some(catalog::MUSE_EFFORTS.iter().filter(|e| row.variants.iter().any(|v| v == *e)).map(|e| e.to_string()).collect()),
        _ => None,
    }
}

/// `check_effort` for the seat's own login, harness and exact model (see
/// `effort_names_on`); while those are not known, any harness name is
/// taken (the launch maps it to one the model lists).
#[logged]
pub fn check_effort_on(engine: &Engine, tier: &str, version: Option<&str>, account: Option<&crate::accounts::AccountInfo>,
    harness: Option<&str>, level: &str) -> anyhow::Result<()> {
    if level.is_empty() {
        return Ok(());
    }
    if catalog::is_langserver(tier) {
        let names = own_server_efforts(harness);
        if names.is_empty() {
            crate::refuse!(BadRequest, "{tier} has no effort setting on {}: a model on your own server takes one only with OpenCode",
                crate::harnesses::label(harness.unwrap_or("claude-code")));
        }
        if !names.contains(&level) {
            crate::refuse!(BadRequest, "{tier} takes the effort levels {}; {level} is not one of them", names.join(", "));
        }
        return Ok(());
    }
    let names = if catalog::is_openrouter(tier) {
        Some(openrouter_efforts(harness).iter().map(|l| l.to_string()).collect())
    } else {
        effort_names_on(engine, tier, version, account)
    };
    match names {
        Some(names) if names.iter().any(|n| n == level) => Ok(()),
        Some(names) if names.is_empty() => crate::refuse!(BadRequest, "{tier} has no effort setting"),
        Some(names) => crate::refuse!(BadRequest, "{} takes the effort levels {}; {level} is not one of them",
            engine.catalog.model_for(tier, version), names.join(", ")),
        None if catalog::effort_rank(level).is_some() => Ok(()),
        None => crate::refuse!(BadRequest, "unknown effort {level}"),
    }
}

/// When `scope` stores an explicit effort that `(tier, version, account)` does
/// not offer, rewrite `scope["effort"]` to the closest supported level using the
/// exact `catalog::launch_effort` clamp the runtime uses for `sent_as`, and
/// return `Some((from, to))`. Inherited (absent/empty) effort, unknown catalogs
/// (`None`), models with no effort setting (`Some([])`), and already-supported
/// levels are left untouched and return `None` (GitHub #11; USER 2026-12-14
/// m1e9ffb5361bc).
#[logged]
pub fn clamp_explicit_effort_on(
    engine: &Engine,
    tier: &str,
    version: Option<&str>,
    account: Option<&crate::accounts::AccountInfo>,
    harness: Option<&str>,
    scope: &mut Value,
) -> Option<(String, String)> {
    let stored = scope
        .get("effort")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty() && catalog::effort_rank(s).is_some())?
        .to_string();
    let offered = if catalog::is_openrouter(tier) {
        openrouter_efforts(harness).iter().map(|l| l.to_string()).collect()
    } else {
        effort_names_on(engine, tier, version, account)?
    };
    if offered.is_empty() {
        return None;
    }
    // Off has no nearest level on a harness of OpenRouter's without it: it is cleared, as a harness change does
    if catalog::is_openrouter(tier) && stored == "none" && !offered.iter().any(|l| l == "none") {
        scope.as_object_mut()?.remove("effort");
        return Some((stored, String::new()));
    }
    let (clamped, mapped) = catalog::launch_effort(&stored, &offered);
    if !mapped || clamped.is_empty() || clamped == stored {
        return None;
    }
    if let Some(obj) = scope.as_object_mut() {
        obj.insert("effort".into(), json!(clamped));
    }
    Some((stored, clamped))
}

/// Read the user's own Muse login again now (a manual refresh) and publish
/// what changed: its catalog, sign-in and usage.
#[logged]
pub async fn refresh_muse(engine: &Arc<Engine>) {
    let Some((status, found, error)) = discover_muse(engine).await else { return };
    let mut st = (*engine.providers.state.load_full()).clone();
    st.muse = status;
    st.muse_probe = found;
    st.muse_error = error;
    engine.providers.state.store(Arc::new(st));
    publish(engine);
}

/// Whether an OpenRouter key is stored (the lane shows on the usage board).
#[nolog]
pub fn openrouter_key_set(engine: &Engine) -> bool {
    engine.settings.get().pointer("/openrouter/key_set").and_then(Value::as_bool).unwrap_or(false)
}

/// The Antigravity sign-in's email, as its usage probe's log names it.
#[logged]
pub fn set_agy_email(engine: &Engine, email: &str) {
    let cur = engine.providers.state.load_full();
    if cur.agy.email.as_deref() == Some(email) {
        return;
    }
    let mut st = (*cur).clone();
    st.agy.email = Some(email.to_string());
    st.agy.kind = Some("oauth".into());
    engine.providers.state.store(Arc::new(st));
    publish(engine);
}

/// The OpenRouter favorites as offered tiers: (tier, seat, model, label, color).
#[logged]
fn openrouter_favorites(engine: &Engine) -> Vec<(String, f64, String, String, String, String, String)> {
    engine
        .settings
        .get()
        .get("openrouter")
        .and_then(|o| o.get("favorites"))
        .and_then(Value::as_array)
        .map(|a| {
            // the dearest first, as every list of them reads (user 2026-10-13)
            let mut listed: Vec<&Value> = a.iter().collect();
            listed.sort_by(|x, y| crate::openrouter::by_price_desc(x, y));
            listed
                .into_iter()
                .filter_map(|f| {
                    Some((
                        f.get("tier")?.as_str()?.to_string(),
                        f.get("seat").and_then(Value::as_f64).unwrap_or(1.0),
                        f.get("model")?.as_str()?.to_string(),
                        f.get("label").and_then(Value::as_str).unwrap_or("").to_string(),
                        f.get("color").and_then(Value::as_str).unwrap_or("#888888").to_string(),
                        // the favourite's own letter (first letter of its label), never the provider's
                        f.get("letter")
                            .and_then(Value::as_str)
                            .filter(|l| !l.is_empty())
                            .map(str::to_string)
                            .or_else(|| {
                                f.get("label").and_then(Value::as_str).and_then(|l| l.chars().find(|c| c.is_alphanumeric()))
                                    .map(|c| c.to_ascii_uppercase().to_string())
                            })
                            .unwrap_or_else(|| "R".to_string()),
                        f.get("name").and_then(Value::as_str)
                            .filter(|name| !name.trim().is_empty())
                            .unwrap_or_else(|| f.get("label").and_then(Value::as_str).unwrap_or(""))
                            .to_string(),
                    ))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Re-read the favorites into the provider state without probing the CLIs.
#[logged]
pub fn refresh_openrouter(engine: &Engine) {
    let tiers = openrouter_favorites(engine);
    engine.providers.state.rcu(|cur| {
        let mut st = State::clone(cur);
        st.openrouter = tiers.clone();
        st
    });
}

/// Snapshot trusted live runtime/provider facts used to evaluate data-driven conditional legacy rules.
#[nolog]
pub fn runtime_facts(engine: &Engine) -> catalog::RuntimeFacts {
    let st = engine.providers.state.load();
    let mut agy_models = agy_catalog_ids(engine, &st).to_vec();
    agy_models.extend(agy_profiles::all_models(engine));

    let mut claude_models = Vec::new();
    for read in engine.providers.claude_logins.load().values() {
        for r in &read.models.rows {
            claude_models.push(r.value.clone());
            if let Some(res) = &r.resolved {
                claude_models.push(res.clone());
            }
        }
    }

    let mut muse_models = Vec::new();
    if let Some(c) = st.muse_probe.as_ref().and_then(|d| d.probe.catalog.as_ref()) {
        for m in &c.models {
            if m.account_row {
                muse_models.push(m.id.clone());
            }
        }
    }
    for read in engine.providers.muse_logins.load().values() {
        if read.signed_in != Some(false) && read.error.is_none() {
            if let Some(c) = &read.catalog {
                for m in &c.models {
                    if m.account_row {
                        muse_models.push(m.id.clone());
                    }
                }
            }
        }
    }

    let openai_models: Vec<String> = st.codex_efforts.keys().cloned().collect();
    let antigravity_claude_enabled = engine.settings.antigravity_claude_enabled();

    let mut offered_tiers = std::collections::HashSet::new();
    let muse_view = engine.accounts.view();
    for t in engine.catalog.tiers() {
        let offered = match &t.availability {
            catalog::Availability::Always => true,
            catalog::Availability::SettingAntigravityClaude => antigravity_claude_enabled,
            catalog::Availability::ProviderListedExact | catalog::Availability::AgyNamePart(_) => match t.provider {
                catalog::GOOGLE => agy_offered(engine, &t.tier),
                catalog::CLAUDE => claude_somewhere(engine, &t.tier),
                catalog::MUSE => {
                    muse_offers_in(&engine.catalog, &t.tier, st.muse_probe.as_ref())
                        || muse_view
                            .all()
                            .into_iter()
                            .filter(|a| a.provider == catalog::MUSE && crate::accounts::active(engine, catalog::MUSE, Some(a)))
                            .any(|a| muse_tier_on(engine, Some(a), t))
                }
                _ => false,
            },
        };
        if offered {
            offered_tiers.insert(t.tier.clone());
        }
    }

    catalog::RuntimeFacts {
        offered_tiers,
        agy_models,
        claude_models,
        muse_models,
        openai_models,
        antigravity_claude_enabled,
    }
}

#[logged]
fn tier_rows_in(cat: &catalog::Catalog, facts: &catalog::RuntimeFacts, provider: &str, legacy_ok: bool) -> Vec<Value> {
    cat.listed()
        .into_iter()
        // a legacy CONDITIONAL tier (Argon, Carbon) keeps its row: there it is the evidence the account can run it, which the
        // desktop needs to offer it behind "Show legacy models"; no list of current tiers is built from these rows
        .filter(|t| t.provider == provider && (legacy_ok || !cat.effective_legacy(t, facts).is_legacy() || t.conditional))
        .map(|t| {
            let display_versions: std::collections::HashMap<&str, String> = t.versions.iter()
                .filter_map(|v| catalog::display_name(t, Some(&v.key))
                    .map(|name| (v.key.as_str(), name)))
                .collect();
            json!({
                "tier": t.tier, "provider": t.provider, "seat": t.seat,
                "model": t.model, "letter": t.letter,
                "display_name": catalog::display_name(t, None),
                "display_versions": display_versions,
            })
        })
        .collect()
}

#[cfg(test)]
fn tier_rows(provider: &str, legacy_ok: bool) -> Vec<Value> {
    tier_rows_in(catalog::shipped(), &catalog::RuntimeFacts::default(), provider, legacy_ok)
}

/// The Claude rows of the providers payload. A conditional tier (Mythos) is listed only while a signed-in
/// login offers it by its own list: the engine's own sign-in (`own`) or registered logins switched on
/// (`logins`, their ids), as a Muse row says where it is offered. Not offered anywhere, or not read yet: no row,
/// so no window shows it (USER 2026-11-19 m8c9e34510689).
#[logged]
fn claude_tier_rows(engine: &Engine, facts: &catalog::RuntimeFacts) -> Vec<Value> {
    let lists = claude_lists(engine);
    tier_rows_in(&engine.catalog, facts, catalog::CLAUDE, false).into_iter().filter_map(|mut row| {
        let tier = row["tier"].as_str().unwrap_or("").to_string();
        if !engine.catalog.claude_conditional(&tier) {
            return Some(row);
        }
        let own = matches!(lists.offer(None, &tier), ClaudeOffer::Offered(_));
        let logins = claude_logins_offering(engine, &tier);
        if !own && logins.is_empty() {
            return None;
        }
        row["conditional"] = json!(true);
        row["own"] = json!(own);
        row["logins"] = json!(logins);
        Some(row)
    }).collect()
}

#[logged]
pub fn payload(engine: &Engine) -> Value {
    let st = engine.providers.state.load();
    let cat = &engine.catalog;
    let facts = runtime_facts(engine);
    let settings = engine.settings.get();
    let entry = |id: &str, label: &str, cli: &str, s: &CliStatus, mut tiers: Vec<Value>| {
        for row in &mut tiers {
            let tier = row["tier"].as_str().unwrap_or("").to_string();
            // what a NEW hire gets (Fable 5.2 offers fast mode; a seat with no saved version is still 5.1)
            row["fast_mode"] = json!(fast_mode::supported(&st, &tier, None));
            let versions: std::collections::BTreeMap<&str, bool> = cat.tier(&tier)
                .map(|t| t.versions.iter().map(|v| (v.key.as_str(), fast_mode::supported(&st, &tier, Some(&v.key)))).collect()).unwrap_or_default();
            row["fast_mode_versions"] = json!(versions);
        }
        let enabled = engine.settings.provider_enabled(id);
        let hire = s.installed && s.connected && enabled;
        let signed_out = native_signed_out(id, &st, s.connected);
        let reason = if !s.installed {
            Some(format!("{label} is not installed on this machine"))
        } else if !s.connected {
            Some(if signed_out == Some(true) {
                format!("{label} is installed but not signed in")
            } else if id == catalog::GOOGLE && !crate::vault_gate::now(engine).agents_may_read() {
                "Google agents can run once you have signed in to Windows".into()
            } else {
                format!("{label} sign-in status is unavailable; refresh it in App settings")
            })
        } else if !enabled {
            Some(catalog::turned_off(id))
        } else {
            None
        };
        json!({
            "id": id, "label": label, "cli": cli, "tiers": tiers,
            "status": {
                "installed": s.installed, "version": s.version, "path": s.path.as_ref().map(|p| p.to_string_lossy()),
                "source": s.source, "connected": s.connected, "email": s.email, "kind": s.kind,
            },
            "hire_enabled": hire, "reason": reason, "user_enabled": enabled,
            "hire_reason": hire_reason(s.installed, enabled, signed_out),
        })
    };
    // A registered account that is switched on and signed in makes Claude or Codex hirable
    // while the engine's own sign-in is signed out, as a registered Muse login does below. A
    // headless engine is signed in exactly so (docs/standalone-engine.md: into account folders),
    // and its hire tiles were greyed with "isn't signed in" while its agents ran (user report
    // 2026-11-14). The flag only decides what a window offers: a hire is placed by
    // `domain::staffing`, which asks each account itself.
    let accounts = engine.accounts.view();
    let by_account = |mut e: Value, id: &str, s: &CliStatus| {
        if s.installed && !s.connected && engine.settings.provider_enabled(id) && account_signed_in(accounts.all().into_iter(), id) {
            e["hire_enabled"] = json!(true);
            e["reason"] = Value::Null;
            e["hire_reason"] = Value::Null;
        }
        e
    };
    let mut providers = vec![];
    if st.claude.installed {
        providers.push(by_account(entry(catalog::CLAUDE, "Claude", "claude", &st.claude, claude_tier_rows(engine, &facts)), catalog::CLAUDE, &st.claude));
    }
    if st.codex.installed {
        providers.push(by_account(entry(catalog::OPENAI, "Codex", "codex", &st.codex, tier_rows_in(cat, &facts, catalog::OPENAI, false)), catalog::OPENAI, &st.codex));
    }
    if st.agy.installed {
        let mut tiers = tier_rows_in(cat, &facts, catalog::GOOGLE, false);
        let models = agy_catalog_ids(engine, &st);
        tiers.retain(|t| {
            let tier = t["tier"].as_str().unwrap_or("");
            if cat.antigravity_claude(tier) && !engine.settings.antigravity_claude_enabled() {
                return false;
            }
            agy_offers_in(cat, tier, models) || agy_profiles::offered(engine, tier)
        });
        let mut e = entry(catalog::GOOGLE, "Antigravity", "agy", &st.agy, tiers);
        e["preview_tiers"] = json!(cat.listed().into_iter()
            .filter(|t| t.provider == catalog::GOOGLE
                && (!cat.antigravity_claude(&t.tier) || engine.settings.antigravity_claude_enabled()))
            .map(|t| t.tier.as_str()).collect::<Vec<_>>());
        providers.push(by_account(e, catalog::GOOGLE, &st.agy));
    }
    if st.muse.installed {
        let found = st.muse_probe.as_ref();
        // every registered Muse login switched on, by its own catalog as last
        // read: a tier one of them offers is offered too, and says where
        // (independent review 2026-10-13: the user's own login's entitlement
        // is no prerequisite for another login's)
        let view = engine.accounts.view();
        let registered: Vec<&crate::accounts::AccountInfo> = view.all().into_iter()
            .filter(|a| a.provider == catalog::MUSE && crate::accounts::active(engine, catalog::MUSE, Some(a)))
            .collect();
        // a tier the own login's catalog lists stays listed while it is signed
        // out (disabled, with the reason, unless another login offers models)
        let own_out = found.and_then(|d| d.probe.account_state.as_deref()) == Some("loggedOut");
        let tiers: Vec<Value> = cat.listed()
            .into_iter()
            .filter(|t| t.provider == catalog::MUSE && !cat.effective_legacy(t, &facts).is_legacy())
            .filter_map(|t| {
                let listed = muse_offers_in(cat, &t.tier, found);
                let own = listed && !own_out;
                let on: Vec<&&crate::accounts::AccountInfo> = registered.iter().filter(|a| muse_tier_on(engine, Some(a), t)).collect();
                if !listed && on.is_empty() {
                    return None;
                }
                let row = if listed {
                    found.and_then(|d| d.probe.catalog.as_ref()).and_then(|c| c.offered(&t.model)).cloned()
                } else {
                    on.iter().find_map(|a| match muse_offer(engine, Some(a), &t.model) { MuseOffer::Offered(m) => Some(m), _ => None })
                };
                Some(json!({ "tier": t.tier, "provider": t.provider, "seat": t.seat, "model": t.model, "letter": t.letter,
                        "efforts": row.as_ref().map(|r| r.variants.clone()), "default_effort": row.as_ref().and_then(|r| r.default_effort.clone()),
                        "context": row.as_ref().and_then(|r| r.context),
                        "display_name": catalog::display_name(t, None),
                        "display_versions": t.versions.iter().filter_map(|v| catalog::display_name(t, Some(&v.key))
                            .map(|name| (v.key.clone(), name))).collect::<std::collections::HashMap<_, _>>(),
                        "own": own, "logins": on.iter().map(|a| a.id.clone()).collect::<Vec<_>>() }))
            })
            .collect();
        let any = !tiers.is_empty();
        let elsewhere = tiers.iter().any(|t| t["logins"].as_array().is_some_and(|l| !l.is_empty()));
        let mut e = entry(catalog::MUSE, "Muse", "muse", &st.muse, tiers);
        e["muse"] = muse_detail(found, st.muse_error.as_deref());
        e["muse"]["logins"] = json!(std::iter::once(muse_login_doc(engine, None))
            .chain(registered.iter().map(|a| muse_login_doc(engine, Some(a)))).collect::<Vec<_>>());
        // the harness card says plainly what a write seat runs with here
        // (`muse::os_sandbox`; user 2026-10-13 20:16Z)
        e["muse"]["session0"] = json!(crate::runtime::codex::session0());
        // a registered login that offers a model makes Muse hirable with the
        // user's own login signed out (a hire is placed on a login that offers it)
        if !st.muse.connected && elsewhere && engine.settings.provider_enabled(catalog::MUSE) {
            e["hire_enabled"] = json!(true);
            e["reason"] = Value::Null;
            e["hire_reason"] = Value::Null;
        }
        if st.muse.connected && !any && e["reason"].is_null() {
            e["reason"] = json!(match found.and_then(|d| d.probe.catalog.as_ref()).map(|c| c.source.as_str()) {
                Some("providerCatalog") => "the signed-in Muse account's catalog offers no model this Orgtree knows",
                _ => "Muse has not fetched this sign-in's model catalog yet (run Muse Code once); no Muse model is offered until it has",
            });
        }
        providers.push(e);
    }
    let key_set = settings.pointer("/openrouter/key_set").and_then(Value::as_bool).unwrap_or(false);
    if key_set || !st.openrouter.is_empty() {
        let tiers: Vec<Value> = st
            .openrouter
            .iter()
            .map(|(t, s, m, label, color, letter, name)| {
                json!({ "tier": t, "provider": catalog::OPENROUTER, "seat": s, "model": m, "letter": letter,
                        "label": label, "name": name, "color": color })
            })
            .collect();
        let harness_present = !st.probed || crate::openrouter::keys(engine).iter().any(|a|
            crate::harnesses::installed(engine, &crate::openrouter::key_harness(engine, &a.id)));
        let keys: Vec<_> = crate::openrouter::keys(engine).into_iter()
            .filter(|a| a.enabled && (!st.probed || crate::harnesses::installed(engine,
                &crate::openrouter::key_harness(engine, &a.id)))).collect();
        // A missing/failed read is unknown. Only every enabled runnable key's
        // explicit authentication evidence disables this family for sign-in.
        let signed_out = all_signed_out(keys.iter().map(|a| crate::usage::openrouter_reading(engine, &a.id)
            .map(|v| v["reauth_required"] == true || v["reauth_evidence"] == "not_connected")));
        let s = CliStatus { installed: key_set && harness_present, connected: key_set && !signed_out, ..Default::default() };
        let mut e = entry(catalog::OPENROUTER, "OpenRouter", "openrouter", &s, tiers);
        e["hire_reason"] = json!(hire_reason(s.installed, engine.settings.provider_enabled(catalog::OPENROUTER), Some(signed_out)));
        if signed_out {
            e["reason"] = json!("OpenRouter rejected the enabled API keys; update them in App settings › Providers › OpenRouter");
        }
        if !key_set {
            e["reason"] = json!("no OpenRouter API key is set (App settings › Providers › OpenRouter)");
        } else if !harness_present {
            e["reason"] = json!("no installed harness can run the stored OpenRouter keys");
        }
        providers.push(e);
    }
    // the user's own model servers: one entry for the lane, its tiers the
    // offered models of every enabled server (shown once a server exists)
    let servers = crate::langserver::servers(engine);
    if !servers.is_empty() {
        let tiers: Vec<Value> = crate::langserver::tiers(engine)
            .into_iter()
            .filter(|(tier, ..)| !st.probed || crate::langserver::route_of(engine, tier)
                .is_some_and(|(s, _)| crate::harnesses::installed(engine, s["harness"].as_str().unwrap_or("claude-code"))))
            .map(|(t, s, m, label, server)| {
                json!({ "tier": t, "provider": catalog::LANGSERVER, "seat": s, "model": m, "letter": catalog::monogram(&label),
                        "label": label, "server": server, "name": format!("{label} · {server}") })
            })
            .collect();
        let any = !tiers.is_empty();
        let s = CliStatus { installed: true, connected: any, ..Default::default() };
        let mut e = entry(catalog::LANGSERVER, "Language model servers", "language model server", &s, tiers);
        // Local servers use their configured endpoint/key, not the host CLI's
        // native subscription login. No-models/offline is not sign-out evidence.
        e["hire_reason"] = json!(hire_reason(true, engine.settings.provider_enabled(catalog::LANGSERVER), None));
        if !any {
            e["reason"] = json!("no language model server offers a model yet (App settings › Providers › Language model servers)");
        }
        providers.push(e);
    }
    let map = |key: &str, default: bool| {
        let mut m = serde_json::Map::new();
        for p in [catalog::CLAUDE, catalog::OPENAI, catalog::GOOGLE, catalog::MUSE] {
            let v = settings.get(key).and_then(|x| x.get(p)).and_then(Value::as_bool).unwrap_or(default);
            m.insert(p.to_string(), json!(v));
        }
        Value::Object(m)
    };
    let mut listed = cat.payload(&facts);
    listed["missing"] = json!(&*engine.providers.missing_tiers.load_full());
    json!({
        "providers": providers,
        // the first sign-in check has not landed: an absent or signed-out
        // provider is not known to be either yet
        "checking": !st.probed,
        "apikey_fallback": map("apikey_fallback", false),
        "subscription_inference": map("subscription_inference", true),
        "catalog": listed,
    })
}

#[nolog]
fn native_signed_out(provider: &str, st: &State, connected: bool) -> Option<bool> {
    if !st.probed { return None; }
    if connected { return Some(false); }
    match provider {
        catalog::GOOGLE => st.agy_signed_out,
        catalog::MUSE => st.muse_probe.as_ref()?.probe.account_state.as_deref().map(|s| s == "loggedOut"),
        _ => Some(true),
    }
}

/// Is a registered account of `provider` switched on and signed in (or an API key)? The
/// provider's own sign-in is not a registered account and is not asked here.
#[nolog]
fn account_signed_in<'a>(mut accounts: impl Iterator<Item = &'a crate::accounts::AccountInfo>, provider: &str) -> bool {
    accounts.any(|a| a.provider == provider && a.enabled && !a.ambient && (a.is_apikey() || a.auth == "authenticated"))
}

#[nolog]
fn hire_reason(installed: bool, enabled: bool, signed_out: Option<bool>) -> Option<&'static str> {
    if !enabled { Some("turned_off") }
    else if !installed { Some("not_installed") }
    else if signed_out == Some(true) { Some("signed_out") }
    else { None }
}

#[nolog]
fn all_signed_out(states: impl IntoIterator<Item = Option<bool>>) -> bool {
    let mut states = states.into_iter().peekable();
    states.peek().is_some() && states.all(|s| s == Some(true))
}

#[cfg(test)]
mod signed_out_hire_tests {
    use super::*;
    #[test]
    fn transient_native_checks_do_not_claim_sign_out() {
        let mut st = State { probed: true, ..Default::default() };
        assert_eq!(native_signed_out(catalog::GOOGLE, &st, false), None);
        assert_eq!(native_signed_out(catalog::MUSE, &st, false), None);
        st.agy_signed_out = Some(true);
        assert_eq!(native_signed_out(catalog::GOOGLE, &st, false), Some(true));
        assert_eq!(native_signed_out(catalog::GOOGLE, &st, true), Some(false));
        st.muse_probe = Some(MuseDiscovery { at: chrono::Utc::now(),
            probe: muse_models::MuseProbe { account_state: Some("loggedOut".into()), ..Default::default() } });
        assert_eq!(native_signed_out(catalog::MUSE, &st, false), Some(true));
        st.probed = false;
        assert_eq!(native_signed_out(catalog::CLAUDE, &st, false), None);
    }
    #[test]
    fn sign_out_requires_installed_enabled_and_positive_evidence() {
        assert_eq!(hire_reason(true, true, Some(true)), Some("signed_out"));
        assert_eq!(hire_reason(true, true, None), None);
        assert_eq!(hire_reason(true, true, Some(false)), None);
        assert_eq!(hire_reason(true, false, Some(true)), Some("turned_off"));
        assert_eq!(hire_reason(false, true, Some(true)), Some("not_installed"));
    }
    #[test]
    fn openrouter_unknown_or_one_working_key_is_not_signed_out() {
        assert!(all_signed_out([Some(true), Some(true)]));
        for states in [vec![], vec![None], vec![Some(true), None], vec![Some(true), Some(false)]] {
            assert!(!all_signed_out(states));
        }
    }
}

/// Whether a Muse tier is offered: its model (or one of its versions) is a
/// row of the signed-in account's authenticated catalog. A bundled row, a
/// failed discovery or no discovery yet offers nothing.
#[nolog]
fn muse_offers_in(cat: &catalog::Catalog, tier: &str, found: Option<&MuseDiscovery>) -> bool {
    let (Some(t), Some(c)) = (cat.tier(tier), found.and_then(|d| d.probe.catalog.as_ref())) else { return false };
    std::iter::once(t.model.as_str()).chain(t.versions.iter().map(|v| v.model.as_str())).any(|m| c.offered(m).is_some())
}

/// Whether one Muse login offers `t` (its latest model or one of its
/// versions) by its own catalog as last read (`muse_offer`).
#[nolog]
fn muse_tier_on(engine: &Engine, account: Option<&crate::accounts::AccountInfo>, t: &catalog::Tier) -> bool {
    std::iter::once(t.model.as_str()).chain(t.versions.iter().map(|v| v.model.as_str()))
        .any(|m| matches!(muse_offer(engine, account, m), MuseOffer::Offered(_)))
}

/// One Muse login as the hire and agent settings surfaces read it
/// (`/api/providers` › `muse.logins`; `account` None: the user's own login):
/// whether its catalog is known, and per Muse tier it offers the exact
/// model's levels and default, for the tier's latest model and for each
/// version it offers, as `effort_names_on` names them. In memory only.
#[logged]
fn muse_login_doc(engine: &Engine, account: Option<&crate::accounts::AccountInfo>) -> Value {
    let (state, reason) = match account {
        None => {
            let st = engine.providers.state.load();
            match st.muse_probe.as_ref() {
                Some(d) if d.probe.account_state.as_deref() == Some("loggedOut") => ("signed_out", None),
                Some(d) if d.probe.catalog.is_some() => ("ready", None),
                _ => ("unknown", Some(st.muse_error.clone().unwrap_or_else(|| "the signed-in Muse account has not been read yet".into()))),
            }
        }
        Some(a) => match engine.providers.muse_logins.load().get(&a.id) {
            None => ("unknown", Some("not read yet".to_string())),
            Some(r) if r.signed_in == Some(false) => ("signed_out", None),
            Some(r) => match (&r.catalog, &r.error) {
                (Some(_), None) => ("ready", None),
                (_, Some(e)) => ("unknown", Some(e.clone())),
                (None, None) => ("unknown", Some("no catalog was returned".to_string())),
            },
        },
    };
    let row = |model: &str| match muse_offer(engine, account, model) {
        MuseOffer::Offered(m) => Some(json!({
            "model": model,
            "efforts": catalog::MUSE_EFFORTS.iter().filter(|e| m.variants.iter().any(|v| v == *e)).collect::<Vec<_>>(),
            "default_effort": m.default_effort })),
        _ => None,
    };
    let mut tiers = serde_json::Map::new();
    let facts = runtime_facts(engine);
    for t in engine.catalog.listed().into_iter().filter(|t| t.provider == catalog::MUSE && !engine.catalog.effective_legacy(t, &facts).is_legacy()) {
        let latest = row(&t.model);
        let versions: serde_json::Map<String, Value> = t.versions.iter().filter_map(|v| row(&v.model).map(|r| (v.key.clone(), r))).collect();
        if latest.is_some() || !versions.is_empty() {
            tiers.insert(t.tier.clone(), json!({ "latest": latest, "versions": versions }));
        }
    }
    json!({
        "account": account.map(|a| a.id.clone()),
        "kind": account.map(|a| if a.is_apikey() { "apikey" } else { "subscription" }).unwrap_or("subscription"),
        "state": state, "reason": reason, "tiers": tiers,
    })
}

/// Whether the account offers a Muse tier now (hire, rehire and switch
/// refuse one it does not).
#[logged]
pub fn muse_offered(engine: &Engine, tier: &str) -> bool {
    muse_offers_in(&engine.catalog, tier, engine.providers.state.load().muse_probe.as_ref())
}

/// The effort level names `tier`'s harness and model expose, lowest first,
/// in that harness's own words (user 2026-10-12): Claude Code's `--effort`
/// levels for a Claude seat (an OpenRouter one included), the Codex model's
/// `model/list` levels, the Muse catalog row's `variants`, Antigravity's
/// verified ones. `Some([])`: the model has no effort setting; None: not
/// known yet (its catalog has not been read).
#[logged]
pub fn effort_names(st: &State, tier: &str) -> Option<Vec<String>> {
    let names = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<String>>();
    if catalog::is_langserver(tier) {
        return Some(Vec::new());
    }
    if catalog::is_openrouter(tier) {
        return Some(names(catalog::EFFORTS));
    }
    let t = st.catalog.tier(tier)?;
    match t.provider {
        catalog::CLAUDE => Some(
            catalog::EFFORT_ORDER
                .iter()
                .filter(|e| t.effort.levels.iter().any(|l| l == *e))
                .map(|e| (*e).to_string())
                .collect(),
        ),
        // the tier's model's own list; one Codex doesn't list yet (an older CLI) takes the newest listed version's,
        // without Persistent, which reaches only a model whose own row names it
        catalog::OPENAI => st.codex_efforts.get(&t.model).cloned().or_else(|| {
            t.versions.iter().find_map(|v| st.codex_efforts.get(&v.model))
                .map(|n| n.iter().filter(|l| *l != "persistent").cloned().collect())
        }),
        // a tier found by name (Titanium) takes exactly the levels its listed id carries as suffixes; with none
        // listed, its configured fallback pair
        catalog::GOOGLE => t.agy_name_part()
            .filter(|_| t.effort.source == catalog::EffortSource::AgySuffixes)
            .and_then(|part| agy_models::named_base(part, &st.agy_models))
            .map(|base| agy_models::suffix_efforts(&base, &st.agy_models))
            .filter(|levels| !levels.is_empty())
            .or_else(|| Some(
                catalog::EFFORT_ORDER
                    .iter()
                    .filter(|e| t.effort.levels.iter().any(|l| l == *e))
                    .map(|e| (*e).to_string())
                    .collect(),
            )),
        catalog::MUSE => {
            let row = st.muse_probe.as_ref().and_then(|d| d.probe.catalog.as_ref()).and_then(|c| c.offered(&t.model))?;
            Some(catalog::MUSE_EFFORTS.iter().filter(|e| row.variants.iter().any(|v| v == *e)).map(|e| e.to_string()).collect())
        }
        _ => None,
    }
}

/// Refuse an agent's own effort level that its tier's harness and model do
/// not name. While the tier's levels are not known yet, any level some
/// harness names is taken (the launch maps it, `catalog::launch_effort`).
#[logged]
pub fn check_effort(engine: &Engine, tier: &str, level: &str) -> anyhow::Result<()> {
    if level.is_empty() {
        return Ok(());
    }
    match effort_names(&engine.providers.state.load(), tier) {
        Some(names) if names.iter().any(|n| n == level) => Ok(()),
        Some(names) if names.is_empty() => crate::refuse!(BadRequest, "{tier} has no effort setting"),
        Some(names) => crate::refuse!(BadRequest, "{tier} takes the effort levels {}; {level} is not one of them", names.join(", ")),
        None if catalog::effort_rank(level).is_some() => Ok(()),
        None => crate::refuse!(BadRequest, "unknown effort {level}"),
    }
}

/// `effort_names` for the exact model a seat runs: a Codex model's own
/// `model/list` levels (a pinned older version lacks a newer one's, such as
/// Astra 6.3's Persistent). A Codex model the list doesn't name takes the
/// tier's levels without Persistent, which reaches only a model known to list it.
#[logged]
pub fn model_effort_names(st: &State, tier: &str, model: &str) -> Option<Vec<String>> {
    match st.catalog.tier(tier) {
        Some(t) if t.provider == catalog::OPENAI => st.codex_efforts.get(model).cloned()
            .or_else(|| effort_names(st, tier).map(|n| n.into_iter().filter(|l| l != "persistent").collect())),
        _ => effort_names(st, tier),
    }
}

/// Whether a seat's turns take only the level picked on the seat, never the organization's default: every model of
/// the user's own servers, and an OpenRouter model that OpenCode runs (user 2026-12-27 mc50afa1b4a2a, extended to
/// OpenRouter 2026-12-28). `harness`: what the seat runs on (`harnesses::next_of`).
#[nolog]
pub fn own_effort_only(tier: &str, harness: Option<&str>) -> bool {
    catalog::is_langserver(tier) || (catalog::is_openrouter(tier) && harness == Some("opencode"))
}

/// The level a seat's turns use: `catalog::effective_effort`, except for a seat that takes only its own
/// (`own_effort_only`), where empty means that no level is sent.
#[nolog]
pub fn seat_effort(tier: &str, harness: Option<&str>, scope: &Value, settings: &Value) -> String {
    if !own_effort_only(tier, harness) {
        // an OpenRouter agent's Off belongs to OpenCode: on another harness it counts as not picked
        if catalog::is_openrouter(tier) && scope["effort"] == "none" {
            return catalog::effective_effort(&json!({}), settings);
        }
        return catalog::effective_effort(scope, settings);
    }
    scope["effort"].as_str().filter(|l| catalog::effort_rank(l).is_some()).unwrap_or("").to_string()
}

/// The levels a seat on a model of the user's own server can pick: OpenCode passes one on, Claude Code and Codex
/// send none to such a server.
#[nolog]
pub fn own_server_efforts(harness: Option<&str>) -> &'static [&'static str] {
    if harness == Some("opencode") { catalog::OWN_SERVER_EFFORTS } else { &[] }
}

/// The levels an OpenRouter agent can pick: Off as well while OpenCode runs it (user 2026-12-28; OpenRouter takes
/// `none`, checked with a real call 2026-12-29).
#[nolog]
pub fn openrouter_efforts(harness: Option<&str>) -> Vec<&'static str> {
    let off: &[&str] = if harness == Some("opencode") { &["none"] } else { &[] };
    off.iter().chain(catalog::EFFORTS).copied().collect()
}

/// `model_effort_names` for a seat on `harness`.
#[nolog]
pub fn seat_effort_names(st: &State, tier: &str, model: &str, harness: Option<&str>) -> Option<Vec<String>> {
    if catalog::is_langserver(tier) {
        return Some(own_server_efforts(harness).iter().map(|l| l.to_string()).collect());
    }
    if catalog::is_openrouter(tier) {
        return Some(openrouter_efforts(harness).iter().map(|l| l.to_string()).collect());
    }
    model_effort_names(st, tier, model)
}

/// A level left over from another model is not sent to the user's own server: a move to one of its models clears it.
/// The change as `clamp_explicit_effort_on` gives it, to "".
#[nolog]
pub fn clear_effort_for_own_server(from: &str, to: &str, scope: &mut Value) -> Option<(String, String)> {
    if from == to || !catalog::is_langserver(to) {
        return None;
    }
    let level = scope.as_object_mut()?.remove("effort")?;
    level.as_str().filter(|l| !l.is_empty()).map(|l| (l.to_string(), String::new()))
}

/// What the user reads when `effort_adjusted` names a change.
#[nolog]
pub fn effort_adjusted_text(name: &str, from: &str, to: &str, tier: &str, model: &str) -> String {
    if to.is_empty() && catalog::is_openrouter(tier) {
        format!("{name}'s thinking level (off) was cleared: OpenRouter agents have Off only with OpenCode")
    } else if to.is_empty() {
        format!("{name}'s thinking level ({from}) was cleared: a model on your own server is sent none unless you pick one")
    } else {
        format!("{name}'s explicit effort was adjusted from {from} to {to} ({model} does not offer {from})")
    }
}

/// The level name a turn on `tier` running `model` is sent for the saved
/// `level` (`catalog::launch_effort` over that model's own names), and
/// whether it was mapped.
#[logged]
pub fn launch_effort(engine: &Engine, tier: &str, model: &str, level: &str) -> (String, bool) {
    launch_from(model_effort_names(&engine.providers.state.load(), tier, model), level)
}

/// `launch_effort` over known names, or none: with no names known a level goes unchanged, except Persistent, which
/// goes only to a model whose own row lists it and is otherwise sent as max (so no 24-hour turn starts blind).
#[nolog]
fn launch_from(names: Option<Vec<String>>, level: &str) -> (String, bool) {
    match names {
        Some(names) => catalog::launch_effort(level, &names),
        None if level == "persistent" => ("max".to_string(), true),
        None => (level.to_string(), false),
    }
}

/// The provider card's Muse facts: the MSP schema and whether this build was
/// verified, the sign-in state as Muse reports it, and the catalog with its
/// provenance (bundled rows are listed but never offered).
#[logged]
fn muse_detail(found: Option<&MuseDiscovery>, error: Option<&str>) -> Value {
    let Some(d) = found else { return json!({ "error": error }) };
    let p = &d.probe;
    json!({
        "observed_at": crate::util::iso(d.at),
        "server_version": p.server_version,
        "schema": { "version": p.schema_version, "fingerprint": p.fingerprint,
                    "verified": muse_models::verified(p.fingerprint.as_deref()) },
        "account_state": p.account_state,
        "catalog": p.catalog.as_ref().map(|c| json!({
            "source": c.source,
            "models": c.models.iter().map(|m| json!({
                "id": m.id, "account_row": m.account_row, "default": m.is_default, "efforts": m.variants,
                "default_effort": m.default_effort, "context": m.context, "output": m.output })).collect::<Vec<_>>(),
        })),
        "error": error,
    })
}

/// Whether an Antigravity tier is offered: always, unless it is CONDITIONAL
/// (Argon, Krypton, Carbon, Helium, Neon, Titanium, or custom conditional Google tiers),
/// which is offered only while the account's `agy models` lists its model id or name part.
#[nolog]
pub(super) fn agy_offers_in(cat: &catalog::Catalog, tier: &str, listed: &[String]) -> bool {
    match cat.tier(tier) {
        Some(t) if t.conditional && t.provider == catalog::GOOGLE => match t.agy_name_part() {
            Some(part) => agy_models::named_base(part, listed).is_some(),
            None => agy_models::listed(&t.model, listed),
        },
        _ => true,
    }
}

#[cfg(test)]
#[nolog]
fn agy_offers(tier: &str, listed: &[String]) -> bool {
    agy_offers_in(catalog::shipped(), tier, listed)
}

/// The model id a turn on `tier` runs: a tier found by name (Titanium) runs the base id the account's list gives,
/// else the catalog's `model`.
#[nolog]
pub fn agy_run_model(engine: &Engine, tier: &str, model: String, account: Option<&str>) -> String {
    if engine.catalog.agy_named(tier).is_none() {
        return model;
    }
    let login = agy_auth::login_of(&engine.accounts.view(), account);
    if login != agy_auth::Login::Primary {
        return match agy_profiles::models(engine, &login) {
            Some((_, ids)) => agy_run_model_from_in(&engine.catalog, tier, &model, &ids),
            None => model,
        };
    }
    agy_run_model_from_in(&engine.catalog, tier, &model, agy_catalog_ids(engine, &engine.providers.state.load()))
}

#[nolog]
fn agy_run_model_from_in(cat: &catalog::Catalog, tier: &str, model: &str, listed: &[String]) -> String {
    cat.agy_named(tier).and_then(|part| agy_models::named_base(part, listed)).unwrap_or_else(|| model.to_string())
}

#[cfg(test)]
#[nolog]
fn agy_run_model_from(tier: &str, model: &str, listed: &[String]) -> String {
    agy_run_model_from_in(catalog::shipped(), tier, model, listed)
}

/// What the user's own Antigravity login says about `model`: listed (bare or with an effort suffix) or not;
/// None while no list is confirmed for that login (signed out, not read yet, another login's list). Evidence
/// for explaining a failed turn, never an offer gate: Hydrogen is offered regardless (user 2026-11-13).
#[nolog]
pub fn agy_lists(engine: &Engine, model: &str) -> Option<bool> {
    let st = engine.providers.state.load();
    (st.agy_model_principal.is_some() && agy_auth::catalog_identity(engine).map(|i| i.principal) == st.agy_model_principal)
        .then(|| agy_models::listed(model, &st.agy_models))
}

/// `agy_offers` on the last registry read: what the hire strips, staffing
/// and the tier list offer.
#[nolog]
pub fn agy_offered(engine: &Engine, tier: &str) -> bool {
    agy_offered_on(engine, tier, None) || agy_profiles::offered(engine, tier)
}

/// Discovery takes the union. Admission and balancing use only the selected
/// login, including the native alias. No CLI reads in a transaction.
#[nolog]
pub fn agy_offered_on(engine: &Engine, tier: &str, account: Option<&str>) -> bool {
    if agy_offers_in(&engine.catalog, tier, &[]) { return true; }
    let login = agy_auth::login_of(&engine.accounts.view(), account);
    if login == agy_auth::Login::Primary {
        agy_offers_in(&engine.catalog, tier, agy_catalog_ids(engine, &engine.providers.state.load()))
    } else {
        agy_profiles::models(engine, &login).is_some_and(|(_, ids)| agy_offers_in(&engine.catalog, tier, &ids))
    }
}

#[nolog]
fn agy_catalog_ids<'a>(engine: &Engine, st: &'a State) -> &'a [String] {
    if st.agy_model_principal.is_some()
        && agy_auth::catalog_identity(engine).map(|i| i.principal) == st.agy_model_principal {
        &st.agy_models
    } else {
        &[]
    }
}

/// Apply one registry read to the same cache used by menus and admission.
/// An inconclusive check retains a catalog only for its confirmed principal.
/// Auth refusals still invalidate it; a successful current list replaces it.
#[nolog] // The result includes a principal fingerprint: never log it.
fn apply_agy_model_read(engine: &Engine, result: Result<agy_models::Catalog, agy_models::ReadError>) {
    let current = agy_auth::catalog_identity(engine);
    let keep_current = || {
        current.is_some() && current.map(|i| i.principal) == engine.providers.state.load().agy_model_principal
    };
    let (ids, principal) = match result {
        Ok(catalog) if catalog.identity.is_some() && catalog.identity == current =>
            (catalog.ids, current.map(|i| i.principal)),
        Ok(_) => {
            tracing::warn!("Antigravity model result no longer matches the checked login");
            if keep_current() { return; }
            (Vec::new(), None)
        }
        Err(e @ agy_models::ReadError::Auth(agy_auth::Failure::SignedOut | agy_auth::Failure::NotIsolated)) => {
            tracing::warn!(error = %e, "Antigravity model list cleared after authentication refusal");
            (Vec::new(), None)
        }
        Err(e) => {
            let retain = keep_current();
            tracing::warn!(error = %e, retained = if retain { engine.providers.state.load().agy_models.len() } else { 0 },
                "Antigravity model list unavailable; retaining only a confirmed same-login list");
            if retain { return; }
            (Vec::new(), None)
        }
    };
    tracing::info!(conditional = ?engine.catalog.tiers().iter().filter(|t| t.provider == catalog::GOOGLE && t.conditional && agy_offers_in(&engine.catalog, &t.tier, &ids)).map(|t| t.tier.as_str()).collect::<Vec<_>>(),
                   listed = ids.len(), "Antigravity model list");
    if engine.providers.state.load().agy_models == ids && engine.providers.state.load().agy_model_principal == principal {
        return;
    }
    engine.providers.state.rcu(|cur| {
        let mut st = State::clone(cur);
        st.agy_models = ids.clone();
        st.agy_model_principal = principal;
        st
    });
    publish(engine);
}

/// A read of the agy registry younger than this is reused (user 2026-10-14).
const AGY_MODELS_REUSE: Duration = Duration::from_secs(30);

#[nolog]
async fn recheck_catalog_identity<C, F>(engine: &Engine, check: C) -> Option<agy_auth::CatalogIdentity>
where C: FnOnce() -> F, F: std::future::Future<Output = Result<agy_auth::Stamp, agy_auth::Failure>> {
    // A raced metadata stamp needs at most one extra bounded silent identity
    // check, never another models command. Ordinary same-login I/O errors do not.
    if agy_auth::catalog_identity(engine).is_none() { let _ = check().await; }
    agy_auth::catalog_identity(engine)
}

#[nolog]
fn agy_models_reusable(last: Option<(std::time::Instant, Option<agy_auth::Principal>)>, principal: Option<agy_auth::Principal>) -> bool {
    last.is_some_and(|(at, checked)| at.elapsed() < AGY_MODELS_REUSE && checked == principal)
}

/// Read the account's `agy models` registry when it matters: at engine start,
/// whenever a model choice or the providers page opens, and before placing a
/// conditional tier (user 2026-10-14: no polling). At most one read runs; an
/// attempt under 30 s old is reused only for the same principal. A changed
/// list is published, so hire tokens and selectors follow it live.
#[logged]
pub async fn refresh_agy_models(engine: &Arc<Engine>) {
    refresh_agy_primary(engine).await;
    if let Some(exe) = engine.providers.agy_path() {
        agy_profiles::refresh(engine, &exe, None).await;
    }
}

#[nolog]
async fn refresh_agy_primary(engine: &Arc<Engine>) {
    let mut last = engine.providers.agy_models_read.lock().await;
    if agy_models_reusable(*last, agy_auth::catalog_identity(engine).map(|i| i.principal)) {
        return;
    }
    let Some(exe) = engine.providers.agy_path() else { return };
    let result = agy_models::read(engine, &exe).await;
    if matches!(&result, Err(e) if !matches!(e, agy_models::ReadError::Auth(agy_auth::Failure::SignedOut | agy_auth::Failure::NotIsolated))) {
        recheck_catalog_identity(engine, || agy_auth::preflight(engine, &exe)).await;
    }
    apply_agy_model_read(engine, result);
    *last = Some((std::time::Instant::now(), agy_auth::catalog_identity(engine).map(|i| i.principal)));
    drop(last);
    agy_auth::wake_if_newly_held(engine, &agy_auth::Login::Primary).await;
}

/// Whether the checked default sign-in has no registry list of its own and
/// its read was not started on its own yet; true marks it started. A sign-in
/// to a different account clears the old login's list (263dc18), and nothing
/// else reads the new login's until a model choice opens (user 2026-10-27
/// m4db0526e54f1: "it should recheck when the account changes"). One read per
/// checked login and credential: a sign-in change, never a poll.
#[nolog] // compares principal fingerprints: never log them
pub(crate) fn agy_models_recheck_due(engine: &Engine) -> bool {
    let Some(current) = agy_auth::catalog_identity(engine) else { return false };
    if engine.providers.state.load().agy_model_principal == Some(current.principal) {
        return false;
    }
    let mut started = engine.providers.agy_models_rechecked.lock().unwrap_or_else(|p| p.into_inner());
    if *started == Some(current) {
        return false;
    }
    *started = Some(current);
    true
}

#[cfg(test)]
pub(crate) fn seed_agy_models_for_tests(engine: &Engine, ids: Vec<String>) {
    agy_auth::catalog_test_metadata(engine, Ok(Some(agy_auth::Stamp(1))));
    agy_auth::record_catalog_identity(engine, agy_auth::Stamp(1), Some("synthetic-test@example.invalid"));
    let cat = agy_models::Catalog { ids, identity: agy_auth::catalog_identity(engine) };
    apply_agy_model_read(engine, Ok(cat));
}

#[cfg(test)]
mod agy_model_refresh_tests;
#[cfg(test)]
mod claude_offer_tests;

/// Refresh before the transaction. A named login missing the tier can
/// check its own registry directly. An omitted login can land on any
/// eligible account, so refresh all of them using the short reuse window.
#[logged]
pub async fn refresh_agy_placement(engine: &Arc<Engine>, tier: &str, account: Option<&str>) {
    let account = account.map(str::trim);
    match crate::accounts::choice(account) {
        crate::accounts::Choice::Unset => refresh_agy_models(engine).await,
        _ if agy_offered_on(engine, tier, account) => {}
        _ => match agy_auth::login_of(&engine.accounts.view(), account) {
            agy_auth::Login::Primary => refresh_agy_primary(engine).await,
            agy_auth::Login::Profile { id, .. } => {
                if let Some(exe) = engine.providers.agy_path() {
                    agy_profiles::refresh(engine, &exe, Some(&id)).await;
                }
            }
        },
    }
}

#[logged]
pub fn publish(engine: &Engine) {
    engine.app.set_value("providers", payload(engine));
}

#[logged]
pub fn start(engine: &Arc<Engine>) {
    skills::retention::schedule(engine);
    crate::runtime::opencode_launches::start(engine);
    let engine = engine.clone();
    tokio::spawn(async move {
        loop {
            discover(&engine).await;
            skills::retention::schedule(&engine);
            tokio::select! {
                _ = tokio::time::sleep(Duration::from_secs(300)) => {}
                _ = engine.shutdown.cancelled() => break,
            }
        }
    });
}

#[cfg(test)]
mod model_version_tests {
    use super::*;

    fn assert_named_version(name: &str, version: &str, expected: &str) {
        let tier = catalog::tier(name).unwrap();
        assert_eq!(catalog::display_name(tier, None).as_deref(), Some(expected));
        assert_eq!(catalog::display_name(tier, Some(version)).as_deref(), Some(expected));
        assert_eq!(catalog::model_for(name, Some(version)), tier.model);
        let row = tier_rows(tier.provider, true).into_iter()
            .find(|row| row["tier"] == name).unwrap();
        assert_eq!(row["display_name"], expected);
        assert_eq!(row["display_versions"][version], expected);
    }

    /// A Codex seat's effort names are its own model's: an Astra seat pinned to 6.2 never gets 6.3's Persistent,
    /// and a model the list doesn't name yet falls back to the tier's without Persistent, which reaches only a model
    /// known to list it (USER 2026-12-12 m0dd588d2c6c4; @integ-sol-d's bounce m81a2013916a3).
    #[test]
    fn codex_effort_names_follow_the_seats_own_model() {
        let mut st = State::default();
        let names = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<String>>();
        st.codex_efforts.insert("gpt-6.3-astra".into(), names(&["low", "medium", "high", "xhigh", "max", "persistent"]));
        st.codex_efforts.insert("gpt-6.2-astra".into(), names(&["low", "medium", "high", "xhigh", "max"]));
        assert_eq!(model_effort_names(&st, "astra", "gpt-6.3-astra").unwrap().last().map(String::as_str), Some("persistent"));
        assert_eq!(model_effort_names(&st, "astra", "gpt-6.2-astra").unwrap().last().map(String::as_str), Some("max"));
        assert_eq!(model_effort_names(&st, "astra", "gpt-6-astra").unwrap(), names(&["low", "medium", "high", "xhigh", "max"]),
            "unlisted: the tier's names without Persistent");
        let (sent, mapped) = catalog::launch_effort("persistent", &model_effort_names(&st, "astra", "gpt-6-astra").unwrap());
        assert_eq!((sent.as_str(), mapped), ("max", true), "a saved Persistent on an unlisted older model launches as max");
        assert_eq!(model_effort_names(&st, "opus", "claude-opus-5-5"), effort_names(&st, "opus"));
    }

    /// A Codex too old to list the tier's latest model (0.166.0 lists Astra 6.2 but not 6.3) still gives that tier
    /// levels: the newest listed version's, without Persistent, never none (USER 2026-12-12 mf1de26fe1990).
    #[test]
    fn an_unlisted_latest_codex_model_takes_the_newest_listed_versions_levels() {
        let mut st = State::default();
        let names = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<String>>();
        st.codex_efforts.insert("gpt-6.2-astra".into(), names(&["low", "medium", "high", "xhigh", "max"]));
        st.codex_efforts.insert("gpt-6-astra".into(), names(&["low", "medium", "high"]));
        let want = Some(names(&["low", "medium", "high", "xhigh", "max"]));
        assert_eq!(effort_names(&st, "astra"), want);
        assert_eq!(model_effort_names(&st, "astra", "gpt-6.3-astra"), want);
        st.codex_efforts.insert("gpt-6.2-astra".into(), names(&["low", "medium", "high", "xhigh", "max", "persistent"]));
        assert_eq!(effort_names(&st, "astra"), want, "an unlisted model never takes Persistent from another");
        assert_eq!(effort_names(&State::default(), "astra"), None, "no data at all stays unknown");
    }

    /// Persistent is sent only when the model's own capability row lists it: with no discovery data (a failed probe,
    /// a signed-out login) a saved Persistent launches as max, so its 24-hour turn never starts on a model that may
    /// lack it; other levels still go unchanged (@integ-sol-d's docs-gate review m9ddbf1a441fa).
    #[test]
    fn without_capability_data_persistent_launches_as_max() {
        assert_eq!(launch_from(None, "persistent"), ("max".to_string(), true));
        assert_eq!(launch_from(None, "high"), ("high".to_string(), false));
        let listed = Some(vec!["max".to_string(), "persistent".to_string()]);
        assert_eq!(launch_from(listed, "persistent"), ("persistent".to_string(), false));
    }

    /// Astra's row names its latest, 6.3, which every seat without a pin runs; 6 stays pinnable. No row names a
    /// "default" other than the latest (USER 2026-11-18 m62f2d7627923).
    #[test]
    fn astra_row_names_6_3_for_a_new_hire_and_keeps_6_2_and_six() {
        let astra = catalog::tier("astra").unwrap();
        assert_eq!(catalog::display_name(astra, Some("6")).as_deref(), Some("ChatGPT Astra 6"));
        assert_eq!(catalog::model_for("astra", None), "gpt-6.3-astra");
        let row = tier_rows(catalog::OPENAI, false).into_iter().find(|r| r["tier"] == "astra").unwrap();
        assert_eq!(row["model"], "gpt-6.3-astra");
        assert_eq!(row["display_name"], "ChatGPT Astra 6.3");
        assert_eq!(row["display_versions"]["6"], "ChatGPT Astra 6");
        assert_eq!(row["display_versions"]["6.2"], "ChatGPT Astra 6.2");
        assert_eq!(row["display_versions"]["6.3"], "ChatGPT Astra 6.3");
        assert!(row.get("legacy_version").is_none(), "no default other than the latest");
        assert_eq!(row["seat"], 8.0);
    }

    #[test]
    fn terra_names_gpt_6_1_and_keeps_its_5_6_pin() {
        assert_named_version("terra", "6.1", "ChatGPT Terra 6.1");
        let terra = catalog::tier("terra").unwrap();
        assert_eq!(catalog::display_name(terra, Some("5.6")).as_deref(), Some("ChatGPT Terra 5.6"));
        assert_eq!(catalog::model_for("terra", Some("5.6")), "gpt-5.6-terra");
        // a current tier: offered without "show legacy models"
        assert!(tier_rows(catalog::OPENAI, false).iter().any(|row| row["tier"] == "terra"));
    }

    #[test]
    fn legacy_pro_names_its_existing_model_version() {
        assert_named_version("pro", "3.1", "Gemini Pro 3.1");
    }

    #[test]
    fn luna_retains_version_six_and_older_pins() {
        assert_named_version("luna", "6", "ChatGPT Luna 6");
        let luna = catalog::tier("luna").unwrap();
        assert_eq!(catalog::display_name(luna, Some("5.6")).as_deref(), Some("ChatGPT Luna 5.6"));
        assert_eq!(catalog::model_for("luna", Some("5.6")), "gpt-5.6-luna");
    }

    /// What a NEW Fable hire gets is what the tier rows tell the user: 5.2.
    #[test]
    fn the_fable_tier_row_names_what_a_new_hire_gets() {
        let row = tier_rows(catalog::CLAUDE, false).into_iter().find(|r| r["tier"] == "fable").unwrap();
        assert_eq!(row["model"], "claude-fable-5-2");
        assert_eq!(row["display_name"], "Claude Fable 5.2");
        assert_eq!(row["display_versions"]["5.1"], "Claude Fable 5.1");
        assert_eq!(row["display_versions"]["5.2"], "Claude Fable 5.2");
        assert!(row.get("legacy_version").is_none(), "no default other than the latest");
    }

    #[test]
    fn every_numbered_static_model_has_a_default_display_version() {
        for tier in catalog::tiers().iter().filter(|tier| tier.model.bytes().any(|c| c.is_ascii_digit())) {
            let version = tier.versions.iter().find(|v| v.model == tier.model)
                .unwrap_or_else(|| panic!("{} lacks its default model version", tier.tier)).key.as_str();
            assert!(catalog::display_name(tier, None).unwrap().ends_with(&format!(" {version}")));
        }
        assert_eq!(catalog::display_name(catalog::tier("gpt-reserve").unwrap(), None).as_deref(),
            Some("ChatGPT Reserve"));
    }
}

#[cfg(test)]
mod codex_location_tests {
    use super::*;

    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            let nonce = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
            Self(std::env::temp_dir().join(format!("orgtree-codex-location-{}-{nonce}", std::process::id())))
        }
        fn local(&self) -> PathBuf { self.0.join(".local").join("bin").join("codex") }
        fn standalone(&self) -> PathBuf {
            self.0.join(".codex").join("packages").join("standalone").join("current").join("bin").join("codex")
        }
        fn write(&self, path: &Path) {
            assert!(path.starts_with(&self.0));
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, b"presence only, never execute").unwrap();
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
    }

    // A Steam Frame's desktop PATH is /usr/local/bin:/usr/bin: Codex in ~/.local/bin was
    // not found (docket 4-6-4-linux-appimage-boot-unit-takeover-fallback).
    #[test]
    fn the_user_install_in_local_bin_is_found_without_path() {
        let f = Fixture::new(); f.write(&f.local());
        assert_eq!(known_codex(&f.0, true), Some(f.local()));
    }
    #[test]
    fn the_standalone_package_is_found_without_path() {
        let f = Fixture::new(); f.write(&f.standalone());
        assert_eq!(known_codex(&f.0, true), Some(f.standalone()));
    }
    #[test]
    fn local_bin_comes_before_the_standalone_package() {
        let f = Fixture::new(); f.write(&f.standalone()); f.write(&f.local());
        assert_eq!(known_codex(&f.0, true), Some(f.local()));
    }
    #[test]
    fn nothing_installed_is_nothing_found_and_a_folder_is_not_a_program() {
        let f = Fixture::new();
        assert_eq!(known_codex(&f.0, true), None);
        std::fs::create_dir_all(f.local()).unwrap();
        assert_eq!(known_codex(&f.0, true), None);
    }
    // Windows keeps its own lookups (the npm vendor executable, then PATH).
    #[test]
    fn windows_keeps_its_own_lookups() {
        let f = Fixture::new(); f.write(&f.local()); f.write(&f.standalone());
        assert_eq!(known_codex(&f.0, false), None);
    }
}

#[cfg(test)]
mod claude_location_tests {
    use super::*;

    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            let nonce = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
            Self(std::env::temp_dir().join(format!("orgtree-claude-location-{}-{nonce}", std::process::id())))
        }
        fn appdata(&self) -> PathBuf { self.0.join("AppData").join("Roaming") }
        fn native(&self) -> PathBuf { self.0.join(".local").join("bin").join(crate::util::exe_name("claude")) }
        fn shim(&self) -> PathBuf { self.appdata().join("npm").join("claude.cmd") }
        fn write(&self, path: &Path) {
            assert!(path.starts_with(&self.0));
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, b"presence only, never execute").unwrap();
        }
        fn locate(&self) -> Option<PathBuf> { known_claude(&self.0, Some(&self.appdata())) }
    }
    impl Drop for Fixture {
        fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
    }

    #[test]
    fn native_install_is_found_without_path_or_appdata() {
        let f = Fixture::new(); f.write(&f.native());
        assert_eq!(known_claude(&f.0, None), Some(f.native()));
    }
    #[test]
    #[cfg(windows)]
    fn npm_global_shim_is_found_without_path() {
        let f = Fixture::new(); f.write(&f.shim());
        assert_eq!(f.locate(), Some(f.shim()));
    }
    #[test]
    fn native_install_keeps_precedence_over_npm_shim() {
        let f = Fixture::new(); f.write(&f.native()); f.write(&f.shim());
        assert_eq!(f.locate(), Some(f.native()));
    }
    #[test]
    fn npm_real_executable_keeps_precedence() {
        let f = Fixture::new(); f.write(&f.native()); f.write(&f.shim());
        let exe = f.appdata().join("npm/node_modules/@anthropic-ai/claude-code/bin/claude.exe");
        f.write(&exe);
        assert_eq!(f.locate(), Some(exe));
    }
    #[test]
    fn missing_files_and_directories_are_not_installs() {
        let f = Fixture::new();
        assert_eq!(f.locate(), None);
        std::fs::create_dir_all(f.native()).unwrap();
        assert_eq!(f.locate(), None);
    }
}

#[cfg(test)]
mod conditional_tests {
    use super::agy_offers;

    #[test]
    fn static_provider_tier_rows_include_catalog_display_names_and_versions() {
        let opus = super::tier_rows(super::catalog::CLAUDE, false).into_iter()
            .find(|row| row["tier"] == "opus").unwrap();
        assert_eq!(opus["display_name"], "Claude Opus 5.6");
        assert_eq!(opus["display_versions"]["5.5"], "Claude Opus 5.5");
        assert_eq!(opus["display_versions"]["5"], "Claude Opus 5");

        let sol = super::tier_rows(super::catalog::OPENAI, false).into_iter()
            .find(|row| row["tier"] == "sol").unwrap();
        assert_eq!(sol["display_name"], "ChatGPT Sol 6.2", "what a new hire gets");
        assert_eq!(sol["model"], "gpt-6.2-sol");
        assert_eq!(sol["display_versions"]["6.1"], "ChatGPT Sol 6.1");
        assert_eq!(sol["display_versions"]["6"], "ChatGPT Sol 6");
        assert!(sol.get("legacy_version").is_none(), "no default other than the latest");

        let muse = super::tier_rows(super::catalog::MUSE, false).into_iter()
            .find(|row| row["tier"] == "wonder-full").unwrap();
        assert_eq!(muse["display_name"], "Muse Wonder Full 1.0");

        let google = super::tier_rows(super::catalog::GOOGLE, false);
        let agy_opus = google.iter().find(|row| row["tier"] == "agy-opus").unwrap();
        assert_eq!(agy_opus["display_name"], "Opus 5.5");
        assert_eq!(agy_opus["display_versions"]["5.5"], "Opus 5.5");
        let argon = google.iter().find(|row| row["tier"] == "argon").unwrap();
        assert_eq!(argon["display_name"], "Gemini Argon 4");
    }

    #[test]
    fn carbon_is_offered_only_while_agy_lists_it() {
        let without: Vec<String> = ["gemini-3.8-flash", "gemini-4-argon", "gemini-4-krypton-high"].map(String::from).to_vec();
        assert!(!agy_offers("carbon", &without));
        assert!(!agy_offers("carbon", &[]));
        for listed in ["gemini-4-carbon", "gemini-4-carbon-high", "gemini-4-carbon-low"] {
            assert!(agy_offers("carbon", &[listed.to_string()]), "{listed}");
        }
        // the three conditional tiers are judged independently, each by its
        // exact id; flash is never conditional
        assert!(agy_offers("argon", &without) && agy_offers("krypton", &without));
        assert!(!agy_offers("argon", &["gemini-4-argonite".to_string(), "gemini-4-argon-2".to_string()]));
        assert!(!agy_offers("argon", &[]) && !agy_offers("krypton", &[]));
        assert!(agy_offers("flash", &[]));
        let row = super::catalog::tier("carbon").unwrap();
        assert_eq!((row.provider, row.model.as_str(), row.letter.as_str(), row.seat, row.conditional), (super::catalog::GOOGLE, "gemini-4-carbon", "C", 4.0, true));
    }
}

#[cfg(test)]
mod hydrogen_tests {
    use super::*;

    /// USER 2026-11-13 m6258781910ea: Hydrogen may be placed on every Antigravity account whatever `agy models`
    /// says; the list is only evidence for explaining a failed turn (`agy_lists`). Legacy since
    /// USER 2026-12-22 m6d3676ab0671: like Flash, a row only with legacy asked for.
    #[test]
    fn hydrogen_waits_on_no_list_and_leaves_the_payload_rows_like_flash() {
        let other: Vec<String> = ["gemini-3.8-flash", "gemini-4-argon", "gemini-4-carbon-high"].map(String::from).to_vec();
        assert!(agy_offers("hydrogen", &other) && agy_offers("hydrogen", &[]) && agy_offers("hydrogen", &["gemini-4-hydrogen".to_string()]));
        assert!(!agy_offers("carbon", &[]), "control: the conditional tiers still follow the list");
        // the rows the desktop lists: Hydrogen and Flash only with legacy asked for
        let current = tier_rows(catalog::GOOGLE, false);
        let all = tier_rows(catalog::GOOGLE, true);
        assert!(all.iter().any(|r| r["tier"] == "hydrogen" && r["seat"] == 1.0 && r["letter"] == "H"
            && r["model"] == "gemini-4-hydrogen" && r["display_name"] == "Gemini Hydrogen 4"));
        for gone in ["hydrogen", "flash"] {
            assert!(!current.iter().any(|r| r["tier"] == gone), "{gone} is behind Show legacy models");
            assert!(all.iter().any(|r| r["tier"] == gone), "{gone}");
        }
    }

    #[tokio::test]
    async fn the_logins_list_is_evidence_only_once_it_is_confirmed() {
        let engine = Engine::for_tests(std::path::PathBuf::new());
        assert_eq!(agy_lists(&engine, "gemini-4-hydrogen"), None, "no list read yet: unknown, not absent");
        agy_auth::catalog_test_metadata(&engine, Ok(Some(agy_auth::Stamp(1))));
        agy_auth::record_catalog_identity(&engine, agy_auth::Stamp(1), Some("a@example.invalid"));
        let listed = |ids: &[&str]| {
            let catalog = agy_models::Catalog { ids: ids.iter().map(|s| s.to_string()).collect(), identity: agy_auth::catalog_identity(&engine) };
            apply_agy_model_read(&engine, Ok(catalog));
        };
        listed(&["gemini-3.8-flash-high", "gemini-4-carbon-high"]);
        assert_eq!(agy_lists(&engine, "gemini-4-hydrogen"), Some(false));
        assert_eq!(agy_lists(&engine, "gemini-4-carbon"), Some(true));
        listed(&["gemini-4-hydrogen-low", "gemini-4-hydrogen-high"]);
        assert_eq!(agy_lists(&engine, "gemini-4-hydrogen"), Some(true));
        // another login signs in: the old list says nothing about it
        agy_auth::catalog_test_metadata(&engine, Ok(Some(agy_auth::Stamp(2))));
        agy_auth::record_catalog_identity(&engine, agy_auth::Stamp(2), Some("b@example.invalid"));
        assert_eq!(agy_lists(&engine, "gemini-4-hydrogen"), None);
    }
}

#[cfg(test)]
mod muse_offer_tests {
    use super::*;

    fn login(id: &str) -> crate::accounts::AccountInfo {
        crate::accounts::AccountInfo {
            id: id.into(), provider: catalog::MUSE.into(), kind: "managed".into(), label: String::new(), email: None,
            tint_ordinal: 0, auth: "authenticated".into(), config_dir: None, enabled: true, origin_org: None,
            marks: Default::default(), ord: 0, ambient: false, credential: 0, harness: None,
        }
    }

    fn catalog_of(models: &[&str]) -> muse_models::MuseCatalog {
        muse_models::parse_catalog(&serde_json::json!({ "source": "providerCatalog", "models": models.iter()
            .map(|m| serde_json::json!({ "modelId": m, "profileId": "tbh", "variants": ["low", "high"] })).collect::<Vec<_>>() }))
    }

    fn read(models: &[&str], signed_in: Option<bool>, error: Option<&str>) -> MuseLoginRead {
        MuseLoginRead { at: chrono::Utc::now(), catalog: Some(catalog_of(models)), signed_in, error: error.map(String::from) }
    }

    /// Each login is judged by its own read (the own login by discovery, a
    /// registered one by its own catalog), never by another login's; a login
    /// never read, or whose last read failed, is unknown (its older catalog is
    /// not trusted); a signed-out one offers nothing.
    #[test]
    fn muse_offer_is_each_logins_own_catalog() {
        let own = MuseDiscovery { at: chrono::Utc::now(), probe: muse_models::MuseProbe {
            account_state: Some("accountLogin".into()), catalog: Some(catalog_of(&["muse-wonder-1.0"])), ..Default::default() } };
        let logins = std::collections::HashMap::from([
            ("muse-2".to_string(), read(&["muse-wonder-full-1.0"], Some(true), None)),
            ("muse-3".to_string(), read(&["muse-wonder-full-1.0"], Some(true), Some("its metadata read took longer than 10 s"))),
            ("muse-4".to_string(), read(&["muse-wonder-full-1.0"], Some(false), None)),
        ]);
        let c = MuseCatalogs { state: Arc::new(State { muse_probe: Some(own), ..Default::default() }), logins: Arc::new(logins) };
        let (full, wonder) = ("muse-wonder-full-1.0", "muse-wonder-1.0");
        assert!(matches!(c.offer(None, full), MuseOffer::NotOffered(_)), "the own login lacks Full");
        assert!(matches!(c.offer(None, wonder), MuseOffer::Offered(_)));
        assert!(matches!(c.offer(Some(&login("muse-2")), full), MuseOffer::Offered(_)), "its own catalog offers Full");
        assert!(matches!(c.offer(Some(&login("muse-2")), wonder), MuseOffer::NotOffered(_)), "the own login's Wonder is not borrowed");
        assert!(matches!(c.offer(Some(&login("muse-3")), full), MuseOffer::Unknown(_)), "a failed read is unknown");
        assert!(matches!(c.offer(Some(&login("muse-4")), full), MuseOffer::NotOffered(_)), "a signed-out login offers nothing");
        assert!(matches!(c.offer(Some(&login("muse-9")), full), MuseOffer::Unknown(_)), "a login never read is unknown");
        let out = MuseCatalogs { state: Arc::new(State { muse_probe: Some(MuseDiscovery { at: chrono::Utc::now(),
            probe: muse_models::MuseProbe { account_state: Some("loggedOut".into()), catalog: Some(catalog_of(&[wonder])), ..Default::default() } }),
            ..Default::default() }), logins: Arc::new(Default::default()) };
        assert!(matches!(out.offer(None, wonder), MuseOffer::NotOffered(_)), "the own login signed out offers nothing");
    }
}

// A headless engine is signed in the way the guide says: into account folders, with its own
// default profile empty. Its organizations hire and run on those accounts, and a window's hire
// tiles were greyed with "isn't signed in" all the same (user report 2026-11-14, on a 4.5.11
// engine; the v4.5.11 payload has the same fields as this one).
#[cfg(test)]
mod hire_by_account_tests {
    use super::*;

    fn account(id: &str, provider: &str, kind: &str, auth: &str, enabled: bool) -> crate::accounts::AccountInfo {
        crate::accounts::AccountInfo {
            id: id.into(), provider: provider.into(), kind: kind.into(), label: String::new(), email: None,
            tint_ordinal: 0, auth: auth.into(), config_dir: None, enabled, origin_org: None,
            marks: Default::default(), ord: 0, ambient: false, credential: 0, harness: None,
        }
    }

    /// The payload of an engine whose own Claude and Codex sign-ins are signed out, with these
    /// registered accounts: `(hire_enabled, reason, hire_reason)` of one provider.
    fn hire(rows: Vec<crate::accounts::AccountInfo>, provider: &str) -> (bool, Value, Value) {
        let mut engine = Engine::for_tests(std::path::PathBuf::new());
        Arc::get_mut(&mut engine).unwrap().accounts = crate::accounts::Accounts::for_tests(rows);
        let mut st = State::clone(&engine.providers.state.load());
        st.probed = true;
        st.claude = CliStatus { installed: true, connected: false, ..Default::default() };
        st.codex = CliStatus { installed: true, connected: false, ..Default::default() };
        engine.providers.state.store(Arc::new(st));
        let all = payload(&engine);
        let entry = all["providers"].as_array().unwrap().iter().find(|p| p["id"] == provider).unwrap_or_else(|| panic!("no {provider} in {all}")).clone();
        (entry["hire_enabled"].as_bool().unwrap(), entry["reason"].clone(), entry["hire_reason"].clone())
    }

    #[tokio::test]
    async fn a_signed_in_registered_account_makes_claude_and_codex_hirable_while_the_engines_own_sign_in_is_signed_out() {
        // nothing registered: signed out, as before
        let (enabled, reason, why) = hire(vec![], catalog::CLAUDE);
        assert!(!enabled);
        assert_eq!(reason, json!("Claude is installed but not signed in"));
        assert_eq!(why, json!("signed_out"));

        // an account folder that is signed in, or an API key: hirable, with no reason left to show
        for (provider, row) in [
            (catalog::CLAUDE, account("claude-2", catalog::CLAUDE, "subscription", "authenticated", true)),
            (catalog::CLAUDE, account("claude-key", catalog::CLAUDE, "apikey", "", true)),
            (catalog::OPENAI, account("openai-1", catalog::OPENAI, "chatgpt", "authenticated", true)),
        ] {
            let id = row.id.clone();
            assert_eq!(hire(vec![row], provider), (true, Value::Null, Value::Null), "{id}");
        }
        // each provider by its own accounts
        assert!(!hire(vec![account("openai-1", catalog::OPENAI, "chatgpt", "authenticated", true)], catalog::CLAUDE).0);
        assert!(!hire(vec![account("claude-2", catalog::CLAUDE, "subscription", "authenticated", true)], catalog::OPENAI).0);
        // an account that is switched off or not signed in changes nothing
        assert!(!hire(vec![account("claude-2", catalog::CLAUDE, "subscription", "authenticated", false)], catalog::CLAUDE).0);
        assert!(!hire(vec![account("claude-2", catalog::CLAUDE, "subscription", "unauthenticated", true)], catalog::CLAUDE).0);
    }
}

/// Gemini Helium (USER 2026-12-18 m9f848c4ef116, m95b52e782358 "light hydrogen tier model. it likely replaces
/// hydrogen, but dont replace it yet. only wben listed"): a light conditional tier, offered only while the account's
/// `agy models` lists its exact id `gemini-helium` (measured on google-1, agy 1.5.32, 2026-12-18: no version part),
/// Hydrogen's levels, seat and published price. It replaced Hydrogen on 2026-12-22 (m6d3676ab0671).
#[cfg(test)]
mod helium_tests {
    use super::*;

    fn ids(v: &[&str]) -> Vec<String> { v.iter().map(|s| s.to_string()).collect() }

    /// The google-1 list as `agy models` printed it, 2026-12-18 17:58Z.
    const MEASURED: &[&str] = &["gemini-4-neon-high", "gemini-4-neon-xhigh", "gemini-4-neon-medium", "gemini-4-neon-low",
        "gemini-4-carbon-medium", "gemini-4-carbon-high", "gemini-4-carbon-low", "gemini-helium-high", "gemini-helium-xhigh",
        "gemini-helium-medium", "gemini-helium-low", "gemini-4-hydrogen-high", "gemini-4-hydrogen-xhigh",
        "gemini-4-hydrogen-medium", "gemini-4-hydrogen-low", "gemini-pro-orchestrator-neon", "gemini-pro-orchestrator",
        "claude-opus-5-5-low", "claude-opus-5-5-medium", "claude-opus-5-5-high", "claude-sonnet-5-5-low",
        "claude-sonnet-5-5-medium", "claude-sonnet-5-5-high"];

    #[test]
    fn helium_is_a_light_conditional_gemini_tier_named_like_its_agy_label() {
        let h = catalog::tier("helium").expect("Gemini Helium tier");
        assert_eq!((h.provider, h.model.as_str(), h.seat, h.conditional, h.legacy, h.live_effort), (catalog::GOOGLE, "gemini-helium", 1.0, true, false, false));
        assert_eq!(h.seat, crate::openrouter::seat_for(1.5), "the input-price seat rule: $1.50, Hydrogen's");
        assert_eq!(h.context, Some(1_048_576));
        assert_eq!(h.letter, "E", "H is Hydrogen's in the Gemini family");
        assert_eq!(catalog::display_name(h, None).as_deref(), Some("Gemini Helium"), "agy's own label, no version");
        assert_eq!(catalog::model_for("helium", None), "gemini-helium");
        assert_eq!(catalog::antigravity_pool("helium"), "gemini");
        assert!(!catalog::cost_is_estimate("helium"), "Google publishes its price");
        // USER 2026-12-22 m6d3676ab0671: it replaces Hydrogen, which is legacy and still waits on no list
        let hy = catalog::tier("hydrogen").unwrap();
        assert!(!hy.conditional && hy.legacy);
    }

    #[test]
    fn helium_is_offered_only_while_agy_lists_its_exact_id() {
        assert!(agy_offers("helium", &ids(MEASURED)));
        assert!(!agy_offers("helium", &[]));
        assert!(!agy_offers("helium", &ids(&["gemini-4-hydrogen-high", "gemini-4-neon-low"])));
        assert!(!agy_offers("helium", &ids(&["gemini-heliumx-high", "gemini-4-helium-high", "claude-helium-high"])), "exact id only");
        for id in ["gemini-helium", "gemini-helium-low", "gemini-helium-xhigh"] {
            assert!(agy_offers("helium", &ids(&[id])), "{id}");
        }
        assert!(agy_offers("hydrogen", &[]), "Hydrogen, placed by name, waits on no list");
    }

    #[test]
    fn helium_takes_hydrogens_levels_and_keeps_its_id() {
        let state = State::default();
        assert_eq!(effort_names(&state, "helium").unwrap(), ["low", "medium", "high", "xhigh"]);
        assert_eq!(effort_names(&state, "helium"), effort_names(&state, "hydrogen"));
        for (saved, sent) in [("minimal", "low"), ("low", "low"), ("medium", "medium"), ("high", "high"), ("xhigh", "xhigh"), ("max", "xhigh"), ("persistent", "xhigh")] {
            assert_eq!(catalog::antigravity_effort("helium", saved), sent, "{saved}");
        }
        assert_eq!(catalog::antigravity_model("helium", "gemini-helium", "xhigh"), "gemini-helium", "the effort is a flag, not an id suffix");
    }

    #[test]
    fn helium_turns_are_priced_at_its_published_rate() {
        // $1.50 in, $7.50 out per million (Google, 2026-12-18); cached at the usual tenth (inferred)
        let cost = crate::runtime::agy::request_cost("gemini-helium", 1_000_000, 1_000_000, 1_000_000);
        assert!((cost - (1.50 + 0.15 + 7.50)).abs() < 1e-9, "{cost}");
    }

    #[test]
    fn helium_is_listed_after_hydrogen_and_its_row_reaches_the_providers_payload() {
        let names: Vec<_> = catalog::listed().iter().filter(|t| t.provider == catalog::GOOGLE).map(|t| t.tier.as_str()).collect();
        assert_eq!(&names[names.len() - 3..], &["flash", "hydrogen", "helium"]);
        let rows = tier_rows(catalog::GOOGLE, false);
        let row = rows.iter().find(|r| r["tier"] == "helium").expect("helium row");
        assert_eq!((row["display_name"].as_str(), row["letter"].as_str(), row["seat"].as_f64()), (Some("Gemini Helium"), Some("E"), Some(1.0)));
    }
}

#[cfg(test)]
mod neon_tests {
    use super::*;

    #[test]
    fn neon_catalog_preserves_identity_and_resolves_latest_or_pin() {
        let n = catalog::tier("neon").expect("speculative Neon tier");
        assert_eq!((n.provider, n.model.as_str(), n.letter.as_str(), n.seat), (catalog::GOOGLE, "gemini-4-neon", "N", 3.0), "USER 2026-11-25 meb8ff6987262: neon should cost 3");
        let pairs: Vec<(&str, &str)> = n.versions.iter().map(|v| (v.key.as_str(), v.model.as_str())).collect();
        assert_eq!(pairs, &[("4", "gemini-4-neon")]);
        assert_eq!(n.context, Some(1_000_000));
        assert!(!n.live_effort && !n.legacy && n.conditional && n.pricing.is_some());
        assert_eq!(catalog::display_name(n, None).as_deref(), Some("Gemini Neon 4"));
        assert_eq!(catalog::version_view("neon", None)["resolved_version"], "4");
        assert_eq!(catalog::model_for("neon", Some("4")), "gemini-4-neon");
        let names: Vec<_> = catalog::tiers().iter().map(|t| t.tier.as_str()).collect();
        let k = names.iter().position(|t| *t == "krypton").unwrap();
        assert_eq!(&names[k..k+3], &["krypton", "neon", "carbon"]);
    }

    #[test]
    fn neon_effort_matches_hydrogen_and_keeps_the_model_id() {
        let state = State::default();
        let neon = effort_names(&state, "neon").unwrap();
        assert_eq!(neon, effort_names(&state, "hydrogen").unwrap());
        assert_eq!(neon, ["low", "medium", "high", "xhigh"]);
        assert_eq!(catalog::antigravity_effort("neon", "medium"), "medium");
        assert_eq!(catalog::antigravity_effort("neon", "xhigh"), "xhigh");
        assert_eq!(catalog::antigravity_effort("neon", "max"), "xhigh");
        assert_eq!(catalog::antigravity_effort("neon", "minimal"), "low");
        assert_eq!(catalog::antigravity_model("neon", "gemini-4-neon", "xhigh"), "gemini-4-neon");
        assert_eq!(effort_names(&state, "krypton").unwrap(), ["low", "high"]);
    }

    /// Gemini Titanium (USER 2026-12-16 m1a4cebc3624c, meaf051b9b61a "Conditional tier now"): its id is not known,
    /// so it is found by NAME, a Gemini id with a `titanium` part, bare or with an effort suffix. Offered only
    /// then, with exactly the levels its listed suffixes name, and its turns run the id the list gives.
    #[test]
    fn titanium_is_offered_by_name_with_its_listed_levels_and_runs_the_listed_id() {
        let ids = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<String>>();
        let measured = ids(&["gemini-4-neon-low", "gemini-4-carbon-high", "gemini-4-hydrogen-xhigh", "claude-opus-5-5-high"]);
        assert!(!agy_offers("titanium", &measured), "this PC's list (2026-12-16) has none");
        assert!(!agy_offers("titanium", &[]));
        assert!(!agy_offers("titanium", &ids(&["gemini-4-titaniumx-high", "claude-titanium-high", "titanium"])), "a part of a Gemini id only");
        let listed = ids(&["gemini-4-carbon-high", "gemini-4.2-titanium-preview-low", "gemini-4.2-titanium-preview-high", "gemini-4.2-titanium-preview-xhigh"]);
        assert!(agy_offers("titanium", &listed));
        let mut st = State::default();
        st.agy_models = listed.clone();
        assert_eq!(effort_names(&st, "titanium").unwrap(), ["low", "high", "xhigh"], "exactly the listed suffixes");
        assert_eq!(agy_run_model_from("titanium", "gemini-4-titanium", &listed), "gemini-4.2-titanium-preview");
        assert_eq!(agy_run_model_from("titanium", "gemini-4-titanium", &[]), "gemini-4-titanium", "unlisted: the catalog's");
        assert_eq!(agy_run_model_from("carbon", "gemini-4-carbon", &listed), "gemini-4-carbon", "other tiers unchanged");
        // the longest suffix wins: "-xhigh" is not read as "-high" on an "...-x" id (review of 1e97b56)
        let xfirst = ids(&["gemini-4-titanium-xhigh", "gemini-4-titanium-low"]);
        assert_eq!(agy_run_model_from("titanium", "gemini-4-titanium", &xfirst), "gemini-4-titanium", "xhigh listed first");
        st.agy_models = xfirst;
        assert_eq!(effort_names(&st, "titanium").unwrap(), ["low", "xhigh"]);
        let xonly = ids(&["gemini-5-titanium-xhigh"]);
        assert_eq!(agy_run_model_from("titanium", "gemini-4-titanium", &xonly), "gemini-5-titanium", "only xhigh listed");
        st.agy_models = xonly;
        assert_eq!(effort_names(&st, "titanium").unwrap(), ["xhigh"]);
        st.agy_models = ids(&["gemini-4-titanium"]);
        assert_eq!(effort_names(&st, "titanium").unwrap(), ["low", "high"], "bare id, no suffixes: the safe Gemini pair");
        let (sent, _) = catalog::launch_effort("max", &ids(&["low", "high", "xhigh"]));
        assert_eq!(sent, "xhigh", "a saved level launches as the nearest listed one");
        let t = catalog::tier("titanium").unwrap();
        assert!(t.conditional && !t.legacy && t.provider == catalog::GOOGLE);
        assert_eq!((t.seat, catalog::seat_price("titanium")), (4.0, catalog::seat_price("carbon")), "Carbon's seat, an estimate");
        assert!(catalog::cost_is_estimate("titanium"));
    }

    #[test]
    fn speculative_neon_offers_are_independent_and_require_its_exact_id() {
        for mask in 0..16 {
            let tiers = ["argon", "krypton", "neon", "carbon"];
            let ids: Vec<_> = tiers.iter().enumerate().filter(|(i, _)| mask & (1 << i) != 0)
                .map(|(_, t)| format!("gemini-4-{t}")).collect();
            for (i, tier) in tiers.iter().enumerate() {
                assert_eq!(agy_offers(tier, &ids), mask & (1 << i) != 0, "{tier}: {ids:?}");
            }
        }
        assert!(!agy_offers("neon", &["gemini-4-neon-2".into(), "gemini-4-neonite".into()]));
        for id in ["gemini-4-neon", "gemini-4-neon-low", "gemini-4-neon-high"] {
            assert!(agy_offers("neon", &[id.into()]));
        }
        assert!(!catalog::tier("neon").unwrap().legacy);
        assert!(catalog::tier("pro").unwrap().legacy && catalog::tier("flash").unwrap().legacy);
    }

    /// USER 2026-12-01 09:15:44Z m01c92487688f "mark argon as permanently legacy": out of every list of current
    /// tiers (staffing options, list_tiers), with no condition. Its Antigravity row stays in the providers payload
    /// while agy lists it: that row is the desktop's evidence it can run, which "Show legacy models" still needs.
    #[test]
    fn argon_is_permanently_legacy_and_its_row_stays_as_availability() {
        let argon = catalog::tier("argon").unwrap();
        assert!(argon.legacy, "Argon is legacy");
        assert!(argon.conditional, "and still offered only while agy lists it");
        let google = super::tier_rows(catalog::GOOGLE, false);
        assert!(google.iter().any(|r| r["tier"] == "argon"), "the availability row stays");
        for gone in ["pro", "flash"] {
            assert!(!google.iter().any(|r| r["tier"] == gone), "POSITIVE CONTROL: legacy {gone} has no row, as before");
        }
    }

    /// USER 2026-12-18 13:55:18Z m4d51625d1e65 "mark carbon as legacy again, fully this time, like argon": Carbon is
    /// permanently legacy exactly as Argon is (out of list_tiers and the staffing options), and its Antigravity row
    /// stays while agy lists it, as the desktop's evidence behind "Show legacy models". Neon stays current.
    #[test]
    fn carbon_is_permanently_legacy_like_argon_and_its_row_stays_as_availability() {
        let carbon = catalog::tier("carbon").unwrap();
        assert!(carbon.legacy, "Carbon is legacy");
        assert!(carbon.conditional, "and still offered only while agy lists it");
        assert_eq!((carbon.seat, carbon.letter.as_str(), carbon.model.as_str()), (4.0, "C", "gemini-4-carbon"), "seats on it keep their identity");
        let google = super::tier_rows(catalog::GOOGLE, false);
        assert!(google.iter().any(|r| r["tier"] == "carbon"), "the availability row stays");
        assert!(!catalog::tier("neon").unwrap().legacy, "POSITIVE CONTROL: Neon stays current");
    }
}

#[cfg(test)]
mod codex_probe_fallback_tests {
    use super::*;
    use crate::accounts::AccountInfo;
    use std::ffi::OsString;
    use std::sync::OnceLock;
    use tokio::sync::Mutex;

    fn env_lock() -> &'static Mutex<()> {
        static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
        LOCK.get_or_init(|| Mutex::new(()))
    }

    struct TempRoot(PathBuf);
    impl TempRoot {
        fn new() -> Self {
            let p = std::env::temp_dir().join(format!(
                "orgtree-codex-probe-fallback-{}-{}",
                std::process::id(),
                uuid::Uuid::new_v4()
            ));
            std::fs::create_dir_all(&p).unwrap();
            Self(p)
        }
    }
    impl Drop for TempRoot {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    struct EnvGuard(Vec<(&'static str, Option<OsString>)>);
    impl EnvGuard {
        fn new() -> Self {
            Self(Vec::new())
        }
        fn set(&mut self, key: &'static str, value: impl AsRef<std::ffi::OsStr>) {
            if !self.0.iter().any(|(k, _)| *k == key) {
                self.0.push((key, std::env::var_os(key)));
            }
            std::env::set_var(key, value);
        }
        fn remove(&mut self, key: &'static str) {
            if !self.0.iter().any(|(k, _)| *k == key) {
                self.0.push((key, std::env::var_os(key)));
            }
            std::env::remove_var(key);
        }
    }
    impl Drop for EnvGuard {
        fn drop(&mut self) {
            for (k, prev) in self.0.drain(..).rev() {
                match prev {
                    Some(v) => std::env::set_var(k, v),
                    None => std::env::remove_var(k),
                }
            }
        }
    }

    fn write_fake_codex(root: &Path, primary_codex_dir: &Path, log_path: &Path) -> PathBuf {
        let model_list_ok = r#"{"jsonrpc":"2.0","id":2,"result":{"data":[{"id":"gpt-6.3-astra","inputModalities":["text","image","audio"],"supportedReasoningEfforts":[{"reasoningEffort":"low"},{"reasoningEffort":"medium"},{"reasoningEffort":"high"},{"reasoningEffort":"xhigh"},{"reasoningEffort":"max"},{"reasoningEffort":"persistent"}],"serviceTiers":[{"id":"default"},{"id":"priority"}]},{"id":"gpt-6.2-astra","inputModalities":["text","image"],"supportedReasoningEfforts":[{"reasoningEffort":"low"},{"reasoningEffort":"medium"},{"reasoningEffort":"high"},{"reasoningEffort":"xhigh"},{"reasoningEffort":"max"}]},{"id":"gpt-6.2-sol","supportedReasoningEfforts":[{"reasoningEffort":"low"},{"reasoningEffort":"medium"},{"reasoningEffort":"high"},{"reasoningEffort":"xhigh"},{"reasoningEffort":"max"}],"serviceTiers":[{"id":"priority"}]}],"nextCursor":null}}"#;
        #[cfg(windows)]
        {
            // cmd.exe `set /p` buffers up to 1024 bytes per ReadFile and drops any
            // pipelined second line (`initialized` + `model/list`), so delegate to
            // a tiny PowerShell line-reader that serves JSON-RPC until stdin EOF.
            let ps_escape = |s: &str| s.replace('\'', "''");
            let log_lit = ps_escape(&log_path.to_string_lossy());
            let primary_lit = ps_escape(&primary_codex_dir.to_string_lossy());
            let ok_lit = ps_escape(model_list_ok);
            let ps1_path = root.join("fake-codex.ps1");
            let ps1_script = format!(
                "param([Parameter(ValueFromRemainingArguments=$true)][string[]]$CliArgs)\r\n\
                 if ($CliArgs.Count -gt 0 -and $CliArgs[0] -eq '--version') {{\r\n\
                   [Console]::Out.WriteLine('codex-cli 0.177.3')\r\n\
                   exit 0\r\n\
                 }}\r\n\
                 if ($CliArgs.Count -eq 0 -or $CliArgs[0] -ne 'app-server') {{ exit 2 }}\r\n\
                 if ($env:CODEX_HOME) {{\r\n\
                   [System.IO.File]::AppendAllText('{log}', \"$env:CODEX_HOME`n\")\r\n\
                   $active = $env:CODEX_HOME\r\n\
                 }} else {{\r\n\
                   [System.IO.File]::AppendAllText('{log}', \"UNSET`n\")\r\n\
                   $active = '{primary}'\r\n\
                 }}\r\n\
                 while ($null -ne ($line = [Console]::In.ReadLine())) {{\r\n\
                   if ($line -match '\"method\"\\s*:\\s*\"initialize\"') {{\r\n\
                     [Console]::Out.WriteLine('{{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{{\"userAgent\":\"fake-codex\"}}}}')\r\n\
                     [Console]::Out.Flush()\r\n\
                   }} elseif ($line -match '\"method\"\\s*:\\s*\"model/list\"') {{\r\n\
                     if (Test-Path -LiteralPath (Join-Path $active 'probe-ok.flag')) {{\r\n\
                       [Console]::Out.WriteLine('{ok}')\r\n\
                     }} else {{\r\n\
                       [Console]::Out.WriteLine('{{\"jsonrpc\":\"2.0\",\"id\":2,\"error\":{{\"code\":-32000,\"message\":\"not authenticated\"}}}}')\r\n\
                     }}\r\n\
                     [Console]::Out.Flush()\r\n\
                   }}\r\n\
                 }}\r\n\
                 exit 0\r\n",
                log = log_lit,
                primary = primary_lit,
                ok = ok_lit,
            );
            std::fs::write(&ps1_path, ps1_script).unwrap();
            let path = root.join("fake-codex.cmd");
            let cmd_script = "@echo off\r\npowershell.exe -NoProfile -NonInteractive -ExecutionPolicy Bypass -File \"%~dp0fake-codex.ps1\" %*\r\n";
            std::fs::write(&path, cmd_script).unwrap();
            path
        }
        #[cfg(not(windows))]
        {
            use std::os::unix::fs::PermissionsExt;
            let sh_escape = |s: &str| s.replace('\'', "'\\''");
            let log_lit = sh_escape(&log_path.to_string_lossy());
            let primary_lit = sh_escape(&primary_codex_dir.to_string_lossy());
            let ok_lit = sh_escape(model_list_ok);
            let path = root.join("fake-codex.sh");
            let script = format!(
                "#!/bin/sh\n\
                 if [ \"$1\" = \"--version\" ]; then\n\
                   echo \"codex-cli 0.177.3\"\n\
                   exit 0\n\
                 fi\n\
                 if [ \"$1\" != \"app-server\" ]; then\n\
                   exit 2\n\
                 fi\n\
                 if [ -n \"${{CODEX_HOME:-}}\" ]; then\n\
                   printf '%s\\n' \"$CODEX_HOME\" >> '{log}'\n\
                   ACTIVE_HOME=\"$CODEX_HOME\"\n\
                 else\n\
                   printf 'UNSET\\n' >> '{log}'\n\
                   ACTIVE_HOME='{primary}'\n\
                 fi\n\
                 while IFS= read -r line; do\n\
                   case \"$line\" in\n\
                     *'\"method\":\"initialize\"'*)\n\
                       printf '%s\\n' '{{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{{\"userAgent\":\"fake-codex\"}}}}'\n\
                       ;;\n\
                     *'\"method\":\"model/list\"'*)\n\
                       if [ -f \"$ACTIVE_HOME/probe-ok.flag\" ]; then\n\
                         printf '%s\\n' '{ok}'\n\
                       else\n\
                         printf '%s\\n' '{{\"jsonrpc\":\"2.0\",\"id\":2,\"error\":{{\"code\":-32000,\"message\":\"not authenticated\"}}}}'\n\
                       fi\n\
                       ;;\n\
                   esac\n\
                 done\n\
                 exit 0\n",
                log = log_lit,
                primary = primary_lit,
                ok = ok_lit,
            );
            std::fs::write(&path, script).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
            path
        }
    }

    fn make_codex_dir(dir: &Path, auth: bool, ok: bool) -> PathBuf {
        std::fs::create_dir_all(dir).unwrap();
        if auth {
            std::fs::write(dir.join("auth.json"), r#"{"tokens":{"access_token":"synthetic"}}"#).unwrap();
        }
        if ok {
            std::fs::write(dir.join("probe-ok.flag"), "ok").unwrap();
        }
        dir.to_path_buf()
    }

    fn acct(id: &str, kind: &str, auth: &str, enabled: bool, ambient: bool, ord: i64, dir: Option<&Path>) -> AccountInfo {
        AccountInfo {
            id: id.into(),
            provider: catalog::OPENAI.into(),
            kind: kind.into(),
            label: id.into(),
            email: None,
            tint_ordinal: 0,
            auth: auth.into(),
            config_dir: dir.map(|d| d.to_string_lossy().to_string()),
            enabled,
            origin_org: None,
            marks: Default::default(),
            ord,
            ambient,
            credential: 0,
            harness: None,
        }
    }

    fn read_log(log: &Path) -> Vec<String> {
        std::fs::read_to_string(log)
            .unwrap_or_default()
            .lines()
            .map(|l| l.trim().to_string())
            .filter(|l| !l.is_empty())
            .collect()
    }

    /// When primary `~/.codex` is signed out or its `model/list` probe fails, Codex capability discovery falls back
    /// to the first enabled, signed-in registered OpenAI account (`CODEX_HOME = config_dir`), populating
    /// `codex_efforts` and `codex_fast_modes` without misreporting primary sign-in status.
    #[tokio::test]
    async fn codex_capability_probe_falls_back_to_registered_openai_account() {
        let _guard = env_lock().lock().await;
        let tmp = TempRoot::new();
        let home_dir = tmp.0.join("home");
        let primary_codex = home_dir.join(".codex");
        let data_root = tmp.0.join("data");
        std::fs::create_dir_all(&primary_codex).unwrap();
        std::fs::create_dir_all(&data_root).unwrap();
        let log_path = tmp.0.join("probe.log");
        let fake_exe = write_fake_codex(&tmp.0, &primary_codex, &log_path);

        let dir_disabled = make_codex_dir(&tmp.0.join("acct-disabled"), true, true);
        let dir_signed_out = make_codex_dir(&tmp.0.join("acct-signed-out"), true, true);
        let dir_unauth = make_codex_dir(&tmp.0.join("acct-unauth"), true, true);
        let dir_no_auth = make_codex_dir(&tmp.0.join("acct-no-auth"), false, true);
        let dir_first = make_codex_dir(&tmp.0.join("acct-first"), true, true);
        let dir_second = make_codex_dir(&tmp.0.join("acct-second"), true, true);
        let dir_stale_env = make_codex_dir(&tmp.0.join("stale-env-home"), true, true);

        let mut env = EnvGuard::new();
        env.set("ORGTREE_TEST_HOME", &home_dir);
        env.set("ORGTREE_CODEX_BIN", &fake_exe);
        // Bogus inherited CODEX_HOME verifies probe strips it for primary and overrides it for fallback.
        env.set("CODEX_HOME", &dir_stale_env);
        env.remove("ORGTREE_ENGINE_SAFE_START");

        let engine = Engine::for_tests(data_root.clone());
        let registered = vec![
            acct("openai-disabled", "managed", "authenticated", false, false, 0, Some(&dir_disabled)),
            acct("openai-signed-out", "managed", "signed_out", true, false, 1, Some(&dir_signed_out)),
            acct("openai-unauth", "managed", "unauthenticated", true, false, 2, Some(&dir_unauth)),
            acct("openai-apikey", "apikey", "authenticated", true, false, 3, None),
            acct("openai-no-auth", "managed", "unobserved", true, false, 4, Some(&dir_no_auth)),
            acct("openai-first", "managed", "authenticated", true, false, 5, Some(&dir_first)),
            acct("openai-second", "managed", "authenticated", true, false, 6, Some(&dir_second)),
        ];
        engine.accounts.replace_for_tests(registered.clone());

        // Case 1: Primary ~/.codex signed out -> falls back to first enabled, signed-in registered account.
        discover_status(&engine, status_refresh::Scope::Codex, false).await;
        let st = engine.providers.state.load();
        assert!(st.codex.installed, "fake Codex binary is installed");
        assert!(!st.codex.connected, "primary ~/.codex remains signed out");
        assert_eq!(
            st.codex_efforts.get("gpt-6.3-astra").map(|v| v.as_slice()),
            Some(
                &[
                    "low".to_string(),
                    "medium".to_string(),
                    "high".to_string(),
                    "xhigh".to_string(),
                    "max".to_string(),
                    "persistent".to_string(),
                ][..]
            ),
            "fallback probe populates Astra 6.3 efforts including persistent"
        );
        assert_eq!(
            st.codex_efforts.get("gpt-6.2-astra").map(|v| v.as_slice()),
            Some(
                &[
                    "low".to_string(),
                    "medium".to_string(),
                    "high".to_string(),
                    "xhigh".to_string(),
                    "max".to_string(),
                ][..]
            ),
            "fallback probe populates Astra 6.2 efforts"
        );
        assert_eq!(st.codex_fast_modes.get("gpt-6.3-astra").map(String::as_str), Some("priority"));
        assert_eq!(st.codex_fast_modes.get("gpt-6.2-sol").map(String::as_str), Some("priority"));
        assert_eq!(st.codex_efforts_error, None, "successful fallback clears capability error");
        assert_eq!(st.codex_hears.iter().collect::<Vec<_>>(), ["gpt-6.3-astra"], "only a model that lists audio hears");
        assert_eq!(
            read_log(&log_path),
            vec![dir_first.to_string_lossy().to_string()],
            "only the first enabled signed-in registered OpenAI account is probed"
        );

        // Case 2: Primary ~/.codex signed in, primary probe fails -> falls back to openai-first (skipping ambient).
        std::fs::write(primary_codex.join("auth.json"), r#"{"tokens":{"access_token":"expired"}}"#).unwrap();
        let _ = std::fs::remove_file(&log_path);
        let mut with_ambient = vec![acct("openai-ambient", "imported", "authenticated", true, true, -1, Some(&primary_codex))];
        with_ambient.extend(registered.clone());
        engine.accounts.replace_for_tests(with_ambient);
        discover_status(&engine, status_refresh::Scope::Codex, false).await;
        let st = engine.providers.state.load();
        assert!(st.codex.connected, "primary ~/.codex has auth.json");
        assert_eq!(
            st.codex_efforts.get("gpt-6.3-astra").and_then(|v| v.last()).map(String::as_str),
            Some("persistent")
        );
        assert_eq!(st.codex_fast_modes.get("gpt-6.3-astra").map(String::as_str), Some("priority"));
        assert_eq!(st.codex_efforts_error, None);
        assert_eq!(
            read_log(&log_path),
            vec!["UNSET".to_string(), dir_first.to_string_lossy().to_string()],
            "primary probe strips CODEX_HOME first, then falls back to openai-first"
        );

        // Case 3 (Control): Primary ~/.codex signed in and primary probe succeeds -> fallback is NOT invoked.
        std::fs::write(primary_codex.join("probe-ok.flag"), "ok").unwrap();
        let _ = std::fs::remove_file(&log_path);
        discover_status(&engine, status_refresh::Scope::Codex, false).await;
        let st = engine.providers.state.load();
        assert!(st.codex.connected);
        assert_eq!(
            st.codex_efforts.get("gpt-6.3-astra").and_then(|v| v.last()).map(String::as_str),
            Some("persistent")
        );
        assert_eq!(st.codex_efforts_error, None);
        assert_eq!(
            read_log(&log_path),
            vec!["UNSET".to_string()],
            "working primary login does not spawn a second fallback probe"
        );

        // Case 4 (Control): Primary signed out and no eligible registered account -> error & empty maps.
        let _ = std::fs::remove_file(primary_codex.join("auth.json"));
        let _ = std::fs::remove_file(primary_codex.join("probe-ok.flag"));
        let _ = std::fs::remove_file(&log_path);
        engine.accounts.replace_for_tests(vec![
            acct("openai-disabled", "managed", "authenticated", false, false, 0, Some(&dir_disabled)),
            acct("openai-signed-out", "managed", "signed_out", true, false, 1, Some(&dir_signed_out)),
        ]);
        discover_status(&engine, status_refresh::Scope::Codex, false).await;
        let st = engine.providers.state.load();
        assert!(!st.codex.connected);
        assert!(st.codex_efforts.is_empty());
        assert!(st.codex_fast_modes.is_empty());
        assert!(st.codex_efforts_error.is_some());
        assert!(read_log(&log_path).is_empty(), "no ineligible account is probed");

        // Case 5 (Control): SAFE_START skips config_dir outside data_root, probes config_dir inside data_root.
        env.set("ORGTREE_ENGINE_SAFE_START", "1");
        let dir_inside = make_codex_dir(&data_root.join("profiles").join("openai-inside"), true, true);
        let _ = std::fs::remove_file(&log_path);
        engine.accounts.replace_for_tests(vec![
            acct("openai-outside", "managed", "authenticated", true, false, 0, Some(&dir_first)),
            acct("openai-inside", "managed", "authenticated", true, false, 1, Some(&dir_inside)),
        ]);
        discover_status(&engine, status_refresh::Scope::Codex, false).await;
        let st = engine.providers.state.load();
        assert_eq!(st.codex_efforts_error, None);
        assert_eq!(
            read_log(&log_path),
            vec![dir_inside.to_string_lossy().to_string()],
            "safe_start never probes a sign-in folder outside its own data_root"
        );
    }

    #[test]
    fn clamp_explicit_effort_on_matches_launch_effort_and_preserves_inherited_and_unknown() {
        let engine = Engine::for_tests(std::path::PathBuf::new());

        // Unknown Codex catalog (empty codex_efforts): never rewrites stored explicit effort.
        let mut unknown = json!({ "effort": "persistent" });
        assert_eq!(clamp_explicit_effort_on(&engine, "astra", None, None, None, &mut unknown), None);
        assert_eq!(unknown["effort"], json!("persistent"));

        // Seed Codex efforts for Astra 6.3 / 6.2 and Sol 6.2.
        let mut st = State::default();
        let names = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        st.codex_efforts.insert("gpt-6.3-astra".into(), names(&["low", "medium", "high", "xhigh", "max", "persistent"]));
        st.codex_efforts.insert("gpt-6.2-astra".into(), names(&["low", "medium", "high", "xhigh", "max"]));
        st.codex_efforts.insert("gpt-6.2-sol".into(), names(&["minimal", "low", "medium", "high", "xhigh"]));
        engine.providers.state.store(Arc::new(st));

        // Upper-bound clamps across providers and versions.
        let mut s = json!({ "effort": "persistent" });
        assert_eq!(clamp_explicit_effort_on(&engine, "neon", None, None, None, &mut s), Some(("persistent".into(), "xhigh".into())));
        assert_eq!(s["effort"], json!("xhigh"));

        let mut s = json!({ "effort": "max" });
        assert_eq!(clamp_explicit_effort_on(&engine, "neon", None, None, None, &mut s), Some(("max".into(), "xhigh".into())));
        assert_eq!(s["effort"], json!("xhigh"));

        let mut s = json!({ "effort": "persistent" });
        assert_eq!(clamp_explicit_effort_on(&engine, "pro", None, None, None, &mut s), Some(("persistent".into(), "high".into())));
        assert_eq!(s["effort"], json!("high"));

        let mut s = json!({ "effort": "persistent" });
        assert_eq!(clamp_explicit_effort_on(&engine, "opus", None, None, None, &mut s), Some(("persistent".into(), "max".into())));
        assert_eq!(s["effort"], json!("max"));

        let mut s = json!({ "effort": "persistent" });
        assert_eq!(clamp_explicit_effort_on(&engine, "astra", Some("6.2"), None, None, &mut s), Some(("persistent".into(), "max".into())));
        assert_eq!(s["effort"], json!("max"));

        // Lower-bound clamp (minimal -> low on tiers whose lowest is low).
        let mut s = json!({ "effort": "minimal" });
        assert_eq!(clamp_explicit_effort_on(&engine, "neon", None, None, None, &mut s), Some(("minimal".into(), "low".into())));
        assert_eq!(s["effort"], json!("low"));

        // Already supported: no clamp.
        let mut s = json!({ "effort": "persistent" });
        assert_eq!(clamp_explicit_effort_on(&engine, "astra", None, None, None, &mut s), None);
        assert_eq!(s["effort"], json!("persistent"));

        let mut s = json!({ "effort": "high" });
        assert_eq!(clamp_explicit_effort_on(&engine, "neon", None, None, None, &mut s), None);
        assert_eq!(s["effort"], json!("high"));

        // Inherited (absent or empty) stays untouched and is never rewritten to explicit.
        let mut inherited = json!({});
        assert_eq!(clamp_explicit_effort_on(&engine, "neon", None, None, None, &mut inherited), None);
        assert!(inherited.get("effort").is_none());

        let mut empty = json!({ "effort": "" });
        assert_eq!(clamp_explicit_effort_on(&engine, "neon", None, None, None, &mut empty), None);
        assert_eq!(empty["effort"], json!(""));
    }
}
