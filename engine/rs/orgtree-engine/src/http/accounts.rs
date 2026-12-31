//! Accounts, usage and the OpenRouter lane: the registry (add, remove,
//! identity, marks), the legacy key readout, every usage readout and its
//! cache-only peek, and OpenRouter's keys (each with its harness), catalog and favorites.
//! No response ever carries a secret: a key crosses the wire once, inward.

use std::path::PathBuf;
use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::accounts::AccountInfo;
use crate::engine::Engine;
use crate::http::error::{ApiError, ApiResult};
use crate::usage;

#[derive(Deserialize, Debug, Default)]
pub struct Force {
    #[serde(default)]
    force: bool,
}

#[derive(Deserialize, Debug, Default)]
pub struct OrgQuery {
    org: Option<String>,
}

/// Which agents run on each account: account → [{org, node, state}].
#[logged]
async fn bindings(e: &Engine) -> ApiResult<std::collections::HashMap<String, Vec<Value>>> {
    let client = e.db.get().await?;
    let rows = client
        .query(
            "SELECT a.account, o.slug, a.name, a.state FROM ot.agents a JOIN ot.orgs o ON o.id = a.org_id
              WHERE a.account IS NOT NULL AND a.state <> 'deleted' AND o.state <> 'trashed'",
            &[],
        )
        .await?;
    let mut out: std::collections::HashMap<String, Vec<Value>> = std::collections::HashMap::new();
    for r in rows {
        out.entry(r.get(0)).or_default().push(json!({ "org": r.get::<_, String>(1), "node": r.get::<_, String>(2), "state": r.get::<_, String>(3) }));
    }
    Ok(out)
}

fn host_identity(e: &Engine) -> Value {
    let (_, claude) = crate::providers::claude_identity(None);
    let (_, codex, _) = crate::providers::codex_identity(None);
    // Muse's own sign-in as its last metadata read named it (never its auth file)
    let muse = e.providers.state.load().muse.email.clone();
    json!({ "claude": { "email": claude }, "openai": { "email": codex }, "google": { "email": null }, "muse": { "email": muse } })
}

/// `GET /api/accounts`: the registry rows, with what runs on each.
#[logged]
pub async fn list(State(e): State<Arc<Engine>>, Query(q): Query<OrgQuery>) -> ApiResult<Json<Value>> {
    let bound = bindings(&e).await?;
    let view = e.accounts.view();
    let now = chrono::Utc::now();
    // `?org=` asks for one org's selectable accounts: another org's legacy
    // org keys are left out (3.x registry.list_accounts(org))
    let org = q.org.as_deref().filter(|o| !o.is_empty());
    let rows: Vec<Value> = view
        .all()
        .into_iter()
        // every OpenRouter key is a pickable account, alike
        .filter(|a| a.available_to(org))
        .map(|a| crate::accounts::row(a, bound.get(&a.id).cloned().unwrap_or_default(), now))
        .collect();
    Ok(Json(json!({ "accounts": rows, "primary": "claude/primary", "host_identity": host_identity(&e) })))
}

#[derive(Deserialize)]
pub struct AddAccount {
    provider: String,
    kind: String,
    path: Option<String>,
    key: Option<String>,
    #[serde(default)]
    copy: Option<bool>,
}

impl std::fmt::Debug for AddAccount {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "AddAccount {{ provider: {:?}, kind: {:?}, path: {:?}, copy: {:?}, key: *****? }}",
            self.provider, self.kind, self.path, self.copy
        )
    }
}

#[nolog]
fn is_symlink_path(p: &std::path::Path) -> bool {
    std::fs::symlink_metadata(p).map(|m| m.file_type().is_symlink()).unwrap_or(false)
}

#[nolog]
fn is_regular_non_symlink(p: &std::path::Path) -> bool {
    std::fs::symlink_metadata(p).map(|m| m.is_file() && !m.file_type().is_symlink()).unwrap_or(false)
}

/// Resolve an Antigravity profile folder (profile home, `.gemini`, or
/// `.gemini/antigravity-cli`) to its non-symlink `antigravity-oauth-token` and
/// optional `cache/acp-auth-state.json`. Refuses the user's default sign-in home.
#[nolog]
fn resolve_google_import_source(raw_dir: &std::path::Path) -> ApiResult<(PathBuf, PathBuf, Option<PathBuf>)> {
    if is_symlink_path(raw_dir) {
        return Err(ApiError::bad_request("cannot import a symlinked folder"));
    }
    let raw_str = raw_dir.to_string_lossy().to_string();
    if crate::accounts::ambient_dir("google", Some(&raw_str)) {
        return Err(ApiError::bad_request("that folder is Antigravity's default sign-in, not a separate profile"));
    }
    let home_candidate = raw_dir.join(".gemini").join("antigravity-cli").join("antigravity-oauth-token");
    let gemini_candidate = raw_dir.join("antigravity-cli").join("antigravity-oauth-token");
    let direct_candidate = raw_dir.join("antigravity-oauth-token");
    let (home, token) = if is_regular_non_symlink(&home_candidate) {
        if is_symlink_path(&raw_dir.join(".gemini")) || is_symlink_path(&raw_dir.join(".gemini").join("antigravity-cli")) {
            return Err(ApiError::bad_request("cannot import through a symlinked Antigravity credential path"));
        }
        (raw_dir.to_path_buf(), home_candidate)
    } else if is_regular_non_symlink(&gemini_candidate) {
        if is_symlink_path(&raw_dir.join("antigravity-cli")) {
            return Err(ApiError::bad_request("cannot import through a symlinked Antigravity credential path"));
        }
        let parent = raw_dir.parent().map(std::path::Path::to_path_buf)
            .ok_or_else(|| ApiError::bad_request("invalid Antigravity .gemini folder"))?;
        (parent, gemini_candidate)
    } else if is_regular_non_symlink(&direct_candidate) {
        let home = raw_dir.parent().and_then(|p| p.parent()).map(std::path::Path::to_path_buf)
            .ok_or_else(|| ApiError::bad_request("invalid Antigravity credential folder"))?;
        (home, direct_candidate)
    } else {
        return Err(ApiError::bad_request(
            "no Antigravity token file (.gemini/antigravity-cli/antigravity-oauth-token) found in that folder",
        ));
    };
    let home_str = home.to_string_lossy().to_string();
    if crate::accounts::ambient_dir("google", Some(&home_str)) {
        return Err(ApiError::bad_request("that folder belongs to Antigravity's default sign-in, not a separate profile"));
    }
    let cache = token
        .parent()
        .map(|d| d.join("cache").join("acp-auth-state.json"))
        .filter(|p| is_regular_non_symlink(p));
    Ok((home, token, cache))
}

