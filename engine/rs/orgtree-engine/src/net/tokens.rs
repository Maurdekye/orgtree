//! Sealed installation-scoped Mail hub access tokens (Mail hub 2.10.0,
//! Orgtree 4.12.0; docket `mail-hub-secure-hubs-optional-access-tokens-requ`).
//!
//! Every token is sealed at rest via [`crate::mqtt::seal::seal_with_aad`]
//! (Windows DPAPI `CRYPTPROTECT_LOCAL_MACHINE` / Unix `0600` key in
//! `<data>/secrets/hub-tokens.key`), with AAD bound to the canonical hub URL
//! (or local host role). `ot.orgs.net` never stores hub tokens.
//!
//! All functions that touch raw tokens are `#[nolog]`, and `SecretToken`
//! redacts its `Debug` output.

use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use base64::Engine as _;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::engine::Engine;
use crate::mqtt::seal;

pub const HUB_TOKENS_KEY_FILE: &str = "hub-tokens.key";
pub const HUB_TOKENS_FILE: &str = "hub-tokens.json";
pub const LOCAL_MEMBER_FILE: &str = "mailhub-local-member.token";
pub const LOCAL_OPERATOR_FILE: &str = "mailhub-local-operator.token";
const TOKEN_MAX_LEN: usize = 512;
pub const UNREADABLE_CODE: &str = "hub_token_unreadable";
pub const UNREADABLE_DETAIL: &str = "Access token unreadable after machine move — re-enter token";
/// How often a held hub is softly re-probed via `/healthz` for auto-recovery
/// (e.g. when an operator switches `secure=false` on the hub).
pub const RECHECK_INTERVAL: Duration = Duration::from_secs(300);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LocalRole {
    Member,
    Operator,
}

impl LocalRole {
    #[nolog]
    pub fn filename(self) -> &'static str {
        match self {
            Self::Member => LOCAL_MEMBER_FILE,
            Self::Operator => LOCAL_OPERATOR_FILE,
        }
    }

    #[nolog]
    fn aad(self) -> &'static [u8] {
        match self {
            Self::Member => b"mailhub-local-token:member",
            Self::Operator => b"mailhub-local-token:operator",
        }
    }
}

/// Raw hub access token kept in memory only; never printed in `Debug`.
#[derive(Clone)]
pub struct SecretToken(String);

impl std::fmt::Debug for SecretToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SecretToken(*****)")
    }
}

impl SecretToken {
    #[nolog]
    pub fn new(raw: String) -> Self {
        Self(raw)
    }

    #[nolog]
    pub fn expose(&self) -> &str {
        &self.0
    }
}

/// Non-secret prefix hint matching Mail hub's `token_hint` (first 12 ASCII
/// characters for `mht1_` tokens, or up to 8 chars + ellipsis for custom ones).
#[nolog]
pub fn token_hint(raw: &str) -> String {
    let t = raw.trim();
    if t.starts_with("mht1_") {
        t.chars().take(12).collect()
    } else if t.len() <= 8 {
        format!("{}…", t.chars().take(4).collect::<String>())
    } else {
        format!("{}…", t.chars().take(8).collect::<String>())
    }
}

#[nolog]
pub fn validate_token_input(raw: &str) -> Result<String, String> {
    let t = raw.trim();
    if t.is_empty() {
        return Err("Access token must not be empty.".into());
    }
    if t.len() > TOKEN_MAX_LEN || !t.bytes().all(|b| b.is_ascii_graphic()) {
        return Err("Access token must be a single line of printable ASCII characters.".into());
    }
    Ok(t.to_string())
}

#[nolog]
pub fn canonical_url(addr: &str) -> String {
    super::normalize_address(addr)
}

