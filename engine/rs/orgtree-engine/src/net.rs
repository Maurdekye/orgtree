//! `@net:` — the mail hub client (F-06), native.
//!
//! Identity: each org mints a permanent network identity once — a secret, its
//! sha256 fingerprint (all a hub ever stores), and the address
//! `<org slug>.<user>.<fingerprint[:6]>` — kept in `ot.orgs.net`. The secret
//! rides only the `X-Org-Auth` header and the one reveal route; it never
//! enters a payload, a log line or a URL.
//!
//! Transport: an outgoing message is an `org_inbox` row in state `queued`
//! (written by the send itself); the sender pass ships queued rows with
//! retries forever ("no hub yet" is a status, not an error). One long-poll
//! task per hub address carries every registered org's inbound mail,
//! the receipts owed to its senders, and the roster. Inbound mail is
//! delivered first (deduplicated on its hub id), then acknowledged: a crash
//! between the two repeats a delivery check, never loses a message.
//! Receipts are best-effort and never hold up correspondence.
//!
//! Nothing here holds a lock: status, rosters, backoff and owed receipts are
//! lock-free maps; the database rows carry the rest.

use std::collections::HashSet;
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

use anyhow::Result;
use arc_swap::ArcSwap;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use tokio_util::sync::CancellationToken;

use crate::changes::{self, Change};
use crate::engine::Engine;

mod transfers;
pub mod blocks;
pub mod lockdown;
mod stream;
pub mod threads;
pub(crate) mod feeds;
mod incoming;
mod legs;
pub(crate) mod thread_owed;
mod payload;
pub(crate) mod receiver;
pub mod control;
mod failures;
pub mod isolation;
pub(crate) mod pictures;
mod discovery;
pub mod recent;
pub(crate) mod transport;
pub(crate) mod typing;
pub(crate) mod presence;
pub(crate) mod profile;
pub(crate) mod reactions;
pub(crate) mod cancels;
pub(crate) mod invite_file;
pub(crate) mod tokens;

pub const LOCAL_HUB_ID: &str = "local";
pub const DEFAULT_HUB_ADDRESS: &str = "http://127.0.0.1:7370";
const DEFAULT_HUB_PORT: u16 = 7370;
const POLL_WAIT_S: u64 = 25;
const BACKOFF_MAX_S: f64 = 30.0;
/// inbound older than this gets the "sent N hours ago" note
const STALE_AFTER_S: i64 = 3600;
const STATES: [&str; 4] = ["queued", "sent", "delivered", "read"];
pub const LEGACY_ATTACHMENT_MAX: u64 = 25 * 1024 * 1024;
const FILE_TIMEOUT: Duration = Duration::from_secs(3600);

#[derive(Clone, Copy, Debug)]
pub struct AttachmentLimit {
    pub bytes: u64,
    pub legacy: bool,
    /// a v2 hub's limit bounds a whole message, its text and files together
    /// (`max_message_bytes`); a v1 hub's bounds each file
    pub per_message: bool,
}

#[logged]
impl AttachmentLimit {
    pub fn from_health(health: &Value) -> Self {
        let per_message = health["max_message_bytes"].as_u64().filter(|n| *n > 0 && *n <= 9_007_199_254_740_991);
        match per_message.or_else(|| health["max_attachment_bytes"].as_u64().filter(|n| *n > 0 && *n <= 9_007_199_254_740_991)) {
            Some(bytes) => Self { bytes, legacy: false, per_message: per_message.is_some() },
            None => Self { bytes: LEGACY_ATTACHMENT_MAX, legacy: true, per_message: false },
        }
    }
    /// A whole message against a per-message limit (a v2 hub): its text and
    /// its files together.
    pub fn check_message(&self, body_bytes: u64, file_bytes: u64) -> Result<()> {
        let total = body_bytes + file_bytes;
        if self.per_message && total > self.bytes {
            crate::refuse!(
                BadRequest,
                "this message is {total} bytes with its files; the hub takes at most {} bytes per message (text and files together)",
                self.bytes
            );
        }
        Ok(())
    }
    pub fn message(&self) -> String {
        if self.legacy { "attachment exceeds 25 MB (this hub doesn't state its limit; using 25 MB)".into() }
        else { format!("attachment exceeds hub limit of {} bytes", self.bytes) }
    }
    pub fn check(&self, bytes: u64) -> Result<()> {
        if bytes > self.bytes { crate::refuse!(BadRequest, "{}", self.message()); }
        Ok(())
    }
}

#[logged]
async fn attachment_limit_at(engine: &Engine, address: &str) -> AttachmentLimit {
    let health = async {
        let response=transport::send_for(engine, HTTP.get(format!("{address}/healthz")).timeout(Duration::from_secs(5))).await?;
        Ok::<Value,anyhow::Error>(response.error_for_status()?.json::<Value>().await?)
    }.await.unwrap_or(Value::Null);
    AttachmentLimit::from_health(&health)
}

#[logged]
pub async fn attachment_limit(engine: &Engine, org_id: i64, peer: &str) -> Result<AttachmentLimit> {
    crate::domain::orginbox::require_enabled(engine, org_id).await?;
    // Debug rig uses canned health documents, never a real hub or identity
    // (unless it hosts its own loopback hub).
    #[cfg(debug_assertions)]
    if crate::rig::active() && !crate::rig::hub() {
        let health = std::fs::read(engine.cfg.path("rig-hub-limits.json"))
            .ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()).unwrap_or(Value::Null);
        return Ok(AttachmentLimit::from_health(&health[peer]));
    }
    if offline() { return Ok(AttachmentLimit::from_health(&Value::Null)); }
    let parts = participants(engine).await?;
    let Some(p) = parts.iter().find(|p| p.org_id == org_id) else { crate::refuse!(BadRequest, "no mail hub is configured for this organization"); };
    let Some((_, address)) = pick_hub(engine, p, peer.trim().trim_start_matches("@net:")) else {
        crate::refuse!(BadRequest, "no mail hub is enabled for this organization");
    };
    isolation::run(engine, &[org_id], async { Ok(attachment_limit_at(engine, &address).await) }).await
}

static HTTP: LazyLock<reqwest::Client> = LazyLock::new(|| {
    reqwest::Client::builder()
        .connect_timeout(transport::DIRECT_CONNECT_TIMEOUT)
        // Hub addresses name the final API endpoint. A redirect followed by
        // a connect failure must not look like an initial failure and replay
        // an already accepted POST through the proxy.
        .redirect(reqwest::redirect::Policy::none())
        // Direct first; transport retries only a failed initial connection
        // through the system/env proxy, as the read-only health Test does.
        .no_proxy()
        .user_agent(concat!("orgtree-engine/", env!("CARGO_PKG_VERSION")))
        .build()
        .unwrap_or_default()
});

#[derive(Clone, Debug, Default, PartialEq)]
struct Status {
    connected: bool,
    last_ok: Option<String>,
    error: Option<String>,
}

/// One org taking part, as one pass saw it.
#[derive(Clone)]
pub struct Part {
    org_id: i64,
    slug: String,
    name: String,
    net_slug: String,
    secret: String,
    /// enabled hubs: (id, address)
    hubs: Vec<(String, String)>,
    /// hub ids this org is registered on (at their current address)
    registered: HashSet<String>,
}

impl std::fmt::Debug for Part {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Part")
            .field("org_id", &self.org_id)
            .field("slug", &self.slug)
            .field("net_slug", &self.net_slug)
            .field("secret", &"*****")
            .field("hubs", &self.hubs)
            .field("registered", &self.registered)
            .finish()
    }
}

impl Part {
    fn auth(&self) -> String {
        format!("{}:{}", self.net_slug, self.secret)
    }
}

#[derive(Default)]
pub struct Net {
    payload: payload::State,
    pub isolation: isolation::Gates,
    pictures: pictures::State,
    /// Fair bounded admission scan; unavailable peers cannot pin the first page.
    drain_cursor: std::sync::atomic::AtomicI64,
    /// (org id, hub id) → connection status
    status: papaya::HashMap<(i64, String), Status>,
    /// hub address → its roster
    rosters: papaya::HashMap<String, Arc<Vec<Value>>>,
    /// hub address → the name it gave itself
    names: papaya::HashMap<String, String>,
    /// hub address → the version it reports (a v1 hub reports none)
    versions: papaya::HashMap<String, String>,
    /// hub address → estimated `(hub_now_ms - local_now_ms)` clock offset from `/healthz` and `/api/poll`
    pub(crate) clock_offsets: papaya::HashMap<String, i64>,
    /// hub address → (not before, consecutive failures)
    backoff: papaya::HashMap<String, (Instant, u32)>,
    /// receipts owed: (org id, hub message id, state) → hub address
    owed: papaya::HashMap<(i64, String, &'static str), String>,
    /// Confirmed consumption may arrive before participants load at startup.
    /// Keep the hub id until a sender pass can resolve its address.
    read_owed: papaya::HashMap<(i64, String), String>,
    /// Inbound hub cancel news seen locally: (org id, hub id, net_id).
    /// Used together with `ot.orgs.net->'cancel_seen'` so a `"not_found"`
    /// answer to a pre-delivery read claim is never approved when cancel news
    /// was already received for that message.
    pub(crate) local_cancels: papaya::HashSet<(i64, String, String)>,
    /// running long polls: hub address → (its registered members, stop token)
    pollers: papaya::HashMap<String, (String, CancellationToken)>,
    /// (org id, hub id) → the hub's id and short names as last known, also while it is down (`feeds::keep_hub_name`)
    pub(crate) hub_names: papaya::HashMap<(i64, String), crate::domain::hub_names::HubName>,
    /// (org id, hub id) → the row's saved address, also of a hub that takes no part: how `feeds::label` names it
    pub(crate) hub_addresses: papaya::HashMap<(i64, String), String>,
    /// the participants of the last pass
    pub(crate) parts: ArcSwap<Vec<Part>>,
    /// Typing heartbeats for Hubchat (`typing`): memory only.
    pub(crate) typing: typing::State,
    /// What each org last told each hub about being busy (`presence`).
    pub(crate) presence: presence::State,
    /// What each org last sent each hub as its display name (`profile`).
    pub(crate) profile: profile::State,
    /// Hub threads (Mail hub 2.7.0 `threads`): what the client keeps in memory about them.
    pub(crate) threads: threads::State,
    /// Blocking (Mail hub 2.6.0): (hub address, org's hub slug) → the hub's
    /// last word (whom the org blocks there, who blocks the org there).
    pub(crate) blocks: papaya::HashMap<(String, String), (Vec<String>, Vec<String>)>,
    /// Block changes a hub refused (hub, slug, address, on): not asked again
    /// this run.
    pub(crate) block_refused: papaya::HashSet<(String, String, String, bool)>,
    /// hub address → (lists the `blocking` feature, when read): its
    /// `/healthz`, read again after `blocks::FEATURE_TTL`
    pub(crate) blocking_feature: papaya::HashMap<String, (bool, Instant)>,
    /// hub address → (lists the `lockdown` feature, when read)
    pub(crate) lockdown_feature: papaya::HashMap<String, (bool, Instant)>,
    /// Lockdown (Mail hub 2.6.0): (hub address, org's hub slug) → the contacts in lockdown there, open|closed
    pub(crate) locked: papaya::HashMap<(String, String), std::collections::BTreeMap<String, String>>,
    /// org id → when its last lockdown list-edit notice went out (one a minute)
    pub(crate) lockdown_noticed: papaya::HashMap<i64, Instant>,
    /// Live requests only; durable intent remains in PostgreSQL.
    pub(crate) transfer_stops: papaya::HashMap<String, CancellationToken>,
    /// Sealed per-hub access tokens + recoverable token hold state (Mail hub 2.10.0).
    pub(crate) tokens: tokens::HubTokens,
    #[cfg(debug_assertions)]
    rig_workers: std::sync::atomic::AtomicBool,
    kick: tokio::sync::Notify,
    errands: Beside,
    /// presence, and what the org says of its threads
    telling: Beside,
}

/// Network mail is paused for this run (a scratch copy holds real
/// identities: it must never reach a real hub as them).
#[logged]
pub fn offline() -> bool {
    (crate::mailhub::safe_start() && !crate::rig::hub()) || std::env::var("ORGTREE_NET_OFFLINE").as_deref() == Ok("1")
}

/// Fixtures: the organization takes part with these hubs (id, address, the version it told, the addresses on
/// its roster), each registered and connected. No pass runs and nothing is polled.
#[cfg(test)]
#[nolog]
pub(crate) fn fixture_hubs(engine: &Engine, org_id: i64, net_slug: &str, hubs: &[(&str, &str, Option<&str>, &[&str])]) {
    for (id, addr, version, roster) in hubs {
        engine.net.status.pin().insert((org_id, id.to_string()), Status { connected: true, ..Default::default() });
        engine.net.rosters.pin().insert(addr.to_string(), Arc::new(roster.iter().map(|s| serde_json::json!({ "slug": s })).collect()));
        engine.net.names.pin().insert(addr.to_string(), id.to_string());
        if let Some(v) = version {
            engine.net.versions.pin().insert(addr.to_string(), v.to_string());
        }
    }
    engine.net.parts.store(Arc::new(vec![Part {
        org_id,
        slug: "fixture".into(),
        name: "fixture".into(),
        net_slug: net_slug.into(),
        secret: "s3cret".into(),
        hubs: hubs.iter().map(|h| (h.0.to_string(), h.1.to_string())).collect(),
        registered: hubs.iter().map(|h| h.0.to_string()).collect(),
    }]));
}

/// How long a poller waits after an answer with something Orgtree could not take yet: the hub gives it again at once.
const UNTAKEN_PAUSE: Duration = Duration::from_secs(3);
#[cfg(test)]
pub(crate) static WITHOUT_PAUSE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
#[nolog]
fn untaken_pause() -> Duration {
    #[cfg(test)]
    if WITHOUT_PAUSE.load(std::sync::atomic::Ordering::SeqCst) {
        return Duration::ZERO;
    }
    UNTAKEN_PAUSE
}
/// How long a poller leaves feed news out after its hub refused it (HTTP 422).
const FEEDS_REFUSED_FOR: Duration = Duration::from_secs(300);

/// Wake the sender now (a send queued a row, settings changed, the hub came up).
#[logged]
pub fn kick(engine: &Engine) {
    engine.net.kick.notify_one();
}

fn now_iso() -> String {
    crate::util::now_iso()
}

/// A bare host is a valid hub address: no scheme means http, no port means 7370.
#[logged]
pub fn normalize_address(addr: &str) -> String {
    let a = addr.trim().trim_end_matches('/');
    if a.is_empty() {
        return String::new();
    }
    let a = if a.contains("://") { a.to_string() } else { format!("http://{a}") };
    match reqwest::Url::parse(&a) {
        Ok(u) if u.scheme() == "http" && u.port().is_none() && u.host_str().is_some() && !discovery::has_port(&a) => {
            let mut v = u.clone();
            let _ = v.set_port(Some(DEFAULT_HUB_PORT));
            v.to_string().trim_end_matches('/').to_string()
        }
        _ => a,
    }
}

fn sanitize_user(user: &str) -> String {
    let s: String = user.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '-' }).collect();
    let s = s.trim_matches('-').to_lowercase();
    if s.is_empty() { "user".into() } else { s }
}

fn username() -> String {
    sanitize_user(&std::env::var("USERNAME").or_else(|_| std::env::var("USER")).unwrap_or_default())
}

/// Where this machine's own hub answers: the hosted hub, else a configured
/// default, else the standard address.
#[logged]
pub fn local_address(engine: &Engine) -> String {
    if let Some(a) = engine.hub.address.load_full() {
        return a.as_str().to_string();
    }
    engine
        .settings
        .defaults()
        .get("net_hub_address")
        .and_then(Value::as_str)
        .map(normalize_address)
        .filter(|a| !a.is_empty())
        .unwrap_or_else(|| DEFAULT_HUB_ADDRESS.to_string())
}

/// A new org's hub list: this machine's hub when it auto-connects, then the
/// typed remote hubs, each with its own id (per-hub state survives an
/// address edit; hub names are learned on connect).
#[logged]
pub fn hub_entries(engine: &Engine, autoconnect: bool, remote: &[String]) -> Vec<Value> {
    let mut hubs = Vec::new();
    if autoconnect {
        hubs.push(json!({ "id": LOCAL_HUB_ID, "address": local_address(engine), "enabled": true }));
    }
    for a in remote.iter().map(|a| a.trim()).filter(|a| !a.is_empty()) {
        hubs.push(json!({ "id": crate::util::random_hex(4), "address": a, "enabled": true }));
    }
    hubs
}

/// Stable per-hub keys are required by registration and connection status.
#[nolog]
pub fn assign_hub_ids(hubs:&mut Value)->bool {
    let Some(hubs)=hubs.as_array_mut() else {return false};
    let reserved:HashSet<String>=hubs.iter().filter_map(|h|h["id"].as_str())
        .filter(|id|!id.is_empty()).map(str::to_owned).collect();
    let mut seen=HashSet::new();let mut changed=false;
    for hub in hubs.iter_mut().filter(|h|h.is_object()) {
        if let Some(id)=hub["id"].as_str().filter(|id|!id.is_empty()) {
            if seen.insert(id.to_owned()) {continue;}
        }
        let id=loop {
            let id=crate::util::random_hex(4);
            if !reserved.contains(&id)&&seen.insert(id.clone()) {break id;}
        };
        hub["id"]=json!(id);changed=true;
    }
    changed
}

/// Mint the org's identity and hub list when it has none (idempotent: an
/// existing identity is never touched — the address is permanent).
#[logged]
pub async fn ensure_identity(engine: &Engine, org_id: i64, org_slug: &str) -> Result<Value> {
    let client = engine.db.get().await?;
    let net: Value = client.query_one("SELECT net FROM ot.orgs WHERE id = $1", &[&org_id]).await?.get(0);
    let has_identity = net.pointer("/identity/secret").and_then(Value::as_str).map(|s| !s.is_empty()).unwrap_or(false);
    let mut patch = Map::new();
    if !has_identity {
        let secret = crate::util::random_hex(16);
        let fp = hex::encode(Sha256::digest(secret.as_bytes()));
        patch.insert(
            "identity".into(),
            json!({ "secret": secret, "fingerprint": fp, "slug": format!("{org_slug}.{}.{}", username(), &fp[..6]),
                    "minted_at": now_iso() }),
        );
    }
    if net.get("hubs").map(|h| !h.is_array()).unwrap_or(true) {
        let auto = net.get("autoconnect").and_then(Value::as_bool).unwrap_or(true);
        patch.insert("autoconnect".into(), json!(auto));
        let hubs = if auto { json!([{ "id": LOCAL_HUB_ID, "address": local_address(engine), "enabled": true }]) } else { json!([]) };
        patch.insert("hubs".into(), hubs);
    }
    if patch.is_empty() {
        return Ok(net);
    }
    // never overwrite an identity another writer minted first
    let row = client
        .query_one(
            "UPDATE ot.orgs SET net = CASE WHEN coalesce(net->'identity'->>'secret', '') <> '' THEN net || ($2::jsonb - 'identity')
                                       ELSE net || $2::jsonb END
              WHERE id = $1 RETURNING net",
            &[&org_id, &Value::Object(patch)],
        )
        .await?;
    if !has_identity {
        // the org now has an address: its app-feed summary and
        // local-orgs.json (local_orgs.rs) carry it
        engine.app.org_changed(org_id);
    }
    Ok(row.get(0))
}