/// Copy only `antigravity-oauth-token` (and optional `cache/acp-auth-state.json`)
/// into a fresh managed Orgtree profile directory without logging or reading bytes.
#[nolog]
fn copy_google_profile_credentials(dest_home: &std::path::Path, token_src: &std::path::Path, cache_src: Option<&std::path::Path>) -> ApiResult<()> {
    crate::providers::agy_auth::ensure_profile_dirs(dest_home);
    let dest_cli = dest_home.join(".gemini").join("antigravity-cli");
    std::fs::copy(token_src, dest_cli.join("antigravity-oauth-token"))
        .map_err(|err| ApiError::internal(format!("could not copy Antigravity token: {err}")))?;
    if let Some(cache) = cache_src {
        let dest_cache_dir = dest_cli.join("cache");
        std::fs::create_dir_all(&dest_cache_dir).map_err(|err| ApiError::internal(err.to_string()))?;
        let _ = std::fs::copy(cache, dest_cache_dir.join("acp-auth-state.json"));
    }
    Ok(())
}

#[nolog]
async fn require_agy_multi_account_cli(e: &Engine) -> ApiResult<PathBuf> {
    let exe = match e.providers.agy_path() {
        Some(p) => Some(p),
        None => tokio::task::spawn_blocking(crate::providers::locate_agy).await.ok().flatten().map(|(p, _)| p),
    };
    let Some(exe) = exe else {
        return Err(ApiError::conflict(
            "Secondary Antigravity accounts require Antigravity CLI 1.5.30 or newer, which is not installed on this machine.",
        ));
    };
    if let Some(wait) = crate::providers::agy_auth::held(e) {
        return Err(ApiError::conflict(wait.to_string()));
    }
    let ver = crate::providers::agy_auth::version_cached(e, &exe).await;
    if !crate::providers::agy_auth::multi_account_supported(ver.as_deref()) {
        let found = ver.as_deref().unwrap_or("unknown");
        return Err(ApiError::conflict(format!(
            "Secondary Antigravity accounts require Antigravity CLI 1.5.30 or newer (found {found}). Update the Antigravity CLI or use an API key."
        )));
    }
    Ok(exe)
}

/// The next free `<provider>-<n>` id.
#[logged]
async fn next_id(e: &Engine, provider: &str) -> ApiResult<String> {
    let client = e.db.get().await?;
    let n: i64 = client
        .query_one(
            "SELECT coalesce(max(substring(id FROM '-([0-9]+)$')::bigint), 0) + 1 FROM
               (SELECT id FROM ot.accounts WHERE provider = $1 UNION ALL SELECT id FROM ot.removed_accounts WHERE provider = $1) ids",
            &[&provider],
        )
        .await?
        .get(0);
    Ok(format!("{provider}-{n}"))
}

/// `POST /api/accounts`: a new managed profile, an imported config folder,
/// or an API key (stored first; only its row id comes back).
pub async fn add(State(e): State<Arc<Engine>>, Json(b): Json<AddAccount>) -> ApiResult<Json<Value>> {
    tracing::info!(request = ?b, "add account");
    if !["claude", "openai", "google", "muse"].contains(&b.provider.as_str()) {
        return Err(ApiError::bad_request("the provider is claude, openai, google or muse"));
    }
    // a Muse login is a pair of roots Muse lays out itself (config and data):
    // a new managed profile, or an API key; never a folder taken over
    if b.provider == "muse" && b.kind == "imported" {
        return Err(ApiError::bad_request("a Muse sign-in is added as a new profile or an API key, not imported"));
    }
    let id = next_id(&e, &b.provider).await?;
    let mut client = e.db.get().await?;
    match b.kind.as_str() {
        "apikey" => {
            let key = b.key.as_deref().map(str::trim).filter(|k| !k.is_empty()).ok_or_else(|| ApiError::bad_request("paste the API key"))?;
            let tx = client.transaction().await?;
            tx.execute(
                "INSERT INTO ot.accounts (id, provider, kind, label, auth, enabled, ord)
                 VALUES ($1, $2, 'apikey', 'API key', 'unobserved', true, (SELECT coalesce(max(ord), 0) + 1 FROM ot.accounts WHERE provider = $2))",
                &[&id, &b.provider],
            )
            .await?;
            tx.execute("INSERT INTO ot.account_secrets (account_id, secret) VALUES ($1, $2)", &[&id, &key]).await?;
            tx.commit().await?;
        }
        "imported" => {
            let path = b.path.as_deref().map(str::trim).filter(|p| !p.is_empty()).ok_or_else(|| ApiError::bad_request("choose the folder to import"))?;
            if !std::path::Path::new(path).is_dir() {
                return Err(ApiError::bad_request(format!("{path} is not a folder")));
            }
            if b.provider == "google" {
                let exe = require_agy_multi_account_cli(&e).await?;
                let (resolved_home, token_src, cache_src) = resolve_google_import_source(std::path::Path::new(path))?;
                let copy = b.copy.unwrap_or(false);
                let (row_kind, final_home, created_dir) = if copy {
                    let dir = e.cfg.path("profiles").join(format!("google-{}", crate::util::random_hex(16)));
                    std::fs::create_dir_all(&dir).map_err(|err| ApiError::internal(err.to_string()))?;
                    if let Err(err) = copy_google_profile_credentials(&dir, &token_src, cache_src.as_deref()) {
                        let _ = std::fs::remove_dir_all(&dir);
                        return Err(err);
                    }
                    ("managed", dir.clone(), Some(dir))
                } else {
                    crate::providers::agy_auth::ensure_profile_dirs(&resolved_home);
                    ("imported", resolved_home, None)
                };
                let login = crate::providers::agy_auth::Login::Profile { id: id.clone(), home: final_home.clone() };
                crate::providers::agy_auth::user_recheck(&e);
                let email = match crate::providers::agy_auth::identity_for(&e, &exe, &login).await {
                    Ok(who) => who,
                    Err(f @ crate::providers::agy_auth::Failure::NotIsolated) => {
                        if let Some(d) = created_dir { let _ = std::fs::remove_dir_all(d); }
                        crate::providers::agy_auth::clear_profile_state(&e, &id);
                        return Err(ApiError::conflict(f.to_string()).with(json!({ "not_isolated": true })));
                    }
                    Err(f @ crate::providers::agy_auth::Failure::UnsupportedVersion) => {
                        if let Some(d) = created_dir { let _ = std::fs::remove_dir_all(d); }
                        crate::providers::agy_auth::clear_profile_state(&e, &id);
                        return Err(ApiError::conflict(f.to_string()).with(json!({ "unsupported_version": true })));
                    }
                    Err(crate::providers::agy_auth::Failure::SignedOut) => {
                        if let Some(d) = created_dir { let _ = std::fs::remove_dir_all(d); }
                        crate::providers::agy_auth::clear_profile_state(&e, &id);
                        return Err(ApiError::bad_request(
                            "the Antigravity token in that folder is signed out or could not be validated",
                        ));
                    }
                    Err(err) => {
                        if let Some(d) = created_dir { let _ = std::fs::remove_dir_all(d); }
                        crate::providers::agy_auth::clear_profile_state(&e, &id);
                        return Err(ApiError::unavailable(err.to_string()));
                    }
                };
                let stored_path = final_home.to_string_lossy().to_string();
                client
                    .execute(
                        "INSERT INTO ot.accounts (id, provider, kind, label, config_dir, identity, auth, enabled, ord)
                         VALUES ($1, $2, $3, $1, $4, $5, 'authenticated', true, (SELECT coalesce(max(ord), 0) + 1 FROM ot.accounts WHERE provider = $2))",
                        &[&id, &b.provider, &row_kind, &stored_path, &json!({ "email": email })],
                    )
                    .await?;
            } else {
                let (signed_in, email) = identity_of(&b.provider, Some(path));
                client
                    .execute(
                        "INSERT INTO ot.accounts (id, provider, kind, label, config_dir, identity, auth, enabled, ord)
                         VALUES ($1, $2, 'imported', $1, $3, $4, $5, true, (SELECT coalesce(max(ord), 0) + 1 FROM ot.accounts WHERE provider = $2))",
                        &[&id, &b.provider, &path, &json!({ "email": email }), &(if signed_in { "authenticated" } else { "unauthenticated" })],
                    )
                    .await?;
            }
        }
        "managed" => {
            if b.provider == "google" {
                let _ = require_agy_multi_account_cli(&e).await?;
            }
            let dir = e.cfg.path("profiles").join(format!("{}-{}", b.provider, crate::util::random_hex(16)));
            std::fs::create_dir_all(&dir).map_err(|err| ApiError::internal(err.to_string()))?;
            if b.provider == "muse" {
                // its own XDG roots (`muse_models::login_env`)
                for sub in ["config", "data"] {
                    std::fs::create_dir_all(dir.join(sub)).map_err(|err| ApiError::internal(err.to_string()))?;
                }
            } else if b.provider == "google" {
                crate::providers::agy_auth::ensure_profile_dirs(&dir);
            }
            let path = dir.to_string_lossy().to_string();
            client
                .execute(
                    "INSERT INTO ot.accounts (id, provider, kind, label, config_dir, auth, enabled, ord)
                     VALUES ($1, $2, 'managed', $1, $3, 'unobserved', true, (SELECT coalesce(max(ord), 0) + 1 FROM ot.accounts WHERE provider = $2))",
                    &[&id, &b.provider, &path],
                )
                .await?;
        }
        other => return Err(ApiError::bad_request(format!("unknown account kind {other}"))),
    }
    drop(client);
    refreshed(&e).await;
    let view = e.accounts.view();
    let row = view.get(&id).map(|a| crate::accounts::row(a, Vec::new(), chrono::Utc::now())).unwrap_or(Value::Null);
    Ok(Json(json!({ "account": row, "id": id })))
}