/// Derive the canonical hub base URL from an outbound request URL by stripping
/// known hub endpoint suffixes (`/healthz`, `/api/...`, `/ui/...`).
#[nolog]
pub fn base_url_of(url: &reqwest::Url) -> String {
    let mut base = format!("{}://{}", url.scheme(), url.host_str().unwrap_or(""));
    if let Some(port) = url.port() {
        base.push(':');
        base.push_str(&port.to_string());
    }
    let path = url.path();
    let prefix = if let Some(p) = path.strip_suffix("/healthz") {
        p
    } else if let Some((p, _)) = path.split_once("/api/") {
        p
    } else if let Some((p, _)) = path.split_once("/ui/") {
        p
    } else if path == "/api" || path == "/ui" {
        ""
    } else {
        path.trim_end_matches('/')
    };
    base.push_str(prefix.trim_end_matches('/'));
    canonical_url(&base)
}

#[nolog]
fn entry_aad(canonical: &str) -> Vec<u8> {
    format!("mailhub-token:{canonical}").into_bytes()
}

/// Friendly human-readable description for a hub token refusal code.
#[nolog]
pub fn friendly_detail(code: &str, hub_detail: Option<&str>) -> String {
    match code {
        "hub_token_required" => "Access token required".into(),
        "hub_token_invalid" => "Access token invalid".into(),
        "hub_token_revoked" => "Access token revoked".into(),
        "hub_token_expired" => "Access token expired".into(),
        "hub_token_scope" => "This token is read-only (operator) and cannot be used for client connections — enter a member token.".into(),
        UNREADABLE_CODE => UNREADABLE_DETAIL.into(),
        _ => hub_detail
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| "Access token required".into()),
    }
}

/// Extract a recoverable `(code, friendly_detail)` pair when the hub refuses a
/// request with HTTP `403` and a `hub_token_*` error code (including
/// `hub_token_scope` per C3).
#[nolog]
pub fn parse_hub_token_error(status: u16, body: &Value) -> Option<(String, String)> {
    if status != 403 {
        return None;
    }
    let code = body["code"].as_str()?;
    if !code.starts_with("hub_token_") {
        return None;
    }
    let detail = friendly_detail(code, body["detail"].as_str());
    Some((code.to_string(), detail))
}

#[derive(Clone)]
struct Entry {
    token: Option<SecretToken>,
    hint: String,
    sealed_b64: String,
    unreadable: bool,
    updated_at: String,
}

#[derive(Clone)]
struct LocalEntry {
    id: String,
    token: Option<SecretToken>,
    hint: String,
    unreadable: bool,
    updated_at: String,
}

#[derive(Clone, Debug)]
pub struct TokenHold {
    pub code: String,
    pub detail: String,
    pub since: Instant,
    pub last_recheck: Instant,
}

/// Non-secret summary projected into `net::block` for the UI.
#[derive(Clone, Debug, Default)]
pub struct TokenMeta {
    pub set: bool,
    pub hint: Option<String>,
    pub unreadable: bool,
    pub managed: bool,
    pub hold: Option<(String, String)>,
}

#[derive(Default)]
struct Store {
    loaded: bool,
    secrets_dir: Option<PathBuf>,
    key: Option<seal::Key>,
    entries: HashMap<String, Entry>,
    local_member: Option<LocalEntry>,
    local_operator: Option<LocalEntry>,
    holds: HashMap<String, TokenHold>,
}

/// Per-Engine sealed hub token store + recoverable hold state.
#[derive(Default)]
pub struct HubTokens {
    inner: Mutex<Store>,
}

#[nolog]
fn write_secret_file(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("could not create {}: {e}", dir.display()))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
        }
    }
    let tmp = path.with_extension("tmp");
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts.open(&tmp).map_err(|e| format!("could not write {}: {e}", tmp.display()))?;
    f.write_all(bytes).and_then(|_| f.flush()).map_err(|e| format!("could not write {}: {e}", tmp.display()))?;
    drop(f);
    std::fs::rename(&tmp, path).map_err(|e| format!("could not save {}: {e}", path.display()))?;
    Ok(())
}

