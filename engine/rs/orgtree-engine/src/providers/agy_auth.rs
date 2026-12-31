//! Background AGY authentication. Credential metadata is a change detector,
//! never proof of validity. Only a guarded CLI check validates. The Windows
//! unified credential uses the named login status check, like managed profiles.
//! The check/use race remains: a later OAuth attempt is killed and latched.
//! A clean silent refusal is revalidated silently (check mode only): on a
//! user's forced read and on a bounded cadence, because a token refreshed in
//! place by the user's own AGY keeps the credential metadata unchanged.
//! AGY's file sign-in (off Windows without a session keyring, e.g. a
//! container; see [`uses_file_token`]) is validated by `agy models` instead,
//! because the silent check never reads that file (measured 2026-11-16).
//!
//! Extra Antigravity accounts (4.4.0, docket `antigravity-multi-account-
//! support-via-isolated-p`): a registered Antigravity subscription row that is
//! not the user's own sign-in is its own [`Login`], run with `USERPROFILE` and
//! `HOME` at the row's folder, its own latch and stamp. A folder does NOT
//! isolate AGY 1.3.5: measured 2026-10-16 (two user-approved probes), a fresh
//! empty home still reads the shared Windows Credential Manager entry
//! (`gemini:antigravity`, a fixed target), with or without the home's
//! `antigravity-keyring-unavailable` marker. So a profile login is run only
//! when its silent check names an account AND the default sign-in, asked right
//! then, does not name the same one; otherwise it is refused
//! (`Refusal::NotIsolated`) and never silently runs on the default sign-in.
//! AGY 1.5.30+ supports forced file storage for those profiles.

use std::{collections::HashMap, path::{Path, PathBuf}, process::{Output, Stdio}, sync::Mutex, time::{Duration, SystemTime}};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use futures::future::BoxFuture;
use tokio::{io::AsyncReadExt, process::Command};
use crate::engine::Engine;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stamp(pub u64);

/// Which Antigravity sign-in a command runs on: the user's own (`Primary`:
/// the OS user's home and keyring, exactly as before) or a registered
/// account's profile folder (`Profile`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Login { Primary, Profile { id: String, home: PathBuf } }

/// Minimum Antigravity CLI version verified to isolate file-based secondary
/// accounts (`AGY_CLI_FORCE_FILE_TOKEN_STORAGE=true`, `agy acp --login`,
/// `agy login --status`, in-place refresh; probe 2026-12-14).
pub const MIN_AGY_MULTI_ACCOUNT_VERSION: (u64, u64, u64) = (1, 5, 30);

/// Whether an Antigravity CLI version string supports isolated secondary
/// accounts (`>= 1.5.30`). Missing or unparseable versions fail closed.
#[nolog]
pub fn multi_account_supported(version: Option<&str>) -> bool {
    let Some(ver) = version else { return false };
    let parts: Vec<u64> = ver
        .split(|c: char| !c.is_ascii_digit())
        .filter(|s| !s.is_empty())
        .take(3)
        .filter_map(|s| s.parse().ok())
        .collect();
    parts.len() >= 3 && (parts[0], parts[1], parts[2]) >= MIN_AGY_MULTI_ACCOUNT_VERSION
}

/// Environment variable names scrubbed from every isolated Antigravity profile
/// launch (case-insensitive) so ambient auth/config variables cannot redirect
/// the profile onto the user's default sign-in.
#[nolog]
pub fn is_profile_scrubbed_key(k: &str) -> bool {
    let up = k.to_ascii_uppercase();
    up.starts_with("AGY_")
        || up.starts_with("ANTIGRAVITY_")
        || up.starts_with("JETSKI_")
        || up.starts_with("GEMINI_")
        || up.starts_with("GOOGLE_")
        || matches!(up.as_str(), "VSCODE_APPDATA" | "VSCODE_PORTABLE")
}

/// Ensure the isolated subdirectories a secondary Antigravity profile needs
/// exist before launching any CLI against it.
#[nolog]
pub fn ensure_profile_dirs(home: &Path) {
    let _ = std::fs::create_dir_all(home.join(".gemini").join("antigravity-cli"));
    let _ = std::fs::create_dir_all(home.join("appdata").join("roaming"));
    let _ = std::fs::create_dir_all(home.join("appdata").join("local"));
    #[cfg(not(windows))]
    {
        for sub in ["config", "data", "state", "cache"] {
            let _ = std::fs::create_dir_all(home.join("xdg").join(sub));
        }
    }
}

#[cfg(windows)]
#[nolog]
fn windows_drive_parts(home: &Path) -> Option<(String, String)> {
    let raw = home.to_string_lossy();
    let bytes = raw.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        let drive = raw[..2].to_string();
        let rest_raw = &raw[2..];
        let mut rest = rest_raw.replace('/', "\\");
        if rest.is_empty() {
            rest.push('\\');
        }
        return Some((drive, rest));
    }
    None
}

#[logged]
impl Login {
    /// The environment an AGY process for this login runs with. Empty for the
    /// default sign-in: its launches are byte-identical to before.
    #[nolog]
    pub fn env(&self) -> Vec<(String, String)> {
        match self {
            Login::Primary => Vec::new(),
            Login::Profile { home, .. } => {
                let h = home.to_string_lossy().to_string();
                let mut pairs = vec![
                    ("AGY_CLI_FORCE_FILE_TOKEN_STORAGE".into(), "true".into()),
                    ("USERPROFILE".into(), h.clone()),
                    ("HOME".into(), h),
                    ("APPDATA".into(), home.join("appdata").join("roaming").to_string_lossy().to_string()),
                    ("LOCALAPPDATA".into(), home.join("appdata").join("local").to_string_lossy().to_string()),
                ];
                #[cfg(windows)]
                if let Some((drive, rest)) = windows_drive_parts(home) {
                    pairs.push(("HOMEDRIVE".into(), drive));
                    pairs.push(("HOMEPATH".into(), rest));
                }
                #[cfg(not(windows))]
                {
                    pairs.push(("XDG_CONFIG_HOME".into(), home.join("xdg").join("config").to_string_lossy().to_string()));
                    pairs.push(("XDG_DATA_HOME".into(), home.join("xdg").join("data").to_string_lossy().to_string()));
                    pairs.push(("XDG_STATE_HOME".into(), home.join("xdg").join("state").to_string_lossy().to_string()));
                    pairs.push(("XDG_CACHE_HOME".into(), home.join("xdg").join("cache").to_string_lossy().to_string()));
                }
                pairs
            }
        }
    }
    /// The registry account id of a profile login; None for the default sign-in.
    #[nolog]
    pub fn account(&self) -> Option<&str> {
        match self { Login::Primary => None, Login::Profile { id, .. } => Some(id) }
    }
    /// Point a command at this login, after everything else so nothing
    /// inherited can point it back at the user's own home. No-op for the
    /// default sign-in.
    #[nolog]
    pub fn apply(&self, cmd: &mut Command) {
        if matches!(self, Login::Profile { .. }) {
            for (k, _) in std::env::vars() {
                if is_profile_scrubbed_key(&k) {
                    cmd.env_remove(&k);
                }
            }
            cmd.env("AGY_CLI_DISABLE_AUTO_UPDATE", "true");
            for (k, v) in self.env() {
                cmd.env(k, v);
            }
        }
    }
}

/// The login an Antigravity seat bound to `account` runs on: a registered
/// subscription row with its own folder (not an API key, not a row pointing at
/// the user's own sign-in) is a profile login; everything else is the default.
#[logged]
pub fn login_of(view: &crate::accounts::AccountsView, account: Option<&str>) -> Login {
    account.and_then(|id| view.get(id))
        .filter(|a| a.provider == crate::providers::catalog::GOOGLE && !a.is_apikey() && !a.ambient)
        .and_then(|a| a.config_dir.as_deref().filter(|d| !d.trim().is_empty())
            .map(|d| Login::Profile { id: a.id.clone(), home: PathBuf::from(d) }))
        .unwrap_or(Login::Primary)
}

/// How a credential came to be latched. `Refused` is the measured clean
/// signed-out answer of the silent check (non-zero exit, no output): safe to
/// ask again silently. `Untrusted` is an auth prompt or output the check is
/// not known to produce: never re-run until the credential itself changes.
/// `NotIsolated` (profile logins only): the profile's check named the same
/// account as the default sign-in, so the two are not separate; held, like
/// `Untrusted`, until the profile's credential metadata changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Refusal { Refused, Untrusted, NotIsolated }

#[nolog]
fn is_false(b: &bool) -> bool {
    !*b
}

/// Latch file. Builds up to 4.3.0-alpha.3 wrote the bare stamp; such a latch
/// counts as `Refused`, so it is revalidated instead of holding forever.
/// An actual sign-in/OAuth prompt keeps `kind: "untrusted"` (so 4.20.0 readers
/// still respect the hold) and records `prompted: true` so even manual Refresh
/// will not recheck it until credential metadata changes.
#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum LatchFile {
    Kind {
        stamp: Stamp,
        kind: Refusal,
        #[serde(default, skip_serializing_if = "is_false")]
        prompted: bool,
    },
    Legacy(Stamp),
}

/// A forced read revalidates a `Refused` latch at most this often.
const FORCED_RECHECK: Duration = Duration::from_secs(30);
/// Without user action a `Refused` latch is revalidated after this long
/// (the usage loop's own five-minute cadence then performs the check).
const CADENCE_RECHECK: Duration = Duration::from_secs(300);
/// How long a passing silent check is reused while credential metadata and
/// binary path are unchanged (cleared immediately on stamp change, refusal, or
/// user forced recheck).
const PREFLIGHT_PASS_TTL: Duration = Duration::from_secs(120);
/// Minimum spacing between automatic recovery wakes for one Antigravity login
/// so a flapping connection does not repeatedly restart waiting agents.
const RECOVERY_WAKE_COOLDOWN: Duration = Duration::from_secs(60);

#[derive(Clone, Copy, Debug, Default)]
struct RecoveryState {
    unhealthy: bool,
    last_wake: Option<std::time::Instant>,
    held: bool,
    hold_wake_pending: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct VersionKey {
    path: PathBuf,
    mtime_nanos: u128,
    len: u64,
}

#[derive(Clone)]
struct PreflightPass {
    exe: PathBuf,
    stamp: Stamp,
    primary_stamp: Option<Stamp>,
    who: Option<String>,
    at: std::time::Instant,
}

#[derive(Default)]
pub struct AuthGate {
    // Per engine, never a global lock. No database transaction spans a check.
    check: tokio::sync::Mutex<()>,
    observed: Mutex<Option<Option<Stamp>>>,
    refused: Mutex<Option<(Stamp, Refusal, bool, SystemTime)>>,
    // Last user-forced read; it may revalidate a `Refused` latch written before it.
    forced: Mutex<Option<SystemTime>>,
    // A profile login's in-memory latch, by account id (its file wins, as for
    // the default sign-in's).
    profiles: Mutex<HashMap<String, (Stamp, Refusal, bool, SystemTime)>>,
    // Last explicit user-Refresh attempt on a non-prompted `Untrusted` latch,
    // per login key, to rate-limit manual rechecks to `FORCED_RECHECK`.
    untrusted_rechecked: Mutex<HashMap<String, std::time::Instant>>,
    // Per-login unhealthy/cooldown tracker for one-wake-per-recovery gating.
    recovery: Mutex<HashMap<String, RecoveryState>>,
    // Last observed token metadata per registered profile id, for external sign-in detection.
    observed_profiles: Mutex<HashMap<String, Option<Stamp>>>,
    // The default sign-in's last stable silent-check identity. Never logged or persisted.
    principal: Mutex<Option<CatalogIdentity>>,
    // The last account a passing check NAMED for the default sign-in, kept
    // across unnamed and signed-out answers. Never logged or persisted.
    named: Mutex<Option<Principal>>,
    // The default sign-in's last PASSING file-token validation (`agy models`)
    // and when: reused for FILE_PASS_TTL while the stamp is unchanged. Only a
    // pass is cached, never a refusal; a latch or a new stamp ends it.
    file_pass: Mutex<Option<(Stamp, std::time::Instant)>>,
    // The default sign-in's metadata as last read while the user was signed in
    // to Windows, for the agents that go on after a sign-out.
    last_read: Mutex<Option<Option<Stamp>>>,
    // Cached `agy --version` per binary path, modification time and size.
    version_cache: Mutex<HashMap<VersionKey, String>>,
    // Last PASSING silent preflight per login key, reused within PREFLIGHT_PASS_TTL
    // while credential metadata and binary path are unchanged. Never logged or persisted.
    preflight_pass: Mutex<HashMap<String, PreflightPass>>,
    #[cfg(test)]
    catalog_test_metadata: Mutex<Option<Result<Option<Stamp>, Failure>>>,
}

/// Account equality only. No Debug/Serialize: never emit the fingerprint.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Principal([u8; 32]);

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct CatalogIdentity {
    pub principal: Principal,
    stamp: Stamp,
}

#[nolog]
pub(super) fn catalog_identity_of(stamp: Stamp, who: Option<&str>) -> Option<CatalogIdentity> {
    use sha2::{Digest, Sha256};
    who.map(str::trim).filter(|s| !s.is_empty()).map(|who| CatalogIdentity {
        principal: Principal(Sha256::digest(who.to_ascii_lowercase().as_bytes()).into()), stamp,
    })
}

#[nolog]
pub(super) fn record_catalog_identity(engine: &Engine, stamp: Stamp, who: Option<&str>) -> Option<CatalogIdentity> {
    let identity = catalog_identity_of(stamp, who);
    let previous = {
        let mut known = engine.providers.agy_auth.principal.lock().unwrap_or_else(|p| p.into_inner());
        std::mem::replace(&mut *known, identity)
    };
    // A token rotation may keep the catalog, but a different/unnamed login
    // must establish its own. The identity is updated before the state, so
    // concurrent readers cannot use the old principal's IDs in this gap.
    let principal = identity.map(|i| i.principal);
    let before = engine.providers.state.load();
    let invalid = principal.is_none() || before.agy_model_principal != principal;
    // Revalidation of a same-account rotation can make quarantined offers
    // visible again without changing the IDs; publish that restoration too.
    let changed = (invalid || previous != identity)
        && (!before.agy_models.is_empty() || before.agy_model_principal.is_some());
    drop(before);
    if invalid {
        engine.providers.state.rcu(|cur| {
            let mut st = super::State::clone(cur);
            if principal.is_none() || st.agy_model_principal != principal {
                st.agy_models.clear();
                st.agy_model_principal = None;
            }
            st
        });
    }
    if changed { super::publish(engine); }
    // A sign-in to a different account (not a token rotation, an unnamed or a
    // signed-out answer): processes still on the old login are replaced.
    if let Some(now) = principal {
        let before = std::mem::replace(&mut *engine.providers.agy_auth.named.lock().unwrap_or_else(|p| p.into_inner()), Some(now));
        if before.is_some_and(|b| b != now) {
            crate::runtime::agy_login_changed(engine, stamp);
        }
    }
    identity
}

/// No CLI request: a cached identity is usable only while its checked
/// credential metadata is still current. Unknown metadata is not identity.
#[nolog]
pub(super) fn catalog_identity(engine: &Engine) -> Option<CatalogIdentity> {
    let known = *engine.providers.agy_auth.principal.lock().unwrap_or_else(|p| p.into_inner());
    let known = known?;
    if metadata(engine).ok().flatten() != Some(known.stamp) || latched(engine, &PRIMARY, known.stamp) {
        return None;
    }
    let current = *engine.providers.agy_auth.principal.lock().unwrap_or_else(|p| p.into_inner());
    (current == Some(known)).then_some(known)
}

#[cfg(test)]
pub(crate) fn catalog_test_metadata(engine: &Engine, stamp: Result<Option<Stamp>, Failure>) {
    *engine.providers.agy_auth.catalog_test_metadata.lock().unwrap() = Some(stamp);
}

#[cfg(test)]
pub(crate) fn set_test_version(engine: &Engine, exe: &Path, ver: &str) {
    if let Some(vk) = version_key(exe) {
        engine.providers.agy_auth.version_cache.lock().unwrap().insert(vk, ver.to_string());
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure { SignedOut, Unavailable, Timeout, OutputLimit, NotIsolated, UnsupportedVersion,
    /// explicit Refresh on a held account was repeated inside the 30 s cooldown
    Cooldown,
    /// a secondary profile cannot verify isolation while the default Google account is held
    DefaultHeld,
    /// the user has not signed in to Windows since the engine started (`vault_gate`)
    BeforeSignIn,
    /// the same, while Windows cannot say whether the user is signed in
    SignInUnknown }
impl std::fmt::Display for Failure {
    #[nolog]
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::SignedOut => "Antigravity is signed out or its sign-in could not be validated; sign in through Antigravity",
            Self::Unavailable => "Antigravity authentication could not be checked",
            Self::Timeout => "Antigravity background command timed out",
            Self::OutputLimit => "Antigravity background output exceeded its limit",
            Self::NotIsolated => "this Antigravity account is signed in as the same Google account as the default Antigravity sign-in: \
                Antigravity did not keep the two sign-ins apart, so Orgtree will not run it; sign this account in again in its own terminal",
            Self::UnsupportedVersion => "secondary Antigravity accounts require Antigravity CLI 1.5.30 or newer; update the Antigravity CLI or use an API key",
            Self::Cooldown => "Checked a moment ago. Try again in 30 seconds.",
            Self::DefaultHeld => "Refresh the default Google account first so Orgtree can verify this account is separate.",
            // one text: at a real boot Windows often cannot say yet whether anyone is signed in
            Self::BeforeSignIn | Self::SignInUnknown => "Waiting for you to sign in to Windows: Google agents start by themselves then. If you are signed in already, open the Orgtree app.",
        })
    }
}
impl std::error::Error for Failure {}
impl Failure {
    #[nolog]
    pub fn transient(self) -> bool {
        matches!(self, Self::Unavailable | Self::Timeout)
    }

    /// Nothing of `agy` runs before the user signs in to Windows: no refusal and
    /// no error, the agent's mail waits.
    #[nolog]
    pub fn waits_for_sign_in(self) -> bool {
        matches!(self, Self::BeforeSignIn | Self::SignInUnknown)
    }

    /// Whether this failure is a real auth hold that requires user action
    /// (signed out, sign-in prompt, unisolated profile, or blocked behind a
    /// held default Google account), as opposed to a transient reachability
    /// fault, cooldown, or pre-Windows-sign-in wait.
    #[nolog]
    pub fn is_auth_hold(self) -> bool {
        matches!(self, Self::SignedOut | Self::NotIsolated | Self::DefaultHeld)
    }

    #[nolog]
    pub fn reading(self) -> Value {
        let mut v = json!({"available":false,"error":self.to_string(),"provider":"google","account":"google/primary"});
        if matches!(self, Self::SignedOut) {
            v["reauth_required"] = json!(true);
            v["reauth_evidence"] = json!("not_connected");
        }
        if matches!(self, Self::NotIsolated) {
            v["not_isolated"] = json!(true);
        }
        if matches!(self, Self::UnsupportedVersion) {
            v["unsupported_version"] = json!(true);
        }
        v
    }
}

#[cfg(windows)]
#[nolog] // No CredentialBlob, UserName or other credential content is read.
fn system_stamp() -> Result<Option<Stamp>, Failure> {
    windows_stamp(credential_stamp)
}

