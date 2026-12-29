//! `/api/desktop/*`: the launcher's identity proof, liveness, the tray's
//! status line, graceful shutdown; plus `/api/host` and engine stats.

use std::sync::atomic::Ordering;
use std::sync::Arc;

use axum::extract::State;
use axum::Json;
use serde_json::{json, Value};

use crate::engine::Engine;
use crate::http::error::ApiResult;

#[logged]
pub async fn identity(State(e): State<Arc<Engine>>) -> Json<Value> {
    // where this engine runs and with which rights (proofs and the desktop read it)
    Json(json!({ "protocol": 1, "pid": e.boot.pid, "dataRootId": e.cfg.data_root_id, "generation":e.boot.id,
        "session": crate::domain::runtime_notices::engine_session(&e), "elevated": crate::host::elevated(),
        "credentialContext": e.credentials.view(&e.credential_bridge) }))
}

#[logged]
pub async fn alive(State(e): State<Arc<Engine>>) -> Json<Value> {
    Json(json!({ "pid": e.boot.pid, "dataRootId": e.cfg.data_root_id, "installId": e.install, "alive": true }))
}

#[logged]
pub async fn status(State(e): State<Arc<Engine>>) -> ApiResult<Json<Value>> {
    let client = e.db.get().await?;
    let total: i64 = client.query_one("SELECT count(*) FROM ot.agents WHERE state = 'live' AND kind = 'agent'", &[]).await?.get(0);
    let active = e.sched.held.load(Ordering::SeqCst) as i64;
    let waiting = e.sched.waiting.load(Ordering::SeqCst) as i64;
    let active = active.min(total);
    let mut v = json!({
        "activeAgents": active,
        "totalAgents": total,
        "idle": active == 0 && waiting == 0,
        "mailhub": e.hub.status(),
        "credentialWarning": e.credentials.view(&e.credential_bridge)["warning"],
    });
    if let Some(m) = crate::http::orgs::maintenance_request(&e) {
        v["maintenance"] = m;
    }
    Ok(Json(v))
}

#[logged]
pub async fn shutdown(State(e): State<Arc<Engine>>) -> Json<Value> {
    tracing::info!("shutdown requested by the desktop");
    let eng = e.clone();
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        eng.request_shutdown();
    });
    Json(json!({ "ok": true }))
}

/// What this engine is. `mode` says how it is reached: `standalone` (an engine that runs by
/// itself), `host` (the answer to a computer that may open single organizations, from either kind) or `desktop` (a
/// desktop's own listener). `computer` is this computer's name.
#[logged]
pub async fn host(State(e): State<Arc<Engine>>, scope: Option<axum::Extension<crate::client_tokens::Scope>>) -> Json<Value> {
    use crate::client_tokens::Scope;
    let st = e.providers.state.load();
    let mode = if matches!(scope, Some(axum::Extension(Scope::Member { .. } | Scope::Invitation { .. }))) { "host" }
        else if e.cfg.standalone { "standalone" }
        else { "desktop" };
    Json(json!({
        "mode": mode,
        // what this caller may do here: `org` (single organizations) or `full`
        "access": if matches!(scope, Some(axum::Extension(Scope::Member { full: false, .. } | Scope::Invitation { .. }))) { "org" } else { "full" },
        "computer": e.remotes.computer(),
        "os": std::env::consts::OS,
        "build": {
            "commit": option_env!("ORGTREE_BUILD_COMMIT").unwrap_or("rust-engine"),
            "branch": option_env!("ORGTREE_BUILD_BRANCH"),
            "started_at": crate::util::iso(e.boot.started_at),
        },
        "cli_version": st.claude.version.clone().unwrap_or_default(),
        "engine": format!("orgtree-engine {}", env!("CARGO_PKG_VERSION")),
    }))
}