#[logged]
async fn refreshed(e: &Engine) {
    let _ = e.accounts.reload(e).await;
    crate::accounts::publish(e);
}

fn identity_of(provider: &str, dir: Option<&str>) -> (bool, Option<String>) {
    match provider {
        "claude" => crate::providers::claude_identity(dir.map(PathBuf::from).as_ref()),
        "openai" => {
            let (s, email, _) = crate::providers::codex_identity(dir.map(PathBuf::from).as_ref());
            (s, email)
        }
        _ => (false, None),
    }
}

/// `DELETE /api/accounts/{id}`: atomically move stored bindings to primary.
#[logged]
pub async fn remove(State(e): State<Arc<Engine>>, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    Ok(Json(crate::domain::account_removal::remove(&e, &id).await?))
}

#[derive(Deserialize, Debug)]
pub struct EnabledBody {
    enabled: bool,
}

/// `PUT /api/accounts/{id}/enabled`: make a secondary account active or
/// inactive. An inactive account serves no new turn (a running turn
/// finishes); its agents' mail waits until it is active again or they move.
#[logged]
pub async fn set_enabled(State(e): State<Arc<Engine>>, Path(id): Path<String>, Json(b): Json<EnabledBody>) -> ApiResult<Json<Value>> {
    // every OpenRouter key is switched on its own
    // (user 2026-10-11 22:50: each key individually disableable)
    let client = e.db.get().await?;
    let n = client.execute("UPDATE ot.accounts SET enabled = $2 WHERE id = $1", &[&id, &b.enabled]).await?;
    drop(client);
    if n == 0 {
        return Err(ApiError::not_found(format!("no account {id}")));
    }
    refreshed(&e).await;
    crate::providers::publish(&e);
    for o in e.orgs.all() {
        crate::changes::notify(&e, &o, vec![crate::changes::Change::Tiers]);
    }
    let openrouter = e.accounts.view().get(&id).is_some_and(|a| a.provider == crate::providers::catalog::OPENROUTER);
    if openrouter {
        crate::openrouter::publish(&e).await;
    }
    if b.enabled {
        crate::accounts::wake_waiting(&e, crate::accounts::Waiting::Account(id.clone())).await;
        // an unbound OpenRouter seat is on the first key (the one rule for all keys)
        if openrouter && crate::openrouter::first_key(&e).as_deref() == Some(id.as_str()) {
            crate::accounts::wake_waiting(&e, crate::accounts::Waiting::Native(crate::providers::catalog::OPENROUTER.to_string())).await;
        }
    }
    let view = e.accounts.view();
    let row = view.get(&id).map(|a| crate::accounts::row(a, Vec::new(), chrono::Utc::now())).unwrap_or(Value::Null);
    Ok(Json(json!({ "account": row })))
}