#[cfg(any(windows, test))]
#[nolog]
fn windows_stamp(mut read: impl FnMut(&str) -> Result<Option<Stamp>, Failure>) -> Result<Option<Stamp>, Failure> {
    // The unified CLI can leave the old target behind. Mark the source
    // in the unused high bit of a contemporary Windows FILETIME so even
    // matching LastWritten times invalidate cached checks and latches.
    match read("gemini:antigravity-unified")? {
        Some(Stamp(t)) => Ok(Some(Stamp(t | UNIFIED_TARGET))),
        None => read("gemini:antigravity"),
    }
}

const UNIFIED_TARGET: u64 = 1 << 63;

#[nolog]
fn unified_primary(stamp: Stamp) -> bool {
    cfg!(any(windows, test)) && stamp.0 & UNIFIED_TARGET != 0
}

#[cfg(windows)]
#[nolog]
fn credential_stamp(target: &str) -> Result<Option<Stamp>, Failure> {
    use windows_sys::Win32::{Foundation::{GetLastError, ERROR_NOT_FOUND}, Security::Credentials::{CredEnumerateW, CredFree, CREDENTIALW}};
    let target: Vec<u16> = target.encode_utf16().chain([0]).collect();
    let mut count = 0;
    let mut entries: *mut *mut CREDENTIALW = std::ptr::null_mut();
    unsafe {
        if CredEnumerateW(target.as_ptr(), 0, &mut count, &mut entries) == 0 {
            return if GetLastError() == ERROR_NOT_FOUND { Ok(None) } else { Err(Failure::Unavailable) };
        }
        let result = if count > 0 && !entries.is_null() && !(*entries).is_null() {
            let t = (**entries).LastWritten;
            Some(Stamp(((t.dwHighDateTime as u64) << 32) | t.dwLowDateTime as u64))
        } else { None };
        if !entries.is_null() { CredFree(entries.cast()); }
        Ok(result)
    }
}

#[cfg(not(windows))]
#[nolog]
fn system_stamp() -> Result<Option<Stamp>, Failure> {
    // AGY's file token store (no session keyring, e.g. a container): its
    // metadata, never its contents. Otherwise no guessed keyring target: the
    // silent check still guards launches; a periodic check can observe an
    // external sign-in there.
    match crate::rig::home_dir().map(|h| file_token_stamp(&h)).transpose()?.flatten() {
        Some(stamp) => Ok(Some(stamp)),
        None => Ok(Some(Stamp(0))),
    }
}

/// Where AGY keeps its sign-in when it uses file storage instead of a
/// keyring: measured on AGY 1.5.9 in a Linux container without a D-Bus
/// session bus ("Using file-based token storage because no D-Bus session bus
/// detected"), 2026-11-16.
#[nolog]
fn file_token_path(home: &Path) -> PathBuf {
    home.join(".gemini").join("antigravity-cli").join("antigravity-oauth-token")
}

/// The file token's metadata (modification time and size, never its
/// contents) as a stamp; None when there is no such file. A change detector
/// only: AGY rewrites the file at a sign-in, a sign-out and an hourly refresh.
#[nolog]
fn file_token_stamp(home: &Path) -> Result<Option<Stamp>, Failure> {
    let m = match std::fs::metadata(file_token_path(home)) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(Failure::Unavailable),
    };
    if !m.is_file() { return Ok(None); }
    let t = m.modified().ok().and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok()).map(|d| d.as_nanos() as u64).unwrap_or(0);
    // FNV-1a over time and size; never 0 (0 is the no-detector stamp)
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in t.to_le_bytes().into_iter().chain(m.len().to_le_bytes()) { h ^= b as u64; h = h.wrapping_mul(0x0100_0000_01b3); }
    Ok(Some(Stamp(h | 1)))
}

/// Whether a login's sign-in is AGY's file token, validated by `agy models`
/// instead of the silent check: AGY 1.5.9's `AGY_CLI_CDE_AUTH_ACTION=check`
/// never reads that file (measured with strace, 2026-11-16), so it answers
/// "signed out" for a valid file sign-in. The default sign-in only, off
/// Windows (the rig's fake home on any platform). Managed profiles and
/// unified Windows credentials use the guarded named status command.
#[nolog]
fn uses_file_token(login: &Login) -> bool {
    file_token_applies(login, crate::rig::home_dir().as_deref(), cfg!(windows), crate::rig::active())
}

#[nolog]
fn file_token_applies(login: &Login, home: Option<&Path>, windows: bool, rig: bool) -> bool {
    if *login != Login::Primary || (windows && !rig) { return false; }
    home.is_some_and(|h| file_token_path(h).is_file())
}

/// The default sign-in's credential metadata. Read from Windows only while the
/// user is signed in (`vault_gate`): before the first sign-in it waits, and
/// after a sign-out the last reading stands in.
#[nolog]
fn metadata(engine: &Engine) -> Result<Option<Stamp>, Failure> {
    use crate::vault_gate::Vault;
    let last = &engine.providers.agy_auth.last_read;
    let state = crate::vault_gate::now(engine);
    if state.engine_may_read() {
        let read = read_metadata(engine);
        if let Ok(stamp) = read { *last.lock().unwrap_or_else(|p| p.into_inner()) = Some(stamp); }
        return read;
    }
    let kept = (*last.lock().unwrap_or_else(|p| p.into_inner())).filter(|_| state.agents_may_read());
    match kept {
        Some(stamp) => Ok(stamp),
        None if state == Vault::Unknown => Err(Failure::SignInUnknown),
        None => Err(Failure::BeforeSignIn),
    }
}

/// Why no `agy` may start yet, on any account: before the user's first Windows
/// sign-in even one with its own file sign-in looks into Credential Manager
/// (agy 1.6.4, 2026-12-29), and one look there costs the user their saved sign-ins.
#[nolog]
pub fn held(engine: &Engine) -> Option<Failure> {
    use crate::vault_gate::Vault;
    match crate::vault_gate::now(engine) {
        state if state.agents_may_read() => None,
        Vault::Unknown => Some(Failure::SignInUnknown),
        _ => Some(Failure::BeforeSignIn),
    }
}

#[nolog]
fn read_metadata(engine: &Engine) -> Result<Option<Stamp>, Failure> {
    #[cfg(test)]
    if let Some(stamp) = *engine.providers.agy_auth.catalog_test_metadata.lock().unwrap() {
        return stamp;
    }
    if crate::rig::active() {
        // Rig fixtures never enumerate the real vault. Missing fixture retains
        // the pre-existing fake CLI's signed-in default.
        let p = engine.cfg.data_root.join("agy-auth-metadata.json");
        if !p.exists() { return Ok(Some(Stamp(1))); }
        let v: Value = serde_json::from_slice(&std::fs::read(p).map_err(|_| Failure::Unavailable)?).map_err(|_| Failure::Unavailable)?;
        return match v["stamp"].as_u64() {
            Some(n) => Ok(Some(Stamp(n))),
            None if v["present"] == false => Ok(None),
            _ => Err(Failure::Unavailable),
        };
    }
    system_stamp()
}

/// A profile login's credential metadata: modification time and size of its
/// isolated file-based token (`<home>/.gemini/antigravity-cli/antigravity-oauth-token`,
/// measured on AGY 1.5.30, 2026-12-14). Never reads token contents.
/// No token file: signed out. A change detector only, like the default's.
#[nolog]
pub(super) fn profile_stamp(home: &Path) -> Result<Option<Stamp>, Failure> {
    file_token_stamp(home)
}

/// One login's credential metadata.
#[nolog]
fn metadata_for(engine: &Engine, login: &Login) -> Result<Option<Stamp>, Failure> {
    match login {
        Login::Primary => metadata(engine),
        Login::Profile { home, .. } => match held(engine) {
            Some(e) => Err(e),
            None => profile_stamp(home),
        },
    }
}

/// Bind a managed catalog to the metadata checked for that model command.
#[nolog]
pub(super) fn profile_matches(engine: &Engine, login: &Login, identity: CatalogIdentity) -> bool {
    matches!(login, Login::Profile { .. }) && metadata_for(engine, login).ok().flatten() == Some(identity.stamp)
        && !latched(engine, login, identity.stamp)
}

#[nolog]
fn latch_path(engine: &Engine) -> std::path::PathBuf {
    engine.cfg.path("diagnostics").join("agy-auth-latch.json")
}

#[nolog]
fn latch_path_for(engine: &Engine, login: &Login) -> std::path::PathBuf {
    match login {
        Login::Primary => latch_path(engine),
        Login::Profile { id, .. } => {
            let safe: String = id.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect();
            engine.cfg.path("diagnostics").join(format!("agy-auth-latch-{safe}.json"))
        }
    }
}

/// The latch for this exact credential: its kind, whether it came from an
/// actual sign-in/OAuth prompt, and when it was written.
/// The persisted file (and its modification time) wins over memory.
#[nolog]
fn latch_of(engine: &Engine, login: &Login, stamp: Stamp) -> Option<(Refusal, bool, SystemTime)> {
    let path = latch_path_for(engine, login);
    let persisted = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice::<LatchFile>(&b).ok())
        .and_then(|f| match f {
            LatchFile::Kind { stamp: s, kind, prompted } if s == stamp => Some((kind, prompted)),
            LatchFile::Legacy(s) if s == stamp => Some((Refusal::Refused, false)),
            _ => None,
        });
    if let Some((kind, prompted)) = persisted {
        let at = std::fs::metadata(&path).and_then(|m| m.modified()).unwrap_or_else(|_| SystemTime::now());
        return Some((kind, prompted, at));
    }
    let gate = &engine.providers.agy_auth;
    let memory = match login {
        Login::Primary => *gate.refused.lock().unwrap_or_else(|p| p.into_inner()),
        Login::Profile { id, .. } => gate.profiles.lock().unwrap_or_else(|p| p.into_inner()).get(id).copied(),
    };
    match memory {
        Some((s, kind, prompted, at)) if s == stamp => Some((kind, prompted, at)),
        _ => None,
    }
}

/// The kind of a latch that still holds this credential, if one does.
#[nolog]
fn holding(engine: &Engine, login: &Login, stamp: Stamp) -> Option<Refusal> {
    let (kind, _prompted, at) = latch_of(engine, login, stamp)?;
    let age = at.elapsed().unwrap_or_default();
    if !cfg!(windows) && !crate::rig::active() && !uses_file_token(login) {
        // No verified metadata detector on this platform. Revalidate silently
        // at most every five minutes; never allow the actual command first.
        return (age < CADENCE_RECHECK).then_some(kind);
    }
    if kind == Refusal::Untrusted || kind == Refusal::NotIsolated { return Some(kind); }
    let forced: Option<SystemTime> = *engine.providers.agy_auth.forced.lock().unwrap_or_else(|p| p.into_inner());
    let forced = forced.is_some_and(|t| t > at);
    (!(age >= CADENCE_RECHECK || (forced && age >= FORCED_RECHECK))).then_some(kind)
}

#[nolog]
fn uses_login_status(login: &Login, stamp: Stamp, use_file_token: bool) -> bool {
    !use_file_token && (*login != Login::Primary || unified_primary(stamp))
}

/// Whether an explicit user Refresh may pass through to `preflight_core_with`
/// for an existing non-prompted `Untrusted` latch on this login (where
/// default-held and 30 s cooldown checks run without launching a CLI).
#[nolog]
pub(crate) fn can_user_recheck_untrusted(engine: &Engine, login: &Login) -> bool {
    let Ok(Some(stamp)) = metadata_for(engine, login) else { return false };
    if !uses_login_status(login, stamp, uses_file_token(login)) {
        return false;
    }
    matches!(latch_of(engine, login, stamp), Some((Refusal::Untrusted, false, _)))
}

/// Whether the default Google sign-in has a non-`Refused` hold (`Untrusted` or
/// `NotIsolated`) that prevents `default_identity` from verifying isolation for
/// a secondary profile.
#[nolog]
fn primary_held_for_isolation(engine: &Engine) -> bool {
    let Ok(Some(stamp)) = metadata(engine) else { return false };
    matches!(holding(engine, &PRIMARY, stamp), Some(Refusal::Untrusted | Refusal::NotIsolated))
}

#[nolog]
fn latched(engine: &Engine, login: &Login, stamp: Stamp) -> bool {
    holding(engine, login, stamp).is_some()
}

/// A user asked for a fresh reading: a `Refused` latch at least
/// `FORCED_RECHECK` old may be revalidated by the next silent check, and any
/// cached passing preflight is cleared so the forced read checks live.
#[nolog]
pub fn user_recheck(engine: &Engine) {
    let gate = &engine.providers.agy_auth;
    *gate.forced.lock().unwrap_or_else(|p| p.into_inner()) = Some(SystemTime::now());
    gate.preflight_pass.lock().unwrap_or_else(|p| p.into_inner()).clear();
}

/// Poll only metadata, not the CLI. Used to invalidate cached usage after an
/// external sign-in/sign-out and to release a latch only for a new credential.
#[nolog]
pub fn changed(engine: &Engine) -> bool {
    let Ok(now) = metadata(engine) else { return false };
    let mut prev = engine.providers.agy_auth.observed.lock().unwrap_or_else(|p| p.into_inner());
    let changed = *prev != Some(now);
    *prev = Some(now);
    changed
}

/// Metadata change detector for any Antigravity login (default or registered
/// profile). For profiles, the first observation establishes a baseline without
/// spuriously triggering an immediate forced read on startup.
#[nolog]
pub(crate) fn changed_for(engine: &Engine, login: &Login) -> bool {
    match login {
        Login::Primary => changed(engine),
        Login::Profile { id, .. } => {
            let Ok(now) = metadata_for(engine, login) else { return false };
            let mut map = engine.providers.agy_auth.observed_profiles.lock().unwrap_or_else(|p| p.into_inner());
            let prev = map.insert(id.clone(), now);
            prev.is_some_and(|old| old != now)
        }
    }
}

/// Mark an Antigravity login unhealthy (after a transient admission hold,
/// failed usage/discovery check, or latch) so its next steady recovery wakes
/// waiting agents on that login once.
#[nolog]
pub(crate) fn note_unhealthy(engine: &Engine, login: &Login) {
    let key = login_cache_key(login);
    let mut map = engine.providers.agy_auth.recovery.lock().unwrap_or_else(|p| p.into_inner());
    map.entry(key.to_string()).or_default().unhealthy = true;
}

/// Whether this Antigravity login currently needs a recovery check/wake.
#[nolog]
pub(crate) fn is_unhealthy(engine: &Engine, login: &Login) -> bool {
    let key = login_cache_key(login);
    engine.providers.agy_auth.recovery.lock().unwrap_or_else(|p| p.into_inner())
        .get(key)
        .is_some_and(|s| s.unhealthy)
}

/// Consume at most one recovery wake when `login` returns to healthy.
/// Automatic (`forced == false`) wakes enforce `RECOVERY_WAKE_COOLDOWN` while
/// keeping `unhealthy = true` if suppressed by a recent flap, so the next
/// steady healthy check after the cooldown still wakes waiting agents once.
#[nolog]
pub(crate) fn take_recovery_wake(engine: &Engine, login: &Login, forced: bool) -> bool {
    take_recovery_wake_at(engine, login, std::time::Instant::now(), forced)
}

#[nolog]
fn take_recovery_wake_at(engine: &Engine, login: &Login, now: std::time::Instant, forced: bool) -> bool {
    let key = login_cache_key(login);
    let mut map = engine.providers.agy_auth.recovery.lock().unwrap_or_else(|p| p.into_inner());
    let state = map.entry(key.to_string()).or_default();
    if !state.unhealthy {
        return false;
    }
    if !forced && state.last_wake.is_some_and(|t| now.saturating_duration_since(t) < RECOVERY_WAKE_COOLDOWN) {
        return false;
    }
    state.unhealthy = false;
    state.last_wake = Some(now);
    true
}

/// Record that `login` is now held. Only a transition from not-held to held
/// arms a one-shot wake so agents with waiting mail can emit `REPORT PARKED`;
/// renewing an already-held latch (e.g. on a five-minute recheck or repeat
/// Refresh) leaves the wake unarmed.
#[nolog]
fn note_held_transition(engine: &Engine, login: &Login, already_latched: bool) {
    let key = login_cache_key(login);
    let mut map = engine.providers.agy_auth.recovery.lock().unwrap_or_else(|p| p.into_inner());
    let state = map.entry(key.to_string()).or_default();
    state.unhealthy = true;
    let was_held = state.held || already_latched;
    state.held = true;
    if !was_held {
        state.hold_wake_pending = true;
    }
}

#[nolog]
fn waiting_for(login: &Login) -> crate::accounts::Waiting {
    match login {
        Login::Primary => crate::accounts::Waiting::Native(crate::providers::catalog::GOOGLE.into()),
        Login::Profile { id, .. } => crate::accounts::Waiting::Account(id.clone()),
    }
}

/// Consume the one-shot wake armed when `login` transitioned from not-held to held.
#[nolog]
pub(crate) fn take_hold_wake(engine: &Engine, login: &Login) -> bool {
    let key = login_cache_key(login);
    let mut map = engine.providers.agy_auth.recovery.lock().unwrap_or_else(|p| p.into_inner());
    let Some(state) = map.get_mut(key) else { return false };
    std::mem::take(&mut state.hold_wake_pending)
}

/// If `login` just transitioned from not-held to held, wake its waiting agents
/// once so they pass through `start_turn` and emit `REPORT PARKED` without
/// waiting for new mail or a restart.
#[nolog]
pub(crate) async fn wake_if_newly_held(engine: &std::sync::Arc<Engine>, login: &Login) {
    wake_if_newly_held_except(engine, login, None).await;
}

/// Same as [`wake_if_newly_held`], optionally skipping an actor that already
/// handled `REPORT PARKED` inside its own `start_turn`.
#[nolog]
pub(crate) async fn wake_if_newly_held_except(
    engine: &std::sync::Arc<Engine>,
    login: &Login,
    skip_agent_id: Option<i64>,
) {
    if !take_hold_wake(engine, login) {
        return;
    }
    crate::accounts::wake_waiting_except(engine, waiting_for(login), skip_agent_id).await;
}

/// Non-blocking companion to [`wake_if_newly_held`] for synchronous runtime
/// guards (`agy.rs`, `agy_acp.rs`), called after stopping the offending CLI.
#[nolog]
pub(crate) fn spawn_wake_if_newly_held(engine: &std::sync::Arc<Engine>, login: &Login) {
    if !take_hold_wake(engine, login) {
        return;
    }
    let eng = engine.clone();
    let waiting = waiting_for(login);
    if let Ok(handle) = tokio::runtime::Handle::try_current() {
        handle.spawn(async move {
            crate::accounts::wake_waiting(&eng, waiting).await;
        });
    }
}

#[nolog]
pub fn blocked(engine: &Engine) -> Option<Failure> {
    blocked_for(engine, &Login::Primary)
}

/// Whether a login is known not to run now (metadata only, never the CLI).
#[nolog]
pub fn blocked_for(engine: &Engine, login: &Login) -> Option<Failure> {
    let (failure, already_latched) = match metadata_for(engine, login) {
        Ok(None) => (Some(Failure::SignedOut), false),
        Ok(Some(stamp)) => match holding(engine, login, stamp) {
            Some(Refusal::NotIsolated) => (Some(Failure::NotIsolated), true),
            Some(_) => (Some(Failure::SignedOut), true),
            None => (None, false),
        },
        Err(e) => (Some(e), false),
    };
    if let Some(f) = failure {
        if !f.waits_for_sign_in() {
            note_unhealthy(engine, login);
        }
        if f.is_auth_hold() {
            note_held_transition(engine, login, already_latched);
        }
    }
    if let (Login::Primary, Some(f)) = (login, failure) {
        connected(engine, false, matches!(f, Failure::SignedOut).then_some(true));
    }
    failure
}

