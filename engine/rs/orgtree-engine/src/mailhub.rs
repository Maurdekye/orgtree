//! The bundled mail hub: the pinned orgtree-mailhub product (v2: one binary,
//! `orgtree-mailhub.exe serve`, configured through its own `HUB_*`
//! variables), run as a child of this engine. Its records live in its own
//! database of the engine's PostgreSQL cluster (role and database
//! `orgtree_mailhub`, made once, docs/rust-engine/mailhub-v2-hosting.md);
//! its settings in `<data>/mailhub-hosting.json` and its files in
//! `<data>/mailhub`: the same folder the earlier hubs used, whose
//! `hub.sqlite3` v2 imports at its first start (keeping the file).
//!
//! The engine's job object ends the child with the engine. A pid file is
//! never used to kill anything: in a copied data folder it names someone
//! else's process.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use arc_swap::{ArcSwap, ArcSwapOption};
use serde_json::{json, Map, Value};
use tokio::process::Command;
use tokio_util::sync::CancellationToken;

use crate::engine::Engine;

pub const DEFAULT_PORT: u16 = 7370;
pub const DEFAULT_ATTACHMENT_MAX: u64 = 1024 * 1024 * 1024;
/// Mail hub 2.4.0 translation (docket mail-hub-hubchat-automatic-translation-between-u):
/// the hub's own defaults, and the most a month may be allowed to cost.
pub const TRANSLATE_DEFAULT_MODEL: &str = "claude-haiku-5-5";
const TRANSLATE_DEFAULT_LIMIT_USD: f64 = 5.0;
const TRANSLATE_LIMIT_MAX_USD: f64 = 100_000.0;
const TRANSLATE_KEY_MAX: usize = 512;
/// the hub's relay-only public listener (its default `HUB_PUBLIC_PORT`)
pub const PUBLIC_LISTENER_PORT: u16 = 7371;
/// who may reach the relay-only door (`public_scope`)
pub const PUBLIC_SCOPES: [&str; 3] = ["tailnet", "lan", "all"];
/// the longest retention the settings accept
const KEEP_FOREVER_DAYS: i64 = 36500;
const LOG_ROTATE_BYTES: u64 = 5 * 1024 * 1024;
/// The hub's own login role and database in the engine's cluster.
pub const HUB_ROLE: &str = "orgtree_mailhub";
pub const HUB_DB: &str = "orgtree_mailhub";
/// Connections the hub may hold (the cluster allows 200; the engine's pool
/// keeps the rest).
const HUB_DB_POOL: &str = "8";

/// Where the hub keeps its records: the connection URL (no password in it)
/// and the role's password, which only ever travels in the child's
/// environment. Never printed whole.
pub struct HubDb {
    url: String,
    password: String,
    /// the PostgreSQL programs, for the copy made before an upgrade (`hub_backup`)
    bin: PathBuf,
}

impl HubDb {
    #[nolog]
    fn source(&self) -> crate::hub_backup::Source<'_> {
        crate::hub_backup::Source { url: &self.url, password: &self.password, bin: &self.bin }
    }
}

impl std::fmt::Debug for HubDb {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HubDb").field("url", &self.url).field("password", &"*****").finish()
    }
}

#[derive(Clone, Debug, Default)]
pub struct HubState {
    pub running: bool,
    pub healthy: bool,
    pub port: u16,
    pub exposed: bool,
    pub error: Option<String>,
    /// where the relay-only door listens (None: closed)
    pub door: Option<String>,
    /// the door is for the Tailscale network only, but this PC has no
    /// Tailscale address yet: it opens when one appears (`phone::reconcile_door`)
    pub door_waiting: bool,
}

/// The running child: `stop` asks it to end, `exited` says it has.
struct Run {
    stop: CancellationToken,
    exited: CancellationToken,
}

#[derive(Default)]
pub struct MailHub {
    pub state: ArcSwap<HubState>,
    config: ArcSwap<Value>,
    run: ArcSwapOption<Run>,
    /// where the hub answers once healthy: the org client's local hub
    pub address: ArcSwapOption<String>,
    /// the hub's database, prepared once at the engine's start
    db: ArcSwapOption<HubDb>,
    /// why it could not be prepared, for the settings page
    db_error: ArcSwapOption<String>,
    /// one stop-and-start at a time (settings saved, the door's address moved)
    lifecycle: tokio::sync::Mutex<()>,
    /// serialize lazy provisioning / reprovisioning of the two bundled local tokens
    local_token_lock: tokio::sync::Mutex<()>,
    /// rate-limit forced reprovisioning on 403
    last_reprovision: std::sync::Mutex<Option<std::time::Instant>>,
}

#[logged]
impl MailHub {
    /// The desktop's tray line (`/api/desktop/status`).
    pub fn status(&self) -> Value {
        let s = self.state.load();
        let mut v = json!({ "running": s.running, "healthy": s.healthy, "port": s.port, "exposed": s.exposed });
        if let Some(e) = &s.error {
            v["error"] = json!(e);
        }
        v
    }

    /// The saved hosting settings.
    pub fn hosting_config(&self) -> Arc<Value> {
        self.config.load_full()
    }

    fn set(&self, f: impl Fn(&mut HubState)) {
        self.state.rcu(|cur| {
            let mut s = HubState::clone(cur);
            f(&mut s);
            s
        });
    }
}

/// The copied data of a scratch run holds real identities and a real hub
/// store: it never hosts the hub (or reaches any hub).
#[logged]
pub fn safe_start() -> bool {
    std::env::var("ORGTREE_ENGINE_SAFE_START").as_deref() == Ok("1")
}

/// Whether this run hosts the hub: never in a safe start, except a rig run
/// that asked for its own loopback hub (`rig::hub`).
#[logged]
pub fn hosts() -> bool {
    !safe_start() || crate::rig::hub()
}

/// Before the hub's first start: its login role and its own database in the
/// engine's cluster, made once (the engine holds the cluster's admin role),
/// the role's password kept with the cluster's other secrets. Any other
/// login role is kept out of the engine's database. A failure is shown in
/// the hub's settings, never stops the engine.
#[nolog]
pub async fn prepare_database(engine: &Engine, cluster: &crate::pg::Cluster) {
    if !hosts() {
        return;
    }
    match ensure_database(cluster).await {
        Ok(db) => engine.hub.db.store(Some(Arc::new(db))),
        Err(e) => {
            tracing::warn!(error = %format!("{e:#}"), "the mail hub's database could not be prepared");
            engine.hub.db_error.store(Some(Arc::new(format!("the mail hub's database could not be prepared: {e:#}"))));
        }
    }
}

#[nolog]
async fn ensure_database(cluster: &crate::pg::Cluster) -> anyhow::Result<HubDb> {
    let creds_file = cluster.cluster_dir.join("secrets").join("credentials.json");
    let mut creds: Value =
        std::fs::read_to_string(&creds_file).ok().and_then(|t| serde_json::from_str(&t).ok()).filter(Value::is_object).unwrap_or_else(|| json!({}));
    let stored = creds.get(HUB_ROLE).and_then(Value::as_str).filter(|p| !p.is_empty()).map(str::to_string);
    let (client, conn) = cluster.connect_config("postgres").connect(tokio_postgres::NoTls).await?;
    let task = tokio::spawn(conn);
    let made = async {
        let role = client.query_opt("SELECT 1 FROM pg_roles WHERE rolname = $1", &[&HUB_ROLE]).await?.is_some();
        let password = match (stored, role) {
            (Some(p), true) => p,
            _ => {
                let p = crate::util::random_hex(32);
                // kept before the role takes it: a start cut short in between
                // sets it again next time
                creds[HUB_ROLE] = json!(p);
                let tmp = creds_file.with_extension("tmp");
                std::fs::write(&tmp, serde_json::to_vec_pretty(&creds)?)?;
                std::fs::rename(&tmp, &creds_file)?;
                // hex, so no quoting is needed (PASSWORD takes no parameter)
                let verb = if role { "ALTER" } else { "CREATE" };
                client.batch_execute(&format!("{verb} ROLE {HUB_ROLE} LOGIN PASSWORD '{p}'")).await?;
                p
            }
        };
        // closed for an older version that could not have gone on with it (backup/restore.rs, `hub_for_old`)
        if client.query_opt("SELECT 1 FROM pg_database WHERE datname = $1 AND NOT datallowconn", &[&HUB_DB]).await?.is_some() {
            client.batch_execute(&format!("ALTER DATABASE {HUB_DB} ALLOW_CONNECTIONS true")).await?;
        }
        if client.query_opt("SELECT 1 FROM pg_database WHERE datname = $1", &[&HUB_DB]).await?.is_none() {
            client
                .batch_execute(&format!(
                    "CREATE DATABASE {HUB_DB} OWNER {HUB_ROLE} TEMPLATE template0 ENCODING 'UTF8' LC_COLLATE 'C' LC_CTYPE 'C'"
                ))
                .await?;
        }
        client.batch_execute(&format!("REVOKE CONNECT ON DATABASE {} FROM PUBLIC", crate::pg::ENGINE_DB)).await?;
        anyhow::Ok(HubDb { url: format!("postgres://{HUB_ROLE}@127.0.0.1:{}/{HUB_DB}", cluster.port), password, bin: cluster.bin.clone() })
    }
    .await;
    drop(client);
    task.abort();
    made
}