#[logged]
pub async fn engine_stats(State(e): State<Arc<Engine>>) -> Json<Value> {
    let mut sockets = Vec::new();
    for org in e.orgs.all() {
        sockets.push(json!({ "org": org.slug, "window": "", "pending": 0, "pending_bytes": 0, "sent": 0,
                             "sent_bytes": 0, "age_s": 0, "window_connects": org.rooms.socket_count(),
                             "window_drops": 0 }));
    }
    Json(json!({
        "at": chrono::Utc::now().timestamp(),
        "pid": e.boot.pid,
        "memory": { "private_bytes": crate::http::orgs::private_bytes(), "rss_bytes": Value::Null },
        "websockets": { "queue_max": 8192, "send_timeout_s": 0, "drops": {}, "sockets": sockets },
        "work_list": { "full_200": 0, "not_modified_304": 0, "bytes_200": 0, "window_s": 0,
                       "cached_bodies": 0, "cached_bytes": 0, "cache_idle_s": 0 },
        "agents": { "actors": e.agents.count(), "turns_running": e.sched.held.load(Ordering::SeqCst),
                    "turns_waiting": e.sched.waiting.load(Ordering::SeqCst) },
    }))
}

/// `GET /api/desktop/hub`: this machine's hub, its hosting settings and status.
#[logged]
pub async fn hub_get(State(e): State<Arc<Engine>>) -> Json<Value> {
    Json(crate::mailhub::hosting(&e).await)
}

/// `GET /api/desktop/hub/connections`: everyone registered on this machine's
/// hub, from its read-only operator view, for App settings → Mail hub
/// (USER 2026-10-29 m12a433749fda).
#[logged]
pub async fn hub_connections(State(e): State<Arc<Engine>>) -> Json<Value> {
    Json(crate::net::recent::hub_connections(&e).await)
}

/// The Anthropic API key for the bundled hub's translation (Mail hub 2.4.0).
#[derive(serde::Deserialize)]
pub struct TranslateKeyBody {
    #[serde(default)]
    key: Option<String>,
}

impl std::fmt::Debug for TranslateKeyBody {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("TranslateKeyBody { key: ***** }")
    }
}

/// `PUT /api/desktop/hub/translation-key {key}` (the body is a secret: not
/// logged): the key the bundled hub translates with; an empty or missing key
/// forgets it. The hub reads it at each call: no restart. Answers the
/// hosting settings, which say only whether a key is stored.
pub async fn hub_translation_key(State(e): State<Arc<Engine>>, Json(b): Json<TranslateKeyBody>) -> ApiResult<Json<Value>> {
    crate::mailhub::store_translate_key(&e, b.key.as_deref()).map_err(crate::http::error::ApiError::unprocessable)?;
    Ok(Json(crate::mailhub::hosting(&e).await))
}

/// `PUT /api/desktop/hub`: new hosting settings (the hub restarts on them).
#[logged]
pub async fn hub_put(State(e): State<Arc<Engine>>, Json(b): Json<Value>) -> crate::http::error::ApiResult<Json<Value>> {
    crate::mailhub::configure(&e, &b).await.map(Json).map_err(crate::http::error::ApiError::unprocessable)
}

/// `GET /api/desktop/hub/access`: non-secret list of tokens, invites, and stream readiness.
#[logged]
pub async fn hub_access_get(State(e): State<Arc<Engine>>) -> ApiResult<Json<Value>> {
    crate::mailhub::access_overview(&e)
        .await
        .map(Json)
        .map_err(crate::http::error::ApiError::unprocessable)
}

#[derive(serde::Deserialize)]
pub struct HubTokenCreateBody {
    #[serde(default)]
    label: String,
    #[serde(default)]
    kind: String,
    #[serde(default)]
    expires: Option<String>,
}

impl std::fmt::Debug for HubTokenCreateBody {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HubTokenCreateBody").field("kind", &self.kind).field("expires", &self.expires).finish()
    }
}

/// `POST /api/desktop/hub/tokens`: create a direct hub access token (returned once; never logged).
#[nolog]
pub async fn hub_tokens_create(State(e): State<Arc<Engine>>, Json(b): Json<HubTokenCreateBody>) -> ApiResult<Json<Value>> {
    crate::mailhub::create_token(&e, &b.label, &b.kind, b.expires.as_deref())
        .await
        .map(Json)
        .map_err(crate::http::error::ApiError::unprocessable)
}

/// `DELETE /api/desktop/hub/tokens/{id}`: revoke a hub access token.
#[logged]
pub async fn hub_tokens_revoke(State(e): State<Arc<Engine>>, axum::extract::Path(id): axum::extract::Path<String>) -> ApiResult<Json<Value>> {
    crate::mailhub::revoke_token(&e, &id)
        .await
        .map(Json)
        .map_err(crate::http::error::ApiError::unprocessable)
}