/// `GET /api/accounts/{id}/identity`: look again at who the account is signed in as.
#[logged]
pub async fn identity(State(e): State<Arc<Engine>>, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    let view = e.accounts.view();
    let a = view.get(&id).cloned().ok_or_else(|| ApiError::not_found(format!("no account {id}")))?;
    if a.is_apikey() {
        return Ok(Json(json!({ "auth": a.auth })));
    }
    // a registered Antigravity account whose folder did not keep its own
    // sign-in apart from the default one (`agy_auth::Failure::NotIsolated`) or
    // whose CLI is below 1.5.30 (`agy_auth::Failure::UnsupportedVersion`)
    let mut refused: Option<(String, &'static str)> = None;
    let agy_login = crate::providers::agy_auth::login_of(&e.accounts.view(), Some(&a.id));
    let (signed_in, email) = if agy_login != crate::providers::agy_auth::Login::Primary {
        // its own silent check, on its own folder, through its own gate
        let exe = match e.providers.agy_path() {
            Some(p) => Some(p),
            None => tokio::task::spawn_blocking(crate::providers::locate_agy).await.ok().flatten().map(|(p, _)| p),
        };
        let Some(exe) = exe else { return Err(ApiError::unavailable("the Antigravity CLI is not installed on this machine")) };
        let classified = classify_agy_profile_identity(
            crate::providers::agy_auth::user_identity_for(&e, &exe, &agy_login).await,
        );
        if classified.is_err() {
            crate::providers::agy_auth::wake_if_newly_held(&e, &agy_login).await;
        }
        let (ok, who, ref_err) = classified?;
        refused = ref_err;
        (ok, who)
    } else if a.provider == "muse" {
        // Muse says who is signed in (`account/read` on a metadata host): its
        // auth file is never read here
        match crate::providers::muse_probe_login(&e, a.config_dir.as_deref()).await {
            Ok(p) => {
                // the same read says what this login offers (placement checks)
                crate::providers::muse_login_seen(&e, &a.id, Ok(&p));
                (p.account_state.as_deref().is_some_and(|s| s != "loggedOut"), p.label)
            }
            Err(err) => {
                crate::providers::muse_login_seen(&e, &a.id, Err(format!("{err:#}")));
                return Err(ApiError::internal(format!("Muse could not say who is signed in: {err:#}")));
            }
        }
    } else {
        identity_of(&a.provider, a.config_dir.as_deref())
    };
    let auth = if signed_in { "authenticated" } else { "unauthenticated" };
    let client = e.db.get().await?;
    client
        .execute(
            "UPDATE ot.accounts SET auth = $2, identity = identity || $3 WHERE id = $1",
            &[&id, &auth, &json!({ "email": email })],
        )
        .await?;
    drop(client);
    refreshed(&e).await;
    if signed_in {
        // Consume any pending automatic recovery flag so the periodic usage
        // loop does not wake the same secondary account a second time right after Refresh.
        if agy_login != crate::providers::agy_auth::Login::Primary {
            let _ = crate::providers::agy_auth::take_recovery_wake(&e, &agy_login, true);
            crate::runtime::recovery::clear_google_parked_login(&e, &agy_login).await;
        }
        crate::accounts::wake_waiting(&e, crate::accounts::Waiting::Account(id.clone())).await;
    } else if agy_login != crate::providers::agy_auth::Login::Primary {
        crate::providers::agy_auth::wake_if_newly_held(&e, &agy_login).await;
    }
    if let Some((why, flag)) = refused {
        return Err(ApiError::conflict(why).with(json!({ "auth": auth, flag: true })));
    }
    Ok(Json(json!({ "auth": auth, "email": email })))
}

/// `GET /api/accounts/{id}/marks`: every stored mark with its freshness and
/// the `expected` fingerprint a clear must send back (3.x describe_marks).
#[logged]
pub async fn marks(State(e): State<Arc<Engine>>, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    if e.accounts.view().get(&id).is_none() {
        return Err(ApiError::not_found(format!("no account {id}")));
    }
    let client = e.db.get().await?;
    let marks = crate::account_marks::describe(&client, &id).await?;
    Ok(Json(json!({ "account": id, "marks": marks })))
}

#[derive(Deserialize, Debug, Default)]
pub struct ClearMarks {
    source: Option<String>,
    pool: Option<String>,
    expected: Option<Value>,
    companion_expected: Option<Value>,
    reason: Option<String>,
}

/// `POST /api/accounts/{id}/marks/clear`: clear ONE mark the user saw, only if
/// it is still exactly that mark; the audit row commits with the delete.
#[logged]
pub async fn clear_marks(State(e): State<Arc<Engine>>, Path(id): Path<String>, body: Option<Json<ClearMarks>>) -> ApiResult<Json<Value>> {
    let b = body.map(|b| b.0).unwrap_or_default();
    if b.source.as_deref().is_some_and(|s| s != "registry") {
        return Err(ApiError::bad_request("this engine has no legacy roster; every mark is in the registry"));
    }
    if e.accounts.view().get(&id).is_none() {
        return Err(ApiError::not_found(format!("no account {id}")));
    }
    let pool = b.pool.unwrap_or_default();
    let by = crate::account_marks::ClearBy { actor: "@user", org_slug: None, org_id: None, via: "app" };
    let out = crate::account_marks::clear(
        &e,
        &id,
        &pool,
        &b.expected.unwrap_or(Value::Null),
        b.companion_expected.as_ref(),
        b.reason.as_deref().unwrap_or(""),
        &by,
    )
    .await?;
    Ok(Json(out))
}

// ------------------------------------------------------------ the legacy Claude key readout

#[logged]
fn claude_keys(e: &Engine) -> Vec<AccountInfo> {
    let view = e.accounts.view();
    let mut keys: Vec<AccountInfo> = view.all().into_iter().filter(|a| a.provider == "claude" && a.is_apikey()).cloned().collect();
    keys.sort_by_key(|a| (a.ord, a.id.clone()));
    keys
}

/// `GET /api/accounts/readout`: the machine's login, its key rows in order,
/// and where each Claude tier's prompts go.
#[logged]
pub async fn readout(State(e): State<Arc<Engine>>) -> ApiResult<Json<Value>> {
    Ok(Json(readout_doc(&e)))
}

fn readout_doc(e: &Engine) -> Value {
    let (signed_in, email) = crate::providers::claude_identity(None);
    let now = chrono::Utc::now();
    let keys: Vec<Value> = claude_keys(e)
        .iter()
        .enumerate()
        .map(|(i, a)| {
            json!({ "id": a.id, "ordinal": i + 1, "account_uuid": null, "registered_at": null, "mint_config_dir": null,
                    "registered_from_config_dir": null,
                    "liveness": if a.limited(now).is_some() { json!("limited") } else { Value::Null },
                    "liveness_checked_at": null })
        })
        .collect();
    let mut assignments = serde_json::Map::new();
    let facts = crate::providers::runtime_facts(e);
    // a conditional Claude tier (Mythos) only while the own sign-in's model list names it
    for t in e.catalog.listed().into_iter().filter(|t| t.provider == "claude" && !e.catalog.effective_legacy(t, &facts).is_legacy())
        .filter(|t| !t.conditional || crate::providers::claude_offered(e, &t.tier)) {
        assignments.insert(t.tier.clone(), json!({ "account": "primary", "available": true, "refresh_at": null }));
    }
    json!({ "version": 2, "primary": { "signed_in": signed_in, "email": email }, "keys": keys, "assignments": assignments })
}

#[derive(Deserialize)]
pub struct AddKey {
    token: String,
    mint_config_dir: Option<String>,
}

impl std::fmt::Debug for AddKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "AddKey {{ token: *****, mint_config_dir: {:?} }}", self.mint_config_dir)
    }
}

