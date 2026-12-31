//! Machine-wide provider accounts: the registry, each account's sign-in
//! state, limit marks and tint. Readers get a lock-free snapshot.

use std::collections::HashMap;
use std::sync::Arc;

use arc_swap::ArcSwap;
use chrono::{DateTime, Utc};
use serde_json::{json, Value};

use crate::engine::Engine;

#[derive(Clone, Debug)]
pub struct AccountInfo {
    pub id: String,
    pub provider: String,
    pub kind: String,
    pub label: String,
    pub email: Option<String>,
    pub tint_ordinal: i64,
    pub auth: String,
    pub config_dir: Option<String>,
    pub enabled: bool,
    pub origin_org: Option<String>,
    /// pool → limited until
    pub marks: HashMap<String, (DateTime<Utc>, String)>,
    pub ord: i64,
    /// the row points at the provider's own sign-in (decided at load)
    pub ambient: bool,
    /// how many times the row's stored secret was replaced (never the secret
    /// itself): a warm CLI started on an earlier one is replaced
    pub credential: i64,
    /// an OpenRouter key's harness (`extra.harness`, a harness id); None on
    /// every other row, and on a key stored before keys had their own
    pub harness: Option<String>,
}

#[logged]
impl AccountInfo {
    #[nolog]
    pub fn display(&self) -> String {
        match &self.email {
            Some(e) if !e.is_empty() => e.clone(),
            _ => {
                if self.label.is_empty() {
                    self.id.clone()
                } else {
                    self.label.clone()
                }
            }
        }
    }
    #[nolog]
    pub fn limited(&self, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
        self.marks.values().map(|(u, _)| *u).filter(|u| *u > now).max()
    }
    /// Google model groups have independent quota; a Muse limit is marked
    /// per tier, because Muse does not say which models share one (user
    /// ruling 2026-10-12). Unknown/default marks remain conservative.
    pub fn limited_for_in(&self, cat: &crate::providers::catalog::Catalog, tier: &str, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
        let (prefix, pool) = match self.provider.as_str() {
            crate::providers::catalog::GOOGLE => ("agy:", format!("agy:{}", cat.antigravity_pool(tier))),
            crate::providers::catalog::MUSE => ("muse:", crate::providers::catalog::muse_pool(tier)),
            _ => return self.limited(now),
        };
        self.marks.iter().filter(|(k, _)| !k.starts_with(prefix) || **k == pool)
            .map(|(_, (u, _))| *u).filter(|u| *u > now).max()
    }
    #[cfg(test)]
    #[nolog]
    pub fn limited_for(&self, tier: &str, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
        self.limited_for_in(crate::providers::catalog::shipped(), tier, now)
    }
    #[nolog]
    pub fn is_apikey(&self) -> bool {
        self.kind == "apikey"
    }
    /// A legacy org key (origin_org) is visible, bindable and spendable only
    /// inside its origin org (3.x registry.list_accounts / validate_binding,
    /// user ruling: legacy org keys keep their org restriction). `None` is the
    /// user's own app surface, which sees every row.
    ///
    /// The org's own account list (Org settings › Accounts) narrows it too:
    /// a lane the org switched off is not available to it anywhere.
    #[nolog]
    pub fn available_to(&self, org_slug: Option<&str>) -> bool {
        match org_slug {
            None => true,
            Some(org) => self.available_origin(org) && crate::org_accounts::allowed(Some(org), &crate::org_accounts::lane_of(self)),
        }
    }
    /// The legacy org-key rule alone (an org's switched-off lanes aside).
    #[nolog]
    pub fn available_origin(&self, org_slug: &str) -> bool {
        self.origin_org.as_deref().filter(|o| !o.is_empty()).is_none_or(|origin| origin == org_slug)
    }
}

pub struct Inner {
    pub by_id: HashMap<String, AccountInfo>,
    pub catalog: Arc<crate::providers::catalog::Catalog>,
}

impl Default for Inner {
    fn default() -> Self {
        Self {
            by_id: HashMap::new(),
            catalog: crate::providers::catalog::shipped_arc(),
        }
    }
}

#[derive(Clone)]
pub struct AccountsView(pub Arc<Inner>);