#[derive(serde::Deserialize)]
pub struct HubInviteCreateBody {
    #[serde(default)]
    label: String,
    #[serde(default = "default_invite_uses")]
    uses: u32,
    #[serde(default = "default_invite_expires")]
    expires: String,
    #[serde(default)]
    token_expires: Option<String>,
}

fn default_invite_uses() -> u32 {
    1
}

fn default_invite_expires() -> String {
    "24h".into()
}

impl std::fmt::Debug for HubInviteCreateBody {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HubInviteCreateBody").field("uses", &self.uses).field("expires", &self.expires).finish()
    }
}

/// `POST /api/desktop/hub/invites`: create a hub invite code + QR (returned once; never logged).
#[nolog]
pub async fn hub_invites_create(State(e): State<Arc<Engine>>, Json(b): Json<HubInviteCreateBody>) -> ApiResult<Json<Value>> {
    crate::mailhub::create_invite(&e, &b.label, b.uses, &b.expires, b.token_expires.as_deref())
        .await
        .map(Json)
        .map_err(crate::http::error::ApiError::unprocessable)
}

/// `DELETE /api/desktop/hub/invites/{id}`: revoke a hub invite code.
#[logged]
pub async fn hub_invites_revoke(State(e): State<Arc<Engine>>, axum::extract::Path(id): axum::extract::Path<String>) -> ApiResult<Json<Value>> {
    crate::mailhub::revoke_invite(&e, &id)
        .await
        .map(Json)
        .map_err(crate::http::error::ApiError::unprocessable)
}

/// This engine issues no maintenance requests (the agent relaunch tools are
/// gone): an acknowledgment finds nothing to accept.
#[logged]
pub async fn maintenance_ack(Json(_b): Json<Value>) -> Json<Value> {
    Json(json!({ "accepted": false }))
}

/// A maintenance failure an older build left behind is released.
#[logged]
pub async fn maintenance_failure(Json(_b): Json<Value>) -> Json<Value> {
    Json(json!({ "released": true }))
}

#[derive(serde::Deserialize, Debug, Default)]
pub struct ProbeQuery {
    #[serde(default)]
    address: String,
}

/// `GET /api/net/probe`: does a hub answer at this address right now?
#[logged]
pub async fn net_probe(State(e): State<Arc<Engine>>, axum::extract::Query(q): axum::extract::Query<ProbeQuery>) -> Json<Value> {
    Json(crate::net::probe(&e, &q.address).await)
}

#[derive(serde::Deserialize)]
pub struct ProbePostBody {
    #[serde(default)]
    address: String,
    #[serde(default)]
    token: Option<String>,
}

impl std::fmt::Debug for ProbePostBody {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProbePostBody").field("address", &self.address).field("token", &"*****").finish()
    }
}

/// `POST /api/net/probe`: probe a hub with an optional pasted candidate token (never logged).
#[nolog]
pub async fn net_probe_post(State(e): State<Arc<Engine>>, Json(b): Json<ProbePostBody>) -> Json<Value> {
    Json(crate::net::probe_with_token(&e, &b.address, b.token.as_deref()).await)
}

#[derive(serde::Deserialize)]
pub struct HubTokenBody {
    #[serde(default)]
    address: String,
    #[serde(default)]
    token: String,
}

impl std::fmt::Debug for HubTokenBody {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HubTokenBody").field("address", &self.address).field("token", &"*****").finish()
    }
}

/// `PUT /api/net/hub-token`: seal and store a hub access token for an external hub (never logged).
#[nolog]
pub async fn net_hub_token_put(State(e): State<Arc<Engine>>, Json(b): Json<HubTokenBody>) -> ApiResult<Json<Value>> {
    crate::net::set_hub_token(&e, &b.address, &b.token)
        .await
        .map(Json)
        .map_err(crate::http::error::ApiError::unprocessable)
}

#[derive(serde::Deserialize, Debug)]
pub struct HubAddressBody {
    #[serde(default)]
    address: String,
}

/// `DELETE /api/net/hub-token`: remove the stored access token for an external hub.
#[nolog]
pub async fn net_hub_token_delete(State(e): State<Arc<Engine>>, Json(b): Json<HubAddressBody>) -> ApiResult<Json<Value>> {
    crate::net::delete_hub_token(&e, &b.address)
        .await
        .map(Json)
        .map_err(crate::http::error::ApiError::unprocessable)
}

