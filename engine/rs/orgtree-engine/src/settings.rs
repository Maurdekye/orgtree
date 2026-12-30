//! App-wide settings (App settings > Runtime, provider switches, defaults).
//!
//! Stored as one JSON document in `ot.kv` under `app_settings`. Readers use
//! a lock-free snapshot; writers apply an atomic JSON merge in the database
//! (no application lock) and republish the snapshot from what was written.

use std::sync::Arc;

use anyhow::Result;
use arc_swap::ArcSwap;
use serde_json::{json, Map, Value};

pub const KEY: &str = "app_settings";
pub const DEFAULT_TURN_IDLE_S: u64 = 1800;

#[nolog]
pub fn matches_expected(doc: &Value, expected: &[(String, Value)]) -> bool {
    expected.iter().all(|(path, value)| doc.pointer(path).unwrap_or(&Value::Null) == value)
}

pub struct AppSettings {
    snapshot: ArcSwap<Value>,
}

#[logged]
impl AppSettings {
    pub fn new(initial: Value) -> Self {
        AppSettings { snapshot: ArcSwap::from_pointee(initial) }
    }

    /// Another document, as a save publishes one.
    #[cfg(test)]
    pub(crate) fn publish_for_tests(&self, next: Value) {
        self.snapshot.store(Arc::new(next));
    }

    #[nolog]
    pub fn get(&self) -> Arc<Value> {
        self.snapshot.load_full()
    }

    pub async fn load(client: &tokio_postgres::Client) -> Result<Value> {
        let row = client.query_opt("SELECT value FROM ot.kv WHERE key = $1", &[&KEY]).await?;
        Ok(row.map(|r| r.get::<_, Value>(0)).unwrap_or_else(|| json!({})))
    }

    /// Republish a document changed by a coordinated database operation.
    pub async fn reload(&self, pool: &deadpool_postgres::Pool) -> Result<()> {
        let client = pool.get().await?;
        let next = Self::load(&client).await?;
        self.snapshot.store(Arc::new(next));
        Ok(())
    }

    /// Deep-merge `patch` into the stored document (null removes a key) under
    /// the document's own row lock, and publish the result.
    pub async fn merge(&self, client: &mut tokio_postgres::Client, patch: Value) -> Result<Arc<Value>> {
        Ok(self.merge_if(client, patch, &[]).await?.expect("unconditional settings merge"))
    }

    /// Compare under the same row lock as the merge. Existing writers use no
    /// expectations; background metadata upgrades must not overwrite newer edits.
    pub async fn merge_if(&self, client: &mut tokio_postgres::Client, patch: Value, expected: &[(String, Value)]) -> Result<Option<Arc<Value>>> {
        let tx = client.transaction().await?;
        tx.execute(
            "INSERT INTO ot.kv (key, value) VALUES ($1, '{}'::jsonb) ON CONFLICT (key) DO NOTHING",
            &[&KEY],
        )
        .await?;
        let row = tx.query_one("SELECT value FROM ot.kv WHERE key = $1 FOR UPDATE", &[&KEY]).await?;
        let mut next: Value = row.get(0);
        if !matches_expected(&next, expected) {
            tx.commit().await?;
            self.snapshot.store(Arc::new(next));
            return Ok(None);
        }
        deep_merge(&mut next, &patch);
        tx.execute("UPDATE ot.kv SET value = $2, updated_at = now() WHERE key = $1", &[&KEY, &next])
            .await?;
        tx.commit().await?;
        let arc = Arc::new(next);
        self.snapshot.store(arc.clone());
        Ok(Some(arc))
    }

