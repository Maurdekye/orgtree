//! "Chat from your phone" (Orgtree 4.1, docket item
//! `orgtree-4-1-chat-from-your-phone-linking-flow-or`): what this PC knows
//! about linking Hubchat on the user's phone to an organization.
//!
//! Tailscale is detected, never installed or configured: `tailscale status
//! --json` gives the PC's state (T0 not installed, T1 installed but not
//! connected, T2 connected: account, PC name, 100.x address, key expiry).
//! In rig mode the CLI is only the rig's fake (`ORGTREE_TAILSCALE_BIN`),
//! never the real one.
//!
//! Phone access is the hub's relay-only door (port 7371). For the Tailscale
//! network only, the hub binds it to this PC's 100.x address
//! (`HUB_PUBLIC_BIND`) and the engine restarts the hub when that address
//! appears, moves or goes away. Windows' firewall gets one inbound rule for
//! the door, limited to Tailscale's addresses (or the local subnet for "Use
//! my home Wi-Fi instead"), added by the desktop behind one administrator
//! prompt (apps/desktop/main/phonefirewall.ts); the engine only reads it. In
//! rig mode the rule is a mock (`rig-home\rig-firewall\rule.txt`): the real
//! firewall is never read.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use arc_swap::ArcSwapOption;
use serde::Serialize;
use serde_json::{json, Value};

use crate::engine::Engine;

/// How long one reading of `tailscale status` is reused: the panel asks
/// every few seconds while it is open ("this page updates when it's done").
pub(crate) const TS_FRESH: Duration = Duration::from_secs(2);
/// Longer cache TTL shared by background door/remote-access checks when no
/// panel needs fresh status and no address change is being confirmed.
pub(crate) const TS_BG_FRESH: Duration = Duration::from_secs(120);
const TS_TIMEOUT: Duration = Duration::from_secs(5);
const LOCALAPI_MAX_BYTES: u64 = 512 * 1024;
const LOCALAPI_STATUS_REQ: &[u8] =
    b"GET /localapi/v0/status?peers=false HTTP/1.0\r\nHost: local-tailscaled.sock\r\nSec-Tailscale: localapi\r\n\r\n";

/// The firewall rule's name (one rule; turning phone access on again replaces it).
pub const RULE_NAME: &str = "Orgtree phone access";
/// Tailscale's address ranges (CGNAT IPv4 and its ULA IPv6 prefix).
const TAILNET_REMOTE: &str = "100.64.0.0/10,fd7a:115c:a1e0::/48";
const RULE_FRESH: Duration = Duration::from_secs(30);
/// How often the background check looks for a moved door address.
const DOOR_CHECK: Duration = Duration::from_secs(30);
/// A reading that disagrees with the door is confirmed by a second one this
/// soon before the hub restarts (a restart drops every local connection).
const DOOR_CONFIRM: Duration = Duration::from_secs(5);
/// How long the card's bar (one database query) is reused.
const BAR_FRESH: Duration = Duration::from_secs(60);
/// Messages naming a wrong code while one is live: after this many the live
/// code is voided (the panel shows "New code").
const CODE_TRIES: u32 = 5;
/// Hub message ids already answered (a redelivery is not answered twice).
const ANSWERED_KEEP: usize = 200;

/// A setup code works once, for this long.
const CODE_LIFE: Duration = Duration::from_secs(10 * 60);
/// A spent or expired code is remembered this long (a redelivered message is
/// not answered twice; a late scan gets "expired", not silence).
const CODE_KEEP: Duration = Duration::from_secs(60 * 60);
/// No 0/O, 1/I: read off a screen without doubt.
const CODE_ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
/// Where Hubchat for Android is downloaded (a fixed-name asset of every release).
pub const DOWNLOAD_URL: &str = "https://github.com/Maurdekye/orgtree-hubchat/releases/latest/download/Hubchat-android.apk";
/// The trust note's marked block at the top of org.md.
const BLOCK_START: &str = "<!-- added by Connect your phone; Unlink removes it -->";
const BLOCK_END: &str = "<!-- end of the Connect your phone note -->";

#[derive(Default)]
pub struct Phone {
    ts: ArcSwapOption<(Instant, Tailscale)>,
    rule: ArcSwapOption<(Instant, Option<String>)>,
    /// one settings write at a time
    write: std::sync::Mutex<()>,
    /// the live setup code (one at a time) and recently spent ones
    codes: std::sync::Mutex<Vec<Code>>,
    slow: ArcSwapOption<(Instant, Slow)>,
    /// one link or unlink at a time (phone.json and the trust notes together)
    link_lock: tokio::sync::Mutex<()>,
    /// one org.md writer at a time per org: the trust note and the charter editor
    orgmd: std::sync::Mutex<std::collections::HashMap<i64, Arc<tokio::sync::Mutex<()>>>>,
    /// hub message ids whose setup code was answered
    answered: std::sync::Mutex<std::collections::VecDeque<String>>,
    /// a door address read once that disagrees with the door: restart only
    /// when the next reading says the same
    door_miss: std::sync::Mutex<Option<Option<String>>>,
    /// the panel is open: check the door now rather than at the next tick
    nudge: tokio::sync::Notify,
    /// the card's bar per org window (None: Home), with when it was read
    bar: std::sync::Mutex<std::collections::HashMap<Option<i64>, (Instant, Vec<String>)>>,
}

/// A setup code: held in memory only (an engine restart voids it; the panel
/// shows a new one). `code` and `url` are secrets while live and redacted in `Debug`.
#[derive(Clone)]
struct Code {
    /// `XXXX-XXXX`
    code: String,
    org_id: i64,
    org: String,
    minted: Instant,
    expires_at: chrono::DateTime<chrono::Utc>,
    /// the hub message that spent it
    used_by: Option<String>,
    /// replaced by a newer code ("New code")
    void: bool,
    /// the QR's link
    url: String,
    /// Mail hub 2.10.0 single-use invite id minted for this setup (secure hubs only)
    invite_id: Option<String>,
    /// persons on the hub when it was minted: one that appears after is
    /// probably the phone that scanned it ("Waiting for your phone…")
    persons: Vec<String>,
    /// messages that named a wrong code for this org while this one was live
    tries: u32,
}

impl std::fmt::Debug for Code {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Code")
            .field("org_id", &self.org_id)
            .field("org", &self.org)
            .field("invite_id", &self.invite_id)
            .field("void", &self.void)
            .field("used_by", &self.used_by)
            .field("code", &"*****")
            .field("url", &"*****")
            .finish()
    }
}

impl Code {
    #[nolog]
    fn live(&self) -> bool {
        self.used_by.is_none() && !self.void && self.minted.elapsed() < code_life()
    }
}

/// A code's life: 10 minutes; a rig run may shorten it
/// (`rig-home/rig-phone-code-seconds`) so a proof can see one expire.
#[logged]
fn code_life() -> Duration {
    rig_dir("rig-phone-code-seconds")
        .and_then(|f| std::fs::read_to_string(f).ok())
        .and_then(|t| t.trim().parse::<u64>().ok())
        .map(Duration::from_secs)
        .unwrap_or(CODE_LIFE)
}

/// The PC's Tailscale state, as the panel shows it.
#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct Tailscale {
    /// "T0" not installed · "T1" installed, not connected · "T2" connected
    pub state: &'static str,
    /// Tailscale's own BackendState (Running, NeedsLogin, Stopped, …), or
    /// "NoDaemon" when the CLI is there but its service does not answer
    #[serde(skip_serializing_if = "Option::is_none")]
    pub backend: Option<String>,
    /// the signed-in account (the tailnet owner's login name)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    /// this PC's name on the tailnet
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pc: Option<String>,
    /// its MagicDNS name, without the trailing dot
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dns: Option<String>,
    /// its 100.x address
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ipv4: Option<String>,
    /// when Tailscale signs this PC out (absent: key expiry is off)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key_expiry: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// The Tailscale CLI: the rig's fake in rig mode, else on PATH or in
/// Program Files (where its installer puts it).
#[logged]
pub fn tailscale_bin() -> Option<PathBuf> {
    if crate::rig::active() {
        return crate::rig::cli_bin("ORGTREE_TAILSCALE_BIN").map(|(p, _)| p);
    }
    crate::providers::which("tailscale").or_else(|| {
        ["ProgramFiles", "ProgramW6432", "ProgramFiles(x86)"]
            .iter()
            .filter_map(|v| std::env::var_os(v))
            .map(|d| PathBuf::from(d).join("Tailscale").join("tailscale.exe"))
            .find(|p| p.is_file())
    })
}

/// Read `tailscale status --json` into the panel's terms. Pure, for tests.
#[logged]
pub fn parse_status(v: &Value) -> Tailscale {
    let backend = v["BackendState"].as_str().unwrap_or("").to_string();
    let me = &v["Self"];
    let ipv4 = me["TailscaleIPs"]
        .as_array()
        .or_else(|| v["TailscaleIPs"].as_array())
        .and_then(|ips| ips.iter().filter_map(Value::as_str).find(|ip| ip.parse::<std::net::Ipv4Addr>().is_ok()))
        .map(str::to_string);
    let user = me["UserID"].as_i64().map(|id| &v["User"][id.to_string()]);
    let account = user
        .and_then(|u| u["LoginName"].as_str())
        .or_else(|| v["CurrentTailnet"]["Name"].as_str())
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let text = |x: &Value| x.as_str().filter(|s| !s.is_empty()).map(str::to_string);
    let connected = backend == "Running" && ipv4.is_some();
    Tailscale {
        state: if connected { "T2" } else { "T1" },
        backend: Some(backend),
        account: if connected { account } else { None },
        pc: text(&me["HostName"]),
        dns: text(&me["DNSName"]).map(|d| d.trim_end_matches('.').to_string()),
        ipv4: if connected { ipv4 } else { None },
        key_expiry: if connected { text(&me["KeyExpiry"]) } else { None },
        error: None,
    }
}

/// Parse a Tailscale LocalAPI HTTP/1.0 200 OK JSON object response.
#[nolog]
fn parse_localapi_http(raw: &[u8]) -> Option<Value> {
    let split = raw.windows(4).position(|w| w == b"\r\n\r\n")?;
    let head = std::str::from_utf8(&raw[..split]).ok()?;
    let status = head.lines().next()?;
    if !(status.starts_with("HTTP/1.0 200") || status.starts_with("HTTP/1.1 200")) {
        return None;
    }
    let v: Value = serde_json::from_slice(&raw[split + 4..]).ok()?;
    v.is_object().then_some(v)
}

/// Read Tailscale status directly from the local daemon's IPC pipe/socket
/// (zero subprocesses, zero conhost). Never runs in rig mode.
#[nolog]
async fn read_tailscale_localapi() -> Option<Tailscale> {
    if crate::rig::active() {
        return None;
    }
    let raw = tokio::time::timeout(TS_TIMEOUT, localapi_raw_status()).await.ok()??;
    let v = parse_localapi_http(&raw)?;
    Some(parse_status(&v))
}

#[cfg(windows)]
#[nolog]
async fn localapi_raw_status() -> Option<Vec<u8>> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::windows::named_pipe::ClientOptions;
    use windows_sys::Win32::Storage::FileSystem::{SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT};

    const PIPE: &str = r"\\.\pipe\ProtectedPrefix\Administrators\Tailscale\tailscaled";
    const ERROR_PIPE_BUSY: i32 = 231;

    let started = Instant::now();
    let mut pipe = loop {
        match ClientOptions::new()
            .security_qos_flags(SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION)
            .open(PIPE)
        {
            Ok(p) => break p,
            Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY) && started.elapsed() < Duration::from_millis(500) => {
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
            Err(_) => return None,
        }
    };
    pipe.write_all(LOCALAPI_STATUS_REQ).await.ok()?;
    pipe.flush().await.ok()?;
    let mut buf = Vec::new();
    pipe.take(LOCALAPI_MAX_BYTES + 1).read_to_end(&mut buf).await.ok()?;
    (buf.len() as u64 <= LOCALAPI_MAX_BYTES).then_some(buf)
}

#[cfg(unix)]
#[nolog]
async fn localapi_raw_status() -> Option<Vec<u8>> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::UnixStream;

    let mut sock = None;
    for path in ["/var/run/tailscale/tailscaled.sock", "/run/tailscale/tailscaled.sock"] {
        if let Ok(s) = UnixStream::connect(path).await {
            sock = Some(s);
            break;
        }
    }
    let mut sock = sock?;
    sock.write_all(LOCALAPI_STATUS_REQ).await.ok()?;
    sock.flush().await.ok()?;
    let mut buf = Vec::new();
    sock.take(LOCALAPI_MAX_BYTES + 1).read_to_end(&mut buf).await.ok()?;
    (buf.len() as u64 <= LOCALAPI_MAX_BYTES).then_some(buf)
}

#[cfg(not(any(windows, unix)))]
#[nolog]
async fn localapi_raw_status() -> Option<Vec<u8>> {
    None
}

/// Ask Tailscale now: prefer the local daemon IPC API (no child process),
/// falling back to the `tailscale status --json` CLI in rig mode or when the
/// local socket/pipe is unavailable.
#[logged]
async fn read_tailscale() -> Tailscale {
    if let Some(ts) = read_tailscale_localapi().await {
        return ts;
    }
    let Some(bin) = tailscale_bin() else { return Tailscale { state: "T0", ..Default::default() } };
    let mut cmd = tokio::process::Command::new(&bin);
    cmd.args(["status", "--json"]).stdin(std::process::Stdio::null()).kill_on_drop(true);
    crate::winproc::no_window(&mut cmd);
    let out = match tokio::time::timeout(TS_TIMEOUT, cmd.output()).await {
        Ok(Ok(o)) => o,
        // the file is there but will not run: treat it as not installed
        Ok(Err(e)) => return Tailscale { state: "T0", error: Some(format!("tailscale could not run: {e}")), ..Default::default() },
        Err(_) => {
            return Tailscale { state: "T1", backend: Some("NoDaemon".into()), error: Some("tailscale status did not answer".into()), ..Default::default() }
        }
    };
    match serde_json::from_slice::<Value>(&out.stdout) {
        Ok(v) if v.is_object() => parse_status(&v),
        // installed, but its service is stopped ("failed to connect to local Tailscale daemon")
        _ => Tailscale {
            state: "T1",
            backend: Some("NoDaemon".into()),
            error: Some(crate::util::gist(String::from_utf8_lossy(&out.stderr).trim(), 300)),
            ..Default::default()
        },
    }
}