fn default_config() -> Value {
    json!({ "version": 2, "port": DEFAULT_PORT, "bind": "127.0.0.1", "name": "", "slug": "", "retention_days": null,
            "org_retention_days": 45, "public_listener": false, "public_scope": "all", "max_attachment_bytes": DEFAULT_ATTACHMENT_MAX,
            "secure": false, "translation": default_translation() })
}

/// Off, English for senders who set no language, Claude Haiku 5.5, $5 a
/// month, and agents' mail untranslated (user 2026-11-01 16:12Z).
fn default_translation() -> Value {
    json!({ "enabled": false, "default_language": "en", "model": TRANSLATE_DEFAULT_MODEL,
            "monthly_limit_usd": TRANSLATE_DEFAULT_LIMIT_USD, "translate_agents": false })
}

/// A BCP 47-shaped tag, as the hub takes it (`translate::valid_language`):
/// a 2-3 letter language, then subtags of 2-8 letters or digits. Also the
/// filter on a person's language from any hub's roster (`net::language_in`).
pub(crate) fn valid_language(tag: &str) -> bool {
    let mut parts = tag.split('-');
    let first = parts.next().unwrap_or("");
    tag.len() <= 35
        && (2..=3).contains(&first.len())
        && first.bytes().all(|b| b.is_ascii_alphabetic())
        && parts.all(|p| (2..=8).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_alphanumeric()))
}

/// The hub's translation settings (its runtime file's `translation`): on or
/// off, the language taken for senders who set none, the model, the month's
/// limit in US dollars and whether agents' mail is translated too (Mail hub
/// 2.4.0 `translate_agents`). The key is not here: it has its own file.
fn validate_translation(raw: Option<&Value>) -> Result<Value, String> {
    let t = match raw {
        None | Some(Value::Null) => return Ok(default_translation()),
        Some(Value::Object(t)) => t,
        Some(_) => return Err("translation must be an object".into()),
    };
    let enabled = match t.get("enabled") {
        None => false,
        Some(v) => v.as_bool().ok_or("translation.enabled must be a boolean")?,
    };
    let language = match t.get("default_language") {
        None => "en".to_string(),
        Some(v) => v
            .as_str()
            .filter(|l| valid_language(l))
            .ok_or("translation.default_language must be a language tag such as en or he")?
            .to_string(),
    };
    let model = match t.get("model") {
        None => TRANSLATE_DEFAULT_MODEL.to_string(),
        Some(v) => v
            .as_str()
            .filter(|m| !m.is_empty() && m.len() <= 100 && m.bytes().all(|b| b.is_ascii_graphic()))
            .ok_or("translation.model must be a model id such as claude-haiku-5-5")?
            .to_string(),
    };
    let limit = match t.get("monthly_limit_usd") {
        None => TRANSLATE_DEFAULT_LIMIT_USD,
        Some(v) => v
            .as_f64()
            .filter(|x| x.is_finite() && (0.0..=TRANSLATE_LIMIT_MAX_USD).contains(x))
            .ok_or("translation.monthly_limit_usd must be a number of US dollars from 0 to 100000")?,
    };
    let agents = match t.get("translate_agents") {
        None => false,
        Some(v) => v.as_bool().ok_or("translation.translate_agents must be a boolean")?,
    };
    Ok(json!({ "enabled": enabled, "default_language": language, "model": model, "monthly_limit_usd": limit,
               "translate_agents": agents }))
}

/// The hosting settings on the hub's own model: port, bind, name, retention.
#[logged]
pub fn validate(raw: &Value) -> Result<Value, String> {
    let Some(o) = raw.as_object() else { return Err("hub hosting configuration must be an object".into()) };
    if o.get("version").map(|v| v != &json!(2)).unwrap_or(false) {
        return Err("unsupported hub hosting configuration version".into());
    }
    let port = match o.get("port") {
        None => DEFAULT_PORT as i64,
        Some(v) => v.as_i64().filter(|p| (1..=65535).contains(p)).ok_or("port must be an integer between 1 and 65535")?,
    };
    let bind = o.get("bind").and_then(Value::as_str).unwrap_or("127.0.0.1");
    if bind != "127.0.0.1" && bind != "0.0.0.0" {
        return Err("bind must be 127.0.0.1 or 0.0.0.0".into());
    }
    let name = o.get("name").and_then(Value::as_str).unwrap_or("").trim().to_string();
    if name.contains(['\r', '\n', '\0']) {
        return Err("name must be a single line".into());
    }
    // the hub's short name in feed mentions (Mail hub 2.14.0); empty: the hub makes one from its name
    let slug = match o.get("slug") {
        None | Some(Value::Null) => "",
        Some(v) => v.as_str().map(str::trim).ok_or("slug must be text")?,
    };
    if !slug.is_empty() && !crate::domain::hub_names::valid_hub_slug(slug) {
        return Err(crate::domain::hub_names::HUB_SLUG_RULE.into());
    }
    let retention = match o.get("retention_days") {
        None | Some(Value::Null) => Value::Null,
        Some(v) => json!(v
            .as_i64()
            .filter(|d| (1..=KEEP_FOREVER_DAYS).contains(d))
            .ok_or("retention_days must be null (keep forever) or an integer number of days")?),
    };
    let org_retention = match o.get("org_retention_days") {
        None => 45,
        Some(v) => v.as_i64().filter(|d| (1..=3650).contains(d)).ok_or("org_retention_days must be an integer number of days")?,
    };
    let public = match o.get("public_listener") {
        None => false,
        Some(v) => v.as_bool().ok_or("public_listener must be a boolean")?,
    };
    // who may reach the door: "tailnet" (bound to this PC's Tailscale
    // address), "lan" (every address, the firewall rule limited to the local
    // subnet) or "all" (every address; what the switch did before 4.1)
    let scope = match o.get("public_scope") {
        None | Some(Value::Null) => "all",
        Some(v) => v.as_str().filter(|s| PUBLIC_SCOPES.contains(s)).ok_or("public_scope must be tailnet, lan or all")?,
    };
    let attachment_max = match o.get("max_attachment_bytes") {
        None => DEFAULT_ATTACHMENT_MAX,
        Some(v) => v.as_u64().filter(|n| *n > 0 && *n <= 9_007_199_254_740_991)
            .ok_or("max_attachment_bytes must be a positive safe integer number of bytes")?,
    };
    let secure = match o.get("secure") {
        None => false,
        Some(v) => v.as_bool().ok_or("secure must be a boolean")?,
    };
    let translation = validate_translation(o.get("translation"))?;
    let mut out = json!({ "version": 2, "port": port, "bind": bind, "name": name, "slug": slug, "retention_days": retention,
                          "org_retention_days": org_retention, "public_listener": public, "public_scope": scope,
                          "max_attachment_bytes": attachment_max, "secure": secure, "translation": translation });
    if let Some(m) = o.get("migrated").filter(|m| m.is_object()) {
        out["migrated"] = m.clone();
    }
    Ok(out)
}

fn config_path(engine: &Engine) -> PathBuf {
    engine.cfg.path("mailhub-hosting.json")
}

fn data_dir(engine: &Engine) -> PathBuf {
    engine.cfg.path("mailhub")
}

/// Why the hub stopped, from what this run wrote to hub.log (`start` on, its
/// last 16 KB): the last fatal line ("orgtree-mailhub: …", or a panic with its
/// message), at most 300 bytes. None when there is none, e.g. a hub killed from
/// outside.
#[logged]
fn exit_reason(log_path: &Path, start: u64) -> Option<String> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(log_path).ok()?;
    let len = f.metadata().ok()?.len();
    let from = len.saturating_sub(16 * 1024).max(start);
    f.seek(SeekFrom::Start(from)).ok()?;
    let mut buf = Vec::new();
    f.take(len.saturating_sub(from)).read_to_end(&mut buf).ok()?;
    let text = String::from_utf8_lossy(&buf);
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let i = lines.iter().rposition(|l| l.starts_with("orgtree-mailhub:") || l.contains(" panicked at "))?;
    let mut why = lines[i].trim_start_matches("orgtree-mailhub:").trim().to_string();
    if lines[i].contains(" panicked at ") {
        if let Some(message) = lines.get(i + 1).filter(|l| !l.starts_with("note: ")) {
            why = format!("{why} {message}");
        }
    }
    Some(crate::trace::cut(&why, 300).to_string())
}

/// The settings a saved file gives, or the defaults when it does not pass.
#[logged]
fn config_from(saved: &Value) -> Value {
    validate(saved).unwrap_or_else(|e| {
        tracing::warn!(error = %e, "mailhub-hosting.json is invalid; using the defaults until it is saved again");
        default_config()
    })
}