    /// Merge unless `refuse` says no. It sees the stored document under the
    /// same row lock the merge writes under, so a save that says what it was
    /// based on (`domain/expect.rs`) is compared and written as one step.
    #[nolog]
    pub async fn merge_unless<R>(&self, client: &mut tokio_postgres::Client, patch: Value, refuse: impl FnOnce(&Value) -> Option<R>)
        -> Result<std::result::Result<Arc<Value>, R>> {
        let tx = client.transaction().await?;
        tx.execute(
            "INSERT INTO ot.kv (key, value) VALUES ($1, '{}'::jsonb) ON CONFLICT (key) DO NOTHING",
            &[&KEY],
        )
        .await?;
        let row = tx.query_one("SELECT value FROM ot.kv WHERE key = $1 FOR UPDATE", &[&KEY]).await?;
        let mut next: Value = row.get(0);
        if let Some(refusal) = refuse(&next) {
            tx.commit().await?;
            self.snapshot.store(Arc::new(next));
            return Ok(Err(refusal));
        }
        deep_merge(&mut next, &patch);
        tx.execute("UPDATE ot.kv SET value = $2, updated_at = now() WHERE key = $1", &[&KEY, &next])
            .await?;
        tx.commit().await?;
        let arc = Arc::new(next);
        self.snapshot.store(arc.clone());
        Ok(Ok(arc))
    }

    // ---- typed readers with the documented defaults ----
    /// Separate Antigravity Claude tiers are opt-in; existing installations keep them off.
    pub fn antigravity_claude_enabled(&self) -> bool {
        self.runtime().get("antigravity_claude_enabled").and_then(Value::as_bool).unwrap_or(false)
    }