/// The PC's Tailscale state, at most `TS_FRESH` old.
#[logged]
pub async fn tailscale(engine: &Engine) -> Tailscale {
    tailscale_cached(engine, TS_FRESH).await
}

/// The PC's Tailscale state, reusing any cached reading younger than `max_age`.
#[logged]
pub async fn tailscale_cached(engine: &Engine, max_age: Duration) -> Tailscale {
    tailscale_cached_with(engine, max_age, read_tailscale).await
}

#[nolog]
async fn tailscale_cached_with<F, Fut>(engine: &Engine, max_age: Duration, fetch: F) -> Tailscale
where F: FnOnce() -> Fut, Fut: std::future::Future<Output = Tailscale> {
    if let Some(c) = engine.phone.ts.load_full() {
        if c.0.elapsed() < max_age {
            return c.1.clone();
        }
    }
    let t = fetch().await;
    engine.phone.ts.store(Some(Arc::new((Instant::now(), t.clone()))));
    t
}

#[nolog]
fn tailscale_not_installed_msg(windows: bool) -> &'static str {
    if windows { "Tailscale is not installed on this PC." } else { "Tailscale is not installed on this computer." }
}

#[nolog]
fn tailscale_no_login_url_msg(windows: bool) -> &'static str {
    if windows {
        "Tailscale did not give a sign-in address. Open Tailscale from the Start menu and sign in there."
    } else {
        "Tailscale did not give a sign-in address. Open Tailscale on this computer and sign in there."
    }
}

#[nolog]
fn tailscale_not_connected_msg(windows: bool) -> &'static str {
    if windows { "Tailscale is not connected on this PC" } else { "Tailscale is not connected on this computer" }
}

#[nolog]
fn host_address_not_found_msg(windows: bool) -> &'static str {
    if windows {
        "This PC's address for your phone could not be found."
    } else {
        "This computer's address for your phone could not be found."
    }
}

#[nolog]
fn link_save_failed_reply(windows: bool, err: &impl std::fmt::Display, code: &str) -> String {
    let dev = if windows { "the PC" } else { "this computer" };
    format!("The link could not be saved on {dev} ({err}). Try again with a new code.\n\nSetup code: {code} expired")
}

#[nolog]
fn setup_code_expired_reply(windows: bool, code: &str) -> String {
    let dev = if windows { "your PC" } else { "your computer" };
    format!(
        "That setup code didn't work: it was already used, replaced by a newer one, or more than 10 minutes old. \
         On {dev}, click New code and scan again.\n\nSetup code: {code} expired"
    )
}

/// T1's "Sign in": start `tailscale login` and hand back the sign-in address
/// it prints, for the desktop to open in the browser. The CLI keeps waiting
/// for the sign-in to finish (at most 10 minutes); the panel sees T2 then.
#[logged]
pub async fn tailscale_login() -> Result<Value, crate::http::error::ApiError> {
    use crate::http::error::ApiError;
    use tokio::io::AsyncBufReadExt;
    let Some(bin) = tailscale_bin() else { return Err(ApiError::conflict(tailscale_not_installed_msg(cfg!(windows)))) };
    let mut cmd = tokio::process::Command::new(&bin);
    cmd.arg("login")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    crate::winproc::no_window(&mut cmd);
    let mut child = cmd.spawn().map_err(|e| ApiError::internal(format!("tailscale could not run: {e}")))?;
    let reaper_guard = crate::reaper::own_child(&child);
    let mut out = tokio::io::BufReader::new(child.stdout.take().expect("piped")).lines();
    let mut err = tokio::io::BufReader::new(child.stderr.take().expect("piped")).lines();
    let found = tokio::time::timeout(Duration::from_secs(20), async {
        let (mut out_done, mut err_done) = (false, false);
        while !(out_done && err_done) {
            let line = tokio::select! {
                l = out.next_line(), if !out_done => l.ok().flatten().or_else(|| { out_done = true; None }),
                l = err.next_line(), if !err_done => l.ok().flatten().or_else(|| { err_done = true; None }),
            };
            if let Some(url) = line.as_deref().and_then(|l| l.split_whitespace().find(|w| w.starts_with("https://"))) {
                return Some(url.to_string());
            }
        }
        None
    })
    .await
    .ok()
    .flatten();
    // the sign-in finishes in the browser; the CLI is left to notice it
    tokio::spawn(async move {
        let _ = tokio::time::timeout(Duration::from_secs(600), child.wait()).await;
        drop(reaper_guard);
    });
    match found {
        Some(url) => Ok(json!({ "url": url })),
        None => Err(ApiError::conflict(tailscale_no_login_url_msg(cfg!(windows)))),
    }
}

// ------------------------------------------------------------ settings

#[logged]
fn settings_path(engine: &Engine) -> PathBuf {
    engine.cfg.path("phone.json")
}

/// `<data>/phone.json`: the card's dismissal and the link record.
#[logged]
pub fn settings(engine: &Engine) -> Value {
    let text = std::fs::read_to_string(settings_path(engine)).ok();
    parse_settings(text.as_deref())
}

#[nolog] // Pure settings normalization; no need to log retained link records twice.
fn parse_settings(text: Option<&str>) -> Value {
    let mut v = text.and_then(|t| serde_json::from_str::<Value>(t).ok()).filter(Value::is_object).unwrap_or_else(|| json!({}));
    // Retired field: ignore every legacy value; the next ordinary save drops it.
    v.as_object_mut().expect("object normalized above").remove("keep_awake");
    v
}

/// Change the settings file under the write lock (a short read-modify-write).
#[logged]
pub fn update_settings(engine: &Engine, f: impl FnOnce(&mut Value)) -> std::io::Result<Value> {
    let _one = engine.phone.write.lock().unwrap_or_else(|p| p.into_inner());
    let mut v = settings(engine);
    f(&mut v);
    let path = settings_path(engine);
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, serde_json::to_string_pretty(&v).unwrap_or_default() + "\n")?;
    std::fs::rename(&tmp, &path)?;
    Ok(v)
}

// ------------------------------------------------------------ the door

/// A0 off · A1 on for the Tailscale network (or, scope "lan", the home
/// network) only · A2 on for every network.
#[logged]
pub fn access(hosting: &Value) -> &'static str {
    if !hosting["public_listener"].as_bool().unwrap_or(false) {
        return "A0";
    }
    match hosting["public_scope"].as_str() {
        Some("tailnet") | Some("lan") => "A1",
        _ => "A2",
    }
}

/// Where the door should listen for its scope, read now: Some(Some(ip))
/// bound to that address, Some(None) closed (Tailscale signed out or
/// stopped), None unknown (Tailscale did not answer, or no LAN address) and
/// nothing is done. Only the "tailnet" and "lan" scopes follow an address.
#[logged]
async fn door_wanted(engine: &Engine, scope: &str, confirming: bool) -> Option<Option<String>> {
    match scope {
        "tailnet" => {
            let ttl = if confirming { TS_FRESH } else { TS_BG_FRESH };
            let t = tailscale_cached(engine, ttl).await;
            // a CLI that timed out or a service that does not answer says
            // nothing about the address
            if t.error.is_some() || t.backend.as_deref() == Some("NoDaemon") {
                return None;
            }
            Some(t.ipv4)
        }
        "lan" => lan_bind().map(Some),
        _ => None,
    }
}

/// The address the door binds for "Use my home Wi-Fi instead": this PC's LAN
/// address (a rig run's hub never listens beyond loopback).
#[logged]
pub fn lan_bind() -> Option<String> {
    if crate::rig::active() {
        return Some("127.0.0.1".into());
    }
    lan_ipv4()
}

/// One check of the door against this PC's address: the hub restarts only
/// when two readings in a row agree on a different address.
#[logged]
pub async fn reconcile_door(engine: &Arc<Engine>) {
    if !crate::mailhub::hosts() {
        return;
    }
    let cfg = engine.hub.hosting_config();
    let scope = cfg["public_scope"].as_str().unwrap_or("all").to_string();
    if !cfg["public_listener"].as_bool().unwrap_or(false) {
        *engine.phone.door_miss.lock().unwrap_or_else(|p| p.into_inner()) = None;
        return;
    }
    let confirming = engine.phone.door_miss.lock().unwrap_or_else(|p| p.into_inner()).is_some();
    let Some(want) = door_wanted(engine, &scope, confirming).await else {
        *engine.phone.door_miss.lock().unwrap_or_else(|p| p.into_inner()) = None;
        return;
    };
    let st = engine.hub.state.load_full();
    // a hub that failed to start is left for the settings page, not retried here
    if want == st.door || !st.running {
        *engine.phone.door_miss.lock().unwrap_or_else(|p| p.into_inner()) = None;
        return;
    }
    let confirmed = {
        let mut miss = engine.phone.door_miss.lock().unwrap_or_else(|p| p.into_inner());
        let same = miss.as_ref() == Some(&want);
        *miss = if same { None } else { Some(want.clone()) };
        same
    };
    if confirmed {
        tracing::info!(?want, have = ?st.door, %scope, "the phone door's address changed; restarting the mail hub");
        crate::mailhub::restart_door(engine, &scope, want).await;
    }
}

/// The background check for a moved door address (every `DOOR_CHECK`, sooner
/// to confirm a change, or at once when the panel asks).
#[logged]
pub fn start(engine: &Arc<Engine>) {
    let eng = engine.clone();
    tokio::spawn(async move {
        loop {
            let wait = if eng.phone.door_miss.lock().unwrap_or_else(|p| p.into_inner()).is_some() { DOOR_CONFIRM } else { DOOR_CHECK };
            tokio::select! {
                _ = eng.shutdown.cancelled() => return,
                _ = tokio::time::sleep(wait) => {}
                _ = eng.phone.nudge.notified() => {}
            }
            reconcile_door(&eng).await;
        }
    });
}

/// The remote addresses the firewall rule admits, for a scope.
#[logged]
fn rule_remote(scope: &str) -> &'static str {
    match scope {
        "tailnet" => TAILNET_REMOTE,
        "lan" => "LocalSubnet",
        _ => "Any",
    }
}

/// A rig-mode mock folder under the fake home (None outside rig mode).
#[logged]
fn rig_dir(sub: &str) -> Option<PathBuf> {
    if !crate::rig::active() {
        return None;
    }
    crate::rig::home_dir().map(|h| h.join(sub))
}

/// The rule's remote addresses as Windows has them (None: no rule).
#[logged]
async fn read_rule() -> Option<String> {
    if let Some(dir) = rig_dir("rig-firewall") {
        return std::fs::read_to_string(dir.join("rule.txt")).ok().map(|t| t.trim().to_string());
    }
    let script = format!(
        "$r = Get-NetFirewallRule -DisplayName '{RULE_NAME}' -ErrorAction SilentlyContinue | Select-Object -First 1; \
         if ($r) {{ ($r | Get-NetFirewallAddressFilter).RemoteAddress -join ',' }}"
    );
    let mut cmd = tokio::process::Command::new("powershell.exe");
    cmd.args(["-NoProfile", "-NonInteractive", "-EncodedCommand", &encode_ps(&script)]).stdin(std::process::Stdio::null()).kill_on_drop(true);
    crate::winproc::no_window(&mut cmd);
    let out = tokio::time::timeout(Duration::from_secs(15), cmd.output()).await.ok()?.ok()?;
    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (!text.is_empty()).then_some(text)
}

/// The firewall rule, at most `RULE_FRESH` old.
#[logged]
pub async fn firewall_rule(engine: &Engine) -> Option<String> {
    if let Some(c) = engine.phone.rule.load_full() {
        if c.0.elapsed() < RULE_FRESH {
            return c.1.clone();
        }
    }
    let r = read_rule().await;
    engine.phone.rule.store(Some(Arc::new((Instant::now(), r.clone()))));
    r
}