/// What the hub is called, for its process (Mail hub 2.14.0): the name the user gave it, else this computer's, which
/// the hub is told apart by `HUB_NAME_FROM`: a name typed later replaces a short name made from it, and mail never
/// tells it to others. `HUB_SLUG`: the short name the user set. A hub never fails to start for its name here.
#[nolog]
fn name_env(cfg: &Value, computer: &str) -> [(&'static str, Option<String>); 4] {
    let text = |k: &str| Some(cfg[k].as_str().unwrap_or("").trim().to_string()).filter(|s| !s.is_empty());
    let typed = text("name");
    [
        ("HUB_NAME_FROM", typed.is_none().then(|| "computer".to_string())),
        ("HUB_NAME", typed.or_else(|| Some(computer.to_string()))),
        ("HUB_SLUG", text("slug")),
        ("HUB_SLUG_FALLBACK", Some("mail-hub".to_string())),
    ]
}

#[nolog]
fn set_name_env(cmd: &mut Command, cfg: &Value) {
    for (k, v) in name_env(cfg, &computer_name()) {
        match v {
            Some(v) => cmd.env(k, v),
            None => cmd.env_remove(k),
        };
    }
}

/// This computer's name, never empty.
#[nolog]
fn computer_name() -> String {
    let clean = |s: String| Some(s.chars().filter(|c| !c.is_control()).collect::<String>().trim().to_string()).filter(|s| !s.is_empty());
    #[cfg(windows)]
    let raw = std::env::var("COMPUTERNAME").ok();
    #[cfg(unix)]
    let raw = {
        let mut buf = [0u8; 256];
        // SAFETY: the buffer is ours and one byte longer than the length given, so it stays NUL-terminated
        let ok = unsafe { libc::gethostname(buf.as_mut_ptr() as *mut libc::c_char, buf.len() - 1) } == 0;
        ok.then(|| String::from_utf8_lossy(&buf[..buf.iter().position(|b| *b == 0).unwrap_or(buf.len())]).into_owned())
    };
    raw.and_then(clean).unwrap_or_else(|| "Mail hub".into())
}

#[logged]
fn load_config(engine: &Engine) -> Value {
    let path = config_path(engine);
    match std::fs::read_to_string(&path).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()) {
        Some(v) => config_from(&v),
        None => {
            let d = default_config();
            let _ = save_config(engine, &d);
            d
        }
    }
}

#[logged]
fn save_config(engine: &Engine, config: &Value) -> std::io::Result<()> {
    let path = config_path(engine);
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, serde_json::to_string_pretty(config).unwrap_or_default() + "\n")?;
    std::fs::rename(&tmp, &path)
}

/// What the running hub reads at each use (`HUB_RUNTIME_CONFIG_FILE`), so
/// a change to it needs no restart: the attachment limit, translation
/// settings (Mail hub 2.4.0), and access-token enforcement (Mail hub 2.10.0).
fn runtime_settings(config: &Value) -> Value {
    json!({
        "max_attachment_bytes": config["max_attachment_bytes"],
        "translation": config["translation"],
        "secure": config["secure"].as_bool().unwrap_or(false),
    })
}

/// Shared with the child through a path, never a remotely writable admin route.
#[logged]
fn save_runtime_file(engine: &Engine, config: &Value) -> std::io::Result<()> {
    let path = engine.cfg.path("mailhub-upload-limit.json");
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, runtime_settings(config).to_string())?;
    std::fs::rename(tmp, path)
}

/// The Anthropic API key the hub translates with (Mail hub 2.4.0): the first
/// line of a file in this data root's `secrets` folder, handed to the hub
/// as `HUB_TRANSLATE_KEY_FILE` and read by it at each call. Never shown,
/// never logged: nothing that takes or returns the key is `#[logged]`.
pub fn translate_key_path(engine: &Engine) -> PathBuf {
    engine.cfg.path("secrets").join("mailhub-translate.key")
}

/// Whether a key is stored (all a window is ever told).
fn translate_key_set(path: &Path) -> bool {
    std::fs::read_to_string(path).map(|t| !t.trim().is_empty()).unwrap_or(false)
}

/// Store `key` (one line of printable characters), or forget it (empty or
/// none). Written beside and renamed over, so the hub never reads half a key.
fn write_translate_key(path: &Path, key: Option<&str>) -> Result<(), String> {
    match key.map(str::trim).filter(|k| !k.is_empty()) {
        Some(k) => {
            if k.len() > TRANSLATE_KEY_MAX || !k.bytes().all(|b| b.is_ascii_graphic()) {
                return Err("the API key must be one line of printable characters".into());
            }
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir).map_err(|e| format!("could not store the API key: {e}"))?;
            }
            let tmp = path.with_extension("tmp");
            std::fs::write(&tmp, format!("{k}\n")).map_err(|e| format!("could not store the API key: {e}"))?;
            std::fs::rename(&tmp, path).map_err(|e| format!("could not store the API key: {e}"))
        }
        None => match std::fs::remove_file(path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("could not forget the API key: {e}")),
            _ => Ok(()),
        },
    }
}

/// `PUT /api/desktop/hub/translation-key`: store or forget the key. The hub
/// reads it at each call, so this needs no restart. Not logged.
pub fn store_translate_key(engine: &Engine, key: Option<&str>) -> Result<(), String> {
    write_translate_key(&translate_key_path(engine), key)
}

/// The hub's binary: `ORGTREE_HUB_BIN`, beside the engine in a package
/// (`resources/engine/orgtree-mailhub.exe`), or the pinned submodule's own
/// release build in development (`engine/mailhub/target/release`).
#[logged]
pub(crate) fn hub_binary() -> Result<PathBuf, String> {
    let exe_dir = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf));
    let up = |d: &PathBuf| d.join("..").join("..").join("..");
    std::env::var_os("ORGTREE_HUB_BIN")
        .map(PathBuf::from)
        .into_iter()
        .chain(exe_dir.iter().map(|d| d.join(crate::util::exe_name("orgtree-mailhub"))))
        .chain(exe_dir.iter().map(|d| up(d).join("mailhub").join("target").join("release").join(crate::util::exe_name("orgtree-mailhub"))))
        .find(|p| p.is_file())
        .ok_or_else(|| format!("the mail hub ({}) was not found beside the engine", crate::util::exe_name("orgtree-mailhub")))
}

#[logged]
pub async fn healthz(address: &str, timeout: Duration) -> Option<Value> {
    healthz_with_token(address, None, timeout).await
}

/// Strictly `.no_proxy()`, no-redirect `/healthz` against the bundled hub with
/// an optional `X-Hub-Token`. Never logged.
#[nolog]
pub async fn healthz_with_token(address: &str, token: Option<&str>, timeout: Duration) -> Option<Value> {
    let client = reqwest::Client::builder()
        .timeout(timeout)
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .build()
        .ok()?;
    let mut req = client.get(format!("{address}/healthz"));
    if let Some(tok) = token.filter(|t| !t.is_empty()) {
        req = req.header("X-Hub-Token", tok);
    }
    let r = req.send().await.ok()?;
    if !r.status().is_success() {
        return None;
    }
    r.json::<Value>().await.ok().filter(Value::is_object)
}

/// `/healthz` against this computer's bundled hub using its dedicated read-only
/// `operator` token; retries once after auto-reprovisioning if the token was
/// rejected on a secure hub.
#[nolog]
pub async fn healthz_local(engine: &Arc<Engine>, address: &str, timeout: Duration) -> Option<Value> {
    let tok = engine.net.tokens.local_operator_token(engine);
    let first = healthz_with_token(address, tok.as_deref(), timeout).await?;
    let secure = first["secure"].as_bool().unwrap_or(false);
    let supports = first["features"].as_array().is_some_and(|fs| fs.iter().any(|f| f == "secure_hubs"));
    let needs_operator = secure && supports && (first["token"]["valid"].as_bool() == Some(false) || first["orgs"].is_null());
    if needs_operator && ensure_local_tokens(engine, true).await.is_ok() {
        let retry_tok = engine.net.tokens.local_operator_token(engine);
        if let Some(second) = healthz_with_token(address, retry_tok.as_deref(), timeout).await {
            return Some(second);
        }
    }
    Some(first)
}

/// Host the hub in the background (never delays the engine's start).
#[logged]
pub async fn start(engine: &Arc<Engine>) {
    engine.hub.config.store(Arc::new(load_config(engine)));
    let eng = engine.clone();
    tokio::spawn(async move {
        start_now(&eng).await;
    });
}