/// `POST /api/accounts/keys`: a pasted `claude setup-token` (stored first).
pub async fn add_key(State(e): State<Arc<Engine>>, Json(b): Json<AddKey>) -> ApiResult<Json<Value>> {
    tracing::info!(mint_config_dir = ?b.mint_config_dir, "add Claude key");
    let token = b.token.trim();
    if token.is_empty() {
        return Err(ApiError::bad_request("paste the token `claude setup-token` printed"));
    }
    let client = e.db.get().await?;
    if let Some(r) = client
        .query_opt("SELECT s.account_id FROM ot.account_secrets s JOIN ot.accounts a ON a.id = s.account_id WHERE a.provider = 'claude' AND s.secret = $1", &[&token])
        .await?
    {
        let mut doc = readout_doc(&e);
        doc["registered"] = json!(r.get::<_, String>(0));
        return Ok(Json(doc));
    }
    drop(client);
    let id = next_id(&e, "claude").await?;
    let mut client = e.db.get().await?;
    let tx = client.transaction().await?;
    tx.execute(
        "INSERT INTO ot.accounts (id, provider, kind, label, auth, enabled, ord)
         VALUES ($1, 'claude', 'apikey', 'Claude key', 'unobserved', true, (SELECT coalesce(max(ord), 0) + 1 FROM ot.accounts WHERE provider = 'claude'))",
        &[&id],
    )
    .await?;
    tx.execute("INSERT INTO ot.account_secrets (account_id, secret) VALUES ($1, $2)", &[&id, &token]).await?;
    tx.commit().await?;
    drop(client);
    refreshed(&e).await;
    let mut doc = readout_doc(&e);
    doc["registered"] = json!(id);
    Ok(Json(doc))
}

/// `DELETE /api/accounts/keys/{id}`.
#[logged]
pub async fn remove_key(State(e): State<Arc<Engine>>, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    let _ = remove(State(e.clone()), Path(id)).await?;
    let mut doc = readout_doc(&e);
    doc["removed"] = json!(true);
    Ok(Json(doc))
}

#[derive(Deserialize, Debug)]
pub struct KeyOrder {
    keys: Vec<String>,
}

/// `PUT /api/accounts/order`: the key rows' fallback order.
#[logged]
pub async fn order(State(e): State<Arc<Engine>>, Json(b): Json<KeyOrder>) -> ApiResult<Json<Value>> {
    let client = e.db.get().await?;
    for (i, id) in b.keys.iter().enumerate() {
        client.execute("UPDATE ot.accounts SET ord = $2 WHERE id = $1", &[id, &((i + 1) as i32)]).await?;
    }
    drop(client);
    refreshed(&e).await;
    Ok(Json(readout_doc(&e)))
}

// ------------------------------------------------------------ usage

/// The handlers serving a usage reading (or the OpenRouter document, which
/// embeds them) are not logged: a reading can carry the provider's own text.
/// This one line says which was served; the wire log omits their bodies.
#[nolog]
fn served(route: &'static str) {
    tracing::info!(route, "usage reading served (body not logged)");
}

#[nolog]
pub async fn usage_claude(State(e): State<Arc<Engine>>, Query(q): Query<Force>) -> Json<Value> {
    served("usage_claude");
    let v = usage::claude(&e, None, q.force).await;
    usage::publish(&e, "claude", &v);
    Json(v)
}

#[nolog]
pub async fn peek_claude(State(e): State<Arc<Engine>>) -> Json<Value> {
    served("peek_claude");
    Json(e.usage.peek(&usage::claude_key(None), "claude"))
}

#[nolog]
pub async fn usage_codex(State(e): State<Arc<Engine>>, Query(q): Query<Force>) -> Json<Value> {
    served("usage_codex");
    let v = usage::codex(&e, "openai/primary", None, q.force).await;
    usage::publish(&e, "openai", &v);
    Json(v)
}

#[nolog]
pub async fn peek_codex(State(e): State<Arc<Engine>>) -> Json<Value> {
    served("peek_codex");
    Json(e.usage.peek(&usage::codex_key(None), usage::CODEX_NAME))
}

#[nolog]
pub async fn usage_agy(State(e): State<Arc<Engine>>, Query(q): Query<Force>) -> Json<Value> {
    served("usage_agy");
    let v = usage::antigravity(&e, q.force).await;
    usage::publish(&e, "google", &v);
    Json(v)
}

#[nolog]
pub async fn peek_agy(State(e): State<Arc<Engine>>) -> Json<Value> {
    served("peek_agy");
    Json(e.usage.peek("agy", usage::AGY_NAME))
}

/// Muse's lane: its latest observation as Muse dated it; `force` reads the
/// user's own login again now (its metadata host: sign-in, catalog, usage).
#[nolog]
pub async fn usage_muse(State(e): State<Arc<Engine>>, Query(q): Query<Force>) -> Json<Value> {
    served("usage_muse");
    let v = usage::muse(&e, "muse/primary", None, q.force).await;
    usage::publish(&e, "muse", &v);
    Json(v)
}

#[nolog]
pub async fn peek_muse(State(e): State<Arc<Engine>>) -> Json<Value> {
    served("peek_muse");
    Json(e.usage.peek(&usage::muse_key(None), usage::MUSE_NAME))
}

#[nolog]
pub async fn usage_openrouter(State(e): State<Arc<Engine>>, Query(q): Query<Force>) -> Json<Value> {
    served("usage_openrouter");
    Json(usage::openrouter(&e, q.force).await)
}

#[nolog]
pub async fn peek_openrouter(State(e): State<Arc<Engine>>) -> Json<Value> {
    served("peek_openrouter");
    Json(usage::openrouter_peek(&e, &crate::openrouter::keys(&e)))
}

/// The primary Claude login as an `AccountUsage` row.
#[nolog]
async fn primary_row(e: &Arc<Engine>) -> Value {
    let mut u = usage::claude(e, None, false).await;
    u["account"] = json!("primary");
    u["label"] = u["email"].clone();
    u
}