#[nolog]
fn connected(engine: &Engine, yes: bool, signed_out: Option<bool>) {
    // A usage refresh can recover before the next discovery pass. Update
    // the value used by placement together with the provider tile.
    let st = engine.providers.state.load();
    if st.agy.connected == yes && st.agy_signed_out == signed_out { return; }
    engine.providers.state.rcu(|old| {
        let mut state = (**old).clone();
        state.agy.connected = yes;
        state.agy_signed_out = signed_out;
        if !yes { state.agy.email = None; state.agy.kind = None; }
        state
    });
    crate::providers::publish(engine);
}

#[nolog]
pub fn refuse(engine: &Engine, stamp: Stamp, kind: Refusal) {
    refuse_for(engine, &Login::Primary, stamp, kind)
}

#[nolog]
pub fn refuse_for(engine: &Engine, login: &Login, stamp: Stamp, kind: Refusal) {
    refuse_with_prompt(engine, login, stamp, kind, false);
}

/// Record an `untrusted` latch triggered by an actual sign-in/OAuth prompt.
/// Writes `kind: "untrusted"` plus `prompted: true` so older versions still
/// honor the hold and manual Refresh will not recheck until credential metadata
/// changes.
#[nolog]
pub fn refuse_prompted_for(engine: &Engine, login: &Login, stamp: Stamp) {
    refuse_with_prompt(engine, login, stamp, Refusal::Untrusted, true);
}

#[nolog]
fn refuse_with_prompt(engine: &Engine, login: &Login, stamp: Stamp, kind: Refusal, prompted: bool) {
    // An old process must not latch a different login that just replaced it.
    if metadata_for(engine, login).ok().flatten() != Some(stamp) { return; }
    let had_latch = latch_of(engine, login, stamp).is_some();
    let gate = &engine.providers.agy_auth;
    gate.preflight_pass.lock().unwrap_or_else(|p| p.into_inner()).remove(login_cache_key(login));
    match login {
        Login::Primary => {
            *gate.refused.lock().unwrap_or_else(|p| p.into_inner()) = Some((stamp, kind, prompted, SystemTime::now()));
            *gate.file_pass.lock().unwrap_or_else(|p| p.into_inner()) = None;
        }
        Login::Profile { id, .. } => {
            super::agy_profiles::forget(engine, id);
            gate.profiles.lock().unwrap_or_else(|p| p.into_inner()).insert(id.clone(), (stamp, kind, prompted, SystemTime::now()));
        }
    }
    // The file contains only last-write metadata and the refusal kind (plus
    // prompted:true on an actual OAuth prompt), never a token, prompt or account name.
    let path = latch_path_for(engine, login);
    if let Some(parent) = path.parent() { let _ = std::fs::create_dir_all(parent); }
    if let Ok(bytes) = serde_json::to_vec(&LatchFile::Kind { stamp, kind, prompted }) {
        if std::fs::write(path, bytes).is_err() { tracing::error!("could not persist AGY auth latch"); }
    }
    note_held_transition(engine, login, had_latch);
    tracing::warn!(
        login = if *login == Login::Primary { "primary" } else { "profile" },
        kind = ?kind,
        prompted,
        "Antigravity auth latch written"
    );
    if *login == Login::Primary {
        record_catalog_identity(engine, stamp, None);
        connected(engine, false, Some(true));
        crate::usage::record_agy_auth_failure(engine, Failure::SignedOut.reading());
    }
}

/// Clear all cached auth state and persisted latch file for one profile id
/// (used when a failed profile import rolls back its temporary folder).
#[nolog]
pub(crate) fn clear_profile_state(engine: &Engine, id: &str) {
    super::agy_profiles::forget(engine, id);
    let login = Login::Profile { id: id.to_string(), home: PathBuf::new() };
    let gate = &engine.providers.agy_auth;
    gate.profiles.lock().unwrap_or_else(|p| p.into_inner()).remove(id);
    gate.preflight_pass.lock().unwrap_or_else(|p| p.into_inner()).remove(id);
    gate.untrusted_rechecked.lock().unwrap_or_else(|p| p.into_inner()).remove(id);
    gate.recovery.lock().unwrap_or_else(|p| p.into_inner()).remove(id);
    gate.observed_profiles.lock().unwrap_or_else(|p| p.into_inner()).remove(id);
    let _ = std::fs::remove_file(latch_path_for(engine, &login));
}

/// Clear a login's latch after its silent check passed.
#[nolog]
fn release(engine: &Engine, login: &Login) {
    let gate = &engine.providers.agy_auth;
    match login {
        Login::Primary => *gate.refused.lock().unwrap_or_else(|p| p.into_inner()) = None,
        Login::Profile { id, .. } => { gate.profiles.lock().unwrap_or_else(|p| p.into_inner()).remove(id); }
    }
    gate.untrusted_rechecked.lock().unwrap_or_else(|p| p.into_inner()).remove(login_cache_key(login));
    {
        let mut map = gate.recovery.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(state) = map.get_mut(login_cache_key(login)) {
            state.held = false;
            state.hold_wake_pending = false;
        }
    }
    let _ = std::fs::remove_file(latch_path_for(engine, login));
}

/// The silent check's success reply. Measured on AGY 1.3.5 signed in
/// (2026-10-14): exit 0, stdout `Already authenticated as <account>` and a
/// newline, empty stderr. Empty output is accepted too. Any other output is
/// not a reply this guard knows, so it never authorizes a launch.
#[nolog]
fn check_passed(output: &Output) -> bool {
    if !output.status.success() || !output.stderr.iter().all(u8::is_ascii_whitespace) { return false; }
    let text = String::from_utf8_lossy(&output.stdout);
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    match (lines.next(), lines.next()) {
        (None, _) => true,
        (Some(line), None) => line.starts_with("Already authenticated as "),
        _ => false,
    }
}

/// The account a passing silent check names (`Already authenticated as <x>`);
/// None for the empty reply, or any reply the guard does not accept.
#[nolog]
fn check_identity(output: &Output) -> Option<String> {
    if !check_passed(output) { return None; }
    let text = String::from_utf8_lossy(&output.stdout);
    text.lines().map(str::trim).find_map(|l| l.strip_prefix("Already authenticated as "))
        .map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

/// Whether two check replies name the same account (case-insensitive).
#[nolog]
fn same_account(a: &str, b: &str) -> bool {
    a.trim().eq_ignore_ascii_case(b.trim())
}

#[nolog]
fn auth_error_text(bytes: &[u8]) -> Option<String> {
    let raw = String::from_utf8_lossy(bytes);
    if raw.trim_start().starts_with('{') {
        let v = serde_json::from_str::<Value>(&raw).ok()?;
        let r = v.get("result").unwrap_or(&v);
        if r["status"] != "ERROR" && r["is_error"] != true {
            return None;
        }
        Some(r["error"].as_str().unwrap_or("").to_owned())
    } else {
        Some(raw.into_owned())
    }
}

/// Measured interactive OAuth/sign-in start markers from `agy.exe 1.6.7` and
/// `tools/rig/fakecli/src/agy.rs`. Shared by `interactive_oauth_prompt`,
/// `auth_prompt`, and `login_status_prompt` so they cannot drift apart.
const INTERACTIVE_OAUTH_MARKERS: &[&str] = &[
    "starting oauth",
    "starting unified google sign-in",
    "opening your browser to sign in",
    "opening browser for google sign-in",
    "opening browser for acp sign-in",
    "opening browser to authenticate",
    "visit the url",
    "open the following url",
    "open this url in a browser",
    "open this url in your local browser",
    "paste the authorization code",
    "enter the authorization code",
    "enter authorization code",
    "enter the code",
    "accounts.google.com/o/oauth",
    "oauth2/auth",
    "oauth2/v2/auth",
    "waiting for authentication",
    "waiting for you to sign in in your browser",
];

/// Plain non-interactive auth error wording that stops a command immediately
/// without by itself proving an interactive OAuth sign-in started.
const PLAIN_AUTH_ERROR_MARKERS: &[&str] = &[
    "authentication required",
    "not authenticated",
    "please sign in",
    "please log in",
];

#[nolog]
fn has_interactive_oauth_marker(lower: &str) -> bool {
    INTERACTIVE_OAUTH_MARKERS.iter().any(|p| lower.contains(p))
}

/// Whether CLI output shows an interactive OAuth/sign-in flow actually
/// starting (as opposed to a plain error line such as "please sign in" or
/// "authentication required"). Only these set `prompted: true`.
#[nolog]
pub fn interactive_oauth_prompt(bytes: &[u8]) -> bool {
    let Some(text) = auth_error_text(bytes) else { return false };
    has_interactive_oauth_marker(&text.to_lowercase())
}

/// Defense in depth only: OAuth may start BEFORE the CLI prints its prompt.
/// Ignore ordinary model JSON; inspect only actual error results or plain CLI
/// output, so an assistant discussing authentication is not a sign-out signal.
#[nolog]
pub fn auth_prompt(bytes: &[u8]) -> bool {
    let Some(text) = auth_error_text(bytes) else { return false };
    let lower = text.to_lowercase();
    has_interactive_oauth_marker(&lower)
        || PLAIN_AUTH_ERROR_MARKERS.iter().any(|p| lower.contains(p))
}

/// Record an auth stop observed on a secondary or runtime command (`agy models`,
/// `/usage`, `agy acp`, `agy -p=`).
/// - Actual interactive OAuth starts write `kind: "untrusted", prompted: true`.
/// - Plain auth text ("please sign in", "authentication required", etc.) on a
///   login verified by `agy login --status` invalidates the cached passing
///   check and marks the login unhealthy so the next status check decides
///   authoritatively instead of writing `prompted: true`.
/// - On logins without `agy login --status`, plain auth text writes `Refused`
///   (rechecked on the five-minute cadence) instead of `prompted: true`.
#[nolog]
fn record_command_auth_stop(engine: &Engine, login: &Login, stamp: Stamp, interactive_prompt: bool) -> Failure {
    if interactive_prompt {
        refuse_prompted_for(engine, login, stamp);
        return Failure::SignedOut;
    }
    engine.providers.agy_auth.preflight_pass.lock().unwrap_or_else(|p| p.into_inner()).remove(login_cache_key(login));
    if uses_login_status(login, stamp, uses_file_token(login)) {
        note_unhealthy(engine, login);
        Failure::Unavailable
    } else {
        refuse_for(engine, login, stamp, Refusal::Refused);
        Failure::SignedOut
    }
}

/// Runtime output/error handler for `agy -p=` and `agy acp`: stops the process
/// as before, sets `prompted: true` only for real interactive OAuth starts,
/// and otherwise drops the cached pass for `agy login --status` logins (or
/// writes `Refused` where `agy login --status` is not used).
#[nolog]
pub fn handle_runtime_auth_output(engine: &Engine, login: &Login, stamp: Stamp, bytes: &[u8]) -> Failure {
    record_command_auth_stop(engine, login, stamp, interactive_oauth_prompt(bytes))
}

#[nolog]
pub fn configure(cmd: &mut Command) {
    cmd.env("AGY_CLI_DISABLE_AUTO_UPDATE", "true")
        .env_remove("AGY_CLI_CDE_AUTH_ACTION")
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    crate::winproc::no_window(cmd);
    crate::winproc::own_group(cmd);
}

#[derive(Debug, Clone, Copy)]
enum CaptureFailure {
    InteractivePrompt,
    AuthText,
    Other(Failure),
}

impl CaptureFailure {
    #[nolog]
    fn into_failure(self) -> Failure {
        match self {
            Self::InteractivePrompt | Self::AuthText => Failure::SignedOut,
            Self::Other(f) => f,
        }
    }
}

#[nolog]
fn capture(cmd: Command, timeout: Duration) -> BoxFuture<'static, Result<Output, Failure>> {
    Box::pin(async move { capture_inner(cmd, timeout, auth_prompt).await.map_err(CaptureFailure::into_failure) })
}

/// `capture` with its own prompt test (the file validation's `agy models`
/// prints a known signed-out line that the generic test reads as a prompt).
#[nolog]
fn capture_with(cmd: Command, timeout: Duration, prompt: fn(&[u8]) -> bool) -> BoxFuture<'static, Result<Output, Failure>> {
    Box::pin(async move { capture_inner(cmd, timeout, prompt).await.map_err(CaptureFailure::into_failure) })
}

#[nolog]
fn capture_raw(cmd: Command, timeout: Duration, prompt: fn(&[u8]) -> bool) -> BoxFuture<'static, Result<Output, CaptureFailure>> {
    Box::pin(capture_inner(cmd, timeout, prompt))
}

/// Only fixed stage names and failure classes; never process output or OS
/// error strings, which may contain paths or credential material.
#[nolog]
fn check_failure(stage: &'static str, failure: Failure) -> Failure {
    tracing::warn!(stage, reason = ?failure, "Antigravity guarded check failed");
    failure
}

#[nolog]
async fn capture_inner(mut cmd: Command, timeout: Duration, prompt: fn(&[u8]) -> bool) -> Result<Output, CaptureFailure> {
    let mut child = cmd.spawn().map_err(|_| CaptureFailure::Other(check_failure("spawn", Failure::Unavailable)))?;
    let job = crate::winproc::child_job(&child);
    drop(child.stdin.take());
    let stdout = child.stdout.take().ok_or_else(|| CaptureFailure::Other(check_failure("stdout_pipe", Failure::Unavailable)))?;
    let stderr = child.stderr.take().ok_or_else(|| CaptureFailure::Other(check_failure("stderr_pipe", Failure::Unavailable)))?;
    async fn read(mut stream: impl tokio::io::AsyncRead + Unpin, stage: &'static str, prompt: fn(&[u8]) -> bool) -> Result<Vec<u8>, CaptureFailure> {
        let mut all = Vec::new();
        let mut buf = vec![0u8; 4096];
        loop {
            let n = stream.read(&mut buf).await.map_err(|_| CaptureFailure::Other(check_failure(stage, Failure::Unavailable)))?;
            if n == 0 { return Ok(all); }
            all.extend_from_slice(&buf[..n]);
            // Scan each line (including an unfinished prompt with no newline).
            // Once any line triggers `prompt`, judge ALL output read so far so
            // a plain first line followed by an OAuth URL still counts as prompted.
            if all.split(|b| *b == b'\n').any(prompt) {
                return Err(if all.split(|b| *b == b'\n').any(interactive_oauth_prompt) {
                    CaptureFailure::InteractivePrompt
                } else {
                    CaptureFailure::AuthText
                });
            }
            if all.len() > 4 * 1024 * 1024 { return Err(CaptureFailure::Other(Failure::OutputLimit)); }
        }
    }
    let result = tokio::time::timeout(timeout, async {
        let (stdout, stderr, status) = tokio::try_join!(read(stdout, "stdout_read", prompt), read(stderr, "stderr_read", prompt), async {
            child.wait().await.map_err(|_| CaptureFailure::Other(check_failure("wait_exit", Failure::Unavailable)))
        })?;
        Ok(Output { status, stdout, stderr })
    }).await.unwrap_or_else(|_| Err(CaptureFailure::Other(check_failure("capture_timeout", Failure::Timeout))));
    if result.is_err() {
        if let Some(job) = &job { job.terminate(); }
        let _ = child.kill().await;
        let _ = child.wait().await;
    }
    result
}

/// The installed version for Settings → Harnesses: `agy --version`, the one
/// AGY launch that is NOT preceded by the silent check, so a signed-out or
/// latched install still shows its version. Measured on AGY 1.3.5
/// (2026-10-14): exit 0 in 94 ms, stdout `1.3.5`, no CLI log written (no
/// language model server or auth stack started), credential untouched. It is still
/// bounded, windowless, updater-disabled and watched for an auth prompt.
#[nolog]
pub fn version(exe: &Path) -> BoxFuture<'static, Option<String>> {
    let mut cmd = Command::new(exe);
    cmd.arg("--version");
    configure(&mut cmd);
    Box::pin(async move {
        capture(cmd, Duration::from_secs(8)).await.ok()
            .filter(|o| o.status.success())
            .and_then(|o| version_line(&o.stdout))
    })
}

#[nolog]
fn login_cache_key(login: &Login) -> &str {
    match login {
        Login::Primary => "",
        Login::Profile { id, .. } => id.as_str(),
    }
}

#[nolog]
fn version_key(exe: &Path) -> Option<VersionKey> {
    let m = std::fs::metadata(exe).ok()?;
    let mtime_nanos = m.modified().ok()
        .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    Some(VersionKey { path: exe.to_path_buf(), mtime_nanos, len: m.len() })
}

/// Cached `agy --version`, keyed by binary path, modification time and size.
#[nolog]
pub fn version_cached<'a>(engine: &'a Engine, exe: &'a Path) -> BoxFuture<'a, Option<String>> {
    version_cached_with(engine, exe, version)
}

#[nolog]
fn version_cached_with<'a, F>(engine: &'a Engine, exe: &'a Path, read: F) -> BoxFuture<'a, Option<String>>
where F: FnOnce(&Path) -> BoxFuture<'static, Option<String>> + Send + 'a {
    Box::pin(async move {
        let key = version_key(exe);
        if let Some(ref k) = key {
            if let Some(cached) = engine.providers.agy_auth.version_cache.lock().unwrap_or_else(|p| p.into_inner()).get(k).cloned() {
                return Some(cached);
            }
        }
        if held(engine).is_some() { return None; }
        let ver = read(exe).await?;
        if let Some(k) = key.or_else(|| version_key(exe)) {
            let mut cache = engine.providers.agy_auth.version_cache.lock().unwrap_or_else(|p| p.into_inner());
            if cache.len() >= 16 { cache.clear(); }
            cache.insert(k, ver.clone());
        }
        Some(ver)
    })
}

/// One short line starting with a digit, as AGY prints it; anything else is
/// not a version and is never shown as one.
#[nolog]
fn version_line(stdout: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(stdout);
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    let line = lines.next()?;
    (lines.next().is_none() && line.len() <= 80 && line.starts_with(|c: char| c.is_ascii_digit()))
        .then(|| line.to_string())
}

/// The default sign-in, for the wrappers that keep its callers unchanged.
static PRIMARY: Login = Login::Primary;

#[nolog]
pub fn preflight<'a>(engine: &'a Engine, exe: &'a Path) -> BoxFuture<'a, Result<Stamp, Failure>> {
    preflight_for(engine, exe, &PRIMARY)
}

#[nolog]
pub fn preflight_for<'a>(engine: &'a Engine, exe: &'a Path, login: &'a Login) -> BoxFuture<'a, Result<Stamp, Failure>> {
    // A concrete async state propagates through ensure_agy/start_turn and the
    // actor's select branches. Keep this boundary heap-owned and type-erased:
    // otherwise its nested pipe readers multiply the debug actor stack frame.
    Box::pin(async move { identified_preflight(engine, exe, login).await.map(|(stamp, _)| stamp) })
}

#[nolog]
fn identified_preflight<'a>(engine: &'a Engine, exe: &'a Path, login: &'a Login) -> BoxFuture<'a, Result<(Stamp, Option<String>), Failure>> {
    Box::pin(preflight_inner(engine, exe, login, false))
}

/// Explicit user Refresh on the default Antigravity sign-in: invalidates the
/// passing cache and permits one rate-limited read-only `agy login --status`
/// check against a non-prompted `Untrusted` latch (never on legacy no-arg CDE
/// or Linux file-token `agy models`, and never on a `prompted: true` latch).
#[nolog]
pub fn user_preflight<'a>(engine: &'a Engine, exe: &'a Path) -> BoxFuture<'a, Result<(Stamp, Option<String>), Failure>> {
    user_recheck(engine);
    Box::pin(preflight_inner(engine, exe, &PRIMARY, true))
}