    /// Global Antigravity transport (`"acp"` default for Gemini seats on
    /// `agy >= 1.5.30` passing handshake, or explicit `"stream-json"`).
    /// Claude-family Antigravity seats stay pinned to `"stream-json"` in
    /// `runtime::agy_acp::effective_transport`.
    #[nolog]
    pub fn antigravity_transport(&self) -> &'static str {
        if self.runtime().get("antigravity_transport").and_then(Value::as_str) == Some("stream-json") {
            "stream-json"
        } else {
            "acp"
        }
    }

    /// Object links wrap only after the user opts in (user 2026-10-27).
    pub fn wrap_object_mentions(&self) -> bool {
        self.runtime().get("wrap_object_mentions").and_then(Value::as_bool).unwrap_or(false)
    }

    /// Message composers share this app-wide choice; old installations send on Enter.
    pub fn enter_key_behavior(&self) -> &'static str {
        if self.runtime().get("enter_key_behavior").and_then(Value::as_str) == Some("newline") {
            "newline"
        } else {
            "send"
        }
    }

    #[nolog]
    fn runtime(&self) -> Value {
        self.get().get("runtime").cloned().unwrap_or_else(|| json!({}))
    }

    /// Verbose logging (App settings › Developer): left unset, off in a
    /// packaged build and on in a development build.
    #[nolog]
    pub fn verbose_logging(&self) -> bool {
        self.runtime().get("verbose_logging").and_then(Value::as_bool).unwrap_or(!crate::trace::RELEASE_BUILD)
    }

    #[nolog]
    pub fn max_concurrent_turns(&self) -> usize {
        self.runtime().get("max_concurrent_turns").and_then(Value::as_u64).filter(|n| *n >= 1).unwrap_or(16) as usize
    }
    #[nolog]
    pub fn turn_timeout_s(&self) -> u64 {
        self.runtime().get("turn_timeout_s").and_then(Value::as_u64).unwrap_or(86_400)
    }
    /// Thirty minutes without activity unless a value is stored; 0 disables the limit.
    #[nolog]
    pub fn turn_idle_s(&self) -> u64 {
        self.runtime().get("turn_idle_s").and_then(Value::as_u64).unwrap_or(DEFAULT_TURN_IDLE_S)
    }
    #[nolog]
    pub fn keep_warm(&self) -> bool {
        self.runtime().get("warming_enabled").and_then(Value::as_bool).unwrap_or(true)
    }
    /// The built-in live engine feed (App settings > Runtime; default ON, USER 2026-11-06 m86783c79bd89).
    #[nolog]
    pub fn live_feed_enabled(&self) -> bool {
        self.runtime().get("live_feed_enabled").and_then(Value::as_bool).unwrap_or(true)
    }
    /// The feed's fixed local port (default 47830).
    #[nolog]
    pub fn live_feed_port(&self) -> u16 {
        self.runtime().get("live_feed_port").and_then(Value::as_u64).filter(|n| (1024..=65535).contains(n)).map(|n| n as u16).unwrap_or(47830)
    }
    /// Wake an agent under a project to arm a fair_queue dog when the user's
    /// mail to the project has nobody to take it (user 2026-10-18 07:47Z;
    /// default on).
    #[nolog]
    pub fn project_listener_wake(&self) -> bool {
        self.runtime().get("project_listener_wake_enabled").and_then(Value::as_bool).unwrap_or(true)
    }
    /// Credit cost bubbling for the USER's own hires and re-hires (App settings > Runtime; default on, USER
    /// 2026-10-22 14:30Z). Agents always bubble, whatever this says; the retired per-org values are never read.
    #[nolog]
    pub fn credit_bubble_hire(&self) -> bool {
        self.runtime().get("credit_bubble_hire_enabled").and_then(Value::as_bool).unwrap_or(true)
    }
    /// The same for the USER's own allocations and model upgrades.
    #[nolog]
    pub fn credit_bubble_alloc(&self) -> bool {
        self.runtime().get("credit_bubble_alloc_enabled").and_then(Value::as_bool).unwrap_or(true)
    }
    /// Take detected secrets out of every export (App settings > Runtime; default off). USER 2026-11-23 10:43Z
    /// m3c072bcdc19a: "strip nothing unless an app setting is ticked ... unticked by default".
    #[nolog]
    pub fn export_strip_secrets(&self) -> bool {
        self.runtime().get("export_strip_secrets").and_then(Value::as_bool).unwrap_or(false)
    }
    /// How the user's own import or duplicate takes spare credits away when the saved grants do not fit: `bottom-up`,
    /// `top-down` or `even` (App settings > Runtime). USER 2026-11-23 20:30Z m2106530cca00: "limits clamped by default
    /// strategy when manually imported / duplicating (default strategy chosen in runtime app settings)"; 20:44Z, S1:
    /// bottom-up unless chosen.
    #[nolog]
    pub fn import_shrink_strategy(&self) -> crate::portable::credits::Shrink {
        self.runtime().get("import_shrink_strategy").and_then(Value::as_str).and_then(crate::portable::credits::Shrink::parse)
            .unwrap_or(crate::portable::credits::Shrink::BottomUp)
    }
    /// Suggest public feedback only through the redacted, user-approved issue procedure.
    #[nolog]
    pub fn suggest_agent_feedback(&self) -> bool {
        self.runtime().get("suggest_agent_feedback_enabled").and_then(Value::as_bool).unwrap_or(true)
    }
    #[nolog]
    pub fn wait_for_mcp_tools(&self) -> bool {
        self.runtime().get("wait_for_mcp_tools_enabled").and_then(Value::as_bool).unwrap_or(false)
    }
    #[nolog]
    pub fn quick_staff_behavior(&self) -> String {
        self.runtime()
            .get("quick_staff_behavior")
            .and_then(Value::as_str)
            .unwrap_or("request")
            .to_string()
    }
    #[nolog]
    pub fn provider_enabled(&self, provider: &str) -> bool {
        self.get().get("providers").and_then(|p| p.get(provider)).and_then(Value::as_bool).unwrap_or(true)
    }
    #[nolog]
    pub fn apikey_fallback(&self, provider: &str) -> bool {
        self.get()
            .get("apikey_fallback")
            .and_then(|p| p.get(provider))
            .and_then(Value::as_bool)
            .unwrap_or(false)
    }
    #[nolog]
    pub fn subscription_inference(&self, provider: &str) -> bool {
        self.get()
            .get("subscription_inference")
            .and_then(|p| p.get(provider))
            .and_then(Value::as_bool)
            .unwrap_or(true)
    }
    #[nolog]
    pub fn defaults(&self) -> Map<String, Value> {
        self.get().get("defaults").and_then(Value::as_object).cloned().unwrap_or_default()
    }
}

/// The default context occupancy above which a known-cold turn first resets
/// the session ("reset a session before a known-cold turn", `auto_cheap_compact.occ`):
/// 25% (user 2026-10-08 22:05Z; 3.x used 50%). It applies wherever neither
/// the agent, the org nor the app defaults name an occupancy.
pub const CHEAP_COMPACT_OCC: f64 = 0.25;