/// One key row's answer: a key can never report subscription bars.
#[nolog]
async fn key_row(e: &Engine, a: &AccountInfo) -> Value {
    let now = chrono::Utc::now();
    let facts = crate::providers::runtime_facts(e);
    let tiers: Vec<Value> = e.catalog.listed()
        .into_iter()
        // a conditional Claude tier (Mythos) is never offered on a metered key: its list is not judged
        .filter(|t| t.provider == "claude" && !e.catalog.effective_legacy(t, &facts).is_legacy() && !t.conditional)
        .map(|t| json!({ "tier": t.tier, "available": a.limited(now).is_none(),
                         "refresh_at": a.limited(now).map(crate::util::iso), "pool": null }))
        .collect();
    let mut row = usage::apikey_spend(e, &a.id).await;
    row["account"] = json!(a.id);
    row["label"] = json!(a.display());
    row["unsupported"] = json!(true);
    row["tiers"] = json!(tiers);
    row["enabled"] = json!(a.enabled);
    row
}

/// `GET /api/accounts/usage`: the primary, then the key rows in order.
#[nolog]
pub async fn usage_all(State(e): State<Arc<Engine>>) -> Json<Value> {
    served("usage_all");
    let mut rows = vec![primary_row(&e).await];
    for a in claude_keys(&e) {
        rows.push(key_row(&e, &a).await);
    }
    Json(json!({ "accounts": rows }))
}

/// `GET /api/accounts/usage/{account}`: "primary" or a key row.
#[nolog]
pub async fn usage_one(State(e): State<Arc<Engine>>, Path(account): Path<String>) -> ApiResult<Json<Value>> {
    served("usage_one");
    if account == "primary" || account.ends_with("/primary") {
        return Ok(Json(primary_row(&e).await));
    }
    let view = e.accounts.view();
    let a = view.get(&account).cloned().ok_or_else(|| ApiError::not_found(format!("no account {account}")))?;
    Ok(Json(key_row(&e, &a).await))
}

/// `GET /api/accounts/{id}/usage`: a registry account's own readout and standing.
#[nolog]
pub async fn usage_registered(State(e): State<Arc<Engine>>, Path(id): Path<String>, Query(q): Query<Force>) -> ApiResult<Json<Value>> {
    served("usage_registered");
    let view = e.accounts.view();
    let a = view.get(&id).cloned().ok_or_else(|| ApiError::not_found(format!("no account {id}")))?;
    drop(view);
    Ok(Json(usage::registered(&e, &a, q.force).await))
}

#[derive(Deserialize, Debug, Default)]
pub struct HistoryQuery {
    range: Option<String>,
}

/// `GET /api/usage/history?range=24h|7d|30d|90d`: the recorded usage of every
/// account over the period, downsampled per series (the analytics panel).
#[nolog]
pub async fn usage_history(State(e): State<Arc<Engine>>, Query(q): Query<HistoryQuery>) -> ApiResult<Json<Value>> {
    served("usage_history");
    let range = q.range.unwrap_or_else(|| "7d".into());
    if crate::usage_history::range_secs(&range).is_none() {
        return Err(ApiError::bad_request(format!("range must be 24h, 7d, 30d or 90d, not {range}")));
    }
    Ok(Json(crate::usage_history::history(&e, &range).await?))
}

// ------------------------------------------------------------ OpenRouter

#[nolog]
pub async fn openrouter_doc(State(e): State<Arc<Engine>>, Query(q): Query<Force>) -> Json<Value> {
    served("openrouter_doc");
    // a re-check reads every key at openrouter.ai and pushes them all (the
    // usage board too); the document then answers from those readings
    if q.force {
        usage::refresh_openrouter(&e, true).await;
    }
    Json(crate::openrouter::doc(&e, false).await)
}

#[derive(Deserialize)]
pub struct KeyBody {
    key: String,
}

impl std::fmt::Debug for KeyBody {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("KeyBody { key: ***** }")
    }
}

/// `PUT /api/openrouter/key` (the body is a secret: not logged).
pub async fn openrouter_key(State(e): State<Arc<Engine>>, Json(b): Json<KeyBody>) -> ApiResult<Json<Value>> {
    crate::openrouter::set_key(&e, &b.key).await?;
    crate::providers::publish(&e);
    crate::openrouter::publish(&e).await;
    Ok(Json(crate::openrouter::doc(&e, true).await))
}

#[nolog]
pub async fn openrouter_key_clear(State(e): State<Arc<Engine>>) -> ApiResult<Json<Value>> {
    served("openrouter_key_clear");
    crate::openrouter::clear_key(&e).await?;
    crate::providers::publish(&e);
    crate::openrouter::publish(&e).await;
    Ok(Json(crate::openrouter::doc(&e, false).await))
}

/// `GET /api/harnesses`: every harness in the shared registry, with whether
/// it is installed here (presence only: nothing is spawned).
#[logged]
pub async fn harnesses(State(e): State<Arc<Engine>>) -> Json<Value> {
    Json(crate::harnesses::doc(&e))
}

/// `GET /api/openrouter/keys/usage`: every stored key's last reading by its
/// id, as the `openrouter_keys_usage` value pushes it. Cache-only: the
/// usage loop reads the keys, a window never makes it fetch. Not logged:
/// readings can carry the provider's own error text.
#[nolog]
pub async fn openrouter_keys_usage(State(e): State<Arc<Engine>>) -> Json<Value> {
    let mut out = serde_json::Map::new();
    for a in crate::openrouter::keys(&e) {
        let mut v = usage::openrouter_reading(&e, &a.id).unwrap_or_else(|| json!({ "available": false, "error": "not read yet" }));
        v["name"] = json!(crate::openrouter::display(&e, &a));
        out.insert(a.id.clone(), v);
    }
    Json(Value::Object(out))
}

/// A key row added, renamed, replaced or removed: every surface that lists
/// keys or offers tiers follows (providers, staffing options, the usage
/// board, the panel's document).
#[logged]
async fn openrouter_keys_mutated(e: &Arc<Engine>, read: Option<&str>) {
    crate::accounts::publish(e);
    crate::providers::publish(e);
    for o in e.orgs.all() {
        crate::changes::notify(e, &o, vec![crate::changes::Change::Tiers]);
    }
    // the changed key is read now, so its row is on the board at once
    if let Some(id) = read {
        let _ = usage::openrouter_key_usage(e, id, true).await;
    }
    usage::refresh_openrouter(e, false).await;
}

#[derive(Deserialize)]
pub struct AddKeyBody {
    key: String,
    label: Option<String>,
    harness: Option<String>,
}

impl std::fmt::Debug for AddKeyBody {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "AddKeyBody {{ key: *****, label: {:?}, harness: {:?} }}", self.label, self.harness)
    }
}