#[logged]
async fn start_now(engine: &Arc<Engine>) {
    let hub = &engine.hub;
    if hub.run.load().is_some() {
        return;
    }
    let cfg = hub.config.load_full();
    let port = cfg["port"].as_u64().unwrap_or(DEFAULT_PORT as u64) as u16;
    let bind = cfg["bind"].as_str().unwrap_or("127.0.0.1").to_string();
    hub.set(|s| {
        *s = HubState { running: false, healthy: false, port, exposed: bind == "0.0.0.0", ..Default::default() };
    });
    if !hosts() {
        hub.set(|s| s.error = Some("the mail hub is not hosted while the engine runs in safe start".into()));
        return;
    }
    if let Err(e) = save_runtime_file(engine, &cfg) {
        hub.set(|s| s.error = Some(format!("could not save the hub's runtime settings: {e}")));
        return;
    }
    let bin = match hub_binary() {
        Ok(p) => p,
        Err(e) => {
            hub.set(|s| s.error = Some(e.clone()));
            return;
        }
    };
    let Some(db) = hub.db.load_full() else {
        let why = hub.db_error.load_full().map(|e| e.as_str().to_string()).unwrap_or_else(|| "the mail hub's database is not ready".into());
        hub.set(|s| s.error = Some(why.clone()));
        return;
    };
    let data = data_dir(engine);
    if let Err(e) = std::fs::create_dir_all(&data) {
        hub.set(|s| s.error = Some(format!("could not create the hub's data folder: {e}")));
        return;
    }
    // a newer hub upgrades its database for good: keep a copy first, or do not start it
    let mut upgrading = false;
    match crate::hub_backup::owed(&db.source()).await {
        Ok(false) => crate::hub_backup::refresh_script(&engine.cfg.path("mailhub-backups")),
        _ => {
            hub.set(|s| s.error = Some("saving a copy of the mail hub's mail before its upgrade; the hub starts when that is done".into()));
            let saved = crate::hub_backup::before_upgrade(&db.source(), &engine.cfg.path("mailhub-backups"), crate::domain::docs::free_bytes).await;
            match saved {
                Ok(copy) => {
                    if let Some(p) = copy {
                        upgrading = true;
                        tracing::info!(copy = %p.display(), "the mail hub's database was saved before its upgrade");
                    }
                    hub.set(|s| s.error = None);
                }
                Err(e) => {
                    let why = format!("the mail hub was not started: its mail could not be saved before the upgrade ({e:#}). Nothing was changed. Fix this and restart Orgtree.");
                    tracing::warn!(error = %why, "mail hub upgrade held");
                    hub.set(|s| s.error = Some(why.clone()));
                    return;
                }
            }
        }
    }
    let log_path = data.join("hub.log");
    if std::fs::metadata(&log_path).map(|m| m.len() > LOG_ROTATE_BYTES).unwrap_or(false) {
        let _ = std::fs::rename(&log_path, data.join("hub.log.1"));
    }
    let log = match std::fs::OpenOptions::new().create(true).append(true).open(&log_path) {
        Ok(f) => f,
        Err(e) => {
            hub.set(|s| s.error = Some(format!("could not open mailhub/hub.log: {e}")));
            return;
        }
    };
    // where this run's lines start: an exit is explained by them, never by an earlier run's
    let log_start = log.metadata().map(|m| m.len()).unwrap_or(0);
    let mut cmd = Command::new(&bin);
    cmd.arg("serve")
        .current_dir(&data)
        .env("HUB_DATA", &data)
        .env("HUB_PORT", port.to_string())
        .env("HUB_BIND", &bind)
        .env("HUB_MAX_FILE_BYTES", cfg["max_attachment_bytes"].to_string())
        .env("HUB_RUNTIME_CONFIG_FILE", engine.cfg.path("mailhub-upload-limit.json"))
        // Mail hub 2.10.0: access token enforcement (off by default)
        .env("HUB_SECURE", if cfg["secure"].as_bool().unwrap_or(false) { "1" } else { "0" })
        // Mail hub 2.4.0: where its translation key is (read at each call; absent: no translation)
        .env("HUB_TRANSLATE_KEY_FILE", translate_key_path(engine))
        .env("HUB_DATABASE_URL", &db.url)
        .env("HUB_DATABASE_PASSWORD", &db.password)
        .env("HUB_DB_POOL", HUB_DB_POOL)
        .envs(crate::backup::restore::hub_id(&engine.cfg).map(|id| ("HUB_RESTORED", id)))
        // mail is kept until its owners delete it unless the user chose a
        // number of days, and an idle address stays listed (rulings 8 October)
        .env_remove("HUB_RETENTION_DAYS")
        .env_remove("HUB_ORG_RETENTION_DAYS")
        // delivery through several hubs is always available (user 2026-12-25
        // m6375615f9f38); a Mail hub before 2.13.0 reads this, and is on without it
        .env_remove("HUB_MULTIHUB")
        .env_remove("ORGTREE_V2_TOKEN")
        .env_remove("ORGTREE_DATA")
        .env_remove("ELECTRON_RUN_AS_NODE")
        .stdin(Stdio::null())
        .kill_on_drop(true);
    set_name_env(&mut cmd, &cfg);
    match log.try_clone() {
        Ok(out) => {
            cmd.stdout(out).stderr(log);
        }
        Err(_) => {
            cmd.stdout(Stdio::null()).stderr(Stdio::null());
        }
    }
    if let Some(days) = cfg["retention_days"].as_i64() {
        cmd.env("HUB_RETENTION_DAYS", days.to_string());
    }
    match door_bind(engine, &cfg).await {
        Some(at) => {
            cmd.env("HUB_PUBLIC", "1").env("HUB_PUBLIC_BIND", &at);
            hub.set(|s| s.door = Some(at.clone()));
        }
        None => {
            cmd.env_remove("HUB_PUBLIC").env_remove("HUB_PUBLIC_BIND");
            let waiting = cfg["public_listener"].as_bool().unwrap_or(false);
            hub.set(|s| s.door_waiting = waiting);
        }
    }
    crate::winproc::no_window(&mut cmd); // CREATE_NO_WINDOW
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            hub.set(|s| s.error = Some(format!("could not start the hub process: {e}")));
            return;
        }
    };
    let reaper_guard = crate::reaper::own_child(&child);
    let run = Arc::new(Run { stop: CancellationToken::new(), exited: CancellationToken::new() });
    hub.run.store(Some(run.clone()));
    hub.set(|s| s.running = true);
    let pid = child.id().unwrap_or(0);
    tracing::info!(pid, port, bin = %bin.display(), "mail hub started");
    // the watcher owns the child: it ends it on stop, and notices an exit
    let eng = engine.clone();
    let watch = run.clone();
    tokio::spawn(async move {
        let code = tokio::select! {
            r = child.wait() => r.ok().and_then(|s| s.code()),
            _ = watch.stop.cancelled() => {
                let _ = child.start_kill();
                let _ = tokio::time::timeout(Duration::from_secs(10), child.wait()).await;
                None
            }
        };
        drop(reaper_guard);
        let asked = watch.stop.is_cancelled();
        let reason = if asked { None } else { exit_reason(&log_path, log_start) };
        let shown = code.map(|c| c.to_string()).unwrap_or_else(|| "?".into());
        eng.hub.address.store(None);
        eng.hub.set(|s| {
            s.running = false;
            s.healthy = false;
            if !asked {
                s.error = Some(match &reason {
                    Some(why) => format!("the hub process exited (code {shown}): {why} — see mailhub/hub.log"),
                    None => format!(
                        "the hub process exited (code {shown}) — see mailhub/hub.log; another service may already hold port {}",
                        s.port
                    ),
                });
            }
        });
        if eng.hub.run.load().as_ref().map(|r| Arc::ptr_eq(r, &watch)).unwrap_or(false) {
            eng.hub.run.store(None);
        }
        watch.exited.cancel();
        if !asked {
            tracing::warn!(code, reason = reason.as_deref().unwrap_or(""), "mail hub exited");
        }
    });
    let address = format!("http://127.0.0.1:{port}");
    // upgrading a hub that keeps years of mail takes longer than starting one
    let patience = if upgrading { 600 } else { 20 };
    let deadline = tokio::time::Instant::now() + Duration::from_secs(patience);
    loop {
        if run.exited.is_cancelled() {
            return;
        }
        if let Some(h) = healthz(&address, Duration::from_secs(1)).await {
            hub.set(|s| s.healthy = true);
            hub.address.store(Some(Arc::new(address.clone())));
            if h["features"].as_array().is_some_and(|fs| fs.iter().any(|f| f == "secure_hubs")) {
                if let Err(e) = ensure_local_tokens(engine, false).await {
                    tracing::warn!(error = %e, "could not provision bundled hub local tokens on startup");
                }
            }
            crate::net::kick(engine);
            tracing::info!(%address, "mail hub healthy");
            return;
        }
        if tokio::time::Instant::now() >= deadline {
            hub.set(|s| s.error = Some(format!("the hub did not answer /healthz within {patience}s — see mailhub/hub.log")));
            return;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}

/// Where the relay-only door listens: None when it is off, or when it is
/// for the Tailscale network only and this PC has no Tailscale address (the
/// hub then starts without it, rather than failing to bind).
#[logged]
pub async fn door_bind(engine: &Engine, cfg: &Value) -> Option<String> {
    if !cfg["public_listener"].as_bool().unwrap_or(false) {
        return None;
    }
    match cfg["public_scope"].as_str().unwrap_or("all") {
        "tailnet" => crate::phone::tailscale(engine).await.ipv4,
        // "Use my home Wi-Fi instead": this PC's LAN address only
        "lan" => crate::phone::lan_bind(),
        // a rig run's hub never listens beyond loopback
        _ if crate::rig::active() => Some("127.0.0.1".into()),
        _ => Some("0.0.0.0".into()),
    }
}

/// The phone door's address moved (`phone::reconcile_door`, two readings
/// agreeing): restart on it, re-checked under the lifecycle lock so a
/// settings save in between, or a second caller, does not restart twice.
#[logged]
pub async fn restart_door(engine: &Arc<Engine>, scope: &str, want: Option<String>) {
    let _one = engine.hub.lifecycle.lock().await;
    let cfg = engine.hub.config.load_full();
    let st = engine.hub.state.load_full();
    if !cfg["public_listener"].as_bool().unwrap_or(false) || cfg["public_scope"].as_str() != Some(scope) || !st.running || st.door == want {
        return;
    }
    stop(engine).await;
    start_now(engine).await;
}

#[logged]
pub async fn stop(engine: &Arc<Engine>) {
    if let Some(run) = engine.hub.run.swap(None) {
        run.stop.cancel();
        let _ = tokio::time::timeout(Duration::from_secs(15), run.exited.cancelled()).await;
    }
    engine.hub.address.store(None);
}

/// Every address this computer's own hub answers at, from its settings and this computer's addresses alone: loopback, and
/// where the main port or the relay-only door is open to others. For telling that an address someone wrote down (an
/// invite file) is this hub; nothing is asked of any address.
#[nolog]
fn own_addresses(port: u64, exposed: bool, door: Option<&str>, others: &[String]) -> Vec<String> {
    let mut out = vec![format!("http://127.0.0.1:{port}"), format!("http://localhost:{port}")];
    if exposed {
        out.extend(others.iter().map(|h| format!("http://{h}:{port}")));
    }
    match door {
        Some("0.0.0.0") => out.extend(others.iter().map(|h| format!("http://{h}:{PUBLIC_LISTENER_PORT}"))),
        // open to one network: its address, and the name that stands for it
        Some(at) => out.extend(others.iter().filter(|h| *h == at || h.parse::<std::net::Ipv4Addr>().is_err()).map(|h| format!("http://{h}:{PUBLIC_LISTENER_PORT}"))),
        None => {}
    }
    out
}

/// `GET /api/desktop/hub`: the hosting settings and the hub's live status.
#[logged]
pub async fn hosting(engine: &Arc<Engine>) -> Value {
    let cfg = engine.hub.config.load_full();
    let st = engine.hub.state.load_full();
    let port = cfg["port"].as_u64().unwrap_or(DEFAULT_PORT as u64);
    let address = format!("http://127.0.0.1:{port}");
    let health = if st.running { healthz_local(engine, &address, Duration::from_secs(2)).await } else { None };
    let h = health.clone().unwrap_or(Value::Null);
    let supports_secure_hubs = h["features"].as_array().is_some_and(|fs| fs.iter().any(|f| f == "secure_hubs"));
    let exposed = cfg["bind"] == json!("0.0.0.0");
    let others: Vec<String> = if exposed || st.door.is_some() {
        let ts = crate::phone::tailscale_cached(engine, Duration::from_secs(300)).await;
        [crate::phone::lan_ipv4(), ts.ipv4, ts.dns].into_iter().flatten().collect()
    } else {
        Vec::new()
    };
    let mut out = json!({
        "version": 2, "port": port, "bind": cfg["bind"], "name": cfg["name"], "slug": cfg["slug"].as_str().unwrap_or(""), "retention_days": cfg["retention_days"],
        "org_retention_days": cfg["org_retention_days"], "public_listener": cfg["public_listener"],
        "public_scope": cfg["public_scope"], "max_attachment_bytes": cfg["max_attachment_bytes"],
        "secure": cfg["secure"].as_bool().unwrap_or(false),
        "translation": cfg["translation"], "translation_key_set": translate_key_set(&translate_key_path(engine)),
        "public_listener_port": PUBLIC_LISTENER_PORT,
        "status": {
            "running": st.running, "healthy": health.is_some(), "address": address,
            "exposed": exposed, "addresses": own_addresses(port, exposed, st.door.as_deref(), &others),
            "hub_name": h["name"], "hub_slug": h["slug"], "hub_version": h["version"], "hub_id": h["hub_id"],
            "orgs": h["orgs"], "queued": h["queued"],
            "secure": h["secure"], "supports_secure_hubs": supports_secure_hubs,
            // Mail hub 2.4.0's own count: state (ok, no_key, key_refused, off) and this month's spend
            "translation": h["translation"],
            "door": st.door, "door_waiting": st.door_waiting,
        },
    });
    if let Some(e) = &st.error {
        out["error"] = json!(e);
    }
    if let Some(m) = cfg.get("migrated").filter(|m| m.is_object()) {
        out["migrated"] = m.clone();
    }
    if let Some(r) = std::fs::read_to_string(data_dir(engine).join("migration-report.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
    {
        out["data_migration"] = r;
    }
    // v2's first start imported the earlier hub's store (kept untouched)
    if let Some(r) = std::fs::read_to_string(data_dir(engine).join("v2-import-report.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
    {
        out["v2_import"] = r;
    }
    out
}

/// `PUT /api/desktop/hub`: save and restart on the new settings; a hub that
/// will not start on them is put back as it was.
#[logged]
pub async fn configure(engine: &Arc<Engine>, raw: &Value) -> Result<Value, String> {
    let Some(patch) = raw.as_object() else { return Err("hub hosting configuration must be an object".into()) };
    let _one = engine.hub.lifecycle.lock().await;
    let previous = engine.hub.config.load_full();
    let mut merged: Map<String, Value> = previous.as_object().cloned().unwrap_or_default();
    for (k, v) in patch {
        if !["status", "error", "data_migration", "v2_import", "public_listener_port"].contains(&k.as_str()) {
            merged.insert(k.clone(), v.clone());
        }
    }
    let config = validate(&Value::Object(merged))?;
    let prev_secure = previous["secure"].as_bool().unwrap_or(false);
    let want_secure = config["secure"].as_bool().unwrap_or(false);
    let running = engine.hub.state.load().running;
    let port = config["port"].as_u64().unwrap_or(DEFAULT_PORT as u64);
    let live_addr = format!("http://127.0.0.1:{port}");
    if want_secure && !prev_secure && running {
        let Some(h) = healthz_local(engine, &live_addr, Duration::from_secs(2)).await else {
            return Err("Cannot enable access tokens while the mail hub is not answering /healthz.".into());
        };
        if !h["features"].as_array().is_some_and(|fs| fs.iter().any(|f| f == "secure_hubs")) {
            return Err("This mail hub binary does not support access tokens (requires Mail hub 2.10.0 or later).".into());
        }
        ensure_local_tokens(engine, false).await?;
    }
    let mut before = previous.as_object().cloned().unwrap_or_default();
    let mut after = config.as_object().cloned().unwrap_or_default();
    // what the running hub reads at each use applies without a restart
    for live in ["max_attachment_bytes", "translation", "secure"] {
        before.remove(live);
        after.remove(live);
    }
    if before == after {
        save_runtime_file(engine, &config).map_err(|e| format!("could not apply the hub's runtime settings: {e}"))?;
        if let Err(e) = save_config(engine, &config) {
            if let Err(re) = save_runtime_file(engine, &previous) {
                return Err(format!("could not save the hub settings ({e}), and reverting runtime settings also failed ({re})"));
            }
            return Err(format!("could not save the hub settings: {e}"));
        }
        if want_secure != prev_secure && running {
            let mut confirmed = false;
            for _ in 0..14 {
                if let Some(h) = healthz_local(engine, &live_addr, Duration::from_secs(1)).await {
                    if h["secure"].as_bool() == Some(want_secure) {
                        confirmed = true;
                        break;
                    }
                }
                tokio::time::sleep(Duration::from_millis(150)).await;
            }
            if !confirmed {
                let mut rollback_errs = Vec::new();
                if let Err(re) = save_runtime_file(engine, &previous) {
                    rollback_errs.push(format!("runtime file: {re}"));
                }
                if let Err(ce) = save_config(engine, &previous) {
                    rollback_errs.push(format!("hosting config: {ce}"));
                }
                if rollback_errs.is_empty() {
                    return Err("The running mail hub did not confirm the new access-token setting; the previous setting was restored.".into());
                }
                return Err(format!(
                    "The running mail hub did not confirm the new access-token setting, and rollback failed ({}).",
                    rollback_errs.join("; ")
                ));
            }
        }
        engine.hub.config.store(Arc::new(config));
        crate::net::kick(engine);
        return Ok(hosting(engine).await);
    }
    stop(engine).await;
    engine.hub.config.store(Arc::new(config.clone()));
    save_config(engine, &config).map_err(|e| format!("could not save the hub settings: {e}"))?;
    start_now(engine).await;
    let failed = engine.hub.state.load().error.clone();
    if let Some(err) = failed {
        if hosts() {
            stop(engine).await;
            engine.hub.config.store(previous.clone());
            let _ = save_config(engine, &previous);
            start_now(engine).await;
            return Err(err);
        }
    }
    Ok(hosting(engine).await)
}

// ------------------------------------------------------------ secure hubs CLI

#[nolog]
fn sanitize_cli_err(raw: &str) -> String {
    let line = raw
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .next_back()
        .unwrap_or("mail hub CLI command failed");
    let stripped = line.trim_start_matches("orgtree-mailhub:").trim();
    if stripped.contains("mht1_") || stripped.contains("mhi1_") {
        return "mail hub CLI command failed".into();
    }
    crate::trace::cut(stripped, 300).to_string()
}

#[nolog]
async fn cli_json(engine: &Engine, args: &[String]) -> Result<Value, String> {
    let bin = hub_binary()?;
    let Some(db) = engine.hub.db.load_full() else {
        let why = engine
            .hub
            .db_error
            .load_full()
            .map(|e| e.as_str().to_string())
            .unwrap_or_else(|| "the mail hub's database is not ready".into());
        return Err(why);
    };
    // any command of a newer hub may upgrade the database: only a start does, after its copy is made
    if crate::hub_backup::owed(&db.source()).await.unwrap_or(true) {
        return Err("the mail hub's mail is not saved yet for its upgrade; see the Mail hub settings".into());
    }
    let data = data_dir(engine);
    let mut cmd = Command::new(&bin);
    cmd.args(args)
        .current_dir(&data)
        .env("HUB_DATA", &data)
        .env("HUB_DATABASE_URL", &db.url)
        .env("HUB_DATABASE_PASSWORD", &db.password)
        .env_remove("ORGTREE_V2_TOKEN")
        .env_remove("ORGTREE_DATA")
        .env_remove("ELECTRON_RUN_AS_NODE")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    // an invite file names the hub, as its running process does
    set_name_env(&mut cmd, &engine.hub.hosting_config());
    crate::winproc::no_window(&mut cmd);
    let output = tokio::time::timeout(Duration::from_secs(15), cmd.output())
        .await
        .map_err(|_| "mail hub CLI command timed out".to_string())?
        .map_err(|e| format!("could not run mail hub CLI: {e}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        let msg = if !stderr.trim().is_empty() {
            sanitize_cli_err(&stderr)
        } else {
            sanitize_cli_err(&stdout)
        };
        return Err(msg);
    }
    serde_json::from_slice::<Value>(&output.stdout).map_err(|e| format!("could not read mail hub CLI JSON output: {e}"))
}

#[nolog]
fn valid_token_id(id: &str, prefix: &str) -> bool {
    id.starts_with(prefix) && id.len() > prefix.len() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

#[nolog]
fn valid_label(label: &str) -> Result<String, String> {
    let l = label.trim();
    if l.is_empty() {
        return Err("Label must not be empty.".into());
    }
    if l.len() > 120 || l.contains(['\r', '\n', '\0']) {
        return Err("Label must be a single line of at most 120 characters.".into());
    }
    Ok(l.to_string())
}

#[nolog]
fn valid_duration(raw: &str) -> Result<String, String> {
    let d = raw.trim();
    if d.is_empty() || d.len() > 32 || !d.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return Err("Expiry must be a duration such as 10m, 24h, 7d or 90d.".into());
    }
    Ok(d.to_string())
}

#[nolog]
fn local_token_create_args(role: crate::net::tokens::LocalRole) -> Vec<String> {
    use crate::net::tokens::LocalRole;
    match role {
        LocalRole::Member => vec![
            "token".into(),
            "create".into(),
            "--kind".into(),
            "member".into(),
            "--label".into(),
            "Orgtree local organizations".into(),
            "--json".into(),
        ],
        LocalRole::Operator => vec![
            "token".into(),
            "create".into(),
            "--kind".into(),
            "operator".into(),
            "--label".into(),
            "Orgtree host status".into(),
            "--json".into(),
        ],
    }
}

#[nolog]
fn create_token_args(label: &str, kind: &str, expires: Option<&str>) -> Result<Vec<String>, String> {
    let label = valid_label(label)?;
    let kind = match kind.trim() {
        "" | "member" => "member",
        "operator" => "operator",
        _ => return Err("Token kind must be member or operator.".into()),
    };
    let mut args = vec![
        "token".into(),
        "create".into(),
        "--label".into(),
        label,
        "--kind".into(),
        kind.into(),
        "--json".into(),
    ];
    if let Some(exp) = expires.map(str::trim).filter(|s| !s.is_empty()) {
        let exp = valid_duration(exp)?;
        args.push("--expires".into());
        args.push(exp);
    }
    Ok(args)
}

#[nolog]
fn create_invite_args(
    label: &str,
    uses: u32,
    expires: &str,
    token_expires: Option<&str>,
) -> Result<Vec<String>, String> {
    let label = valid_label(label)?;
    if uses == 0 || uses > 1000 {
        return Err("Invite uses must be between 1 and 1000.".into());
    }
    let expires = valid_duration(expires)?;
    let mut args = vec![
        "invite".into(),
        "create".into(),
        "--label".into(),
        label,
        "--uses".into(),
        uses.to_string(),
        "--expires".into(),
        expires,
        "--json".into(),
    ];
    if let Some(te) = token_expires.map(str::trim).filter(|s| !s.is_empty()) {
        let te = valid_duration(te)?;
        args.push("--token-ttl".into());
        args.push(te);
    }
    Ok(args)
}

#[nolog]
fn extract_token_list(raw: &Value) -> Vec<Value> {
    raw.get("tokens")
        .and_then(Value::as_array)
        .or_else(|| raw.as_array())
        .cloned()
        .unwrap_or_default()
}

#[nolog]
fn extract_invite_list(raw: &Value) -> Vec<Value> {
    raw.get("invites")
        .and_then(Value::as_array)
        .or_else(|| raw.as_array())
        .cloned()
        .unwrap_or_default()
}

#[nolog]
fn find_token_id_for_invite(raw: &Value, invite_id: &str) -> Option<String> {
    extract_token_list(raw)
        .into_iter()
        .find(|t| t["invite_id"].as_str() == Some(invite_id))
        .and_then(|t| t["id"].as_str().map(str::to_string))
}

/// Lazily provision (or re-provision on 403 / machine move) the bundled hub's
/// two distinct local host tokens: `member` for local orgs and read-only
/// `operator` for HostHub status & connections.
#[nolog]
pub async fn ensure_local_tokens(engine: &Arc<Engine>, force: bool) -> Result<(), String> {
    use crate::net::tokens::LocalRole;
    if !hosts() || engine.hub.db.load_full().is_none() {
        return Err("bundled mail hub is not active".into());
    }
    let _guard = engine.hub.local_token_lock.lock().await;
    if force {
        let mut last = engine.hub.last_reprovision.lock().unwrap_or_else(|p| p.into_inner());
        if last.is_some_and(|t| t.elapsed() < Duration::from_secs(30)) {
            return Err("local token reprovision recently attempted".into());
        }
        *last = Some(std::time::Instant::now());
    }
    let need_member = force || engine.net.tokens.local_info(engine, LocalRole::Member).is_none();
    let need_operator = force || engine.net.tokens.local_info(engine, LocalRole::Operator).is_none();
    if need_member {
        let args = local_token_create_args(LocalRole::Member);
        let v = cli_json(engine, &args).await?;
        let id = v["id"].as_str().ok_or("token create output missing id")?;
        let tok = v["token"].as_str().ok_or("token create output missing token")?;
        engine.net.tokens.save_local(engine, LocalRole::Member, id, tok)?;
    }
    if need_operator {
        let args = local_token_create_args(LocalRole::Operator);
        let v = cli_json(engine, &args).await?;
        let id = v["id"].as_str().ok_or("token create output missing id")?;
        let tok = v["token"].as_str().ok_or("token create output missing token")?;
        engine.net.tokens.save_local(engine, LocalRole::Operator, id, tok)?;
    }
    Ok(())
}

/// `GET /api/desktop/hub/access`: non-secret list of access tokens, invites,
/// and live stream readiness counts for HostHub's Access control group.
#[nolog]
pub async fn access_overview(engine: &Arc<Engine>) -> Result<Value, String> {
    let cfg = engine.hub.config.load_full();
    let st = engine.hub.state.load_full();
    let port = cfg["port"].as_u64().unwrap_or(DEFAULT_PORT as u64);
    let address = format!("http://127.0.0.1:{port}");
    let health = if st.running { healthz_local(engine, &address, Duration::from_secs(2)).await } else { None };
    let supports = health
        .as_ref()
        .is_some_and(|h| h["features"].as_array().is_some_and(|fs| fs.iter().any(|f| f == "secure_hubs")));
    if !hosts() || engine.hub.db.load_full().is_none() {
        return Ok(json!({
            "secure": cfg["secure"].as_bool().unwrap_or(false),
            "running": st.running,
            "supports_secure_hubs": supports,
            "tokens": [],
            "invites": [],
            "streams": Value::Null,
        }));
    }
    if supports {
        let _ = ensure_local_tokens(engine, false).await;
    }
    let tokens_raw = cli_json(engine, &["token".into(), "list".into(), "--json".into()]).await?;
    let invites_raw = cli_json(engine, &["invite".into(), "list".into(), "--json".into()]).await?;
    let mut tokens: Vec<Value> = extract_token_list(&tokens_raw);
    for t in &mut tokens {
        let id = t["id"].as_str().unwrap_or("");
        t["managed"] = json!(engine.net.tokens.is_managed_local_id(engine, id));
    }
    let mut invites = extract_invite_list(&invites_raw);
    // which agent created it (`orgtree_hub_invite`); without one it is the user's own
    let by = crate::tools::hub_invite::creators(engine, None).await.unwrap_or_default();
    for i in &mut invites {
        if let Some(who) = i["id"].as_str().and_then(|id| by.get(id)) {
            i["created_by"] = who.clone();
        }
    }
    let streams = if st.running {
        crate::net::recent::ui_data_json(engine, &address)
            .await
            .ok()
            .and_then(|v| v.get("streams").cloned())
    } else {
        None
    };
    Ok(json!({
        "secure": cfg["secure"].as_bool().unwrap_or(false),
        "running": st.running,
        "supports_secure_hubs": supports,
        "tokens": tokens,
        "invites": invites,
        "streams": streams,
    }))
}

/// `POST /api/desktop/hub/tokens`: mint a direct raw token (returned once).
#[nolog]
pub async fn create_token(engine: &Arc<Engine>, label: &str, kind: &str, expires: Option<&str>) -> Result<Value, String> {
    let args = create_token_args(label, kind, expires)?;
    cli_json(engine, &args).await
}

/// `DELETE /api/desktop/hub/tokens/{id}`: revoke a non-managed hub token.
#[nolog]
pub async fn revoke_token(engine: &Arc<Engine>, id: &str) -> Result<Value, String> {
    if !valid_token_id(id, "tok_") {
        return Err("Invalid token id.".into());
    }
    if engine.net.tokens.is_managed_local_id(engine, id) {
        return Err("This token is managed by Orgtree for this computer's own hub and cannot be revoked here.".into());
    }
    revoke_token_unchecked(engine, id).await
}

/// Internal revoke without the managed-token UI guard (used by `phone.rs` on
/// Unlink and abandoned setup cleanup).
#[nolog]
pub async fn revoke_token_unchecked(engine: &Arc<Engine>, id: &str) -> Result<Value, String> {
    if !valid_token_id(id, "tok_") {
        return Err("Invalid token id.".into());
    }
    cli_json(engine, &["token".into(), "revoke".into(), id.to_string(), "--json".into()]).await
}

/// Shareable hub URL for a `hubchat://hub` invite QR (prefers the open
/// relay-only door when available, else the local hub address).
#[nolog]
async fn shareable_hub_url(engine: &Arc<Engine>) -> String {
    let st = engine.hub.state.load_full();
    let cfg = engine.hub.hosting_config();
    if let Some(door) = st.door.clone().filter(|_| st.running) {
        let host = if door != "0.0.0.0" {
            Some(door)
        } else {
            crate::phone::tailscale(engine).await.ipv4.or_else(crate::phone::lan_ipv4)
        };
        if let Some(h) = host {
            return format!("http://{h}:{PUBLIC_LISTENER_PORT}");
        }
    }
    let port = cfg["port"].as_u64().unwrap_or(DEFAULT_PORT as u64);
    format!("http://127.0.0.1:{port}")
}

/// `POST /api/desktop/hub/invites`: create a short-lived invite code + QR.
#[nolog]
pub async fn create_invite(
    engine: &Arc<Engine>,
    label: &str,
    uses: u32,
    expires: &str,
    token_expires: Option<&str>,
) -> Result<Value, String> {
    let args = create_invite_args(label, uses, expires, token_expires)?;
    let mut v = cli_json(engine, &args).await?;
    if let Some(code) = v["invite"].as_str() {
        let hub_url = shareable_hub_url(engine).await;
        let cfg = engine.hub.hosting_config();
        let name = cfg["name"].as_str().unwrap_or("").trim();
        let enc = |s: &str| percent_encoding::utf8_percent_encode(s, percent_encoding::NON_ALPHANUMERIC).to_string();
        let mut qr_url = format!("hubchat://hub?v=1&url={}&invite={}", enc(&hub_url), enc(code));
        if !name.is_empty() {
            qr_url.push_str(&format!("&name={}", enc(name)));
        }
        v["hub_url"] = json!(hub_url);
        if !name.is_empty() {
            v["hub_name"] = json!(name);
        }
        if let Some(local_addr) = engine.hub.address.load_full() {
            if let Some(hz) = healthz_local(engine, local_addr.as_str(), Duration::from_secs(2)).await {
                if let Some(hid) = hz["hub_id"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
                    v["hub_id"] = json!(hid);
                }
            }
        }
        v["qr_url"] = json!(qr_url);
        v["qr"] = json!(crate::phone::qr_svg(&qr_url));
    }
    Ok(v)
}

/// Can the hub hosted here make invites now? `Ok(whether it requires access tokens)`, or why not and what to do.
#[nolog]
pub async fn invites_ready(engine: &Arc<Engine>) -> Result<bool, String> {
    let st = engine.hub.state.load_full();
    let Some(address) = engine.hub.address.load_full().filter(|_| hosts() && st.running) else {
        return Err(format!(
            "the mail hub on this computer isn't running{}. Ask the user to look in App settings > Mail hub; for a hub on another computer, its own operator creates the invite",
            st.error.as_ref().map(|e| format!(" ({e})")).unwrap_or_default()
        ));
    };
    let health = healthz_local(engine, address.as_str(), Duration::from_secs(5)).await.ok_or("the mail hub on this computer doesn't answer right now; try again shortly")?;
    if !health["features"].as_array().is_some_and(|fs| fs.iter().any(|f| f == "secure_hubs")) {
        return Err("the mail hub on this computer is too old for invites (Mail hub 2.10.1 or later); the user gets it with an Orgtree update".into());
    }
    Ok(engine.hub.config.load_full()["secure"].as_bool().unwrap_or(false))
}

/// The address `Create invite…` suggests, when others can reach it.
#[nolog]
pub async fn reachable_hub_url(engine: &Arc<Engine>) -> Option<String> {
    Some(shareable_hub_url(engine).await).filter(|u| !u.starts_with("http://127."))
}

#[nolog]
fn create_invite_file_args(label: &str, uses: u32, expires: &str, address: Option<&str>, path: &std::path::Path) -> Result<Vec<String>, String> {
    let mut args = create_invite_args(label, uses, expires, None)?;
    match address {
        Some(a) => args.extend(["--hub".into(), a.to_string()]),
        None => args.push("--no-hub".into()),
    }
    args.extend(["--out".into(), path.to_string_lossy().into_owned()]);
    Ok(args)
}

/// `create_invite`, with the hub writing the invite file to `path`, which must not exist. The answer is without the code.
#[nolog]
pub async fn create_invite_file(engine: &Arc<Engine>, label: &str, uses: u32, expires: &str, address: Option<&str>, path: &std::path::Path) -> Result<Value, String> {
    let v = cli_json(engine, &create_invite_file_args(label, uses, expires, address, path)?).await?;
    Ok(json!({ "id": v["id"], "label": v["label"], "uses": v["max_uses"], "expires_at": v["expires_at"] }))
}

/// The invites that can still be used, as the hub lists them (never with a code).
#[nolog]
pub async fn active_invites(engine: &Arc<Engine>) -> Result<Vec<Value>, String> {
    Ok(extract_invite_list(&cli_json(engine, &["invite".into(), "list".into(), "--json".into()]).await?))
}

/// `DELETE /api/desktop/hub/invites/{id}`: revoke an invite code.
#[nolog]
pub async fn revoke_invite(engine: &Arc<Engine>, id: &str) -> Result<Value, String> {
    if !valid_token_id(id, "inv_") {
        return Err("Invalid invite id.".into());
    }
    cli_json(engine, &["invite".into(), "revoke".into(), id.to_string(), "--json".into()]).await
}

/// Look up a minted token's `id` by the `invite_id` that redeemed it (used by
/// `phone.rs` to bind `link.token_id` and clean up abandoned enrollments).
#[nolog]
pub async fn find_token_by_invite(engine: &Arc<Engine>, invite_id: &str) -> Option<String> {
    if !valid_token_id(invite_id, "inv_") {
        return None;
    }
    let list = cli_json(engine, &["token".into(), "list".into(), "--all".into(), "--json".into()]).await.ok()?;
    find_token_id_for_invite(&list, invite_id)
}

#[cfg(test)]
mod translation_tests {
    use super::*;

    /// Mail hub 2.14.0: the hub is always given a name, and told when it is only the computer's.
    #[test]
    fn the_hub_is_told_its_name_and_short_name() {
        let env = |cfg: Value| name_env(&validate(&cfg).unwrap(), "NICK-PC").into_iter().collect::<std::collections::HashMap<_, _>>();
        let unnamed = env(json!({ "name": "  " }));
        assert_eq!((unnamed["HUB_NAME"].as_deref(), unnamed["HUB_NAME_FROM"].as_deref()), (Some("NICK-PC"), Some("computer")));
        assert_eq!((unnamed["HUB_SLUG"].as_deref(), unnamed["HUB_SLUG_FALLBACK"].as_deref()), (None, Some("mail-hub")));
        let named = env(json!({ "name": "Star Hub", "slug": " galaxy " }));
        assert_eq!((named["HUB_NAME"].as_deref(), named["HUB_NAME_FROM"].as_deref()), (Some("Star Hub"), None));
        assert_eq!((named["HUB_SLUG"].as_deref(), named["HUB_SLUG_FALLBACK"].as_deref()), (Some("galaxy"), Some("mail-hub")));
        assert!(!computer_name().is_empty());
    }

    #[test]
    fn hosting_takes_a_valid_short_name_only() {
        assert_eq!(default_config(), validate(&json!({})).unwrap(), "a file from before it reads as none set, and starts nothing again");
        assert_eq!(validate(&json!({ "slug": "star-hub" })).unwrap()["slug"], "star-hub");
        assert_eq!(validate(&json!({ "slug": null })).unwrap()["slug"], "");
        for bad in ["Star Hub", "star_hub", "deadbeef", "a--b", &"a".repeat(33)] {
            assert!(validate(&json!({ "slug": bad })).unwrap_err().contains("short name is 1 to 32"), "{bad}");
        }
        assert!(validate(&json!({ "slug": 7 })).is_err());
    }

    #[test]
    fn hosting_keeps_the_translation_settings() {
        let t = json!({ "enabled": true, "default_language": "he", "model": "claude-haiku-5-5", "monthly_limit_usd": 2.5, "translate_agents": true });
        let v = validate(&json!({ "version": 2, "translation": t })).unwrap();
        assert_eq!(v["translation"], t);
        // none saved: off, English, Claude Haiku 5.5, $5 a month
        let d = validate(&json!({ "version": 2 })).unwrap();
        // and agents' mail untranslated (user 2026-11-01 16:12Z)
        assert_eq!(d["translation"], json!({ "enabled": false, "default_language": "en", "model": "claude-haiku-5-5", "monthly_limit_usd": 5.0, "translate_agents": false }));
        assert_eq!(default_config()["translation"], d["translation"]);
    }

    /// Delivery through several hubs is always available (user 2026-12-25 m6375615f9f38): what 4.15 to 4.17
    /// saved for it is dropped without an error, whatever it says.
    #[test]
    fn a_saved_setting_for_several_hubs_is_ignored() {
        for old in [json!(false), json!(true), json!("yes")] {
            let v = validate(&json!({ "version": 2, "name": "desk", "multihub": old })).unwrap();
            assert_eq!(v, validate(&json!({ "version": 2, "name": "desk" })).unwrap(), "{old}");
            assert!(v.get("multihub").is_none());
        }
        // a file with another mistake in it: the defaults
        assert_eq!(config_from(&json!({ "version": 2, "port": 0, "multihub": false })), default_config());
        assert!(default_config().get("multihub").is_none());
    }

    #[test]
    fn hosting_refuses_translation_settings_the_hub_would_not_take() {
        for bad in [
            json!("on"),
            json!({ "enabled": "yes" }),
            json!({ "default_language": "english" }),
            json!({ "default_language": "he_IL" }),
            json!({ "monthly_limit_usd": -1 }),
            json!({ "monthly_limit_usd": 100001 }),
            json!({ "monthly_limit_usd": "5" }),
            json!({ "model": "" }),
            json!({ "model": "claude haiku" }),
            json!({ "translate_agents": "yes" }),
        ] {
            assert!(validate(&json!({ "version": 2, "translation": bad })).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_hubs_runtime_file_carries_translation() {
        let v = validate(&json!({ "version": 2, "max_attachment_bytes": 1024, "translation": { "enabled": true } })).unwrap();
        assert_eq!(
            runtime_settings(&v),
            json!({ "max_attachment_bytes": 1024,
                    "secure": false,
                    "translation": { "enabled": true, "default_language": "en", "model": "claude-haiku-5-5", "monthly_limit_usd": 5.0,
                                     "translate_agents": false } })
        );
    }

    #[test]
    fn the_key_is_stored_whole_and_forgotten() {
        let dir = std::env::temp_dir().join(format!("ot-translate-key-{}", uuid::Uuid::new_v4().simple()));
        let path = dir.join("secrets").join("mailhub-translate.key");
        assert!(!translate_key_set(&path));
        write_translate_key(&path, Some("  sk-test-not-real  ")).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "sk-test-not-real\n");
        assert!(translate_key_set(&path));
        assert!(write_translate_key(&path, Some("two words")).is_err());
        assert!(translate_key_set(&path), "a refused key leaves the stored one");
        write_translate_key(&path, Some("")).unwrap();
        assert!(!translate_key_set(&path));
        write_translate_key(&path, None).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod cli_contract_tests {
    use super::*;
    use crate::net::tokens::LocalRole;

    fn strs(args: &[String]) -> Vec<&str> {
        args.iter().map(String::as_str).collect()
    }

    #[test]
    fn local_token_create_args_match_mailhub_210_parser() {
        let member = local_token_create_args(LocalRole::Member);
        assert_eq!(
            strs(&member),
            vec!["token", "create", "--kind", "member", "--label", "Orgtree local organizations", "--json"]
        );
        assert!(member.iter().all(|a| !a.starts_with("--") || !a.contains('=')), "member args must not use --opt=value: {member:?}");

        let operator = local_token_create_args(LocalRole::Operator);
        assert_eq!(
            strs(&operator),
            vec!["token", "create", "--kind", "operator", "--label", "Orgtree host status", "--json"]
        );
        assert!(operator.iter().all(|a| !a.starts_with("--") || !a.contains('=')), "operator args must not use --opt=value: {operator:?}");
    }

    #[test]
    fn create_token_args_match_mailhub_210_parser_with_and_without_expiry() {
        let plain = create_token_args("test", "member", None).unwrap();
        assert_eq!(strs(&plain), vec!["token", "create", "--label", "test", "--kind", "member", "--json"]);
        assert!(plain.iter().all(|a| !a.starts_with("--") || !a.contains('=')));

        let with_exp = create_token_args("  CI bot  ", "", Some(" 30d ")).unwrap();
        assert_eq!(
            strs(&with_exp),
            vec!["token", "create", "--label", "CI bot", "--kind", "member", "--json", "--expires", "30d"]
        );

        let op_exp = create_token_args("Ops view", "operator", Some("24h")).unwrap();
        assert_eq!(
            strs(&op_exp),
            vec!["token", "create", "--label", "Ops view", "--kind", "operator", "--json", "--expires", "24h"]
        );

        assert!(create_token_args("   ", "member", None).is_err());
        assert!(create_token_args("test", "admin", None).is_err());
        assert!(create_token_args("test", "member", Some("30 d")).is_err());
    }

    #[test]
    fn an_invite_file_is_written_by_the_hub_with_an_address_or_without_one() {
        let path = std::path::Path::new("D:/x/alex.mailhub-invite");
        let base = ["invite", "create", "--label", "Alex", "--uses", "1", "--expires", "24h", "--json"];
        let with = create_invite_file_args("Alex", 1, "24h", Some("https://hub.example"), path).unwrap();
        assert_eq!(strs(&with), [&base[..], &["--hub", "https://hub.example", "--out", "D:/x/alex.mailhub-invite"]].concat());
        let without = create_invite_file_args("Alex", 1, "24h", None, path).unwrap();
        assert_eq!(strs(&without), [&base[..], &["--no-hub", "--out", "D:/x/alex.mailhub-invite"]].concat());
        assert!(create_invite_file_args("Alex", 1001, "24h", None, path).is_err(), "the app's own limits");
    }

    #[test]
    fn own_addresses_name_only_where_the_hub_is_open() {
        let others: Vec<String> = ["192.0.2.7", "100.64.0.9", "desk.tail.example"].map(String::from).to_vec();
        let local = ["http://127.0.0.1:7370", "http://localhost:7370"];
        assert_eq!(own_addresses(7370, false, None, &others), local, "this computer only");
        let all = own_addresses(7370, true, Some("0.0.0.0"), &others);
        assert_eq!(all.len(), 8);
        assert!(all.contains(&"http://192.0.2.7:7370".into()) && all.contains(&"http://desk.tail.example:7371".into()));
        // the door for one network: not the other network's address
        assert_eq!(own_addresses(7370, false, Some("100.64.0.9"), &others)[2..], ["http://100.64.0.9:7371", "http://desk.tail.example:7371"]);
    }

    #[test]
    fn create_invite_args_match_mailhub_210_parser_with_and_without_token_ttl() {
        let plain = create_invite_args("Phone setup", 1, "10m", None).unwrap();
        assert_eq!(
            strs(&plain),
            vec!["invite", "create", "--label", "Phone setup", "--uses", "1", "--expires", "10m", "--json"]
        );
        assert!(plain.iter().all(|a| !a.starts_with("--") || !a.contains('=')));

        let with_ttl = create_invite_args("Alex's phone", 3, "24h", Some("90d")).unwrap();
        assert_eq!(
            strs(&with_ttl),
            vec!["invite", "create", "--label", "Alex's phone", "--uses", "3", "--expires", "24h", "--json", "--token-ttl", "90d"]
        );
        assert!(!with_ttl.iter().any(|a| a.starts_with("--token-expires")), "Mail hub 2.10.0 expects --token-ttl, not --token-expires");
        assert!(with_ttl.iter().all(|a| !a.starts_with("--") || !a.contains('=')));

        assert!(create_invite_args("Phone setup", 0, "10m", None).is_err());
        assert!(create_invite_args("Phone setup", 1001, "10m", None).is_err());
        assert!(create_invite_args("Phone setup", 1, "bad dur", None).is_err());
    }

    #[test]
    fn access_overview_unwraps_mailhub_210_token_and_invite_list_envelopes() {
        // Exact JSON shapes printed by Mail hub 2.10.0 (096f971) hub/src/tokens.rs:1371 & :1582
        let tokens_payload = json!({
            "tokens": [
                {
                    "id": "tok_0123456789abcdef",
                    "token_hint": "mht1_abcd",
                    "label": "test",
                    "kind": "member",
                    "invite_id": null,
                    "created_at": "2026-12-14T09:00:00Z",
                    "expires_at": null,
                    "last_used_at": null,
                    "revoked_at": null,
                    "active": true
                }
            ]
        });
        let tokens = extract_token_list(&tokens_payload);
        assert_eq!(tokens.len(), 1, "token list --json envelope must unwrap to its tokens array");
        assert_eq!(tokens[0]["id"].as_str(), Some("tok_0123456789abcdef"));

        let invites_payload = json!({
            "invites": [
                {
                    "id": "inv_0123456789abcdef",
                    "label": "Phone setup",
                    "kind": "member",
                    "max_uses": 1,
                    "uses": 0,
                    "token_ttl_secs": null,
                    "created_at": "2026-12-14T09:00:00Z",
                    "expires_at": "2026-12-14T09:10:00Z",
                    "revoked_at": null,
                    "active": true
                }
            ]
        });
        let invites = extract_invite_list(&invites_payload);
        assert_eq!(invites.len(), 1, "invite list --json envelope must unwrap to its invites array");
        assert_eq!(invites[0]["id"].as_str(), Some("inv_0123456789abcdef"));
    }

    #[test]
    fn find_token_id_for_invite_unwraps_mailhub_210_envelope_for_phone_unlink() {
        // Exact JSON shape printed by Mail hub 2.10.0 `token list --all --json` (hub/src/tokens.rs:1371)
        let list_payload = json!({
            "tokens": [
                { "id": "tok_localmember000001", "invite_id": null },
                { "id": "tok_phone9988776655", "invite_id": "inv_phone1122334455" }
            ]
        });
        assert_eq!(
            find_token_id_for_invite(&list_payload, "inv_phone1122334455").as_deref(),
            Some("tok_phone9988776655"),
            "phone Unlink must resolve token_id from Mail hub 2.10.0's {{\"tokens\": [...]}} output"
        );
        assert_eq!(find_token_id_for_invite(&list_payload, "inv_nonexistent000000"), None);
    }
}