#[nolog]
fn read_local_file(dir: &Path, key: Option<&seal::Key>, role: LocalRole) -> Option<LocalEntry> {
    let path = dir.join(role.filename());
    let text = std::fs::read_to_string(&path).ok()?;
    let v: Value = serde_json::from_str(&text).ok()?;
    let id = v["id"].as_str().unwrap_or("").to_string();
    let hint = v["hint"].as_str().unwrap_or("").to_string();
    let updated_at = v["updated_at"].as_str().unwrap_or("").to_string();
    let sealed_b64 = v["sealed"].as_str().unwrap_or("");
    let raw = key
        .and_then(|k| base64::engine::general_purpose::STANDARD.decode(sealed_b64).ok().and_then(|b| seal::unseal_with_aad(k, role.aad(), &b).ok()))
        .and_then(|plain| String::from_utf8(plain).ok())
        .filter(|s| !s.is_empty());
    let unreadable = raw.is_none();
    if unreadable {
        tracing::warn!(role = ?role, "bundled mail hub local token is unreadable (machine move or key change); it will be re-provisioned");
    }
    Some(LocalEntry {
        id,
        token: raw.map(SecretToken::new),
        hint,
        unreadable,
        updated_at,
    })
}

impl HubTokens {
    /// Lazily load sealed hub tokens from `<data>/secrets` once per Engine.
    /// Unreadable entries never crash; external unreadable hubs enter a clear
    /// `hub_token_unreadable` hold and local tokens are flagged for auto-reprovision.
    #[nolog]
    pub fn ensure_loaded(&self, engine: &Engine) {
        let dir = engine.cfg.path("secrets");
        let mut st = self.inner.lock().unwrap_or_else(|p| p.into_inner());
        if st.loaded && st.secrets_dir.as_deref() == Some(dir.as_path()) {
            return;
        }
        st.loaded = true;
        st.secrets_dir = Some(dir.clone());
        st.entries.clear();
        st.local_member = None;
        st.local_operator = None;

        let has_files = dir.join(HUB_TOKENS_KEY_FILE).is_file()
            || dir.join(HUB_TOKENS_FILE).is_file()
            || dir.join(LOCAL_MEMBER_FILE).is_file()
            || dir.join(LOCAL_OPERATOR_FILE).is_file();
        if !has_files {
            return;
        }
        let key = match seal::load_or_create_named(&dir, HUB_TOKENS_KEY_FILE) {
            Ok(k) => Some(k),
            Err(e) => {
                tracing::warn!(error = %e, "hub-tokens sealing key could not be opened; stored hub tokens will need to be re-entered");
                None
            }
        };

        if let Ok(text) = std::fs::read_to_string(dir.join(HUB_TOKENS_FILE)) {
            if let Ok(doc) = serde_json::from_str::<Value>(&text) {
                if let Some(map) = doc["entries"].as_object() {
                    for (raw_url, val) in map {
                        let url = canonical_url(raw_url);
                        if url.is_empty() {
                            continue;
                        }
                        let hint = val["hint"].as_str().unwrap_or("").to_string();
                        let sealed_b64 = val["sealed"].as_str().unwrap_or("").to_string();
                        let updated_at = val["updated_at"].as_str().unwrap_or("").to_string();
                        let unsealed = key
                            .as_ref()
                            .and_then(|k| {
                                base64::engine::general_purpose::STANDARD
                                    .decode(&sealed_b64)
                                    .ok()
                                    .and_then(|b| seal::unseal_with_aad(k, &entry_aad(&url), &b).ok())
                            })
                            .and_then(|plain| String::from_utf8(plain).ok())
                            .filter(|s| !s.is_empty());
                        let unreadable = unsealed.is_none();
                        if unreadable {
                            tracing::warn!(hub = %url, "stored mail hub access token could not be unsealed (machine move or altered file)");
                            let now = Instant::now();
                            st.holds.insert(
                                url.clone(),
                                TokenHold {
                                    code: UNREADABLE_CODE.to_string(),
                                    detail: UNREADABLE_DETAIL.to_string(),
                                    since: now,
                                    last_recheck: now,
                                },
                            );
                        }
                        st.entries.insert(
                            url,
                            Entry {
                                token: unsealed.map(SecretToken::new),
                                hint,
                                sealed_b64,
                                unreadable,
                                updated_at,
                            },
                        );
                    }
                }
            }
        }

        st.local_member = read_local_file(&dir, key.as_ref(), LocalRole::Member);
        st.local_operator = read_local_file(&dir, key.as_ref(), LocalRole::Operator);
        st.key = key;
    }