/// `POST /api/openrouter/keys`: add a key beside the others (the body is a
/// secret: not logged). Answers the panel's document and the new key's id.
pub async fn openrouter_key_add(State(e): State<Arc<Engine>>, Json(b): Json<AddKeyBody>) -> ApiResult<Json<Value>> {
    tracing::info!(label = ?b.label, harness = ?b.harness, "add OpenRouter key");
    let id = crate::openrouter::add_key(&e, &b.key, b.label.as_deref(), b.harness.as_deref()).await?;
    openrouter_keys_mutated(&e, Some(&id)).await;
    let mut doc = crate::openrouter::doc(&e, false).await;
    doc["added"] = json!(id);
    doc["added_lane"] = json!(id);
    Ok(Json(doc))
}

#[derive(Deserialize)]
pub struct UpdateKeyBody {
    key: Option<String>,
    label: Option<String>,
    harness: Option<String>,
}

impl std::fmt::Debug for UpdateKeyBody {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "UpdateKeyBody {{ key: {}, label: {:?}, harness: {:?} }}", if self.key.is_some() { "*****" } else { "None" }, self.label, self.harness)
    }
}

/// `PUT /api/openrouter/keys/{id}`: rename a key (`label`, empty clears it),
/// set its harness (`harness`) and/or replace its secret (`key`; the body
/// is a secret: not logged).
pub async fn openrouter_key_update(State(e): State<Arc<Engine>>, Path(id): Path<String>, Json(b): Json<UpdateKeyBody>) -> ApiResult<Json<Value>> {
    tracing::info!(key = %id, replace = b.key.is_some(), label = ?b.label, harness = ?b.harness, "update OpenRouter key");
    crate::openrouter::update_key(&e, &id, b.key.as_deref(), b.label.as_deref(), b.harness.as_deref()).await?;
    if b.harness.is_some() { crate::harnesses::followers_changed(&e).await; }
    let replaced = b.key.as_deref().is_some_and(|k| !k.trim().is_empty());
    openrouter_keys_mutated(&e, replaced.then_some(id.as_str())).await;
    Ok(Json(crate::openrouter::doc(&e, false).await))
}

/// `DELETE /api/openrouter/keys/{id}`: remove a key, any key alike: each
/// agent it bills moves to another key it may run on, or freezes saying so.
#[nolog]
pub async fn openrouter_key_remove(State(e): State<Arc<Engine>>, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    served("openrouter_key_remove");
    let out = crate::openrouter::remove_key(&e, &id).await?;
    openrouter_keys_mutated(&e, None).await;
    let mut doc = crate::openrouter::doc(&e, false).await;
    doc["removed"] = out;
    Ok(Json(doc))
}

#[derive(Deserialize, Debug, Default)]
pub struct ModelsQuery {
    #[serde(default)]
    q: String,
    #[serde(default)]
    offset: usize,
    #[serde(default)]
    limit: usize,
    #[serde(default)]
    sort: String,
    #[serde(default)]
    order: String,
    #[serde(default)]
    group_by_vendor: bool,
}

#[logged]
pub async fn openrouter_models(State(e): State<Arc<Engine>>, Query(q): Query<ModelsQuery>) -> ApiResult<Json<Value>> {
    let limit = if q.limit == 0 { 8 } else { q.limit };
    Ok(Json(crate::openrouter::search(&e, &q.q, q.offset, limit, &q.sort, &q.order, q.group_by_vendor).await?))
}

#[derive(Deserialize, Debug)]
pub struct FavoriteBody {
    id: String,
    selected: bool,
}

#[nolog]
pub async fn openrouter_favorite(State(e): State<Arc<Engine>>, Json(b): Json<FavoriteBody>) -> ApiResult<Json<Value>> {
    served("openrouter_favorite");
    crate::openrouter::set_favorite(&e, &b.id, b.selected).await?;
    crate::providers::refresh_openrouter(&e);
    crate::providers::publish(&e);
    for o in e.orgs.all() {
        crate::changes::notify(&e, &o, vec![crate::changes::Change::Tiers]);
    }
    crate::openrouter::publish(&e).await;
    Ok(Json(crate::openrouter::doc(&e, false).await))
}