/// Every org taking part, its identity backfilled, the local hub entry
/// pointed at the hub this engine hosts, and stale registrations dropped.
#[logged]
async fn participants(engine: &Engine) -> Result<Vec<Part>> {
    let rows = {
        let client = engine.db.get().await?;
        client.query("SELECT id, slug, name, net, settings FROM ot.orgs WHERE state = 'active' ORDER BY id", &[]).await?
    };
    let hosted = engine.hub.address.load_full().map(|a| a.as_str().to_string());
    let locked = lockdown::locked_orgs(&**engine.db.get().await?).await?;
    let mut out = Vec::new();
    for r in rows {
        let org_id: i64 = r.get(0);
        // also with a closed org mailbox: its stored feeds are still named (`hub_feeds::named_among`)
        feeds::load_hub_names(engine, org_id, &r.get::<_, Value>(3));
        if !crate::domain::orginbox::enabled(&r.get::<_,Value>(4)) { continue; }
        let slug: String = r.get(1);
        let name: String = r.get(2);
        let mut net: Value = r.get(3);
        if net.pointer("/identity/secret").is_none() || !net["hubs"].is_array() {
            net = match ensure_identity(engine, org_id, &slug).await {
                Ok(n) => n,
                Err(e) => {
                    tracing::warn!(org = %slug, error = %format!("{e:#}"), "network identity could not be minted");
                    continue;
                }
            };
        }
        // Earlier AddHub saves had no per-hub id, so participants silently
        // skipped them. Repair them once, without overwriting a concurrent
        // settings edit or changing an existing valid registration key.
        let original=net["hubs"].clone();let mut repaired=original.clone();
        if assign_hub_ids(&mut repaired) {
            let row=engine.db.get().await?.query_opt(
                "UPDATE ot.orgs SET net=jsonb_set(net,'{hubs}',$2) WHERE id=$1 AND net->'hubs'=$3 RETURNING net",
                &[&org_id,&repaired,&original]).await?;
            let Some(row)=row else {continue};
            net=row.get(0);
        }
        // the hosted hub's address wins for the implicit local entry
        if let Some(addr) = &hosted {
            let stale = net["hubs"].as_array().map(|hs| {
                hs.iter().any(|h| h["id"] == json!(LOCAL_HUB_ID) && h["address"].as_str().map(|a| a.trim_end_matches('/')) != Some(addr))
            });
            if stale == Some(true) {
                let mut hubs = net["hubs"].clone();
                for h in hubs.as_array_mut().into_iter().flatten() {
                    if h["id"] == json!(LOCAL_HUB_ID) {
                        h["address"] = json!(addr);
                    }
                }
                let client = engine.db.get().await?;
                client
                    .execute("UPDATE ot.orgs SET net = jsonb_set(net, '{hubs}', $2) WHERE id = $1", &[&org_id, &hubs])
                    .await?;
                net["hubs"] = hubs;
            }
        }
        let mut hubs=Vec::<(String,String)>::new();
        for hub in net["hubs"].as_array().into_iter().flatten() {
            if !hub["enabled"].as_bool().unwrap_or(true) {continue;}
            let (Some(id),Some(input))=(hub["id"].as_str(),hub["address"].as_str()) else {continue};
            if input.trim().is_empty() {continue;}
            let known=net["state"][id]["address"].as_str();
            let address=discovery::for_connection(engine,org_id,id,input,known).await;
            hubs.push((id.to_owned(),address));
        }
        // a rig run reaches the hub it hosts and those its script started, never another
        if crate::rig::hub() {
            hubs.retain(|(_, a)| crate::rig::reaches(hosted.as_deref(), a));
        }
        // lockdown: a hub that can't enforce it carries none of the org's
        // mail, presence or registration while it is on (user 2026-11-25 14:08Z, answer 5)
        if locked.contains(&org_id) {
            let mut kept = Vec::with_capacity(hubs.len());
            for (id, addr) in hubs {
                if !lockdown::suspended(engine, true, &addr).await {
                    kept.push((id, addr));
                }
            }
            hubs = kept;
        }
        // a registration counts only for the address it was earned against
        let state = net["state"].as_object().cloned().unwrap_or_default();
        let current: std::collections::HashMap<&str, &str> = hubs.iter().map(|(i, a)| (i.as_str(), a.as_str())).collect();
        let stale: Vec<String> = state
            .iter()
            .filter(|(k, v)| current.get(k.as_str()).map(|a| v["address"].as_str() != Some(*a)).unwrap_or(true))
            .map(|(k, _)| k.clone())
            .collect();
        if !stale.is_empty() {
            let client = engine.db.get().await?;
            client
                .execute("UPDATE ot.orgs SET net = jsonb_set(net, '{state}', (net->'state') - $2::text[]) WHERE id = $1", &[&org_id, &stale])
                .await?;
        }
        let registered: HashSet<String> = hubs
            .iter()
            .filter(|(id, addr)| {
                let cell = &state.get(id.as_str()).cloned().unwrap_or(Value::Null);
                cell["registered_at"].is_string() && cell["address"].as_str() == Some(addr.as_str())
            })
            .map(|(id, _)| id.clone())
            .collect();
        let (Some(net_slug), Some(secret)) = (net.pointer("/identity/slug").and_then(Value::as_str), net.pointer("/identity/secret").and_then(Value::as_str))
        else {
            continue;
        };
        out.push(Part { org_id, slug, name, net_slug: net_slug.to_string(), secret: secret.to_string(), hubs, registered });
    }
    Ok(out)
}

// ------------------------------------------------------------ status

#[logged]
fn backed_off(engine: &Engine, addr: &str) -> bool {
    engine.net.backoff.pin().get(addr).map(|(t, _)| Instant::now() < *t).unwrap_or(false)
}

#[logged]
fn failed(engine: &Engine, addr: &str) {
    let map = engine.net.backoff.pin();
    let n = map.get(addr).map(|(_, n)| n + 1).unwrap_or(1);
    let wait = BACKOFF_MAX_S.min(2f64.powi(n as i32));
    map.insert(addr.to_string(), (Instant::now() + Duration::from_secs_f64(wait), n));
}

#[logged]
fn succeeded(engine: &Engine, addr: &str) {
    engine.net.backoff.pin().remove(addr);
}

/// Work sorted by the hub it is for, each hub's in its order. Hubs are asked side by side, so one that says
/// nothing takes no place from the others.
#[nolog]
fn by_hub<T>(work: impl IntoIterator<Item = (String, T)>) -> Vec<Vec<T>> {
    let mut hubs: std::collections::BTreeMap<String, Vec<T>> = std::collections::BTreeMap::new();
    for (address, w) in work {
        hubs.entry(address).or_default().push(w);
    }
    hubs.into_values().collect()
}

/// Record a connection status; the org's network panel updates on a change.
#[logged]
fn set_status(engine: &Engine, org_id: i64, hub_id: &str, connected: bool, error: Option<String>) {
    let key = (org_id, hub_id.to_string());
    let map = engine.net.status.pin();
    let prev = map.get(&key).cloned().unwrap_or_default();
    let next = Status {
        connected,
        last_ok: if connected { Some(now_iso()) } else { prev.last_ok.clone() },
        error: if connected { None } else { error },
    };
    let changed = prev.connected != next.connected || prev.error != next.error;
    map.insert(key, next);
    // a hub that comes back may have restarted and forgotten the org's busy
    if prev.connected && !connected {
        engine.net.presence.forget(org_id, hub_id);
        // nor is what the other side said of its threads there known any longer (`net/threads.rs`)
        engine.net.threads.forget(org_id, hub_id);
        payload::routes::lost(engine, org_id, hub_id);
    }
    if prev.connected != connected {crate::runtime::watchdogs::events::emit(engine,crate::runtime::watchdogs::events::event(if connected{"hub.up"}else{"hub.down"},crate::runtime::watchdogs::events::Scope::Org(org_id),json!({"hub":hub_id})));}
    if changed {
        if let Some(o) = engine.orgs.by_id(org_id) {
            changes::notify(engine, &o, vec![Change::Net]);
        }
    }
}

/// SQL: the row's hub (`{t}.org_id`, `{t}.hub`) is in its organization's list, switched on or not.
#[nolog]
fn listed(t: &str) -> String {
    format!(
        "EXISTS (SELECT 1 FROM ot.orgs lo, jsonb_array_elements(CASE WHEN jsonb_typeof(lo.net->'hubs')='array' THEN lo.net->'hubs' ELSE '[]' END) lh
                  WHERE lo.id={t}.org_id AND lh->>'id'={t}.hub)"
    )
}

/// Whether this org's connection to this hub is up.
#[nolog]
fn connected(engine: &Engine, org_id: i64, hub_id: &str) -> bool {
    engine.net.status.pin().get(&(org_id, hub_id.to_string())).is_some_and(|s| s.connected)
}

/// Live hub clock offsets (`hub_id -> hub_now_ms - local_now_ms`) held in memory for `org_id`.
#[nolog]
pub(crate) fn clock_offsets_for_org(engine: &Engine, org_id: i64) -> std::collections::HashMap<String, i64> {
    let mut out = std::collections::HashMap::new();
    let parts = engine.net.parts.load_full();
    if let Some(p) = parts.iter().find(|p| p.org_id == org_id) {
        let live = engine.net.clock_offsets.pin();
        for (hid, addr) in &p.hubs {
            if let Some(off) = live.get(addr).copied() {
                out.insert(hid.clone(), off);
            }
        }
    }
    out
}

/// Adopt a roster (and the hub's name and version); every org on that hub
/// sees it. Returns true when a hub version change invalidated cached feature
/// flags (so a running poller can re-probe `/healthz` and re-poll immediately).
#[logged]
fn set_roster(engine: &Engine, addr: &str, name: Option<&str>, version: Option<&str>, roster: Vec<Value>) -> bool {
    let mut changed = false;
    let mut features_invalidated = false;
    if let Some(n) = name.filter(|n| !n.is_empty()) {
        let names = engine.net.names.pin();
        if names.get(addr).map(String::as_str) != Some(n) {
            names.insert(addr.to_string(), n.to_string());
            changed = true;
        }
    }
    // every answer that names a v2 hub gives its version: one that names
    // itself without one is a v1 hub
    let next_version = version.filter(|v| !v.is_empty());
    let mut version_change: Option<(Option<&str>, bool)> = None;
    if name.is_some() || next_version.is_some() {
        let prev = engine.net.versions.pin().get(addr).cloned();
        match next_version {
            Some(v) if prev.as_deref() != Some(v) => {
                version_change = Some((Some(v), prev.is_some()));
            }
            None if name.is_some() && prev.is_some() => {
                version_change = Some((None, true));
            }
            _ => {}
        }
    }
    if let Some((new_ver, had_prev_version)) = version_change {
        // Invalidate cached features BEFORE publishing the new version so no concurrent caller
        // can observe the upgraded version alongside stale pre-upgrade cached features.
        let parts = engine.net.parts.load();
        let invalidated = engine.net.presence.invalidate_for_addr(addr, new_ver, &parts, had_prev_version);
        if had_prev_version || invalidated {
            engine.net.blocking_feature.pin().remove(addr);
            engine.net.lockdown_feature.pin().remove(addr);
            engine.net.pictures.invalidate_addr(addr);
            kick(engine);
            features_invalidated = true;
        }
        let versions = engine.net.versions.pin();
        match new_ver {
            Some(v) => {
                versions.insert(addr.to_string(), v.to_string());
            }
            None => {
                versions.remove(addr);
            }
        }
        changed = true;
    }
    let rosters = engine.net.rosters.pin();
    if rosters.get(addr).map(|r| r.as_slice() != roster.as_slice()).unwrap_or(true) {
        rosters.insert(addr.to_string(), Arc::new(roster));
        changed = true;
    }
    if changed {
        for p in engine.net.parts.load().iter() {
            if p.hubs.iter().any(|(_, a)| a == addr) {
                if let Some(o) = engine.orgs.by_id(p.org_id) {
                    changes::notify(engine, &o, vec![Change::Net]);
                }
            }
        }
    }
    features_invalidated
}

#[logged]
async fn set_registered(engine: &Engine, org_id: i64, hub_id: &str, addr: Option<&str>) -> Result<()> {
    let client = engine.db.get().await?;
    let cell = match addr {
        Some(a) => json!({ "registered_at": now_iso(), "address": a }),
        None => Value::Null,
    };
    client
        .execute(
            "UPDATE ot.orgs SET net = jsonb_set(CASE WHEN jsonb_typeof(net->'state') = 'object' THEN net ELSE net || '{\"state\":{}}' END,
                                                ARRAY['state', $2], $3, true)
              WHERE id = $1",
            &[&org_id, &hub_id, &cell],
        )
        .await?;
    Ok(())
}

/// Record a hub token hold synchronously (from upload/download/profile paths
/// that hold `&Engine`). Notifies affected orgs immediately.
#[nolog]
pub(crate) fn note_token_hold(engine: &Engine, addr: &str, code: &str, detail: &str) {
    let changed = engine.net.tokens.set_hold(addr, code, detail);
    let canonical = tokens::canonical_url(addr);
    for p in engine.net.parts.load().iter() {
        for (hid, a) in &p.hubs {
            if tokens::canonical_url(a) == canonical {
                set_status(engine, p.org_id, hid, false, Some(detail.to_string()));
                if changed {
                    if let Some(o) = engine.orgs.by_id(p.org_id) {
                        changes::notify(engine, &o, vec![Change::Net]);
                    }
                }
            }
        }
    }
}

/// Record a hub token hold; for the bundled local hub, attempts bounded
/// auto-reprovision of the local `member` token first so local orgs recover
/// automatically after a machine move or token rotation.
#[nolog]
async fn record_token_hold(engine: &Arc<Engine>, addr: &str, code: &str, detail: &str) {
    let canonical = tokens::canonical_url(addr);
    if tokens::HubTokens::is_local_hub(engine, &canonical)
        && code != "hub_token_scope"
        && crate::mailhub::ensure_local_tokens(engine, true).await.is_ok()
    {
        engine.net.tokens.clear_hold(&canonical);
        succeeded(engine, addr);
        kick(engine);
        return;
    }
    note_token_hold(engine, addr, code, detail);
}

#[nolog]
fn clear_token_hold(engine: &Engine, addr: &str) {
    if engine.net.tokens.clear_hold(addr) {
        succeeded(engine, addr);
        let canonical = tokens::canonical_url(addr);
        for p in engine.net.parts.load().iter() {
            for (_, a) in &p.hubs {
                if tokens::canonical_url(a) == canonical {
                    if let Some(o) = engine.orgs.by_id(p.org_id) {
                        changes::notify(engine, &o, vec![Change::Net]);
                    }
                }
            }
        }
    }
}

/// Low-frequency `/healthz` probe for hubs sitting in a token hold: if the hub
/// turned `secure = false` (or now accepts the stored token), release the hold
/// automatically so Orgtree recovers without manual intervention.
#[nolog]
async fn recheck_held_hubs(engine: &Arc<Engine>) {
    let due = engine.net.tokens.take_due_rechecks(tokens::RECHECK_INTERVAL);
    for addr in due {
        if !crate::rig::reaches(engine.hub.address.load_full().as_deref().map(String::as_str), &addr) {
            continue;
        }
        let Some(health) = transport::healthz_for(engine, &addr, Duration::from_secs(3)).await else {
            continue;
        };
        if health["ok"] != true {
            continue;
        }
        let secure = health["secure"].as_bool().unwrap_or(false);
        let tok_ok = health["token"]["valid"].as_bool() == Some(true)
            && health["token"]["kind"].as_str().is_none_or(|k| k == "member");
        if !secure || tok_ok {
            clear_token_hold(engine, &addr);
            kick(engine);
        }
    }
}

// ------------------------------------------------------------ the loops

/// Start the client (not in a paused run).
#[logged]
pub fn start(engine: &Arc<Engine>) {
    engine.net.tokens.ensure_loaded(engine);
    if offline() {
        tracing::info!("network mail is paused for this run (safe start)");
        return;
    }
    transfers::start(engine);
    let eng = engine.clone();
    tokio::spawn(async move {
        loop {
            tokio::select! {
                biased;
                _ = eng.shutdown.cancelled() => break,
                _ = eng.net.kick.notified() => {}
                _ = tokio::time::sleep(Duration::from_secs(3)) => {}
            }
            tokio::select! {
                biased;
                _ = eng.shutdown.cancelled() => break,
                r = pass(&eng) => {
                    if let Err(e) = r {
                        tracing::warn!(error = %format!("{e:#}"), "network mail pass failed");
                    }
                }
            }
        }
        for (_, (_, t)) in eng.net.pollers.pin().iter() {
            t.cancel();
        }
    });
}

/// Hard upper bound for best-effort `POST /api/offline` notifications on graceful shutdown.
pub const SHUTDOWN_OFFLINE_TIMEOUT: Duration = Duration::from_millis(1500);

/// Collect `(hub_address, space_separated_X-Org-Auth)` targets for reachable hubs
/// that advertised the `offline` `/healthz` feature (Mail hub 2.10.1+).
#[nolog]
fn shutdown_targets(engine: &Engine) -> Vec<(String, String)> {
    let parts = engine.net.parts.load_full();
    let hosted = engine.hub.address.load_full();
    let mut by_addr: std::collections::BTreeMap<String, (bool, Vec<String>)> = std::collections::BTreeMap::new();
    for p in parts.iter() {
        for (hid, addr) in &p.hubs {
            if !p.registered.contains(hid) {
                continue;
            }
            let entry = by_addr.entry(addr.clone()).or_default();
            if engine.net.presence.features_read(p.org_id, hid).is_some_and(|f| f.offline) {
                entry.0 = true;
            }
            let auth = p.auth();
            if !entry.1.contains(&auth) {
                entry.1.push(auth);
            }
        }
    }
    let mut out = Vec::new();
    for (addr, (supports_offline, auths)) in by_addr {
        if !supports_offline || auths.is_empty() {
            continue;
        }
        if !crate::rig::reaches(hosted.as_deref().map(String::as_str), &addr) {
            continue;
        }
        if backed_off(engine, &addr) || engine.net.tokens.is_held(&addr) {
            continue;
        }
        out.push((addr, auths.join(" ")));
    }
    out
}

/// Best-effort graceful shutdown presence signal (Mail hub 2.10.1 `offline` feature).
/// Cancels active hub pollers immediately and sends one batched `POST /api/offline`
/// per reachable `"offline"`-capable hub in parallel, bounded by [`SHUTDOWN_OFFLINE_TIMEOUT`].
/// Never returns an error and never delays shutdown past the timeout.
#[logged]
pub async fn shutdown(engine: &Arc<Engine>) {
    shutdown_with(engine, offline()).await;
}