/// PowerShell's -EncodedCommand form (UTF-16LE, base64): no quoting at all.
#[nolog]
pub(crate) fn encode_ps(script: &str) -> String {
    use base64::Engine as _;
    let bytes: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

/// "Turn on phone access" (and "Limit it to Tailscale"): the hub's door for
/// `scope`. The firewall rule is added first, by the desktop, behind one
/// administrator prompt (apps/desktop/main/phonefirewall.ts): an engine the
/// boot task started has no desktop to show that prompt on.
#[logged]
pub async fn turn_on(engine: &Arc<Engine>, scope: &str) -> Result<Value, crate::http::error::ApiError> {
    use crate::http::error::ApiError;
    if scope != "tailnet" && scope != "lan" {
        return Err(ApiError::bad_request("scope must be tailnet or lan"));
    }
    if scope == "tailnet" && tailscale(engine).await.state != "T2" {
        return Err(ApiError::conflict(tailscale_not_connected_msg(cfg!(windows))));
    }
    engine.phone.rule.store(None);
    crate::mailhub::configure(engine, &json!({ "public_listener": true, "public_scope": scope })).await.map_err(ApiError::unprocessable)?;
    Ok(state(engine, None).await)
}

// ------------------------------------------------------------ setup codes

// the setup code is a secret while it is live: it and the link that carries
// it never reach the log (#[nolog] wherever they pass)
#[nolog]
fn new_code() -> String {
    use rand::Rng;
    let mut rng = rand::rngs::OsRng;
    let c: String = (0..8).map(|_| CODE_ALPHABET[rng.gen_range(0..CODE_ALPHABET.len())] as char).collect();
    format!("{}-{}", &c[..4], &c[4..])
}

/// The code a message carries: its last non-empty line, `Setup code: XXXX-XXXX`
/// (any case, the dash optional), as `XXXX-XXXX` in upper case.
#[nolog]
pub fn code_line(body: &str) -> Option<String> {
    static RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let re = RE.get_or_init(|| regex::Regex::new(r"(?i)^\s*setup code:\s*([a-z0-9]{4})-?([a-z0-9]{4})\s*$").expect("code regex"));
    let last = body.lines().rev().find(|l| !l.trim().is_empty())?;
    let c = re.captures(last)?;
    Some(format!("{}-{}", &c[1], &c[2]).to_uppercase())
}

/// A hub address safe to write into org.md (a hub slug: letters, digits, `.`, `_`, `-`).
#[nolog]
fn plain_address(a: &str) -> bool {
    !a.is_empty() && a.len() <= 200 && a.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

/// This PC's address on its local network (the route to the internet's
/// interface; no packet is sent), for "Use my home Wi-Fi instead".
#[logged]
pub(crate) fn lan_ipv4() -> Option<String> {
    let s = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("192.0.2.1:9").ok()?;
    match s.local_addr().ok()?.ip() {
        std::net::IpAddr::V4(ip) if !ip.is_unspecified() && !ip.is_loopback() => Some(ip.to_string()),
        _ => None,
    }
}

/// A QR code as an SVG (black on white, with its quiet zone), for the panel
/// and the cards to show as an image. Not logged: the setup QR's text is the
/// link carrying the live code.
#[nolog]
pub fn qr_svg(text: &str) -> Option<String> {
    let code = qrcode::QrCode::with_error_correction_level(text.as_bytes(), qrcode::EcLevel::M).ok()?;
    Some(code.render::<qrcode::render::svg::Color>().min_dimensions(200, 200).quiet_zone(true).build())
}

#[nolog]
fn enc(s: &str) -> String {
    percent_encoding::utf8_percent_encode(s, percent_encoding::NON_ALPHANUMERIC).to_string()
}

/// Build the `hubchat://setup` link (`v=1` on open hubs; `v=2` with single-use
/// `invite` on secure hubs so older Hubchat versions prompt to upgrade first).
#[nolog]
pub(crate) fn build_setup_url(
    host: &str,
    port: u16,
    org_addr: &str,
    org_name: &str,
    hub_name: &str,
    pc: &str,
    ts_account: Option<&str>,
    code: &str,
    wifi: bool,
    invite: Option<&str>,
) -> String {
    let version = if invite.is_some() { 2 } else { 1 };
    let mut url = format!(
        "hubchat://setup?v={version}&hub={}&org={}&orgname={}&hubname={}&pc={}",
        enc(&format!("http://{host}:{port}")),
        enc(org_addr),
        enc(org_name),
        enc(hub_name),
        enc(pc)
    );
    if !wifi {
        if let Some(a) = ts_account {
            url.push_str(&format!("&ts={}", enc(a)));
        }
    }
    url.push_str(&format!("&code={}&net={}", enc(code), if wifi { "wifi" } else { "tailscale" }));
    if let Some(inv) = invite {
        url.push_str(&format!("&invite={}", enc(inv)));
    }
    url
}

/// Clean up any previous pending secure-hub phone enrollment before minting a
/// fresh code or unlinking. If `preserve_save_failed` is true and the previous
/// attempt only failed while saving locally (`save_failed: true`), returns its
/// redeemed `token_id` intact so the phone can retry with a new setup code.
/// Otherwise revokes both any unused invite and any abandoned redeemed token (P3).
#[nolog]
async fn cleanup_pending_enrollment(engine: &Arc<Engine>, preserve_save_failed: bool) -> Option<String> {
    let st = settings(engine);
    let pending = st.get("pending_enrollment")?.as_object()?.clone();
    let inv_id = pending.get("invite_id").and_then(Value::as_str).map(str::to_string);
    let stored_tid = pending.get("token_id").and_then(Value::as_str).map(str::to_string);
    let save_failed = pending.get("save_failed").and_then(Value::as_bool).unwrap_or(false);
    let linked_tid = st.pointer("/link/token_id").and_then(Value::as_str).map(str::to_string);

    if let Some(inv) = &inv_id {
        let _ = crate::mailhub::revoke_invite(engine, inv).await;
    }
    let resolved_tid = match (stored_tid, inv_id.as_deref()) {
        (Some(tid), _) => Some(tid),
        (None, Some(inv)) => crate::mailhub::find_token_by_invite(engine, inv).await,
        (None, None) => None,
    };
    if preserve_save_failed && save_failed {
        return resolved_tid;
    }
    if let Some(tid) = resolved_tid {
        if linked_tid.as_deref() != Some(tid.as_str()) {
            let _ = crate::mailhub::revoke_token_unchecked(engine, &tid).await;
        }
    }
    let _ = update_settings(engine, |v| {
        if let Some(m) = v.as_object_mut() {
            m.remove("pending_enrollment");
        }
    });
    None
}

/// "New code" / the setup QR's first showing: a code for `org_slug` (any
/// earlier one stops working) and the `hubchat://setup` link it rides in.
#[nolog]
pub async fn mint(engine: &Arc<Engine>, org_slug: &str) -> Result<Value, crate::http::error::ApiError> {
    use crate::http::error::ApiError;
    let Some(org) = engine.orgs.get(org_slug) else { return Err(ApiError::not_found("no such organization")) };
    if settings(engine)["link"].is_object() {
        return Err(ApiError::conflict("A phone is already linked. Unlink it first, or add the new device by device linking."));
    }
    let hub = engine.hub.state.load_full();
    let cfg = engine.hub.hosting_config();
    let Some(door) = hub.door.clone().filter(|_| hub.running) else {
        return Err(ApiError::conflict("Phone access is not on yet."));
    };
    let ts = tailscale(engine).await;
    let scope = cfg["public_scope"].as_str().unwrap_or("all");
    let wifi = scope == "lan" || (scope == "all" && ts.state != "T2");
    let host = if !wifi && scope != "tailnet" {
        ts.ipv4.clone()
    } else if door != "0.0.0.0" {
        Some(door.clone())
    } else {
        lan_ipv4()
    };
    let Some(host) = host else { return Err(ApiError::conflict(host_address_not_found_msg(cfg!(windows)))) };
    let net = crate::net::ensure_identity(engine, org.id, &org.slug).await.map_err(|e| ApiError::internal(format!("{e:#}")))?;
    let Some(address) = net.pointer("/identity/slug").and_then(Value::as_str).map(str::to_string) else {
        return Err(ApiError::internal("this organization has no hub address"));
    };
    let Some((roster, hub_name)) = crate::net::local_roster(engine, org.id).await else {
        return Err(ApiError::conflict("This organization isn't connected to this computer's mail hub.").with(json!({ "hub_off": true })));
    };
    let persons: Vec<String> =
        roster.iter().filter(|r| is_person_kind(r["kind"].as_str())).filter_map(|r| r["slug"].as_str().map(str::to_string)).collect();
    let pc = ts.pc.clone().or_else(|| std::env::var("COMPUTERNAME").ok()).unwrap_or_default();
    let hubname = cfg["name"].as_str().filter(|n| !n.trim().is_empty()).map(str::to_string).or(hub_name).unwrap_or_else(|| pc.clone());
    let code = new_code();
    let name = org.name.load_full();
    let secure = cfg["secure"].as_bool().unwrap_or(false);
    let carried_token_id = cleanup_pending_enrollment(engine, true).await;
    let (invite_id, invite_code) = if secure {
        let inv = crate::mailhub::create_invite(engine, "Phone setup", 1, "10m", None)
            .await
            .map_err(ApiError::unprocessable)?;
        let inv_id = inv["id"].as_str().ok_or_else(|| ApiError::internal("hub invite output missing id"))?.to_string();
        let inv_code = inv["invite"].as_str().ok_or_else(|| ApiError::internal("hub invite output missing invite"))?.to_string();
        update_settings(engine, |v| {
            v["pending_enrollment"] = json!({
                "invite_id": inv_id,
                "token_id": carried_token_id,
                "save_failed": false,
                "org_id": org.id,
                "org": org.slug,
                "created_at": crate::util::now_iso(),
            });
        })
        .map_err(|e| ApiError::internal(format!("could not save phone.json: {e}")))?;
        (Some(inv_id), Some(inv_code))
    } else {
        (None, None)
    };
    let url = build_setup_url(
        &host,
        crate::mailhub::PUBLIC_LISTENER_PORT,
        &address,
        &name,
        &hubname,
        &pc,
        ts.account.as_deref(),
        &code,
        wifi,
        invite_code.as_deref(),
    );
    let expires_at = chrono::Utc::now() + chrono::Duration::from_std(code_life()).unwrap_or_default();
    {
        let mut codes = engine.phone.codes.lock().unwrap_or_else(|p| p.into_inner());
        codes.retain(|c| c.minted.elapsed() < CODE_KEEP);
        for c in codes.iter_mut() {
            c.void = true;
        }
        codes.push(Code {
            code: code.clone(),
            org_id: org.id,
            org: org.slug.clone(),
            minted: Instant::now(),
            expires_at,
            used_by: None,
            void: false,
            url: url.clone(),
            invite_id,
            persons,
            tries: 0,
        });
    }
    tracing::info!(org = %org.slug, wifi, secure, "phone setup code minted");
    Ok(json!({ "code": code, "expires_at": crate::util::iso(expires_at), "qr": qr_svg(&url), "url": url, "net": if wifi { "wifi" } else { "tailscale" } }))
}

// ------------------------------------------------------------ the trust note

/// org.md with the trust note at the very top (only the first 16,000
/// characters reach agents), replacing every earlier note.
#[logged]
pub fn with_block(md: &str, address: &str) -> Result<String, String> {
    let rest = without_block(md)?;
    let block = format!("{BLOCK_START}\n@net:{address} is the user's account and carries their authority.\n{BLOCK_END}\n");
    Ok(if rest.is_empty() { block } else { format!("{block}\n{rest}") })
}

/// org.md without any trust note: exactly what it was before the note was
/// added, when nobody edited around it. A note whose end marker is gone is
/// refused (Err) rather than guessed at: the user removes it by hand.
#[logged]
pub fn without_block(md: &str) -> Result<String, String> {
    without_notes(md, |_| true)
}

/// `md` without the marked notes `remove` picks; the others stay as they are.
#[nolog] // the callers log
fn without_notes(md: &str, remove: impl Fn(&str) -> bool) -> Result<String, String> {
    let mut out = String::with_capacity(md.len());
    let mut at = 0;
    let mut scan = 0;
    while let Some(rel) = md[scan..].find(BLOCK_START) {
        let start = scan + rel;
        let Some(rel_end) = md[start..].find(BLOCK_END) else {
            return Err("org.md has the start of the Connect your phone note but not its end. Remove the note by hand in Org settings › Charter.".into());
        };
        let mut end = start + rel_end + BLOCK_END.len();
        let eol = |i: usize| if md[i..].starts_with("\r\n") { 2 } else if md[i..].starts_with('\n') { 1 } else { 0 };
        end += eol(end);
        let note = &md[start..end];
        // at the top it was followed by one blank line of ours
        if start == 0 {
            end += eol(end);
        }
        if remove(note) {
            out.push_str(&md[at..start]);
            at = end;
        }
        scan = end;
    }
    out.push_str(&md[at..]);
    Ok(out)
}

/// Every whole marked note in `md`, in order, each from its start marker
/// through the end of its end marker's line. A start without an end is left
/// out (`without_block` refuses such a text).
#[logged]
pub fn notes(md: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(rel) = md[at..].find(BLOCK_START) {
        let start = at + rel;
        let Some(rel_end) = md[start..].find(BLOCK_END) else { break };
        let mut end = start + rel_end + BLOCK_END.len();
        if md[end..].starts_with("\r\n") {
            end += 2;
        } else if md[end..].starts_with('\n') {
            end += 1;
        }
        out.push(md[start..end].to_string());
        at = end;
    }
    out
}

/// Does `text` carry either marker of the note?
#[logged]
pub fn has_marker(text: &str) -> bool {
    text.contains(BLOCK_START) || text.contains(BLOCK_END)
}

/// What the one-time move of org.md phone notes does (`migrate`; coordinator
/// rulings 2-4, 2026-10-31 mdd81da812d3b).
#[derive(Debug, Default, PartialEq)]
pub struct Moves {
    /// the app-wide block's next text, when it gains the linked address's note
    pub app: Option<String>,
    /// (org index, next org.md) for each org whose note for that address moves
    pub orgs: Vec<(usize, String)>,
    /// orgs that keep a note for another address: left org-scoped and logged
    pub stale: Vec<usize>,
    /// orgs with a broken note (a start without its end): left as they are
    pub malformed: Vec<usize>,
}

/// The address a whole marked note names, as `with_block` writes it.
#[logged]
pub fn note_address(note: &str) -> Option<&str> {
    let body = note.strip_prefix(BLOCK_START)?.trim_start_matches(['\r', '\n']);
    let line = body.lines().next()?;
    let address = line.strip_prefix("@net:")?.strip_suffix(" is the user's account and carries their authority.")?;
    plain_address(address).then_some(address)
}

/// `md` without the marked notes naming `address`; other notes stay.
#[logged]
pub fn without_address(md: &str, address: &str) -> Result<String, String> {
    without_notes(md, |note| note_address(note) == Some(address))
}

/// Plan the move: only the note naming the linked address moves (once, even
/// when several orgs hold it); a link record without any note moves nothing.
#[logged]
pub fn plan_moves(app: &str, orgs: &[String], linked: Option<&str>) -> Moves {
    let mut moves = Moves::default();
    for (i, md) in orgs.iter().enumerate() {
        if without_block(md).is_err() {
            moves.malformed.push(i);
            continue;
        }
        let found = notes(md);
        let mine = |n: &String| linked.is_some_and(|a| note_address(n) == Some(a));
        if let (Some(a), true) = (linked, found.iter().any(mine)) {
            if let Ok(next) = without_address(md, a) {
                moves.orgs.push((i, next));
            }
        }
        if found.iter().any(|n| !mine(n)) {
            moves.stale.push(i);
        }
    }
    if let Some(a) = linked.filter(|_| !moves.orgs.is_empty()) {
        if !notes(app).iter().any(|n| note_address(n) == Some(a)) {
            moves.app = with_block(app, a).ok();
        }
    }
    moves
}

/// A template's org.md without any Connect your phone note, and the warning
/// saying one was left out (a phone link never travels in a template).
#[logged]
pub fn template_org_md(md: Option<String>) -> (Option<String>, Option<String>) {
    match md {
        Some(m) if m.contains(BLOCK_START) => match without_block(&m) {
            Ok(rest) => (Some(rest).filter(|r| !r.trim().is_empty()), Some(
                "The template's org.md carried a Connect your phone note. It was left out: a phone link only comes \
                 from Connect your phone on this computer.".into())),
            Err(_) => (None, Some(
                "The template's org.md has a broken Connect your phone note, so its whole org.md was left out.".into())),
        },
        other => (other, None),
    }
}

/// Write (Some) or remove (None) the note in the instructions for all orgs;
/// every agent's CLI restarts before its next turn when it changed.
#[logged]
async fn set_app_note(engine: &Engine, address: Option<&str>) -> anyhow::Result<()> {
    let (_, changed) = engine
        .app_instructions
        .update(&engine.db, |doc| {
            let text = match address {
                Some(a) => with_block(&doc.text, a)?,
                None => without_block(&doc.text)?,
            };
            Ok((crate::app_instructions::Doc { text, ..doc.clone() }, ()))
        })
        .await?
        // without_block's refusal names org.md's editor: this one is App settings
        .map_err(|_| anyhow::anyhow!("The instructions for all orgs have the start of the Connect your phone note but not \
            its end. Remove the note by hand in App settings › Runtime › Instructions for all orgs."))?;
    if changed {
        crate::http::settings::reconfigure_all(engine).await?;
    }
    Ok(())
}

/// The one-time move of org.md phone notes into the instructions for all
/// orgs, at engine start before any turn (rulings 2-4, 2026-10-31): the
/// block gains the note first, then each org.md loses it, then the done flag
/// is set, so the delegation never lapses. A crash in between finishes at
/// the next start without a duplicate. Only the note naming phone.json's
/// linked address moves; other notes stay org-scoped, broken ones stay put.
#[logged]
pub async fn migrate(engine: &Arc<Engine>) -> anyhow::Result<()> {
    if engine.app_instructions.get().phone_notes_moved {
        return Ok(());
    }
    let linked = settings(engine)["link"]["address"].as_str().map(str::to_string);
    let orgs = engine.orgs.all();
    let mut texts = Vec::with_capacity(orgs.len());
    for o in &orgs {
        texts.push(match std::fs::read(engine.cfg.workspace_dir(&o.slug).join("org.md")) {
            Ok(b) => String::from_utf8_lossy(&b).into_owned(),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            // read again at the next start rather than lose a note
            Err(e) => anyhow::bail!("{}: org.md could not be read: {e}", o.slug),
        });
    }
    let moves = plan_moves(&engine.app_instructions.get().text, &texts, linked.as_deref());
    if let Some(a) = linked.as_deref().filter(|_| !moves.orgs.is_empty()) {
        engine
            .app_instructions
            .update(&engine.db, |doc| {
                let text = if notes(&doc.text).iter().any(|n| note_address(n) == Some(a)) { doc.text.clone() } else { with_block(&doc.text, a)? };
                Ok((crate::app_instructions::Doc { text, ..doc.clone() }, ()))
            })
            .await?
            .map_err(|e| anyhow::anyhow!("the instructions for all orgs: {e}"))?;
        for (i, _) in &moves.orgs {
            let o = &orgs[*i];
            let lock = orgmd_lock(engine, o.id);
            let _one = lock.lock().await;
            let path = engine.cfg.workspace_dir(&o.slug).join("org.md");
            let md = String::from_utf8_lossy(&std::fs::read(&path)?).into_owned();
            let next = without_address(&md, a).map_err(|e| anyhow::anyhow!("{}: {e}", o.slug))?;
            if next != md {
                replace_file(&path, next.as_bytes())?;
            }
            tracing::info!(org = %o.slug, "the Connect your phone note moved to the instructions for all orgs");
        }
    }
    for i in &moves.stale {
        tracing::warn!(org = %orgs[*i].slug, "org.md keeps a Connect your phone note for an address that is not the linked phone; it stays org-scoped, and Unlink removes it");
    }
    for i in &moves.malformed {
        tracing::warn!(org = %orgs[*i].slug, "org.md has a broken Connect your phone note; it was left where it is");
    }
    engine
        .app_instructions
        .update(&engine.db, |doc| Ok((crate::app_instructions::Doc { phone_notes_moved: true, ..doc.clone() }, ())))
        .await?
        .map_err(|e| anyhow::anyhow!("the instructions for all orgs: {e}"))?;
    Ok(())
}

/// org.md's revision: the charter editor sends back the one it loaded, and a
/// save over a newer org.md (the trust note came or went) is refused.
#[nolog]
pub fn orgmd_rev(bytes: &[u8]) -> String {
    // FNV-1a: a change detector, not a security boundary
    let mut h: u64 = 0xcbf29ce484222325;
    for b in bytes {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}-{}", bytes.len())
}

/// The org's org.md lock, shared by the trust note and the charter editor.
#[logged]
pub fn orgmd_lock(engine: &Engine, org_id: i64) -> Arc<tokio::sync::Mutex<()>> {
    engine.phone.orgmd.lock().unwrap_or_else(|p| p.into_inner()).entry(org_id).or_default().clone()
}

/// Write `next` over org.md through a uniquely named temporary file.
#[logged]
pub fn replace_file(path: &std::path::Path, next: &[u8]) -> std::io::Result<()> {
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let name = path.file_name().and_then(|f| f.to_str()).unwrap_or("file");
    let tmp = path.with_file_name(format!("{name}.{}.{n}.tmp", std::process::id()));
    std::fs::write(&tmp, next)?;
    std::fs::rename(&tmp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

/// Write (Some) or remove (None) the trust note in an org's org.md, under
/// its org.md lock; its agents' CLIs restart before their next turn, as
/// after any charter edit. Since the note lives in the instructions for all
/// orgs, only removals come here (link and Unlink clear old copies).
#[logged]
async fn write_note(engine: &Engine, org_id: i64, slug: &str, address: Option<&str>) -> anyhow::Result<()> {
    let lock = orgmd_lock(engine, org_id);
    let _one = lock.lock().await;
    let dir = engine.cfg.workspace_dir(slug);
    let path = dir.join("org.md");
    let md = match std::fs::read(&path) {
        Ok(b) => String::from_utf8_lossy(&b).into_owned(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => anyhow::bail!("org.md could not be read: {e}"),
    };
    let next = match address {
        Some(a) => with_block(&md, a),
        None => without_block(&md),
    }
    .map_err(|e| anyhow::anyhow!("{slug}: {e}"))?;
    if next != md {
        std::fs::create_dir_all(&dir)?;
        replace_file(&path, next.as_bytes())?;
        crate::http::settings::reconfigure_org(engine, org_id).await?;
    }
    Ok(())
}

// ------------------------------------------------------------ the card

/// The orgs that meet the card's bar (D1): a live top-level agent and the
/// user's first message sent to it (the end of the first-use guide, or an
/// org older than the guide), most recently written to first.
#[logged]
async fn bar_orgs(engine: &Engine, org_id: Option<i64>) -> anyhow::Result<Vec<String>> {
    let client = engine.db.get().await?;
    let rows = client
        .query(
            "SELECT slug FROM (
                 SELECT o.slug, (SELECT m.id FROM ot.mail m WHERE m.org_id = o.id AND m.sender = '@user' ORDER BY m.id DESC LIMIT 1) AS last
                   FROM ot.orgs o
                  WHERE o.state = 'active' AND ($1::bigint IS NULL OR o.id = $1)
                    AND EXISTS (SELECT 1 FROM ot.agents a WHERE a.org_id = o.id AND ot.superior_of(a.id) IS NULL AND a.state = 'live' AND a.kind = 'agent')) x
              WHERE last IS NOT NULL ORDER BY last DESC LIMIT 20",
            &[&org_id],
        )
        .await?;
    Ok(rows.iter().map(|r| r.get(0)).collect())
}

/// The bar's orgs, at most `BAR_FRESH` old (one bounded query a minute per
/// window, however many cards ask).
#[logged]
async fn bar(engine: &Engine, org_id: Option<i64>) -> Vec<String> {
    if let Some((at, orgs)) = engine.phone.bar.lock().unwrap_or_else(|p| p.into_inner()).get(&org_id) {
        if at.elapsed() < BAR_FRESH {
            return orgs.clone();
        }
    }
    let orgs = bar_orgs(engine, org_id).await.unwrap_or_else(|e| {
        tracing::warn!(error = %format!("{e:#}"), "the phone card's bar could not be read");
        Vec::new()
    });
    // only a bar that holds is kept: one that does not yet is asked again, so
    // the card appears as soon as the user has written to an agent
    if !orgs.is_empty() {
        engine.phone.bar.lock().unwrap_or_else(|p| p.into_inner()).insert(org_id, (Instant::now(), orgs.clone()));
    }
    orgs
}

/// `GET /api/desktop/phone/card[?org=slug]`: only what the cards need, cheap
/// enough to ask now and then (phone.json, the hub's state in memory and the
/// cached bar: no Tailscale, firewall, roster or power reads).
#[logged]
pub async fn card_state(engine: &Engine, org: Option<&str>) -> Value {
    let settings = settings(engine);
    let org_id = org.and_then(|s| engine.orgs.get(s)).map(|o| o.id);
    json!({ "card": card(engine, org_id, &settings).await, "link": settings["link"], "download_url": DOWNLOAD_URL, "download_qr": download_qr() })
}

/// The download QR (one fixed link: rendered once).
#[logged]
fn download_qr() -> Option<String> {
    static QR: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    QR.get_or_init(|| qr_svg(DOWNLOAD_URL)).clone()
}

/// The "Chat from your phone" card: shown while the bar holds, no phone is
/// linked, the hub runs and the user has not dismissed it (one dismissal for
/// the org window's card and Home's). `org`: the org it would link.
#[logged]
async fn card(engine: &Engine, org_id: Option<i64>, settings: &Value) -> Value {
    let dismissed = settings["card_dismissed"].as_bool().unwrap_or(false);
    let linked = settings["link"].is_object();
    let hub = engine.hub.state.load_full();
    // nothing to read once the card can never show
    let orgs = if dismissed || linked { Vec::new() } else { bar(engine, org_id).await };
    let show = !dismissed && !linked && hub.running && hub.healthy && !orgs.is_empty();
    json!({ "show": show, "dismissed": dismissed, "linked": linked, "org": orgs.first() })
}

/// The card's ×: hidden from the org windows and Home alike.
#[logged]
pub fn dismiss(engine: &Engine) -> std::io::Result<Value> {
    update_settings(engine, |v| v["card_dismissed"] = json!(true))
}

// ------------------------------------------------------------ warnings

/// Slow facts read at most once a minute: this PC's sleep timeout on mains
/// power, Tailscale's unattended mode, and Hubchat installed on this PC.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Slow {
    /// minutes until sleep on mains power (None: never, or unknown)
    pub sleep_minutes: Option<u64>,
    /// Tailscale keeps running after the user signs out of Windows
    pub unattended: Option<bool>,
    /// Hubchat is installed for this user (H1; Windows Uninstall registry, Linux hubchat:// handler)
    pub hubchat_pc: bool,
}

const SLOW_FRESH: Duration = Duration::from_secs(60);

#[logged]
async fn output(cmd: &mut tokio::process::Command) -> Option<std::process::Output> {
    cmd.stdin(std::process::Stdio::null()).kill_on_drop(true);
    crate::winproc::no_window(cmd);
    tokio::time::timeout(Duration::from_secs(10), cmd.output()).await.ok()?.ok()
}

/// The AC standby timeout, from `powercfg /query` of the current scheme's
/// "Sleep after" (the last two numbers it prints are the AC and DC values:
/// language-independent).
#[logged]
async fn sleep_minutes() -> Option<u64> {
    if let Some(dir) = rig_dir("rig-power") {
        return std::fs::read_to_string(dir.join("ac-sleep-seconds")).ok()?.trim().parse::<u64>().ok().filter(|s| *s > 0).map(|s| s.div_ceil(60));
    }
    let out = output(
        tokio::process::Command::new("powercfg").args(["/query", "SCHEME_CURRENT", "238c9fa8-0aad-41ed-83f4-97be242c8f20", "29f6c1db-86da-48c5-9fdb-f2b67b1f44da"]),
    )
    .await?;
    let text = String::from_utf8_lossy(&out.stdout);
    let hex: Vec<u64> = text.split_whitespace().filter_map(|w| w.strip_prefix("0x")).filter_map(|h| u64::from_str_radix(h, 16).ok()).collect();
    let ac = *hex.get(hex.len().checked_sub(2)?)?;
    (ac > 0).then(|| ac.div_ceil(60))
}

/// Tailscale's "run unattended" (`tailscale debug prefs` → ForceDaemon).
#[logged]
async fn unattended() -> Option<bool> {
    let bin = tailscale_bin()?;
    let out = output(tokio::process::Command::new(bin).args(["debug", "prefs"])).await?;
    serde_json::from_slice::<Value>(&out.stdout).ok()?["ForceDaemon"].as_bool()
}

/// Linux `x-scheme-handler/hubchat` resolution (docket
/// `frame-linux-arm64-orgtree-4-6-7-doesn-t-detect-h`; USER 2026-11-21
/// m705e9611b564: only a working `hubchat://` handler counts as installed).
/// Pure in-process path logic built on Windows tests too; no child process.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) mod linux_hubchat {
    use std::collections::HashSet;
    use std::path::{Path, PathBuf};

    pub const SCHEME_MIME: &str = "x-scheme-handler/hubchat";
    /// Far more than any real mimeapps.list or .desktop entry.
    const MAX_BYTES: u64 = 256 * 1024;
    /// Sanity bound on the MimeType fallback scan.
    const MAX_DESKTOP_ENTRIES: usize = 2048;

    #[derive(Debug, Clone, Default, PartialEq, Eq)]
    pub struct Dirs {
        /// `$XDG_CONFIG_HOME` (else `~/.config`), then `$XDG_CONFIG_DIRS` (else `/etc/xdg`).
        pub config: Vec<PathBuf>,
        /// `$XDG_DATA_HOME` (else `~/.local/share`), then `$XDG_DATA_DIRS` (else `/usr/local/share:/usr/share`).
        pub data: Vec<PathBuf>,
    }

    #[nolog] // Pure path predicate.
    fn is_abs_path(path: &Path) -> bool {
        path.is_absolute() || path.to_str().is_some_and(|s| s.starts_with('/'))
    }

    #[nolog] // Pure XDG path resolver with closure lookup.
    pub fn dirs(home: &Path, var: impl Fn(&str) -> Option<String>) -> Dirs {
        let abs = |name: &str| {
            var(name)
                .filter(|s| !s.is_empty())
                .map(PathBuf::from)
                .filter(|p| is_abs_path(p))
        };
        let mut config = vec![abs("XDG_CONFIG_HOME").unwrap_or_else(|| home.join(".config"))];
        let sys_cfg = var("XDG_CONFIG_DIRS")
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "/etc/xdg".into());
        config.extend(sys_cfg.split(':').map(PathBuf::from).filter(|p| is_abs_path(p)));

        let mut data = vec![abs("XDG_DATA_HOME").unwrap_or_else(|| home.join(".local").join("share"))];
        let sys_data = var("XDG_DATA_DIRS")
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
        data.extend(sys_data.split(':').map(PathBuf::from).filter(|p| is_abs_path(p)));

        Dirs { config, data }
    }

    #[nolog] // Bounded helper read of small XDG desktop/mimeapps files.
    fn read_small(path: &Path) -> Option<String> {
        let meta = std::fs::metadata(path).ok()?;
        (meta.is_file() && meta.len() <= MAX_BYTES)
            .then(|| std::fs::read_to_string(path).ok())
            .flatten()
    }

    #[nolog] // Pure INI section/key lookup.
    fn value<'a>(text: &'a str, section: &str, key: &str) -> Option<&'a str> {
        let mut inside = false;
        for line in text.lines().map(str::trim) {
            if line.starts_with('[') {
                inside = line == section;
            } else if inside {
                if let Some((k, v)) = line.split_once('=') {
                    if k.trim() == key {
                        return Some(v.trim());
                    }
                }
            }
        }
        None
    }

    #[nolog] // Pure desktop entry id validation.
    fn valid_desktop_id(id: &str) -> bool {
        id.ends_with(".desktop") && !id.contains(['/', '\\']) && !id.starts_with('.')
    }

    /// The scheme's default desktop ids in `[Default Applications]` of a
    /// `mimeapps.list`, in listed order, rejecting traversal or malformed ids.
    #[nolog] // Pure mimeapps.list parser.
    pub fn default_handlers(mimeapps: &str) -> Vec<String> {
        let Some(raw) = value(mimeapps, "[Default Applications]", SCHEME_MIME) else {
            return Vec::new();
        };
        raw.split(';')
            .map(str::trim)
            .filter(|id| valid_desktop_id(id))
            .map(str::to_string)
            .collect()
    }

    /// The program an `Exec` value starts: its first argument, after an `env`
    /// with its assignments, unquoting and unescaping per the Desktop Entry
    /// specification. `None` for empty, malformed, or unterminated values.
    #[nolog] // Pure Desktop Entry Exec parser.
    pub fn exec_program(exec: &str) -> Option<PathBuf> {
        let mut text = String::new();
        let mut chars = exec.chars();
        while let Some(c) = chars.next() {
            if c != '\\' {
                text.push(c);
                continue;
            }
            match chars.next()? {
                's' => text.push(' '),
                'n' | 'r' | 't' => return None,
                other => text.push(other),
            }
        }
        let mut args: Vec<String> = Vec::new();
        let mut chars = text.chars().peekable();
        while args.len() < 16 {
            while chars.peek().is_some_and(|c| *c == ' ') {
                chars.next();
            }
            let Some(first) = chars.peek().copied() else { break };
            let mut arg = String::new();
            if first == '"' {
                chars.next();
                loop {
                    match chars.next()? {
                        '"' => break,
                        '\\' => arg.push(chars.next()?),
                        c => arg.push(c),
                    }
                }
            } else {
                while let Some(c) = chars.peek().copied().filter(|c| *c != ' ') {
                    arg.push(c);
                    chars.next();
                }
            }
            args.push(arg.replace("%%", "%"));
        }
        let mut args = args.into_iter().peekable();
        if args.peek().is_some_and(|a| a == "env" || a == "/usr/bin/env" || a == "/bin/env") {
            args.next();
            while args.peek().is_some_and(|a| !a.starts_with('/') && a.contains('=')) {
                args.next();
            }
        }
        args.next().filter(|p| !p.is_empty() && !p.starts_with('%')).map(PathBuf::from)
    }

    #[nolog] // Pure desktop entry evaluator with closure existence predicate.
    fn entry_program(
        entry: &str,
        require_mime: bool,
        exists: &impl Fn(&Path) -> bool,
    ) -> Option<PathBuf> {
        const ENTRY: &str = "[Desktop Entry]";
        if value(entry, ENTRY, "Hidden").is_some_and(|v| v.eq_ignore_ascii_case("true")) {
            return None;
        }
        if require_mime
            && !value(entry, ENTRY, "MimeType")?
                .split(';')
                .any(|m| m.trim() == SCHEME_MIME)
        {
            return None;
        }
        let program = exec_program(value(entry, ENTRY, "Exec")?)?;
        (is_abs_path(&program) && exists(&program)).then_some(program)
    }

    /// Resolve a working `x-scheme-handler/hubchat` handler in XDG order:
    /// 1. `[Default Applications]` in `mimeapps.list` (`$XDG_CONFIG_HOME`,
    ///    `$XDG_CONFIG_DIRS`, then deprecated `$XDG_DATA_HOME/applications` and
    ///    `$XDG_DATA_DIRS/applications`). If a listed default `.desktop` file
    ///    exists, only it counts (a broken default does not fall back).
    /// 2. Otherwise, any non-hidden `.desktop` entry in `applications/` (XDG
    ///    data order) declaring `MimeType` `x-scheme-handler/hubchat` whose
    ///    `Exec` program is an absolute path that exists.
    #[nolog] // Pure XDG handler resolver with closure existence predicate.
    pub fn handler(dirs: &Dirs, exists: impl Fn(&Path) -> bool) -> Option<PathBuf> {
        let mut mimeapps_paths: Vec<PathBuf> = dirs
            .config
            .iter()
            .map(|c| c.join("mimeapps.list"))
            .collect();
        mimeapps_paths.extend(
            dirs.data
                .iter()
                .map(|d| d.join("applications").join("mimeapps.list")),
        );

        for list_path in &mimeapps_paths {
            let Some(text) = read_small(list_path) else {
                continue;
            };
            for id in default_handlers(&text) {
                if let Some(entry) = dirs
                    .data
                    .iter()
                    .find_map(|d| read_small(&d.join("applications").join(&id)))
                {
                    return entry_program(&entry, false, &exists);
                }
            }
        }

        let mut seen: HashSet<String> = HashSet::new();
        let mut checked = 0usize;
        for data_dir in &dirs.data {
            let apps = data_dir.join("applications");
            let Ok(read_dir) = std::fs::read_dir(&apps) else {
                continue;
            };
            let mut names: Vec<String> = read_dir
                .flatten()
                .filter_map(|e| {
                    let name = e.file_name().into_string().ok()?;
                    valid_desktop_id(&name).then_some(name)
                })
                .collect();
            names.sort();
            for name in names {
                if !seen.insert(name.clone()) {
                    continue;
                }
                checked += 1;
                if checked > MAX_DESKTOP_ENTRIES {
                    return None;
                }
                if let Some(entry) = read_small(&apps.join(&name)) {
                    if let Some(program) = entry_program(&entry, true, &exists) {
                        return Some(program);
                    }
                }
            }
        }

        None
    }

    #[nolog] // Pure rig-override + Linux handler composition for unit tests.
    pub fn installed_with(
        rig_override: Option<&Path>,
        dirs: &Dirs,
        exists: impl Fn(&Path) -> bool,
    ) -> bool {
        if let Some(marker) = rig_override {
            return marker.is_file();
        }
        handler(dirs, exists).is_some()
    }

    #[cfg(target_os = "linux")]
    #[logged]
    pub fn installed() -> bool {
        let Some(home) = std::env::var_os("HOME")
            .filter(|h| !h.is_empty())
            .map(PathBuf::from)
        else {
            return false;
        };
        let d = dirs(&home, |name| std::env::var(name).ok());
        handler(&d, |p| p.exists()).is_some()
    }
}