#[logged]
impl AccountsView {
    #[nolog]
    pub fn get(&self, id: &str) -> Option<&AccountInfo> {
        self.0.by_id.get(id)
    }
    #[nolog]
    pub fn all(&self) -> Vec<&AccountInfo> {
        let mut v: Vec<&AccountInfo> = self.0.by_id.values().collect();
        v.sort_by_key(|a| (a.provider.clone(), a.ord, a.id.clone()));
        v
    }
    /// Other usable accounts of `provider` a frozen agent could continue on.
    pub fn continue_candidates(&self, tier: &str, current: Option<&str>, org_slug: &str) -> Vec<String> {
        let cat = &self.0.catalog;
        let provider = cat.provider_of(tier);
        let now = Utc::now();
        // an unbound OpenRouter seat is on the first key: not a move to it
        let first = (provider == crate::providers::catalog::OPENROUTER && current.is_none())
            .then(|| self.all().into_iter().filter(|a| a.provider == provider)
                .min_by_key(|a| (a.ord, a.id.strip_prefix("openrouter-").and_then(|n| n.parse::<u64>().ok()).unwrap_or(u64::MAX), a.id.clone()))
                .map(|a| a.id.clone()))
            .flatten();
        let current = current.or(first.as_deref());
        self.all()
            .into_iter()
            .filter(|a| {
                a.provider == provider
                    && a.available_to(Some(org_slug))
                    && Some(a.id.as_str()) != current
                    && a.enabled
                    && a.auth != "unauthenticated"
                    && a.limited_for_in(cat, tier, now).is_none()
            })
            .map(|a| a.id.clone())
            .collect()
    }
}

#[derive(Default)]
pub struct Accounts {
    snap: ArcSwap<Inner>,
}

#[logged]
impl Accounts {
    #[nolog]
    pub fn with_catalog(catalog: Arc<crate::providers::catalog::Catalog>) -> Self {
        Self { snap: ArcSwap::from_pointee(Inner { by_id: HashMap::new(), catalog }) }
    }

    #[cfg(test)]
    #[nolog]
    pub(crate) fn for_tests(rows: Vec<AccountInfo>) -> Self {
        Self { snap: ArcSwap::from_pointee(Inner {
            by_id: rows.into_iter().map(|a| (a.id.clone(), a)).collect(),
            catalog: crate::providers::catalog::shipped_arc(),
        }) }
    }

    #[cfg(test)]
    #[nolog]
    pub(crate) fn replace_for_tests(&self, rows: Vec<AccountInfo>) {
        let catalog = self.snap.load().catalog.clone();
        self.snap.store(Arc::new(Inner {
            by_id: rows.into_iter().map(|a| (a.id.clone(), a)).collect(),
            catalog,
        }));
    }

    #[nolog]
    pub fn view(&self) -> AccountsView {
        AccountsView(self.snap.load_full())
    }

    pub async fn reload(&self, engine: &Engine) -> anyhow::Result<()> {
        let client = engine.db.get().await?;
        let rows = client
            .query(
                "SELECT id, provider, kind, label, identity, tint_ordinal, auth, config_dir, enabled, origin_org, ord,
                        coalesce((extra->>'credential_gen')::bigint, 0), extra->>'harness'
                   FROM ot.accounts ORDER BY provider, ord, id",
                &[],
            )
            .await?;
        let marks = client.query("SELECT account, pool, until, provenance FROM ot.account_marks", &[]).await?;
        let mut by_id = HashMap::new();
        for r in rows {
            let identity: Value = r.get(4);
            let id: String = r.get(0);
            by_id.insert(
                id.clone(),
                AccountInfo {
                    id,
                    provider: r.get(1),
                    kind: r.get(2),
                    label: r.get(3),
                    email: identity.get("email").and_then(Value::as_str).map(str::to_string),
                    tint_ordinal: r.get::<_, i32>(5) as i64,
                    auth: r.get(6),
                    config_dir: r.get(7),
                    enabled: r.get(8),
                    ambient: ambient_dir(&r.get::<_, String>(1), r.get::<_, Option<String>>(7).as_deref()),
                    origin_org: r.get(9),
                    marks: HashMap::new(),
                    ord: r.get::<_, i32>(10) as i64,
                    credential: r.get(11),
                    harness: r.get(12),
                },
            );
        }
        for m in marks {
            let acc: String = m.get(0);
            if let Some(a) = by_id.get_mut(&acc) {
                a.marks.insert(m.get(1), (m.get(2), m.get(3)));
            }
        }
        let next=Arc::new(Inner { by_id, catalog: engine.catalog.clone() });
        let old=self.snap.swap(next.clone());
        crate::runtime::watchdogs::events::accounts(engine,&old,&next);
        Ok(())
    }
}