#[nolog]
async fn shutdown_with(engine: &Arc<Engine>, is_offline: bool) {
    for (_, (_, t)) in engine.net.pollers.pin().iter() {
        t.cancel();
    }
    if is_offline {
        return;
    }
    // Let cancelled poller tasks drop open sockets before or alongside POST /api/offline.
    tokio::task::yield_now().await;
    let targets = shutdown_targets(engine);
    if targets.is_empty() {
        return;
    }
    let futs = targets.into_iter().map(|(addr, auth)| {
        let eng = engine.clone();
        async move {
            let req = HTTP
                .post(format!("{addr}/api/offline"))
                .timeout(SHUTDOWN_OFFLINE_TIMEOUT)
                .header("X-Org-Auth", auth)
                .json(&json!({}));
            let _ = transport::send_for(&eng, req).await;
        }
    });
    let _ = tokio::time::timeout(SHUTDOWN_OFFLINE_TIMEOUT, futures::future::join_all(futs)).await;
}

/// Work the pass starts beside the mail, one run at a time (`beside`).
#[derive(Default)]
struct Beside {
    running: std::sync::atomic::AtomicBool,
    again: std::sync::atomic::AtomicBool,
}

/// Run `work` in a task of its own, so the mail never waits for it. Asked for while a run is on, it runs once more
/// after that one, never beside it.
#[nolog]
fn beside<F: std::future::Future<Output = ()> + Send + 'static>(engine: &Arc<Engine>, which: fn(&Net) -> &Beside, work: fn(Arc<Engine>) -> F) {
    use std::sync::atomic::Ordering::SeqCst;
    which(&engine.net).again.store(true, SeqCst);
    if which(&engine.net).running.swap(true, SeqCst) {
        return;
    }
    /// also when the work panics
    struct Running(Arc<Engine>, fn(&Net) -> &Beside);
    impl Drop for Running {
        #[nolog]
        fn drop(&mut self) {
            (self.1)(&self.0.net).running.store(false, SeqCst);
        }
    }
    let running = Running(engine.clone(), which);
    let engine = engine.clone();
    tokio::spawn(async move {
        while which(&engine.net).again.swap(false, SeqCst) {
            tokio::select! {
                biased;
                _ = engine.shutdown.cancelled() => return,
                _ = work(engine.clone()) => {}
            }
        }
        drop(running);
        // asked for between the last look and the end of the run: the next pass starts it
        if which(&engine.net).again.load(SeqCst) {
            kick(&engine);
        }
    });
}

/// What needs an answer from a hub before the organization can use it, or can wait: registrations, display names,
/// hubs that refused a token, thread creates without a clear answer. A registration kicks the pass.
#[logged]
async fn errands(engine: Arc<Engine>) {
    recheck_held_hubs(&engine).await;
    let parts = engine.net.parts.load_full();
    register_pending(&engine, &parts).await;
    profile::sync(&engine, &parts).await;
    crate::domain::hub_thread_ops::settle_stale(&engine).await;
}

/// The hub lists of a pass, for everyone. A hub an org has no longer (or has new) in it changes how mentions name the
/// org's other hubs (`feeds::org_hub_rows` reads this list too), so those orgs' desktops read again: `load_hub_names`
/// told them when the name went, which can be before this. Returns the orgs told; the same lists tell nobody.
#[nolog]
pub(crate) fn publish_parts(engine: &Engine, parts: Vec<Part>) -> Vec<i64> {
    let lists = |parts: &[Part]| -> std::collections::BTreeMap<i64, std::collections::BTreeSet<String>> {
        parts.iter().map(|p| (p.org_id, p.hubs.iter().map(|(id, _)| id.clone()).collect())).collect()
    };
    let now = lists(&parts);
    let before = lists(&engine.net.parts.swap(Arc::new(parts)));
    let orgs: std::collections::BTreeSet<i64> = before.keys().chain(now.keys()).copied().collect();
    let told: Vec<i64> = orgs.into_iter().filter(|o| before.get(o) != now.get(o)).collect();
    for org in &told {
        feeds::mentions_changed(engine, *org);
    }
    told
}

/// The mail and its receipts wait for no hub but their own: whatever else asks a hub goes `beside` them.
#[logged]
async fn pass(engine: &Arc<Engine>) -> Result<()> {
    // failover's end, for every org (local org mail too): told once (`orginbox::watch_failover`)
    if let Err(e) = crate::domain::orginbox::watch_failover(engine).await {
        tracing::warn!(error = %format!("{e:#}"), "org mailbox failover check failed");
    }
    // before the first poll and the first message of this run
    payload::routes::recall(engine).await?;
    let parts = participants(engine).await?;
    publish_parts(engine, parts.clone());
    beside(engine, |n| &n.errands, errands);
    reconcile_pollers(engine, &parts);
    // hub threads: forget what was heard over lost connections, hand on mail held for a settled create-and-bind
    threads::pass(engine).await;
    beside(engine, |n| &n.telling, presence::declare);
    // before the mail, so a new thread's first message can already take every hub
    thread_owed::drain(engine, &parts).await;
    drain(engine, &parts).await?;
    legs::drain(engine, &parts).await?;
    reactions::drain(engine, &parts).await;
    // hub feeds: the org's subscriptions settled, the feeds feed news made due drained
    crate::domain::hub_feed_intake::pass(engine, &parts.iter().map(|p| p.org_id).collect::<Vec<_>>()).await;
    flush_receipts(engine, &parts).await;
    blocks::reconcile(engine, &parts).await;
    lockdown::reconcile(engine, &parts).await;
    pictures::dispatch(engine, &parts);
    Ok(())
}

#[logged]
async fn register_pending(engine: &Arc<Engine>, parts: &[Part]) {
    for p in parts {
        for (hid, addr) in &p.hubs {
            if p.registered.contains(hid) || backed_off(engine, addr) {
                continue;
            }
            if let Some((_, detail)) = engine.net.tokens.hold_for(addr) {
                set_status(engine, p.org_id, hid, false, Some(detail));
                continue;
            }
            let mut body = json!({ "slug": p.net_slug, "org_name": p.name, "username": username(), "client_kinds": true });
            // Mail hub 2.8.0 (`client_kinds`): Orgtree orgs register as "agent/org" when the hub
            // advertises `client_kinds`; older hubs keep omitting `kind` (defaults to "org" there).
            if presence::hub_features(engine, p.org_id, hid, addr).await.client_kinds {
                body["kind"] = json!("agent/org");
            }
            // lockdown: a new registration is never open (review I4); only a hub that keeps lockdowns is told
            let lock = match lockdown::for_hub(engine, p.org_id, hid).await {
                Ok(Some(l)) if lockdown::supports(engine, addr).await => Some(l),
                _ => None,
            };
            if let Some(l) = &lock {
                body["lockdown"] = l.clone();
            }
            let res = request(engine, &[p.org_id], HTTP
                .post(format!("{addr}/api/register"))
                .timeout(Duration::from_secs(10))
                .header("X-Org-Auth", p.auth())
                .json(&body)).await;
            match res {
                Ok(r) if r.status().is_success() => {
                    let data: Value = r.json().await.unwrap_or(Value::Null);
                    if let Some(l) = &lock {
                        let held = data["lockdown"]["rev"].as_i64();
                        let state = if held == l["rev"].as_i64() { "enforced" } else { "pending" };
                        let _ = lockdown::acked(engine, p.org_id, hid, held, state, None).await;
                    }
                    set_roster(engine, addr, data["name"].as_str(), data["version"].as_str(), data["roster"].as_array().cloned().unwrap_or_default());
                    if let Err(e) = set_registered(engine, p.org_id, hid, Some(addr)).await {
                        tracing::warn!(error = %format!("{e:#}"), "registration could not be recorded");
                        continue;
                    }
                    // a hub that had to register the org again may be a rebuilt one: its thread news is read from
                    // the beginning (`net/threads.rs`)
                    threads::registered(engine, p.org_id, hid).await;
                    reactions::registered(engine, p.org_id, hid).await;
                    cancels::registered(engine, p.org_id, hid).await;
                    clear_token_hold(engine, addr);
                    set_status(engine, p.org_id, hid, true, None);
                    succeeded(engine, addr);
                    kick(engine);
                }
                Ok(r) if r.status().as_u16() == 403 => {
                    let body = r.json::<Value>().await.unwrap_or(Value::Null);
                    if let Some((code, detail)) = tokens::parse_hub_token_error(403, &body) {
                        record_token_hold(engine, addr, &code, &detail).await;
                        continue;
                    }
                    failed(engine, addr);
                    set_status(engine, p.org_id, hid, false, Some("register: HTTP 403".into()));
                }
                Ok(r) => {
                    failed(engine, addr);
                    set_status(engine, p.org_id, hid, false, Some(format!("register: HTTP {}", r.status().as_u16())));
                }
                Err(e) => {
                    failed(engine, addr);
                    set_status(engine, p.org_id, hid, false, Some(request_error(&e)));
                }
            }
        }
    }
}

#[nolog]
async fn request(engine: &Engine, orgs: &[i64], req: reqwest::RequestBuilder) -> Result<reqwest::Response> {
    isolation::run(engine, orgs, async { Ok(transport::send_for(engine, req).await?) }).await
}

#[nolog]
fn request_error(e: &anyhow::Error) -> String {
    e.downcast_ref::<reqwest::Error>().map(short_error).unwrap_or_else(|| crate::util::gist(&e.to_string(), 200))
}

fn short_error(e: &reqwest::Error) -> String {
    if e.is_connect() {
        "unreachable".into()
    } else if e.is_timeout() {
        "timed out".into()
    } else {
        "connection failed".into()
    }
}

/// The organization's saved hub list changed: keys of hubs no longer on it are forgotten (`payload::live`).
#[logged]
pub(crate) async fn forget_removed_hub_keys(c: &impl tokio_postgres::GenericClient, org_id: i64) -> Result<()> {
    payload::live::forget_removed(c, org_id).await
}

/// One long poll per hub address that has a registered member; a change in
/// the members restarts it at once (a parked poll covers only the members it
/// was opened with).
#[logged]
fn reconcile_pollers(engine: &Arc<Engine>, parts: &[Part]) {
    let mut wanted: std::collections::BTreeMap<String, Vec<String>> = std::collections::BTreeMap::new();
    for p in parts {
        for (hid, addr) in &p.hubs {
            if p.registered.contains(hid) {
                wanted.entry(addr.clone()).or_default().push(format!("{}:{hid}", p.org_id));
            }
        }
    }
    let wanted: std::collections::BTreeMap<String, String> = wanted.into_iter().map(|(a, mut m)| (a, { m.sort(); m.join(",") })).collect();
    let pollers = engine.net.pollers.pin();
    for (addr, (members, t)) in pollers.iter() {
        if wanted.get(addr) != Some(members) {
            t.cancel();
        }
    }
    pollers.retain(|addr, (members, _)| wanted.get(addr) == Some(members));
    for (addr, members) in wanted {
        if pollers.get(&addr).is_some() {
            continue;
        }
        let stop = engine.shutdown.child_token();
        pollers.insert(addr.clone(), (members, stop.clone()));
        let eng = engine.clone();
        tokio::spawn(async move { poller(eng, addr, stop).await });
    }
}