/// Imports happen after schema migrations. Preserve the policy of a legacy
/// org using the old OFF fallback; a null legacy column was omitted by the
/// importer, so it inherits the app value. Org objects replace that value.
#[logged]
pub(crate) fn legacy_cheap_compact(org: &Value, app: &Value) -> Value {
    let policy = if org.is_null() { app } else { org };
    json!({
        "enabled": policy.get("enabled").and_then(Value::as_bool).unwrap_or(false),
        "occ": policy.get("occ").and_then(Value::as_f64).unwrap_or(CHEAP_COMPACT_OCC).clamp(0.05, 0.95),
    })
}

/// 3.x's cheap-compaction setting: only `enabled` (true or false) and `occ`
/// (a fraction of the context window, kept within 5–95%). An org or app
/// write fills what a partial write leaves out from `old` (`merge`); an
/// agent's override keeps only what it names. A write naming neither is a
/// no-op (`None`); a value of the wrong kind is refused.
#[logged]
pub fn cheap_compact(acc: &Value, old: &Value, merge: bool) -> std::result::Result<Option<Value>, String> {
    let Some(a) = acc.as_object() else {
        return Err("auto_cheap_compact is {enabled, occ}".into());
    };
    let enabled = match a.get("enabled") {
        None | Some(Value::Null) => None,
        Some(Value::Bool(b)) => Some(*b),
        Some(_) => return Err("auto_cheap_compact.enabled must be true or false".into()),
    };
    let occ = match a.get("occ") {
        None | Some(Value::Null) => None,
        Some(v) => match v.as_f64() {
            Some(f) => Some(f.clamp(0.05, 0.95)),
            None => return Err("auto_cheap_compact.occ must be a number (a fraction of the context window)".into()),
        },
    };
    if enabled.is_none() && occ.is_none() {
        return Ok(None);
    }
    let mut out = Map::new();
    if merge {
        out.insert("enabled".into(), json!(enabled.or_else(|| old.get("enabled").and_then(Value::as_bool)).unwrap_or(true)));
        let occ = occ.or_else(|| old.get("occ").and_then(Value::as_f64)).unwrap_or(CHEAP_COMPACT_OCC).clamp(0.05, 0.95);
        out.insert("occ".into(), json!(occ));
    } else {
        if let Some(e) = enabled {
            out.insert("enabled".into(), json!(e));
        }
        if let Some(o) = occ {
            out.insert("occ".into(), json!(o));
        }
    }
    Ok(Some(Value::Object(out)))
}

pub fn deep_merge(target: &mut Value, patch: &Value) {
    match (target, patch) {
        (Value::Object(t), Value::Object(p)) => {
            for (k, v) in p {
                if v.is_null() {
                    t.remove(k);
                } else if let Some(existing) = t.get_mut(k) {
                    if existing.is_object() && v.is_object() {
                        deep_merge(existing, v);
                    } else {
                        *existing = v.clone();
                    }
                } else {
                    t.insert(k.clone(), v.clone());
                }
            }
        }
        (t, p) => *t = p.clone(),
    }
}

#[cfg(test)]
mod turn_limit_default_tests {
    use super::*;

    #[test]
    fn turn_limit_silence_defaults_to_thirty_minutes() {
        assert_eq!(AppSettings::new(json!({})).turn_idle_s(), 1800);
        assert_eq!(AppSettings::new(json!({"runtime": {}})).turn_idle_s(), 1800);
    }

    #[test]
    fn turn_limit_silence_preserves_stored_values_and_off() {
        for seconds in [300, 600, 0] {
            let app = AppSettings::new(json!({"runtime": {"turn_idle_s": seconds}}));
            assert_eq!(app.turn_idle_s(), seconds);
        }
    }
}

#[cfg(test)]
mod cheap_default_tests {
    use super::*;
    use crate::feed::groups::effective_settings;

    #[test]
    fn cheap_default_fresh_install_and_new_org_are_on() {
        let app = AppSettings::new(json!({}));
        let fresh = effective_settings(&Value::Null, &app.defaults());
        assert_eq!(fresh["auto_cheap_compact"], json!({"enabled":true,"occ":0.25}));
        assert_eq!(crate::domain::tree::cheap_compact(&json!({}), &fresh), (true, Some(0.25)));
    }