#[logged]
pub async fn start(engine: &Arc<Engine>) {
    if let Err(e) = engine.accounts.reload(engine).await {
        tracing::warn!(error = %e, "could not load accounts");
    }
    publish(engine);
    tokio::spawn(fill_missing_emails(engine.clone()));
}

/// An account imported from 3.x may carry no email (3.x kept it elsewhere):
/// read it from the account's own sign-in folder, as the refresh button
/// does, so the surfaces can say who it is. A scratch copy (safe start) never
/// reads a sign-in folder outside its own data folder.
#[logged]
pub async fn fill_missing_emails(engine: Arc<Engine>) {
    let canon = |p: &std::path::Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let root = canon(&engine.cfg.data_root);
    let todo: Vec<(String, String, String)> = engine
        .accounts
        .view()
        .all()
        .into_iter()
        .filter(|a| !a.is_apikey() && a.email.as_deref().map(str::is_empty).unwrap_or(true))
        .filter(|a| a.provider == "claude" || a.provider == "openai")
        .filter_map(|a| a.config_dir.clone().map(|d| (a.id.clone(), a.provider.clone(), d)))
        .filter(|(_, _, d)| !crate::mailhub::safe_start() || canon(std::path::Path::new(d)).starts_with(&root))
        .collect();
    if todo.is_empty() {
        return;
    }
    let mut found = 0;
    for (id, provider, dir) in todo {
        let email = tokio::task::spawn_blocking(move || {
            let dir = std::path::PathBuf::from(dir);
            match provider.as_str() {
                "claude" => crate::providers::claude_identity(Some(&dir)).1,
                _ => crate::providers::codex_identity(Some(&dir)).1,
            }
        })
        .await
        .ok()
        .flatten();
        let Some(email) = email else { continue };
        let Ok(client) = engine.db.get().await else { return };
        if client
            .execute(
                "UPDATE ot.accounts SET identity = coalesce(identity, '{}'::jsonb) || jsonb_build_object('email', $2::text) WHERE id = $1",
                &[&id, &email],
            )
            .await
            .is_ok()
        {
            found += 1;
        }
    }
    if found > 0 {
        let _ = engine.accounts.reload(&engine).await;
        publish(&engine);
        tracing::info!(accounts = found, "account emails read from their sign-in folders");
    }
}

/// An account picked on a surface: left out, the provider's own login
/// (`provider/primary`, shown as `default`), or a registry row.
#[derive(Debug, Clone, PartialEq)]
pub enum Choice {
    Unset,
    Primary,
    Account(String),
}

#[logged]
pub fn choice(raw: Option<&str>) -> Choice {
    match raw.map(str::trim) {
        None | Some("") => Choice::Unset,
        Some("primary") | Some("default") => Choice::Primary,
        Some(v) if v.ends_with("/primary") => Choice::Primary,
        Some(v) => Choice::Account(v.to_string()),
    }
}

/// The login a seat's next turn runs on, by id (None: the provider's own
/// login): an account change queued behind a running turn (the
/// `pending_account` intent's `account`, `primary` and its aliases being the
/// own login), else the account it is bound to. What a level or a pinned
/// version saved now is judged on, by the settings route and retool alike.
#[logged]
pub fn next_turn_login(bound: Option<&str>, queued: Option<&str>) -> Option<String> {
    match queued {
        Some(q) => match choice(Some(q)) {
            Choice::Account(id) => Some(id),
            _ => None,
        },
        None => bound.map(str::to_string),
    }
}

/// The provider's own home (`~/.claude`, `~/.codex`): a row pointing there
/// is the host login itself.
#[logged]
pub fn default_home(provider: &str) -> Option<std::path::PathBuf> {
    let home = crate::rig::home_dir()?;
    match provider {
        "claude" => Some(home.join(".claude")),
        "openai" => Some(home.join(".codex")),
        _ => None,
    }
}