#[derive(serde::Deserialize)]
pub struct HubRedeemBody {
    #[serde(default)]
    address: String,
    #[serde(default)]
    invite: String,
    #[serde(default)]
    label: Option<String>,
}

impl std::fmt::Debug for HubRedeemBody {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HubRedeemBody").field("address", &self.address).field("invite", &"*****").finish()
    }
}

/// `POST /api/net/hub-redeem`: redeem an invite code on an external hub and seal its token (never logged).
#[nolog]
pub async fn net_hub_redeem(State(e): State<Arc<Engine>>, Json(b): Json<HubRedeemBody>) -> ApiResult<Json<Value>> {
    crate::net::redeem_hub_invite(&e, &b.address, &b.invite, b.label.as_deref())
        .await
        .map(Json)
        .map_err(crate::http::error::ApiError::unprocessable)
}

#[derive(serde::Deserialize, Debug, Default)]
pub struct AcceptInviteQuery {
    #[serde(default)]
    hub: Option<String>,
}

/// `POST /api/orgs/{slug}/net/accept-invite`: validate and redeem a `.mailhub-invite`
/// file (or legacy admin JSON), seal the minted token, and upsert the hub into the
/// organization's hub list without duplicates (never logged).
#[nolog]
pub async fn net_accept_invite(
    State(e): State<Arc<Engine>>,
    axum::extract::Path(slug): axum::extract::Path<String>,
    axum::extract::Query(q): axum::extract::Query<AcceptInviteQuery>,
    body: axum::body::Bytes,
) -> ApiResult<Json<Value>> {
    crate::net::accept_hub_invite(&e, &slug, &body, q.hub.as_deref())
        .await
        .map(Json)
}

/// `POST /api/net/hub-retry`: clear a recoverable token hold and retry connecting now.
#[logged]
pub async fn net_hub_retry(State(e): State<Arc<Engine>>, Json(b): Json<HubAddressBody>) -> ApiResult<Json<Value>> {
    crate::net::retry_hub(&e, &b.address)
        .await
        .map(Json)
        .map_err(crate::http::error::ApiError::unprocessable)
}

/// `GET /api/desktop/phone`: the "Chat from your phone" panel's state.
// the panel's state carries the live setup code: never logged
#[nolog]
pub async fn phone_get(State(e): State<Arc<Engine>>, axum::extract::Query(q): axum::extract::Query<PhoneQuery>) -> Json<Value> {
    Json(crate::phone::state(&e, q.org.as_deref()).await)
}

/// `GET /api/desktop/phone/card[?org=slug]`: the cards' cheap read.
#[logged]
pub async fn phone_card(State(e): State<Arc<Engine>>, axum::extract::Query(q): axum::extract::Query<PhoneQuery>) -> Json<Value> {
    Json(crate::phone::card_state(&e, q.org.as_deref()).await)
}

#[derive(serde::Deserialize, Debug, Default)]
pub struct PhoneQuery {
    /// the org the panel was opened from
    #[serde(default)]
    org: Option<String>,
}

/// `POST /api/desktop/phone/access` `{scope: tailnet|lan}`:
/// "Turn on phone access" (one administrator prompt for the firewall rule).
// the panel's state carries the live setup code: never logged
#[nolog]
pub async fn phone_access(State(e): State<Arc<Engine>>, Json(b): Json<Value>) -> crate::http::error::ApiResult<Json<Value>> {
    crate::phone::turn_on(&e, b["scope"].as_str().unwrap_or("")).await.map(Json)
}

/// `POST /api/desktop/phone/code` `{org}`: a new setup code for that org
/// (the previous one stops working).
// the panel's state carries the live setup code: never logged
#[nolog]
pub async fn phone_code(State(e): State<Arc<Engine>>, Json(b): Json<Value>) -> crate::http::error::ApiResult<Json<Value>> {
    crate::phone::mint(&e, b["org"].as_str().unwrap_or("")).await.map(Json)
}

/// `POST /api/desktop/phone/link` `{org, address}`: "Yes, that's me".
// the panel's state carries the live setup code: never logged
#[nolog]
pub async fn phone_link(State(e): State<Arc<Engine>>, Json(b): Json<Value>) -> crate::http::error::ApiResult<Json<Value>> {
    crate::phone::link_known(&e, b["org"].as_str().unwrap_or(""), b["address"].as_str().unwrap_or("")).await.map(Json)
}