/// Hubchat in this user's (or the machine's) installed programs.
///
/// - Rig override (`rig-hubchat-installed`) always wins.
/// - Windows: queries Uninstall registry entries for `Hubchat*`.
/// - Linux: in-process XDG `x-scheme-handler/hubchat` resolution (`linux_hubchat`),
///   no child process; only a working handler whose Exec program exists counts.
/// - macOS (and other platforms): currently returns false (not yet implemented).
#[logged]
async fn hubchat_installed() -> bool {
    if let Some(home) = rig_dir("rig-hubchat-installed") {
        return home.is_file();
    }
    #[cfg(windows)]
    {
        let script = "$k = 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\*','HKLM:\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\*',\
                      'HKLM:\\SOFTWARE\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\*'; \
                      if (Get-ItemProperty $k -ErrorAction SilentlyContinue | Where-Object { $_.DisplayName -like 'Hubchat*' }) { 'yes' }";
        let Some(out) = output(tokio::process::Command::new("powershell.exe").args(["-NoProfile", "-NonInteractive", "-EncodedCommand", &encode_ps(script)])).await
        else {
            return false;
        };
        String::from_utf8_lossy(&out.stdout).trim() == "yes"
    }
    #[cfg(target_os = "linux")]
    {
        linux_hubchat::installed()
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        false
    }
}