    #[nolog]
    fn ensure_key_locked<'a>(st: &'a mut Store, dir: &Path) -> Result<&'a seal::Key, String> {
        if st.key.is_none() {
            let k = match seal::load_or_create_named(dir, HUB_TOKENS_KEY_FILE) {
                Ok(k) => k,
                Err(_) => seal::replace_named(dir, HUB_TOKENS_KEY_FILE)?,
            };
            st.key = Some(k);
        }
        Ok(st.key.as_ref().expect("key present"))
    }

    #[nolog]
    fn save_external_locked(st: &Store, dir: &Path) -> Result<(), String> {
        let mut map = serde_json::Map::new();
        let mut urls: Vec<&String> = st.entries.keys().collect();
        urls.sort();
        for url in urls {
            let e = &st.entries[url];
            map.insert(
                url.clone(),
                json!({
                    "hint": e.hint,
                    "sealed": e.sealed_b64,
                    "updated_at": e.updated_at,
                }),
            );
        }
        let body = serde_json::to_vec_pretty(&json!({ "version": 1, "entries": map }))
            .map_err(|e| format!("could not encode hub tokens: {e}"))?;
        write_secret_file(&dir.join(HUB_TOKENS_FILE), &body)
    }

    /// True when `canonical` is the address of this computer's bundled hub.
    #[nolog]
    pub fn is_local_hub(engine: &Engine, canonical: &str) -> bool {
        if let Some(hosted) = engine.hub.address.load_full() {
            if canonical_url(&hosted) == canonical {
                return true;
            }
        }
        let cfg = engine.hub.hosting_config();
        let port = cfg["port"].as_u64().unwrap_or(crate::mailhub::DEFAULT_PORT as u64);
        canonical_url(&format!("http://127.0.0.1:{port}")) == canonical
    }

    /// Outbound `member` token for `addr` (local member token for the bundled
    /// hub, else sealed external hub token).
    #[nolog]
    pub fn token_for(&self, engine: &Engine, addr: &str) -> Option<String> {
        self.ensure_loaded(engine);
        let canonical = canonical_url(addr);
        let st = self.inner.lock().unwrap_or_else(|p| p.into_inner());
        if Self::is_local_hub(engine, &canonical) {
            if let Some(t) = st.local_member.as_ref().and_then(|e| e.token.as_ref()) {
                return Some(t.expose().to_string());
            }
        }
        st.entries.get(&canonical).and_then(|e| e.token.as_ref()).map(|t| t.expose().to_string())
    }

    /// Outbound token derived from a full outbound request URL.
    #[nolog]
    pub fn token_for_url(&self, engine: &Engine, url: &reqwest::Url) -> Option<String> {
        let base = base_url_of(url);
        self.token_for(engine, &base)
    }

    /// SHA-256 fingerprint of the current token for `addr`, used by stream
    /// carriers to detect rotation/removal without logging raw tokens.
    #[nolog]
    pub fn token_fingerprint(&self, engine: &Engine, addr: &str) -> Option<[u8; 32]> {
        self.token_for(engine, addr).map(|t| Sha256::digest(t.as_bytes()).into())
    }

    /// Bundled hub's dedicated read-only `operator` token.
    #[nolog]
    pub fn local_operator_token(&self, engine: &Engine) -> Option<String> {
        self.ensure_loaded(engine);
        let st = self.inner.lock().unwrap_or_else(|p| p.into_inner());
        st.local_operator.as_ref().and_then(|e| e.token.as_ref()).map(|t| t.expose().to_string())
    }

    /// `(id, hint)` of a readable managed local token, if provisioned.
    #[nolog]
    pub fn local_info(&self, engine: &Engine, role: LocalRole) -> Option<(String, String)> {
        self.ensure_loaded(engine);
        let st = self.inner.lock().unwrap_or_else(|p| p.into_inner());
        let entry = match role {
            LocalRole::Member => st.local_member.as_ref(),
            LocalRole::Operator => st.local_operator.as_ref(),
        }?;
        if entry.unreadable || entry.token.is_none() {
            return None;
        }
        Some((entry.id.clone(), entry.hint.clone()))
    }

    /// Whether `id` is one of Orgtree's two managed local tokens.
    #[nolog]
    pub fn is_managed_local_id(&self, engine: &Engine, id: &str) -> bool {
        self.ensure_loaded(engine);
        let st = self.inner.lock().unwrap_or_else(|p| p.into_inner());
        st.local_member.as_ref().is_some_and(|e| !e.id.is_empty() && e.id == id)
            || st.local_operator.as_ref().is_some_and(|e| !e.id.is_empty() && e.id == id)
    }

    /// Seal and persist one of the bundled hub's two local tokens.
    #[nolog]
    pub fn save_local(&self, engine: &Engine, role: LocalRole, id: &str, raw_token: &str) -> Result<(), String> {
        let token = validate_token_input(raw_token)?;
        self.ensure_loaded(engine);
        let dir = engine.cfg.path("secrets");
        let mut st = self.inner.lock().unwrap_or_else(|p| p.into_inner());
        let key = Self::ensure_key_locked(&mut st, &dir)?;
        let sealed = seal::seal_with_aad(key, role.aad(), token.as_bytes())?;
        let sealed_b64 = base64::engine::general_purpose::STANDARD.encode(sealed);
        let hint = token_hint(&token);
        let updated_at = crate::util::now_iso();
        let body = serde_json::to_vec_pretty(&json!({
            "version": 1,
            "id": id,
            "hint": hint,
            "sealed": sealed_b64,
            "updated_at": updated_at,
        }))
        .map_err(|e| format!("could not encode local hub token: {e}"))?;
        write_secret_file(&dir.join(role.filename()), &body)?;
        let entry = LocalEntry {
            id: id.to_string(),
            token: Some(SecretToken::new(token)),
            hint,
            unreadable: false,
            updated_at,
        };
        match role {
            LocalRole::Member => {
                st.local_member = Some(entry);
                if let Some(hosted) = engine.hub.address.load_full() {
                    st.holds.remove(&canonical_url(&hosted));
                }
            }
            LocalRole::Operator => st.local_operator = Some(entry),
        }
        Ok(())
    }

    /// Seal and persist an external hub's `member` token; returns `(canonical_url, token_hint)`.
    #[nolog]
    pub fn set_external(&self, engine: &Engine, addr: &str, raw_token: &str) -> Result<(String, String), String> {
        let canonical = canonical_url(addr);
        if canonical.is_empty() {
            return Err("Hub address must not be empty.".into());
        }
        let token = validate_token_input(raw_token)?;
        self.ensure_loaded(engine);
        let dir = engine.cfg.path("secrets");
        let mut st = self.inner.lock().unwrap_or_else(|p| p.into_inner());
        let key = Self::ensure_key_locked(&mut st, &dir)?;
        let sealed = seal::seal_with_aad(key, &entry_aad(&canonical), token.as_bytes())?;
        let sealed_b64 = base64::engine::general_purpose::STANDARD.encode(sealed);
        let hint = token_hint(&token);
        let updated_at = crate::util::now_iso();
        st.entries.insert(
            canonical.clone(),
            Entry {
                token: Some(SecretToken::new(token)),
                hint: hint.clone(),
                sealed_b64,
                unreadable: false,
                updated_at,
            },
        );
        Self::save_external_locked(&st, &dir)?;
        st.holds.remove(&canonical);
        Ok((canonical, hint))
    }

    /// Remove an external hub's stored token.
    #[nolog]
    pub fn delete_external(&self, engine: &Engine, addr: &str) -> Result<String, String> {
        let canonical = canonical_url(addr);
        if canonical.is_empty() {
            return Err("Hub address must not be empty.".into());
        }
        self.ensure_loaded(engine);
        let dir = engine.cfg.path("secrets");
        let mut st = self.inner.lock().unwrap_or_else(|p| p.into_inner());
        st.entries.remove(&canonical);
        if dir.join(HUB_TOKENS_FILE).is_file() || !st.entries.is_empty() {
            Self::save_external_locked(&st, &dir)?;
        }
        st.holds.remove(&canonical);
        Ok(canonical)
    }

    /// Non-secret status projected into `net::block`.
    #[nolog]
    pub fn meta_for(&self, engine: &Engine, addr: &str, is_local_id: bool) -> TokenMeta {
        self.ensure_loaded(engine);
        let canonical = canonical_url(addr);
        let st = self.inner.lock().unwrap_or_else(|p| p.into_inner());
        let hold = st.holds.get(&canonical).map(|h| (h.code.clone(), h.detail.clone()));
        if is_local_id || Self::is_local_hub(engine, &canonical) {
            if let Some(lm) = &st.local_member {
                return TokenMeta {
                    set: lm.token.is_some(),
                    hint: (!lm.hint.is_empty()).then(|| lm.hint.clone()),
                    unreadable: lm.unreadable,
                    managed: true,
                    hold,
                };
            }
            return TokenMeta {
                set: false,
                hint: None,
                unreadable: false,
                managed: true,
                hold,
            };
        }
        match st.entries.get(&canonical) {
            Some(e) => TokenMeta {
                set: e.token.is_some(),
                hint: (!e.hint.is_empty()).then(|| e.hint.clone()),
                unreadable: e.unreadable,
                managed: false,
                hold,
            },
            None => TokenMeta {
                set: false,
                hint: None,
                unreadable: false,
                managed: false,
                hold,
            },
        }
    }

    /// Enter or update a recoverable token hold for `addr`. Returns `true` if
    /// the hold was newly entered or its code/detail changed.
    #[nolog]
    pub fn set_hold(&self, addr: &str, code: &str, detail: &str) -> bool {
        let canonical = canonical_url(addr);
        if canonical.is_empty() {
            return false;
        }
        let mut st = self.inner.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(prev) = st.holds.get(&canonical) {
            if prev.code == code && prev.detail == detail {
                return false;
            }
        }
        let now = Instant::now();
        st.holds.insert(
            canonical,
            TokenHold {
                code: code.to_string(),
                detail: detail.to_string(),
                since: now,
                last_recheck: now,
            },
        );
        true
    }

    /// Clear any active hold for `addr`. Returns `true` if a hold was removed.
    #[nolog]
    pub fn clear_hold(&self, addr: &str) -> bool {
        let canonical = canonical_url(addr);
        let mut st = self.inner.lock().unwrap_or_else(|p| p.into_inner());
        st.holds.remove(&canonical).is_some()
    }

    /// Clear a retryable hold (preserving `hub_token_unreadable`, which needs a
    /// new token to be entered). Returns `Err` if unreadable.
    #[nolog]
    pub fn clear_hold_for_retry(&self, addr: &str) -> Result<bool, String> {
        let canonical = canonical_url(addr);
        let mut st = self.inner.lock().unwrap_or_else(|p| p.into_inner());
        if st.holds.get(&canonical).is_some_and(|h| h.code == UNREADABLE_CODE) {
            return Err(UNREADABLE_DETAIL.into());
        }
        Ok(st.holds.remove(&canonical).is_some())
    }

    #[nolog]
    pub fn hold_for(&self, addr: &str) -> Option<(String, String)> {
        let canonical = canonical_url(addr);
        let st = self.inner.lock().unwrap_or_else(|p| p.into_inner());
        st.holds.get(&canonical).map(|h| (h.code.clone(), h.detail.clone()))
    }

    #[nolog]
    pub fn is_held(&self, addr: &str) -> bool {
        self.hold_for(addr).is_some()
    }

    /// Addresses whose hold is due for the low-frequency `/healthz` recovery
    /// probe (e.g. hub flipped `secure=false`). Marks them rechecked immediately.
    #[nolog]
    pub fn take_due_rechecks(&self, interval: Duration) -> Vec<String> {
        let now = Instant::now();
        let mut st = self.inner.lock().unwrap_or_else(|p| p.into_inner());
        let mut out = Vec::new();
        for (url, hold) in st.holds.iter_mut() {
            if now.duration_since(hold.last_recheck) >= interval {
                hold.last_recheck = now;
                out.push(url.clone());
            }
        }
        out
    }
}