/// Whether a config folder is the provider's own home (the host sign-in).
#[logged]
pub fn ambient_dir(provider: &str, config_dir: Option<&str>) -> bool {
    let Some(dir) = config_dir.map(str::trim).filter(|d| !d.is_empty()) else { return false };
    let canon = |p: &std::path::Path| std::fs::canonicalize(p).ok();
    let Some(target) = canon(std::path::Path::new(dir)) else { return false };
    if provider == "google" {
        let Some(home) = crate::rig::home_dir() else { return false };
        return [
            home.clone(),
            home.join(".gemini"),
            home.join(".gemini").join("antigravity-cli"),
        ]
        .iter()
        .filter_map(|p| canon(p))
        .any(|p| p == target);
    }
    let Some(home) = default_home(provider) else { return false };
    canon(&home).is_some_and(|y| target == y)
}

#[logged]
pub fn is_ambient(a: &AccountInfo) -> bool {
    a.ambient
}

/// The account card an agent on a secondary account wears on its card and
/// desk header (user ruling 2026-10-02: "an account card only shows up when
/// an agent is on a secondary account"); None on the provider's own sign-in.
/// Registry metadata only, never a credential.
#[nolog]
pub fn serving_card(view: &AccountsView, account: Option<&str>, now: DateTime<Utc>) -> Option<Value> {
    let a = view.get(account?)?;
    if a.ambient {
        return None;
    }
    Some(json!({
        "id": a.id, "display": a.id, "provider": a.provider,
        "label": if a.label.is_empty() { Value::Null } else { json!(a.label) },
        "email": a.email, "auth": a.auth,
        "state": if a.limited(now).is_some() { "limited" } else { "ready" },
    }))
}

/// Whether an account may serve turns (App settings › Providers): the
/// provider's own sign-in (`None`, or a row pointing at it) follows that
/// provider's native-subscription checkbox; every other account its own.
#[logged]
pub fn active(engine: &Engine, provider: &str, account: Option<&AccountInfo>) -> bool {
    match account {
        Some(a) if !is_ambient(a) => a.enabled,
        _ => engine.settings.subscription_inference(provider),
    }
}

/// Which agents an activation may unblock.
#[derive(Debug, Clone)]
pub enum Waiting {
    /// every agent of the provider (the provider was turned on)
    Provider(String),
    /// agents on the provider's own sign-in
    Native(String),
    /// agents on one registry account
    Account(String),
}

/// After an account (or provider) becomes active: wake the live agents on it
/// that have mail waiting, so held work starts without another message.
#[logged]
pub async fn wake_waiting(engine: &Arc<Engine>, which: Waiting) {
    wake_waiting_except(engine, which, None).await;
}

/// Same as [`wake_waiting`], optionally skipping one agent (e.g. an actor that
/// already processed the current hold transition inside its own `start_turn`).
#[logged]
pub async fn wake_waiting_except(engine: &Arc<Engine>, which: Waiting, skip_agent_id: Option<i64>) {
    let Ok(client) = engine.db.get().await else { return };
    let pending = "EXISTS (SELECT 1 FROM ot.mail m WHERE m.recipient_agent_id = a.id AND m.state = 'pending')";
    let rows = match &which {
        Waiting::Provider(p) => {
            client
                .query(&format!("SELECT a.org_id, a.id FROM ot.agents a WHERE a.state = 'live' AND a.provider = $1 AND {pending}"), &[p])
                .await
        }
        Waiting::Native(p) => {
            // its own sign-in: no account, or one that is not a separate login
            let others: Vec<String> = engine
                .accounts
                .view()
                .all()
                .into_iter()
                .filter(|a| a.provider == *p && !is_ambient(a))
                .map(|a| a.id.clone())
                .collect();
            client
                .query(
                    &format!(
                        "SELECT a.org_id, a.id FROM ot.agents a WHERE a.state = 'live' AND a.provider = $1
                            AND (a.account IS NULL OR NOT (a.account = ANY($2))) AND {pending}"
                    ),
                    &[p, &others],
                )
                .await
        }
        Waiting::Account(id) => {
            client
                .query(&format!("SELECT a.org_id, a.id FROM ot.agents a WHERE a.state = 'live' AND a.account = $1 AND {pending}"), &[id])
                .await
        }
    };
    drop(client);
    match rows {
        Ok(rows) => {
            for r in rows {
                let agent_id: i64 = r.get(1);
                if skip_agent_id == Some(agent_id) {
                    continue;
                }
                crate::runtime::wake(engine, r.get(0), agent_id);
            }
        }
        Err(e) => tracing::warn!(error = %format!("{e:#}"), "could not wake the agents waiting on an account"),
    }
}