    #[test]
    fn cheap_default_explicit_app_org_and_agent_choices_win() {
        let app = AppSettings::new(json!({"defaults":{"auto_cheap_compact":{"enabled":false,"occ":0.4}}}));
        let org = effective_settings(&json!({}), &app.defaults());
        assert_eq!(crate::domain::tree::cheap_compact(&json!({}), &org), (false, None));
        let template = effective_settings(&json!({"auto_cheap_compact":{"enabled":true,"occ":0.6}}), &app.defaults());
        assert_eq!(crate::domain::tree::cheap_compact(&json!({}), &template), (true, Some(0.6)));
        assert_eq!(crate::domain::tree::cheap_compact(&json!({"auto_cheap_compact":{"enabled":false}}), &template), (false, None));
    }

    #[test]
    fn cheap_default_partial_write_and_raw_fallback_agree() {
        assert_eq!(cheap_compact(&json!({"occ":0.4}), &Value::Null, true).unwrap(), Some(json!({"enabled":true,"occ":0.4})));
        assert_eq!(crate::domain::tree::cheap_compact(&json!({}), &json!({})), (true, Some(0.25)));
    }

    #[test]
    fn cheap_default_legacy_import_preserves_old_effective_choices() {
        for (org, app, want) in [
            (Value::Null, Value::Null, json!({"enabled":false,"occ":0.25})),
            (Value::Null, json!({"enabled":true,"occ":0.55}), json!({"enabled":true,"occ":0.55})),
            (Value::Null, json!({"enabled":false,"occ":0.35}), json!({"enabled":false,"occ":0.35})),
            (json!({"enabled":false,"occ":0.7}), json!({"enabled":true}), json!({"enabled":false,"occ":0.7})),
            (json!({"enabled":true,"occ":0.6}), json!({"enabled":false}), json!({"enabled":true,"occ":0.6})),
            (json!({"occ":0.4}), json!({"enabled":true,"occ":0.8}), json!({"enabled":false,"occ":0.4})),
            (json!({"occ":1.2}), Value::Null, json!({"enabled":false,"occ":0.95})),
        ] {
            assert_eq!(legacy_cheap_compact(&org, &app), want);
        }
    }
}

#[cfg(test)]
mod feedback_tests {
    use super::*;

    #[test]
    fn feedback_defaults_on_and_round_trips_explicit_choices() {
        assert!(AppSettings::new(json!({})).suggest_agent_feedback());
        assert!(AppSettings::new(json!({"runtime": {}})).suggest_agent_feedback());
        let mut stored = json!({"runtime":{"warming_enabled":false},"providers":{"claude":false}});
        for on in [false, true, false] {
            deep_merge(&mut stored, &json!({"runtime":{"suggest_agent_feedback_enabled":on}}));
            let reloaded = AppSettings::new(serde_json::from_str(&serde_json::to_string(&stored).unwrap()).unwrap());
            assert_eq!(reloaded.suggest_agent_feedback(), on);
            assert!(!reloaded.keep_warm());
            assert!(!reloaded.provider_enabled("claude"));
        }
    }
}

#[cfg(test)]
mod antigravity_transport_default_tests {
    use super::*;

    #[test]
    fn antigravity_transport_defaults_to_acp_and_round_trips_explicit_choices() {
        assert_eq!(AppSettings::new(json!({})).antigravity_transport(), "acp");
        assert_eq!(AppSettings::new(json!({"runtime": {}})).antigravity_transport(), "acp");
        assert_eq!(AppSettings::new(json!({"runtime": {"antigravity_transport": ""}})).antigravity_transport(), "acp");
        assert_eq!(AppSettings::new(json!({"runtime": {"antigravity_transport": "unknown"}})).antigravity_transport(), "acp");
        assert_eq!(AppSettings::new(json!({"runtime": {"antigravity_transport": "stream-json"}})).antigravity_transport(), "stream-json");
        assert_eq!(AppSettings::new(json!({"runtime": {"antigravity_transport": "acp"}})).antigravity_transport(), "acp");
    }
}