/// Map a secondary Antigravity profile's identity check into an HTTP refresh
/// verdict: transient reachability failures return 503 without overwriting
/// stored `ot.accounts.auth` to `unauthenticated`.
#[nolog]
fn classify_agy_profile_identity(
    res: Result<Option<String>, crate::providers::agy_auth::Failure>,
) -> ApiResult<(bool, Option<String>, Option<(String, &'static str)>)> {
    match res {
        Ok(who) => Ok((true, who, None)),
        Err(f @ crate::providers::agy_auth::Failure::NotIsolated) => {
            Ok((false, None, Some((f.to_string(), "not_isolated"))))
        }
        Err(f @ crate::providers::agy_auth::Failure::UnsupportedVersion) => {
            Ok((false, None, Some((f.to_string(), "unsupported_version"))))
        }
        // not asked yet, or blocked behind a held default Google account:
        // keep stored auth standing, return 409 naming the reason
        Err(f) if f.waits_for_sign_in() || matches!(f, crate::providers::agy_auth::Failure::DefaultHeld) => {
            Err(ApiError::conflict(f.to_string()))
        }
        // transient reachability failure or 30s Refresh cooldown:
        // keep stored auth standing, return 503
        Err(f) if f.transient() || matches!(f, crate::providers::agy_auth::Failure::Cooldown) => {
            Err(ApiError::unavailable(f.to_string()))
        }
        Err(_) => Ok((false, None, None)),
    }
}

#[cfg(test)]
mod google_import_tests {
    use super::*;

    #[test]
    fn google_import_resolves_profile_dot_gemini_and_cli_dirs_and_copies_only_credentials() {
        let root = std::env::temp_dir().join(format!("orgtree-agy-import-{}", crate::util::random_hex(6)));
        let src_home = root.join("acct2");
        let src_cli = src_home.join(".gemini").join("antigravity-cli");
        let src_cache = src_cli.join("cache");
        std::fs::create_dir_all(&src_cache).unwrap();
        std::fs::write(src_cli.join("antigravity-oauth-token"), b"synthetic-token").unwrap();
        std::fs::write(src_cache.join("acp-auth-state.json"), b"{}").unwrap();
        std::fs::write(src_home.join(".gemini").join("unrelated.log"), b"ignore").unwrap();

        let (h1, t1, c1) = resolve_google_import_source(&src_home).unwrap();
        assert_eq!(h1, src_home);
        assert_eq!(t1, src_cli.join("antigravity-oauth-token"));
        assert_eq!(c1, Some(src_cache.join("acp-auth-state.json")));

        let (h2, t2, _) = resolve_google_import_source(&src_home.join(".gemini")).unwrap();
        assert_eq!(h2, src_home);
        assert_eq!(t2, t1);

        let (h3, t3, _) = resolve_google_import_source(&src_cli).unwrap();
        assert_eq!(h3, src_home);
        assert_eq!(t3, t1);

        let dest = root.join("managed-dest");
        copy_google_profile_credentials(&dest, &t1, c1.as_deref()).unwrap();
        assert!(dest.join(".gemini").join("antigravity-cli").join("antigravity-oauth-token").is_file());
        assert!(dest.join(".gemini").join("antigravity-cli").join("cache").join("acp-auth-state.json").is_file());
        assert!(!dest.join(".gemini").join("unrelated.log").exists());
        assert!(dest.join("appdata").join("roaming").is_dir());
        assert!(dest.join("appdata").join("local").is_dir());

        let empty = root.join("empty");
        std::fs::create_dir_all(&empty).unwrap();
        assert!(resolve_google_import_source(&empty).is_err());

        if let Some(real_home) = crate::rig::home_dir() {
            assert!(resolve_google_import_source(&real_home).is_err(), "OS default home must be refused");
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn agy_profile_identity_refresh_returns_503_on_transient_failure_without_signing_out() {
        use axum::http::StatusCode;
        use crate::providers::agy_auth::Failure;
        let (signed_in, email, refused) = classify_agy_profile_identity(Ok(Some("acct2@example.invalid".into()))).unwrap();
        assert!(signed_in && email.as_deref() == Some("acct2@example.invalid") && refused.is_none());
        for transient in [Failure::Unavailable, Failure::Timeout, Failure::Cooldown] {
            let err = classify_agy_profile_identity(Err(transient)).unwrap_err();
            assert_eq!(err.status, StatusCode::SERVICE_UNAVAILABLE, "{transient:?} must return 503");
        }
        for wait in [Failure::BeforeSignIn, Failure::SignInUnknown, Failure::DefaultHeld] {
            let err = classify_agy_profile_identity(Err(wait)).unwrap_err();
            assert_eq!(err.status, StatusCode::CONFLICT, "{wait:?} must return 409");
        }
        let (signed_in, email, refused) = classify_agy_profile_identity(Err(Failure::SignedOut)).unwrap();
        assert!(!signed_in && email.is_none() && refused.is_none());
        let (signed_in, _, refused) = classify_agy_profile_identity(Err(Failure::NotIsolated)).unwrap();
        assert!(!signed_in && refused.as_ref().map(|(_, flag)| *flag) == Some("not_isolated"));
        let (signed_in, _, refused) = classify_agy_profile_identity(Err(Failure::UnsupportedVersion)).unwrap();
        assert!(!signed_in && refused.as_ref().map(|(_, flag)| *flag) == Some("unsupported_version"));
    }

    #[tokio::test]
    async fn agy_profile_rapid_refresh_and_default_held_keep_stored_auth_unchanged() {
        use axum::http::StatusCode;
        use crate::providers::agy_auth::{self, Login, Refusal, Stamp};
        let dir = std::env::temp_dir().join(format!("orgtree-http-agy-revfix-{}", crate::util::random_hex(6)));
        std::fs::create_dir_all(&dir).unwrap();
        #[cfg(windows)]
        let fake_agy = {
            let p = dir.join("fake-agy.cmd");
            std::fs::write(&p, "@echo off\r\necho Error: could not verify saved credentials: dial tcp: no such host 1>&2\r\nexit /b 1\r\n").unwrap();
            p
        };
        #[cfg(not(windows))]
        let fake_agy = {
            use std::os::unix::fs::PermissionsExt;
            let p = dir.join("fake-agy.sh");
            std::fs::write(&p, "#!/bin/sh\necho 'Error: could not verify saved credentials: dial tcp: no such host' >&2\nexit 1\n").unwrap();
            let mut perms = std::fs::metadata(&p).unwrap().permissions();
            perms.set_mode(0o755);
            std::fs::set_permissions(&p, perms).unwrap();
            p
        };

        let prof_home = dir.join("google-1-home");
        let tok_dir = prof_home.join(".gemini").join("antigravity-cli");
        std::fs::create_dir_all(&tok_dir).unwrap();
        std::fs::write(tok_dir.join("antigravity-oauth-token"), b"synthetic-token").unwrap();
        let prof_login = Login::Profile { id: "google-1".into(), home: prof_home.clone() };
        let engine = Engine::for_tests(dir.join("data"));
        let primary_stamp = Stamp((1 << 63) | 930);
        agy_auth::catalog_test_metadata(&engine, Ok(Some(primary_stamp)));
        agy_auth::set_test_version(&engine, &fake_agy, "1.6.7");

        // Write untrusted latches for both default and secondary.
        agy_auth::refuse_for(&engine, &Login::Primary, primary_stamp, Refusal::Untrusted);
        let prof_stamp = {
            let m = std::fs::metadata(tok_dir.join("antigravity-oauth-token")).unwrap();
            let t = m.modified().unwrap().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos() as u64;
            let mut h: u64 = 0xcbf2_9ce4_8422_2325;
            for b in t.to_le_bytes().into_iter().chain(m.len().to_le_bytes()) { h ^= b as u64; h = h.wrapping_mul(0x0100_0000_01b3); }
            Stamp(h | 1)
        };
        agy_auth::refuse_for(&engine, &prof_login, prof_stamp, Refusal::Untrusted);

        // 1. Secondary refresh while default is held returns 409/503 naming the default account,
        //    never Ok((false, ...)) that would mark auth unauthenticated.
        let held_res = classify_agy_profile_identity(agy_auth::user_identity_for(&engine, &fake_agy, &prof_login).await);
        let held_err = held_res.expect_err("default-held secondary refresh must not overwrite auth");
        assert!(matches!(held_err.status, StatusCode::CONFLICT | StatusCode::SERVICE_UNAVAILABLE));
        assert!(
            held_err.detail.to_lowercase().contains("refresh the default google account first"),
            "expected default-first hint, got: {}", held_err.detail
        );

        // 2. Two rapid refreshes of held secondary (with default cleared) both return Err (503/409)
        //    and leave stored auth untouched.
        agy_auth::catalog_test_metadata(&engine, Ok(None));
        let first_err = classify_agy_profile_identity(agy_auth::user_identity_for(&engine, &fake_agy, &prof_login).await)
            .expect_err("first transient refresh must leave auth unchanged");
        assert_eq!(first_err.status, StatusCode::SERVICE_UNAVAILABLE);

        let second_err = classify_agy_profile_identity(agy_auth::user_identity_for(&engine, &fake_agy, &prof_login).await)
            .expect_err("second rapid refresh within 30s must NOT mark registered account unauthenticated");
        assert!(matches!(second_err.status, StatusCode::SERVICE_UNAVAILABLE | StatusCode::CONFLICT));
        assert!(
            second_err.detail.to_lowercase().contains("30 seconds"),
            "cooldown error must mention 30 seconds, got: {}", second_err.detail
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}