/// `POST /api/desktop/phone/unlink`: Undo / Unlink (optional `{revoke_token: bool}`, default true).
// the panel's state carries the live setup code: never logged
#[nolog]
pub async fn phone_unlink(State(e): State<Arc<Engine>>, body: Option<Json<Value>>) -> crate::http::error::ApiResult<Json<Value>> {
    let revoke_token = body.as_ref().and_then(|b| b["revoke_token"].as_bool()).unwrap_or(true);
    crate::phone::unlink_with_options(&e, revoke_token).await.map(Json)
}

/// `POST /api/desktop/phone/dismiss`: the card's × (org windows and Home alike).
#[logged]
pub async fn phone_dismiss(State(e): State<Arc<Engine>>) -> crate::http::error::ApiResult<Json<Value>> {
    crate::phone::dismiss(&e).map_err(|x| crate::http::error::ApiError::internal(format!("could not save phone.json: {x}")))?;
    Ok(Json(crate::phone::card_state(&e, None).await))
}

/// `POST /api/desktop/phone/tailscale-login`: T1's "Sign in" (the address to open).
#[logged]
pub async fn phone_tailscale_login() -> crate::http::error::ApiResult<Json<Value>> {
    crate::phone::tailscale_login().await.map(Json)
}

#[derive(serde::Deserialize, Debug)]
pub struct ProcessMatchBody {
    #[serde(default)]
    names: Vec<String>,
}

/// `POST /api/desktop/processes`: local-desktop-only native check returning
/// which of the caller-supplied process image names (max 64) are currently
/// running, without spawning `tasklist`/`ps`.
#[nolog]
pub async fn processes(State(e): State<Arc<Engine>>, Json(b): Json<ProcessMatchBody>) -> ApiResult<Json<Value>> {
    use crate::http::error::ApiError;
    if e.cfg.standalone {
        return Err(ApiError::not_found("not available in standalone mode"));
    }
    if b.names.len() > 64 {
        return Err(ApiError::bad_request("at most 64 process names may be checked at once"));
    }
    let mut wanted = std::collections::HashSet::with_capacity(b.names.len());
    for raw in b.names {
        let name = raw.trim();
        if name.is_empty() { continue; }
        if name.len() > 128 || name.chars().any(|c| c.is_control() || c == '/' || c == '\\') {
            return Err(ApiError::bad_request("invalid process image name"));
        }
        wanted.insert(name.to_ascii_lowercase());
    }
    if wanted.is_empty() {
        return Ok(Json(json!({ "matched": [] })));
    }
    #[cfg(any(windows, target_os = "linux"))]
    {
        let matched = tokio::task::spawn_blocking(move || match_running_processes(&wanted))
            .await
            .map_err(|_| ApiError::unavailable("process enumeration task failed"))?
            .ok_or_else(|| ApiError::unavailable("could not enumerate running processes"))?;
        Ok(Json(json!({ "matched": matched })))
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = wanted;
        Err(ApiError::not_implemented("native process enumeration is not implemented on this platform"))
    }
}

#[cfg(windows)]
#[nolog]
fn match_running_processes(wanted: &std::collections::HashSet<String>) -> Option<Vec<String>> {
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
    };
    let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snap.is_null() || snap == INVALID_HANDLE_VALUE {
        return None;
    }
    struct Guard(HANDLE);
    impl Drop for Guard {
        #[nolog]
        fn drop(&mut self) { unsafe { CloseHandle(self.0); } }
    }
    let _guard = Guard(snap);
    let mut entry: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
    entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
    if unsafe { Process32FirstW(snap, &mut entry) } == 0 {
        return None;
    }
    let mut total = 0usize;
    let mut found = std::collections::BTreeSet::new();
    loop {
        total += 1;
        let len = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
        let name = String::from_utf16_lossy(&entry.szExeFile[..len]).to_ascii_lowercase();
        if wanted.contains(&name) {
            found.insert(name);
        }
        if unsafe { Process32NextW(snap, &mut entry) } == 0 {
            break;
        }
    }
    (total > 0).then(|| found.into_iter().collect())
}