/// Explicit user Refresh for a named Antigravity login (used by Usage Refresh).
#[nolog]
pub fn user_preflight_for<'a>(engine: &'a Engine, exe: &'a Path, login: &'a Login) -> BoxFuture<'a, Result<Stamp, Failure>> {
    user_recheck(engine);
    Box::pin(async move { preflight_inner(engine, exe, login, true).await.map(|(stamp, _)| stamp) })
}

/// Explicit user Refresh for a secondary Antigravity profile's identity check.
#[nolog]
pub fn user_identity_for<'a>(engine: &'a Engine, exe: &'a Path, login: &'a Login) -> BoxFuture<'a, Result<Option<String>, Failure>> {
    user_recheck(engine);
    Box::pin(async move { preflight_inner(engine, exe, login, true).await.map(|(_, who)| who) })
}

/// Agent admission/launch only: retry one inconclusive check, not a known
/// refusal. Each attempt reacquires the guard and reads current metadata.
/// The sleep holds neither the guard's mutex nor a database transaction.
#[nolog]
pub fn launch_preflight_for<'a>(engine: &'a Engine, exe: &'a Path, login: &'a Login) -> BoxFuture<'a, Result<Stamp, Failure>> {
    Box::pin(retry_launch(|| preflight_for(engine, exe, login)))
}

#[nolog]
async fn retry_launch<C, F>(mut check: C) -> Result<Stamp, Failure>
where C: FnMut() -> F, F: std::future::Future<Output = Result<Stamp, Failure>> {
    let first = check().await;
    if let Err(failure) = first {
        if failure.transient() {
            tracing::warn!(reason = ?failure, attempt = 1, retry_ms = 500,
                "Antigravity launch check inconclusive; retrying once");
            tokio::time::sleep(Duration::from_millis(500)).await;
            return check().await;
        }
    }
    first
}

/// Who a login is signed in as, by the same guarded silent check a launch
/// runs (the identity read of a registered account). Never logged: the
/// answer names an account.
#[nolog]
pub fn identity_for<'a>(engine: &'a Engine, exe: &'a Path, login: &'a Login) -> BoxFuture<'a, Result<Option<String>, Failure>> {
    Box::pin(async move { identified_preflight(engine, exe, login).await.map(|(_, who)| who) })
}

/// The silent check's command for a login. IMPORTANT: no args. With any args
/// AGY skips CDE_AUTH_ACTION entirely.
#[nolog]
fn check_command(exe: &Path, login: &Login) -> Command {
    let mut cmd = Command::new(exe);
    configure(&mut cmd);
    cmd.env("AGY_CLI_CDE_AUTH_ACTION", "check");
    for (k, _) in std::env::vars() {
        if matches!(
            k.to_ascii_uppercase().as_str(),
            "GEMINI_API_KEY" | "GOOGLE_API_KEY" | "GOOGLE_GEMINI_BASE_URL" | "AGY_ADC_AUTH" | "JETSKI_OAUTH_TOKEN" | "GOOGLE_APPLICATION_CREDENTIALS"
        ) {
            cmd.env_remove(&k);
        }
    }
    login.apply(&mut cmd);
    cmd
}

/// Named status for unified Windows credentials and isolated profiles (and as
/// fallback for file-token default identity comparison): `AGY_CLI_CDE_AUTH_ACTION=check`
/// exits 1 on isolated 1.5.30 profiles (measured 2026-12-14), while `login --status`
/// validates the isolated file token and prints the signed-in account.
#[nolog]
fn login_status_command(exe: &Path, login: &Login) -> Command {
    if let Login::Profile { home, .. } = login {
        if home.is_dir() {
            ensure_profile_dirs(home);
        }
    }
    let mut cmd = Command::new(exe);
    configure(&mut cmd);
    cmd.args(["login", "--status"]);
    for (k, _) in std::env::vars() {
        if matches!(
            k.to_ascii_uppercase().as_str(),
            "GEMINI_API_KEY" | "GOOGLE_API_KEY" | "GOOGLE_GEMINI_BASE_URL" | "AGY_ADC_AUTH" | "JETSKI_OAUTH_TOKEN" | "GOOGLE_APPLICATION_CREDENTIALS"
        ) {
            cmd.env_remove(&k);
        }
    }
    login.apply(&mut cmd);
    cmd
}

/// Interactive OAuth prompt detector for `agy login --status`: kills any
/// unexpected OAuth prompt immediately using the shared `INTERACTIVE_OAUTH_MARKERS`
/// list, while allowing clean status lines like `"Not authenticated"` or
/// `"Not signed in"` to reach `login_status_verdict`.
#[nolog]
fn login_status_prompt(line: &[u8]) -> bool {
    let lower = String::from_utf8_lossy(line).to_lowercase();
    has_interactive_oauth_marker(&lower)
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum LoginStatus {
    Authenticated(String),
    SignedOut,
    Unavailable,
    Untrusted,
    Prompted,
}

/// Measured transient network, DNS, TLS and upstream verification errors
/// returned by `agy login --status` on non-zero exit (checked only after
/// sign-in prompts, signed-out lines and `failed to load saved credentials`).
#[nolog]
fn login_status_unavailable_line(l: &str) -> bool {
    let low = l.to_ascii_lowercase();
    [
        "could not verify saved credentials:",
        "dial tcp",
        "proxyconnect tcp",
        "no such host",
        "tls: failed to verify certificate",
        "x509:",
        "certificate has expired or is not yet valid",
        "certificate signed by unknown authority",
        "connectex:",
        "wsarecv",
        "wsasend",
        "i/o timeout",
        "context deadline exceeded",
        "connection refused",
        "connection reset",
        "connection was aborted",
        "oauth2: \"temporarily_unavailable\"",
        "oauth2: \"server_error\"",
        "oauth2: \"rate_limit_exceeded\"",
        "bad gateway",
    ]
    .iter()
    .any(|p| low.contains(p))
}

#[nolog]
fn extract_emails(text: &str) -> Vec<String> {
    let mut seen = Vec::new();
    for raw in text.split_whitespace() {
        let token = raw.trim_matches(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '@' | '.' | '_' | '-' | '+' | '%'));
        let Some((local, domain)) = token.split_once('@') else { continue };
        if local.is_empty() || domain.is_empty() || domain.contains('@') {
            continue;
        }
        let parts: Vec<&str> = domain.split('.').collect();
        if parts.len() < 2 || parts.iter().any(|p| p.is_empty()) || parts.last().is_none_or(|tld| tld.len() < 2 || !tld.chars().all(|c| c.is_ascii_alphabetic())) {
            continue;
        }
        let normalized = token.to_ascii_lowercase();
        if !seen.contains(&normalized) {
            seen.push(normalized);
        }
    }
    seen
}

#[nolog]
fn login_status_verdict(output: &Output) -> LoginStatus {
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let combined: Vec<&str> = stdout.lines().chain(stderr.lines()).map(str::trim).filter(|l| !l.is_empty()).collect();
    if combined.iter().any(|l| login_status_prompt(l.as_bytes())) {
        return LoginStatus::Prompted;
    }
    let signed_out_line = |l: &str| {
        let low = l.to_ascii_lowercase();
        [
            "not signed in",
            "not logged in",
            "not authenticated",
            "signed out",
            "logged out",
            "no active session",
            "no credentials",
            "saved credentials are expired or revoked",
            "unrecognized saved credential format",
        ]
            .iter()
            .any(|p| low.contains(p))
    };
    let account_line = |l: &str| {
        let low = l.to_ascii_lowercase();
        !signed_out_line(l)
            && ["authenticated", "signed in", "logged in", "account", "email", "user"]
                .iter()
                .any(|p| low.contains(p))
    };
    if !output.status.success() {
        if combined.is_empty() || combined.iter().any(|l| signed_out_line(l)) {
            return LoginStatus::SignedOut;
        }
        if combined.iter().any(|l| l.to_ascii_lowercase().contains("failed to load saved credentials")) {
            return LoginStatus::Untrusted;
        }
        if combined.iter().any(|l| login_status_unavailable_line(l)) {
            return LoginStatus::Unavailable;
        }
        return LoginStatus::Untrusted;
    }
    if combined.iter().any(|l| signed_out_line(l)) && !combined.iter().any(|l| account_line(l) && !extract_emails(l).is_empty()) {
        return LoginStatus::SignedOut;
    }
    let mut preferred = Vec::new();
    for l in &combined {
        if account_line(l) {
            for e in extract_emails(l) {
                if !preferred.contains(&e) {
                    preferred.push(e);
                }
            }
        }
    }
    let emails = if !preferred.is_empty() {
        preferred
    } else {
        let mut all = Vec::new();
        for l in &combined {
            for e in extract_emails(l) {
                if !all.contains(&e) {
                    all.push(e);
                }
            }
        }
        all
    };
    if emails.len() == 1 {
        LoginStatus::Authenticated(emails.into_iter().next().unwrap())
    } else {
        LoginStatus::Untrusted
    }
}

/// How long a passing file-token validation is reused for the same stamp.
const FILE_PASS_TTL: Duration = Duration::from_secs(60);
/// The name a file sign-in's catalog identity is keyed by: `agy models`
/// names no account, and a constant keeps the catalog and warm processes
/// stable across hourly refreshes (a different account needs a restart).
const FILE_PRINCIPAL: &str = "antigravity file sign-in";

/// What `agy models` says about a file sign-in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Verdict { Pass, SignedOut, Untrusted }

/// Measured on AGY 1.5.9 (2026-11-16, Linux container): signed in, exit 0,
/// the "Fetching available models..." banner and `<id>` TAB `<label>` rows;
/// signed out, exit 0, the banner and "Error: Please sign in to view available
/// models. Launch the CLI without arguments to sign in." (no OAuth started).
/// Only those two shapes are known; anything else is untrusted.
#[nolog]
fn models_verdict(output: &Output) -> Verdict {
    const BANNER: &str = "Fetching available models...";
    if !output.status.success() { return Verdict::Untrusted; }
    let lines = |b: &[u8]| String::from_utf8_lossy(b).lines().map(str::trim).filter(|l| !l.is_empty() && *l != BANNER)
        .map(str::to_string).collect::<Vec<_>>();
    let (out, err) = (lines(&output.stdout), lines(&output.stderr));
    let all: Vec<&String> = out.iter().chain(err.iter()).collect();
    if all.len() == 1 && all[0] == MODELS_SIGNED_OUT { return Verdict::SignedOut; }
    let row = |l: &String| l.split_once('\t').is_some_and(|(id, label)| !id.is_empty() && !id.contains(' ') && !label.trim().is_empty());
    if err.is_empty() && !out.is_empty() && out.iter().all(row) { Verdict::Pass } else { Verdict::Untrusted }
}

/// AGY 1.5.9's measured signed-out reply line of `agy models`.
const MODELS_SIGNED_OUT: &str = "Error: Please sign in to view available models. Launch the CLI without arguments to sign in.";

/// The prompt test of the file validation: the generic one, except the
/// measured signed-out line (complete, or still arriving), which
/// `models_verdict` reads as a clean refusal. Anything more is a prompt.
#[nolog]
fn models_prompt(line: &[u8]) -> bool {
    let text = String::from_utf8_lossy(line);
    let t = text.trim();
    if t.starts_with("Error:") && MODELS_SIGNED_OUT.starts_with(t) { return false; }
    auth_prompt(line)
}

/// The validation command for a file sign-in: `agy models`, from the probe
/// folder, never on an API key.
#[nolog]
fn models_check_command(engine: &Engine, exe: &Path, login: &Login) -> Command {
    let dir = engine.cfg.path("diagnostics").join("agy-probe");
    let _ = std::fs::create_dir_all(&dir);
    let mut cmd = Command::new(exe);
    configure(&mut cmd);
    cmd.arg("models").current_dir(dir);
    for key in ["GEMINI_API_KEY", "GOOGLE_API_KEY", "GOOGLE_GEMINI_BASE_URL", "AGY_ADC_AUTH"] { cmd.env_remove(key); }
    login.apply(&mut cmd);
    cmd
}

/// Whether a passing file validation for this stamp is still fresh.
#[nolog]
fn file_pass_fresh(engine: &Engine, stamp: Stamp) -> bool {
    pass_fresh(*engine.providers.agy_auth.file_pass.lock().unwrap_or_else(|p| p.into_inner()), stamp, std::time::Instant::now())
}

#[nolog]
fn pass_fresh(cached: Option<(Stamp, std::time::Instant)>, stamp: Stamp, now: std::time::Instant) -> bool {
    cached.is_some_and(|(s, at)| s == stamp && now.saturating_duration_since(at) < FILE_PASS_TTL)
}

/// A file sign-in (see [`uses_file_token`]): `agy models` instead of the
/// silent check, with the same lock, latches and metadata edges.
#[nolog]
async fn file_preflight(engine: &Engine, exe: &Path, login: &Login, stamp: Stamp) -> Result<(Stamp, Option<String>), Failure> {
    let who = Some(FILE_PRINCIPAL.to_string());
    if !file_pass_fresh(engine, stamp) {
        let output = capture_raw(models_check_command(engine, exe, login), Duration::from_secs(20), models_prompt).await;
        match output.as_ref().map(models_verdict) {
            Ok(Verdict::Pass) => {}
            // The measured signed-out reply: safe to ask again silently later.
            Ok(Verdict::SignedOut) => { refuse_for(engine, login, stamp, Refusal::Refused); return Err(Failure::SignedOut) }
            // An unknown non-prompt reply records untrusted without prompted.
            Ok(Verdict::Untrusted) => { refuse_for(engine, login, stamp, Refusal::Untrusted); return Err(Failure::SignedOut) }
            // Only an actual interactive OAuth start records prompted:true.
            Err(CaptureFailure::InteractivePrompt) => { refuse_prompted_for(engine, login, stamp); return Err(Failure::SignedOut) }
            Err(CaptureFailure::AuthText) => { refuse_for(engine, login, stamp, Refusal::Refused); return Err(Failure::SignedOut) }
            Err(CaptureFailure::Other(e)) => return Err(*e),
        }
        if metadata_for(engine, login).map_err(|e| check_failure("metadata_after_check", e))? != Some(stamp) {
            return Err(check_failure("metadata_changed_during_check", Failure::Unavailable));
        }
        *engine.providers.agy_auth.file_pass.lock().unwrap_or_else(|p| p.into_inner()) = Some((stamp, std::time::Instant::now()));
    }
    release(engine, login);
    record_catalog_identity(engine, stamp, who.as_deref());
    connected(engine, true, Some(false));
    Ok((stamp, who))
}

#[nolog]
async fn preflight_inner(engine: &Engine, exe: &Path, login: &Login, allow_untrusted_recheck: bool) -> Result<(Stamp, Option<String>), Failure> {
    preflight_core_with(engine, exe, login, uses_file_token(login), allow_untrusted_recheck, |cmd, prompt| capture_with(cmd, Duration::from_secs(8), prompt)).await
}

#[cfg(test)]
#[nolog]
async fn preflight_inner_with<R>(engine: &Engine, exe: &Path, login: &Login, use_file_token: bool, run_check: R) -> Result<(Stamp, Option<String>), Failure>
where R: FnMut(Command, fn(&[u8]) -> bool) -> BoxFuture<'static, Result<Output, Failure>> {
    preflight_core_with(engine, exe, login, use_file_token, false, run_check).await
}