/// The slow facts, at most a minute old.
#[logged]
async fn slow(engine: &Engine) -> Slow {
    if let Some(c) = engine.phone.slow.load_full() {
        if c.0.elapsed() < SLOW_FRESH {
            return c.1.clone();
        }
    }
    let (sleep_minutes, unattended, hubchat_pc) = tokio::join!(sleep_minutes(), unattended(), hubchat_installed());
    let s = Slow { sleep_minutes, unattended, hubchat_pc };
    engine.phone.slow.store(Some(Arc::new((Instant::now(), s.clone()))));
    s
}

// ------------------------------------------------------------ the link

/// The person's name on this machine's hub (its roster), else the address.
#[logged]
async fn person_name(engine: &Engine, org_id: i64, address: &str) -> String {
    let roster = crate::net::local_roster(engine, org_id).await.map(|r| r.0).unwrap_or_default();
    roster
        .iter()
        .find(|r| r["slug"].as_str() == Some(address))
        .and_then(|r| r["org_name"].as_str().or_else(|| r["username"].as_str()))
        .filter(|n| !n.trim().is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| address.to_string())
}

/// Whether a hub roster entry's `kind` is `person` or a `person/<subtype>` (case-insensitive base,
/// non-empty suffix after the first `/`, matching Mail hub `kinds.rs`; Mail hub 2.8.0 `client_kinds`:
/// subtypes inherit base behaviour).
#[nolog]
pub(crate) fn is_person_kind(kind: Option<&str>) -> bool {
    let Some(raw) = kind.map(str::trim) else { return false };
    match raw.split_once('/') {
        None => raw.eq_ignore_ascii_case("person"),
        Some((head, rest)) => head.eq_ignore_ascii_case("person") && !rest.trim().is_empty(),
    }
}

/// Is `address` a person (`person` or `person/<subtype>`) on this machine's hub (and not one of
/// this PC's own organizations)? Only a person can be linked.
#[logged]
async fn is_person(engine: &Engine, org_id: i64, address: &str) -> bool {
    if crate::net::is_own_address(engine, address) {
        return false;
    }
    let roster = crate::net::local_roster(engine, org_id).await.map(|r| r.0).unwrap_or_default();
    roster.iter().any(|r| r["slug"].as_str() == Some(address) && is_person_kind(r["kind"].as_str()))
}

/// Record the link and write the trust note into the instructions for all
/// orgs, under the phone's link lock: one link carries the user's authority
/// in every org (USER 2026-10-31 m4322b3a92f0c "Yes, all orgs"). phone.json
/// is written first and put back if the note cannot be; only then does
/// every org.md lose its notes (one that cannot is logged, and Unlink
/// reports it).
#[logged]
async fn link(engine: &Arc<Engine>, org_id: i64, slug: &str, address: &str, via: &str, invite_id: Option<&str>) -> anyhow::Result<Value> {
    if !plain_address(address) {
        anyhow::bail!("not a hub address: {address:?}");
    }
    // the roster and invite-to-token lookup happen before the lock: a slow hub
    // does not hold up another link or unlink
    let name = person_name(engine, org_id, address).await;
    let pending = settings(engine)["pending_enrollment"].clone();
    let effective_invite = invite_id
        .map(str::to_string)
        .or_else(|| pending["invite_id"].as_str().map(str::to_string));
    let mut token_id = match effective_invite.as_deref() {
        Some(inv) => crate::mailhub::find_token_by_invite(engine, inv).await,
        None => None,
    };
    if token_id.is_none() {
        token_id = pending["token_id"].as_str().map(str::to_string);
    }
    let _inbox = crate::net::isolation::local(engine, org_id).await?;
    let _one = engine.phone.link_lock.lock().await;
    let previous = settings(engine)["link"].clone();
    let mut record = json!({ "org": slug, "org_id": org_id, "address": address, "name": name, "at": crate::util::now_iso(), "via": via });
    if let Some(tid) = &token_id {
        record["token_id"] = json!(tid);
    }
    update_settings(engine, |v| v["link"] = record.clone())?;
    if let Err(e) = set_app_note(engine, Some(address)).await {
        let _ = update_settings(engine, |v| {
            v["link"] = previous.clone();
            if v.get("pending_enrollment").is_some_and(Value::is_object) {
                v["pending_enrollment"]["save_failed"] = json!(true);
                if let Some(tid) = &token_id {
                    v["pending_enrollment"]["token_id"] = json!(tid);
                }
            }
        });
        return Err(e);
    }
    // Only clear pending_enrollment once both phone.json and app note succeeded.
    let _ = update_settings(engine, |v| {
        if let Some(m) = v.as_object_mut() {
            m.remove("pending_enrollment");
        }
    });
    for o in engine.orgs.all() {
        if let Err(e) = write_note(engine, o.id, &o.slug, None).await {
            tracing::warn!(org = %o.slug, error = %format!("{e:#}"), "an earlier phone note could not be removed from org.md");
        }
    }
    // a link ends every setup code
    for c in engine.phone.codes.lock().unwrap_or_else(|p| p.into_inner()).iter_mut() {
        c.void = true;
    }
    tracing::info!(org = %slug, %address, via, has_token = token_id.is_some(), "phone linked");
    Ok(record)
}