#[logged]
async fn poller(engine: Arc<Engine>, addr: String, stop: CancellationToken) {
    // the first poll returns at once: the connection shows up without
    // waiting out a long poll
    let mut wait = 0;
    // one stream per poller; dropping the poller (its members changed) closes it
    let mut carrier = stream::Carrier::new();
    // hub threads (Mail hub 2.7.0; `net/threads.rs`): what this poller asks its hub, and whether the hub said it
    // has more thread news to give at once
    let mut asker = threads::Asker::default();
    let mut more = false;
    // when this hub last refused the poll's feed news (HTTP 422)
    let mut feeds_refused: Option<std::time::Instant> = None;
    // members without a session with this hub yet, and since when (`payload::live::ready`)
    let mut unready: std::collections::HashMap<i64, std::time::Instant> = std::collections::HashMap::new();
    let mut left_out = false;
    while !stop.is_cancelled() {
        if std::mem::take(&mut left_out) {
            wait = 0;
            tokio::select! {
                _ = tokio::time::sleep(Duration::from_secs(1)) => {}
                _ = stop.cancelled() => break,
            }
        }
        let parts = engine.net.parts.load_full();
        let members: Vec<(Part, String)> = parts
            .iter()
            .filter_map(|p| p.hubs.iter().find(|(id, a)| a == &addr && p.registered.contains(id)).map(|(id, _)| (p.clone(), id.clone())))
            .collect();
        if members.is_empty() || backed_off(&engine, &addr) || engine.net.tokens.is_held(&addr) {
            unready.clear();
            tokio::select! {
                _ = tokio::time::sleep(Duration::from_secs(1)) => {}
                _ = stop.cancelled() => break,
            }
            continue;
        }
        // One binding per member for both cancellation news and copies, captured before selecting cursors or
        // dispatching either transport.
        let all = members.len();
        let (members, sessions): (Vec<_>, Vec<_>) = payload::live::ready(&engine, members, &addr, &mut unready).await.into_iter().unzip();
        left_out = members.len() < all;
        if members.is_empty() {
            continue;
        }
        if left_out {
            // the others go on, and it is looked at again soon
            wait = 0;
        }
        let auth = members.iter().map(|(p, _)| p.auth()).collect::<Vec<_>>().join(" ");
        let member_ids: Vec<_> = members.iter().map(|(p,_)|p.org_id).collect();
        // A hub that lists `threads` is asked for thread news with each poll, and then names each message's
        // thread. A hub that does not sees today's poll, byte for byte. While the hub's features are not known the
        // poll waits: a thread message polled without asking would arrive as main-conversation mail.
        let (mut ask, sent, quick) = match asker.ask(&engine, &members, &addr).await {
            threads::Ask::Later => {
                tokio::select! {
                    _ = tokio::time::sleep(Duration::from_secs(1)) => {}
                    _ = stop.cancelled() => break,
                }
                continue;
            }
            threads::Ask::Plain => (None, Vec::new(), false),
            threads::Ask::Threads { body, sent, quick } => (Some(body), sent, quick),
        };
        if payload::live::back(&engine, &members, &sessions, &unready) {
            left_out = true;
            continue;
        }
        let sent_reactions = reactions::attach_poll(&engine, &members, &addr, &mut ask, &sent, asker.refused()).await;
        let epochs: Vec<_> = sessions.iter().map(|s| s.as_ref().map(|s| s.epoch)).collect();
        let sent_cancels = cancels::attach_poll(&engine, &members, &addr, &mut ask, &sent, asker.refused(), &epochs).await;
        payload::live::attach_poll(&members, &sessions, &mut ask);
        let sent_routes = payload::routes::attach_poll(&engine, &members, &sessions, &mut ask);
        // hub feeds (Mail hub 2.11.0): feed news for the members holding a subscription there, unless this hub
        // refused it lately
        let sent_feeds = if feeds_refused.is_some_and(|t| t.elapsed() < FEEDS_REFUSED_FOR) {
            Vec::new()
        } else {
            feeds::attach_poll(&engine, &members, &addr, &mut ask).await
        };
        if quick || std::mem::take(&mut more) {
            wait = 0;
        }
        // the hub's stream when it offers one (Mail hub 2.5.0), else the HTTP long poll
        let hub_token = engine.net.tokens.token_for(&engine, &addr);
        // The stream speaks for the members it was opened with, so it waits until all are there.
        let polled = if left_out {
            stream::Polled::Http
        } else {
            tokio::select! {
                p = carrier.poll_with_token(&addr, &auth, hub_token.as_deref(), wait, ask.as_ref()) => p,
                _ = stop.cancelled() => break,
            }
        };
        if carrier.take_dropped() {
            // this answer was asked for on the old connection: what it says of who is there is not taken
            for (p, hid) in &members {
                payload::routes::lost(&engine, p.org_id, hid);
            }
        }
        let (code, data) = match polled {
            stream::Polled::Answer(code, data) => (code, Some(data)),
            stream::Polled::Http => {
                let mut post = HTTP
                    .post(format!("{addr}/api/poll?wait={wait}&client_kinds=1"))
                    .timeout(Duration::from_secs(POLL_WAIT_S + 15))
                    .header("X-Org-Auth", auth);
                if let Some(body) = &ask {
                    post = post.json(body);
                }
                let req = request(&engine, &member_ids, post);
                let res = tokio::select! {
                    r = req => r,
                    _ = stop.cancelled() => break,
                };
                let r = match res {
                    Ok(r) => r,
                    Err(e) => {
                        failed(&engine, &addr);
                        for (p, hid) in &members {
                            set_status(&engine, p.org_id, hid, false, Some(request_error(&e)));
                        }
                        continue;
                    }
                };
                let code = r.status().as_u16();
                let body = if matches!(code, 200 | 403 | 429 | 503) {
                    r.bytes().await.ok().and_then(|raw| payload::decode(&raw).ok())
                } else {
                    None
                };
                (code, body)
            }
        };
        // a hub refuses a poll that asks about an address it does not know (HTTP 422): the connection is fine; that
        // member is found and the others are asked for (`threads::Asker`)
        if code == 422 && !sent.is_empty() {
            asker.refused_poll(&sent);
            continue;
        }
        // a 422 for a poll that asked only for feed news: the hub refused the feeds map; mail goes on without it
        if code == 422 && !sent_feeds.is_empty() {
            tracing::warn!(hub = %addr, "feeds: the hub refused the poll's feed news (HTTP 422); polling without it for a while");
            feeds_refused = Some(std::time::Instant::now());
            continue;
        }
        if code != 200 {
            if code == 403 {
                if let Some((tcode, detail)) = data.as_ref().and_then(|b| tokens::parse_hub_token_error(403, b)) {
                    record_token_hold(&engine, &addr, &tcode, &detail).await;
                    continue;
                }
            }
            failed(&engine, &addr);
            for (p, hid) in &members {
                set_status(&engine, p.org_id, hid, false, Some(format!("HTTP {code}")));
                if code == 401 {
                    // the hub does not know us (a pruned roster, a rebuilt
                    // hub): register again; the same secret keeps the address
                    let _ = set_registered(&engine, p.org_id, hid, None).await;
                }
            }
            kick(&engine);
            continue;
        }
        clear_token_hold(&engine, &addr);
        succeeded(&engine, &addr);
        wait = POLL_WAIT_S;
        let Some(data) = data else { continue };
        if let Some((off, true)) = record_clock_offset(&engine, &addr, data["now"].as_i64(), chrono::Utc::now().timestamp_millis()) {
            if let Ok(c) = engine.db.get().await {
                for (p, hid) in &members {
                    let _ = persist_clock_offset(&**c, p.org_id, hid, off).await;
                }
            }
        }
        if set_roster(&engine, &addr, data["name"].as_str(), data["version"].as_str(), data["roster"].as_array().cloned().unwrap_or_default()) {
            wait = 0;
        }
        // whom each member blocks and who blocks it (Mail hub 2.6.0)
        blocks::heard(&engine, &addr, &members, &data).await;
        // who is in lockdown, as each member sees it there (Mail hub 2.6.0)
        lockdown::heard(&engine, &addr, &members, &data).await;
        // a member the hub no longer lists was forgotten (an operator's
        // remove-address, a rebuilt hub): it registers again, as a 401 makes
        // a poll of its own do (a poll shared by several members answers 401
        // only when the hub knows none of them)
        let mut forgotten = Vec::new();
        if let Some(roster) = data["roster"].as_array().filter(|r| !r.is_empty()) {
            for (p, hid) in &members {
                if !roster.iter().any(|x| x["slug"].as_str() == Some(p.net_slug.as_str())) {
                    forgotten.push(p.org_id);
                    let _ = set_registered(&engine, p.org_id, hid, None).await;
                }
            }
        }
        if !forgotten.is_empty() {
            kick(&engine);
        }
        for (p, hid) in &members {
            if !forgotten.contains(&p.org_id) {
                set_status(&engine, p.org_id, hid, true, None);
            }
        }
        // thread news and the other side's statuses, before the answer's mail: a message then finds its thread and
        // the thread's links as the hub has them now
        let mut whole: Vec<i64> = Vec::new();
        // a plain poll answered by a hub that HAS threads (its features could not be read, its answer says its
        // version): the answer does not say which mail lies in a thread, so none of its mail is taken or
        // acknowledged; the next poll asks for thread news and the hub gives the mail again, labelled
        let unlabelled = sent.is_empty() && asker.plain_answer(data["version"].as_str());
        if !sent.is_empty() {
            asker.answered(&sent);
            (more, whole) = threads::heard(&engine, &members, &data, &sent).await;
        }
        if !sent_feeds.is_empty() && feeds::heard(&engine, &data, &sent_feeds).await {
            more = true;
        }
        if unlabelled {
            wait = 0;
        }
        // who can be reached on this hub, for choosing hubs when sending
        more |= payload::routes::heard(&engine, &data, &sent_routes);
        if let Err(e) = payload::routes::save(&engine, &members, &sessions).await {
            tracing::warn!(hub = %addr, error = %format!("{e:#}"), "who has a device on this hub could not be stored; the next answer tries again");
        }
        // something of this answer stays at the hub, which gives it again with the next one
        let mut untaken = false;
        // inbound: deliver first, then acknowledge custody
        for ((p, hid), session) in members.iter().zip(&sessions) {
            let mine: Vec<&Value> =
                data["messages"].as_array().map(|ms| ms.iter().filter(|m| m["to"].as_str() == Some(p.net_slug.as_str())).collect()).unwrap_or_default();
            if mine.is_empty() || unlabelled {
                continue;
            }
            let cancelled_here: HashSet<&str> = data["cancels"][&p.net_slug]["ids"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect();
            let mut ack = Vec::new();
            let ambiguous = payload::ambiguous(&mine);
            untaken |= !ambiguous.is_empty();
            let mut routed = Vec::new();
            for m in mine {
                if m["id"].as_str().is_some_and(|id| cancelled_here.contains(id) || ambiguous.contains(id)) {
                    continue;
                }
                // Thread mail is taken only on proof that this organization's catalog is whole for this answer
                // (`threads::heard`). Otherwise the message is neither stored nor acknowledged, so the hub gives
                // it again with the next answer, after the news (review 2026-12-04, OT-6; second batch, finding
                // 4). Mail of the main conversation is not held up by it. A hub without threads labels nothing.
                if m["thread"].is_string() && !whole.contains(&p.org_id) {
                    untaken = true;
                    continue;
                }
                if let Some(scope) = session.as_ref().filter(|s| payload::live::verifiable(s, p, &data, m)) {
                    if members.iter().filter(|(peer, _)| peer.net_slug == p.net_slug).count() != 1 { untaken = true; continue; }
                    let result = tokio::select! {
                        _ = stop.cancelled() => return,
                        result = payload::receive(&engine, p, scope, &data, m) => result,
                    };
                    match result {
                        Ok(Some(id)) => routed.push(id),
                        Ok(None) => untaken = true,
                        Err(_) => {
                            untaken = true;
                            tracing::warn!(org = %p.slug, "copy verification or storage deferred");
                        }
                    }
                    continue;
                }
                match deliver_inbound(&engine, p, hid, &addr, m).await {
                    Ok(Some(id)) => ack.push(id),
                    Ok(None) => untaken = true,
                    Err(e) => {
                        untaken = true;
                        tracing::warn!(org = %p.slug, error = %format!("{e:#}"), "inbound network mail could not be stored");
                    }
                }
            }
            if !stop.is_cancelled() && session.as_ref().is_some_and(|s| s.current(&engine, p)) {
                ack.extend(routed);
            }
            if !ack.is_empty() {
                let cancel_aware = sent_cancels.iter().any(|c| c.org_id == p.org_id);
                let ack_post = HTTP
                    .post(format!("{addr}/api/ack"))
                    .timeout(Duration::from_secs(10))
                    .header("X-Org-Auth", p.auth());
                let ack_post = if cancel_aware {
                    ack_post.json(&json!({ "ids": ack, "cancel_send": true }))
                } else {
                    ack_post.json(&json!({ "ids": ack }))
                };
                untaken |= !request(&engine, &[p.org_id], ack_post).await.is_ok_and(|r| r.status().is_success());
            }
        }
        // receipts belong to whichever member sent the message
        if let Some(recs) = data["receipts"].as_array().filter(|r| !r.is_empty()) {
            let ids: Vec<i64> = members.iter().map(|(p, _)| p.org_id).collect();
            if let Err(e) = apply_receipts(&engine, &ids, recs).await {
                tracing::warn!(error = %format!("{e:#}"), "hub receipts could not be applied");
            }
        }
        // reactions (Mail hub 2.9.0) apply AFTER inbound messages so any newly delivered message exists in ot.org_inbox first
        if !sent_reactions.is_empty() && !unlabelled {
            more |= reactions::heard(&engine, &members, &data, &sent_reactions).await;
        }
        // cancels (Mail hub 2.9.0) remove unread local copies & staged downloads for messages unsent before agent read
        if !sent_cancels.is_empty() && !unlabelled {
            let (next, held) = cancels::heard(&engine, &members, &data, &sent_cancels).await;
            more |= next;
            untaken |= held;
        }
        // news still to come may be what it waits for: then the next poll goes at once
        if untaken && !more && wait > 0 {
            tokio::select! {
                _ = tokio::time::sleep(untaken_pause()) => {}
                _ = stop.cancelled() => break,
            }
        }
    }
}

/// Store one inbound message (once) and wake the org's outside-mail holders.
/// Returns the id to acknowledge.
#[logged]
async fn deliver_inbound(engine: &Arc<Engine>, p: &Part, hub_id: &str, addr: &str, m: &Value) -> Result<Option<String>> {
    crate::domain::orginbox::require_enabled(engine, p.org_id).await?;
    let Some(mid) = m["id"].as_str().filter(|s| !s.is_empty()) else { return Ok(None) };
    let seen = {
        let client = engine.db.get().await?;
        client
            .query_opt("SELECT 1 WHERE EXISTS (SELECT 1 FROM ot.org_inbox WHERE org_id = $1 AND dir = 'in' AND net_id = $2)
                             OR EXISTS (SELECT 1 FROM ot.net_received WHERE org_id=$1 AND net_id=$2)
                             OR EXISTS (SELECT 1 FROM ot.net_unsent WHERE org_id=$1 AND net_id=$2 AND recipient=$3)", &[&p.org_id, &mid, &receiver::owner(p)])
            .await?
            .is_some()
    };
    if seen {
        // under the ID of somebody else's verified message: that its hub can take back says nothing about that one
        engine.db.get().await?.execute(
            "INSERT INTO ot.net_receive_conflicts(org_id,net_id,hub) SELECT org_id,net_id,$3 FROM ot.net_received
              WHERE org_id=$1 AND net_id=$2 AND sender IS DISTINCT FROM $4 ON CONFLICT DO NOTHING",
            &[&p.org_id, &mid, &hub_id, &m["from"].as_str()],
        ).await?;
        return Ok(Some(mid.to_string()));
    }
    // lockdown (review B2): before staging, downloads, phone setup or any wake
    let from = m["from"].as_str().unwrap_or("unknown");
    match lockdown::admit(&**engine.db.get().await?, p.org_id, hub_id, from).await? {
        lockdown::Admission::Deliver => {}
        // custody is acknowledged: the hub holds nothing more for it
        lockdown::Admission::Drop => return Ok(Some(mid.to_string())),
        lockdown::Admission::SetAside => {
            crate::domain::orginbox::set_aside_inbound(engine, p.org_id, hub_id, m).await?;
            return Ok(Some(mid.to_string()));
        }
    }
    let earlier = engine.db.get().await?.query_opt("SELECT 1 FROM ot.net_incoming WHERE org_id=$1 AND hub=$2 AND envelope->>'from'=$3 AND state<>'complete' LIMIT 1", &[&p.org_id,&hub_id,&m["from"].as_str().unwrap_or("unknown")]).await?.is_some();
    if earlier || m["body_bytes"].is_number() || m["attachments"].as_array().is_some_and(|a| !a.is_empty()) {
        incoming::stage(engine, p, hub_id, addr, m).await?;
        // Persisted custody is acknowledged; inbox and agent delivery wait for files.
        return Ok(Some(mid.to_string()));
    }
    publish_inbound(engine, p, hub_id, addr, m, m["body"].as_str().unwrap_or("").to_owned(), vec![], None, false).await?;
    Ok(Some(mid.to_string()))
}

#[allow(clippy::too_many_arguments)]
#[logged]
async fn publish_inbound(engine: &Arc<Engine>, p: &Part, hub_id: &str, addr: &str, m: &Value, mut body: String, attachments: Vec<Value>, incoming_id: Option<&str>, verified: bool) -> Result<()> {
    crate::domain::orginbox::require_enabled(engine, p.org_id).await?;
    let mid = m["id"].as_str().unwrap_or("");
    let from = m["from"].as_str().unwrap_or("unknown");
    // lockdown, again for staged mail: the policy may have changed meanwhile (review B2)
    match lockdown::admit(&**engine.db.get().await?, p.org_id, hub_id, from).await? {
        lockdown::Admission::Deliver => {}
        lockdown::Admission::Drop => return Ok(()),
        lockdown::Admission::SetAside => {
            crate::domain::orginbox::set_aside_maybe_staged(engine, p.org_id, hub_id, m, incoming_id).await?;
            return Ok(());
        }
    }
    // a forward's mark is the sender's claim (domain/forward.rs `inbound`): read against the body as it was sent,
    // before anything is put in front of it. The original author is named only when this org's address book holds it.
    let known: Vec<String> = {
        let rosters = engine.net.rosters.pin();
        p.hubs.iter().filter_map(|(_, a)| rosters.get(a)).flat_map(|r| r.iter().filter_map(|x| x["slug"].as_str().map(str::to_string)).collect::<Vec<_>>()).collect()
    };
    if let Some(marked) = crate::domain::forward::inbound(m.get("meta"), &body, from, &known) { body = marked; }
    if let Some(sent) = m["sent_at"].as_str().and_then(crate::util::parse_ts) {
        let age = (chrono::Utc::now() - sent).num_seconds();
        if age > STALE_AFTER_S {
            let unit = if age >= 86400 { format!("{:.1} days", age as f64 / 86400.0) } else { format!("{:.1} hours", age as f64 / 3600.0) };
            body = format!("[arrived via the mail hub — sent {}, {unit} ago; the sender may have moved on]\n\n{body}", m["sent_at"].as_str().unwrap_or(""));
        }
    }
    let reply_to = m["reply_to"].as_str().filter(|r| !r.is_empty());
    let references = crate::domain::replies::incoming(reply_to,m.get("meta"));
    // the hub thread the message is in (a poll that asked names it; `net/threads.rs`): a name the engine would
    // not take is no thread, and the message is the main conversation's
    let thread = m["thread"].as_str().filter(|t| crate::domain::hub_threads::valid_name(t));
    let kind = m["kind"].as_str();
    let hub_question = cards::inbound_question_meta(kind, m.get("meta"));
    let fresh = crate::domain::orginbox::deliver_inbound_maybe_staged(engine, p.org_id, &format!("@net:{from}"), &body, kind, hub_question.as_ref(), attachments, mid, hub_id, &references, thread, incoming_id, Some(from)).await?;
    // An inline legacy copy can lose admission after its optimistic seen
    // check. Acknowledge the poll, but only the winner owes delivery.
    if !fresh {
        return Ok(());
    }
    if verified {
        kick(engine);
        return Ok(());
    }
    engine.net.owed.pin().insert((p.org_id, mid.to_string(), "delivered"), addr.to_string());
    kick(engine);
    Ok(())
}

/// Where a v1 route's long-body preview ends: the hub's own line saying how
/// long the whole message is.
const CONTINUES: &str = "\n\n[message continues: ";
/// The whole of a long body arrives in the message up to this size, and as
/// a file beside it above (an agent reads it from there).
const WHOLE_BODY_INLINE: u64 = 64 * 1024;

/// The hub's receipts advance our outgoing rows (never backwards).
#[logged]
async fn apply_receipts(engine: &Engine, org_ids: &[i64], recs: &[Value]) -> Result<()> {
    let client = engine.db.get().await?;
    let mut touched: HashSet<i64> = HashSet::new();
    for r in recs {
        let Some(id) = r["id"].as_str() else { continue };
        let state = match r["state"].as_str().unwrap_or("") {
            "fetched" | "received" | "sent" => "sent",
            "delivered" => "delivered",
            "read" => "read",
            _ => continue,
        };
        let rows = client
            .query(
                "UPDATE ot.org_inbox SET state = $3, state_at = now(), last_err = NULL, tries = 0
                  WHERE org_id = ANY($1) AND dir = 'out' AND net_id = $2
                    AND array_position($4::text[], coalesce(state, 'queued')) < array_position($4::text[], $3)
                 RETURNING org_id",
                &[&org_ids, &id, &state, &&STATES[..]],
            )
            .await?;
        touched.extend(rows.iter().map(|r| r.get::<_, i64>(0)));
    }
    drop(client);
    for id in touched {
        if let Some(o) = engine.orgs.by_id(id) {
            changes::notify(engine, &o, vec![Change::OrgInbox]);
        }
    }
    Ok(())
}

/// Which hub carries a plain message (and its typing signal): a connected hub whose roster holds the peer,
/// else any hub whose roster holds it, else a connected one, else the first. A hub listed first that is
/// down no longer holds mail back while another connected hub also reaches the peer (2026-12-08:
/// primordial-hub's laptop restarted for an update and the org's mail waited on it).
#[logged]
fn pick_hub(engine: &Engine, p: &Part, peer: &str) -> Option<(String, String)> {
    // as its list says, or as stored before a restart while it has said nothing
    let holds = |addr: &str| p.hubs.iter().any(|(id, a)| a == addr && payload::routes::reaches(engine, p, id, a, peer));
    let status = engine.net.status.pin();
    let connected = |hid: &str| status.get(&(p.org_id, hid.to_string())).map(|s| s.connected).unwrap_or(false);
    choose_hub(&p.hubs, holds, connected)
}

/// `pick_hub`'s order over an org's hubs (`(id, address)`, in the org's order), given whether a hub's cached
/// roster holds the peer (`holds`, by address) and whether the org's link to it is connected (`connected`, by id).
#[nolog]
fn choose_hub(hubs: &[(String, String)], holds: impl Fn(&str) -> bool, connected: impl Fn(&str) -> bool) -> Option<(String, String)> {
    hubs.iter()
        .find(|(id, a)| holds(a) && connected(id))
        .or_else(|| hubs.iter().find(|(_, a)| holds(a)))
        .or_else(|| hubs.iter().find(|(id, _)| connected(id)))
        .or_else(|| hubs.first())
        .cloned()
}

/// How every hub since 2.5 begins its answer (HTTP 422) to a message for an address it doesn't know. It has no code.
const NOT_THERE: &str = "no org registered as";

/// Ship the queued outgoing rows.
#[logged]
async fn drain(engine: &Arc<Engine>, parts: &[Part]) -> Result<()> {
    if parts.is_empty() {
        return Ok(());
    }
    let ids: Vec<i64> = parts.iter().map(|p| p.org_id).collect();
    let cursor = engine.net.drain_cursor.load(std::sync::atomic::Ordering::Relaxed);
    let rows = {
        let client = engine.db.get().await?;
        client
            .query(
                // one queue per conversation: the main one with a contact, and each hub thread with it (a thread
                // message never waits behind main-conversation mail, nor the other way round)
                "SELECT id, org_id, peer, body, at, attachments, net_id, last_err, kind, reply_to, hub, replies, hub_thread, thread_refs,
                        (SELECT prev.hub FROM ot.org_inbox prev
                          WHERE prev.org_id = i.org_id AND prev.peer = i.peer
                            AND prev.hub_thread = i.hub_thread AND prev.dir = 'in' AND prev.hub IS NOT NULL
                          ORDER BY prev.id DESC LIMIT 1) AS last_in_hub,
                        answers,
                        CASE WHEN i.hub IS NULL AND i.hub_thread IS NULL THEN
                          (SELECT src.hub FROM ot.org_inbox src
                            WHERE src.org_id=i.org_id AND src.dir='in' AND src.peer=i.peer
                              AND src.net_id=(i.reply_to->>'net_id') AND src.hub_thread IS NULL
                              AND src.set_aside_at IS NULL AND src.hub IS NOT NULL
                            ORDER BY src.id DESC LIMIT 1)
                        END AS reply_hub,
                        CASE WHEN i.hub IS NULL AND i.hub_thread IS NOT NULL THEN
                          (SELECT main.hub FROM ot.org_inbox main
                            WHERE main.org_id=i.org_id AND main.peer=i.peer AND main.dir='in'
                              AND main.hub_thread IS NULL AND main.hub IS NOT NULL AND main.set_aside_at IS NULL
                            ORDER BY main.at DESC, main.id DESC LIMIT 1)
                        END AS main_hub,
                        -- apart, so that a thread is looked up by its own index
                        CASE WHEN i.hub_thread IS NULL THEN
                          (SELECT last.hub FROM ot.org_inbox last
                            WHERE last.org_id=i.org_id AND last.peer=i.peer AND last.dir='in'
                              AND last.hub_thread IS NULL AND last.set_aside_at IS NULL
                            ORDER BY last.at DESC, last.id DESC LIMIT 1)
                        ELSE
                          (SELECT last.hub FROM ot.org_inbox last
                            WHERE last.org_id=i.org_id AND last.peer=i.peer AND last.dir='in'
                              AND last.hub_thread=i.hub_thread AND last.set_aside_at IS NULL
                            ORDER BY last.at DESC, last.id DESC LIMIT 1)
                        END AS wrote_hub,
                        EXISTS (SELECT 1 FROM ot.net_sent_legs l WHERE l.inbox_id=i.id) AS tried_copies
                   FROM ot.org_inbox i
                  WHERE dir = 'out' AND state = 'queued' AND org_id = ANY($1)
                    -- a message with copies under way is theirs (`legs::drain`)
                    AND NOT EXISTS (SELECT 1 FROM ot.net_sent_legs l WHERE l.inbox_id=i.id AND l.state<>'refused')
                    AND NOT EXISTS (SELECT 1 FROM ot.org_inbox earlier WHERE earlier.org_id=i.org_id AND earlier.peer=i.peer
                        AND earlier.hub_thread IS NOT DISTINCT FROM i.hub_thread
                        AND earlier.dir='out' AND earlier.state='queued' AND earlier.id<i.id) ORDER BY (id<=$2),id LIMIT 100",
                &[&ids,&cursor],
            )
            .await?
    };
    for r in rows {
        let row_id: i64 = r.get(0);
        engine.net.drain_cursor.store(row_id,std::sync::atomic::Ordering::Relaxed);
        let org_id: i64 = r.get(1);
        let Some(p) = parts.iter().find(|p| p.org_id == org_id) else { continue };
        let peer = r.get::<_, String>(2).trim_start_matches("@net:").to_string();
        let last_err: Option<String> = r.get(7);
        let net_id: String = r.get::<_, Option<String>>(6).unwrap_or_else(|| uuid::Uuid::new_v4().simple().to_string());
        let pinned: Option<String> = r.get(10);
        // the hub thread the message is in (USER 2026-12-03 m3bdf028e3871): it goes through a hub that holds the
        // thread (`threads::hub_for`), to the thread route
        let thread: Option<String> = r.get(12);
        // A thread message is for the thread it was written for: the hubs that held it when the row was queued,
        // each with its id of the thread (`thread_refs`, kept current by `hub_threads::hear_news`). It goes only
        // to one of those, as that thread; a hub that has since removed it is no longer among them, and a row
        // with none left ends here, before anything is sent. A row with no destination at all (none is queued
        // so any more) ends too: it never takes a thread by its name (review 2026-12-04, second batch, finding 2;
        // OT-18; OT-20).
        let mut refs: serde_json::Map<String, Value> = serde_json::Map::new();
        if let Some(name) = &thread {
            let kept: Option<Value> = r.get(13);
            match kept.as_ref().and_then(|v| v.as_object()) {
                None => {
                    threads::refused(engine, org_id, row_id, &peer, name, "it was queued for a thread no mail hub had named; it was not sent anywhere").await?;
                    continue;
                }
                Some(m) if m.is_empty() => {
                    threads::refused(engine, org_id, row_id, &peer, name, threads::GONE_BEFORE_SENT).await?;
                    continue;
                }
                Some(m) => refs = m.clone(),
            }
        }
        let last_in_hub: Option<String> = r.get(14);
        // A reply names its source by the same net_id we send on the wire.
        // Only the retained inbound envelope supplies a route. The sender
        // (including a temporary holder) and quote text cannot specify one.
        let reply_hub: Option<String> = r.get("reply_hub");
        // A thread with no inbound history or bound transfer may prefer
        // the contact's main route, still strictly within its own refs.
        let main_hub: Option<String> = r.get("main_hub");
        // where the contact last wrote to us in this conversation
        let wrote_hub: Option<String> = r.get("wrote_hub");
        // the hubs that reach everyone this contact can be reached on now, when they say so
        // (docs/agents/mail-and-hub.md, "Sending through several hubs"); otherwise it goes as it always did
        let mut only: Option<String> = None;
        let atts = r.get::<_, Value>(5).as_array().cloned().unwrap_or_default();
        // a file that is only on a hub stays with that hub
        let here = atts.iter().all(|a| a["hub_id"].is_null());
        let plan = pinned.is_none() && !r.get::<_, bool>("tried_copies") && here;
        // a hub refused it because it doesn't know the contact (below)
        let refused = pinned.is_none() && last_err.as_deref().is_some_and(|e| e.starts_with(NOT_THERE));
        let mut ways = Vec::new();
        if plan || refused {
            let coming = match &thread {
                Some(name) => thread_owed::coming(engine, org_id, &format!("@net:{peer}"), name).await?,
                None => Vec::new(),
            };
            ways = self::ways(engine, p, &peer, thread.is_some().then_some(&refs), &coming, reply_hub.as_deref(), last_in_hub.as_deref().or(main_hub.as_deref()), wrote_hub.as_deref());
            // It is not asked again and again: the message waits for a connected hub that lists the contact.
            if refused && !ways.iter().any(|w| w.up) {
                // a thread message goes only where its thread is, so the contact's hub gets the thread first
                let lacks = |(id, addr): &(String, String)| !refs.contains_key(id) && !coming.contains(id) && connected(engine, org_id, id) && threads::lists(engine, addr, &peer);
                if let Some(name) = thread.as_ref().filter(|_| p.hubs.iter().any(lacks)) {
                    let mut c = engine.db.get().await?;
                    let tx = c.transaction().await?;
                    thread_owed::written(&tx, engine, org_id, &format!("@net:{peer}"), name).await?;
                    tx.commit().await?;
                }
                continue;
            }
        }
        if plan {
            // No connected hub can reach a contact who is known to have a device somewhere: right after a start, or
            // when another hub answers first. Sent now it would go to a hub picked blindly, and nothing would be owed
            // to the others (@coordinator-opus 2026-12-23 me82868166b36). No limit: nobody could take it anyway.
            if !ways.iter().any(|w| w.up) && payload::routes::known(engine, p, &peer) {
                let held = p.hubs.iter().find_map(|(_, a)| engine.net.tokens.hold_for(a)).map(|(_, detail)| detail);
                stamp(engine, org_id, row_id, last_err.as_deref(), held.as_deref().unwrap_or("no mail hub can be reached now; retrying"), false).await?;
                continue;
            }
            let base = outgoing_payload(&r, &net_id, &p.net_slug, Vec::new(), None)?;
            let size = base["body"].as_str().map_or(0, |b| b.len() as u64) + atts.iter().filter(|a| a["transfer_removed"] != true).filter_map(|a| a["bytes"].as_u64()).sum::<u64>();
            match payload::routes::choose(engine, p, &peer, &ways, size) {
                payload::routes::Choice::AsBefore => {}
                payload::routes::Choice::Wait => {
                    if !ways.iter().any(|w| w.up) {
                        stamp(engine, org_id, row_id, last_err.as_deref(), "no mail hub can be reached now; retrying", false).await?;
                    }
                    continue;
                }
                // another hub could take over if this one goes silent. A message with files waits for its hub
                payload::routes::Choice::One(_, Some(leg)) if atts.is_empty() => {
                    if legs::queue(engine, org_id, row_id, &base, &[leg], thread.as_deref(), &refs, &[]).await? {
                        continue;
                    }
                }
                payload::routes::Choice::One(hub, _) => only = Some(hub),
                payload::routes::Choice::Several(chosen) => {
                    if !atts.is_empty() {
                        transfers::unbind(engine, row_id).await?;
                    }
                    match legs::files(engine, row_id, atts.len()).await? {
                        legs::Files::Wait => continue,
                        legs::Files::Held(why) => {
                            stamp(engine, org_id, row_id, last_err.as_deref(), &why, false).await?;
                            continue;
                        }
                        legs::Files::Ready(files) => {
                            if legs::queue(engine, org_id, row_id, &base, &chosen, thread.as_deref(), &refs, &files).await? {
                                // the transfer worker has the uploads now; without files the legs go with this pass
                                continue;
                            }
                        }
                        legs::Files::No => {}
                    }
                }
            }
        }
        let only = only.and_then(|id| p.hubs.iter().find(|(h, _)| *h == id).cloned());
        let selected = match (&pinned, &thread) {
            _ if only.is_some() => only,
            (Some(id), None) => p.hubs.iter().find(|(h,_)| h==id).cloned(),
            (_, Some(name)) => match threads::hub_for(engine, p, &peer, name, &refs, last_in_hub.as_deref().or(pinned.as_deref()).or(main_hub.as_deref())) {
                Ok(hub) => Some(hub),
                Err(why) => {
                    stamp(engine, org_id, row_id, last_err.as_deref(), &why, false).await?;
                    continue;
                }
            },
            (None, None) => p.hubs.iter().find(|(id, addr)| {
                reply_hub.as_ref() == Some(id) && p.registered.contains(id)
                    && connected(engine, org_id, id) && !backed_off(engine, addr)
                    && engine.net.tokens.hold_for(addr).is_none()
                    && threads::lists(engine, addr, &peer)
            }).cloned().or_else(|| pick_hub(engine, p, &peer)),
        };
        let Some((hid, addr)) = selected else {
            stamp(engine, org_id, row_id, last_err.as_deref(), "no mail hub is enabled for this organization", false).await?;
            continue;
        };
        if let Some((_, detail)) = engine.net.tokens.hold_for(&addr) {
            stamp(engine, org_id, row_id, last_err.as_deref(), &detail, false).await?;
            continue;
        }
        if !p.registered.contains(&hid) || backed_off(engine, &addr) {
            let why = engine
                .net
                .status
                .pin()
                .get(&(org_id, hid.clone()))
                .and_then(|s| s.error.clone())
                .unwrap_or_else(|| "connecting".into());
            stamp(engine, org_id, row_id, last_err.as_deref(), &format!("hub not reachable yet — {why}; retrying"), false).await?;
            continue;
        }
        // Durable workers own the file I/O. Control mail and receipts never
        // await a large upload, and a missing file holds the whole message.
        let att_ids = match transfers::ready_for(engine,org_id,row_id,&hid,&addr,&atts,thread.is_some() || pinned.is_none()).await {
            Ok(Some(ids)) => ids,
            Ok(None) => continue,
            Err(err) => {
                stamp(engine,org_id,row_id,last_err.as_deref(),&err.to_string(),false).await?;
                continue;
            }
        };
        engine.db.get().await?.execute("UPDATE ot.org_inbox SET net_id=$2 WHERE id=$1 AND net_id IS NULL", &[&row_id,&net_id]).await?;
        // a thread message never takes the plain send: a hub without threads must refuse it, not deliver it into the
        // main conversation
        let url = match &thread { Some(_) => format!("{addr}/api/threads/send"), None => format!("{addr}/api/send") };
        // that hub's id of the thread the row was queued for goes with the message (`thread_ref`): a hub that
        // has removed it and made another under the name refuses the message as for an unknown thread, and the
        // row ends there (below). Never sent by its name alone.
        let thread_ref = match &thread {
            None => None,
            Some(name) => match refs.get(&hid).and_then(|v| v.as_str()).filter(|i| !i.is_empty()) {
                Some(id) => Some(id.to_string()),
                None => {
                    stamp(engine, org_id, row_id, last_err.as_deref(), &format!("the mail hub chosen for thread {name} does not hold the thread this was written for"), false).await?;
                    continue;
                }
            },
        };
        let res = request(engine, &[org_id], HTTP
            .post(url)
            .timeout(Duration::from_secs(30))
            .header("X-Org-Auth", p.auth())
            .json(&outgoing_payload(&r, &net_id, &p.net_slug, att_ids, thread_ref.as_deref())?)).await;
        match res {
            Ok(resp) if resp.status().is_success() => {
                let answer = resp.json::<Value>().await.unwrap_or(Value::Null);
                accepted(engine, org_id, row_id, &hid, &addr, &peer, thread.as_deref(), &answer).await?;
            }
            Ok(resp) if resp.status().as_u16() == 401 => {
                set_registered(engine, org_id, &hid, None).await?;
                stamp(engine, org_id, row_id, last_err.as_deref(), "the hub did not recognize this organization — registering again, will retry", true).await?;
            }
            Ok(resp) if resp.status().as_u16() == 403 => {
                // a block (Mail hub 2.6.0) ends the message; a hub token refusal
                // (Mail hub 2.10.0) holds the row in the queue without failing it;
                // any other 403 is retried as before
                let answer = resp.json::<Value>().await.unwrap_or(Value::Null);
                if answer["blocked_by"].is_string() || answer["blocking"].is_string() || answer["locked"].is_string() {
                    blocks::refused(engine, org_id, row_id, &peer, &answer).await?;
                } else if let Some((tcode, detail)) = tokens::parse_hub_token_error(403, &answer) {
                    record_token_hold(engine, &addr, &tcode, &detail).await;
                    stamp(engine, org_id, row_id, last_err.as_deref(), &detail, false).await?;
                } else {
                    stamp(engine, org_id, row_id, last_err.as_deref(), "HTTP 403", true).await?;
                }
            }
            // A hub that can never take this thread message ends the row (failed, never retried, never sent as a
            // plain message; its sender is told): an older hub has no such route (404), or the hub has no thread
            // of that name with this contact (422 `unknown_thread`).
            Ok(resp) if thread.is_some() && resp.status().as_u16() == 404 => {
                threads::refused(engine, org_id, row_id, &peer, thread.as_deref().unwrap_or(""), "that mail hub has no threads yet (it needs Mail hub 2.7.0 or later)").await?;
            }
            Ok(resp) if resp.status().as_u16() == 422 => {
                let answer = resp.json::<Value>().await.unwrap_or(Value::Null);
                match &thread {
                    Some(name) if answer["unknown_thread"].is_string() => {
                        // THAT hub no longer holds the thread the row was queued for: its id leaves the row, and
                        // the row goes on to another hub that still holds it. Only with none left does it end
                        // (review 2026-12-04, OT-21).
                        if threads::retire_ref(engine, org_id, row_id, &hid).await? {
                            stamp(engine, org_id, row_id, last_err.as_deref(), "that mail hub no longer has the thread; trying another hub that holds it", true).await?;
                        } else {
                            threads::refused(engine, org_id, row_id, &peer, name, "the mail hub has no thread of that name with this contact (it was removed, or never made there)").await?;
                        }
                    }
                    _ => {
                        let detail = answer["detail"].as_str().map(str::to_string).unwrap_or_else(|| "unknown recipient".into());
                        // A hub that doesn't know the contact can't have taken the message, so it is no longer tied
                        // to that hub. Tied for good, it would also hold up everything after it. Files uploaded
                        // there are uploaded again once another hub takes the message.
                        if here && detail.starts_with(NOT_THERE) {
                            engine.db.get().await?.execute("UPDATE ot.org_inbox SET hub=NULL WHERE id=$1 AND state='queued'", &[&row_id]).await?;
                        }
                        stamp(engine, org_id, row_id, last_err.as_deref(), &detail, true).await?;
                    }
                }
            }
            Ok(resp) => {
                stamp(engine, org_id, row_id, last_err.as_deref(), &format!("HTTP {}", resp.status().as_u16()), true).await?;
            }
            Err(e) => {
                failed(engine, &addr);
                set_status(engine, org_id, &hid, false, Some(request_error(&e)));
                stamp(engine, org_id, row_id, last_err.as_deref(), &request_error(&e), true).await?;
            }
        }
    }
    Ok(())
}

/// The hubs a message to `peer` could take now, or could be owed to. `refs`: only those that hold its thread,
/// and as if they were down those that are still to get it (`coming`). A hub that has said nothing since a
/// restart counts when the contact had a device there before. `wrote`: the contact's latest message in this
/// conversation came through that hub (never one of ours).
#[nolog]
#[allow(clippy::too_many_arguments)]
fn ways(engine: &Engine, p: &Part, peer: &str, refs: Option<&serde_json::Map<String, Value>>, coming: &[String], quoted: Option<&str>, recent: Option<&str>, wrote: Option<&str>) -> Vec<payload::routes::Way> {
    let holds = |id: &str| refs.is_none_or(|r| r.contains_key(id));
    p.hubs
        .iter()
        // a hub that is down is owed a copy when only it reached one of the contact's devices
        .filter(|(id, addr)| (holds(id) || coming.contains(id)) && payload::routes::reaches(engine, p, id, addr, peer))
        .map(|(id, addr)| payload::routes::Way {
            hub: id.clone(),
            address: addr.clone(),
            away: holds(id) && engine.net.status.pin().get(&(p.org_id, id.clone())).is_some_and(|s| !s.connected && s.error.as_deref().is_none_or(|e| !e.starts_with("HTTP"))),
            up: holds(id) && p.registered.contains(id) && connected(engine, p.org_id, id) && !backed_off(engine, addr) && engine.net.tokens.hold_for(addr).is_none(),
            quoted: quoted == Some(id.as_str()),
            recent: recent == Some(id.as_str()),
            wrote_here: wrote == Some(id.as_str()),
        })
        .collect()
}

/// A mail hub took a queued message: the row is sent, and what it moves on screen and at the hubs follows.
#[allow(clippy::too_many_arguments)]
#[logged]
async fn accepted(engine: &Arc<Engine>, org_id: i64, row_id: i64, hid: &str, addr: &str, peer: &str, thread: Option<&str>, answer: &Value) -> Result<()> {
    let client = engine.db.get().await?;
    let mem_offset = engine.net.clock_offsets.pin().get(addr).copied();
    let hub_offset = match mem_offset {
        Some(off) => off,
        None => persisted_clock_offset(&**client, org_id, hid).await.unwrap_or(0),
    };
    let weak: Option<bool> = client
        .query_opt(
            // only the row this pass took, still queued: what ended it meanwhile stands
            "UPDATE ot.org_inbox SET state = 'sent', state_at = now(), hub = $2, last_err = NULL, tries = 0 WHERE id = $1 AND state = 'queued' RETURNING via_weak",
            &[&row_id, &hid],
        )
        .await?
        .map(|r| r.get(0));
    if weak.is_none() {
        tracing::warn!(org_id, row_id, "the mail hub took a message whose row had ended meanwhile; the row keeps how it ended");
    }
    // Derive the local-clock send timestamp from the hub's original `received_at` (adjusted for
    // clock skew and clamped at now), leaving activity marks alone on ambiguous/truncated 2xx
    // receipts or duplicate retries omitting `received_at`.
    let activity_at = crate::domain::hub_threads::send_activity_at(&answer, hub_offset, chrono::Utc::now());
    // the hub took it: a weak link's send moves the org's last seen (USER meb7815aff52d)
    let mut weak_bumped = false;
    if weak == Some(true) {
        if let Some(at) = activity_at {
            weak_bumped = crate::domain::orginbox::weak_sent_at(&**client, org_id, at).await?;
        }
    }
    // a thread send moves that thread's per-thread last seen using the same hub receipt timestamp
    let mut thread_bumped = false;
    if let Some(name) = thread {
        if let Some(at) = activity_at {
            match crate::domain::hub_threads::thread_sent(&**client, org_id, &format!("@net:{peer}"), name, at).await {
                Ok(moved) => thread_bumped = moved,
                Err(e) => tracing::warn!(org_id, error = %format!("{e:#}"), "thread last-seen mark could not be raised"),
            }
        }
    }
    legs::went_ordinary(&**client, row_id).await?;
    // one message of a conversation goes in each pass: the next one follows at once
    let more: bool = client
        .query_one("SELECT EXISTS (SELECT 1 FROM ot.org_inbox WHERE org_id=$1 AND dir='out' AND state='queued' AND peer=$2)", &[&org_id, &format!("@net:{peer}")])
        .await?
        .get(0);
    drop(client);
    if weak_bumped || thread_bumped || more { kick(engine); }
    set_status(engine, org_id, hid, true, None);
    succeeded(engine, addr);
    if let Some(o) = engine.orgs.by_id(org_id) {
        changes::notify(engine, &o, vec![Change::OrgInbox]);
    }
    Ok(())
}

/// The exact hub wire payload, shared with the isolated engine proof.
#[logged]
fn outgoing_payload(row: &tokio_postgres::Row, net_id: &str, from: &str, attachments: Vec<String>, thread_ref: Option<&str>) -> Result<Value> {
    let at: chrono::DateTime<chrono::Utc> = row.get(4);
    let raw_body: String = row.get(3);
    let kind: String = row.get(8);
    let first: Option<Value> = row.get(9);
    let list = row.try_get::<_, Value>("replies").ok();
    let quotes = crate::domain::replies::snapshots(first.as_ref(), list.as_ref());
    let answers: Vec<cards::CardAnswer> = row
        .try_get::<_, Option<Value>>("answers")
        .ok()
        .flatten()
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default();
    let (wire_body, meta) = cards::wire_payload(&kind, &raw_body, &quotes, &answers)?;
    let mut payload = json!({ "id": net_id, "to": row.get::<_, String>(2).trim_start_matches("@net:"),
        "body": wire_body, "kind": kind,
        "sent_at": crate::util::iso(at), "from": from, "attachments": attachments });
    // a reply names the hub id of the message it answers (when that came
    // over a hub); the hub carries it to the recipient
    if let Some(reply_net_id) = first.as_ref().and_then(|q| q["net_id"].as_str()) {
        payload["reply_to"] = json!(reply_net_id);
    }
    if let Some(meta) = meta {
        payload["meta"] = meta;
    }
    // A message in a hub thread names the thread, and `POST /api/threads/send` takes it there (`net/threads.rs`;
    // USER 2026-12-03 m3bdf028e3871). The name is all a hub is told: who handles the thread inside this org never
    // rides the wire.
    if let Ok(Some(thread)) = row.try_get::<_, Option<String>>("hub_thread") {
        payload["thread_id"] = json!(thread);
    }
    // ...and the receiving hub's own id of that thread, so it is never taken by its name alone. Every key of the
    // wire is set in this function: the drain adds none after it.
    if let Some(id) = thread_ref {
        payload["thread_ref"] = json!(id);
    }
    Ok(payload)
}

/// Note why an outgoing row is still queued (a `try` counts an attempt;
/// a skip only says why). Written only when the reason changes or a try ran.
#[logged]
async fn stamp(engine: &Engine, org_id: i64, row_id: i64, prev: Option<&str>, err: &str, tried: bool) -> Result<()> {
    let err = crate::util::gist(err, 200);
    if !tried && prev == Some(err.as_str()) {
        return Ok(());
    }
    let client = engine.db.get().await?;
    client
        .execute(
            "UPDATE ot.org_inbox SET last_err = $2, tries = tries + CASE WHEN $3 THEN 1 ELSE 0 END WHERE id = $1",
            &[&row_id, &err, &tried],
        )
        .await?;
    drop(client);
    if let Some(o) = engine.orgs.by_id(org_id) {
        changes::notify(engine, &o, vec![Change::OrgInbox]);
    }
    Ok(())
}

/// Send the delivered/read receipts we owe (best effort: a failure keeps them).
#[logged]
async fn flush_receipts(engine: &Engine, parts: &[Part]) {
    if let Err(err) = receiver::flush(engine, parts).await {
        tracing::warn!(error=%err, "could not settle holder receipts");
    }
    {
        let pending = engine.net.read_owed.pin();
        let owed = engine.net.owed.pin();
        for ((org, mid), hub) in pending.iter() {
            if let Some(addr) = parts.iter().find(|p| p.org_id == *org)
                .and_then(|p| p.hubs.iter().find(|(id, _)| id == hub).map(|(_, addr)| addr)) {
                owed.insert((*org, mid.clone(), "read"), addr.clone());
                pending.remove(&(*org, mid.clone()));
            }
        }
    }
    let owed: Vec<((i64, String, &'static str), String)> = engine.net.owed.pin().iter().map(|(k, v)| (k.clone(), v.clone())).collect();
    if owed.is_empty() {
        return;
    }
    let mut by_dest: std::collections::HashMap<(i64, String), Vec<(String, &'static str)>> = std::collections::HashMap::new();
    for ((org, mid, state), addr) in owed {
        by_dest.entry((org, addr)).or_default().push((mid, state));
    }
    for ((org, addr), recs) in by_dest {
        let Some(p) = parts.iter().find(|p| p.org_id == org) else {
            // Disabled orgs retain custody receipts; do not publish or discard
            // them while their identity is absent from active participants.
            continue;
        };
        let body: Vec<Value> = recs.iter().map(|(mid, st)| json!({ "id": mid, "state": st, "at": now_iso() })).collect();
        let ok = request(engine, &[org], HTTP
            .post(format!("{addr}/api/receipts"))
            .timeout(Duration::from_secs(10))
            .header("X-Org-Auth", p.auth())
            .json(&json!({ "receipts": body }))).await
            .map(|r| r.status().is_success() || r.status().as_u16() == 401)
            .unwrap_or(false);
        if ok {
            let map = engine.net.owed.pin();
            for (mid, st) in recs {
                map.remove(&(org, mid, st));
            }
        }
    }
}

/// An agent delivery was positively acknowledged: tell the originating hub.
/// Human inbox read state never calls this. Startup repair can queue before
/// the hub participants exist; the sender resolves those hub ids later.
#[logged]
pub fn note_read(engine: &Engine, org_id: i64, read: &[(String, String)]) {
    let owed = engine.net.read_owed.pin();
    for (mid, hub) in read {
        owed.insert((org_id, mid.clone()), hub.clone());
    }
    drop(owed);
    kick(engine);
}

/// Resolve one org's hub credentials & enabled hubs from the lock-free cache,
/// falling back to a fresh `participants` load when the cache has not populated yet.
#[logged]
pub(super) async fn part_for_org(engine: &Engine, org_id: i64) -> Option<Part> {
    if let Some(p) = engine.net.parts.load().iter().find(|p| p.org_id == org_id) {
        return Some(p.clone());
    }
    participants(engine).await.ok()?.into_iter().find(|p| p.org_id == org_id)
}

/// Drop any unsent `"delivered"` or `"read"` receipts for an inbound hub message
/// that was cancelled before an agent consumed it (`domain::orginbox::cancel_inbound`).
#[logged]
pub(crate) fn clear_owed_delivered(engine: &Engine, org_id: i64, net_id: &str) {
    let owed = engine.net.owed.pin();
    owed.remove(&(org_id, net_id.to_string(), "delivered"));
    owed.remove(&(org_id, net_id.to_string(), "read"));
    engine.net.read_owed.pin().remove(&(org_id, net_id.to_string()));
}

/// Drop only an unsent `"delivered"` receipt when a local copy was already
/// consumed (e.g. delivered during a hub outage under the 3 s fallback),
/// preserving any queued `"read"` receipt retry so the hub can record
/// `late_read_at` on recovery.
#[logged]
pub(crate) fn clear_owed_delivered_only(engine: &Engine, org_id: i64, net_id: &str) {
    engine.net.owed.pin().remove(&(org_id, net_id.to_string(), "delivered"));
}

// ------------------------------------------------------------ sending

/// Queue one `@net:` message from the org mailbox (the send itself is the
/// sender's job). Refuses when no hub is enabled or no hub knows the peer.
/// `reply_to` is the quote of the message it answers (its `net_id` rides
/// the payload).
#[allow(clippy::too_many_arguments)]
#[logged]
pub async fn queue(
    engine: &Arc<Engine>,
    org_id: i64,
    peer: &str,
    body: &str,
    by: &str,
    sender: Option<(i64,i32)>,
    kind: &str,
    attachments: &[Value],
    reply_to: Option<&Value>,
    replies: &[Value],
    answers: &[cards::CardAnswer],
    job: Option<&crate::domain::orginbox::JobReply<'_>>,
    via_weak: bool,
    thread: Option<&crate::domain::hub_threads::SendPlan>,
) -> Result<(String, String, Vec<String>)> {
    crate::domain::orginbox::require_enabled(engine, org_id).await?;
    if offline() {
        crate::refuse!(Unprocessable, "network mail (@net:) is paused for this run (the engine started in safe start)");
    }
    let peer = peer.trim().trim_start_matches("@net:").trim();
    if peer.is_empty() {
        crate::refuse!(BadRequest, "@net: needs the recipient's network address (orgtree_list_orgs lists the known ones)");
    }
    let Some(org) = engine.orgs.by_id(org_id) else { crate::refuse!(NotFound, "organization not open") };
    let net = ensure_identity(engine, org_id, &org.slug).await?;
    let enabled = net["hubs"].as_array().map(|hs| hs.iter().any(|h| h["enabled"].as_bool().unwrap_or(true))).unwrap_or(false);
    if !enabled {
        crate::refuse!(
            Unprocessable,
            "no mail hub is enabled for this organization — enable one in its settings (Connections) before writing to @net: addresses"
        );
    }
    if !knows_peer(engine, org_id, peer).await {
        if local_hub_down(engine, org_id, &net["hubs"]) {
            crate::refuse!(
                Unprocessable,
                "this computer's mail hub is not running, so @net:{peer} can't be reached right now and nothing was sent (the Mail hub panel in the desktop app says why); try again once it runs"
            );
        }
        crate::refuse!(
            Unprocessable,
            "no organization @net:{peer} is registered on any hub this organization uses (a new registration appears within a minute; orgtree_list_orgs lists the known ones)"
        );
    }
    let quotes = crate::domain::replies::snapshots(reply_to, Some(&json!(replies)));
    let (wire_body, _) = cards::wire_payload(kind, body, &quotes, answers)?;
    if !attachments.is_empty() || quotes.len() > 1 || !answers.is_empty() {
        let limit = attachment_limit(engine, org_id, peer).await?;
        for a in attachments { limit.check(a["bytes"].as_u64().unwrap_or(0))?; }
        limit.check_message(wire_body.len() as u64, attachments.iter().map(|a| a["bytes"].as_u64().unwrap_or(0)).sum())?;
    }
    queue_row(engine, org_id, peer, body, by, sender, kind, attachments, reply_to, replies, answers, job, via_weak, thread).await
}

/// Persist only; callers perform the transport/audience checks first.
#[allow(clippy::too_many_arguments)]
#[logged]
async fn queue_row(
    engine: &Engine,
    org_id: i64,
    peer: &str,
    body: &str,
    by: &str,
    sender: Option<(i64,i32)>,
    kind: &str,
    attachments: &[Value],
    reply_to: Option<&Value>,
    replies: &[Value],
    answers: &[cards::CardAnswer],
    job: Option<&crate::domain::orginbox::JobReply<'_>>,
    via_weak: bool,
    thread: Option<&crate::domain::hub_threads::SendPlan>,
) -> Result<(String, String, Vec<String>)> {
    let uid = crate::util::uid("x");
    let net_id = uuid::Uuid::new_v4().simple().to_string();
    let to = format!("@net:{peer}");
    let sender_id = sender.map(|s| s.0);
    let sender_generation = sender.map(|s| s.1);
    let reply = reply_to.map(|r| crate::util::pg_json(r).into_owned());
    let mut client = engine.db.get().await?;
    let tx = client.transaction().await?;
    crate::domain::orginbox::admit(&tx, &[org_id]).await?;
    if let Some(j) = job {
        crate::domain::orginbox::recheck_job_reply(&*tx, org_id, j).await?;
    }
    let via_job: Option<&str> = job.map(|j| j.job);
    // A message in a hub thread (USER 2026-12-03 m3bdf028e3871, plan section 4): the sender's right to write there
    // is checked again in this transaction, the row keeps the thread and the weak thread link it went out over (so
    // the reply finds its sender), and an agent binder that is not the sender reads along (one passive copy).
    if let Some(plan) = thread {
        crate::domain::hub_threads::recheck_send(&*tx, org_id, plan, sender_id).await?;
    }
    let hub_thread: Option<&str> = thread.map(|p| p.thread.as_str());
    let thread_weak: Option<i64> = thread.and_then(|p| p.via_weak);
    // THE DESTINATION OF A THREAD MESSAGE is fixed here, under the org row: every hub that holds the thread now,
    // with its id of it. A thread no hub holds takes nothing (it went between the caller's check and this
    // transaction): the row is never queued to wait for a thread of that name (review 2026-12-04, OT-20).
    let (thread_refs, thread_of): (Option<Value>, Option<String>) = match hub_thread {
        None => (None, None),
        Some(name) => {
            let row = tx
                .query_one(
                    "SELECT jsonb_object_agg(t.hub, t.hub_ref),
                            array_agg(DISTINCT t.thread_of) FILTER (WHERE t.thread_of <> '')
                       FROM ot.hub_threads t
                      WHERE t.org_id = $1 AND t.peer = $2 AND t.name = $3 AND t.hub_ref <> ''",
                    &[&org_id, &to, &name],
                )
                .await?;
            let refs: Option<Value> = row.get(0);
            let ofs: Option<Vec<String>> = row.get(1);
            if !refs.as_ref().and_then(|v| v.as_object()).is_some_and(|m| !m.is_empty()) {
                crate::refuse!(NotFound, "thread {name} with {to} is on none of this organization's mail hubs any more; nothing was sent");
            }
            // ...and, for an answer, still the thread the answered mail was in (`SendPlan::origin` / `origin_of`)
            if !thread.is_some_and(|p| crate::domain::hub_threads::still_that_thread_with_of(&p.origin, &p.origin_of, refs.as_ref(), ofs.as_deref().unwrap_or(&[]))) {
                crate::refuse!(NotFound, "thread {name} with {to} is no longer the thread this mail was in; nothing was sent");
            }
            let of = ofs.and_then(|v| v.into_iter().next());
            (refs, of)
        }
    };
    let answers_json = crate::util::pg_json(&serde_json::to_value(answers)?).into_owned();
    let copy_body = if answers.is_empty() {
        body.to_string()
    } else {
        let quotes = crate::domain::replies::snapshots(reply_to, Some(&json!(replies)));
        cards::wire_payload(kind, body, &quotes, answers).map(|(b, _)| b).unwrap_or_else(|_| body.to_string())
    };
    let row = tx
        .query_one(
            // `thread_refs` & `thread_of`: read above; the drain sends the row only as that thread (second batch, finding 2)
            "INSERT INTO ot.org_inbox (uid, org_id, dir, peer, body, by_name, state, state_at, net_id, attachments, kind, reply_to, thread_of, sender_agent_id, sender_generation, replies, via_job, via_weak, hub_thread, via_thread_weak, thread_refs, answers)
             VALUES ($1, $2, 'out', $3, $4, $5, 'queued', now(), $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17, $18, $19) RETURNING id",
            &[&uid, &org_id, &to, &crate::util::pg_text(body).as_ref(), &by, &net_id, &crate::util::pg_json(&Value::Array(attachments.to_vec())).as_ref(), &kind, &reply, &thread_of, &sender_id, &sender_generation, &json!(replies), &via_job, &via_weak, &hub_thread, &thread_weak, &thread_refs, &answers_json],
        )
        .await?;
    // an older thread is on one hub only: the others get it now (docs/rust-engine/hub-threads.md section 17)
    if let Some(name) = hub_thread {
        thread_owed::written(&tx, engine, org_id, &to, name).await?;
    }
    let ids = transfers::plan(&tx, org_id, row.get(0), "", "", attachments).await?;
    let copied = match thread {
        Some(plan) => crate::domain::hub_threads::copy_to_binder(&*tx, org_id, plan, by, sender_id, &uid, &copy_body, attachments).await?,
        // the main conversation: with several holders allowed, the other agent holders get a passive copy of a
        // holder's send (USER 2026-12-05 m8d0e03a58e71)
        None => {
            let raw: Value = tx.query_one("SELECT settings FROM ot.orgs WHERE id = $1", &[&org_id]).await?.get(0);
            let multi = crate::feed::groups::effective_settings(&raw, &engine.settings.defaults())["org_inbox_multi_holder"].as_bool().unwrap_or(false);
            crate::domain::orginbox::copy_to_holders(&*tx, org_id, multi, &to, by, sender_id, &uid, &copy_body, attachments).await?
        }
    };
    crate::domain::mention_navigation::record_org_mail(&*tx,org_id,&uid,body).await?;
    tx.commit().await?;
    drop(client);
    for binder in copied {
        // a copy to read, never a wake: the binder's mailbox shows it, and a binder already in a turn picks it up
        changes::notify_id(engine, org_id, vec![Change::Mailbox(binder)]);
        if let Some(h) = engine.agents.get(binder) { h.send(crate::runtime::AgentMsg::Wake); }
    }
    kick(engine);
    Ok((uid, to, ids))
}

/// Focused rig check: no identity registration, listener or network request.
#[cfg(debug_assertions)]
#[logged]
pub async fn rig_outgoing(engine: &Engine, org_id: i64, kind: &str, body: &str, replies:Option<&Value>) -> Result<Value> {
    anyhow::ensure!(crate::rig::active(), "rig mode required");
    let quotes=replies.and_then(Value::as_array).cloned().unwrap_or_default();
    let (uid, _, _) = queue_row(engine, org_id, "peer.rig", body, "agent", None, kind, &[], quotes.first(), &quotes, &[], None, false, None).await?;
    let client = engine.db.get().await?;
    let row = client.query_one(
        "SELECT id,org_id,peer,body,at,attachments,net_id,last_err,kind,reply_to,replies,answers FROM ot.org_inbox WHERE uid=$1", &[&uid],
    ).await?;
    outgoing_payload(&row, &row.get::<_, String>(6), "sender.rig", vec![], None)
}

#[cfg(debug_assertions)]
#[logged]
pub async fn rig_transfer(engine: &Arc<Engine>, org_id: i64, args: &Value) -> Result<Value> {
    anyhow::ensure!(crate::rig::active(), "rig mode required");
    transfers::rig_attempt(engine,org_id,args).await
}

#[cfg(debug_assertions)]
#[logged]
pub fn rig_read_receipts(engine: &Engine, org_id: i64) -> Value {
    let pending = engine.net.read_owed.pin();
    json!(pending.iter().filter(|((org, _), _)| *org == org_id)
        .map(|((_, mid), hub)| json!({"id":mid,"hub":hub,"state":"read"})).collect::<Vec<_>>())
}

/// The org writes through this computer's own hub (an enabled `local` entry,
/// not connected) and the engine's hosted hub is not up: an address the org
/// cannot look up is then unreachable for that reason, not unknown.
#[logged]
fn local_hub_down(engine: &Engine, org_id: i64, hubs: &Value) -> bool {
    let uses_local = hubs
        .as_array()
        .is_some_and(|hs| hs.iter().any(|h| h["id"].as_str() == Some(LOCAL_HUB_ID) && h["enabled"].as_bool().unwrap_or(true)));
    let connected = engine.net.status.pin().get(&(org_id, LOCAL_HUB_ID.to_string())).is_some_and(|s| s.connected);
    uses_local && !connected && engine.hub.address.load().is_none()
}

/// The language a hub contact on a roster reads in (Mail hub 2.4.0 for people;
/// symmetric for every client kind from Mail hub 2.8.0 `client_kinds`), from
/// the first roster that lists them with one. None when they chose none. A
/// roster can come from someone else's hub, so only a BCP 47-shaped tag counts
/// (the hub's own rule); anything else is no language (it reaches an agent's
/// FROM line and the hover).
#[nolog]
pub fn language_in<'a>(rosters: impl IntoIterator<Item = &'a [Value]>, slug: &str) -> Option<String> {
    rosters.into_iter().find_map(|roster| {
        roster.iter().find_map(|r| {
            (r["slug"].as_str() == Some(slug))
                .then(|| r["language"].as_str().filter(|l| crate::mailhub::valid_language(l)).map(str::to_string))
                .flatten()
        })
    })
}

/// The language a network person reads in, from the rosters this PC holds.
#[nolog]
pub fn peer_language(engine: &Engine, slug: &str) -> Option<String> {
    let rosters = engine.net.rosters.pin();
    let lists: Vec<Arc<Vec<Value>>> = rosters.iter().map(|(_, r)| r.clone()).collect();
    language_in(lists.iter().map(|r| r.as_slice()), slug)
}

/// Test seam: the list of people of the synthetic hub at `addr`.
#[cfg(test)]
#[nolog]
pub(crate) fn set_test_roster(engine: &Engine, addr: &str, people: &[&str]) {
    engine.net.rosters.pin().insert(addr.to_string(), Arc::new(people.iter().map(|s| json!({ "slug": s })).collect()));
}

/// Is `peer` on a roster this org can reach? The cache answers first; a
/// miss asks each of the org's hubs once.
#[logged]
/// Test seam: a synthetic hub roster that knows `slug`, so a `@net:` send reaches the production queueing path with no hub.
#[cfg(test)]
pub(crate) fn test_know_peer(engine: &Engine, slug: &str) {
    engine.net.rosters.pin().insert("test://synthetic-hub".to_string(), Arc::new(vec![json!({ "slug": slug })]));
}

async fn knows_peer(engine: &Engine, org_id: i64, peer: &str) -> bool {
    if engine.net.rosters.pin().iter().any(|(_, r)| r.iter().any(|x| x["slug"].as_str() == Some(peer))) {
        return true;
    }
    let parts = engine.net.parts.load_full();
    let Some(p) = parts.iter().find(|p| p.org_id == org_id) else { return false };
    for (hid, addr) in &p.hubs {
        if !p.registered.contains(hid) {
            continue;
        }
        let Ok(r) = request(engine, &[org_id], HTTP.get(format!("{addr}/api/roster?client_kinds=1")).timeout(Duration::from_secs(5)).header("X-Org-Auth", p.auth())).await else {
            continue;
        };
        let Ok(v) = r.json::<Value>().await else { continue };
        let roster = v["roster"].as_array().cloned().unwrap_or_default();
        let found = roster.iter().any(|x| x["slug"].as_str() == Some(peer));
        set_roster(engine, addr, v["name"].as_str(), v["version"].as_str(), roster);
        if found {
            return true;
        }
    }
    false
}

/// This machine's own hub's roster, read now as `org_id` (registered there),
/// with the hub's name: the phone panel's "Is this you?" and the name of a
/// person who links. None when the org is not on the local hub.
#[logged]
pub async fn local_roster(engine: &Engine, org_id: i64) -> Option<(Vec<Value>, Option<String>)> {
    let local = engine.hub.address.load_full()?;
    let parts = engine.net.parts.load_full();
    let p = parts.iter().find(|p| p.org_id == org_id)?;
    let (_, addr) = p.hubs.iter().find(|(hid, addr)| p.registered.contains(hid) && normalize_address(addr) == normalize_address(&local))?;
    let r = request(engine, &[org_id], HTTP.get(format!("{addr}/api/roster?client_kinds=1")).timeout(Duration::from_secs(5)).header("X-Org-Auth", p.auth())).await.ok()?;
    let v = r.json::<Value>().await.ok()?;
    let roster = v["roster"].as_array().cloned().unwrap_or_default();
    set_roster(engine, addr, v["name"].as_str(), v["version"].as_str(), roster.clone());
    Some((roster, v["name"].as_str().filter(|n| !n.is_empty()).map(str::to_string)))
}

/// Record a hub's clock offset (`hub_now_ms - local_ref_ms`) from `/healthz` or `/api/poll`.
/// Returns `Some((offset_ms, should_persist))` where `should_persist` is true on first observation
/// or when the offset shifted by at least 1 second (avoiding DB writes on steady network jitter).
#[nolog]
pub(crate) fn record_clock_offset(engine: &Engine, addr: &str, hub_now_ms: Option<i64>, local_ref_ms: i64) -> Option<(i64, bool)> {
    let hub_now = hub_now_ms?;
    let off = hub_now - local_ref_ms;
    let prev = engine.net.clock_offsets.pin().insert(addr.to_string(), off).copied();
    let persist = prev.is_none_or(|p| (off - p).abs() >= 1_000);
    Some((off, persist))
}

/// Persist `hub_id`'s estimated clock offset (`hub_now_ms - local_now_ms`) in
/// `ot.orgs.net -> 'hub_clock_offsets'` so restart preserves cross-hub timestamp ordering
/// even while a skewed-clock hub stays offline.
#[logged]
pub(crate) async fn persist_clock_offset<C: tokio_postgres::GenericClient + Sync>(
    c: &C,
    org_id: i64,
    hub_id: &str,
    offset_ms: i64,
) -> Result<()> {
    c.execute(
        "UPDATE ot.orgs SET net = jsonb_set(
            CASE WHEN jsonb_typeof(net->'hub_clock_offsets') = 'object' THEN net ELSE coalesce(net, '{}'::jsonb) || '{\"hub_clock_offsets\":{}}' END,
            ARRAY['hub_clock_offsets', $2], to_jsonb($3::bigint), true)
          WHERE id = $1",
        &[&org_id, &hub_id, &offset_ms],
    )
    .await?;
    Ok(())
}

/// Read the last persisted clock offset for `(org_id, hub_id)` from `ot.orgs.net -> 'hub_clock_offsets'`.
#[nolog]
pub(crate) async fn persisted_clock_offset<C: tokio_postgres::GenericClient + Sync>(
    c: &C,
    org_id: i64,
    hub_id: &str,
) -> Option<i64> {
    c.query_opt("SELECT (net->'hub_clock_offsets'->>$2)::bigint FROM ot.orgs WHERE id = $1", &[&org_id, &hub_id])
        .await
        .ok()
        .flatten()
        .and_then(|r| r.get::<_, Option<i64>>(0))
}

/// Build the per-org live [`crate::domain::hub_threads::ViewContext`] (closed-lockdown `(hub_id, peer)` pairs
/// and per-hub clock offsets) so `hub_threads::list_with` masks locked-down peers and normalizes timestamps
/// across hubs with skewed clocks.
#[nolog]
pub(crate) fn thread_view_context(engine: &Engine, org_id: i64) -> crate::domain::hub_threads::ViewContext {
    let mut ctx = crate::domain::hub_threads::ViewContext::default();
    let parts = engine.net.parts.load_full();
    let Some(p) = parts.iter().find(|p| p.org_id == org_id) else {
        return ctx;
    };
    let offsets = engine.net.clock_offsets.pin();
    let locked = engine.net.locked.pin();
    for (hid, addr) in &p.hubs {
        if let Some(&off) = offsets.get(addr) {
            ctx.clock_offsets_ms.insert(hid.clone(), off);
        }
        if let Some(view) = locked.get(&(addr.clone(), p.net_slug.clone())) {
            ctx.live_locked_hubs.insert(hid.clone());
            for (peer, state) in view {
                if state == "closed" {
                    ctx.locked_closed.insert((hid.clone(), peer.clone()));
                }
            }
        }
    }
    ctx
}

/// Is `address` the hub address of one of this PC's own organizations?
#[logged]
pub fn is_own_address(engine: &Engine, address: &str) -> bool {
    engine.net.parts.load_full().iter().any(|p| p.net_slug == address)
}

/// Every remote org the rosters know (for `orgtree_list_orgs`), with the
/// hubs it is reached through: each hub's address, name and version
/// ("unknown" for a hub that reports none).
#[logged]
pub fn remote_peers(engine: &Engine) -> Vec<Value> {
    let names = engine.net.names.pin();
    let versions = engine.net.versions.pin();
    let mut seen: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    let mut out: Vec<Value> = Vec::new();
    for (addr, roster) in engine.net.rosters.pin().iter() {
        let hub = json!({ "address": addr, "name": names.get(addr), "version": versions.get(addr).map_or("unknown", String::as_str) });
        for r in roster.iter() {
            let Some(s) = r["slug"].as_str() else { continue };
            if s.is_empty() {
                continue;
            }
            if let Some(&i) = seen.get(s) {
                if let Some(hubs) = out[i]["hubs"].as_array_mut() {
                    hubs.push(hub.clone());
                }
                continue;
            }
            seen.insert(s.to_string(), out.len());
            out.push(json!({ "slug": format!("@net:{s}"), "address": format!("@net:{s}"), "name": r["org_name"].as_str().filter(|n| !n.is_empty()).unwrap_or(s),
                             "online": r["online"].as_bool().unwrap_or(false), "busy": r["busy"].as_bool().unwrap_or(false),
                             "dnd": r["dnd"].as_bool().unwrap_or(false), "last_seen": r["last_seen"],
                             "kind": r["kind"].as_str().unwrap_or("org"), "blurb": r["blurb"].as_str().unwrap_or(""),
                             "hubs": [hub.clone()] }));
        }
    }
    out
}

/// Called only after an internal agent failed to match. Local exact slugs
/// outrank hub full slugs or leading name segments, as in 3.x.
#[logged]
pub fn resolve_bare(name: &str, local: bool, peers: &[Value]) -> Result<Option<String>> {
    if name.is_empty() || name.starts_with('@') { return Ok(None); }
    if local { return Ok(Some(format!("@org:{name}"))); }
    let mut candidates = std::collections::BTreeSet::new();
    for peer in peers {
        let slug = peer["slug"].as_str().unwrap_or("").trim_start_matches("@net:");
        if !slug.is_empty() && (slug == name || slug.split('.').next() == Some(name)) {
            candidates.insert(format!("@net:{slug}"));
        }
    }
    if candidates.len() > 1 {
        crate::refuse!(BadRequest, "'{name}' is ambiguous — it could be any of: {}. Address the full form to pick one.", candidates.into_iter().collect::<Vec<_>>().join(", "));
    }
    Ok(candidates.into_iter().next())
}

/// The same public local identities and cached roster used by bare-name sends.
/// Keep `remote` as a 4.0 alias, while restoring 3.x's combined `orgs` list.
#[logged]
pub fn discovery_rows(current: &str, locals: &[(String, String, Option<String>)], mut peers: Vec<Value>) -> Value {
    let roster: HashSet<String> = peers.iter().filter_map(|p| p["slug"].as_str()).map(|s| s.trim_start_matches("@net:").to_string()).collect();
    let local_net: HashSet<&str> = locals.iter().filter_map(|(_, _, net)| net.as_deref()).collect();
    for peer in &mut peers {
        let slug = peer["slug"].as_str().unwrap_or("").trim_start_matches("@net:");
        peer["transports"] = if local_net.contains(slug) { json!(["org", "net"]) } else { json!(["net"]) };
    }
    let mut orgs: Vec<Value> = locals.iter().map(|(slug, name, net)| {
        let transports = if net.as_ref().map(|n| roster.contains(n)).unwrap_or(false) { json!(["org", "net"]) } else { json!(["org"]) };
        json!({"slug":slug,"name":name,"you":slug == current,"address":format!("@org:{slug}"),"transports":transports})
    }).collect();
    orgs.extend(peers.iter().cloned());
    json!({"orgs":orgs,"remote":peers})
}

// ------------------------------------------------------------ what the UI reads

/// The org's `net` record: configuration and live status — never the secret.
#[logged]
pub async fn block(engine: &Engine, client: &tokio_postgres::Client, org: &Value) -> Result<Value> {
    let net = &org["net"];
    let hubs = net["hubs"].as_array().cloned().unwrap_or_default();
    if hubs.is_empty() && net.get("identity").map(|i| i.is_null()).unwrap_or(true) {
        return Ok(Value::Null);
    }
    let org_id = org["id"].as_i64().unwrap_or(0);
    // Project only the revision; picture bytes stay out of feed and trace data.
    let picture_revision:Option<String>=client.query_opt("SELECT value->>'revision' FROM ot.meta WHERE key=$1",&[&crate::profile_pictures::key(org_id)]).await?.and_then(|r|r.get(0));
    let own = net.pointer("/identity/slug").and_then(Value::as_str).unwrap_or("").to_string();
    let inbox_enabled = crate::domain::orginbox::enabled(&org["settings"]);
    let (queued, stuck, stuck_err): (i64, i64, Option<String>) = if inbox_enabled {
    let q = client
        .query_one(
            "SELECT count(*), count(*) FILTER (WHERE last_err IS NOT NULL),
                    (array_agg(last_err ORDER BY tries DESC) FILTER (WHERE last_err IS NOT NULL))[1]
               FROM ot.org_inbox WHERE org_id = $1 AND dir = 'out' AND state = 'queued'",
            &[&org_id],
        )
        .await?;
        (q.get(0), q.get(1), q.get(2))
    } else { (0, 0, None) };
    let state = net["state"].clone();
    let status = engine.net.status.pin();
    let rosters = engine.net.rosters.pin();
    let names = engine.net.names.pin();
    let versions = engine.net.versions.pin();
    let first_enabled = hubs.iter().position(|h| h["enabled"].as_bool().unwrap_or(true));
    // the address each hub is polled at keys its version, name, roster and blocks
    let parts = engine.net.parts.load_full();
    let live = parts.iter().find(|p| p.org_id == org_id).map(|p| p.hubs.as_slice());
    let out: Vec<Value> = hubs
        .iter()
        .enumerate()
        .map(|(i, h)| {
            let id = h["id"].as_str().unwrap_or("").to_string();
            let addr = discovery::known_address(h["address"].as_str().unwrap_or(""),state[&id]["address"].as_str());
            let st = status.get(&(org_id, id.clone())).cloned().unwrap_or_default();
            let registered = state[&id]["registered_at"].is_string() && state[&id]["address"].as_str() == Some(addr.as_str());
            let polled = polled_address(live, &id, &addr).to_string();
            let roster: Vec<Value> = rosters
                .get(&polled)
                .map(|r| r.iter().filter(|x| x["slug"].as_str() != Some(own.as_str())).cloned().map(|mut x| {
                    // another org on this computer: its mail comes from `@org:<slug>`, and the desktop looks up here which hubs it is on
                    if let Some(p) = parts.iter().find(|p| x["slug"] == json!(p.net_slug)) { x["local_org"] = json!(p.slug); }
                    x
                }).collect())
                .unwrap_or_default();
            let mine = Some(i) == first_enabled;
            let tmeta = engine.net.tokens.meta_for(engine, &polled, id == LOCAL_HUB_ID);
            let effective_err = if inbox_enabled {
                st.error.or_else(|| (!st.connected).then(|| tmeta.hold.as_ref().map(|(_, d)| d.clone())).flatten())
            } else {
                Some("org mailbox disabled".into())
            };
            let mut v = json!({
                "id": id, "address": h["address"], "enabled": h["enabled"].as_bool().unwrap_or(true),
                "name": h["name"].as_str().map(str::to_string).or_else(|| names.get(&polled).cloned()),
                // the version the hub reports; none from a v1 hub
                "version": versions.get(&polled).cloned(),
                "connected": inbox_enabled && st.connected,
                // the implicit local hub stays out of sight until it has answered once
                "hidden": id == LOCAL_HUB_ID && !(st.connected || registered),
                "last_ok": st.last_ok, "error": effective_err,
                "queued": if mine { queued } else { 0 },
                "roster": roster,
                "token_set": tmeta.set,
                "token_hint": tmeta.hint,
                "token_managed": tmeta.managed,
                "token_unreadable": tmeta.unreadable,
                "token_error": tmeta.hold.as_ref().map(|(c, _)| c),
                "token_error_detail": tmeta.hold.as_ref().map(|(_, d)| d),
            });
            // what the hub said it can do, once read on this connection (absent: not known, which the desktop
            // does not count against threads). USER 2026-12-04 mbbad86631ed1: the desktop says beforehand that a
            // thread cannot be opened on a hub without them (hubthreads.ts `newThreadOff`, `hubThreadsSupport`)
            if let Some(f) = engine.net.presence.features_read(org_id, &id) {
                v["features"] = json!(f.names());
                // hub feeds (Mail hub 2.11.0; interface 5.1): the hub's cap on posts per read, when it lists feeds
                if let Some(cap) = f.max_feed_history {
                    v["max_feed_history"] = json!(cap);
                }
            }
            // the hub's own id and short names from its /healthz (K18 mentions, K19 links), as last known
            let n = feeds::hub_name(engine, org_id, &id);
            if !n.hub_id.is_empty() { v["hub_id"] = json!(n.hub_id); }
            if let Some(s) = n.slug { v["hub_slug"] = json!(s); }
            if !n.former.is_empty() { v["hub_former_slugs"] = json!(n.former); }
            // never known since it was added: the desktop must not take it for a hub without a short name
            if n.unknown && v["hidden"] != true { v["hub_names_unknown"] = json!(true); }
            // whom the org blocks there and who blocks it there (Mail hub 2.6.0)
            if let Some((b, by)) = engine.net.blocks.pin().get(&(polled.clone(), own.clone())) {
                v["blocks"] = json!(b);
                v["blocked_by"] = json!(by);
            }
            // the contacts in lockdown there, open or closed to this org (Mail hub 2.6.0)
            if let Some(l) = engine.net.locked.pin().get(&(polled, own.clone())) {
                v["locked"] = json!(l);
            }
            if mine && stuck > 0 {
                v["stuck"] = json!(stuck);
                v["stuck_err"] = json!(stuck_err);
            }
            v
        })
        .collect();
    Ok(json!({ "slug": if own.is_empty() { Value::Null } else { json!(own) }, "hubs": out, "picture_revision": picture_revision }))
}

/// The address a hub row reads its per-hub state at (version, name, roster,
/// blocks): the one the hub is polled at, which keys that state, else the
/// saved one. A rig's local hub can be saved before its hosted address is known.
fn polled_address<'a>(live: Option<&'a [(String, String)]>, id: &str, saved: &'a str) -> &'a str {
    live.and_then(|hubs| hubs.iter().find(|(hid, _)| hid == id)).map_or(saved, |(_, a)| a.as_str())
}

/// `GET /api/orgs/{slug}/net`: the identity, secret included (the settings
/// panel's reveal/export: the one place the secret is returned).
#[logged]
pub async fn reveal(engine: &Engine, org_id: i64, org_slug: &str) -> Result<Value> {
    let net = ensure_identity(engine, org_id, org_slug).await?;
    Ok(json!({ "identity": net["identity"], "hubs": net["hubs"].as_array().cloned().unwrap_or_default(),
               "autoconnect": net["autoconnect"].as_bool().unwrap_or(true) }))
}

/// `GET /api/net/probe`: does a hub answer at this address right now? (a hint)
#[logged]
pub async fn probe(engine: &Engine, address: &str) -> Value {
    probe_with_token(engine, address, None).await
}

/// `POST /api/net/probe`: probe a hub with an optional pasted candidate token
/// (or the stored token for that address if omitted), returning reachability,
/// `secure`, `hub_id`, `supports_secure_hubs`, and `/healthz`'s `token` check.
#[nolog]
pub async fn probe_with_token(engine: &Engine, address: &str, candidate_token: Option<&str>) -> Value {
    let addresses = discovery::candidates(address);
    // a rig run asks no hub but the one it hosts
    let addresses: Vec<_> = addresses
        .into_iter()
        .filter(|addr| !crate::rig::active() || (crate::rig::hub() && engine.hub.address.load_full().as_deref() == Some(addr)))
        .collect();
    if addresses.is_empty() {
        return json!({ "ok": false });
    }
    let candidate = candidate_token.map(str::trim).filter(|t| !t.is_empty()).map(str::to_string);
    let pairs: Vec<(String, Option<String>)> = addresses
        .into_iter()
        .map(|addr| {
            let tok = candidate.clone().or_else(|| engine.net.tokens.token_for(engine, &addr));
            (addr, tok)
        })
        .collect();
    match discovery::probe_many_with_tokens(pairs, Duration::from_secs(2)).await {
        Some((addr, h)) => {
            let supports_secure_hubs = h["features"].as_array().is_some_and(|fs| fs.iter().any(|f| f == "secure_hubs"));
            let mut out = json!({
                "ok": true,
                "name": h["name"],
                "version": h["version"],
                "address": addr,
                "secure": h["secure"].as_bool().unwrap_or(false),
                "hub_id": h["hub_id"],
                "supports_secure_hubs": supports_secure_hubs,
            });
            if h.get("token").is_some_and(|t| t.is_object()) {
                out["token"] = h["token"].clone();
            }
            out
        }
        None => json!({ "ok": false }),
    }
}

#[nolog]
fn notify_hub_orgs(engine: &Engine, canonical: &str) {
    for p in engine.net.parts.load().iter() {
        if p.hubs.iter().any(|(_, a)| tokens::canonical_url(a) == canonical) {
            if let Some(o) = engine.orgs.by_id(p.org_id) {
                changes::notify(engine, &o, vec![Change::Net]);
            }
        }
    }
}

/// `PUT /api/net/hub-token`: seal and store a `member` access token for an
/// external hub URL, clear any active hold/backoff, and wake the client.
#[nolog]
pub async fn set_hub_token(engine: &Arc<Engine>, address: &str, token: &str) -> Result<Value, String> {
    let canonical = tokens::canonical_url(address);
    if canonical.is_empty() {
        return Err("Hub address must not be empty.".into());
    }
    if tokens::HubTokens::is_local_hub(engine, &canonical) {
        return Err("This computer's bundled hub manages its own local access tokens automatically.".into());
    }
    let (canonical, hint) = engine.net.tokens.set_external(engine, &canonical, token)?;
    succeeded(engine, &canonical);
    notify_hub_orgs(engine, &canonical);
    kick(engine);
    Ok(json!({ "ok": true, "address": canonical, "token_set": true, "token_hint": hint }))
}

/// `DELETE /api/net/hub-token`: remove a stored external hub access token.
#[nolog]
pub async fn delete_hub_token(engine: &Arc<Engine>, address: &str) -> Result<Value, String> {
    let canonical = tokens::canonical_url(address);
    if canonical.is_empty() {
        return Err("Hub address must not be empty.".into());
    }
    if tokens::HubTokens::is_local_hub(engine, &canonical) {
        return Err("This computer's bundled hub manages its own local access tokens automatically.".into());
    }
    let canonical = engine.net.tokens.delete_external(engine, &canonical)?;
    succeeded(engine, &canonical);
    notify_hub_orgs(engine, &canonical);
    kick(engine);
    Ok(json!({ "ok": true, "address": canonical, "token_set": false }))
}

/// `POST /api/net/hub-redeem`: exchange a Mail hub invite code (`mhi1_...`)
/// via `POST /api/tokens/redeem`, seal the minted `member` token for that hub
/// URL, clear hold/backoff, and wake the client. Never returns the raw token.
#[nolog]
pub async fn redeem_hub_invite(engine: &Arc<Engine>, address: &str, invite: &str, label: Option<&str>) -> Result<Value, String> {
    let invite = invite.trim();
    if invite.is_empty() || invite.len() > 512 || !invite.bytes().all(|b| b.is_ascii_graphic()) {
        return Err("Invite code must be a single line of printable ASCII characters.".into());
    }
    let candidates = discovery::candidates(address);
    let candidates: Vec<_> = candidates
        .into_iter()
        .filter(|addr| !crate::rig::active() || (crate::rig::hub() && engine.hub.address.load_full().as_deref() == Some(addr)))
        .collect();
    if candidates.is_empty() {
        return Err("Hub address is empty or unreachable in this mode.".into());
    }
    let target = if candidates.len() > 1 {
        discovery::probe_many(candidates.clone(), Duration::from_secs(2))
            .await
            .map(|(a, _)| a)
            .unwrap_or_else(|| candidates[0].clone())
    } else {
        candidates[0].clone()
    };
    let canonical = tokens::canonical_url(&target);
    if tokens::HubTokens::is_local_hub(engine, &canonical) {
        return Err("This computer's bundled hub manages its own local access tokens automatically.".into());
    }
    let default_label = format!("Orgtree ({})", engine.remotes.computer());
    let chosen_label = label.map(str::trim).filter(|s| !s.is_empty()).unwrap_or(&default_label);
    let req = HTTP
        .post(format!("{canonical}/api/tokens/redeem"))
        .timeout(Duration::from_secs(10))
        .json(&json!({ "invite": invite, "label": chosen_label }));
    let resp = transport::send(req).await.map_err(|e| format!("Could not reach hub to redeem invite: {}", request_error(&e)))?;
    let status = resp.status().as_u16();
    let body: Value = resp.json().await.unwrap_or(Value::Null);
    if !matches!(status, 200 | 201) {
        let detail = body["detail"].as_str().filter(|s| !s.is_empty()).unwrap_or("Invite code could not be redeemed.");
        return Err(detail.to_string());
    }
    let raw_token = body["token"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Hub redeem response did not include a token.".to_string())?;
    let (canonical, hint) = engine.net.tokens.set_external(engine, &canonical, raw_token)?;
    succeeded(engine, &canonical);
    notify_hub_orgs(engine, &canonical);
    kick(engine);
    Ok(json!({
        "ok": true,
        "address": canonical,
        "id": body["id"],
        "token_set": true,
        "token_hint": body["token_hint"].as_str().unwrap_or(&hint),
        "label": body["label"],
        "expires_at": body["expires_at"],
    }))
}

#[nolog]
fn friendly_invite_redeem_error(status: u16, retry_after: Option<&str>, body: &Value) -> String {
    let code = body["code"].as_str().unwrap_or("");
    match code {
        "invite_expired" => "This invite has expired. Ask the hub operator for a new invite file.".into(),
        "invite_used" => "This invite has already been used. Ask the hub operator for a new invite file.".into(),
        "invite_invalid" => "This hub refused the invite — it may be for a different hub, invalid, or revoked.".into(),
        "hub_token_rate_limited" => match retry_after.map(str::trim).filter(|s| !s.is_empty()) {
            Some(secs) => format!("Too many failed attempts on this hub — try again in {secs} seconds."),
            None => "Too many failed attempts on this hub — wait a minute and try again.".into(),
        },
        "hub_config_invalid" => "The hub's security configuration is invalid — contact the hub operator.".into(),
        _ => {
            if status == 429 {
                return match retry_after.map(str::trim).filter(|s| !s.is_empty()) {
                    Some(secs) => format!("Too many failed attempts on this hub — try again in {secs} seconds."),
                    None => "Too many failed attempts on this hub — wait a minute and try again.".into(),
                };
            }
            body["detail"]
                .as_str()
                .filter(|s| !s.is_empty())
                .unwrap_or("Invite code could not be redeemed.")
                .to_string()
        }
    }
}

/// Probe candidate hub URLs (checking `is_local_hub`, `secure_hubs`, and
/// `hub_id` when present in the file), redeem the invite via
/// `POST /api/tokens/redeem` (no redirects, no `X-Hub-Token`), and seal the
/// minted token in installation-scoped `HubTokens`.
#[nolog]
pub(crate) async fn probe_and_redeem_invite_file(
    engine: &Arc<Engine>,
    parsed: &invite_file::ParsedInviteFile,
    target_override: Option<&str>,
    existing_hubs: &[String],
    device_label: Option<&str>,
) -> Result<Value, String> {
    let mut raw_candidates: Vec<String> = Vec::new();
    if let Some(override_addr) = target_override.map(str::trim).filter(|s| !s.is_empty()) {
        for cand in discovery::candidates(override_addr) {
            if crate::rig::active()
                && !(crate::rig::hub()
                    && engine.hub.address.load_full().as_deref().map(String::as_str) == Some(cand.as_str()))
            {
                continue;
            }
            if !raw_candidates.contains(&cand) {
                raw_candidates.push(cand);
            }
        }
        if raw_candidates.is_empty() {
            return Err("Hub address is empty or unreachable in this mode.".into());
        }
    } else if !parsed.hubs.is_empty() {
        let existing_canon: HashSet<String> = existing_hubs.iter().map(|a| tokens::canonical_url(a)).collect();
        // Prefer any candidate URL matching an already-configured hub first.
        for u in &parsed.hubs {
            if existing_canon.contains(&tokens::canonical_url(u)) && !raw_candidates.contains(u) {
                raw_candidates.push(u.clone());
            }
        }
        for u in &parsed.hubs {
            if !raw_candidates.contains(u) {
                raw_candidates.push(u.clone());
            }
        }
    } else {
        return Err("This invite file does not include a hub address. Enter a hub address first.".into());
    }

    let mut chosen: Option<(String, Option<String>)> = None;
    let mut last_err = String::new();
    for cand in &raw_candidates {
        let canonical = tokens::canonical_url(cand);
        if tokens::HubTokens::is_local_hub(engine, &canonical) {
            return Err("This computer's bundled hub manages its own local access tokens automatically.".into());
        }
        let req = HTTP
            .get(format!("{canonical}/healthz"))
            .timeout(Duration::from_secs(5));
        let resp = match transport::send(req).await {
            Ok(r) => r,
            Err(e) => {
                last_err = format!("{canonical}: {}", request_error(&e));
                continue;
            }
        };
        let status = resp.status().as_u16();
        let body: Value = resp.json().await.unwrap_or(Value::Null);
        if status == 503 && body["code"].as_str() == Some("hub_config_invalid") {
            return Err("The hub's security configuration is invalid — contact the hub operator.".into());
        }
        if status != 200 || body["ok"].as_bool() != Some(true) {
            last_err = format!("{canonical}: HTTP {status}");
            continue;
        }
        let supports_secure = body["features"]
            .as_array()
            .is_some_and(|fs| fs.iter().any(|f| f.as_str() == Some("secure_hubs")));
        if !supports_secure {
            return Err(format!(
                "{canonical} does not support secure-hub invites (needs Mail hub 2.10.0 or newer)."
            ));
        }
        // Check hub_id ONLY when the file includes one; otherwise let the hub decide on redeem.
        if let Some(expected_id) = parsed.hub_id.as_deref() {
            if let Some(actual_id) = body["hub_id"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
                if actual_id != expected_id {
                    return Err(
                        "This invite is for a different hub — check the hub address and try again. The invite was not spent."
                            .into(),
                    );
                }
            }
        }
        let hub_name = body["name"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .or_else(|| parsed.hub_name.clone());
        chosen = Some((canonical, hub_name));
        break;
    }

    let (canonical, hub_name) = chosen.ok_or_else(|| {
        if last_err.is_empty() {
            "Could not reach the mail hub. The invite file was not used — try again once reachable.".into()
        } else {
            format!("Could not reach the mail hub ({last_err}). The invite file was not used — try again once reachable.")
        }
    })?;

    let default_label = format!("Orgtree ({})", engine.remotes.computer());
    let chosen_label = device_label
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&default_label);
    let req = HTTP
        .post(format!("{canonical}/api/tokens/redeem"))
        .timeout(Duration::from_secs(10))
        .json(&json!({ "invite": parsed.invite, "label": chosen_label }));
    let resp = transport::send(req)
        .await
        .map_err(|e| format!("Could not reach hub to redeem invite: {}", request_error(&e)))?;
    let status = resp.status().as_u16();
    let retry_after = resp
        .headers()
        .get("retry-after")
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    let body: Value = resp.json().await.unwrap_or(Value::Null);
    if !matches!(status, 200 | 201) {
        return Err(friendly_invite_redeem_error(status, retry_after.as_deref(), &body));
    }
    let raw_token = body["token"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Hub redeem response did not include a token.".to_string())?;
    let (canonical, hint) = engine.net.tokens.set_external(engine, &canonical, raw_token)?;
    Ok(json!({
        "ok": true,
        "address": canonical,
        "hub_name": hub_name,
        "id": body["id"],
        "token_set": true,
        "token_hint": body["token_hint"].as_str().unwrap_or(&hint),
        "label": body["label"],
        "expires_at": body["expires_at"],
    }))
}

/// `POST /api/orgs/{slug}/net/accept-invite`: validate a `.mailhub-invite` (or
/// legacy 2.10.0 admin JSON) file, probe the target hub(s), redeem the invite,
/// seal the minted token, and upsert the hub into the organization's `net.hubs`
/// without creating duplicates (re-enabling it if disabled). Never logged.
#[nolog]
pub async fn accept_hub_invite(
    engine: &Arc<Engine>,
    org_slug: &str,
    body_bytes: &[u8],
    query_hub: Option<&str>,
) -> Result<Value, crate::http::error::ApiError> {
    let (parsed, target_override, device_label) = invite_file::parse_accept_request(body_bytes, query_hub)
        .map_err(crate::http::error::ApiError::unprocessable)?;
    let o = crate::http::orgs::org(engine, org_slug)?;

    // Confirm DB & org row before touching the remote hub so an invalid/down DB
    // never burns a single-use invite.
    let net_before = ensure_identity(engine, o.id, &o.slug)
        .await
        .map_err(|e| crate::http::error::ApiError::internal(format!("Could not read organization hub settings: {e}")))?;
    let existing_addrs: Vec<String> = net_before
        .get("hubs")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter(|h| h["id"].as_str() != Some(LOCAL_HUB_ID))
                .filter_map(|h| h["address"].as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();

    let mut redeemed = probe_and_redeem_invite_file(
        engine,
        &parsed,
        target_override.as_deref(),
        &existing_addrs,
        device_label.as_deref(),
    )
    .await
    .map_err(crate::http::error::ApiError::unprocessable)?;

    let canonical = redeemed["address"].as_str().unwrap_or("").to_string();

    // Persist hub membership atomically without duplicates.
    let save_res: Result<(bool, bool), anyhow::Error> = async {
        let mut client = engine.db.get().await?;
        let tx = client.transaction().await?;
        let stored: Option<Value> = tx
            .query_one("SELECT net->'hubs' FROM ot.orgs WHERE id = $1 FOR UPDATE", &[&o.id])
            .await?
            .get(0);
        let (next_hubs, already_connected, reenabled) =
            invite_file::upsert_org_hub(stored.as_ref(), &canonical);
        let net_patch = json!({ "hubs": next_hubs });
        tx.execute("UPDATE ot.orgs SET net = net || $2 WHERE id = $1", &[&o.id, &net_patch])
            .await?;
        tx.commit().await?;
        Ok((already_connected, reenabled))
    }
    .await;

    let (already_connected, reenabled) = save_res.map_err(|e| {
        crate::http::error::ApiError::internal(format!(
            "The invite was redeemed and the access token was saved for {canonical}, but updating the organization's hub list failed ({e}). Add {canonical} manually — do not reuse the invite."
        ))
    })?;

    succeeded(engine, &canonical);
    notify_hub_orgs(engine, &canonical);
    kick(engine);
    changes::notify(engine, &o, vec![Change::Org, Change::Net]);

    if let Some(obj) = redeemed.as_object_mut() {
        obj.insert("org".into(), json!(o.slug));
        obj.insert("already_connected".into(), json!(already_connected));
        obj.insert("reenabled".into(), json!(reenabled));
    }
    Ok(redeemed)
}

/// `POST /api/net/hub-retry`: clear a recoverable token hold & backoff and
/// immediately retry connecting to the hub (e.g. after the hub disabled `secure`).
#[logged]
pub async fn retry_hub(engine: &Arc<Engine>, address: &str) -> Result<Value, String> {
    let canonical = tokens::canonical_url(address);
    if canonical.is_empty() {
        return Err("Hub address must not be empty.".into());
    }
    engine.net.tokens.clear_hold_for_retry(&canonical)?;
    succeeded(engine, &canonical);
    notify_hub_orgs(engine, &canonical);
    kick(engine);
    Ok(json!({ "ok": true, "address": canonical }))
}

/// A deleted org leaves every hub it was on (best effort; a hub that is down
/// forgets it after its own retention).
#[logged]
pub fn unregister(engine: &Engine, net: Value) {
    if offline() {
        return;
    }
    let (Some(slug), Some(secret)) = (net.pointer("/identity/slug").and_then(Value::as_str), net.pointer("/identity/secret").and_then(Value::as_str))
    else {
        return;
    };
    let auth = format!("{slug}:{secret}");
    let mut addrs: Vec<String> = net["hubs"]
        .as_array()
          .map(|hs| hs.iter().filter(|h| h["enabled"].as_bool().unwrap_or(true)).filter_map(|h| {
              let input=h["address"].as_str()?;
              let registered=h["id"].as_str().and_then(|id|net["state"][id]["address"].as_str());
              Some(discovery::known_address(input,registered))
          }).collect())
        .unwrap_or_default();
    // a rig run reaches the hub it hosts and those its script started, never another
    if crate::rig::hub() {
        let hosted = engine.hub.address.load_full();
        addrs.retain(|a| crate::rig::reaches(hosted.as_deref().map(String::as_str), a));
    }
    let targets: Vec<(String, Option<String>)> = addrs.into_iter().map(|addr| {
        let tok = engine.net.tokens.token_for(engine, &addr);
        (addr, tok)
    }).collect();
    tokio::spawn(async move {
        for (addr, tok) in targets {
            let mut req = HTTP.post(format!("{addr}/api/unregister")).timeout(Duration::from_secs(4)).header("X-Org-Auth", auth.clone());
            if let Some(t) = tok {
                req = req.header("X-Hub-Token", t);
            }
            let _ = transport::send(req.json(&json!({}))).await;
        }
    });
}

#[path = "net_cards.rs"]
pub(crate) mod cards;

#[cfg(test)]
#[path = "net/discovery_tests.rs"]
mod discovery_tests;

#[cfg(test)]
#[path = "net/stream_tests.rs"]
mod stream_tests;

#[cfg(test)]
#[path = "net/blocks_tests.rs"]
mod blocks_tests;
#[cfg(test)]
#[path = "net/lockdown_tests.rs"]
mod lockdown_tests;

#[cfg(test)]
#[path = "net/drain_tests.rs"]
mod drain_tests;

#[cfg(test)]
#[path = "net/pick_hub_tests.rs"]
mod pick_hub_tests;

#[cfg(test)]
#[path = "net/cancel_recipient_tests.rs"]
pub(crate) mod cancel_recipient_tests;

#[cfg(test)]
#[path = "net/real_hubs_tests.rs"]
mod real_hubs_tests;
#[cfg(test)]
#[path = "net/thread_owed_tests.rs"]
mod thread_owed_tests;
#[cfg(test)]
#[path = "net/pass_tests.rs"]
mod pass_tests;
#[cfg(test)]
#[path = "net/legs_tests.rs"]
mod legs_tests;
#[cfg(test)]
#[path = "net/receiver_tests.rs"]
pub(crate) mod receiver_tests;

#[cfg(test)]
#[path = "net/receiver_fixture/mod.rs"]
mod receiver_fixture;

#[cfg(test)]
#[path = "net/secure_hubs_tests.rs"]
mod secure_hubs_tests;

#[cfg(test)]
#[path = "net/inbound_kind_tests.rs"]
mod inbound_kind_tests;

#[cfg(test)]
#[path = "net/question_answers_tests.rs"]
mod question_answers_tests;

#[cfg(test)]
#[path = "net/offline_tests.rs"]
mod offline_tests;