#[nolog]
async fn preflight_core_with<R>(engine: &Engine, exe: &Path, login: &Login, use_file_token: bool, allow_untrusted_recheck: bool, mut run_check: R) -> Result<(Stamp, Option<String>), Failure>
where R: FnMut(Command, fn(&[u8]) -> bool) -> BoxFuture<'static, Result<Output, Failure>> {
    let _check = engine.providers.agy_auth.check.lock().await;
    if let Some(e) = held(engine) { return Err(e); }
    if *login != Login::Primary {
        let ver = version_cached(engine, exe).await;
        if !multi_account_supported(ver.as_deref()) {
            return Err(Failure::UnsupportedVersion);
        }
    }
    let stamp = match metadata_for(engine, login) {
        Ok(Some(s)) => s,
        Ok(None) => {
            note_held_transition(engine, login, false);
            if *login == Login::Primary {
                record_catalog_identity(engine, Stamp(0), None);
                connected(engine, false, Some(true));
            }
            return Err(Failure::SignedOut);
        }
        Err(e) if e.waits_for_sign_in() => return Err(e),
        Err(e) => return Err(check_failure("metadata_before_check", e)),
    };
    let mut rechecking_untrusted: Option<SystemTime> = None;
    if let Some(kind) = holding(engine, login, stamp) {
        if kind == Refusal::Untrusted && allow_untrusted_recheck && uses_login_status(login, stamp, use_file_token) {
            if let Some((Refusal::Untrusted, false, latch_at)) = latch_of(engine, login, stamp) {
                if *login != Login::Primary && primary_held_for_isolation(engine) {
                    return Err(Failure::DefaultHeld);
                }
                let key = login_cache_key(login);
                let cooled = {
                    let mut map = engine.providers.agy_auth.untrusted_rechecked.lock().unwrap_or_else(|p| p.into_inner());
                    let ready = map.get(key).is_none_or(|t| t.elapsed() >= FORCED_RECHECK);
                    if ready {
                        map.insert(key.to_string(), std::time::Instant::now());
                    }
                    ready
                };
                if cooled {
                    rechecking_untrusted = Some(latch_at);
                } else {
                    return Err(Failure::Cooldown);
                }
            } else {
                return Err(Failure::SignedOut);
            }
        } else {
            return Err(if kind == Refusal::NotIsolated { Failure::NotIsolated } else { Failure::SignedOut });
        }
    }
    if use_file_token { return file_preflight(engine, exe, login, stamp).await; }
    let primary_stamp = if *login == Login::Primary {
        Some(stamp)
    } else {
        metadata(engine).ok().flatten()
    };
    let cached_who = {
        let cache = engine.providers.agy_auth.preflight_pass.lock().unwrap_or_else(|p| p.into_inner());
        cache.get(login_cache_key(login)).and_then(|p| {
            let ttl = if stamp == Stamp(0) { FILE_PASS_TTL } else { PREFLIGHT_PASS_TTL };
            (p.exe == exe && p.stamp == stamp && p.primary_stamp == primary_stamp && p.at.elapsed() < ttl)
                .then(|| p.who.clone())
        })
    };
    if let Some(who) = cached_who {
        release(engine, login);
        if *login == Login::Primary {
            record_catalog_identity(engine, stamp, who.as_deref());
            connected(engine, true, Some(false));
        } else if let Some(identity) = catalog_identity_of(stamp, who.as_deref()) {
            super::agy_profiles::verified(engine, login, identity);
        }
        return Ok((stamp, who));
    }
    if *login != Login::Primary || unified_primary(stamp) {
        let result = run_check(login_status_command(exe, login), login_status_prompt).await;
        return match result {
            Ok(output) => match login_status_verdict(&output) {
                LoginStatus::Authenticated(me) => {
                    if metadata_for(engine, login).map_err(|e| check_failure("metadata_after_check", e))? != Some(stamp) {
                        return Err(check_failure("metadata_changed_during_check", Failure::Unavailable));
                    }
                    if cfg!(windows) {
                        match rechecking_untrusted {
                            None if latched(engine, login, stamp) => return Err(Failure::SignedOut),
                            Some(orig_at) => {
                                if let Some((k, prompted, cur_at)) = latch_of(engine, login, stamp) {
                                    if k != Refusal::Untrusted || prompted || cur_at > orig_at {
                                        return Err(if k == Refusal::NotIsolated { Failure::NotIsolated } else { Failure::SignedOut });
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                    if *login != Login::Primary {
                        match default_identity(engine, exe).await {
                            Ok(Some(d)) if same_account(&d, &me) => {
                                refuse_for(engine, login, stamp, Refusal::NotIsolated);
                                return Err(Failure::NotIsolated);
                            }
                            Ok(_) => {}
                            Err(Failure::DefaultHeld) => {
                                note_held_transition(engine, login, false);
                                return Err(Failure::DefaultHeld);
                            }
                            Err(e) => return Err(check_failure("default_identity_check", e)),
                        }
                    }
                    let primary_after = if *login == Login::Primary { Some(stamp) } else { metadata(engine).ok().flatten() };
                    engine.providers.agy_auth.preflight_pass.lock().unwrap_or_else(|p| p.into_inner()).insert(
                        login_cache_key(login).to_string(),
                        PreflightPass { exe: exe.to_path_buf(), stamp, primary_stamp: primary_after, who: Some(me.clone()), at: std::time::Instant::now() },
                    );
                    release(engine, login);
                    if *login == Login::Primary {
                        record_catalog_identity(engine, stamp, Some(&me));
                        connected(engine, true, Some(false));
                    } else if let Some(identity) = catalog_identity_of(stamp, Some(&me)) {
                        super::agy_profiles::verified(engine, login, identity);
                    }
                    Ok((stamp, Some(me)))
                }
                LoginStatus::SignedOut => {
                    refuse_for(engine, login, stamp, Refusal::Refused);
                    Err(Failure::SignedOut)
                }
                LoginStatus::Unavailable => {
                    Err(check_failure("login_status_unavailable", Failure::Unavailable))
                }
                LoginStatus::Untrusted => {
                    refuse_for(engine, login, stamp, Refusal::Untrusted);
                    Err(Failure::SignedOut)
                }
                LoginStatus::Prompted => {
                    refuse_prompted_for(engine, login, stamp);
                    Err(Failure::SignedOut)
                }
            },
            Err(Failure::SignedOut) => {
                refuse_prompted_for(engine, login, stamp);
                Err(Failure::SignedOut)
            }
            Err(e) => Err(e),
        };
    }
    let result = run_check(check_command(exe, login), auth_prompt).await;
    match result {
        Ok(output) if check_passed(&output) => {
            // A credential changed while checking: don't authorize the old result.
            if metadata_for(engine, login).map_err(|e| check_failure("metadata_after_check", e))? != Some(stamp) {
                return Err(check_failure("metadata_changed_during_check", Failure::Unavailable));
            }
            if cfg!(windows) && latched(engine, login, stamp) { return Err(Failure::SignedOut); }
            let who = check_identity(&output);
            engine.providers.agy_auth.preflight_pass.lock().unwrap_or_else(|p| p.into_inner()).insert(
                login_cache_key(login).to_string(),
                PreflightPass { exe: exe.to_path_buf(), stamp, primary_stamp: Some(stamp), who: who.clone(), at: std::time::Instant::now() },
            );
            release(engine, login);
            record_catalog_identity(engine, stamp, who.as_deref());
            connected(engine, true, Some(false));
            Ok((stamp, who))
        }
        // The measured clean signed-out answer: non-zero exit, no output.
        Ok(output) if !output.status.success() && output.stdout.is_empty() && output.stderr.is_empty() => {
            refuse_for(engine, login, stamp, Refusal::Refused); Err(Failure::SignedOut)
        }
        Ok(_) => { refuse_for(engine, login, stamp, Refusal::Untrusted); Err(Failure::SignedOut) }
        Err(Failure::SignedOut) => { refuse_prompted_for(engine, login, stamp); Err(Failure::SignedOut) }
        Err(e) => Err(e),
    }
}

/// The account the default sign-in names right now, for a profile's isolation
/// comparison (called with the check lock held; never changes the default's
/// latch or state). None when the default is signed out (no credential entry,
/// a clean refusal latch, or the measured signed-out reply): a profile then
/// cannot be reading it. A default the guard must not run (an untrusted
/// latch) or whose reply names nobody fails closed.
#[nolog]
async fn default_identity(engine: &Engine, exe: &Path) -> Result<Option<String>, Failure> {
    let Some(stamp) = metadata(engine)? else { return Ok(None) };
    match holding(engine, &PRIMARY, stamp) {
        Some(Refusal::Refused) => return Ok(None),
        Some(_) => return Err(Failure::DefaultHeld),
        None => {}
    }
    if !uses_file_token(&PRIMARY) && !unified_primary(stamp) {
        match capture(check_command(exe, &PRIMARY), Duration::from_secs(8)).await {
            Ok(output) if check_passed(&output) => {
                if let Some(who) = check_identity(&output) {
                    return Ok(Some(who));
                }
            }
            Ok(output) if !output.status.success() && output.stdout.is_empty() && output.stderr.is_empty() => return Ok(None),
            _ => {}
        }
    }
    match capture_with(login_status_command(exe, &PRIMARY), Duration::from_secs(8), login_status_prompt).await {
        Ok(output) => match login_status_verdict(&output) {
            LoginStatus::Authenticated(who) => Ok(Some(who)),
            LoginStatus::SignedOut => Ok(None),
            LoginStatus::Unavailable | LoginStatus::Untrusted | LoginStatus::Prompted => Err(Failure::Unavailable),
        },
        Err(_) => Err(Failure::Unavailable),
    }
}

#[nolog]
pub fn checked_output<'a>(engine: &'a Engine, exe: &'a Path, cmd: Command, timeout: Duration) -> BoxFuture<'a, Result<Output, Failure>> {
    checked_output_for(engine, exe, cmd, timeout, &PRIMARY)
}

#[nolog]
pub fn checked_output_for<'a>(engine: &'a Engine, exe: &'a Path, cmd: Command, timeout: Duration, login: &'a Login)
    -> BoxFuture<'a, Result<Output, Failure>> {
    Box::pin(async move { checked_output_inner(engine, exe, cmd, timeout, login).await.map(|(out, _)| out) })
}

/// Catalogs need the identity from their own check, not a later caller's check.
#[nolog]
pub(super) fn checked_catalog_output<'a>(engine: &'a Engine, exe: &'a Path, cmd: Command, timeout: Duration, login: &'a Login)
    -> BoxFuture<'a, Result<(Output, Option<CatalogIdentity>), Failure>> {
    Box::pin(checked_output_inner(engine, exe, cmd, timeout, login))
}

#[nolog]
async fn checked_output_inner(engine: &Engine, exe: &Path, mut cmd: Command, timeout: Duration, login: &Login) -> Result<(Output, Option<CatalogIdentity>), Failure> {
    let (stamp, who) = identified_preflight(engine, exe, login).await?;
    // The check's own value, even if another check updates the cache meanwhile.
    let identity = catalog_identity_of(stamp, who.as_deref());
    configure(&mut cmd);
    if let Login::Profile { home, .. } = login {
        if home.is_dir() {
            ensure_profile_dirs(home);
        }
    }
    login.apply(&mut cmd);
    // Recheck the latch/metadata at the launch edge as another caller may have
    // observed auth failure while this caller was awaiting its silent check.
    if metadata_for(engine, login)? != Some(stamp) { return Err(Failure::Unavailable); }
    if latched(engine, login, stamp) { return Err(Failure::SignedOut); }
    match capture_raw(cmd, timeout, auth_prompt).await {
        Ok(out) => Ok((out, identity)),
        Err(CaptureFailure::InteractivePrompt) => {
            Err(record_command_auth_stop(engine, login, stamp, true))
        }
        Err(CaptureFailure::AuthText) => {
            Err(record_command_auth_stop(engine, login, stamp, false))
        }
        Err(CaptureFailure::Other(e)) => Err(e),
    }
}