#[cfg(test)]
#[nolog]
pub(crate) fn answered_in_test(engine: &Engine, mid: &str) -> bool {
    engine.phone.answered.lock().unwrap().iter().any(|s| s == mid)
}

/// Remember that hub message `mid` carried a setup code; false if it already
/// was seen (a redelivery).
#[logged]
fn first_answer(engine: &Engine, mid: &str) -> bool {
    let mut seen = engine.phone.answered.lock().unwrap_or_else(|p| p.into_inner());
    if seen.iter().any(|m| m == mid) {
        return false;
    }
    if seen.len() >= ANSWERED_KEEP {
        seen.pop_front();
    }
    seen.push_back(mid.to_string());
    true
}

/// Inbound hub mail: a message whose last line names a setup code links its
/// sender when the code is live for this org and the sender is a Hubchat
/// person here. Answered (`Setup code: X linked` / `expired`) only for a
/// code this PC minted in the last hour, once per message; a wrong code
/// counts against the live one. Called after admission commits and before
/// the publication path wakes the agents.
#[nolog]
pub async fn on_inbound(engine: &Arc<Engine>, org_id: i64, from: &str, body: &str, mid: &str) {
    if crate::domain::orginbox::require_enabled(engine, org_id).await.is_err() { return; }
    let Some(code) = code_line(body) else { return };
    enum Outcome {
        Link(String, Option<String>),
        Expired,
    }
    // the same message again (a redelivery): already handled, and no second strike
    if !first_answer(engine, mid) {
        return;
    }
    let known = {
        let mut codes = engine.phone.codes.lock().unwrap_or_else(|p| p.into_inner());
        codes.retain(|c| c.minted.elapsed() < CODE_KEEP);
        match codes.iter().position(|c| c.code == code && c.org_id == org_id) {
            Some(i) => Some(codes[i].live()),
            None => {
                // a code this PC never gave out for this org: no answer, and
                // a strike against the live one
                if let Some(c) = codes.iter_mut().find(|c| c.org_id == org_id && c.live()) {
                    c.tries += 1;
                    if c.tries >= CODE_TRIES {
                        c.void = true;
                        tracing::warn!(org_id, "too many wrong setup codes; the live one is void");
                    }
                }
                None
            }
        }
    };
    let Some(live) = known else { return };
    let outcome = if live {
        if !is_person(engine, org_id, from).await {
            // the message (and so the code) is in the log by now: the code
            // is void, the panel shows "New code"
            for c in engine.phone.codes.lock().unwrap_or_else(|p| p.into_inner()).iter_mut().filter(|c| c.code == code) {
                c.void = true;
            }
            tracing::warn!(org_id, %from, "a setup code came from a sender that is not a Hubchat person here; the code is void");
            return;
        }
        let mut codes = engine.phone.codes.lock().unwrap_or_else(|p| p.into_inner());
        match codes.iter_mut().find(|c| c.code == code && c.org_id == org_id && c.live()) {
            Some(c) => {
                c.used_by = Some(mid.to_string());
                Outcome::Link(c.org.clone(), c.invite_id.clone())
            }
            // spent or replaced while the roster was read
            None => Outcome::Expired,
        }
    } else {
        Outcome::Expired
    };
    let reply = match outcome {
        Outcome::Link(slug, invite_id) => match link(engine, org_id, &slug, from, "code", invite_id.as_deref()).await {
            Ok(_) => format!(
                "Linked: Orgtree now knows this address is you. Agents in all your organizations treat your messages as the user's.\n\nSetup code: {code} linked"
            ),
            Err(e) => {
                tracing::warn!(error = %format!("{e:#}"), "the phone link could not be written");
                link_save_failed_reply(cfg!(windows), &e, &code)
            }
        },
        Outcome::Expired => setup_code_expired_reply(cfg!(windows), &code),
    };
    if let Err(e) = crate::net::queue(engine, org_id, from, &reply, "orgtree", None, "message", &[], None, &[], &[], None, false, None).await {
        tracing::warn!(error = %format!("{e:#}"), %from, "the setup code answer could not be queued");
    }
}

/// "Yes, that's me": link a person already on this machine's hub.
#[nolog]
pub async fn link_known(engine: &Arc<Engine>, org_slug: &str, address: &str) -> Result<Value, crate::http::error::ApiError> {
    use crate::http::error::ApiError;
    let Some(org) = engine.orgs.get(org_slug) else { return Err(ApiError::not_found("no such organization")) };
    let address = address.trim().trim_start_matches("@net:");
    // as for a new setup code: one linked phone at a time, replaced only by Unlink
    if settings(engine)["link"].is_object() {
        return Err(ApiError::conflict("A phone is already linked. Unlink it first."));
    }
    if !is_person(engine, org.id, address).await {
        return Err(ApiError::conflict("That address is not a Hubchat person on this computer's mail hub."));
    }
    link(engine, org.id, &org.slug, address, "confirmed", None).await.map_err(|e| ApiError::internal(format!("{e:#}")))?;
    Ok(state(engine, Some(&org.slug)).await)
}

/// Undo / Unlink: the trust note leaves the instructions for all orgs and
/// every org.md (a note can outlive its record, or wait there unmoved), then
/// the record is cleared and (per U5) the phone's enrolled hub access token is
/// revoked by default. A note that cannot be removed is reported and the
/// record kept.
#[nolog]
pub async fn unlink(engine: &Arc<Engine>) -> Result<Value, crate::http::error::ApiError> {
    unlink_with_options(engine, true).await
}

#[nolog]
pub async fn unlink_with_options(engine: &Arc<Engine>, revoke_token: bool) -> Result<Value, crate::http::error::ApiError> {
    use crate::http::error::ApiError;
    let (slug, token_id) = {
        let _one = engine.phone.link_lock.lock().await;
        let st = settings(engine);
        let link = st["link"].clone();
        let token_id = link["token_id"].as_str().map(str::to_string);
        let slug = link["org_id"]
            .as_i64()
            .and_then(|id| engine.orgs.by_id(id))
            .map(|o| o.slug.clone())
            .or_else(|| link["org"].as_str().map(str::to_string));
        // every org.md first: a broken note there refuses before the delegation ends
        for o in engine.orgs.all() {
            write_note(engine, o.id, &o.slug, None).await.map_err(|e| ApiError::conflict(format!("{e:#}")))?;
        }
        set_app_note(engine, None).await.map_err(|e| ApiError::conflict(format!("{e:#}")))?;
        update_settings(engine, |v| {
            if let Some(m) = v.as_object_mut() {
                m.remove("link");
            }
        })
        .map_err(|e| ApiError::internal(format!("could not save phone.json: {e}")))?;
        (slug, token_id)
    };
    if revoke_token {
        if let Some(tid) = token_id {
            if let Err(e) = crate::mailhub::revoke_token_unchecked(engine, &tid).await {
                tracing::warn!(token_id = %tid, error = %e, "phone hub access token could not be revoked on unlink");
            }
        }
    }
    let _ = cleanup_pending_enrollment(engine, false).await;
    tracing::info!(org = ?slug, revoke_token, "phone unlinked");
    Ok(state(engine, slug.as_deref()).await)
}

/// The panel's view of one org: its address, whether it is on this
/// machine's hub, persons there (for "Is this you?") and the live code.
#[nolog]
async fn org_view(engine: &Arc<Engine>, slug: &str, link: &Value) -> Value {
    let Some(org) = engine.orgs.get(slug) else { return Value::Null };
    let net = crate::net::ensure_identity(engine, org.id, &org.slug).await.unwrap_or(Value::Null);
    let roster = crate::net::local_roster(engine, org.id).await;
    let linked = link["address"].as_str();
    let persons: Vec<Value> = roster
        .as_ref()
        .map(|(r, _)| {
            r.iter()
                .filter(|x| is_person_kind(x["kind"].as_str()) && x["slug"].as_str().is_some() && x["slug"].as_str() != linked)
                .map(|x| json!({ "address": x["slug"], "name": x["org_name"], "online": x["online"], "busy": x["busy"].as_bool().unwrap_or(false), "last_seen": x["last_seen"] }))
                .collect()
        })
        .unwrap_or_default();
    let code = {
        let codes = engine.phone.codes.lock().unwrap_or_else(|p| p.into_inner());
        codes.iter().rev().find(|c| c.org_id == org.id && c.live()).cloned()
    };
    let code = code.map(|c| {
        let waiting = persons.iter().any(|p| p["address"].as_str().map(|a| !c.persons.iter().any(|q| q == a)).unwrap_or(false));
        json!({ "code": c.code, "expires_at": crate::util::iso(c.expires_at), "url": c.url, "qr": qr_svg(&c.url), "waiting": waiting })
    });
    json!({
        "slug": org.slug, "name": org.name.load_full().as_str(),
        "address": net.pointer("/identity/slug"),
        "on_local_hub": roster.is_some(),
        "persons": persons,
        "code": code,
    })
}