/// One registry row as the account surfaces read it.
#[logged]
pub fn row(a: &AccountInfo, bound: Vec<Value>, now: DateTime<Utc>) -> Value {
    let marks: serde_json::Map<String, Value> = a
        .marks
        .iter()
        // a limit whose time has passed is not a standing: never shown as one
        .filter(|(_, (until, _))| *until > now)
        .map(|(pool, (until, prov))| (pool.clone(), json!({ "until": until.timestamp(), "provenance": prov })))
        .collect();
    let harness = match a.provider.as_str() {
        "openai" => "codex-cli",
        "google" => "antigravity",
        _ => "claude-code",
    };
    json!({
        "id": a.id, "name": a.id, "provider": a.provider, "harness": harness, "label": a.label,
        "credential": if a.is_apikey() { json!({ "kind": "apikey", "token_ref": a.id }) } else { json!({ "kind": a.kind, "path": a.config_dir }) },
        "identity": a.email.as_ref().map(|e| json!({ "email": e })).unwrap_or(json!({})),
        "auth": a.auth, "tint_ordinal": a.tint_ordinal,
        "origin_org": a.origin_org, "ambient": is_ambient(a),
        "mode": if a.is_apikey() { json!("apikey") } else { Value::Null },
        "enabled": a.enabled,
        "standing": { "auth": a.auth, "state": if a.limited(now).is_some() { "limited" } else { "ready" }, "marks": marks },
        "bound": bound,
    })
}

/// Push the registry list to every window (`accounts` app value).
#[logged]
pub fn publish(engine: &Engine) {
    let view = engine.accounts.view();
    let now = Utc::now();
    // every OpenRouter key is a pickable account, alike
    let rows: Vec<Value> = view.all().into_iter().map(|a| row(a, Vec::new(), now)).collect();
    engine.app.set_value("accounts", json!({ "accounts": rows }));
    // the providers payload lists what each registered Muse login offers
    crate::providers::publish(engine);
}

#[cfg(test)]
mod tests {
    use super::next_turn_login;

    /// A level saved now is judged on the login the next turn runs on: an
    /// account change queued behind a running turn (its `primary` aliases the
    /// own login), else the bound account (none: the own login).
    #[test]
    fn effort_is_judged_on_the_next_turn_login() {
        assert_eq!(next_turn_login(Some("muse-1"), Some("muse-2")).as_deref(), Some("muse-2"));
        for alias in ["primary", "default", "muse/primary"] {
            assert_eq!(next_turn_login(Some("muse-1"), Some(alias)), None, "{alias} queued is the own login");
        }
        assert_eq!(next_turn_login(None, Some("muse-2")).as_deref(), Some("muse-2"));
        assert_eq!(next_turn_login(Some("muse-1"), None).as_deref(), Some("muse-1"), "nothing queued: the bound account");
        assert_eq!(next_turn_login(None, None), None);
    }

    #[test]
    fn ambient_dir_google_matches_default_home_and_dot_gemini() {
        let Some(home) = crate::rig::home_dir() else { return };
        let home_str = home.to_string_lossy().to_string();
        assert!(super::ambient_dir("google", Some(&home_str)), "OS home dir is Antigravity's default login");
        let dot_gemini = home.join(".gemini");
        if dot_gemini.is_dir() {
            let dg = dot_gemini.to_string_lossy().to_string();
            assert!(super::ambient_dir("google", Some(&dg)), "~/.gemini is Antigravity's default login");
        }
        let separate = std::env::temp_dir().join(format!("orgtree-google-sep-{}", crate::util::random_hex(4)));
        std::fs::create_dir_all(&separate).unwrap();
        let sep_str = separate.to_string_lossy().to_string();
        assert!(!super::ambient_dir("google", Some(&sep_str)), "separate profile dir is not ambient");
        let _ = std::fs::remove_dir_all(&separate);
    }
}