#[cfg(target_os = "linux")]
#[nolog]
fn match_running_processes(wanted: &std::collections::HashSet<String>) -> Option<Vec<String>> {
    let entries = std::fs::read_dir("/proc").ok()?;
    let mut total = 0usize;
    let mut found = std::collections::BTreeSet::new();
    for entry in entries.flatten() {
        let pid_name = entry.file_name();
        let Some(pid_str) = pid_name.to_str() else { continue };
        if !pid_str.bytes().all(|b| b.is_ascii_digit()) { continue; }
        let dir = entry.path();
        if let Ok(comm) = std::fs::read_to_string(dir.join("comm")) {
            let trimmed = comm.trim();
            if !trimmed.is_empty() {
                total += 1;
                let lower = trimmed.to_ascii_lowercase();
                if wanted.contains(&lower) {
                    found.insert(lower);
                }
                if trimmed.len() >= 15 {
                    if let Ok(exe) = std::fs::read_link(dir.join("exe")) {
                        if let Some(base) = exe.file_name().and_then(|n| n.to_str()) {
                            let clean = base.strip_suffix(" (deleted)").unwrap_or(base).to_ascii_lowercase();
                            if wanted.contains(&clean) {
                                found.insert(clean);
                            }
                        }
                    }
                }
            }
        }
    }
    (total > 0).then(|| found.into_iter().collect())
}

#[cfg(test)]
mod processes_tests {
    use super::*;
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    async fn call(engine: Arc<Engine>, token: Option<&str>, body: Value) -> (StatusCode, Value) {
        let mut builder = Request::builder()
            .method("POST")
            .uri("/api/desktop/processes")
            .header("content-type", "application/json");
        if let Some(tok) = token {
            builder = builder.header(crate::http::TOKEN_HEADER, tok);
        }
        let req = builder.body(Body::from(body.to_string())).unwrap();
        let resp = crate::http::router(engine).oneshot(req).await.unwrap();
        let status = resp.status();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        let json = serde_json::from_slice(&bytes).unwrap_or_else(|_| json!({ "raw": String::from_utf8_lossy(&bytes).to_string() }));
        (status, json)
    }

    #[tokio::test]
    async fn desktop_processes_endpoint_matches_running_image_without_spawning() {
        let mut engine = Engine::for_tests(std::path::PathBuf::new());
        Arc::get_mut(&mut engine).unwrap().cfg.desktop_token = "proc-test-token".into();

        // Classified as local-only and refused to viewers and remote members.
        assert!(crate::http::viewer::DENIED_FOR_VIEWER.contains(&"/api/desktop/processes"));
        assert!(crate::remote::routes::LOCAL.contains(&"/api/desktop/processes"));
        assert!(crate::remote_access::member::REFUSED.contains(&"/api/desktop/processes"));

        // Unauthenticated requests are rejected.
        let (unauth, _) = call(engine.clone(), None, json!({ "names": ["obs64.exe"] })).await;
        assert!(matches!(unauth, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN), "unauth got {unauth}");

        // Matches our own running test binary image name case-insensitively and ignores absent names.
        let own = std::env::current_exe().unwrap().file_name().unwrap().to_string_lossy().to_string();
        let (status, body) = call(
            engine.clone(),
            Some("proc-test-token"),
            json!({ "names": [own.to_uppercase(), "definitely-not-running-orgtree-probe.exe"] }),
        ).await;
        assert_eq!(status, StatusCode::OK, "body={body}");
        assert_eq!(body["matched"], json!([own.to_ascii_lowercase()]));

        // Empty list returns empty matched array.
        let (empty_status, empty_body) = call(engine.clone(), Some("proc-test-token"), json!({ "names": [] })).await;
        assert_eq!(empty_status, StatusCode::OK);
        assert_eq!(empty_body["matched"], json!([]));

        // Over-limit list is refused cleanly with 400.
        let too_many: Vec<String> = (0..65).map(|i| format!("p{i}.exe")).collect();
        let (bad_status, _) = call(engine.clone(), Some("proc-test-token"), json!({ "names": too_many })).await;
        assert_eq!(bad_status, StatusCode::BAD_REQUEST);

        // Standalone engine does not expose local desktop process checks.
        let mut standalone = Engine::for_tests(std::path::PathBuf::new());
        {
            let cfg = &mut Arc::get_mut(&mut standalone).unwrap().cfg;
            cfg.desktop_token = "proc-test-token".into();
            cfg.standalone = true;
        }
        let (sa_status, _) = call(standalone, Some("proc-test-token"), json!({ "names": [own] })).await;
        assert!(matches!(sa_status, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN | StatusCode::NOT_FOUND), "standalone got {sa_status}");
    }
}