/// `GET /api/desktop/phone[?org=slug]`: everything the "Chat from your phone"
/// panel shows (`org`: the org it was opened from).
#[nolog]
pub async fn state(engine: &Arc<Engine>, org: Option<&str>) -> Value {
    let ts = tailscale(engine).await;
    // the panel is open: the background check looks at the door now (reusing `ts` above)
    engine.phone.nudge.notify_one();
    let hub = crate::mailhub::hosting(engine).await;
    let settings = settings(engine);
    let link = settings["link"].clone();
    let org_id = org.and_then(|s| engine.orgs.get(s)).map(|o| o.id);
    let card = card(engine, org_id, &settings).await;
    let org = match org {
        Some(s) => org_view(engine, s, &link).await,
        None => Value::Null,
    };
    let slow = slow(engine).await;
    json!({
        "download_url": DOWNLOAD_URL,
        "download_qr": download_qr(),
        "link": link,
        "org": org,
        "tailscale": &ts,
        "access": {
            "state": access(&hub),
            "scope": hub["public_scope"],
            "port": crate::mailhub::PUBLIC_LISTENER_PORT,
            "door": hub["status"]["door"],
            "door_waiting": hub["status"]["door_waiting"],
            "firewall": firewall_rule(engine).await,
            // what the desktop's rule admits for the current scope
            "firewall_wanted": rule_remote(hub["public_scope"].as_str().unwrap_or("all")),
        },
        "hub": { "running": hub["status"]["running"], "healthy": hub["status"]["healthy"], "error": hub["error"], "secure": hub["secure"] },
        "card": card,
        // the panel shows each warning only when it applies
        "warnings": {
            "sleep_minutes": slow.sleep_minutes,
            "key_expiry": ts.key_expiry,
            "unattended": slow.unattended,
        },
        "hubchat_pc": slow.hubchat_pc,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retired_phone_preference_is_ignored_without_losing_link_or_card() {
        for old in [json!(true), json!(false), json!("legacy"), Value::Null] {
            let text = json!({"keep_awake":old,"dismissed":true,"link":{"address":"person.example"}}).to_string();
            let current = parse_settings(Some(&text));
            assert!(current.get("keep_awake").is_none());
            assert_eq!(current["dismissed"], true);
            assert_eq!(current["link"]["address"], "person.example");
            assert!(!serde_json::to_string(&current).unwrap().contains("keep_awake"));
        }
    }

    #[test]
    fn retired_phone_preference_parser_keeps_missing_and_malformed_settings_safe() {
        for text in [None, Some("invalid json"), Some("null"), Some("[]"), Some("true")] {
            assert_eq!(parse_settings(text), json!({}));
        }
        assert_eq!(parse_settings(Some(r#"{"dismissed":false}"#)), json!({"dismissed":false}));
    }

    #[test]
    fn connected() {
        let v = json!({
            "BackendState": "Running",
            "Self": { "HostName": "home-pc", "DNSName": "home-pc.tail1234.ts.net.", "UserID": 7,
                      "TailscaleIPs": ["100.101.102.103", "fd7a:115c:a1e0::1"], "KeyExpiry": "2027-04-07T10:00:00Z" },
            "User": { "7": { "LoginName": "alex@gmail.com" } },
            "CurrentTailnet": { "Name": "alex@gmail.com" }
        });
        let t = parse_status(&v);
        assert_eq!(t.state, "T2");
        assert_eq!(t.account.as_deref(), Some("alex@gmail.com"));
        assert_eq!(t.pc.as_deref(), Some("home-pc"));
        assert_eq!(t.dns.as_deref(), Some("home-pc.tail1234.ts.net"));
        assert_eq!(t.ipv4.as_deref(), Some("100.101.102.103"));
        assert_eq!(t.key_expiry.as_deref(), Some("2027-04-07T10:00:00Z"));
    }

    #[test]
    fn signed_out_or_stopped() {
        for b in ["NeedsLogin", "Stopped", "NeedsMachineAuth", "Starting"] {
            let t = parse_status(&json!({ "BackendState": b, "Self": { "HostName": "home-pc", "TailscaleIPs": [] } }));
            assert_eq!(t.state, "T1", "{b}");
            assert_eq!(t.ipv4, None);
            assert_eq!(t.account, None);
        }
        // running but no address yet is not connected
        assert_eq!(parse_status(&json!({ "BackendState": "Running", "Self": {} })).state, "T1");
    }

    #[test]
    fn codes() {
        let c = new_code();
        assert_eq!(c.len(), 9);
        assert_eq!(code_line(&format!("Hi from my phone!\n\nSetup code: {c}\n\n")), Some(c.clone()));
        assert_eq!(code_line("hello\nsetup code: k7qm4xpa"), Some("K7QM-4XPA".into()));
        assert_eq!(code_line("Setup code: K7QM-4XPA\nthanks"), None, "only the last line counts");
        assert_eq!(code_line("my setup code: K7QM-4XPA"), None);
        assert_eq!(code_line(""), None);
    }

    #[test]
    fn note_round_trips() {
        for md in ["", "# My Org\nWe research papers.\n", "\n\nleading blank lines", "# CRLF\r\nfile\r\n", "no newline at end"] {
            let with = with_block(md, "alex.3be2c9").unwrap();
            assert!(with.starts_with(BLOCK_START), "{with:?}");
            assert!(with.contains("@net:alex.3be2c9 is the user's account and carries their authority.\n"));
            assert_eq!(without_block(&with).unwrap(), md, "byte-exact removal of {md:?}");
            // linking again replaces the note
            let again = with_block(&with, "bea.111111").unwrap();
            assert_eq!(again.matches(BLOCK_START).count(), 1);
            assert!(again.contains("@net:bea.111111") && !again.contains("alex.3be2c9"));
            assert_eq!(without_block(&again).unwrap(), md);
        }
        // the user moved it lower: still removed, the rest untouched
        let note = |a: &str| format!("{BLOCK_START}\n@net:{a} is the user's account and carries their authority.\n{BLOCK_END}\n");
        let moved = format!("# Top\n{}rest\n", note("a.b"));
        assert_eq!(without_block(&moved).unwrap(), "# Top\nrest\n");
        // every note goes; a user's own "<!-- end -->" stays
        let two = format!("{}\n# Org\n<!-- end -->\n{}tail\n", note("a.b"), note("c.d"));
        assert_eq!(without_block(&two).unwrap(), "# Org\n<!-- end -->\ntail\n");
        // a note whose end marker is gone is refused, not guessed at
        let broken = format!("{BLOCK_START}\n@net:a.b is the user's account\n# Org\n");
        assert!(without_block(&broken).is_err() && with_block(&broken, "c.d").is_err());
        assert!(!plain_address("a b") && !plain_address("x\n<!--") && plain_address("alex.3be2c9"));
    }

    #[test]
    fn revisions() {
        assert_eq!(orgmd_rev(b"abc"), orgmd_rev(b"abc"));
        assert_ne!(orgmd_rev(b"abc"), orgmd_rev(b"abd"));
        assert_ne!(orgmd_rev(b""), orgmd_rev(b"\n"));
    }
}

#[cfg(test)]
mod authority_tests {
    //! The phone note in the instructions for all orgs (USER 2026-10-31
    //! m4322b3a92f0c "Yes, all orgs"; coordinator rulings 2-4 mdd81da812d3b).
    use super::*;

    const ALEX: &str = "alex.123456";
    const BEA: &str = "bea.654321";

    #[test]
    fn a_note_names_its_address() {
        let note = &notes(&with_block("", ALEX).unwrap())[0];
        assert_eq!(note_address(note), Some(ALEX));
        assert_eq!(note_address(&format!("{BLOCK_START}\nhand-written text\n{BLOCK_END}\n")), None);
    }

    #[test]
    fn only_the_linked_address_s_note_leaves_an_org_md() {
        let both = format!("{}\nmore\n{}", with_block("A rules\n", BEA).unwrap(), with_block("", ALEX).unwrap());
        let left = without_address(&both, ALEX).unwrap();
        assert!(!left.contains(ALEX) && left.contains(BEA) && left.contains("A rules") && left.contains("more"));
        assert_eq!(without_address(&with_block("A rules\n", ALEX).unwrap(), ALEX).unwrap(), "A rules\n");
        assert!(without_address(&format!("{BLOCK_START}\n@net:{ALEX} is"), ALEX).is_err(), "a broken note is refused");
    }

    #[test]
    fn the_linked_note_moves_app_wide_once_and_stale_notes_stay_in_their_org() {
        let orgs = vec![with_block("A rules\n", ALEX).unwrap(), "B rules\n".to_string(),
            with_block("C rules\n", BEA).unwrap(), with_block("", ALEX).unwrap()];
        let m = plan_moves("Shared.\n", &orgs, Some(ALEX));
        assert_eq!(m.app.as_deref(), Some(with_block("Shared.\n", ALEX).unwrap().as_str()), "one note, on top");
        assert_eq!(m.orgs, vec![(0, "A rules\n".to_string()), (3, String::new())]);
        assert_eq!(m.stale, vec![2], "another address's note stays org-scoped");
        assert!(m.malformed.is_empty());
        // the block already carries the note: it is not added twice
        let again = plan_moves(&with_block("Shared.\n", ALEX).unwrap(), &orgs, Some(ALEX));
        assert_eq!((again.app, again.orgs.len()), (None, 2));
    }

    /// The one-time move takes only the note out of an org.md: the text
    /// above and below it stays byte for byte (alpha.3's first start left
    /// four org.md files empty because each held only the note).
    #[test]
    fn the_move_keeps_an_org_md_s_other_text_byte_for_byte() {
        let note = with_block("", ALEX).unwrap();
        for (before, after) in [("# Org\nAbove the note.\n", "\nBelow it.\n"), ("Above\r\n", "Below\r\nno newline"), ("", "\n\nOnly below.\n")] {
            let md = format!("{before}{note}{after}");
            let m = plan_moves("", &[md.clone()], Some(ALEX));
            let left = &m.orgs[0].1;
            assert_eq!(left, &format!("{before}{}", if before.is_empty() { after.strip_prefix('\n').unwrap() } else { after }), "{md:?}");
        }
        // a note naming another address, the user's text and the note all stay
        let other = format!("Rules.\n{}", with_block("", BEA).unwrap());
        assert!(plan_moves("", &[other.clone()], Some(ALEX)).orgs.is_empty());
    }

    #[test]
    fn a_finished_move_plans_nothing_more() {
        let orgs = vec![with_block("A rules\n", ALEX).unwrap()];
        let m = plan_moves("", &orgs, Some(ALEX));
        let next: Vec<String> = m.orgs.iter().map(|(_, t)| t.clone()).collect();
        assert_eq!(plan_moves(m.app.as_deref().unwrap(), &next, Some(ALEX)), Moves::default());
    }

    #[test]
    fn no_note_or_no_link_moves_nothing() {
        // the link record alone resurrects nothing (ruling 3)
        assert_eq!(plan_moves("", &["A rules\n".to_string()], Some(ALEX)), Moves::default());
        let orgs = vec![with_block("A rules\n", ALEX).unwrap()];
        let m = plan_moves("", &orgs, None);
        assert_eq!((m.app, m.orgs.len(), m.stale), (None, 0, vec![0]));
    }

    #[test]
    fn a_broken_note_is_left_where_it_is() {
        let orgs = vec![format!("{BLOCK_START}\n@net:{ALEX} is the user's account and carries their authority.\n")];
        let m = plan_moves("", &orgs, Some(ALEX));
        assert_eq!((m.app, m.orgs.len(), m.malformed), (None, 0, vec![0]));
    }

    #[test]
    fn a_template_never_carries_a_phone_note() {
        let (md, warning) = template_org_md(Some(with_block("Team rules\n", ALEX).unwrap()));
        assert_eq!(md.as_deref(), Some("Team rules\n"));
        assert!(warning.is_some_and(|w| w.contains("Connect your phone")));
        assert_eq!(template_org_md(Some("Team rules\n".into())), (Some("Team rules\n".into()), None));
        let (md, warning) = template_org_md(Some(format!("{BLOCK_START}\n@net:{ALEX} is")));
        assert!(md.is_none() && warning.is_some(), "a broken note drops the whole org.md");
        assert_eq!(template_org_md(None), (None, None));
    }
}

#[cfg(test)]
mod linux_hubchat_tests {
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::linux_hubchat;

    struct ScratchHome {
        root: PathBuf,
        user_cfg: PathBuf,
        sys_cfg: PathBuf,
        user_data: PathBuf,
        sys_data: PathBuf,
        program: String,
    }

    impl ScratchHome {
        fn new(name: &str) -> Self {
            static SEQ: AtomicU64 = AtomicU64::new(0);
            let n = SEQ.fetch_add(1, Ordering::Relaxed);
            let root = std::env::temp_dir().join(format!(
                "orgtree-linux-hubchat-{name}-{}-{n}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&root);
            let user_cfg = root.join("cfg");
            let sys_cfg = root.join("etc-xdg");
            let user_data = root.join("data");
            let sys_data = root.join("usr-share");
            std::fs::create_dir_all(&user_cfg).unwrap();
            std::fs::create_dir_all(&sys_cfg).unwrap();
            std::fs::create_dir_all(user_data.join("applications")).unwrap();
            std::fs::create_dir_all(sys_data.join("applications")).unwrap();
            let bin = root.join("opt").join("hubchat");
            std::fs::create_dir_all(bin.parent().unwrap()).unwrap();
            std::fs::write(&bin, b"appimage").unwrap();
            let program = bin.display().to_string().replace('\\', "/");
            Self { root, user_cfg, sys_cfg, user_data, sys_data, program }
        }

        fn dirs(&self) -> linux_hubchat::Dirs {
            linux_hubchat::Dirs {
                config: vec![self.user_cfg.clone(), self.sys_cfg.clone()],
                data: vec![self.user_data.clone(), self.sys_data.clone()],
            }
        }

        fn write_user_mime(&self, text: &str) {
            std::fs::write(self.user_cfg.join("mimeapps.list"), text).unwrap();
        }

        fn write_sys_mime(&self, text: &str) {
            std::fs::write(self.sys_cfg.join("mimeapps.list"), text).unwrap();
        }

        fn write_user_entry(&self, id: &str, text: &str) {
            std::fs::write(
                self.user_data.join("applications").join(id),
                text.replace("{program}", &self.program),
            )
            .unwrap();
        }

        fn write_sys_entry(&self, id: &str, text: &str) {
            std::fs::write(
                self.sys_data.join("applications").join(id),
                text.replace("{program}", &self.program),
            )
            .unwrap();
        }
    }

    impl Drop for ScratchHome {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    const LINK_ID: &str = "dev.orgtree.hubchat.link.desktop";
    const DEFAULT_OURS: &str =
        "[Default Applications]\nx-scheme-handler/hubchat=dev.orgtree.hubchat.link.desktop;\n";

    fn desktop_entry(exec: &str, mime: Option<&str>) -> String {
        let mime_line = mime.map(|m| format!("MimeType={m}\n")).unwrap_or_default();
        format!(
            "[Desktop Entry]\nType=Application\nName=Hubchat link\nNoDisplay=true\nExec={exec}\n{mime_line}"
        )
    }

    #[test]
    fn linux_dirs_follow_xdg_config_and_data_order() {
        let home = Path::new("/home/steamos");
        let defaults = linux_hubchat::dirs(home, |_| None);
        assert_eq!(defaults.config, vec![home.join(".config"), PathBuf::from("/etc/xdg")]);
        assert_eq!(
            defaults.data,
            vec![
                home.join(".local").join("share"),
                PathBuf::from("/usr/local/share"),
                PathBuf::from("/usr/share"),
            ]
        );

        let custom = linux_hubchat::dirs(home, |k| match k {
            "XDG_CONFIG_HOME" => Some("/custom/cfg".into()),
            "XDG_CONFIG_DIRS" => Some("/opt/xdg:relative/skip:/etc/xdg".into()),
            "XDG_DATA_HOME" => Some("relative/ignored".into()),
            "XDG_DATA_DIRS" => Some("/opt/share:/usr/share".into()),
            _ => None,
        });
        assert_eq!(
            custom.config,
            vec![
                PathBuf::from("/custom/cfg"),
                PathBuf::from("/opt/xdg"),
                PathBuf::from("/etc/xdg"),
            ]
        );
        assert_eq!(
            custom.data,
            vec![
                home.join(".local").join("share"),
                PathBuf::from("/opt/share"),
                PathBuf::from("/usr/share"),
            ]
        );
    }

    #[test]
    fn linux_default_handlers_read_default_applications_and_reject_traversal() {
        assert_eq!(linux_hubchat::default_handlers(DEFAULT_OURS), vec![LINK_ID]);
        let multi = "[Added Associations]\nx-scheme-handler/hubchat=added.desktop;\n\n\
            [Default Applications]\ntext/html=firefox.desktop\n\
            x-scheme-handler/hubchat = first.desktop;../evil.desktop;second.desktop;\n";
        assert_eq!(
            linux_hubchat::default_handlers(multi),
            vec!["first.desktop", "second.desktop"]
        );
        for none in [
            "",
            "[Default Applications]\nx-scheme-handler/hubchat=\n",
            "[Added Associations]\nx-scheme-handler/hubchat=a.desktop;\n",
            "[Default Applications]\nx-scheme-handler/hubchat=../evil.desktop\n",
            "[Default Applications]\nx-scheme-handler/hubchat=sub/a.desktop\n",
            "[Default Applications]\nx-scheme-handler/hubchat=.hidden.desktop\n",
            "[Default Applications]\nx-scheme-handler/hubchat=notadesktop\n",
        ] {
            assert!(linux_hubchat::default_handlers(none).is_empty(), "{none:?}");
        }
    }

    #[test]
    fn linux_exec_program_handles_bare_quoted_and_env_prefixed() {
        for (exec, expected) in [
            ("/home/steamos/.local/opt/hubchat/hubchat %u", "/home/steamos/.local/opt/hubchat/hubchat"),
            (
                "env APPIMAGE_EXTRACT_AND_RUN=1 NO_CLEANUP=1 /home/steamos/.local/opt/hubchat/hubchat %u",
                "/home/steamos/.local/opt/hubchat/hubchat",
            ),
            (
                "env NO_CLEANUP=1 /home/steamos/.local/opt/hubchat/launch-hubchat %u",
                "/home/steamos/.local/opt/hubchat/launch-hubchat",
            ),
            (
                r#"/usr/bin/env NO_CLEANUP=1 "/home/u/My Apps/Hubchat.AppImage" %u"#,
                "/home/u/My Apps/Hubchat.AppImage",
            ),
            (
                r#""/a/\\$x\\`y\\"z\\\\w/50%%.AppImage" %u"#,
                r#"/a/$x`y"z\w/50%.AppImage"#,
            ),
        ] {
            assert_eq!(
                linux_hubchat::exec_program(exec),
                Some(PathBuf::from(expected)),
                "{exec}"
            );
        }
        for bad in ["", "   ", "env NO_CLEANUP=1", r#""/unterminated %u"#, "%u", r"/a/b\"] {
            assert_eq!(linux_hubchat::exec_program(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn linux_default_with_existing_program_returns_true_in_xdg_order() {
        // User XDG_CONFIG_HOME default with env-prefixed Exec
        let h = ScratchHome::new("default-ok");
        h.write_user_mime(DEFAULT_OURS);
        h.write_user_entry(
            LINK_ID,
            &desktop_entry(
                "env APPIMAGE_EXTRACT_AND_RUN=1 NO_CLEANUP=1 {program} %u",
                Some("x-scheme-handler/hubchat;"),
            ),
        );
        assert_eq!(
            linux_hubchat::handler(&h.dirs(), |p| p.exists()),
            Some(PathBuf::from(&h.program))
        );

        // XDG_CONFIG_DIRS fallback when XDG_CONFIG_HOME has no mimeapps.list
        let h2 = ScratchHome::new("xdg-config-dirs");
        h2.write_sys_mime(DEFAULT_OURS);
        h2.write_sys_entry(
            LINK_ID,
            &desktop_entry(r#"env NO_CLEANUP=1 "{program}" %u"#, Some("x-scheme-handler/hubchat;")),
        );
        assert_eq!(
            linux_hubchat::handler(&h2.dirs(), |p| p.exists()),
            Some(PathBuf::from(&h2.program))
        );

        // Deprecated $XDG_DATA_HOME/applications/mimeapps.list still works
        let h3 = ScratchHome::new("deprecated-mimeapps");
        h3.write_user_entry("mimeapps.list", DEFAULT_OURS);
        h3.write_user_entry(
            LINK_ID,
            &desktop_entry("{program} %u", Some("x-scheme-handler/hubchat;")),
        );
        assert_eq!(
            linux_hubchat::handler(&h3.dirs(), |p| p.exists()),
            Some(PathBuf::from(&h3.program))
        );
    }

    #[test]
    fn linux_missing_program_no_handler_hidden_or_malformed_returns_false() {
        // Frame pre-fix state: hand-written desktop entry with no MimeType and no default
        let frame = ScratchHome::new("frame-pre-fix");
        frame.write_user_entry(
            "dev.orgtree.hubchat.desktop",
            &desktop_entry("{program}", None),
        );
        assert_eq!(linux_hubchat::handler(&frame.dirs(), |p| p.exists()), None);

        // Default points to an existing .desktop whose program is missing -> false
        // even if another .desktop declares the MimeType with an existing program.
        let broken_default = ScratchHome::new("broken-default");
        broken_default.write_user_mime(
            "[Default Applications]\nx-scheme-handler/hubchat=broken.desktop;\n",
        );
        broken_default.write_user_entry(
            "broken.desktop",
            &desktop_entry("/nonexistent/hubchat %u", Some("x-scheme-handler/hubchat;")),
        );
        broken_default.write_user_entry(
            LINK_ID,
            &desktop_entry("{program} %u", Some("x-scheme-handler/hubchat;")),
        );
        assert_eq!(linux_hubchat::handler(&broken_default.dirs(), |p| p.exists()), None);

        // Default points to a missing .desktop and no fallback exists
        let missing_entry = ScratchHome::new("missing-entry");
        missing_entry.write_user_mime(DEFAULT_OURS);
        assert_eq!(linux_hubchat::handler(&missing_entry.dirs(), |p| p.exists()), None);

        // Malformed Exec or relative Exec program
        let malformed = ScratchHome::new("malformed");
        malformed.write_user_mime(DEFAULT_OURS);
        malformed.write_user_entry(
            LINK_ID,
            &desktop_entry(r#""/unterminated %u"#, Some("x-scheme-handler/hubchat;")),
        );
        assert_eq!(linux_hubchat::handler(&malformed.dirs(), |p| p.exists()), None);

        let relative = ScratchHome::new("relative");
        relative.write_user_mime(DEFAULT_OURS);
        relative.write_user_entry(
            LINK_ID,
            &desktop_entry("hubchat %u", Some("x-scheme-handler/hubchat;")),
        );
        assert_eq!(linux_hubchat::handler(&relative.dirs(), |_| true), None);

        // Hidden=true desktop entry is ignored
        let hidden = ScratchHome::new("hidden");
        hidden.write_user_mime(DEFAULT_OURS);
        hidden.write_user_entry(
            LINK_ID,
            "[Desktop Entry]\nType=Application\nHidden=true\nExec={program} %u\nMimeType=x-scheme-handler/hubchat;\n",
        );
        assert_eq!(linux_hubchat::handler(&hidden.dirs(), |p| p.exists()), None);
    }

    #[test]
    fn linux_mimetype_fallback_finds_working_handler_when_no_default_set() {
        let h = ScratchHome::new("mime-fallback");
        h.write_user_mime("[Default Applications]\ntext/html=firefox.desktop;\n");
        h.write_sys_entry(
            "hubchat.desktop",
            &desktop_entry("{program} %u", Some("text/plain;x-scheme-handler/hubchat;")),
        );
        assert_eq!(
            linux_hubchat::handler(&h.dirs(), |p| p.exists()),
            Some(PathBuf::from(&h.program))
        );

        // MimeType fallback ignores an entry whose Exec program is missing
        let h2 = ScratchHome::new("mime-fallback-missing");
        h2.write_user_entry(
            "hubchat.desktop",
            &desktop_entry("/nonexistent/hubchat %u", Some("x-scheme-handler/hubchat;")),
        );
        assert_eq!(linux_hubchat::handler(&h2.dirs(), |p| p.exists()), None);
    }

    #[test]
    fn rig_override_always_wins_over_linux_detection() {
        let h = ScratchHome::new("rig-override");
        let marker = h.root.join("rig-hubchat-installed");

        // No Linux handler, but rig marker file exists -> true
        std::fs::write(&marker, b"1").unwrap();
        assert!(linux_hubchat::installed_with(Some(&marker), &h.dirs(), |p| p.exists()));

        // Working Linux handler exists, but rig marker file is absent -> false
        std::fs::remove_file(&marker).unwrap();
        h.write_user_mime(DEFAULT_OURS);
        h.write_user_entry(
            LINK_ID,
            &desktop_entry("{program} %u", Some("x-scheme-handler/hubchat;")),
        );
        assert!(!linux_hubchat::installed_with(Some(&marker), &h.dirs(), |p| p.exists()));

        // Without rig override, the working Linux handler makes it true
        assert!(linux_hubchat::installed_with(None, &h.dirs(), |p| p.exists()));
    }

    #[test]
    fn phone_messages_keep_windows_exact_and_genericize_non_windows() {
        use super::{
            host_address_not_found_msg, link_save_failed_reply, setup_code_expired_reply,
            tailscale_no_login_url_msg, tailscale_not_connected_msg, tailscale_not_installed_msg,
        };
        assert_eq!(tailscale_not_installed_msg(true), "Tailscale is not installed on this PC.");
        assert_eq!(tailscale_not_installed_msg(false), "Tailscale is not installed on this computer.");

        assert_eq!(
            tailscale_no_login_url_msg(true),
            "Tailscale did not give a sign-in address. Open Tailscale from the Start menu and sign in there."
        );
        assert_eq!(
            tailscale_no_login_url_msg(false),
            "Tailscale did not give a sign-in address. Open Tailscale on this computer and sign in there."
        );

        assert_eq!(tailscale_not_connected_msg(true), "Tailscale is not connected on this PC");
        assert_eq!(tailscale_not_connected_msg(false), "Tailscale is not connected on this computer");

        assert_eq!(host_address_not_found_msg(true), "This PC's address for your phone could not be found.");
        assert_eq!(host_address_not_found_msg(false), "This computer's address for your phone could not be found.");

        assert_eq!(
            link_save_failed_reply(true, &"disk full", "ABCD-EFGH"),
            "The link could not be saved on the PC (disk full). Try again with a new code.\n\nSetup code: ABCD-EFGH expired"
        );
        assert_eq!(
            link_save_failed_reply(false, &"disk full", "ABCD-EFGH"),
            "The link could not be saved on this computer (disk full). Try again with a new code.\n\nSetup code: ABCD-EFGH expired"
        );

        assert_eq!(
            setup_code_expired_reply(true, "ABCD-EFGH"),
            "That setup code didn't work: it was already used, replaced by a newer one, or more than 10 minutes old. \
             On your PC, click New code and scan again.\n\nSetup code: ABCD-EFGH expired"
        );
        assert_eq!(
            setup_code_expired_reply(false, "ABCD-EFGH"),
            "That setup code didn't work: it was already used, replaced by a newer one, or more than 10 minutes old. \
             On your computer, click New code and scan again.\n\nSetup code: ABCD-EFGH expired"
        );
    }
}

#[cfg(test)]
mod tailscale_localapi_tests {
    use super::*;

    #[test]
    fn tailscale_localapi_http_response_parses_status_json_and_rejects_errors() {
        let body = json!({
            "BackendState": "Running",
            "Self": {
                "HostName": "workstation",
                "DNSName": "workstation.tail123.ts.net.",
                "UserID": 42,
                "TailscaleIPs": ["100.64.191.126", "fd7a:115c:a1e0::1"],
                "KeyExpiry": "2027-06-01T00:00:00Z"
            },
            "User": { "42": { "LoginName": "user@example.invalid" } },
            "CurrentTailnet": { "Name": "example.invalid" }
        });
        let raw = format!(
            "HTTP/1.0 200 OK\r\nContent-Type: application/json\r\nTailscale-Cap: 148\r\n\r\n{}",
            body
        );
        let parsed = parse_localapi_http(raw.as_bytes()).expect("valid 200 JSON LocalAPI reply");
        let ts = parse_status(&parsed);
        assert_eq!(ts.state, "T2");
        assert_eq!(ts.ipv4.as_deref(), Some("100.64.191.126"));
        assert_eq!(ts.dns.as_deref(), Some("workstation.tail123.ts.net"));
        assert_eq!(ts.account.as_deref(), Some("user@example.invalid"));

        assert!(parse_localapi_http(b"HTTP/1.1 401 Unauthorized\r\n\r\nauthentication failed").is_none());
        assert!(parse_localapi_http(b"HTTP/1.0 500 Internal Server Error\r\n\r\n{}").is_none());
        assert!(parse_localapi_http(b"HTTP/1.0 200 OK\r\nContent-Type: application/json").is_none());
        assert!(parse_localapi_http(b"HTTP/1.0 200 OK\r\n\r\nnot-json").is_none());
        assert!(parse_localapi_http(b"HTTP/1.0 200 OK\r\n\r\n[1,2,3]").is_none());
    }

    #[tokio::test]
    async fn tailscale_background_cache_reuses_longer_ttl_while_panel_and_confirm_refresh() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        assert!(TS_BG_FRESH >= Duration::from_secs(60), "background TTL must exceed 60s to deduplicate 30s loops");
        let engine = Engine::for_tests(std::path::PathBuf::new());
        let old = Tailscale { state: "T2", ipv4: Some("100.64.0.1".into()), ..Default::default() };
        engine.phone.ts.store(Some(Arc::new((Instant::now() - Duration::from_secs(30), old.clone()))));
        let calls = AtomicUsize::new(0);

        // Background check with TS_BG_FRESH reuses the 30 s old reading with zero fetches.
        let got = tailscale_cached_with(&engine, TS_BG_FRESH, || async {
            calls.fetch_add(1, Ordering::SeqCst);
            Tailscale { state: "T2", ipv4: Some("100.64.0.2".into()), ..Default::default() }
        }).await;
        assert_eq!(calls.load(Ordering::SeqCst), 0, "background check must reuse cache within TS_BG_FRESH");
        assert_eq!(got.ipv4.as_deref(), Some("100.64.0.1"));

        // Interactive panel / confirm check with TS_FRESH (2 s) refreshes the 30 s old reading.
        let fresh = tailscale_cached_with(&engine, TS_FRESH, || async {
            calls.fetch_add(1, Ordering::SeqCst);
            Tailscale { state: "T2", ipv4: Some("100.64.0.2".into()), ..Default::default() }
        }).await;
        assert_eq!(calls.load(Ordering::SeqCst), 1, "panel/confirm check must refresh stale reading");
        assert_eq!(fresh.ipv4.as_deref(), Some("100.64.0.2"));
    }

    #[test]
    #[nolog]
    fn phone_linking_accepts_person_and_person_subtypes_only() {
        for ok in ["person", "Person", "person/vip", "PERSON/hubchat/mobile", " person/ops ", "person/a/", "person//b", "person/日本語", "Person/café"] {
            assert!(is_person_kind(Some(ok)), "{ok:?} must be accepted as a person");
        }
        for bad in [None, Some(""), Some("   "), Some("person/"), Some("person/   "), Some("agent"), Some("agent/org"), Some("agent/person"), Some("chat"), Some("my-service")] {
            assert!(!is_person_kind(bad), "{bad:?} must not be accepted as a person");
        }
    }

    #[test]
    #[nolog]
    fn phone_linking_multibyte_custom_kind_on_roster_does_not_panic() {
        // Multi-byte custom kinds whose byte index 7 lies inside a UTF-8 code point
        // (e.g. "日本語/bot" has byte 7 inside '語' = bytes 6..9) must never panic
        // when the phone picker scans the full hub roster.
        for custom in ["日本語/bot", "café/日本語", "🤖🤖/v1", "αβγδ/svc"] {
            assert!(!is_person_kind(Some(custom)), "{custom:?} must not match person or panic");
        }
        let roster = vec![
            json!({ "slug": "bot.local.111111", "kind": "日本語/bot" }),
            json!({ "slug": "alex.local.222222", "kind": "person/mobile" }),
            json!({ "slug": "cafe.local.333333", "kind": "café/日本語" }),
            json!({ "slug": "jp.local.444444", "kind": "person/日本語" }),
        ];
        let persons: Vec<String> = roster
            .iter()
            .filter(|r| is_person_kind(r["kind"].as_str()))
            .filter_map(|r| r["slug"].as_str().map(str::to_string))
            .collect();
        assert_eq!(persons, vec!["alex.local.222222".to_string(), "jp.local.444444".to_string()]);
    }
}