#[cfg(test)]
mod launch_retry_tests;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn agy_auth_capture_future_has_bounded_inline_size() {
        // Construct only: never poll or spawn this deliberately invalid CLI.
        // This same assertion on the unboxed predecessor is the red control.
        let future = capture(Command::new("not-a-real-agy-executable"), Duration::from_secs(1));
        let bytes = std::mem::size_of_val(&future);
        eprintln!("AGY capture inline future bytes: {bytes}");
        assert!(bytes <= 64, "capture leaked {bytes} bytes into its caller's async state");
    }
    #[test]
    fn agy_auth_prompt_detects_split_plain_prompt_and_error_only() {
        assert!(auth_prompt(b"Starting OAuth process"));
        assert!(auth_prompt(b"Enter the authorization code:"));
        assert!(auth_prompt(br#"{"event":"result","result":{"status":"ERROR","error":"authentication required"}}"#));
        assert!(!auth_prompt(br#"{"event":"step_update","text":"please sign in"}"#));
        assert!(!auth_prompt(b"Tokens used: 0"));
    }
    fn output(code: u32, stdout: &[u8], stderr: &[u8]) -> Output {
        #[cfg(windows)]
        let status = std::os::windows::process::ExitStatusExt::from_raw(code);
        #[cfg(not(windows))]
        let status = std::os::unix::process::ExitStatusExt::from_raw((code as i32) << 8);
        Output { status, stdout: stdout.to_vec(), stderr: stderr.to_vec() }
    }
    #[test]
    fn agy_auth_check_accepts_measured_signed_in_reply_only() {
        // The measured AGY 1.3.5 reply (account redacted) and the empty reply.
        assert!(check_passed(&output(0, b"Already authenticated as someone@example.invalid\n", b"")));
        assert!(check_passed(&output(0, b"Already authenticated as someone@example.invalid\r\n", b"")));
        assert!(check_passed(&output(0, b"", b"")));
        assert!(!check_passed(&output(1, b"", b"")));
        assert!(!check_passed(&output(1, b"Already authenticated as someone@example.invalid\n", b"")));
        assert!(!check_passed(&output(0, b"unknown environment action\n", b"")));
        assert!(!check_passed(&output(0, b"Already authenticated as a\nsecond line\n", b"")));
        assert!(!check_passed(&output(0, b"Already authenticated as a\n", b"warning\n")));
    }
    #[test]
    fn agy_auth_latch_file_reads_legacy_stamp_as_refused() {
        let legacy: LatchFile = serde_json::from_slice(b"134364694863512016").unwrap();
        assert!(matches!(legacy, LatchFile::Legacy(Stamp(134364694863512016))));
        let kind: LatchFile = serde_json::from_slice(&serde_json::to_vec(
            &LatchFile::Kind { stamp: Stamp(11), kind: Refusal::Untrusted, prompted: false }).unwrap()).unwrap();
        assert!(matches!(kind, LatchFile::Kind { stamp: Stamp(11), kind: Refusal::Untrusted, prompted: false }));
        assert_eq!(serde_json::to_string(&LatchFile::Kind { stamp: Stamp(11), kind: Refusal::Refused, prompted: false }).unwrap(),
            r#"{"stamp":11,"kind":"refused"}"#);
    }

    #[test]
    fn agy_auth_latch_prompted_keeps_untrusted_kind_for_4_20_0_readers() {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum LatchFile420 {
            Kind { stamp: Stamp, kind: Refusal },
            Legacy(Stamp),
        }
        let plain_json = serde_json::to_string(&LatchFile::Kind {
            stamp: Stamp(11),
            kind: Refusal::Untrusted,
            prompted: false,
        }).unwrap();
        assert_eq!(plain_json, r#"{"stamp":11,"kind":"untrusted"}"#);

        let prompted_json = serde_json::to_string(&LatchFile::Kind {
            stamp: Stamp(11),
            kind: Refusal::Untrusted,
            prompted: true,
        }).unwrap();
        assert_eq!(prompted_json, r#"{"stamp":11,"kind":"untrusted","prompted":true}"#);

        // Older 4.20.0 readers ignore the extra `prompted` field and keep the untrusted hold.
        let older: LatchFile420 = serde_json::from_str(&prompted_json).expect("4.20.0 reader must parse prompted latch");
        assert!(matches!(older, LatchFile420::Kind { stamp: Stamp(11), kind: Refusal::Untrusted }));

        // Current reader preserves `prompted: true` and defaults missing field to `false`.
        let cur_prompted: LatchFile = serde_json::from_str(&prompted_json).unwrap();
        assert!(matches!(cur_prompted, LatchFile::Kind { stamp: Stamp(11), kind: Refusal::Untrusted, prompted: true }));
        let cur_plain: LatchFile = serde_json::from_str(&plain_json).unwrap();
        assert!(matches!(cur_plain, LatchFile::Kind { stamp: Stamp(11), kind: Refusal::Untrusted, prompted: false }));
    }
    #[test]
    fn agy_auth_version_line_accepts_measured_output_only() {
        assert_eq!(version_line(b"1.3.5\n").as_deref(), Some("1.3.5"));
        assert_eq!(version_line(b"1.3.5\r\n").as_deref(), Some("1.3.5"));
        assert_eq!(version_line(b"1.99.0 (Antigravity fake)\n").as_deref(), Some("1.99.0 (Antigravity fake)"));
        assert_eq!(version_line(b""), None);
        assert_eq!(version_line(b"Already authenticated as someone@example.invalid\n"), None);
        assert_eq!(version_line(b"1.3.5\nupdate available\n"), None);
        assert_eq!(version_line(b"Enter the authorization code:"), None);
    }
    #[test]
    fn agy_auth_failure_is_signed_out_not_zero_usage() {
        let v = Failure::SignedOut.reading();
        assert_eq!(v["reauth_required"], true);
        assert_eq!(v["available"], false);
        assert!(v.get("limits").is_none());
        assert!(Failure::Unavailable.reading().get("reauth_required").is_none());
    }
    #[test]
    fn agy_auth_command_disables_update_and_check_action_inheritance() {
        let mut cmd = Command::new("fake-agy");
        configure(&mut cmd);
        let env: Vec<_> = cmd.as_std().get_envs().collect();
        assert!(env.iter().any(|(k,v)| *k == "AGY_CLI_DISABLE_AUTO_UPDATE" && *v == Some(std::ffi::OsStr::new("true"))));
        assert!(env.iter().any(|(k,v)| *k == "AGY_CLI_CDE_AUTH_ACTION" && v.is_none()));
        assert_eq!(cmd.as_std().get_args().count(), 0);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn agy_auth_configure_assigns_own_process_group() {
        let mut cmd = Command::new("/bin/sleep");
        cmd.arg("5");
        configure(&mut cmd);
        let mut child = cmd.spawn().expect("spawn sleep");
        let has_job = crate::winproc::child_job(&child).is_some();
        let _ = child.kill().await;
        let _ = child.wait().await;
        assert!(has_job, "agy_auth::configure must assign own_group so child_job works on Unix");
    }

    fn account(id: &str, provider: &str, kind: &str, dir: Option<&str>, ambient: bool) -> crate::accounts::AccountInfo {
        crate::accounts::AccountInfo {
            id: id.into(), provider: provider.into(), kind: kind.into(), label: id.into(), email: None,
            tint_ordinal: 1, auth: "unobserved".into(), config_dir: dir.map(str::to_string), enabled: true,
            origin_org: None, marks: HashMap::new(), ord: 1, ambient, credential: 0, harness: None,
        }
    }

    /// An Antigravity subscription row with its own folder is its own login;
    /// the user's own sign-in, an API key, another provider's row or no
    /// binding at all stay on the default sign-in, exactly as before.
    #[test]
    fn agy_profile_login_of_a_registered_subscription_row_only() {
        let rows = [
            account("google-2", "google", "managed", Some("C:/data/profiles/google-ab"), false),
            account("google-3", "google", "managed", Some("C:/Users/u/.gemini-home"), true),
            account("google-4", "google", "apikey", None, false),
            account("google-5", "google", "imported", Some("  "), false),
            account("claude-2", "claude", "managed", Some("C:/data/profiles/claude-ab"), false),
        ];
        let view = crate::accounts::AccountsView(std::sync::Arc::new(crate::accounts::Inner {
            by_id: rows.into_iter().map(|a| (a.id.clone(), a)).collect(), ..Default::default()
        }));
        assert_eq!(login_of(&view, Some("google-2")),
            Login::Profile { id: "google-2".into(), home: PathBuf::from("C:/data/profiles/google-ab") });
        for id in [None, Some("google-3"), Some("google-4"), Some("google-5"), Some("claude-2"), Some("missing")] {
            assert_eq!(login_of(&view, id), Login::Primary, "{id:?} stays on the default sign-in");
        }
    }

    /// A profile process forces file-based token storage and points its home and
    /// appdata roots at the profile folder, after anything inherited; the default
    /// sign-in's command is untouched.
    #[test]
    fn agy_profile_env_points_home_at_the_profile_only() {
        let home = PathBuf::from(if cfg!(windows) { r"C:\data\profiles\google-ab" } else { "/tmp/orgtree-profiles/google-ab" });
        let login = Login::Profile { id: "google-2".into(), home: home.clone() };
        let pairs: HashMap<String, String> = login.env().into_iter().collect();
        assert_eq!(pairs.get("AGY_CLI_FORCE_FILE_TOKEN_STORAGE").map(String::as_str), Some("true"));
        assert_eq!(pairs.get("USERPROFILE").map(String::as_str), Some(home.to_string_lossy().as_ref()));
        assert_eq!(pairs.get("HOME").map(String::as_str), Some(home.to_string_lossy().as_ref()));
        assert_eq!(pairs.get("APPDATA").map(PathBuf::from), Some(home.join("appdata").join("roaming")));
        assert_eq!(pairs.get("LOCALAPPDATA").map(PathBuf::from), Some(home.join("appdata").join("local")));
        if cfg!(windows) {
            assert_eq!(pairs.get("HOMEDRIVE").map(String::as_str), Some("C:"));
            assert_eq!(pairs.get("HOMEPATH").map(String::as_str), Some(r"\data\profiles\google-ab"));
        } else {
            assert_eq!(pairs.get("XDG_CONFIG_HOME").map(PathBuf::from), Some(home.join("xdg").join("config")));
            assert_eq!(pairs.get("XDG_DATA_HOME").map(PathBuf::from), Some(home.join("xdg").join("data")));
        }
        let mut cmd = Command::new("fake-agy");
        cmd.env("USERPROFILE", "C:/Users/someone");
        login.apply(&mut cmd);
        let env: HashMap<_, _> = cmd.as_std().get_envs().collect();
        assert_eq!(env.get(std::ffi::OsStr::new("USERPROFILE")).copied().flatten(), Some(home.as_os_str()));
        assert_eq!(env.get(std::ffi::OsStr::new("AGY_CLI_FORCE_FILE_TOKEN_STORAGE")).copied().flatten(), Some(std::ffi::OsStr::new("true")));
        assert_eq!(login.account(), Some("google-2"));
        let mut plain = Command::new("fake-agy");
        Login::Primary.apply(&mut plain);
        assert_eq!(plain.as_std().get_envs().count(), 0, "the default sign-in's launch is unchanged");
        assert!(Login::Primary.env().is_empty());
    }

    /// The isolation guard compares the accounts the silent checks name.
    #[test]
    fn agy_profile_check_identity_and_same_account() {
        assert_eq!(check_identity(&output(0, b"Already authenticated as someone@example.invalid\r\n", b"")).as_deref(), Some("someone@example.invalid"));
        assert_eq!(check_identity(&output(0, b"", b"")), None, "the empty reply names nobody");
        assert_eq!(check_identity(&output(1, b"Already authenticated as someone@example.invalid\n", b"")), None);
        assert_eq!(check_identity(&output(0, b"Already authenticated as a\nsecond line\n", b"")), None);
        assert!(same_account("Someone@Example.invalid ", "someone@example.invalid"));
        assert!(!same_account("someone@example.invalid", "other@example.invalid"));
    }

    /// A profile's stamp follows its own file-based OAuth token metadata
    /// (`.gemini/antigravity-cli/antigravity-oauth-token`, never its contents);
    /// no token file is signed out.
    #[test]
    fn agy_profile_stamp_follows_its_own_token_files() {
        let home = std::env::temp_dir().join(format!("orgtree-agy-profile-{}", crate::util::random_hex(6)));
        assert_eq!(profile_stamp(&home).unwrap(), None, "no folder: signed out");
        let token_dir = home.join(".gemini").join("antigravity-cli");
        std::fs::create_dir_all(&token_dir).unwrap();
        std::fs::write(home.join(".gemini").join("settings.json"), b"{}").unwrap();
        assert_eq!(profile_stamp(&home).unwrap(), None, "no token file: signed out");
        let token = token_dir.join("antigravity-oauth-token");
        std::fs::write(&token, b"x").unwrap();
        let first = profile_stamp(&home).unwrap().expect("antigravity-cli/antigravity-oauth-token is a credential");
        assert_ne!(first, Stamp(0));
        std::fs::write(&token, b"xyz").unwrap();
        assert_ne!(profile_stamp(&home).unwrap(), Some(first), "a replaced token is a new credential");
        let _ = std::fs::remove_dir_all(&home);
    }

    /// AGY 1.5.9's `agy models` replies, measured in a Linux container
    /// (2026-11-16): only the signed-in rows pass; only the exact signed-out
    /// line is a clean refusal; anything else is untrusted.
    #[test]
    fn agy_file_models_verdict_accepts_measured_replies_only() {
        let rows = b"Fetching available models...\ngemini-4-carbon-medium\tGemini 4 Carbon (Medium)\ngemini-4-hydrogen-low\tGemini 4 Hydrogen (Low)\n";
        assert_eq!(models_verdict(&output(0, rows, b"")), Verdict::Pass);
        assert_eq!(models_verdict(&output(0, b"Fetching available models...\r\ngemini-4-argon-low\tGemini 4 Argon (Low)\r\n", b"")), Verdict::Pass, "CRLF");
        let signed_out = b"Fetching available models...\nError: Please sign in to view available models. Launch the CLI without arguments to sign in.\n";
        assert_eq!(models_verdict(&output(0, signed_out, b"")), Verdict::SignedOut);
        assert_eq!(models_verdict(&output(0, b"Fetching available models...\n",
            b"Error: Please sign in to view available models. Launch the CLI without arguments to sign in.\r\n")), Verdict::SignedOut);
        assert_eq!(models_verdict(&output(0, b"Fetching available models...\n", b"")), Verdict::Untrusted, "no rows names no sign-in");
        assert_eq!(models_verdict(&output(1, rows, b"")), Verdict::Untrusted, "a failed exit never passes");
        assert_eq!(models_verdict(&output(1, signed_out, b"")), Verdict::Untrusted, "nor is it the measured refusal");
        assert_eq!(models_verdict(&output(0, rows, b"warning: something\n")), Verdict::Untrusted);
        assert_eq!(models_verdict(&output(0, b"Authentication required. Please visit the URL to log in:\n", b"")), Verdict::Untrusted);
        assert_eq!(models_verdict(&output(0, b"gemini-4-carbon-medium\tGemini 4 Carbon\nsome other line\n", b"")), Verdict::Untrusted);
        assert_eq!(models_verdict(&output(0, &[signed_out.as_slice(), b"gemini-x\tX\n"].concat(), b"")), Verdict::Untrusted);
        assert_eq!(models_verdict(&output(0, b"Error: Please sign in to view available models. Waiting for authentication\n", b"")), Verdict::Untrusted);
    }

    /// The validation's prompt test lets only the measured signed-out line through.
    #[test]
    fn agy_file_models_prompt_exempts_only_the_measured_signed_out_line() {
        assert!(!models_prompt(b"Error: Please sign in to view available models. Launch the CLI without arguments to sign in."));
        assert!(!models_prompt(b"Error: Please sign in to view available models. Launch the CLI without arguments to sign in.\r"));
        assert!(!models_prompt(b"Error: Please sign in"), "the line while it arrives");
        assert!(!models_prompt(b"Fetching available models..."));
        assert!(!models_prompt(b"gemini-4-carbon-medium\tGemini 4 Carbon (Medium)"));
        assert!(models_prompt(b"Authentication required. Please visit the URL to log in:"));
        assert!(models_prompt(b"Waiting for authentication (timeout 30s)..."));
        assert!(models_prompt(b"Please sign in at https://accounts.google.com/o/oauth2/auth?x"));
        assert!(models_prompt(b"Error: Please sign in to view available models. Waiting for authentication"),
            "an OAuth step after it is still a prompt");
    }

    /// The file token's stamp: its path, its metadata only, never 0.
    #[test]
    fn agy_file_token_stamp_follows_the_token_file_metadata() {
        let home = std::env::temp_dir().join(format!("orgtree-agy-file-{}", crate::util::random_hex(6)));
        assert_eq!(file_token_stamp(&home).unwrap(), None, "no folder: no file sign-in");
        let dir = home.join(".gemini").join("antigravity-cli");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(home.join(".gemini").join("antigravity-oauth-token"), b"x").unwrap();
        assert_eq!(file_token_stamp(&home).unwrap(), None, "only the measured path counts");
        std::fs::create_dir_all(dir.join("antigravity-oauth-token")).unwrap();
        assert_eq!(file_token_stamp(&home).unwrap(), None, "a folder is not a token");
        std::fs::remove_dir(dir.join("antigravity-oauth-token")).unwrap();
        std::fs::write(dir.join("antigravity-oauth-token"), b"{}").unwrap();
        let first = file_token_stamp(&home).unwrap().expect("a token file is a sign-in");
        assert_ne!(first, Stamp(0), "0 stays the no-detector stamp");
        assert_eq!(file_token_stamp(&home).unwrap(), Some(first), "unchanged metadata, same stamp");
        std::fs::write(dir.join("antigravity-oauth-token"), b"{\"refreshed\":1}").unwrap();
        assert_ne!(file_token_stamp(&home).unwrap(), Some(first), "a rewritten token is a new stamp");
        let _ = std::fs::remove_dir_all(&home);
    }

    /// Which sign-ins `agy models` validates: the default one with a token
    /// file, off Windows (or in the rig). Windows and profiles keep the check.
    #[test]
    fn agy_file_token_applies_to_the_default_sign_in_off_windows_only() {
        let home = std::env::temp_dir().join(format!("orgtree-agy-file-{}", crate::util::random_hex(6)));
        let profile = Login::Profile { id: "google-2".into(), home: home.clone() };
        assert!(!file_token_applies(&Login::Primary, Some(&home), false, false), "no token file: the silent check");
        std::fs::create_dir_all(home.join(".gemini").join("antigravity-cli")).unwrap();
        std::fs::write(file_token_path(&home), b"{}").unwrap();
        assert!(file_token_applies(&Login::Primary, Some(&home), false, false));
        assert!(!file_token_applies(&Login::Primary, Some(&home), true, false), "Windows is unchanged");
        assert!(file_token_applies(&Login::Primary, Some(&home), true, true), "the rig's fake home, any platform");
        assert!(!file_token_applies(&profile, Some(&home), false, false), "a profile keeps the silent check");
        assert!(!file_token_applies(&Login::Primary, None, false, false));
        let _ = std::fs::remove_dir_all(&home);
    }

    /// Only a pass is cached, for the same stamp and at most 60 s.
    #[test]
    fn agy_file_pass_cache_is_per_stamp_and_bounded() {
        let t0 = std::time::Instant::now();
        assert!(!pass_fresh(None, Stamp(5), t0));
        assert!(pass_fresh(Some((Stamp(5), t0)), Stamp(5), t0 + Duration::from_secs(59)));
        assert!(!pass_fresh(Some((Stamp(5), t0)), Stamp(5), t0 + FILE_PASS_TTL), "expires at 60 s");
        assert!(!pass_fresh(Some((Stamp(5), t0)), Stamp(7), t0), "a new stamp is a new validation");
        assert_eq!(FILE_PASS_TTL, Duration::from_secs(60));
    }

    #[test]
    fn agy_profile_not_isolated_latch_round_trips_and_reads_plainly() {
        assert_eq!(serde_json::to_string(&LatchFile::Kind { stamp: Stamp(7), kind: Refusal::NotIsolated, prompted: false }).unwrap(),
            r#"{"stamp":7,"kind":"not_isolated"}"#);
        let back: LatchFile = serde_json::from_slice(br#"{"stamp":7,"kind":"not_isolated"}"#).unwrap();
        assert!(matches!(back, LatchFile::Kind { stamp: Stamp(7), kind: Refusal::NotIsolated, prompted: false }));
        let v = Failure::NotIsolated.reading();
        assert_eq!(v["not_isolated"], true);
        assert!(v.get("reauth_required").is_none(), "not isolated is not a sign-out");
        assert!(Failure::NotIsolated.to_string().contains("same Google account"));
    }

    #[tokio::test]
    async fn agy_version_cache_reuses_same_binary_and_invalidates_on_change() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let dir = std::env::temp_dir().join(format!("orgtree-agy-ver-{}", crate::util::random_hex(6)));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("fake-agy.exe");
        std::fs::write(&exe, b"v1").unwrap();
        let engine = Engine::for_tests(dir.clone());
        let calls = AtomicUsize::new(0);

        // Failure (None) is never cached.
        let miss = version_cached_with(&engine, &exe, |_| {
            calls.fetch_add(1, Ordering::SeqCst);
            Box::pin(async { None })
        }).await;
        assert_eq!(miss, None);
        assert_eq!(calls.load(Ordering::SeqCst), 1);

        // First success populates the cache; second call on unchanged binary does not spawn.
        let v1 = version_cached_with(&engine, &exe, |_| {
            calls.fetch_add(1, Ordering::SeqCst);
            Box::pin(async { Some("1.5.9".to_string()) })
        }).await;
        assert_eq!(v1.as_deref(), Some("1.5.9"));
        let v1_again = version_cached_with(&engine, &exe, |_| {
            calls.fetch_add(1, Ordering::SeqCst);
            Box::pin(async { Some("1.5.9".to_string()) })
        }).await;
        assert_eq!(v1_again.as_deref(), Some("1.5.9"));
        assert_eq!(calls.load(Ordering::SeqCst), 2, "second read on unchanged binary must hit version cache");

        // Replacing the binary (different size/mtime) invalidates the cache.
        std::fs::write(&exe, b"v2-upgraded-binary").unwrap();
        let v2 = version_cached_with(&engine, &exe, |_| {
            calls.fetch_add(1, Ordering::SeqCst);
            Box::pin(async { Some("1.6.0".to_string()) })
        }).await;
        assert_eq!(v2.as_deref(), Some("1.6.0"));
        assert_eq!(calls.load(Ordering::SeqCst), 3, "binary change must re-read version");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn agy_preflight_cache_reuses_pass_within_ttl_and_invalidates_on_stamp_refusal_or_recheck() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let dir = std::env::temp_dir().join(format!("orgtree-agy-pf-{}", crate::util::random_hex(6)));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("fake-agy.exe");
        std::fs::write(&exe, b"agy").unwrap();
        let engine = Engine::for_tests(dir.clone());
        catalog_test_metadata(&engine, Ok(Some(Stamp(100))));
        let calls = AtomicUsize::new(0);
        let ok_reply = || output(0, b"Already authenticated as user@example.invalid\n", b"");

        let (s1, who1) = preflight_inner_with(&engine, &exe, &Login::Primary, false, |_, _| {
            calls.fetch_add(1, Ordering::SeqCst);
            let o = ok_reply();
            Box::pin(async move { Ok(o) })
        }).await.unwrap();
        assert_eq!(s1, Stamp(100));
        assert_eq!(who1.as_deref(), Some("user@example.invalid"));
        assert_eq!(calls.load(Ordering::SeqCst), 1);

        // Repeat on the same stamp within TTL: reuses cached pass with zero subprocesses.
        let (s2, who2) = preflight_inner_with(&engine, &exe, &Login::Primary, false, |_, _| {
            calls.fetch_add(1, Ordering::SeqCst);
            let o = ok_reply();
            Box::pin(async move { Ok(o) })
        }).await.unwrap();
        assert_eq!((s2, who2.as_deref()), (Stamp(100), Some("user@example.invalid")));
        assert_eq!(calls.load(Ordering::SeqCst), 1, "unchanged stamp inside TTL must reuse passing preflight");

        // User forced recheck invalidates the pass cache.
        user_recheck(&engine);
        let _ = preflight_inner_with(&engine, &exe, &Login::Primary, false, |_, _| {
            calls.fetch_add(1, Ordering::SeqCst);
            let o = ok_reply();
            Box::pin(async move { Ok(o) })
        }).await.unwrap();
        assert_eq!(calls.load(Ordering::SeqCst), 2, "user_recheck must force a fresh silent check");

        // New credential metadata stamp invalidates the pass cache immediately.
        catalog_test_metadata(&engine, Ok(Some(Stamp(101))));
        let (s3, _) = preflight_inner_with(&engine, &exe, &Login::Primary, false, |_, _| {
            calls.fetch_add(1, Ordering::SeqCst);
            let o = ok_reply();
            Box::pin(async move { Ok(o) })
        }).await.unwrap();
        assert_eq!(s3, Stamp(101));
        assert_eq!(calls.load(Ordering::SeqCst), 3, "new credential stamp must bypass prior pass cache");

        // Refusal clears the pass cache and latches the stamp.
        refuse_for(&engine, &Login::Primary, Stamp(101), Refusal::Untrusted);
        let refused = preflight_inner_with(&engine, &exe, &Login::Primary, false, |_, _| {
            calls.fetch_add(1, Ordering::SeqCst);
            let o = ok_reply();
            Box::pin(async move { Ok(o) })
        }).await;
        assert!(matches!(refused, Err(Failure::SignedOut)));
        assert_eq!(calls.load(Ordering::SeqCst), 3, "refused stamp must stay blocked without spawning");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The default Google sign-in lives in Credential Manager: before the user
    /// has signed in to Windows neither the engine nor `agy` may touch it.
    #[tokio::test]
    async fn agy_default_sign_in_waits_for_windows_and_goes_on_after_a_sign_out() {
        use crate::vault_gate::Reading;
        let dir = std::env::temp_dir().join(format!("orgtree-agy-gate-{}", crate::util::random_hex(6)));
        std::fs::create_dir_all(&dir).unwrap();
        let engine = Engine::for_tests(dir.clone());
        let exe = dir.join("fake-agy.exe");
        catalog_test_metadata(&engine, Ok(Some(Stamp(7))));
        let boot = Reading { isolated: true, signed_in: Some(false), signed_in_ms: 0, helper: false, seen: false };
        let windows = |r: Reading| *engine.credential_bridge.vault.test.lock().unwrap() = Some(r);

        windows(boot);
        let held = preflight_inner_with(&engine, &exe, &Login::Primary, false, |_, _| panic!("agy ran before the Windows sign-in")).await;
        assert!(matches!(held, Err(Failure::BeforeSignIn)));
        let blocked = blocked(&engine).expect("held");
        assert!(blocked.waits_for_sign_in() && !blocked.transient(), "an admission hold, not an inconclusive check");
        assert_ne!(engine.providers.state.load().agy_signed_out, Some(true), "never called signed out");
        assert!(blocked.reading().get("reauth_required").is_none(), "nobody has to sign in to Google again");
        windows(Reading { signed_in: None, ..boot });
        assert!(matches!(metadata(&engine), Err(Failure::SignInUnknown)));

        windows(Reading { signed_in: Some(true), helper: true, ..boot });
        assert!(matches!(metadata(&engine), Ok(Some(Stamp(7)))));

        // signed out again: the last reading stands in, Windows is not asked
        catalog_test_metadata(&engine, Ok(Some(Stamp(8))));
        windows(boot);
        assert!(matches!(metadata(&engine), Ok(Some(Stamp(7)))));
        assert!(blocked_for(&engine, &Login::Primary).is_none(), "agents go on after a sign-out");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// `agy` with its own file sign-in looks into Credential Manager too, so
    /// before the Windows sign-in it is not started at all: not for the check,
    /// the version, the models or a turn.
    #[tokio::test]
    async fn agy_on_an_added_account_waits_for_windows_too() {
        use crate::vault_gate::Reading;
        let dir = std::env::temp_dir().join(format!("orgtree-agy-gate2-{}", crate::util::random_hex(6)));
        let home = dir.join("profile");
        std::fs::create_dir_all(file_token_path(&home).parent().unwrap()).unwrap();
        std::fs::write(file_token_path(&home), b"synthetic").unwrap();
        let engine = Engine::for_tests(dir.clone());
        let exe = dir.join("fake-agy.exe");
        std::fs::write(&exe, b"not a program").unwrap();
        catalog_test_metadata(&engine, Ok(None));
        let login = Login::Profile { id: "google-2".into(), home };
        let boot = Reading { isolated: true, signed_in: Some(false), signed_in_ms: 0, helper: false, seen: false };
        let windows = |r: Reading| *engine.credential_bridge.vault.test.lock().unwrap() = Some(r);

        windows(boot);
        assert!(version_cached_with(&engine, &exe, |_| panic!("agy --version ran before the Windows sign-in")).await.is_none());
        let check = preflight_inner_with(&engine, &exe, &login, false, |_, _| panic!("agy ran before the Windows sign-in")).await;
        assert!(matches!(check, Err(Failure::BeforeSignIn)), "waits, instead of an unsupported version or a sign-out");
        assert!(blocked_for(&engine, &login).is_some_and(Failure::waits_for_sign_in));
        windows(Reading { signed_in: None, ..boot });
        assert!(matches!(blocked_for(&engine, &login), Some(Failure::SignInUnknown)));
        for wait in [Failure::BeforeSignIn, Failure::SignInUnknown] {
            assert_eq!(wait.to_string(), "Waiting for you to sign in to Windows: Google agents start by themselves then. If you are signed in already, open the Orgtree app.");
        }

        windows(Reading { signed_in: Some(true), helper: true, ..boot });
        assert!(blocked_for(&engine, &login).is_none());
        assert_eq!(version_cached_with(&engine, &exe, |_| Box::pin(async { Some("1.6.1".to_string()) })).await.as_deref(), Some("1.6.1"));
        windows(boot);
        assert!(blocked_for(&engine, &login).is_none(), "goes on after a sign-out");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn agy_unified_metadata_detects_either_target_and_distinguishes_equal_timestamps() {
        let read = |legacy, unified| windows_stamp(|name| match name {
            "gemini:antigravity" => Ok(legacy),
            "gemini:antigravity-unified" => Ok(unified),
            _ => panic!("unexpected target"),
        }).unwrap();
        assert_eq!(read(None, None), None);
        assert_eq!(read(Some(Stamp(8)), None), Some(Stamp(8)));
        let unified = read(None, Some(Stamp(8))).expect("unified-only sign-in should reach CLI validation");
        assert_ne!(unified, Stamp(8));
        assert_eq!(read(Some(Stamp(9)), Some(Stamp(8))), Some(unified));
        assert!(matches!(windows_stamp(|_| Err(Failure::Unavailable)), Err(Failure::Unavailable)));
    }

    #[tokio::test]
    async fn agy_unified_preflight_validates_named_status_and_recovers_hire_state() {
        let dir = std::env::temp_dir().join(format!("orgtree-agy-unified-{}", crate::util::random_hex(6)));
        std::fs::create_dir_all(&dir).unwrap();
        let engine = Engine::for_tests(dir.clone());
        engine.providers.state.rcu(|s| {
            let mut st = (**s).clone();
            st.agy_signed_out = Some(true);
            st
        });
        let stamp = Stamp((1 << 63) | 42);
        catalog_test_metadata(&engine, Ok(Some(stamp)));
        let exe = dir.join("fake-agy.exe");
        let (_, who) = preflight_inner_with(&engine, &exe, &Login::Primary, false, |cmd, _| {
            assert!(cmd.as_std().get_args().eq(["login", "--status"]));
            Box::pin(async { Ok(output(0, b"Authenticated as user@example.invalid\n", b"")) })
        }).await.unwrap();
        assert_eq!(who.as_deref(), Some("user@example.invalid"));
        assert_eq!(engine.providers.state.load().agy_signed_out, Some(false));
        user_recheck(&engine);
        let denied = preflight_inner_with(&engine, &exe, &Login::Primary, false, |_, _| {
            Box::pin(async { Ok(output(0, b"Not signed in\n", b"")) })
        }).await;
        assert!(matches!(denied, Err(Failure::SignedOut)));
        assert_eq!(engine.providers.state.load().agy_signed_out, Some(true));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn agy_multi_account_version_gate_requires_1_5_30() {
        for ok in ["1.5.30", "1.5.31", "1.6.0", "2.0.0", "1.99.0 (Antigravity fake)", "v1.5.30-rc1"] {
            assert!(multi_account_supported(Some(ok)), "{ok} must be accepted");
        }
        for old in ["1.5.29", "1.5.19", "1.5.0", "1.3.5", "0.9.99", "", "unknown", "1.5"] {
            assert!(!multi_account_supported(Some(old)), "{old} must be refused");
        }
        assert!(!multi_account_supported(None));
        let v = Failure::UnsupportedVersion.reading();
        assert_eq!(v["unsupported_version"], true);
        assert!(!Failure::UnsupportedVersion.transient());
        assert!(Failure::UnsupportedVersion.to_string().contains("1.5.30"));
    }

    #[test]
    fn agy_login_status_verdict_parses_1_5_30_replies_and_fails_closed() {
        assert_eq!(
            login_status_verdict(&output(0, b"Authenticated as Second@Example.Invalid\n", b"")),
            LoginStatus::Authenticated("second@example.invalid".into())
        );
        assert_eq!(
            login_status_verdict(&output(0, b"Using file-based token storage\nSigned in as acct2@gmail.com (Google)\r\n", b"")),
            LoginStatus::Authenticated("acct2@gmail.com".into())
        );
        assert_eq!(
            login_status_verdict(&output(0, b"Not signed in\n", b"")),
            LoginStatus::SignedOut
        );
        assert_eq!(
            login_status_verdict(&output(1, b"Not authenticated\n", b"")),
            LoginStatus::SignedOut
        );
        assert_eq!(login_status_verdict(&output(1, b"", b"")), LoginStatus::SignedOut);
        assert_eq!(login_status_verdict(&output(0, b"", b"")), LoginStatus::Untrusted);
        assert_eq!(
            login_status_verdict(&output(0, b"Signed in as a@example.invalid and b@example.invalid\n", b"")),
            LoginStatus::Untrusted
        );
        assert_eq!(
            login_status_verdict(&output(0, b"Enter the authorization code:\n", b"")),
            LoginStatus::Prompted
        );
        assert!(!login_status_prompt(b"Not authenticated"));
        assert!(!login_status_prompt(b"Not signed in"));
        assert!(login_status_prompt(b"Enter the authorization code:"));
        assert!(login_status_prompt(b"https://accounts.google.com/o/oauth2/auth"));
    }

    #[tokio::test]
    async fn agy_login_status_network_dns_cert_and_upstream_errors_are_unavailable_not_untrusted() {
        let dir = std::env::temp_dir().join(format!("orgtree-agy-net-unavail-{}", crate::util::random_hex(6)));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("fake-agy.exe");
        let stamp = Stamp((1 << 63) | 77);
        // Verbatim measured agy.exe 1.6.7 stderr outputs from isolated probes (2026-12-31).
        let cases: &[(&str, &[u8])] = &[
            ("conn_refused_proxy", br#"Error: could not verify saved credentials: Post "https://oauth2.googleapis.com/token": proxyconnect tcp: dial tcp 127.0.0.1:1: connectex: No connection could be made because the target machine actively refused it."#),
            ("conn_refused_direct", br#"Error: could not verify saved credentials: Post "https://oauth2.googleapis.com/token": dial tcp 142.250.72.10:443: connectex: A connection attempt failed because the connected party did not properly respond."#),
            ("dns_fail", br#"Error: could not verify saved credentials: Post "https://oauth2.googleapis.com/token": dial tcp: lookup oauth2.googleapis.com: no such host"#),
            ("cert_expired", br#"Error: could not verify saved credentials: Post "https://oauth2.googleapis.com/token": tls: failed to verify certificate: x509: certificate has expired or is not yet valid: current time 2026-12-31T08:20:09Z is after 2020-01-02T00:00:00Z"#),
            ("cert_unknown_ca", br#"Error: could not verify saved credentials: Post "https://oauth2.googleapis.com/token": tls: failed to verify certificate: x509: certificate signed by unknown authority"#),
            ("conn_aborted", br#"Error: could not verify saved credentials: Post "https://oauth2.googleapis.com/token": read tcp 127.0.0.1:50000->127.0.0.1:50001: wsarecv: An established connection was aborted by the software in your host machine."#),
            ("http_503", br#"Error: could not verify saved credentials: oauth2: "temporarily_unavailable" "Service Unavailable""#),
            ("http_500", br#"Error: could not verify saved credentials: oauth2: "server_error" "Internal Server Error""#),
            ("http_429", br#"Error: could not verify saved credentials: oauth2: "rate_limit_exceeded" "Too Many Requests""#),
            ("proxy_502", br#"Error: could not verify saved credentials: Post "https://oauth2.googleapis.com/token": Bad Gateway"#),
        ];
        for (label, stderr) in cases {
            let sub = dir.join(label);
            std::fs::create_dir_all(&sub).unwrap();
            let engine = Engine::for_tests(sub.clone());
            catalog_test_metadata(&engine, Ok(Some(stamp)));
            let mut err_bytes = stderr.to_vec();
            err_bytes.push(b'\n');
            let res = preflight_inner_with(&engine, &exe, &Login::Primary, false, move |_, _| {
                let o = output(1, b"", &err_bytes);
                Box::pin(async move { Ok(o) })
            }).await;
            assert!(matches!(res, Err(Failure::Unavailable)), "{label}: expected Unavailable, got {res:?}");
            assert!(!latch_path(&engine).exists(), "{label}: transient network fault must never write a latch file");
            assert_ne!(engine.providers.state.load().agy_signed_out, Some(true), "{label}: must not mark signed out");
            let ok = preflight_inner_with(&engine, &exe, &Login::Primary, false, |_, _| {
                Box::pin(async { Ok(output(0, b"Signed in as test-probe@example.invalid (Google OAuth).\n", b"")) })
            }).await;
            assert_eq!(ok.unwrap().1.as_deref(), Some("test-probe@example.invalid"), "{label}: recovery check must succeed");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn agy_login_status_controls_keep_signed_out_prompt_and_malformed_token_latched() {
        let dir = std::env::temp_dir().join(format!("orgtree-agy-net-ctrl-{}", crate::util::random_hex(6)));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("fake-agy.exe");
        let stamp = Stamp((1 << 63) | 78);
        let cases: &[(&str, &[u8], Refusal)] = &[
            ("real_signed_out", b"Error: not signed in; run 'agy.exe login' to sign in\n", Refusal::Refused),
            ("real_revoked", b"Error: not signed in (saved credentials are expired or revoked); run 'agy.exe login' to sign in\n", Refusal::Refused),
            ("unrecognized_format", b"Error: not signed in (unrecognized saved credential format); run 'agy.exe login' to sign in\n", Refusal::Refused),
            ("signed_out_plus_network", b"Error: not signed in; dial tcp: lookup oauth2.googleapis.com: no such host\n", Refusal::Refused),
            ("malformed_token_json", b"Error: failed to load saved credentials: failed to unmarshal token: unexpected EOF\n", Refusal::Untrusted),
            ("prompt_plus_network", b"Starting OAuth process...\nError: could not verify saved credentials: Post \"https://oauth2.googleapis.com/token\": dial tcp: lookup oauth2.googleapis.com: no such host\n", Refusal::Untrusted),
            ("network_plus_auth_code_prompt", b"Error: could not verify saved credentials: dial tcp: no such host\nEnter the authorization code:\n", Refusal::Untrusted),
            ("unknown_exit1", b"Error: unexpected internal failure\n", Refusal::Untrusted),
        ];
        for (label, stderr, expected_kind) in cases {
            let sub = dir.join(label);
            std::fs::create_dir_all(&sub).unwrap();
            let engine = Engine::for_tests(sub.clone());
            catalog_test_metadata(&engine, Ok(Some(stamp)));
            let err_bytes = stderr.to_vec();
            let res = preflight_inner_with(&engine, &exe, &Login::Primary, false, move |_, _| {
                let o = output(1, b"", &err_bytes);
                Box::pin(async move { Ok(o) })
            }).await;
            assert!(matches!(res, Err(Failure::SignedOut)), "{label}: expected SignedOut, got {res:?}");
            assert!(latch_path(&engine).is_file(), "{label}: must write latch file");
            assert_eq!(holding(&engine, &Login::Primary, stamp), Some(*expected_kind), "{label}: latch kind mismatch");
            let expected_prompted = label.contains("prompt");
            assert_eq!(latch_of(&engine, &Login::Primary, stamp).map(|(_, p, _)| p), Some(expected_prompted), "{label}: prompted flag mismatch");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn agy_untrusted_latch_recovers_only_on_explicit_refresh_via_login_status_and_prompted_stays_held() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let dir = std::env::temp_dir().join(format!("orgtree-agy-untrusted-rec-{}", crate::util::random_hex(6)));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("fake-agy.exe");
        std::fs::write(&exe, b"agy").unwrap();

        // 1. Existing 4.20.0 `{"stamp":...,"kind":"untrusted"}` on unified primary:
        //    blocked in background, rechecked once per explicit user Refresh via `agy login --status`.
        let sub1 = dir.join("unified-primary");
        std::fs::create_dir_all(&sub1).unwrap();
        let engine = Engine::for_tests(sub1.clone());
        let unified_stamp = Stamp((1 << 63) | 901);
        catalog_test_metadata(&engine, Ok(Some(unified_stamp)));
        let lp = latch_path(&engine);
        std::fs::create_dir_all(lp.parent().unwrap()).unwrap();
        std::fs::write(&lp, format!(r#"{{"stamp":{},"kind":"untrusted"}}"#, unified_stamp.0)).unwrap();

        let calls = AtomicUsize::new(0);
        // Background check MUST NOT spawn CLI.
        let bg = preflight_inner_with(&engine, &exe, &Login::Primary, false, |_, _| {
            calls.fetch_add(1, Ordering::SeqCst);
            Box::pin(async { Ok(output(0, b"Signed in as user@example.invalid (Google OAuth).\n", b"")) })
        }).await;
        assert!(matches!(bg, Err(Failure::SignedOut)));
        assert_eq!(calls.load(Ordering::SeqCst), 0, "background check must never recheck an untrusted latch");

        // Explicit Refresh while still unreachable: runs once, returns Unavailable, keeps latch, rate-limits immediate repeat.
        let unavail = preflight_core_with(&engine, &exe, &Login::Primary, false, true, |cmd, _| {
            assert!(cmd.as_std().get_args().eq(["login", "--status"]));
            calls.fetch_add(1, Ordering::SeqCst);
            Box::pin(async { Ok(output(1, b"", b"Error: could not verify saved credentials: Post \"https://oauth2.googleapis.com/token\": dial tcp: lookup oauth2.googleapis.com: no such host\n")) })
        }).await;
        assert!(matches!(unavail, Err(Failure::Unavailable)));
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert!(lp.is_file(), "transient failure during Refresh must keep the untrusted latch");

        let rapid = preflight_core_with(&engine, &exe, &Login::Primary, false, true, |_, _| {
            calls.fetch_add(1, Ordering::SeqCst);
            Box::pin(async { Ok(output(0, b"Signed in as user@example.invalid (Google OAuth).\n", b"")) })
        }).await;
        assert!(matches!(rapid, Err(Failure::Cooldown)), "immediate repeat Refresh within FORCED_RECHECK returns Cooldown, got {rapid:?}");
        assert_eq!(calls.load(Ordering::SeqCst), 1);

        // Background check after Refresh STILL runs zero CLIs.
        let bg2 = preflight_inner_with(&engine, &exe, &Login::Primary, false, |_, _| {
            calls.fetch_add(1, Ordering::SeqCst);
            Box::pin(async { Ok(output(0, b"Signed in as user@example.invalid (Google OAuth).\n", b"")) })
        }).await;
        assert!(matches!(bg2, Err(Failure::SignedOut)));
        assert_eq!(calls.load(Ordering::SeqCst), 1);

        // After cooldown elapses, explicit Refresh succeeds and clears the latch file.
        engine.providers.agy_auth.untrusted_rechecked.lock().unwrap()
            .insert(login_cache_key(&Login::Primary).to_string(), std::time::Instant::now() - FORCED_RECHECK - Duration::from_secs(1));
        let recovered = preflight_core_with(&engine, &exe, &Login::Primary, false, true, |cmd, _| {
            assert!(cmd.as_std().get_args().eq(["login", "--status"]));
            calls.fetch_add(1, Ordering::SeqCst);
            Box::pin(async { Ok(output(0, b"Signed in as user@example.invalid (Google OAuth).\n", b"")) })
        }).await.unwrap();
        assert_eq!(recovered.1.as_deref(), Some("user@example.invalid"));
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        assert!(!lp.exists(), "passing Refresh must remove the untrusted latch file");
        assert_eq!(engine.providers.state.load().agy_signed_out, Some(false));

        // 1b. Existing 4.20.0 `agy-auth-latch-google-1.json` on a secondary profile recovers on explicit Refresh too.
        let prof_home = sub1.join("google-1-home");
        let prof_tok = file_token_path(&prof_home);
        std::fs::create_dir_all(prof_tok.parent().unwrap()).unwrap();
        std::fs::write(&prof_tok, b"synthetic-profile-token").unwrap();
        let prof_stamp = profile_stamp(&prof_home).unwrap().unwrap();
        let prof_login = Login::Profile { id: "google-1".into(), home: prof_home };
        let prof_engine = Engine::for_tests(sub1.join("prof-data"));
        catalog_test_metadata(&prof_engine, Ok(None));
        if let Some(vk) = version_key(&exe) {
            prof_engine.providers.agy_auth.version_cache.lock().unwrap().insert(vk, "1.6.7".into());
        }
        let prof_lp = latch_path_for(&prof_engine, &prof_login);
        std::fs::create_dir_all(prof_lp.parent().unwrap()).unwrap();
        std::fs::write(&prof_lp, format!(r#"{{"stamp":{},"kind":"untrusted"}}"#, prof_stamp.0)).unwrap();
        let prof_bg = preflight_inner_with(&prof_engine, &exe, &prof_login, false, |_, _| {
            calls.fetch_add(1, Ordering::SeqCst);
            Box::pin(async { Ok(output(0, b"Signed in as acct2@example.invalid (Google OAuth).\n", b"")) })
        }).await;
        assert!(matches!(prof_bg, Err(Failure::SignedOut)));
        assert_eq!(calls.load(Ordering::SeqCst), 2, "background check must never recheck secondary untrusted latch");
        let prof_ok = preflight_core_with(&prof_engine, &exe, &prof_login, false, true, |cmd, _| {
            assert!(cmd.as_std().get_args().eq(["login", "--status"]));
            calls.fetch_add(1, Ordering::SeqCst);
            Box::pin(async { Ok(output(0, b"Signed in as acct2@example.invalid (Google OAuth).\n", b"")) })
        }).await.unwrap();
        assert_eq!(prof_ok.1.as_deref(), Some("acct2@example.invalid"));
        assert_eq!(calls.load(Ordering::SeqCst), 3);
        assert!(!prof_lp.exists(), "passing Refresh on secondary profile must remove its untrusted latch file");

        // 2. Prompted latch (`prompted: true`) stays permanently held even on explicit Refresh.
        refuse_prompted_for(&engine, &Login::Primary, unified_stamp);
        let prompted_refresh = preflight_core_with(&engine, &exe, &Login::Primary, false, true, |_, _| {
            calls.fetch_add(1, Ordering::SeqCst);
            Box::pin(async { Ok(output(0, b"Signed in as user@example.invalid (Google OAuth).\n", b"")) })
        }).await;
        assert!(matches!(prompted_refresh, Err(Failure::SignedOut)));
        assert_eq!(calls.load(Ordering::SeqCst), 3, "prompted latch must never recheck even on user Refresh");

        // 3. Legacy non-unified CDE primary (no UNIFIED_TARGET bit) and Linux file-token (`agy models`)
        //    never recheck `untrusted` even on explicit user Refresh.
        let sub2 = dir.join("legacy-cde");
        std::fs::create_dir_all(&sub2).unwrap();
        let legacy_engine = Engine::for_tests(sub2.clone());
        let legacy_stamp = Stamp(42);
        catalog_test_metadata(&legacy_engine, Ok(Some(legacy_stamp)));
        refuse_for(&legacy_engine, &Login::Primary, legacy_stamp, Refusal::Untrusted);
        let legacy_res = preflight_core_with(&legacy_engine, &exe, &Login::Primary, false, true, |_, _| {
            calls.fetch_add(1, Ordering::SeqCst);
            Box::pin(async { Ok(output(0, b"Already authenticated as user@example.invalid\n", b"")) })
        }).await;
        assert!(matches!(legacy_res, Err(Failure::SignedOut)));
        let file_res = preflight_core_with(&legacy_engine, &exe, &Login::Primary, true, true, |_, _| {
            calls.fetch_add(1, Ordering::SeqCst);
            Box::pin(async { Ok(output(0, b"gemini-4-neon\tGemini 4 Neon\n", b"")) })
        }).await;
        assert!(matches!(file_res, Err(Failure::SignedOut)));
        assert_eq!(calls.load(Ordering::SeqCst), 3, "legacy CDE and file-token checks must never recheck untrusted");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn agy_recovery_wake_fires_once_per_recovery_per_login_and_dampens_flapping() {
        let dir = std::env::temp_dir().join(format!("orgtree-agy-wake-{}", crate::util::random_hex(6)));
        std::fs::create_dir_all(&dir).unwrap();
        let engine = Engine::for_tests(dir.clone());
        let primary = Login::Primary;
        let profile = Login::Profile { id: "google-1".into(), home: dir.join("g1") };
        let t0 = std::time::Instant::now();

        // Healthy logins never emit recovery wakes.
        assert!(!take_recovery_wake_at(&engine, &primary, t0, false));
        assert!(!take_recovery_wake_at(&engine, &profile, t0, false));

        // Primary and secondary accounts track recovery independently, one wake per recovery.
        note_unhealthy(&engine, &primary);
        note_unhealthy(&engine, &profile);
        assert!(is_unhealthy(&engine, &primary));
        assert!(is_unhealthy(&engine, &profile));
        assert!(take_recovery_wake_at(&engine, &primary, t0, false), "first recovery wakes primary once");
        assert!(!take_recovery_wake_at(&engine, &primary, t0 + Duration::from_secs(1), false), "concurrent/duplicate recovery on primary must not wake twice");
        assert!(is_unhealthy(&engine, &profile), "primary wake must not clear secondary account recovery");
        assert!(take_recovery_wake_at(&engine, &profile, t0, false), "first recovery wakes secondary once");
        assert!(!take_recovery_wake_at(&engine, &profile, t0 + Duration::from_secs(1), false), "duplicate recovery on secondary must not wake twice");

        // Flapping connection inside RECOVERY_WAKE_COOLDOWN suppresses immediate re-wake
        // while keeping `unhealthy = true` so the next steady check after cooldown wakes once.
        note_unhealthy(&engine, &primary);
        assert!(!take_recovery_wake_at(&engine, &primary, t0 + Duration::from_secs(15), false), "flap within cooldown must not restart waiting agents");
        assert!(is_unhealthy(&engine, &primary), "suppressed flap must stay unhealthy until a real wake runs");
        assert!(take_recovery_wake_at(&engine, &primary, t0 + RECOVERY_WAKE_COOLDOWN, false), "steady recovery after cooldown wakes once");
        assert!(!is_unhealthy(&engine, &primary));

        // Explicit user Refresh (forced = true) wakes immediately even inside automatic cooldown.
        note_unhealthy(&engine, &profile);
        assert!(take_recovery_wake_at(&engine, &profile, t0 + Duration::from_secs(10), true));
        assert!(!take_recovery_wake_at(&engine, &profile, t0 + Duration::from_secs(11), false), "usage tick right after forced Refresh must not wake twice");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(windows)]
    fn write_stateful_fake_agy(dir: &Path) -> (PathBuf, PathBuf) {
        let state_file = dir.join("fake-agy-state.txt");
        let script = dir.join("fake-agy.cmd");
        let body = format!(
            "@echo off\r\nsetlocal\r\nset /p STATE=<\"{}\"\r\n\
             if \"%STATE%\"==\"status_ok\" goto :status_ok\r\n\
             if \"%STATE%\"==\"status_tls_err\" goto :status_tls_err\r\n\
             if \"%STATE%\"==\"models_please_sign_in\" goto :models_please_sign_in\r\n\
             if \"%STATE%\"==\"models_oauth_start\" goto :models_oauth_start\r\n\
             exit /b 1\r\n\
             :status_ok\r\necho Signed in as user@example.invalid (Google OAuth).\r\nexit /b 0\r\n\
             :status_tls_err\r\necho Error: could not verify saved credentials: Post \"https://oauth2.googleapis.com/token\": tls: failed to verify certificate: x509: certificate has expired or is not yet valid 1>&2\r\nexit /b 1\r\n\
             :models_please_sign_in\r\necho Error: Please sign in to view available models. Launch the CLI without arguments to sign in. 1>&2\r\nexit /b 1\r\n\
             :models_oauth_start\r\necho Starting OAuth process\r\necho https://accounts.google.com/o/oauth/auth\r\nexit /b 1\r\n",
            state_file.display()
        );
        std::fs::write(&script, body).unwrap();
        (script, state_file)
    }

    #[cfg(not(windows))]
    fn write_stateful_fake_agy(dir: &Path) -> (PathBuf, PathBuf) {
        use std::os::unix::fs::PermissionsExt;
        let state_file = dir.join("fake-agy-state.txt");
        let script = dir.join("fake-agy.sh");
        let body = format!(
            "#!/bin/sh\nSTATE=$(cat \"{}\")\n\
             case \"$STATE\" in\n\
             status_ok) echo 'Signed in as user@example.invalid (Google OAuth).'; exit 0;;\n\
             status_tls_err) echo 'Error: could not verify saved credentials: Post \"https://oauth2.googleapis.com/token\": tls: failed to verify certificate: x509: certificate has expired or is not yet valid' >&2; exit 1;;\n\
             models_please_sign_in) echo 'Error: Please sign in to view available models. Launch the CLI without arguments to sign in.' >&2; exit 1;;\n\
             models_oauth_start) echo 'Starting OAuth process'; echo 'https://accounts.google.com/o/oauth/auth'; exit 1;;\n\
             esac\nexit 1\n",
            state_file.display()
        );
        std::fs::write(&script, body).unwrap();
        let mut perms = std::fs::metadata(&script).unwrap().permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(&script, perms).unwrap();
        (script, state_file)
    }

    #[tokio::test]
    async fn agy_models_plain_please_sign_in_does_not_hold_prompted_and_recovers_after_status_check() {
        let dir = std::env::temp_dir().join(format!("orgtree-agy-models-rec-{}", crate::util::random_hex(6)));
        std::fs::create_dir_all(&dir).unwrap();
        let (fake_agy, state_file) = write_stateful_fake_agy(&dir);
        let engine = Engine::for_tests(dir.join("data"));
        let unified_stamp = Stamp((1 << 63) | 915);
        catalog_test_metadata(&engine, Ok(Some(unified_stamp)));

        // 1. Initial status check passes and caches the passing preflight.
        std::fs::write(&state_file, "status_ok").unwrap();
        assert_eq!(preflight(&engine, &fake_agy).await.unwrap(), unified_stamp);

        // 2. Next command (`agy models`) prints plain "Please sign in to view available models..."
        //    under a flapping connection -> command is stopped at once, cached pass is dropped,
        //    and NO prompted/untrusted latch holds the account.
        std::fs::write(&state_file, "models_please_sign_in").unwrap();
        let mut models_cmd = Command::new(&fake_agy);
        models_cmd.arg("models");
        let models_res = checked_output(&engine, &fake_agy, models_cmd, Duration::from_secs(5)).await;
        assert!(models_res.is_err(), "agy models error must still stop immediately");
        assert_ne!(
            latch_of(&engine, &Login::Primary, unified_stamp).map(|(k, p, _)| (k, p)),
            Some((Refusal::Untrusted, true)),
            "plain 'please sign in' from agy models must never write prompted:true"
        );

        // 3. Subsequent status check cannot reach Google -> Unavailable, no latch.
        std::fs::write(&state_file, "status_tls_err").unwrap();
        let status_unavail = preflight(&engine, &fake_agy).await;
        assert!(
            matches!(status_unavail, Err(Failure::Unavailable)),
            "status check after models error must run and return Unavailable, got {status_unavail:?}"
        );

        // 4. Status check passes when Google is reachable -> recovers without a new sign-in.
        std::fs::write(&state_file, "status_ok").unwrap();
        assert_eq!(
            preflight(&engine, &fake_agy).await.unwrap(),
            unified_stamp,
            "account must come back without a new sign-in"
        );

        // 5. Control: a real OAuth start in `agy models` still holds the account with prompted:true.
        std::fs::write(&state_file, "models_oauth_start").unwrap();
        let mut oauth_cmd = Command::new(&fake_agy);
        oauth_cmd.arg("models");
        let oauth_res = checked_output(&engine, &fake_agy, oauth_cmd, Duration::from_secs(5)).await;
        assert!(matches!(oauth_res, Err(Failure::SignedOut)));
        assert_eq!(
            latch_of(&engine, &Login::Primary, unified_stamp).map(|(k, p, _)| (k, p)),
            Some((Refusal::Untrusted, true)),
            "real OAuth start in agy models must still hold with prompted:true"
        );
        std::fs::write(&state_file, "status_ok").unwrap();
        assert!(
            matches!(user_preflight(&engine, &fake_agy).await, Err(Failure::SignedOut)),
            "real OAuth start must remain held even on manual Refresh"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn agy_untrusted_rapid_refresh_returns_cooldown_and_default_held_names_default() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let dir = std::env::temp_dir().join(format!("orgtree-agy-revfix-{}", crate::util::random_hex(6)));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("fake-agy.exe");
        std::fs::write(&exe, b"agy").unwrap();

        let prof_home = dir.join("google-1-home");
        let prof_tok = file_token_path(&prof_home);
        std::fs::create_dir_all(prof_tok.parent().unwrap()).unwrap();
        std::fs::write(&prof_tok, b"synthetic-profile-token").unwrap();
        let prof_stamp = profile_stamp(&prof_home).unwrap().unwrap();
        let prof_login = Login::Profile { id: "google-1".into(), home: prof_home };

        let engine = Engine::for_tests(dir.join("data"));
        let primary_stamp = Stamp((1 << 63) | 920);
        catalog_test_metadata(&engine, Ok(Some(primary_stamp)));
        set_test_version(&engine, &exe, "1.6.7");

        // Hold both primary and secondary as non-prompted untrusted.
        refuse_for(&engine, &Login::Primary, primary_stamp, Refusal::Untrusted);
        refuse_for(&engine, &prof_login, prof_stamp, Refusal::Untrusted);

        // 1. Refreshing secondary while default is held names the default account first
        //    and does not spend the secondary account's 30s cooldown.
        let calls = AtomicUsize::new(0);
        let err_default = preflight_core_with(&engine, &exe, &prof_login, false, true, |_, _| {
            calls.fetch_add(1, Ordering::SeqCst);
            Box::pin(async { Ok(output(0, b"Signed in as acct2@example.invalid (Google OAuth).\n", b"")) })
        }).await.unwrap_err();
        assert!(
            err_default.to_string().to_lowercase().contains("refresh the default google account first"),
            "expected default-first message, got: {err_default}"
        );
        assert_eq!(calls.load(Ordering::SeqCst), 0, "default-held refusal must not run profile check or burn cooldown");

        // 2. Once default is clear (simulated signed-out/absent so isolation check needs no primary CLI),
        //    a failed Refresh followed immediately by a second Refresh within 30s returns a cooldown error,
        //    NOT Failure::SignedOut.
        catalog_test_metadata(&engine, Ok(None));
        let first = preflight_core_with(&engine, &exe, &prof_login, false, true, |_, _| {
            calls.fetch_add(1, Ordering::SeqCst);
            Box::pin(async { Ok(output(1, b"", b"Error: could not verify saved credentials: dial tcp: no such host\n")) })
        }).await.unwrap_err();
        assert!(matches!(first, Failure::Unavailable));
        assert_eq!(calls.load(Ordering::SeqCst), 1);

        let second = preflight_core_with(&engine, &exe, &prof_login, false, true, |_, _| {
            calls.fetch_add(1, Ordering::SeqCst);
            Box::pin(async { Ok(output(0, b"Signed in as acct2@example.invalid (Google OAuth).\n", b"")) })
        }).await.unwrap_err();
        assert!(!matches!(second, Failure::SignedOut), "cooldown repeat must never return SignedOut, got {second:?}");
        assert!(
            second.to_string().to_lowercase().contains("30 seconds"),
            "cooldown error must tell the user to try again in 30 seconds, got: {second}"
        );
        assert_eq!(calls.load(Ordering::SeqCst), 1);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(windows)]
    fn write_case_fake_agy(dir: &Path, name: &str, cmd_body: &str) -> PathBuf {
        let p = dir.join(format!("{name}.cmd"));
        std::fs::write(&p, cmd_body).unwrap();
        p
    }

    #[cfg(not(windows))]
    fn write_case_fake_agy(dir: &Path, name: &str, sh_body: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let p = dir.join(format!("{name}.sh"));
        std::fs::write(&p, sh_body).unwrap();
        let mut perms = std::fs::metadata(&p).unwrap().permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(&p, perms).unwrap();
        p
    }

    #[tokio::test]
    async fn agy_fakecli_prompt_lines_and_multiline_oauth_url_hold_prompted_while_plain_errors_do_not() {
        let dir = std::env::temp_dir().join(format!("orgtree-agy-oauth-lines-{}", crate::util::random_hex(6)));
        std::fs::create_dir_all(&dir).unwrap();
        let unified_stamp = Stamp((1 << 63) | 970);

        // Shared list check: login_status_prompt and interactive_oauth_prompt agree on fakecli/1.6.7 prompts.
        for prompt_line in [
            "Authentication required. Please visit the URL to log in:",
            "Or, paste the authorization code here and press Enter:",
            "Opening your browser to sign in with Google...",
            "Open the following URL in your local browser to authenticate:",
            "https://accounts.google.com/o/oauth2/v2/auth?client_id=synthetic",
        ] {
            assert!(interactive_oauth_prompt(prompt_line.as_bytes()), "interactive_oauth_prompt must match: {prompt_line}");
            assert!(login_status_prompt(prompt_line.as_bytes()), "login_status_prompt must match: {prompt_line}");
        }
        for plain_line in [
            "Authentication required",
            "Authentication required (auth_required)",
            "Error: Please sign in to view available models. Launch the CLI without arguments to sign in.",
        ] {
            assert!(auth_prompt(plain_line.as_bytes()), "auth_prompt must still stop command: {plain_line}");
            assert!(!interactive_oauth_prompt(plain_line.as_bytes()), "plain error must NOT count as interactive OAuth: {plain_line}");
            assert!(!login_status_prompt(plain_line.as_bytes()), "plain error must NOT trigger login_status_prompt: {plain_line}");
        }

        // Helper: run `checked_output` after a passing preflight, then inspect latch state.
        // Uses `type`/`cat` on a prewritten payload file so multiline output arrives in one write.
        let run_case = |tag: &str, models_lines: &[&str]| {
            let dir = dir.clone();
            let tag = tag.to_string();
            let payload = format!("{}\n", models_lines.join("\n"));
            async move {
                let sub = dir.join(&tag);
                std::fs::create_dir_all(&sub).unwrap();
                let payload_path = sub.join("models-out.txt");
                std::fs::write(&payload_path, &payload).unwrap();
                #[cfg(windows)]
                let fake_agy = {
                    let body = format!(
                        "@echo off\r\nif \"%1\"==\"login\" goto :status\r\ntype \"{}\"\r\nexit /b 1\r\n\
                         :status\r\necho Signed in as user@example.invalid (Google OAuth).\r\nexit /b 0\r\n",
                        payload_path.display()
                    );
                    write_case_fake_agy(&sub, "fake-agy", &body)
                };
                #[cfg(not(windows))]
                let fake_agy = {
                    let body = format!(
                        "#!/bin/sh\nif [ \"$1\" = \"login\" ]; then echo 'Signed in as user@example.invalid (Google OAuth).'; exit 0; fi\n\
                         cat \"{}\"\nexit 1\n",
                        payload_path.display()
                    );
                    write_case_fake_agy(&sub, "fake-agy", &body)
                };
                let engine = Engine::for_tests(sub.join("data"));
                catalog_test_metadata(&engine, Ok(Some(unified_stamp)));
                assert_eq!(preflight(&engine, &fake_agy).await.unwrap(), unified_stamp);
                let mut cmd = Command::new(&fake_agy);
                cmd.arg("models");
                let res = checked_output(&engine, &fake_agy, cmd, Duration::from_secs(5)).await;
                let latch = latch_of(&engine, &Login::Primary, unified_stamp).map(|(k, p, _)| (k, p));
                (res, latch)
            }
        };

        // 1. Fake CLI line 1 alone -> held with prompted:true.
        let (r1, l1) = run_case("fakecli-line1", &["Authentication required. Please visit the URL to log in:"]).await;
        assert!(matches!(r1, Err(Failure::SignedOut)));
        assert_eq!(l1, Some((Refusal::Untrusted, true)), "fakecli line 1 must hold prompted:true");

        // 2. Fake CLI line 2 alone -> held with prompted:true.
        let (r2, l2) = run_case("fakecli-line2", &["Or, paste the authorization code here and press Enter:"]).await;
        assert!(matches!(r2, Err(Failure::SignedOut)));
        assert_eq!(l2, Some((Refusal::Untrusted, true)), "fakecli line 2 must hold prompted:true");

        // 3. Plain first line followed by a Google sign-in URL in the same output -> held with prompted:true.
        let (r3, l3) = run_case(
            "plain-then-url",
            &[
                "Authentication required",
                "https://accounts.google.com/o/oauth2/v2/auth?client_id=synthetic",
            ],
        ).await;
        assert!(matches!(r3, Err(Failure::SignedOut)));
        assert_eq!(l3, Some((Refusal::Untrusted, true)), "plain line + OAuth URL in same output must hold prompted:true");

        // 4. Three plain non-prompt errors -> stopped immediately, NOT held.
        for (tag, line) in [
            ("plain-auth-req", "Authentication required"),
            ("plain-session-auth-req", "Authentication required (auth_required)"),
            ("plain-models-signin", "Error: Please sign in to view available models. Launch the CLI without arguments to sign in."),
        ] {
            let (res, latch) = run_case(tag, &[line]).await;
            assert!(matches!(res, Err(Failure::Unavailable)), "{tag}: plain error must return Unavailable after dropping pass, got {res:?}");
            assert_eq!(latch, None, "{tag}: plain error must not hold account");
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn agy_auth_hold_wake_arms_once_on_not_held_to_held_and_skips_renewals() {
        let dir = std::env::temp_dir().join(format!("orgtree-agy-hold-wake-{}", crate::util::random_hex(6)));
        std::fs::create_dir_all(&dir).unwrap();
        let stamp = Stamp((1 << 63) | 970);

        let engine = Engine::for_tests(dir.clone());
        catalog_test_metadata(&engine, Ok(Some(stamp)));

        // 1. Network fault (`note_unhealthy` only) never arms a hold wake.
        note_unhealthy(&engine, &Login::Primary);
        assert!(!take_hold_wake(&engine, &Login::Primary), "transient fault must not arm hold wake");

        // 2. First not-held -> held (`Refused`) arms exactly one wake.
        refuse_for(&engine, &Login::Primary, stamp, Refusal::Refused);
        assert!(take_hold_wake(&engine, &Login::Primary), "first hold transition must arm hold wake");
        assert!(!take_hold_wake(&engine, &Login::Primary), "hold wake is one-shot");

        // 3. Five-minute recheck renewing the same hold does NOT re-arm, both in-memory and after restart.
        refuse_for(&engine, &Login::Primary, stamp, Refusal::Refused);
        assert!(!take_hold_wake(&engine, &Login::Primary), "in-memory hold renewal must not re-arm");
        let restarted = Engine::for_tests(dir.clone());
        catalog_test_metadata(&restarted, Ok(Some(stamp)));
        refuse_for(&restarted, &Login::Primary, stamp, Refusal::Refused);
        assert!(!take_hold_wake(&restarted, &Login::Primary), "post-restart renewal of persisted latch must not re-arm");

        // 4. After recovery (`release`), a new hold (`Prompted`) arms once again.
        release(&restarted, &Login::Primary);
        refuse_prompted_for(&restarted, &Login::Primary, stamp);
        assert!(take_hold_wake(&restarted, &Login::Primary), "new hold after release must arm hold wake");
        assert!(!take_hold_wake(&restarted, &Login::Primary));
        refuse_prompted_for(&restarted, &Login::Primary, stamp);
        assert!(!take_hold_wake(&restarted, &Login::Primary), "repeat prompted hold must not re-arm");

        // 5. Missing credential (`Ok(None)`) after recovery arms once and does not repeat.
        release(&restarted, &Login::Primary);
        catalog_test_metadata(&restarted, Ok(None));
        assert_eq!(blocked(&restarted), Some(Failure::SignedOut));
        assert!(take_hold_wake(&restarted, &Login::Primary), "first missing-credential hold must arm hold wake");
        assert_eq!(blocked(&restarted), Some(Failure::SignedOut));
        assert!(!take_hold_wake(&restarted, &Login::Primary), "repeated missing-credential check must not re-arm");

        let _ = std::fs::remove_dir_all(&dir);
    }
}

