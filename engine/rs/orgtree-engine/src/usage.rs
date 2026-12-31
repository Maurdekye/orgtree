//! Usage readouts for the usage window and the header glow: Claude's
//! subscription bars (the OAuth usage endpoint, read with the CLI's own
//! unexpired sign-in — never refreshed here, so the CLI's rotating token is
//! never spent behind its back), Codex rate limits (a short-lived app-server's
//! `account/rateLimits/read`), Antigravity's zero-token `/usage`, Muse Code's
//! own usage observations (dated when Muse observed them), OpenRouter's
//! credit standing, and API-key accounts' metered spend. Every readout is
//! cached in a lock-free map; the peeks read the cache alone.

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use serde_json::{json, Value};

use crate::engine::Engine;
use crate::util::{gist, iso};

pub mod query;
pub mod muse_cache;
pub mod fable_pip;

#[cfg(test)]
mod fable_pip_tests;

#[cfg(test)]
mod claude_wait_tests;

#[cfg(test)]
mod muse_identity_tests;

#[cfg(test)]
pub(crate) mod agy_reading_tests;

const TTL: Duration = Duration::from_secs(30);
const CLAUDE_ATTEMPT_EVERY: Duration = Duration::from_secs(60);
/// USER 2026-11-09 m5e200b615c8d: a failed Claude usage read waits "around 1-2m at most"
/// (was 15 min). A longer provider Retry-After is still honoured (`claude_result`).
const CLAUDE_BACKOFF_MAX: Duration = Duration::from_secs(2 * 60);

/// The floor between two attempts at one Claude login: a minute, except where
/// a rig proof lowered it (`crate::rig::claude_attempt_floor`).
#[nolog]
fn claude_attempt_every() -> Duration {
    crate::rig::claude_attempt_floor().unwrap_or(CLAUDE_ATTEMPT_EVERY)
}

#[nolog]
fn claude_backoff(streak: u32) -> Duration {
    claude_attempt_every().saturating_mul(1 << streak.saturating_sub(1).min(4))
        .min(CLAUDE_BACKOFF_MAX)
}
/// a peek older than this is no claim about now
const PEEK_MAX: Duration = Duration::from_secs(900);
const USAGE_URL: &str = "https://api.anthropic.com/api/oauth/usage";
const USER_AGENT: &str = concat!("orgtree-engine/", env!("CARGO_PKG_VERSION"));
const NOT_YET: &str = "usage unavailable; start a turn on this account to see usage";
/// The `provider` a host lane's readout carries: 3.x's display names
/// (codex_limits.py / antigravity_limits.py), not the provider ids.
pub const CODEX_NAME: &str = "Codex";
pub const AGY_NAME: &str = "Antigravity";
pub const MUSE_NAME: &str = "Muse";

#[cfg(test)]
mod continuation_auth_tests {
    use super::*;

    #[test]
    fn cached_auth_is_tristate_and_expires_at_boundary() {
        let usage = Usage::default();
        let key = codex_key(None);
        assert_eq!(usage.cached_reauth_required(&key), None);
        for (data, expected) in [
            (json!({"available":true}), Some(false)),
            (json!({"reauth_required":false}), Some(false)),
            (json!({"reauth_required":true}), Some(true)),
            (json!({"reauth_required":false,"reauth_evidence":"not_connected"}), Some(true)),
        ] {
            usage.put(&key, &data);
            assert_eq!(usage.cached_reauth_required(&key), expected);
        }
        usage.auth.pin().insert(key.clone(), AuthEvidence { at: Instant::now() - PEEK_MAX, required: Some(true) });
        assert_eq!(usage.cached_reauth_required(&key), None);
        usage.auth.pin().insert(key.clone(), AuthEvidence { at: Instant::now() - (PEEK_MAX - Duration::from_secs(1)), required: Some(true) });
        assert_eq!(usage.cached_reauth_required(&key), Some(true));
    }

    #[test]
    fn claude_recent_good_then_negative_auth() {
        let usage = Usage::default();
        let key = claude_key(None);
        usage.claude_result(&key, json!({"available":true,"limits":[{"percent":10}]}));
        let at = usage.cache.pin().get(&key).unwrap().at;
        let result = usage.claude_result(&key, json!({"available":false,
            "error":"rejected","reauth_required":true,"reauth_evidence":"measured_403"}));
        assert_eq!(result["limits"][0]["percent"], 10);
        assert_eq!(usage.cached_reauth_required(&key), Some(true));
        assert_eq!(usage.cache.pin().get(&key).unwrap().at, at);
    }

    #[test]
    fn claude_failure_keeps_bar_age_and_records_recent_auth() {
        let usage = Usage::default();
        let key = claude_key(None);
        usage.claude_result(&key, json!({"available":true,"observed_at":"2001-01-01T00:00:00Z",
            "limits":[{"kind":"session","percent":10}]}));
        assert_eq!(usage.cached_reauth_required(&key), Some(false));
        let old = Instant::now() - (PEEK_MAX + Duration::from_secs(1));
        usage.cache.pin().insert(key.clone(), Cached { at: old,
            data: usage.fresh(&key, Duration::MAX).unwrap() });
        let result = usage.claude_result(&key, json!({"available":false,
            "reauth_required":true,"reauth_evidence":"measured_403"}));
        assert_eq!(result["reauth_required"], true);
        assert_eq!(result["observed_at"], "2001-01-01T00:00:00Z");
        assert_eq!(usage.cache.pin().get(&key).unwrap().at, old);
        assert_eq!(usage.peek(&key, "claude")["available"], false);
        assert_eq!(usage.cached_reauth_required(&key), Some(true));
        let auth_at = usage.auth.pin().get(&key).unwrap().at;
        // Neither a transient failure nor replaying last-good during cooldown
        // asserts a fresh successful authentication or refreshes the bars.
        usage.claude_result(&key, json!({"available":false,"error":"transient"}));
        usage.claude_cooldown(&key, Instant::now() + Duration::from_secs(30));
        assert_eq!(usage.auth.pin().get(&key).unwrap().at, auth_at);
        assert_eq!(usage.cached_reauth_required(&key), Some(true));
        assert_eq!(usage.cache.pin().get(&key).unwrap().at, old);
        usage.claude_result(&key, json!({"available":true,"limits":[]}));
        assert_eq!(usage.cached_reauth_required(&key), Some(false));
        assert!(usage.cache.pin().get(&key).unwrap().at > old);
    }

    #[test]
    fn physical_auth_uses_latest_genuine_fresh_observation() {
        let usage = Usage::default();
        let keys = [claude_key(None), claude_key(Some("synthetic-native-home"))];
        let aggregate = || usage.cached_reauth_required_across(keys.iter().map(String::as_str));
        assert_eq!(aggregate(), None);
        for (bad, good) in [(0, 1), (1, 0)] {
            usage.claude_result(&keys[bad], json!({"available":false,"reauth_required":true}));
            usage.claude_result(&keys[good], json!({"available":true,"limits":[]}));
            assert_eq!(aggregate(), Some(false));
            usage.claude_result(&keys[bad], json!({"available":false,"reauth_required":true}));
            assert_eq!(aggregate(), Some(true));
            let auth_at = usage.auth.pin().get(&keys[bad]).unwrap().at;
            usage.claude_result(&keys[good], json!({"available":false,"error":"transient"}));
            usage.claude_cooldown(&keys[good], Instant::now() + Duration::from_secs(30));
            usage.record_auth(&keys[good], &json!({"available":true,"error":"retained bars"}));
            assert_eq!(aggregate(), Some(true));
            assert_eq!(usage.auth.pin().get(&keys[bad]).unwrap().at, auth_at);
            usage.auth.pin().insert(keys[good].clone(), AuthEvidence { at: Instant::now() - PEEK_MAX, required: Some(false) });
            assert_eq!(aggregate(), Some(true));
            usage.auth.pin().insert(keys[good].clone(), AuthEvidence { at: Instant::now(), required: None });
            assert_eq!(aggregate(), Some(true));
        }
    }
}

/// Antigravity has one native sign-in. Only its model family's windows apply.
/// Missing/stale readings remain unknown; an observed unexpired full window refuses.
#[logged]
pub fn antigravity_limit(engine: &Engine, tier: &str) -> Option<String> {
    use crate::providers::catalog;
    if engine.catalog.provider_of(tier) != catalog::GOOGLE {
        return None;
    }
    let pool = engine.catalog.antigravity_pool(tier);
    let own = engine.catalog.antigravity_own_bucket(tier).map(|m| format!(" and its own {m} windows")).unwrap_or_default();
    let data = engine.usage.peek("agy", catalog::GOOGLE);
    let limits = data["limits"].as_array()?;
    limits.iter().find(|l| {
        agy_spends_in(&engine.catalog, tier, l["group"].as_str().unwrap_or(""))
            && l["percent"].as_f64().is_some_and(|p| p >= 100.0)
            && !l["resets_at"].as_str().and_then(|s| DateTime::parse_from_rfc3339(s).ok())
                .is_some_and(|t| t <= Utc::now())
    }).map(|l| format!("Antigravity {} is exhausted until {}; this tier spends the {pool} windows{own}",
        l["group"].as_str().unwrap_or("usage"), l["resets_at"].as_str().unwrap_or("the provider resets it")))
}

/// Whether `tier` spends one Antigravity window: its pool's five-hour and
/// weekly windows, and its own model's bucket (Argon's weekly, coordinator
/// 2026-10-27 m878126ccd5ef: "Argon's own weekly bucket must count toward
/// Argon's limit"). Another model's bucket never applies.
#[nolog]
fn agy_spends_in(cat: &crate::providers::catalog::Catalog, tier: &str, group: &str) -> bool {
    let pool = cat.antigravity_pool(tier);
    group == format!("{pool}-5h") || group == format!("{pool}-weekly")
        || cat.antigravity_own_bucket(tier).is_some_and(|own| group.split('-').any(|part| part == own))
}

// ------------------------------------------------------------ the 100% rule

/// The cached reading of one login (never a fetch): `None` is the
/// provider's own sign-in, a row its folder's; an API key has none.
#[nolog]
/// The usage cache key of an Antigravity login, the same physical-login rule as `agy_auth::login_of` and
/// `antigravity_account`: a registered profile with its own folder reads `agy:<id>`; the user's own sign-in
/// (no account, an ambient row, or a row without a folder) reads `agy`. The one rule for admission, the usage
/// board and orgtree_usage, so a profile never shows google/primary's windows (report 2026-12-18 m14e209f8eca2).
#[nolog]
pub fn agy_key(account: Option<&crate::accounts::AccountInfo>) -> String {
    account.filter(|a| !a.ambient)
        .filter(|a| a.config_dir.as_deref().is_some_and(|d| !d.trim().is_empty()))
        .map(|a| format!("agy:{}", a.id)).unwrap_or_else(|| "agy".to_owned())
}

fn reading_of(engine: &Engine, provider: &str, account: Option<&crate::accounts::AccountInfo>) -> Option<Value> {
    use crate::providers::catalog;
    // an OpenRouter key's reading is its credit standing, by its id (`None`
    // is the first key, the one an unbound seat bills)
    if provider == catalog::OPENROUTER {
        let id = match account.filter(|a| a.provider == catalog::OPENROUTER) {
            Some(a) => a.id.clone(),
            None => crate::openrouter::first_key(engine)?,
        };
        return engine.usage.fresh(&id, PEEK_MAX).filter(|v| v["available"].as_bool().unwrap_or(false));
    }
    if account.is_some_and(|a| a.is_apikey()) {
        return None;
    }
    let folder = account.and_then(|a| a.config_dir.as_deref());
    let key = match provider {
        catalog::CLAUDE => claude_key(folder),
        catalog::OPENAI => codex_key(folder),
        // Match agy_auth::login_of and antigravity_account: a profile's
        // admission/balancing evidence belongs to its id, never Primary.
        catalog::GOOGLE => agy_key(account),
        catalog::MUSE => muse_key(folder),
        _ => return None,
    };
    engine.usage.fresh(&key, PEEK_MAX).filter(|v| v["available"].as_bool().unwrap_or(false))
}

/// Safe cached reset evidence for the login that actually served this turn.
/// A missing/mismatched registered id never falls back to the native login.
#[nolog]
pub(crate) fn freeze_reading(engine: &Engine, provider: &str, account_id: Option<&str>) -> Option<Value> {
    let view = engine.accounts.view();
    let account = match account_id {
        Some(id) => Some(view.get(id).filter(|a| a.provider == provider && !a.is_apikey())?),
        None => None,
    };
    freeze_cached(&engine.usage, provider, account)
}

#[nolog]
fn freeze_cached(usage: &Usage, provider: &str, account: Option<&crate::accounts::AccountInfo>) -> Option<Value> {
    use crate::providers::catalog;
    let folder = account.and_then(|a| a.config_dir.as_deref());
    let key = match provider {
        catalog::CLAUDE => claude_key(folder),
        catalog::OPENAI => codex_key(folder),
        // Same physical-login rule as agy_auth::login_of and
        // antigravity_account: ambient/missing-folder rows use Primary.
        catalog::GOOGLE => agy_key(account),
        catalog::MUSE => muse_key(folder),
        _ => return None,
    };
    let reading = usage.fresh(&key, PEEK_MAX)?;
    Some(json!({"available":reading["available"], "error":reading["error"],
        "reauth_required":reading["reauth_required"], "observed_at":reading["observed_at"], "limits":reading["limits"]}))
}

/// Whether `tier` spends this reading window (the user's rule, 2026-09-12):
/// Claude: the session and the standard weekly window for every tier, and a
/// model-scoped weekly window only for the model it names (so fable needs
/// both weekly windows and the lower tiers ignore Fable's). Mythos spends a
/// window that names Mythos and also Fable's: Mythos 5.2 is the same model as
/// Fable 5.2, and which window it draws on is not measured (no login here has
/// it), so the careful reading holds until one shows real readings (USER
/// 2026-11-19 m434ffd1cf05f, question 2); Codex: the plan
/// pool (its unnamed windows, 3.x `codex_route.pool_of_window`); Antigravity:
/// the tier's model group; Muse: only windows observed while the tier's own
/// model ran (Muse reports one window set per login and does not say which
/// models share it, so another model's reading is no evidence for this one;
/// user ruling 2026-10-12: never assume Wonder and Wonder Full share a pool).
#[nolog]
pub(crate) fn spends_in(cat: &crate::providers::catalog::Catalog, provider: &str, tier: &str, w: &Value) -> bool {
    use crate::providers::catalog;
    match provider {
        catalog::CLAUDE => match w["kind"].as_str().unwrap_or("") {
            "session" | "weekly_all" => true,
            "weekly_scoped" => w["model"].as_str().is_some_and(|m| {
                let named = m.to_lowercase();
                named.contains(&tier.to_lowercase()) || (tier == "mythos" && named.contains("fable"))
            }),
            _ => false,
        },
        catalog::OPENAI => w["model"].as_str().map(str::trim).unwrap_or("").is_empty(),
        catalog::GOOGLE => w["group"].as_str().is_some_and(|g| agy_spends_in(cat, tier, g)),
        // every OpenRouter tier spends its key's one credit row
        catalog::OPENROUTER => w["group"] == "credits",
        catalog::MUSE => w["observed_model"].as_str().is_some_and(|m| cat.runs_model(tier, m)),
        _ => false,
    }
}

#[cfg(test)]
#[nolog]
pub(crate) fn spends(provider: &str, tier: &str, w: &Value) -> bool {
    spends_in(crate::providers::catalog::shipped(), provider, tier, w)
}

/// Structured details of why a login is currently at a usage limit for a tier.
/// `account` is always an account ID (`openai-1`, `openai/primary`), never an email.
#[derive(Clone, Debug, PartialEq)]
pub struct LimitDetail {
    pub account: String,
    pub window: Option<String>,
    pub percent: Option<f64>,
    pub resets_at: Option<String>,
    pub source: &'static str,
    pub detail: Option<String>,
}

#[nolog]
impl LimitDetail {
    pub fn reset_ts(&self) -> Option<DateTime<Utc>> {
        self.resets_at.as_deref().and_then(crate::util::parse_ts)
    }

    pub fn to_json(&self) -> Value {
        let mut out = json!({
            "account": self.account,
            "window": self.window,
            "percent": self.percent,
            "resets_at": self.resets_at,
            "source": self.source,
        });
        if let Some(d) = &self.detail {
            out["detail"] = json!(d);
        }
        out
    }

    pub fn summary(&self) -> String {
        if let Some(d) = &self.detail {
            return format!("{}: {d}", self.account);
        }
        let when = self.resets_at.as_deref().unwrap_or("at an unreported time");
        match (&self.window, self.percent) {
            (Some(w), Some(p)) => format!("{} is at {}% on {w} (resets {when})", self.account, p.round() as i64),
            (None, Some(p)) => format!("{} is at {}% (resets {when})", self.account, p.round() as i64),
            (Some(w), None) => format!("{} is at its {w} limit (resets {when})", self.account),
            (None, None) => format!("{} is at its usage limit (resets {when})", self.account),
        }
    }
}

/// Parsed extra-usage credits carried by a provider reading (unlimited or finite balance > 0).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct CreditsInfo {
    pub unlimited: bool,
    pub balance: Option<f64>,
    pub unit: String,
}

#[nolog]
pub(crate) fn parse_credits(v: &Value) -> Option<CreditsInfo> {
    let c = &v["credits"];
    if !c.is_object() {
        return None;
    }
    if c["has_credits"].as_bool() == Some(false) || c["hasCredits"].as_bool() == Some(false) {
        return None;
    }
    let unlimited = c["unlimited"].as_bool() == Some(true);
    let balance = c["balance"]
        .as_f64()
        .or_else(|| c["balance"].as_str().and_then(|s| s.parse::<f64>().ok()))
        .filter(|b| b.is_finite());
    if !unlimited && !balance.is_some_and(|b| b > 0.0) {
        return None;
    }
    let unit = c["unit"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.chars().take(32).collect::<String>())
        .unwrap_or_else(|| "credits".into());
    Some(CreditsInfo {
        unlimited,
        balance: if unlimited { balance } else { balance.filter(|b| *b > 0.0) },
        unit,
    })
}

/// Parsed Claude subscription extra-usage block (`enabled`, spent amount, monthly limit,
/// utilization percent, currency, optional reset). Display-only: never alters Claude placement,
/// `at_limit`, `has_room`, or freeze/thaw rules.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ExtraUsageInfo {
    pub enabled: bool,
    pub used: Option<f64>,
    pub monthly_limit: Option<f64>,
    pub utilization: Option<f64>,
    pub currency: String,
    pub resets_at: Option<String>,
}

impl ExtraUsageInfo {
    #[nolog]
    pub(crate) fn to_json(&self) -> Value {
        json!({
            "enabled": self.enabled,
            "used": self.used,
            "monthly_limit": self.monthly_limit,
            "utilization": self.utilization,
            "currency": self.currency,
            "resets_at": self.resets_at,
        })
    }
}

/// Parse an Anthropic money object `{amount_minor, currency, exponent}` into major currency units.
#[nolog]
fn parse_money(v: &Value) -> Option<(f64, String)> {
    if !v.is_object() {
        return None;
    }
    let minor = v["amount_minor"].as_f64().filter(|n| n.is_finite())?;
    let exp = v["exponent"].as_u64().filter(|&e| e <= 6)?;
    let currency = v["currency"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())?
        .chars()
        .take(16)
        .collect::<String>()
        .to_uppercase();
    let amount = minor / 10_f64.powi(exp as i32);
    amount.is_finite().then_some((amount, currency))
}

#[nolog]
fn parse_currency(v: &Value) -> Option<String> {
    v.as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.chars().take(16).collect::<String>().to_uppercase())
}

/// Parse a Claude `extra_usage` object (either the raw Anthropic `/api/oauth/usage` cents shape
/// `{is_enabled, used_credits, monthly_limit, utilization}` or the normalized cached shape
/// `{enabled, used, monthly_limit, utilization, currency, resets_at}`).
#[nolog]
fn parse_extra_usage_block(eu: &Value) -> Option<ExtraUsageInfo> {
    if !eu.is_object() {
        return None;
    }
    let raw_cents = eu.get("is_enabled").is_some() || eu.get("used_credits").is_some();
    let enabled = eu["is_enabled"].as_bool().or_else(|| eu["enabled"].as_bool())?;
    let mut currency = parse_currency(&eu["currency"]);
    if !enabled {
        return Some(ExtraUsageInfo {
            enabled: false,
            used: None,
            monthly_limit: None,
            utilization: None,
            currency: currency.unwrap_or_else(|| "USD".into()),
            resets_at: None,
        });
    }
    let used = if let Some((a, c)) = parse_money(&eu["used_credits"]).or_else(|| parse_money(&eu["used"])) {
        if currency.is_none() {
            currency = Some(c);
        }
        (a >= 0.0).then_some(a)
    } else if raw_cents {
        eu["used_credits"]
            .as_f64()
            .filter(|n| n.is_finite() && *n >= 0.0)
            .map(|c| c / 100.0)
    } else {
        eu["used"].as_f64().filter(|n| n.is_finite() && *n >= 0.0)
    };
    let monthly_limit = if let Some((a, c)) = parse_money(&eu["monthly_limit"])
        .or_else(|| parse_money(&eu["limit"]))
        .or_else(|| parse_money(&eu["cap"]))
    {
        if currency.is_none() {
            currency = Some(c);
        }
        (a > 0.0).then_some(a)
    } else if raw_cents {
        eu["monthly_limit"]
            .as_f64()
            .filter(|n| n.is_finite() && *n > 0.0)
            .map(|c| c / 100.0)
    } else {
        eu["monthly_limit"]
            .as_f64()
            .filter(|n| n.is_finite() && *n > 0.0)
    };
    let utilization = eu["utilization"]
        .as_f64()
        .or_else(|| eu["percent"].as_f64())
        .filter(|p| p.is_finite() && *p >= 0.0)
        .or_else(|| match (used, monthly_limit) {
            (Some(u), Some(l)) if l > 0.0 => Some((u / l) * 100.0),
            _ => None,
        });
    let resets_at = eu["resets_at"]
        .as_str()
        .and_then(crate::util::parse_ts)
        .map(iso);
    Some(ExtraUsageInfo {
        enabled: true,
        used,
        monthly_limit,
        utilization,
        currency: currency.unwrap_or_else(|| "USD".into()),
        resets_at,
    })
}

/// Parse the modern Claude `/api/oauth/usage` `spend` object (`enabled`, `used`, `limit`/`cap`,
/// `percent`, optional `resets_at`). Requires boolean `enabled` so API-key metering `spend` rows
/// never match.
#[nolog]
fn parse_claude_spend_extra_usage(spend: &Value) -> Option<ExtraUsageInfo> {
    if !spend.is_object() {
        return None;
    }
    let enabled = spend["enabled"].as_bool()?;
    let mut currency = parse_currency(&spend["currency"]);
    if !enabled {
        if let Some((_, c)) = parse_money(&spend["used"])
            .or_else(|| parse_money(&spend["limit"]))
            .or_else(|| parse_money(&spend["cap"]))
        {
            if currency.is_none() {
                currency = Some(c);
            }
        }
        return Some(ExtraUsageInfo {
            enabled: false,
            used: None,
            monthly_limit: None,
            utilization: None,
            currency: currency.unwrap_or_else(|| "USD".into()),
            resets_at: None,
        });
    }
    let used = if let Some((a, c)) = parse_money(&spend["used"]) {
        if currency.is_none() {
            currency = Some(c);
        }
        (a >= 0.0).then_some(a)
    } else {
        spend["used"].as_f64().filter(|n| n.is_finite() && *n >= 0.0)
    };
    let monthly_limit = if let Some((a, c)) = parse_money(&spend["limit"]).or_else(|| parse_money(&spend["cap"])) {
        if currency.is_none() {
            currency = Some(c);
        }
        (a > 0.0).then_some(a)
    } else {
        spend["limit"]
            .as_f64()
            .or_else(|| spend["cap"].as_f64())
            .filter(|n| n.is_finite() && *n > 0.0)
    };
    let utilization = spend["percent"]
        .as_f64()
        .or_else(|| spend["utilization"].as_f64())
        .filter(|p| p.is_finite() && *p >= 0.0)
        .or_else(|| match (used, monthly_limit) {
            (Some(u), Some(l)) if l > 0.0 => Some((u / l) * 100.0),
            _ => None,
        });
    let resets_at = spend["resets_at"]
        .as_str()
        .and_then(crate::util::parse_ts)
        .map(iso);
    Some(ExtraUsageInfo {
        enabled: true,
        used,
        monthly_limit,
        utilization,
        currency: currency.unwrap_or_else(|| "USD".into()),
        resets_at,
    })
}

/// Extract Claude prepaid usage credits from `/api/oauth/usage` `spend.balance`
/// (supporting both the measured `{amount_minor, currency, exponent}` money object
/// and a plain positive float).
#[nolog]
fn claude_credits(raw: &Value) -> Option<Value> {
    let bal = raw.pointer("/spend/balance")?;
    if let Some((amount, currency)) = parse_money(bal) {
        if amount > 0.0 {
            return Some(json!({ "balance": amount, "unit": currency, "unlimited": false }));
        }
        return None;
    }
    let amount = bal.as_f64().filter(|b| b.is_finite() && *b > 0.0)?;
    let unit = raw
        .pointer("/spend/currency")
        .and_then(parse_currency)
        .unwrap_or_else(|| "USD".into());
    Some(json!({ "balance": amount, "unit": unit, "unlimited": false }))
}

/// Extract Claude subscription extra usage from `/api/oauth/usage` (`extra_usage` or `spend`).
#[nolog]
fn claude_extra_usage(raw: &Value) -> Option<Value> {
    parse_extra_usage_block(&raw["extra_usage"])
        .or_else(|| parse_claude_spend_extra_usage(&raw["spend"]))
        .map(|info| info.to_json())
}

/// Read the cached `extra_usage` block on a usage reading (used by the turn board and `orgtree_usage`).
#[nolog]
pub(crate) fn parse_extra_usage(v: &Value) -> Option<ExtraUsageInfo> {
    parse_extra_usage_block(&v["extra_usage"])
}

/// Whether an OpenAI/Codex usage reading carries extra credits (unlimited or balance > 0).
/// Under the 2026-12-08 implementation decision, extra credits count as room even while
/// the 7-day plan bar reads 100% (no warning, preferred for placement, thaws frozen seats).
#[nolog]
pub(crate) fn openai_has_credits(provider: &str, v: &Value) -> bool {
    provider == crate::providers::catalog::OPENAI && parse_credits(v).is_some()
}

/// Whether a registered non-API-key account is currently marked signed out in the registry.
#[nolog]
pub(crate) fn account_signed_out(account: Option<&crate::accounts::AccountInfo>) -> bool {
    account.is_some_and(|a| {
        !a.is_apikey() && matches!(a.auth.as_str(), "signed_out" | "unauthenticated")
    })
}

/// Whether a usage lane's registered account (or native ambient alias) is signed out in the registry.
#[nolog]
pub(crate) fn lane_account_signed_out(
    engine: &Engine,
    provider: &str,
    account: Option<&crate::accounts::AccountInfo>,
) -> bool {
    if account.is_some_and(crate::accounts::AccountInfo::is_apikey)
        || !matches!(provider, "claude" | "openai" | "google" | "muse")
    {
        return false;
    }
    if account_signed_out(account) {
        return true;
    }
    account.is_none_or(|a| a.ambient)
        && engine
            .accounts
            .view()
            .all()
            .into_iter()
            .any(|a| a.provider == provider && crate::accounts::is_ambient(a) && account_signed_out(Some(a)))
}

/// Recent cached sign-out evidence for one usage lane, reconciling physical
/// aliases of a native sign-in (matching `continuation.rs` and `tools/usage.rs`).
#[nolog]
pub(crate) fn lane_reauth_required(
    engine: &Engine,
    provider: &str,
    key: &str,
    account: Option<&crate::accounts::AccountInfo>,
) -> Option<bool> {
    if account.is_some_and(crate::accounts::AccountInfo::is_apikey)
        || !matches!(provider, "claude" | "openai" | "google" | "muse")
    {
        return None;
    }
    let mut keys = vec![key.to_string()];
    if account.is_none_or(|a| a.ambient) {
        let key_for = |folder| match provider {
            "claude" => claude_key(folder),
            "openai" => codex_key(folder),
            "muse" => muse_key(folder),
            _ => "agy".to_string(),
        };
        keys.push(key_for(None));
        // Match the checked continuation physical-login contract. Registry
        // visibility does not make an alias of this login a separate sign-in;
        // only the aggregate boolean is consumed, never hidden row metadata.
        let view = engine.accounts.view();
        keys.extend(
            view.all()
                .into_iter()
                .filter(|a| {
                    a.provider == provider
                        && !a.is_apikey()
                        && (a.ambient || a.config_dir.is_none())
                })
                .map(|a| key_for(a.config_dir.as_deref())),
        );
    }
    engine
        .usage
        .cached_reauth_required_across(keys.iter().map(String::as_str))
}

/// Measurement freshness (`"fresh"`, `"stale"`, `"unknown"`) and formatted
/// `[PROVIDER USAGE]` Observed column for a cached reading.
///
/// Mirrors `usage::query::reading_selected`: a valid non-future provider
/// `observed_at` takes precedence over cache insertion age, while an
/// explicitly invalid or future `observed_at` stays `"unknown"` (`- (unknown)`)
/// rather than falling back to cache insertion time.
#[nolog]
fn board_observation(c: &Cached, now: DateTime<Utc>) -> (&'static str, String) {
    let cached_at = now - chrono::Duration::from_std(c.at.elapsed()).unwrap_or_default();
    let observed = match c.data.get("observed_at") {
        Some(v) => v
            .as_str()
            .and_then(crate::util::parse_ts)
            .filter(|t| *t <= now),
        None => Some(cached_at),
    };
    match observed {
        Some(t) => {
            let age = now - t;
            let freshness = if age < chrono::Duration::seconds(BOARD_FRESH.as_secs() as i64) {
                "fresh"
            } else {
                "stale"
            };
            (
                freshness,
                format!("{} ({}, {freshness})", iso(t), countdown(age.num_seconds())),
            )
        }
        None => ("unknown", "- (unknown)".into()),
    }
}

/// 3.x `account_fallback.exhausted`: positive evidence that this login cannot
/// run `tier` now, a window the tier spends reading 100% (why, for the
/// refusal). Silence is never evidence: no reading, a failed one, or a
/// percent it cannot read. A passed reset does not free a full window
/// (staleness weakens evidence, never frees). OpenAI extra credits count as room.
#[nolog]
pub fn at_limit(engine: &Engine, account: Option<&crate::accounts::AccountInfo>, tier: &str) -> Option<String> {
    let provider = engine.catalog.provider_of(tier);
    let v = reading_of(engine, provider, account)?;
    if openai_has_credits(provider, &v) {
        return None;
    }
    v["limits"].as_array()?.iter().filter(|w| spends_in(&engine.catalog, provider, tier, w)).find_map(|w| spent_window(provider, w))
}

/// Structured limit warning for one login (cached usage bar >= 100% or unexpired capacity mark).
/// Returns `None` if the login is not known to be at a limit for `tier` (or has OpenAI extra credits).
#[nolog]
pub fn account_limit_detail(
    engine: &Engine,
    account: Option<&crate::accounts::AccountInfo>,
    tier: &str,
    now: DateTime<Utc>,
) -> Option<LimitDetail> {
    let provider = engine.catalog.provider_of(tier);
    let acct_id = account
        .map(|a| a.id.clone())
        .unwrap_or_else(|| crate::org_accounts::primary(provider));
    let mark_until = account.and_then(|a| a.limited_for_in(&engine.catalog, tier, now));
    let mut from_usage: Option<LimitDetail> = reading_of(engine, provider, account).and_then(|v| {
        if openai_has_credits(provider, &v) {
            return None;
        }
        let limits = v["limits"].as_array()?;
        let mut best: Option<(Option<DateTime<Utc>>, LimitDetail)> = None;
        for w in limits.iter().filter(|w| spends_in(&engine.catalog, provider, tier, w)) {
            let detail = if provider == crate::providers::catalog::OPENROUTER && w["is_active"] == json!(true) {
                Some(LimitDetail {
                    account: acct_id.clone(),
                    window: Some("credits".to_string()),
                    percent: w["percent"].as_f64().filter(|p| p.is_finite()),
                    resets_at: w["resets_at"].as_str().map(str::to_string),
                    source: "usage",
                    detail: w["label"].as_str().map(str::to_string),
                })
            } else if let Some(p) = w["percent"].as_f64().filter(|p| p.is_finite() && *p >= 100.0) {
                let window = w["label"]
                    .as_str()
                    .or(w["group"].as_str())
                    .or(w["kind"].as_str())
                    .map(str::to_string);
                Some(LimitDetail {
                    account: acct_id.clone(),
                    window,
                    percent: Some(p),
                    resets_at: w["resets_at"].as_str().map(str::to_string),
                    source: "usage",
                    detail: None,
                })
            } else {
                None
            };
            if let Some(d) = detail {
                let ts = d.reset_ts();
                let replace = match &best {
                    None => true,
                    Some((prev_ts, _)) => match (prev_ts, ts) {
                        (None, Some(_)) => true,
                        (Some(a), Some(b)) => b > *a,
                        _ => false,
                    },
                };
                if replace {
                    best = Some((ts, d));
                }
            }
        }
        best.map(|(_, d)| d)
    });
    if let Some(ref mut d) = from_usage {
        if let Some(until) = mark_until {
            if d.reset_ts().is_none_or(|t| t <= now) {
                d.resets_at = Some(iso(until));
            }
        }
        return from_usage;
    }
    mark_until.map(|until| LimitDetail {
        account: acct_id,
        window: None,
        percent: None,
        resets_at: Some(iso(until)),
        source: "mark",
        detail: None,
    })
}

/// Whether a fresh provider usage reading proves room for `tier` (used to thaw limit-frozen seats).
/// Unlike cached `has_room`, a fresh 0% reset window may omit `resets_at` and still prove room.
#[nolog]
pub(crate) fn fresh_reading_has_room_in(cat: &crate::providers::catalog::Catalog, provider: &str, tier: &str, value: &Value) -> bool {
    use crate::providers::catalog;
    if value["available"] != true || !value["error"].is_null() || value["reauth_required"] == true {
        return false;
    }
    if openai_has_credits(provider, value) {
        return true;
    }
    let Some(limits) = value["limits"].as_array() else { return false };
    let spent: Vec<&Value> = limits
        .iter()
        .filter(|w| spends_in(cat, provider, tier, w) || (provider == catalog::MUSE && w["observed_model"].is_null()))
        .collect();
    let needed: &[&str] = match (provider, tier) {
        (catalog::CLAUDE, "fable") => &["session", "weekly_all", "weekly_scoped"],
        (catalog::CLAUDE, _) => &["session", "weekly_all"],
        (catalog::OPENAI, _) => &["weekly_all"],
        (catalog::MUSE, _) => &["session", "weekly_all"],
        _ => &[],
    };
    if spent.is_empty() || needed.iter().any(|k| !spent.iter().any(|w| w["kind"].as_str() == Some(*k))) {
        return false;
    }
    if provider == catalog::OPENROUTER {
        return spent.iter().all(|w| {
            !w["is_active"].as_bool().unwrap_or(false)
                && w["percent"].as_f64().is_none_or(|p| p.is_finite() && p < 100.0)
        });
    }
    spent.iter().all(|w| {
        w["percent"].as_f64().is_some_and(|p| p.is_finite() && (0.0..100.0).contains(&p))
            && !w["is_active"].as_bool().unwrap_or(false)
    })
}

#[cfg(test)]
#[nolog]
pub(crate) fn fresh_reading_has_room(provider: &str, tier: &str, value: &Value) -> bool {
    fresh_reading_has_room_in(crate::providers::catalog::shipped(), provider, tier, value)
}

/// Why one usage row `at_limit` read is spent, or None.
#[nolog]
fn spent_window(provider: &str, w: &Value) -> Option<String> {
    // an OpenRouter key's credit row says itself when it is spent
    // (`is_active`): a capped key whose account balance is at zero reads
    // under 100% of its cap, and a prepaid balance at zero has no percent
    if provider == crate::providers::catalog::OPENROUTER && w["is_active"] == json!(true) {
        return Some(format!("its latest reading shows {}", w["label"].as_str().unwrap_or("its credit spent")));
    }
    let p = w["percent"].as_f64().filter(|p| p.is_finite() && *p >= 100.0)?;
    let window = w["label"].as_str().or(w["kind"].as_str()).unwrap_or("usage");
    Some(format!("its latest reading shows the {window} window at {}% (resets {})", p.round() as i64,
                 w["resets_at"].as_str().unwrap_or("at an unreported time")))
}

/// What account balancing reads from a login's cached reading for `tier`:
/// over the windows the tier spends, the last reset and the highest percent
/// used. None without a cached reading (never a fetch).
#[logged]
pub fn balance_reading(engine: &Engine, account: Option<&crate::accounts::AccountInfo>, tier: &str) -> Option<crate::domain::templates::Reading> {
    let provider = engine.catalog.provider_of(tier);
    let v = reading_of(engine, provider, account)?;
    let spent: Vec<&Value> = v["limits"].as_array()?.iter().filter(|w| spends_in(&engine.catalog, provider, tier, w)).collect();
    let reset = spent.iter().filter_map(|w| w["resets_at"].as_str().and_then(crate::util::parse_ts)).max();
    let used = spent.iter().filter_map(|w| w["percent"].as_f64().filter(|p| p.is_finite())).reduce(f64::max);
    (reset.is_some() || used.is_some()).then_some(crate::domain::templates::Reading { reset, used })
}

/// 3.x `account_fallback.available`: positive proof of room, which a move
/// nobody asked for needs: every window `tier` spends reads under 100%, is
/// not active and resets ahead, and none is missing (Claude: the session and
/// the standard weekly, and Fable's own weekly for fable).
#[logged]
pub fn has_room(engine: &Engine, account: Option<&crate::accounts::AccountInfo>, tier: &str) -> bool {
    let provider = engine.catalog.provider_of(tier);
    let Some(v) = reading_of(engine, provider, account) else { return false };
    if openai_has_credits(provider, &v) {
        return true;
    }
    let Some(limits) = v["limits"].as_array() else { return false };
    room_in_catalog(&engine.catalog, provider, tier, limits, Utc::now())
}

/// `has_room` over one reading's windows. Muse reports one account-wide
/// document: a window a metadata host read names no model and is that
/// account's own evidence, while a window observed under ANOTHER model is
/// never proof for this tier (user 2026-10-12: no shared pool is assumed).
/// If the tier's pool refuses anyway, its typed quota marks that pool and
/// the fallback moves on.
#[nolog]
fn room_in_catalog(cat: &crate::providers::catalog::Catalog, provider: &str, tier: &str, limits: &[Value], now: DateTime<Utc>) -> bool {
    use crate::providers::catalog;
    let spent: Vec<&Value> = limits.iter()
        .filter(|w| spends_in(cat, provider, tier, w) || (provider == catalog::MUSE && w["observed_model"].is_null()))
        .collect();
    let needed: &[&str] = match (provider, tier) {
        (catalog::CLAUDE, "fable") => &["session", "weekly_all", "weekly_scoped"],
        (catalog::CLAUDE, _) => &["session", "weekly_all"],
        (catalog::MUSE, _) => &["session", "weekly_all"],
        _ => &[],
    };
    if spent.is_empty() || needed.iter().any(|k| !spent.iter().any(|w| w["kind"].as_str() == Some(*k))) {
        return false;
    }
    // an OpenRouter key has no rolling window: room is a credit row that is
    // not spent (under its cap, or a balance left)
    if provider == catalog::OPENROUTER {
        return spent.iter().all(|w| {
            !w["is_active"].as_bool().unwrap_or(false) && w["percent"].as_f64().is_none_or(|p| p.is_finite() && p < 100.0)
        });
    }
    spent.iter().all(|w| {
        w["percent"].as_f64().is_some_and(|p| p.is_finite() && (0.0..100.0).contains(&p))
            && !w["is_active"].as_bool().unwrap_or(false)
            && w["resets_at"].as_str().and_then(crate::util::parse_ts).is_some_and(|t| t > now)
    })
}

#[cfg(test)]
#[nolog]
fn room_in(provider: &str, tier: &str, limits: &[Value], now: DateTime<Utc>) -> bool {
    room_in_catalog(crate::providers::catalog::shipped(), provider, tier, limits, now)
}

#[derive(Clone)]
struct Cached {
    at: Instant,
    data: Value,
}

#[derive(Clone)]
struct AuthEvidence {
    at: Instant,
    required: Option<bool>,
}

/// The readouts, by key (`claude:<dir>`, `codex:<home>`, `agy`, `openrouter`).
#[derive(Default)]
pub struct Usage {
    cache: papaya::HashMap<String, Cached>,
    /// Authentication observations have their own age, separate from last-good bars.
    auth: papaya::HashMap<String, AuthEvidence>,
    /// Single-flight reservation shared by HTTP, timers and manual readers.
    probing: papaya::HashMap<String, Arc<Flight>>,
    /// All Claude callers share this floor, including forced desktop reads.
    claude_attempts: papaya::HashMap<String, Instant>,
    /// Consecutive provider 429s for this login; only a genuine success resets it.
    claude_throttles: papaya::HashMap<String, u32>,
    /// Last returned result for quiet floor hits; never re-dates last-good bars.
    claude_last: papaya::HashMap<String, Value>,
    /// Manual attempt floor (failures count); automatic cadence is unchanged.
    manual: papaya::HashMap<String, Instant>,
    /// a provider that told us to wait: not before this
    cooldown: papaya::HashMap<String, Instant>,
    /// what each language-model server's usage probe has learned (in memory only:
    /// a restart starts over)
    langserver: papaya::HashMap<String, langserver_usage::State>,
    /// the last usage-history row of each series
    pub history: papaya::HashMap<String, crate::usage_history::Last>,
}

pub struct Probe<'a> {
    usage: &'a Usage,
    key: String,
    flight: Arc<Flight>,
}

#[derive(Default)]
struct Flight {
    done: tokio::sync::Notify,
    result: OnceLock<Value>,
}

impl Drop for Probe<'_> {
    fn drop(&mut self) {
        self.usage.probing.pin().remove(&self.key);
        self.flight.done.notify_waiters();
    }
}

pub enum RefreshGate<'a> {
    Ready(Probe<'a>),
    Skip(&'static str, Option<u64>),
}

#[logged]
impl Usage {
    #[nolog]
    fn reserve(&self, key: &str) -> Option<Probe<'_>> {
        let flight = Arc::new(Flight::default());
        self.probing.pin().try_insert(key.to_owned(), flight.clone()).ok()?;
        Some(Probe { usage: self, key: key.to_owned(), flight })
    }

    /// Same-key Claude callers await one result. Register before checking map
    /// identity, so completion/cancellation cannot lose a notification.
    #[nolog]
    async fn claude_flight<F, Fut>(&self, key: &str, read: F) -> Value
    where F: FnOnce() -> Fut, Fut: std::future::Future<Output = Value> {
        loop {
            if let Some(guard) = self.reserve(key) {
                let out = read().await;
                let _ = guard.flight.result.set(out.clone());
                return out;
            }
            let flight = self.probing.pin().get(key).cloned();
            let Some(flight) = flight else { continue };
            let done = flight.done.notified();
            tokio::pin!(done);
            done.as_mut().enable();
            if let Some(out) = flight.result.get() {
                return out.clone();
            }
            let still_running = self.probing.pin().get(key).is_some_and(|f| Arc::ptr_eq(f, &flight));
            if !still_running { continue; }
            done.await;
            if let Some(out) = flight.result.get() {
                return out.clone();
            }
            // A cancelled leader published no result. Retry reservation; the
            // attempt floor still prevents a second premature provider call.
        }
    }

    #[nolog]
    fn claude_retry_due(&self, key: &str, now: Instant) -> bool {
        self.cooldown.pin().get(key).is_some_and(|until| *until <= now)
            && self.claude_next_attempt(key).is_some_and(|until| until <= now)
    }

    /// The provider deadline and ordinary floor both apply. Keep expired
    /// cooldowns until admission so the scheduler cannot forget a pending retry.
    #[nolog]
    fn claude_next_attempt(&self, key: &str) -> Option<Instant> {
        let minimum = claude_attempt_every();
        let backoff = self.claude_throttles.pin().get(key).copied()
            .map(claude_backoff).unwrap_or(minimum);
        let attempt = self.claude_attempts.pin().get(key).map(|at| *at + backoff);
        let good = self.cache.pin().get(key)
            .filter(|c| c.data["available"] == true).map(|c| c.at + minimum);
        let provider = self.cooldown.pin().get(key).copied();
        attempt.into_iter().chain(good).chain(provider).max()
    }

    /// Called only under the account's shared reservation, including force reads.
    #[nolog]
    fn claude_attempt(&self, key: &str, now: Instant) -> bool {
        if self.claude_next_attempt(key).is_some_and(|until| until > now) {
            return false;
        }
        self.cooldown.pin().remove(key);
        self.claude_attempts.pin().insert(key.to_owned(), now);
        true
    }

    #[nolog]
    fn claude_retained(&self, key: &str) -> Value {
        if let Some(until) = self.cooling(key) {
            return self.claude_cooldown(key, until);
        }
        self.claude_last.pin().get(key).cloned().or_else(|| self.cached(key))
            .unwrap_or_else(|| json!({"available":false}))
    }

    /// Shared reservation is held until the reader finishes or is cancelled.
    pub fn refresh_gate(&self, key: &str, provider: &str) -> RefreshGate<'_> {
        let Some(guard) = self.reserve(key) else { return RefreshGate::Skip("in_progress", None) };
        let now = Instant::now();
        let floor = if provider == "google" { 300 } else { 60 };
        if let Some(last) = self.manual.pin().get(key) {
            let until = *last + Duration::from_secs(floor);
            if until > now {
                return RefreshGate::Skip("rate_limited", Some(until.duration_since(now).as_secs().max(1)));
            }
        }
        if let Some(until) = self.cooling(key) {
            return RefreshGate::Skip("rate_limited", Some(until.saturating_duration_since(now).as_secs().max(1)));
        }
        if self.snapshot(key, Utc::now())["age_seconds"].as_u64().is_some_and(|age| age < floor) {
            return RefreshGate::Skip("reused", None);
        }
        self.manual.pin().insert(key.to_owned(), now);
        RefreshGate::Ready(guard)
    }

    #[nolog]
    fn busy_reading(&self, key: &str) -> Value {
        let mut v = self.fresh(key, Duration::MAX).unwrap_or_else(|| json!({"available":false}));
        v["error"] = json!("usage read already in progress");
        v
    }
    #[nolog]
    fn fresh(&self, key: &str, max: Duration) -> Option<Value> {
        self.cache.pin().get(key).filter(|c| cache_age(key, c, Utc::now()) < max)
            .map(|c| current_reading(key, &c.data, Utc::now()))
    }

    #[nolog]
    fn put(&self, key: &str, data: &Value) {
        self.record_auth(key, data);
        self.claude_last.pin().remove(key);
        self.cache.pin().insert(key.to_string(), Cached { at: Instant::now(), data: data.clone() });
    }

    /// Retain last-good bars and their original observation timestamp when a
    /// usage fetch fails (rate limit, 429, network, timeout); only a new good
    /// reading, an explicit sign-out (`reauth_required`), or an account without
    /// prior bars writes `out` into `self.cache`.
    #[nolog]
    pub(crate) fn retain_last_good(&self, key: &str, out: Value) -> Value {
        if !out["available"].as_bool().unwrap_or(false) && out.get("reauth_required") != Some(&json!(true)) {
            self.record_auth(key, &out);
            let entry = self.cache.pin().get(key).cloned();
            if let Some(c) = entry.filter(|c| {
                c.data["available"].as_bool().unwrap_or(false)
                    && c.data["limits"].as_array().is_some_and(|a| !a.is_empty())
            }) {
                let recent = cache_age(key, &c, Utc::now()) < PEEK_MAX
                    && self.cached_reauth_required(key) != Some(true);
                let mut v = current_reading(key, &c.data, Utc::now());
                v["error"] = out["error"].clone();
                if out.get("detail").is_some() {
                    v["detail"] = out["detail"].clone();
                }
                if !recent {
                    v["available"] = json!(false);
                }
                self.claude_last.pin().insert(key.to_owned(), v.clone());
                return v;
            }
        }
        self.put(key, &out);
        out
    }

    /// Synthetic cache-only fixtures; never performs provider or file I/O.
    #[cfg(test)]
    #[nolog]
    pub(crate) fn put_for_tests(&self, key: &str, data: &Value, age: Duration) {
        self.put(key, data);
        self.cache.pin().insert(key.to_string(), Cached { at: Instant::now() - age, data: data.clone() });
    }

    /// Store a reading dated when the provider observed it, not when it
    /// reached us: a cached observation is never re-dated as fresh, and an
    /// older one never replaces a newer reading. Muse's wall-clock date is
    /// authoritative even when the observation predates this machine's uptime.
    #[nolog]
    fn put_observed(&self, key: &str, data: &Value, observed: DateTime<Utc>) -> bool {
        self.put_muse_observed(key, data, observed, true)
    }

    #[nolog]
    fn put_muse_observed(&self, key: &str, data: &Value, observed: DateTime<Utc>, auth: bool) -> bool {
        let age = (Utc::now() - observed).to_std().unwrap_or_default();
        let at = Instant::now().checked_sub(age).unwrap_or_else(Instant::now);
        let pinned = self.cache.pin();
        let stored = pinned.compute(key.to_owned(), |existing| match existing {
            Some((_, c)) if c.data["available"] == true
                && c.data["observed_at"].as_str().and_then(crate::util::parse_ts).is_some_and(|t| t >= observed) =>
                papaya::Operation::Abort(()),
            _ => papaya::Operation::Insert(Cached { at, data: data.clone() }),
        });
        if matches!(stored, papaya::Compute::Aborted(())) {
            return false;
        }
        // only a recent observation says anything about the sign-in now
        if auth && age < Duration::from_secs(60) {
            self.record_auth(key, data);
        }
        true
    }

    /// Metadata can know the account while Muse has no newer quota reading.
    /// Change only its display identity, never quota age or auth evidence.
    #[nolog]
    fn muse_identity(&self, key: &str, email: Option<&str>) {
        let email = email.filter(|s| !s.is_empty());
        self.cache.pin().compute(key.to_owned(), |existing| {
            let Some((_, cached)) = existing else { return papaya::Operation::Abort(()) };
            let mut updated = cached.clone();
            updated.data["email"] = json!(email);
            updated.data["label"] = json!(email.unwrap_or("signed-in account"));
            papaya::Operation::Insert(updated)
        });
    }

    /// The cached readout behind `key` as stored (any age), never a fetch.
    #[nolog]
    pub fn cached(&self, key: &str) -> Option<Value> {
        self.fresh(key, Duration::MAX)
    }

    #[nolog]
    fn record_auth(&self, key: &str, data: &Value) {
        let required = if data["reauth_required"] == true || data["reauth_evidence"] == "not_connected" {
            Some(true)
        } else if data["error"].is_null() {
            // A successful provider result is a positive authentication
            // observation even when it carries no explicit reauth flag.
            data["reauth_required"].as_bool().or_else(|| (data["available"] == true).then_some(false))
        } else {
            None
        };
        // A genuine successful read replaces earlier negative evidence. An
        // unrelated transient failure supplies no new authentication evidence.
        if required.is_some() {
            self.auth.pin().insert(key.to_string(), AuthEvidence { at: Instant::now(), required });
        }
    }

    /// Process a completed Claude read, retaining the original age of last-good
    /// bars on failure. Shared by the provider path and its isolated fixtures.
    #[nolog]
    fn claude_result(&self, key: &str, out: Value) -> Value {
        if let Some(secs) = out["retry_after_seconds"].as_u64() {
            // A pause is not a reading or an authentication observation.
            let streak = self.claude_throttles.pin().get(key).copied().unwrap_or(0).saturating_add(1);
            self.claude_throttles.pin().insert(key.to_owned(), streak);
            let wait = Duration::from_secs(secs.clamp(1, 6 * 3600)).max(claude_backoff(streak));
            let until = Instant::now() + wait;
            self.cooldown.pin().insert(key.to_owned(), until);
            return self.claude_cooldown(key, until);
        }
        self.record_auth(key, &out);
        if out["available"].as_bool().unwrap_or(false) {
            self.claude_throttles.pin().remove(key);
            self.cooldown.pin().remove(key);
            self.put(key, &out);
        } else if let Some(prev) = self.fresh(key, Duration::MAX).filter(|p| p["available"].as_bool().unwrap_or(false)) {
            let recent = self.cache.pin().get(key).is_some_and(|c|
                c.at.elapsed() < PEEK_MAX && c.data["available"] == true);
            let mut v = prev;
            v["error"] = out["error"].clone();
            if out.get("detail").is_some() {
                v["detail"] = out["detail"].clone();
            }
            if out.get("reauth_required").is_some() || out.get("reauth_evidence").is_some() {
                v["reauth_required"] = out["reauth_required"].clone();
                v["reauth_evidence"] = out["reauth_evidence"].clone();
            }
            if !recent {
                v["available"] = json!(false);
            }
            return v;
        } else {
            self.put(key, &out);
        }
        out
    }

    #[nolog]
    fn claude_cooldown(&self, key: &str, until: Instant) -> Value {
        let remaining = until.saturating_duration_since(Instant::now());
        let recent = self.cache.pin().get(key).is_some_and(|c|
            c.at.elapsed() < PEEK_MAX && c.data["available"] == true);
        let mut v = self.cached(key).unwrap_or_else(|| json!({ "available": false }));
        if recent && remaining <= claude_attempt_every() {
            // Successful cached bars contain no refresh error. Do not write
            // them back: neither their age nor auth freshness has changed.
            return v;
        }
        v["available"] = json!(false);
        v["error"] = json!(format!("usage updates paused; next retry in {} s", remaining.as_secs().saturating_add(u64::from(remaining.subsec_nanos() > 0))));
        v
    }

    #[nolog]
    fn cooling(&self, key: &str) -> Option<Instant> {
        self.cooldown.pin().get(key).copied().filter(|t| *t > Instant::now())
    }

    /// Recent genuine authentication evidence only; false includes successful
    /// unflagged provider results. Missing/stale observations are unknown.
    #[nolog]
    pub fn cached_reauth_required(&self, key: &str) -> Option<bool> {
        let guard = self.auth.pin();
        let c = guard.get(key).filter(|c| c.at.elapsed() < PEEK_MAX)?;
        c.required
    }

    /// Reconcile aliases of one physical login by genuine observation time.
    /// Cooldown, transient failures and absent evidence cannot supersede it.
    #[nolog]
    pub fn cached_reauth_required_across<'a>(&self, keys: impl IntoIterator<Item = &'a str>) -> Option<bool> {
        let guard = self.auth.pin();
        keys.into_iter().filter_map(|key| guard.get(key))
            .filter(|c| c.required.is_some() && c.at.elapsed() < PEEK_MAX)
            // Equal timestamps conservatively keep a negative assertion.
            .max_by_key(|c| (c.at, c.required == Some(true)))
            .and_then(|c| c.required)
    }

    /// Raw provider fields stay internal; invocation logging must not see them.
    #[nolog]
    /// The cached readout behind `key`, for a peek (the glow): never a fetch.
    pub fn peek(&self, key: &str, provider: &str) -> Value {
        match self.cache.pin().get(key) {
            Some(c) if cache_age(key, c, Utc::now()) < PEEK_MAX && c.data["available"].as_bool().unwrap_or(false) => json!({
                "available": true, "provider": provider, "limits": current_reading(key, &c.data, Utc::now())["limits"], "age": cache_age(key, c, Utc::now()).as_secs(),
            }),
            Some(c) => json!({ "available": false, "provider": provider, "age": cache_age(key, c, Utc::now()).as_secs(),
                                "error": c.data["error"] }),
            None => json!({ "available": false, "provider": provider }),
        }
    }

    /// Safe cache projection for an on-demand reader. Never fetches, reads
    /// credentials, or serializes the cached provider document unchanged.
    pub fn snapshot(&self, key: &str, now: DateTime<Utc>) -> Value {
        self.snapshot_selected(key, now, &query::Selection::default())
    }

    pub fn snapshot_selected(&self, key: &str, now: DateTime<Utc>, selection: &query::Selection) -> Value {
        let pin = self.cache.pin();
        match pin.get(key) {
            Some(c) => {
                let cached_at = now - chrono::Duration::from_std(c.at.elapsed()).unwrap_or_default();
                query::reading_selected(Some(&current_reading(key, &c.data, now)), Some(cached_at), now, selection)
            }
            None => query::reading(None, None, now),
        }
    }
}

#[nolog]
fn cache_age(key: &str, c: &Cached, now: DateTime<Utc>) -> Duration {
    if key.starts_with("muse:") {
        if let Some(at) = c.data["observed_at"].as_str().and_then(crate::util::parse_ts) {
            return (now - at).to_std().unwrap_or_default();
        }
    }
    c.at.elapsed()
}

/// Projection only: keep the original last-good document and date in storage.
#[nolog]
fn current_reading(key: &str, data: &Value, now: DateTime<Utc>) -> Value {
    let mut out = data.clone();
    if key.starts_with("muse:") {
        if let Some(windows) = out["limits"].as_array_mut() {
            for w in windows {
                if w["resets_at"].as_str().and_then(crate::util::parse_ts).is_some_and(|t| t <= now) {
                    w["percent"] = Value::Null;
                    w["is_active"] = Value::Null;
                    w["severity"] = Value::Null;
                }
            }
        }
    }
    out
}

fn home() -> PathBuf {
    crate::rig::home_dir().unwrap_or_default()
}

fn severity(percent: f64) -> &'static str {
    if percent >= 90.0 {
        "critical"
    } else if percent >= 75.0 {
        "warning"
    } else {
        "normal"
    }
}

fn epoch_iso(secs: i64) -> Option<String> {
    (secs > 0).then(|| DateTime::from_timestamp(secs, 0).map(iso)).flatten()
}

// ------------------------------------------------------------ Claude

/// `claude:<config dir>`: the cache key of one Claude login.
pub fn claude_key(config_dir: Option<&str>) -> String {
    format!("claude:{}", config_dir.unwrap_or("~"))
}

fn claude_dir(config_dir: Option<&str>) -> PathBuf {
    config_dir.map(PathBuf::from).unwrap_or_else(|| home().join(".claude"))
}

/// The Claude usage bars of one login (`config_dir` None: the machine's own).
#[nolog]
pub async fn claude(engine: &Arc<Engine>, config_dir: Option<&str>, force: bool) -> Value {
    let key = claude_key(config_dir);
    engine.usage.claude_flight(&key, || claude_read(engine, config_dir, force)).await
}

#[nolog]
async fn claude_read(engine: &Arc<Engine>, config_dir: Option<&str>, _force: bool) -> Value {
    let key = claude_key(config_dir);
    let out = if engine.usage.claude_attempt(&key, Instant::now()) {
        claude_probe(engine, config_dir).await
    } else {
        engine.usage.claude_retained(&key)
    };
    engine.usage.claude_last.pin().insert(key.clone(), out.clone());
    // A tool's permitted read owns the same reservation as desktop callers;
    // its waiters must receive auth/errors too, not merely last-good bars.
    if let Some(flight) = engine.usage.probing.pin().get(&key) {
        let _ = flight.result.set(out.clone());
    }
    out
}

#[nolog]
async fn claude_probe(engine: &Arc<Engine>, config_dir: Option<&str>) -> Value {
    if let Some(v) = crate::rig::usage("claude", config_dir) {
        // the canned reading stands in for the probe, cache included; it may
        // play a slow provider
        if let Some(ms) = v["rig_delay_ms"].as_u64() {
            tokio::time::sleep(Duration::from_millis(ms)).await;
        }
        // a canned reading is still history, so a rig proof sees it recorded
        if crate::rig::canned_reading(&v) {
            crate::account_marks::profile_history(engine, "claude", config_dir, Utc::now(), &v).await;
        }
        return finish_claude_probe(engine, config_dir, v);
    }
    let key = claude_key(config_dir);
    let dir = claude_dir(config_dir);
    let (_, email) = crate::providers::claude_identity(config_dir.map(PathBuf::from).as_ref());
    match engine.usage.cooling(&key) {
        Some(until) => {
            let mut v = engine.usage.claude_cooldown(&key, until);
            v["email"] = json!(email);
            v
        }
        None => {
            let observed = Utc::now();
            let mut value = fetch_claude(&dir).await;
            // the history labels the login by it (set on `out` below anyway)
            value["email"] = json!(email);
            let raw_fresh = value.clone();
            // Update the usage cache before clearing marks / thawing frozen seats
            // so a woken actor immediately observes the fresh reading.
            let result = finish_claude_probe(engine, config_dir, value);
            crate::account_marks::profile_usage(engine, "claude", config_dir, observed, &raw_fresh).await;
            result
        }
    }
}

/// Only closed status labels, registry IDs and retry timing reach diagnostics.
/// Never serialize provider bodies, sign-in paths, credentials or raw results.
#[nolog]
fn finish_claude_probe(engine: &Engine, config_dir: Option<&str>, mut raw: Value) -> Value {
    // what a failure says about itself goes to the log only (closed values)
    let failure = claude_failure::take(&mut raw);
    let status = if raw["retry_after_seconds"].is_u64() { "rate_limited" }
        else if raw["available"] == true { "ok" }
        else if raw["reauth_required"] == true { "signed_out" }
        else { "unavailable" };
    let provider_retry_seconds = raw["retry_after_seconds"].as_u64().map(|s| s.clamp(1, 6 * 3600));
    let key = claude_key(config_dir);
    let result = engine.usage.claude_result(&key, raw);
    let now = Instant::now();
    let wait = engine.usage.claude_next_attempt(&key).unwrap_or(now).saturating_duration_since(now);
    let next_attempt_at = Utc::now() + chrono::Duration::from_std(wait).unwrap_or_default();
    let streak = engine.usage.claude_throttles.pin().get(&key).copied().unwrap_or(0);
    let view = engine.accounts.view();
    let account = if config_dir.is_none() { "claude/primary" }
        else { view.all().into_iter().find(|a| a.provider == "claude" && a.config_dir.as_deref() == config_dir)
            .map(|a| a.id.as_str()).unwrap_or("claude/managed") };
    tracing::info!(account, provider = "claude", status, consecutive_429s = streak,
        provider_retry_seconds, failure_kind = failure.kind, failure_http = failure.http, failure_1010 = failure.cloudflare_1010,
        retry_in_seconds = wait.as_secs_f64(),
        next_attempt_at = %iso(next_attempt_at), "Claude usage probe completed");
    result
}

/// The sign-in a Claude login holds: (access token, expires at ms, plan). Not logged.
fn claude_sign_in(dir: &Path) -> Option<(String, i64, String)> {
    let doc: Value = serde_json::from_slice(&std::fs::read(dir.join(".credentials.json")).ok()?).ok()?;
    let o = doc.get("claudeAiOauth")?;
    Some((
        o.get("accessToken")?.as_str()?.to_string(),
        o.get("expiresAt").and_then(Value::as_i64).unwrap_or(0),
        o.get("subscriptionType").and_then(Value::as_str).unwrap_or("").to_string(),
    ))
}

async fn fetch_claude(dir: &Path) -> Value {
    let Some((token, expires_ms, plan)) = claude_sign_in(dir) else {
        return json!({ "available": false, "error": "Claude Code is not signed in for this account",
                       "reauth_required": true, "reauth_evidence": "not_connected" });
    };
    if expires_ms > 0 && expires_ms < Utc::now().timestamp_millis() + 60_000 {
        let mut out = json!({ "available": false, "error": NOT_YET,
                              "detail": "the stored sign-in has expired; Claude Code renews it on its next turn" });
        merge(&mut out, claude_failure::local_failure());
        return out;
    }
    let client = match reqwest::Client::builder().timeout(Duration::from_secs(15)).user_agent(USER_AGENT).build() {
        Ok(c) => c,
        Err(e) => {
            let mut out = json!({ "available": false, "error": NOT_YET, "detail": e.to_string() });
            merge(&mut out, claude_failure::local_failure());
            return out;
        }
    };
    let resp = client
        .get(USAGE_URL)
        .bearer_auth(&token)
        .header("anthropic-beta", "oauth-2025-04-20")
        .header("accept", "application/json")
        .send()
        .await;
    drop(token);
    let resp = match resp {
        Ok(r) => r,
        Err(e) => {
            let mut out = json!({ "available": false, "error": NOT_YET, "detail": gist(&e.to_string(), 300) });
            merge(&mut out, claude_failure::transport_failure(&e));
            return out;
        }
    };
    let status = resp.status().as_u16();
    let retry = resp.headers().get("retry-after").and_then(|v| v.to_str().ok()).and_then(|s| s.trim().parse::<u64>().ok());
    let body = resp.text().await.unwrap_or_default();
    match status {
        200 => {
            let raw: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
            parse_claude_usage(&raw, &plan, iso(Utc::now()))
        }
        429 => {
            let secs = retry.unwrap_or(60).clamp(1, 6 * 3600);
            json!({ "available": false, "retry_after_seconds": secs, "detail": "HTTP 429" })
        }
        401 | 403 if !body.contains("error code: 1010") => json!({
            "available": false, "error": "Claude Code needs to sign in again for this account",
            "detail": format!("HTTP {status}"), "reauth_required": true, "reauth_evidence": "measured_403",
        }),
        _ => {
            let mut out = json!({ "available": false, "error": NOT_YET, "detail": format!("HTTP {status}: {}", gist(&body, 200)) });
            merge(&mut out, claude_failure::status_failure(status, &body));
            out
        }
    }
}

/// Add `extra`'s fields to the probe result `out`.
#[nolog]
fn merge(out: &mut Value, extra: Value) {
    if let (Some(o), Value::Object(e)) = (out.as_object_mut(), extra) {
        o.extend(e);
    }
}

/// Normalize a 200 `/api/oauth/usage` body into Orgtree's cached Claude reading.
#[nolog]
fn parse_claude_usage(raw: &Value, plan: &str, observed_at: String) -> Value {
    let mut out = json!({ "available": true, "limits": claude_limits(raw), "observed_at": observed_at });
    if !plan.is_empty() {
        out["plan"] = json!(plan);
    }
    if let Some(credits) = claude_credits(raw) {
        out["credits"] = credits;
    }
    if let Some(extra) = claude_extra_usage(raw) {
        out["extra_usage"] = extra;
    }
    out
}

/// `limits[]` (or the older flat five_hour / seven_day pair) as usage bars.
fn claude_limits(raw: &Value) -> Vec<Value> {
    let mut out: Vec<Value> = raw["limits"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter(|l| l.is_object())
                .map(|l| {
                    json!({ "kind": l["kind"], "group": l["group"], "percent": l["percent"], "severity": l["severity"],
                            "resets_at": l["resets_at"], "is_active": l["is_active"].as_bool().unwrap_or(false),
                            "model": l.pointer("/scope/model/display_name").cloned().unwrap_or(Value::Null) })
                })
                .collect()
        })
        .unwrap_or_default();
    if out.is_empty() {
        for (k, kind) in [("five_hour", "session"), ("seven_day", "weekly_all")] {
            if let Some(u) = raw[k]["utilization"].as_f64() {
                out.push(json!({ "kind": kind, "group": kind, "percent": u, "severity": severity(u),
                                 "resets_at": raw[k]["resets_at"], "is_active": false, "model": null }));
            }
        }
    }
    out
}

// ------------------------------------------------------------ Codex

pub fn codex_key(home: Option<&str>) -> String {
    format!("codex:{}", home.unwrap_or("~"))
}

/// One Codex login's rate limits (`home` None: the machine's own `~/.codex`).
#[nolog]
pub async fn codex(engine: &Arc<Engine>, account: &str, home: Option<&str>, force: bool) -> Value {
    let key = codex_key(home);
    let Some(_guard) = engine.usage.reserve(&key) else { return engine.usage.busy_reading(&key) };
    codex_read(engine, account, home, force).await
}

#[nolog]
async fn codex_read(engine: &Arc<Engine>, account: &str, home: Option<&str>, force: bool) -> Value {
    let rig_url = crate::rig::codex_usage_url();
    if let Some(v) = rig_url.is_none().then(|| crate::rig::usage("openai", home)).flatten() {
        if let Some(ms) = v["rig_delay_ms"].as_u64() {
            tokio::time::sleep(Duration::from_millis(ms)).await;
        }
        let retained = engine.usage.retain_last_good(&codex_key(home), v.clone());
        if crate::rig::canned_reading(&v) {
            crate::account_marks::profile_history(engine, "openai", home, Utc::now(), &v).await;
        }
        return retained;
    }
    let key = codex_key(home);
    if !force {
        if let Some(v) = engine.usage.fresh(&key, TTL) {
            return v;
        }
    }
    let (_, email, _) = crate::providers::codex_identity(home.map(PathBuf::from).as_ref());
    let observed = Utc::now();
    // codex's own `/status` source over HTTPS: no codex process at all
    // (docket urgent-orgtree-s-hard-killing-of-codex-processes)
    let dir = home.map(PathBuf::from).unwrap_or_else(crate::providers::codex_default_home);
    let http = fetch_codex(&dir, rig_url.as_deref().unwrap_or(CODEX_USAGE_URL)).await;
    let fallback = match &http {
        Ok(_) => false,
        Err(why) => {
            tracing::info!(account, why = %why, "Codex usage over HTTPS unavailable");
            engine.usage.cooling(&appserver_key(&key)).is_none()
        }
    };
    let exe = if fallback {
        match engine.providers.codex_path() {
            Some(p) => Some(p),
            None => tokio::task::spawn_blocking(crate::providers::locate_codex).await.ok().flatten().map(|(p, _)| p),
        }
    } else {
        None
    };
    let mut out = match (http, exe) {
        (Ok(v), _) => v,
        (Err(why), None) if !fallback => json!({ "available": false, "error": NOT_YET,
            "detail": format!("{why}; the next read through the Codex app-server is at most every {} min",
                              APPSERVER_EVERY.as_secs() / 60) }),
        (Err(_), None) => json!({ "available": false, "error": "the Codex CLI is not installed", "reauth_evidence": "not_connected" }),
        (Err(_), Some(exe)) => {
            // the rare fallback: an app-server (ended gracefully), then none
            // for this login again until APPSERVER_EVERY has passed
            engine.usage.cooldown.pin().insert(appserver_key(&key), Instant::now() + APPSERVER_EVERY);
            appserver_reading(&exe, home).await
        }
    };
    out["account"] = json!(account);
    // 3.x parity: the host lane reads under its display name (codex_limits.py
    // "Codex"); a registered row keeps its id (`registered` overwrites it)
    out["provider"] = json!(CODEX_NAME);
    out["label"] = json!(email.clone().unwrap_or_else(|| "signed-in account".into()));
    out["email"] = json!(email);
    out["observed_at"] = json!(iso(Utc::now()));
    let raw_fresh = out.clone();
    // Update the usage cache before clearing marks / thawing frozen seats.
    let retained = engine.usage.retain_last_good(&key, out);
    crate::account_marks::profile_usage(engine, "openai", home, observed, &raw_fresh).await;
    retained
}

/// The fallback read: a short-lived app-server (`runtime::codex::probe`,
/// which ends it gracefully).
#[nolog]
async fn appserver_reading(exe: &Path, home: Option<&str>) -> Value {
    match crate::runtime::codex::probe(exe, home).await {
        Ok((account_doc, limits)) => {
            let mut v = codex_limits(&limits);
            if account_doc.is_null() {
                v["reauth_required"] = json!(true);
                v["reauth_evidence"] = json!("not_connected");
                v["error"] = json!("Codex is not signed in for this account");
            }
            v
        }
        Err(e) => json!({ "available": false, "error": NOT_YET, "detail": gist(&format!("{e:#}"), 300) }),
    }
}

/// Codex's rate limits as its own `/status` reads them (the endpoint and its
/// fields are the ones the installed codex.exe carries).
const CODEX_USAGE_URL: &str = "https://chatgpt.com/backend-api/wham/usage";

/// The app-server read is only the fallback, and at most this often per login.
const APPSERVER_EVERY: Duration = Duration::from_secs(30 * 60);

#[nolog]
fn appserver_key(key: &str) -> String {
    format!("appserver:{key}")
}

/// The ChatGPT sign-in a Codex home holds: (access token, account id).
/// `Ok(None)`: no auth.json at all (signed out). Not logged: it holds a token.
#[nolog]
fn codex_sign_in(dir: &Path) -> std::result::Result<Option<(String, Option<String>)>, String> {
    let Ok(bytes) = std::fs::read(dir.join("auth.json")) else { return Ok(None) };
    let doc: Value = serde_json::from_slice(&bytes).map_err(|_| "auth.json is not readable JSON".to_string())?;
    let tokens = doc.get("tokens").filter(|t| t.is_object())
        .ok_or_else(|| "this Codex login is an API key, which has no ChatGPT usage".to_string())?;
    let token = tokens.get("access_token").and_then(Value::as_str).filter(|t| !t.is_empty())
        .ok_or_else(|| "auth.json holds no access token".to_string())?;
    Ok(Some((token.to_string(), tokens.get("account_id").and_then(Value::as_str).map(str::to_string))))
}

/// One Codex home's usage over HTTPS, as `codex()` reports it. `Err`: no
/// answer that settles it (the caller may fall back to the app-server).
#[nolog]
async fn fetch_codex(dir: &Path, url: &str) -> std::result::Result<Value, String> {
    let (token, account_id) = match codex_sign_in(dir)? {
        Some(s) => s,
        None => return Ok(json!({ "available": false, "error": "Codex is not signed in for this account",
                                  "reauth_required": true, "reauth_evidence": "not_connected" })),
    };
    let client = reqwest::Client::builder().timeout(Duration::from_secs(15)).user_agent(USER_AGENT).build()
        .map_err(|e| e.to_string())?;
    let mut req = client.get(url).bearer_auth(&token).header("accept", "application/json");
    if let Some(id) = &account_id {
        req = req.header("ChatGPT-Account-Id", id);
    }
    let resp = req.send().await;
    drop(token);
    let resp = resp.map_err(|e| gist(&e.to_string(), 300))?;
    let status = resp.status().as_u16();
    let body = resp.text().await.unwrap_or_default();
    if status != 200 {
        return Err(format!("HTTP {status}"));
    }
    let raw: Value = serde_json::from_str(&body).map_err(|_| "the usage answer is not JSON".to_string())?;
    let v = codex_limits(&wham_rate_limits(&raw));
    if v["available"] != json!(true) {
        return Err("the usage answer carries no rate limits".into());
    }
    Ok(v)
}

/// `/wham/usage` in the app-server's `account/rateLimits/read` shape, so
/// `codex_limits` reads both: `rate_limit` is the main `codex` limit,
/// `additional_rate_limits[]` the per-feature ones.
#[nolog]
fn wham_rate_limits(raw: &Value) -> Value {
    let window = |w: &Value| if w.is_object() {
        json!({ "usedPercent": w["used_percent"].as_f64(),
                "windowDurationMins": w["limit_window_seconds"].as_i64().map(|s| s / 60),
                "resetsAt": w["reset_at"].as_i64() })
    } else {
        Value::Null
    };
    let c = &raw["credits"];
    let credits = if c.is_object() {
        let balance = match &c["balance"] {
            Value::Number(n) => json!(n.to_string()),
            other => other.clone(),
        };
        json!({ "hasCredits": c["has_credits"], "unlimited": c["unlimited"], "balance": balance })
    } else {
        Value::Null
    };
    let snapshot = |id: &str, name: Option<&str>, rl: &Value| json!({
        "limitId": id, "limitName": name, "planType": raw["plan_type"],
        "primary": window(&rl["primary_window"]), "secondary": window(&rl["secondary_window"]),
        "rateLimitReachedType": if rl["limit_reached"] == json!(true) || rl["allowed"] == json!(false) { json!("rate_limit") } else { Value::Null },
        "credits": credits,
    });
    let mut out = json!({});
    if raw["rate_limit"].is_object() {
        out["rateLimits"] = snapshot("codex", None, &raw["rate_limit"]);
    }
    let mut by = serde_json::Map::new();
    for extra in raw["additional_rate_limits"].as_array().into_iter().flatten() {
        let Some(id) = extra["metered_feature"].as_str().or_else(|| extra["limit_name"].as_str()) else { continue };
        if extra["rate_limit"].is_object() {
            by.insert(id.to_string(), snapshot(id, extra["limit_name"].as_str(), &extra["rate_limit"]));
        }
    }
    if !by.is_empty() {
        out["rateLimitsByLimitId"] = Value::Object(by);
    }
    out
}

fn duration_label(mins: Option<i64>) -> String {
    match mins {
        Some(m) if m > 0 && m % 1440 == 0 => format!("{} d", m / 1440),
        Some(m) if m > 0 && m % 60 == 0 => format!("{} h", m / 60),
        Some(m) if m > 0 => format!("{m} min"),
        _ => "window".into(),
    }
}

/// `account/rateLimits/read` as usage bars, plan and credits.
fn codex_limits(raw: &Value) -> Value {
    let mut snaps: Vec<&Value> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    if raw["rateLimits"].is_object() {
        snaps.push(&raw["rateLimits"]);
        seen.push(raw["rateLimits"]["limitId"].as_str().unwrap_or("codex").to_string());
    }
    if let Some(by) = raw["rateLimitsByLimitId"].as_object() {
        for (k, v) in by {
            let id = v["limitId"].as_str().unwrap_or(k).to_string();
            if v.is_object() && !seen.contains(&id) {
                snaps.push(v);
                seen.push(id);
            }
        }
    }
    let mut limits = Vec::new();
    let mut plan: Option<String> = None;
    let mut credits = Value::Null;
    for s in snaps {
        let id = s["limitId"].as_str().unwrap_or("codex");
        let name = s["limitName"].as_str().map(str::trim).filter(|n| !n.is_empty());
        if plan.is_none() {
            plan = s["planType"].as_str().map(|p| {
                let p = p.replace('_', " ").replace("prolite", "pro lite");
                p.split(' ').map(|w| {
                    let mut c = w.chars();
                    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
                }).collect::<Vec<_>>().join(" ")
            });
        }
        let reached = !s["rateLimitReachedType"].is_null();
        for slot in ["primary", "secondary"] {
            let w = &s[slot];
            if !w.is_object() {
                continue;
            }
            let pct = w["usedPercent"].as_f64().unwrap_or(0.0).clamp(0.0, 100.0);
            let mins = w["windowDurationMins"].as_i64();
            let kind = match mins {
                Some(m) if m <= 360 => "session",
                Some(m) if m >= 6 * 1440 => if name.is_some() { "weekly_scoped" } else { "weekly_all" },
                _ => "codex_window",
            };
            limits.push(json!({
                "kind": kind, "group": id, "percent": w["usedPercent"].as_f64(), "severity": severity(pct),
                "resets_at": w["resetsAt"].as_i64().and_then(epoch_iso), "is_active": reached || pct >= 100.0,
                "model": name, "label": format!("{}{}", name.map(|n| format!("{n} · ")).unwrap_or_default(), duration_label(mins)),
            }));
        }
        let c = &s["credits"];
        if credits.is_null() && c["hasCredits"] == json!(true) {
            if c["unlimited"] == json!(true) {
                credits = json!({ "balance": null, "unit": "credits", "unlimited": true });
            } else if let Some(b) = c["balance"]
                .as_f64()
                .or_else(|| c["balance"].as_str().and_then(|b| b.parse::<f64>().ok()))
                .filter(|b| b.is_finite() && *b > 0.0)
            {
                credits = json!({ "balance": b, "unit": "credits", "unlimited": false });
            }
        }
    }
    let mut out = json!({ "available": !limits.is_empty(), "limits": limits, "plan": plan });
    if !credits.is_null() {
        out["credits"] = credits;
    }
    out
}

// ------------------------------------------------------------ Antigravity

/// Antigravity's own `/usage` (zero tokens, verified per run), for the machine's login.
#[nolog]
pub async fn antigravity(engine: &Arc<Engine>, force: bool) -> Value {
    let Some(_guard) = engine.usage.reserve("agy") else { return engine.usage.busy_reading("agy") };
    antigravity_read(engine, force, force).await
}

/// Periodic usage-loop read for the default Antigravity login: a credential
/// change bypasses the freshness TTL, but background ticks never count as an
/// explicit user Refresh for an `untrusted` hold.
#[nolog]
async fn antigravity_background(engine: &Arc<Engine>, bypass_ttl: bool) -> Value {
    let Some(_guard) = engine.usage.reserve("agy") else { return engine.usage.busy_reading("agy") };
    antigravity_read(engine, bypass_ttl, false).await
}

/// Whether a fresh Antigravity usage reading proves the account is currently
/// reachable and signed in (retained bars with a refresh error do not qualify).
#[nolog]
fn fresh_agy_healthy(v: &Value) -> bool {
    v["available"] == true
        && v["error"].is_null()
        && v["reauth_required"] != true
        && v["reauth_evidence"] != "not_connected"
}

/// Whether any usage window that was previously at 100% dropped below 100% in
/// the new reading.
#[nolog]
fn quota_window_recovered(before: &Value, after: &Value) -> bool {
    before["limits"].as_array().is_some_and(|old| old.iter().any(|b| {
        b["percent"].as_f64().is_some_and(|p| p >= 100.0)
            && after["limits"].as_array().is_some_and(|new| new.iter().any(|n| {
                n["group"] == b["group"] && n["percent"].as_f64().is_some_and(|p| p < 100.0)
            }))
    }))
}

#[nolog]
async fn antigravity_read(engine: &Arc<Engine>, force: bool, user_forced: bool) -> Value {
    if let Some(v) = crate::rig::usage("google", None).filter(|_|
        !engine.cfg.data_root.join("agy-auth-metadata.json").is_file()) {
        // Isolated fixtures may exercise the same structured-result/log parser
        // as the zero-token CLI path. This branch is unreachable outside rig.
        let v = if let Some(raw) = v.get("rig_google_result") {
            let mut out = agy_result(raw, v["rig_google_log"].as_str().unwrap_or(""))
                .unwrap_or_else(|why| json!({"available":false,"error":NOT_YET,"detail":why}));
            out["observed_at"] = v["observed_at"].clone();
            out
        } else { v };
        let retained = engine.usage.retain_last_good("agy", v.clone());
        if crate::rig::canned_reading(&v) {
            crate::account_marks::profile_history(engine, "google", None, Utc::now(), &v).await;
        }
        return retained;
    }
    if user_forced { crate::providers::agy_auth::user_recheck(engine); }
    let recheck_untrusted = user_forced && crate::providers::agy_auth::can_user_recheck_untrusted(engine, &crate::providers::agy_auth::Login::Primary);
    if !recheck_untrusted {
        if let Some(failure) = crate::providers::agy_auth::blocked(engine) {
            let out = failure.reading();
            record_agy_auth_failure(engine, out.clone());
            crate::providers::agy_auth::wake_if_newly_held(engine, &crate::providers::agy_auth::Login::Primary).await;
            return out;
        }
    }
    if !force {
        if let Some(v) = engine.usage.fresh("agy", TTL) {
            return v;
        }
    }
    let exe = match engine.providers.agy_path() {
        Some(p) => Some(p),
        None => tokio::task::spawn_blocking(crate::providers::locate_agy).await.ok().flatten().map(|(p, _)| p),
    };
    let observed = Utc::now();
    let mut out = match exe {
        None => json!({ "available": false, "error": "the Antigravity CLI is not installed", "reauth_evidence": "not_connected" }),
        Some(exe) => match agy_usage(engine, &exe, &crate::providers::agy_auth::Login::Primary, user_forced).await {
            Ok(v) => v,
            Err(e) => json!({ "available": false, "error": NOT_YET, "detail": gist(&e, 300) }),
        },
    };
    out["account"] = json!("google/primary");
    out["provider"] = json!(AGY_NAME);
    match out["email"].as_str().map(str::to_string) {
        Some(email) => {
            out["label"] = json!(email);
            crate::providers::set_agy_email(engine, &email);
        }
        None => out["label"] = json!(if out["reauth_required"] == true { "signed out" } else { "Antigravity account" }),
    }
    out["observed_at"] = json!(iso(Utc::now()));
    let raw_fresh = out.clone();
    if !fresh_agy_healthy(&raw_fresh) && !raw_fresh["error"].as_str().is_some_and(|s| s.starts_with("Waiting for you to sign in to Windows")) {
        crate::providers::agy_auth::note_unhealthy(engine, &crate::providers::agy_auth::Login::Primary);
    }
    // Update the usage cache before clearing marks / thawing frozen seats.
    let retained = engine.usage.retain_last_good("agy", out);
    crate::account_marks::profile_usage(engine, "google", None, observed, &raw_fresh).await;
    crate::providers::agy_auth::wake_if_newly_held(engine, &crate::providers::agy_auth::Login::Primary).await;
    retained
}

#[nolog]
pub fn record_agy_auth_failure(engine: &Engine, mut reading: Value) {
    reading["observed_at"] = json!(iso(Utc::now()));
    reading["label"] = json!(if reading["reauth_required"] == true { "signed out" } else { "Antigravity account" });
    engine.usage.put("agy", &reading);
    publish(engine, "google", &reading);
}

/// A registered Antigravity account's own readout, cached as `agy:<id>`: the
/// same zero-token /usage probe, run on the account's own folder through its
/// own gate (`agy_auth::Login`). A row that is not its own login (the user's
/// sign-in, or no folder) reads the default lane as before.
#[nolog]
pub async fn antigravity_account(engine: &Arc<Engine>, a: &crate::accounts::AccountInfo, force: bool) -> Value {
    let login = crate::providers::agy_auth::login_of(&engine.accounts.view(), Some(&a.id));
    if login == crate::providers::agy_auth::Login::Primary {
        return antigravity(engine, force).await;
    }
    let key = format!("agy:{}", a.id);
    let Some(_guard) = engine.usage.reserve(&key) else { return engine.usage.busy_reading(&key) };
    antigravity_account_read(engine, a, force, force).await
}

/// Periodic usage-loop read for a secondary Antigravity profile: a token-file
/// change bypasses the freshness TTL, without counting as an explicit user Refresh.
#[nolog]
async fn antigravity_account_background(engine: &Arc<Engine>, a: &crate::accounts::AccountInfo, bypass_ttl: bool) -> Value {
    let login = crate::providers::agy_auth::login_of(&engine.accounts.view(), Some(&a.id));
    if login == crate::providers::agy_auth::Login::Primary {
        return antigravity_background(engine, bypass_ttl).await;
    }
    let key = format!("agy:{}", a.id);
    let Some(_guard) = engine.usage.reserve(&key) else { return engine.usage.busy_reading(&key) };
    antigravity_account_read(engine, a, bypass_ttl, false).await
}

#[nolog]
async fn antigravity_account_read(engine: &Arc<Engine>, a: &crate::accounts::AccountInfo, force: bool, user_forced: bool) -> Value {
    let login = crate::providers::agy_auth::login_of(&engine.accounts.view(), Some(&a.id));
    if login == crate::providers::agy_auth::Login::Primary {
        return antigravity_read(engine, force, user_forced).await;
    }
    let key = format!("agy:{}", a.id);
    if user_forced { crate::providers::agy_auth::user_recheck(engine); }
    let observed = Utc::now();
    let recheck_untrusted = user_forced && crate::providers::agy_auth::can_user_recheck_untrusted(engine, &login);
    let mut out = if let Some(failure) = (!recheck_untrusted).then(|| crate::providers::agy_auth::blocked_for(engine, &login)).flatten() {
        failure.reading()
    } else if let Some(v) = (!force).then(|| engine.usage.fresh(&key, TTL)).flatten() {
        return v;
    } else {
        let exe = match engine.providers.agy_path() {
            Some(p) => Some(p),
            None => tokio::task::spawn_blocking(crate::providers::locate_agy).await.ok().flatten().map(|(p, _)| p),
        };
        match exe {
            None => json!({ "available": false, "error": "the Antigravity CLI is not installed", "reauth_evidence": "not_connected" }),
            Some(exe) => match agy_usage(engine, &exe, &login, user_forced).await {
                Ok(v) => v,
                Err(e) => json!({ "available": false, "error": NOT_YET, "detail": gist(&e, 300) }),
            },
        }
    };
    out["account"] = json!(a.id);
    out["provider"] = json!(AGY_NAME);
    out["label"] = json!(out["email"].as_str().map(str::to_string).unwrap_or_else(|| a.display()));
    out["observed_at"] = json!(iso(Utc::now()));
    let raw_fresh = out.clone();
    if !fresh_agy_healthy(&raw_fresh) && !raw_fresh["error"].as_str().is_some_and(|s| s.starts_with("Waiting for you to sign in to Windows")) {
        crate::providers::agy_auth::note_unhealthy(engine, &login);
    }
    // Update the usage cache before clearing marks / thawing frozen seats.
    let retained = engine.usage.retain_last_good(&key, out);
    if raw_fresh["available"] == true {
        crate::account_marks::profile_usage(engine, "google", a.config_dir.as_deref(), observed, &raw_fresh).await;
    }
    crate::providers::agy_auth::wake_if_newly_held(engine, &login).await;
    retained
}

#[nolog]
async fn agy_usage(engine: &Engine, exe: &Path, login: &crate::providers::agy_auth::Login, user_forced: bool) -> Result<Value, String> {
    // Run guarded silent auth check first (reuses recent passing check within TTL;
    // on a fresh/revalidated stamp, ensures check precedes version and /usage).
    // On an explicit user Refresh, permits one rate-limited read-only
    // `agy login --status` recheck of a non-prompted `untrusted` latch before
    // any `/usage` command is ever launched.
    let preflight = if user_forced {
        crate::providers::agy_auth::user_preflight_for(engine, exe, login).await
    } else {
        crate::providers::agy_auth::preflight_for(engine, exe, login).await
    };
    if let Err(e) = preflight {
        return Ok(e.reading());
    }
    // only builds verified to answer /usage without a model turn (cached per binary path + mtime)
    let version = crate::providers::agy_auth::version_cached(engine, exe).await.unwrap_or_default();
    let parts: Vec<u64> = version
        .split(|c: char| !c.is_ascii_digit())
        .filter(|s| !s.is_empty())
        .take(3)
        .filter_map(|s| s.parse().ok())
        .collect();
    if parts.len() < 3 || (parts[0], parts[1], parts[2]) < (1, 2, 0) {
        return Err(format!("this Antigravity build ({}) is not verified to read usage without a turn", version.trim()));
    }
    let dir = engine.cfg.path("diagnostics").join("agy-probe");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    // a fresh log per probe: it names the account the CLI signed in as
    let log = match login.account() {
        None => dir.join("usage-probe.log"),
        Some(id) => dir.join(format!("usage-probe-{}.log", id.replace(|c: char| !c.is_ascii_alphanumeric() && c != '-', "_"))),
    };
    let _ = std::fs::remove_file(&log);
    let mut cmd = tokio::process::Command::new(exe);
    cmd.arg("--log-file")
        .arg(&log)
        .args(["--print", "/usage", "--output-format", "json", "--print-timeout", "20s"])
        .current_dir(&dir)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true)
        .env("AGY_CLI_DISABLE_AUTO_UPDATE", "true");
    for (k, _) in std::env::vars() {
        if crate::runtime::agy::is_scrubbed_env_key(&k) {
            cmd.env_remove(&k);
        }
    }
    crate::winproc::no_window(&mut cmd);
    let o = match crate::providers::agy_auth::checked_output_for(engine, exe, cmd, Duration::from_secs(30), login).await {
        Ok(o) => o,
        Err(e) => return Ok(e.reading()),
    };
    let stdout = String::from_utf8_lossy(&o.stdout);
    let result = stdout
        .lines()
        .rev()
        .filter_map(|l| serde_json::from_str::<Value>(l.trim()).ok())
        .find(|v| v.is_object())
        .ok_or_else(|| format!("no JSON result (exit {:?}): {}", o.status.code(), gist(&String::from_utf8_lossy(&o.stderr), 200)))?;
    let log_text = std::fs::read_to_string(&log).unwrap_or_default();
    agy_result(&result, &log_text)
}

/// Structured provider JSON and CLI logs can contain secrets in arbitrary
/// fields. Parse them without invocation-logging arguments or return values.
#[nolog]
fn agy_result(result: &Value, log: &str) -> Result<Value, String> {
    let r = if result["result"].is_object() { &result["result"] } else { result };
    if r["status"].as_str().map(|s| s.to_uppercase()) != Some("SUCCESS".into()) {
        return Err("Antigravity /usage did not report success".into());
    }
    let zero = ["input_tokens", "output_tokens", "thinking_tokens", "cache_read_tokens", "total_tokens"]
        .iter()
        .all(|k| r["usage"][*k].as_f64() == Some(0.0));
    if r["conversation_id"] != json!("") || r["num_turns"] != json!(0) || !zero {
        return Err("Antigravity /usage was not verified as a zero-token command".into());
    }
    let data = r.pointer("/command/data").filter(|_| r.pointer("/command/name") == Some(&json!("usage"))).ok_or("no structured /usage data")?;
    let mut limits = Vec::new();
    for g in data["groups"].as_array().cloned().unwrap_or_default() {
        let gname = g["name"].as_str().map(str::trim).filter(|s| !s.is_empty()).unwrap_or("Antigravity models").to_string();
        for b in g["buckets"].as_array().cloned().unwrap_or_default() {
            let Some(rem) = b["remaining_fraction"].as_f64().filter(|r| (0.0..=1.0).contains(r)) else { continue };
            let pct = ((1.0 - rem) * 100.0 * 1e6).round() / 1e6;
            let raw = b["name"].as_str().unwrap_or("usage limit").trim();
            let label = raw.trim_end_matches(" limit remaining").trim_end_matches(" Limit Remaining").trim();
            let label = if label.is_empty() { "usage limit" } else { label };
            let kind = match b["window"].as_str().unwrap_or("").to_lowercase().as_str() {
                "5h" | "5hr" | "5-hour" | "five-hour" => "session",
                "weekly" | "week" | "7d" | "7-day" => "weekly_scoped",
                _ => "antigravity_window",
            };
            limits.push(json!({
                "kind": kind, "group": b["id"].as_str().unwrap_or(label), "percent": pct, "severity": severity(pct),
                "resets_at": b["reset_time"], "is_active": pct >= 100.0, "model": gname, "label": format!("{gname} · {label}"),
            }));
        }
    }
    let mut out = json!({ "available": !limits.is_empty(), "limits": limits });
    if let Some(t) = data["tier"].as_str().or_else(|| r["tier"].as_str()).filter(|t| !t.is_empty()) {
        out["tier"] = json!(t);
        out["plan"] = json!(t);
    }
    if let Some(email) = agy_log_email(log) {
        out["email"] = json!(email);
    }
    Ok(out)
}

/// The account an Antigravity CLI run signed in as, from its own log (as 3.x
/// read it): "authenticated successfully as <email>", or the auth result line.
#[nolog]
fn agy_log_email(log: &str) -> Option<String> {
    static RES: std::sync::LazyLock<[regex::Regex; 2]> = std::sync::LazyLock::new(|| {
        [
            regex::Regex::new(r"authenticated successfully as (\S+@\S+)").unwrap(),
            regex::Regex::new(r"(?i)applyAuthResult:\s*email=([^,\s]+)").unwrap(),
        ]
    });
    RES.iter()
        .find_map(|re| re.captures(log).map(|c| c[1].trim_end_matches(['.', ',', ';', ')']).to_string()))
        .filter(|e| e.contains('@'))
}

// ------------------------------------------------------------ Muse

/// `muse:<login root>`: the cache key of one Muse login (None: the user's own).
pub fn muse_key(root: Option<&str>) -> String {
    format!("muse:{}", root.unwrap_or("~"))
}

#[nolog]
pub fn forget_muse(engine: &Engine, root: Option<&str>) {
    // The native lane has no removable registry account.
    if root.is_some() {
        let key = muse_key(root);
        engine.usage.cache.pin().remove(&key);
        engine.usage.auth.pin().remove(&key);
    }
}

/// A managed Muse login is probed at most this often; its live sessions'
/// `usage/changed` keep it current in between.
const MUSE_PROBE_EVERY: Duration = Duration::from_secs(300);

/// Muse's usage document (`usage/read`'s `usage`, `usage/changed`'s params)
/// as usage bars: the rolling `window` (300 min measured on 1.4.6) and
/// `weekly`. A window Muse did not report is unknown, never zero; the
/// opaque `tier` id is not a plan name and is not shown. `observed_model`
/// is the model a live session ran when Muse reported it (None from a
/// metadata host): Muse does not say which models a window covers.
#[nolog]
pub fn muse_limits(raw: &Value, observed_model: Option<&str>) -> Value {
    let mut limits = Vec::new();
    for slot in ["window", "weekly"] {
        let w = &raw[slot];
        let Some(pct) = w["usedPercent"].as_f64().filter(|p| p.is_finite()) else { continue };
        let mins = w["windowDurationMins"].as_i64().filter(|m| *m > 0);
        let kind = if slot == "weekly" || mins.is_some_and(|m| m >= 6 * 1440) { "weekly_all" } else { "session" };
        limits.push(json!({
            "kind": kind, "group": slot, "percent": pct, "severity": severity(pct.clamp(0.0, 100.0)),
            "resets_at": w["resetsAtMs"].as_i64().and_then(|ms| epoch_iso(ms.div_euclid(1000))),
            "is_active": pct >= 100.0, "model": null, "observed_model": observed_model,
            "label": if slot == "weekly" { "weekly".to_string() } else { duration_label(mins) },
        }));
    }
    json!({ "available": !limits.is_empty(), "limits": limits })
}

/// Record one Muse usage observation of the login at `root` (a live
/// session's `usage/changed`, or a metadata host's cached `usage/read`),
/// dated by Muse's own `observedAtMs`. An undated or windowless document is
/// no reading. True when it became the lane's latest reading.
#[nolog]
pub async fn muse_observed(engine: &Arc<Engine>, root: Option<&str>, raw: &Value, observed_model: Option<&str>) -> bool {
    let Some(observed) = raw["observedAtMs"].as_i64().and_then(DateTime::from_timestamp_millis) else { return false };
    let observed = observed.min(Utc::now());
    let mut out = muse_limits(raw, observed_model);
    if out["available"] != true {
        return false;
    }
    out["account"] = json!(crate::org_accounts::primary(crate::providers::catalog::MUSE));
    out["provider"] = json!(MUSE_NAME);
    if root.is_none() {
        let email = engine.providers.state.load().muse.email.clone();
        out["label"] = json!(email.clone().unwrap_or_else(|| "signed-in account".into()));
        out["email"] = json!(email);
    }
    out["observed_at"] = json!(iso(observed));
    match muse_cache::persist(engine, root, &out, observed).await {
        Ok(true) => {},
        Ok(false) => return false,
        Err(error) => {
            tracing::warn!(error = %error, "could not persist Muse usage reading");
            return false;
        }
    }
    crate::account_marks::profile_usage(engine, crate::providers::catalog::MUSE, root, observed, &out).await;
    true
}

/// What one metadata host said about the login at `root`: signed out, its
/// cached usage observation, or that Muse has observed none yet.
#[nolog]
pub async fn muse_probed(engine: &Arc<Engine>, root: Option<&str>, probe: &crate::providers::muse_models::MuseProbe) {
    let key = muse_key(root);
    if probe.account_state.as_deref() == Some("loggedOut") {
        engine.usage.put(&key, &json!({ "available": false, "provider": MUSE_NAME,
            "error": "Muse Code is not signed in for this account", "reauth_required": true,
            "reauth_evidence": "not_connected", "observed_at": iso(Utc::now()) }));
        return;
    }
    let observed = match &probe.usage {
        Some(u) => muse_observed(engine, root, u, None).await,
        None => false,
    };
    if !observed && engine.usage.cached(&key).is_none() {
        engine.usage.put(&key, &json!({ "available": false, "provider": MUSE_NAME,
            "error": "Muse has not reported usage for this account yet; it reports usage after a turn" }));
    }
    if root.is_none() {
        // Discovery publishes providers.state only after this callback. Use
        // this probe's identity even if usage/read was absent or unchanged.
        engine.usage.muse_identity(&key, probe.label.as_deref());
    }
}

/// One Muse login's usage (`root` None: the user's own): the latest
/// observation, as Muse dated it. The user's own login is read by provider
/// discovery every 5 minutes (and at once when `force`); a managed login by
/// its own metadata host, at most every 5 minutes.
#[nolog]
pub async fn muse(engine: &Arc<Engine>, account: &str, root: Option<&str>, force: bool) -> Value {
    let key = muse_key(root);
    let Some(_guard) = engine.usage.reserve(&key) else { return engine.usage.busy_reading(&key) };
    muse_read(engine, account, root, force).await
}

#[nolog]
async fn muse_read(engine: &Arc<Engine>, account: &str, root: Option<&str>, force: bool) -> Value {
    let key = muse_key(root);
    // a rig run's canned reading stands in for Muse's; without one the rig's
    // fake host is read like the real one (its usage/read and usage/changed)
    if let Some(v) = crate::rig::usage("muse", root).filter(crate::rig::canned_reading) {
        engine.usage.put(&key, &v);
        crate::account_marks::profile_history(engine, crate::providers::catalog::MUSE, root, Utc::now(), &v).await;
        return v;
    }
    let probe_key = format!("probe:{key}");
    if force || engine.usage.cooling(&probe_key).is_none() {
        match root {
            None if force => crate::providers::refresh_muse(engine).await,
            None => {}
            Some(dir) => {
                engine.usage.cooldown.pin().insert(probe_key, Instant::now() + MUSE_PROBE_EVERY);
                match crate::providers::muse_probe_login(engine, Some(dir)).await {
                    Ok(probe) => {
                        // the same read says what this login offers (placement checks)
                        crate::providers::muse_login_seen(engine, account, Ok(&probe));
                        muse_probed(engine, root, &probe).await
                    }
                    Err(e) => {
                        crate::providers::muse_login_seen(engine, account, Err(gist(&format!("{e:#}"), 200)));
                        tracing::info!(account, error = %gist(&format!("{e:#}"), 200), "Muse usage probe failed")
                    }
                }
            }
        }
    }
    let mut out = engine.usage.cached(&key)
        .unwrap_or_else(|| json!({ "available": false, "provider": MUSE_NAME, "error": NOT_YET }));
    out["account"] = json!(account);
    out
}

/// Push the user's own Muse lane as it stands (after a live observation).
#[logged]
pub fn muse_publish(engine: &Engine) {
    if let Some(v) = engine.usage.cached(&muse_key(None)) {
        publish(engine, crate::providers::catalog::MUSE, &v);
    }
}

// ------------------------------------------------------------ OpenRouter

/// Read every stored OpenRouter key again and push them alike: every key's
/// reading by its id (`openrouter_keys_usage`), their combined peek
/// (`openrouter_usage_peek`) and the panel's document. The usage loop does
/// this every 5 minutes; a refused turn at once.
#[logged]
pub async fn refresh_openrouter(engine: &Engine, force: bool) {
    let keys = crate::openrouter::keys(engine);
    let mut by_lane = serde_json::Map::new();
    for a in &keys {
        let mut named = openrouter_key_usage(engine, &a.id, force).await;
        named["name"] = json!(crate::openrouter::display(engine, a));
        by_lane.insert(a.id.clone(), named);
    }
    engine.app.set_value("openrouter_keys_usage", Value::Object(by_lane));
    engine.app.set_value("openrouter_usage_peek", openrouter_peek(engine, &keys));
    crate::openrouter::publish(engine).await;
}

/// The usage button's OpenRouter peek: every key's cached limits together,
/// so whichever key is nearest a wall is what glows. Never a fetch.
#[nolog]
pub fn openrouter_peek(engine: &Engine, keys: &[crate::accounts::AccountInfo]) -> Value {
    let peeks: Vec<Value> = keys.iter().map(|a| engine.usage.peek(&a.id, "openrouter")).collect();
    let live: Vec<&Value> = peeks.iter().filter(|p| p["available"] == json!(true)).collect();
    if live.is_empty() {
        return json!({ "available": false, "provider": "openrouter" });
    }
    let limits: Vec<Value> = live.iter().flat_map(|p| p["limits"].as_array().cloned().unwrap_or_default()).collect();
    let age = live.iter().filter_map(|p| p["age"].as_u64()).max();
    json!({ "available": true, "provider": "openrouter", "limits": limits, "age": age })
}

/// `GET /api/openrouter/usage`: every key's credit standing by its id, read
/// alike (cached unless forced). Not logged: a reading can carry the
/// provider's own error text (`openrouter_key_usage` logs a safe summary).
#[nolog]
pub async fn openrouter(engine: &Engine, force: bool) -> Value {
    refresh_openrouter(engine, force).await;
    let keys: serde_json::Map<String, Value> = crate::openrouter::keys(engine).iter()
        .filter_map(|a| openrouter_reading(engine, &a.id).map(|v| (a.id.clone(), v)))
        .collect();
    let available = keys.values().any(|v| v["available"] == json!(true));
    json!({ "provider": "OpenRouter", "available": available, "keys": keys })
}

/// One OpenRouter key's last cached reading, by its id (its lane). Never a
/// fetch.
#[nolog]
pub fn openrouter_reading(engine: &Engine, lane: &str) -> Option<Value> {
    engine.usage.claude_last.pin().get(lane).cloned()
        .or_else(|| engine.usage.cache.pin().get(lane).map(|c| c.data.clone()))
}

/// One OpenRouter key's credit standing, cached and recorded under its id
/// (its lane). The public
/// reader; `openrouter_key_read` is the read itself (a probe reservation
/// per lane wraps it here, not there). Not logged: a reading can carry the
/// provider's own error text; one safe line says what came back.
#[nolog]
pub async fn openrouter_key_usage(engine: &Engine, id: &str, force: bool) -> Value {
    let lane = id.to_string();
    let Some(_guard) = engine.usage.reserve(&lane) else { return engine.usage.busy_reading(&lane) };
    let v = openrouter_key_read(engine, id, force).await;
    tracing::info!(lane = %lane, available = v["available"] == json!(true), error = v["error"].is_string(),
                   detail = v["detail"].is_string(), reauth = v["reauth_required"] == json!(true), "OpenRouter key usage read");
    v
}

/// How often one read tries again when the key it read with was replaced
/// before the answer came back.
const OPENROUTER_REPLACED_RETRIES: usize = 2;

#[nolog]
async fn openrouter_key_read(engine: &Engine, id: &str, force: bool) -> Value {
    let lane = id.to_string();
    // rig mode: a canned reading stands in for the check, cache included;
    // without one the key check below is the rig's canned one too (never the
    // network), so a rig proof reads each key through the real derivation
    if let Some(v) = crate::rig::usage(&lane, None).filter(crate::rig::canned_reading) {
        return engine.usage.retain_last_good(&lane, v);
    }
    if !force {
        if let Some(v) = engine.usage.fresh(&lane, Duration::from_secs(60)) {
            return v;
        }
    }
    // the key and its replacement generation are read together, and the
    // generation again once the answer is in: an answer for a key replaced
    // (or removed) meanwhile describes a credential no longer stored, so it
    // is never cached or recorded; the read starts over on the new key
    let mut attempt = 0;
    let (observed, mut out) = loop {
        let observed = Utc::now();
        let Some((key, generation)) = crate::openrouter::key_with_generation(engine, id).await else {
            break (observed, json!({ "available": false, "error": "no API key — add one in App settings › Providers",
                                     "reauth_evidence": "not_connected" }));
        };
        let out = match openrouter_fetch(&lane, &key).await {
            Ok(v) => v,
            Err(e) => json!({ "available": false, "error": "OpenRouter usage check failed", "detail": gist(&e, 300) }),
        };
        drop(key);
        if crate::openrouter::generation(engine, id).await == Some(generation) {
            break (observed, out);
        }
        attempt += 1;
        if attempt > OPENROUTER_REPLACED_RETRIES {
            tracing::info!(lane = %lane, "OpenRouter key replaced during every read; nothing recorded");
            return json!({ "available": false, "account": lane, "key_id": id, "provider": "OpenRouter",
                           "error": "the key was replaced while it was being read; read again" });
        }
        tracing::info!(lane = %lane, attempt, "OpenRouter key replaced during the read; reading the stored key again");
    };
    out["account"] = json!(lane);
    out["key_id"] = json!(id);
    out["provider"] = json!("OpenRouter");
    if out.get("label").and_then(Value::as_str).is_none() {
        out["label"] = json!("OpenRouter API key");
    }
    out["observed_at"] = json!(iso(Utc::now()));
    crate::usage_history::record(engine, &lane, "openrouter", observed, &out).await;
    engine.usage.retain_last_good(&lane, out)
}

async fn openrouter_fetch(lane: &str, key: &str) -> Result<Value, String> {
    match crate::openrouter::key_standing(lane, key).await {
        Err((true, e)) => Ok(json!({ "available": false, "error": e, "reauth_required": true, "reauth_evidence": "measured_403" })),
        Err((false, e)) => Err(e),
        Ok(ks) => {
            let own = ks.get("label").and_then(Value::as_str).filter(|s| !s.is_empty());
            let label = own.unwrap_or("OpenRouter API key");
            let mut out = json!({ "available": true, "label": label, "key_label": own, "limits": openrouter_limits(&ks) });
            if ks.get("is_free_tier") == Some(&json!(true)) {
                out["plan"] = json!("free tier");
            }
            Ok(out)
        }
    }
}

/// OpenRouter's one usage row, as 3.x derived it. A prepaid credit balance
/// has no rolling window, so no reset time is ever invented: with a spend
/// cap on the key the row is spend ÷ cap; without one it states the credits
/// used and the remaining balance; with neither, what the key reports.
#[nolog]
fn openrouter_limits(ks: &serde_json::Map<String, Value>) -> Vec<Value> {
    let f = |k: &str| ks.get(k).and_then(Value::as_f64).filter(|x| x.is_finite());
    let Some(usage) = f("usage") else { return Vec::new() };
    let balance = match (f("total_credits"), f("total_usage")) {
        (Some(t), Some(u)) => Some((t - u).max(0.0)),
        _ => None,
    };
    let row = |percent: Option<f64>, severity: &str, active: bool, label: String| {
        json!({ "kind": "usage", "group": "credits", "percent": percent, "severity": severity, "resets_at": null,
                "is_active": active, "model": null, "label": label, "amount": usage, "unit": "USD" })
    };
    if let Some(limit) = f("limit").filter(|l| *l > 0.0) {
        let percent = (usage / limit * 100.0).clamp(0.0, 100.0);
        let mut label = format!("${usage:.2} of ${limit:.2} spend cap");
        if let Some(b) = balance {
            // the prepaid balance is the OpenRouter account's, shared by
            // every key of it (ruling 2026-10-11: say so on each key's row)
            label.push_str(&format!(" · ${b:.2} account balance"));
        } else if let Some(rem) = f("limit_remaining") {
            label.push_str(&format!(" · ${rem:.2} remaining"));
        }
        if let Some(cadence) = ks.get("limit_reset").and_then(Value::as_str).map(str::trim).filter(|c| !c.is_empty()) {
            label.push_str(&format!(" · renews {cadence}"));
        }
        let active = percent >= 100.0 || balance.map(|b| b <= 0.0).unwrap_or(false);
        return vec![row(Some(percent), if active { "critical" } else { severity(percent) }, active, label)];
    }
    if let Some(b) = balance {
        let active = b <= 0.0;
        let sev = if active { "critical" } else if b <= 1.0 { "warning" } else { "normal" };
        return vec![row(None, sev, active, format!("${usage:.2} credits used · ${b:.2} account balance"))];
    }
    vec![row(None, "normal", false, format!("${usage:.2} spent · no spend cap"))]
}

// ------------------------------------------------------------ model servers

/// Ask every enabled language-model server for its usage windows (see
/// `langserver_usage`) and push what answers as `langserver_usage`, by server
/// id. Only a connection with something to show has an entry; the usage loop
/// does this on its ordinary cadence.
#[logged]
pub async fn refresh_langservers(engine: &Engine) {
    let mut by_id = serde_json::Map::new();
    for srv in crate::langserver::servers(engine).iter().filter(|s| s["enabled"].as_bool() != Some(false)) {
        let id = srv["id"].as_str().unwrap_or("");
        let lane = format!("langserver:{id}");
        let key = crate::langserver::key(engine, id).await;
        match langserver_usage::read_server(&engine.usage, srv, key.as_deref()).await {
            Some(v) => {
                engine.usage.put(&lane, &v);
                by_id.insert(id.to_string(), v);
            }
            None => { engine.usage.cache.pin().remove(&lane); }
        }
    }
    engine.app.set_value("langserver_usage", Value::Object(by_id));
}

/// The cached readings of the model servers that have one, by server id: what
/// `langserver_usage` pushes, and `GET /api/langservers/usage` answers. Never a fetch.
#[nolog]
pub fn langserver_readings(engine: &Engine) -> Value {
    let pin = engine.usage.cache.pin();
    let mut out = serde_json::Map::new();
    for srv in crate::langserver::servers(engine).iter().filter(|s| s["enabled"].as_bool() != Some(false)) {
        let id = srv["id"].as_str().unwrap_or("");
        if let Some(c) = pin.get(&format!("langserver:{id}")) {
            out.insert(id.to_string(), c.data.clone());
        }
    }
    Value::Object(out)
}

// ------------------------------------------------------------ API-key accounts

/// A metered key account's spend so far (local metering is the figure).
#[logged]
pub async fn apikey_spend(engine: &Engine, account: &str) -> Value {
    let key = format!("apikey:{account}");
    let Some(_guard) = engine.usage.reserve(&key) else { return engine.usage.busy_reading(&key) };
    apikey_spend_read(engine, account).await
}

#[logged]
async fn apikey_spend_read(engine: &Engine, account: &str) -> Value {
    let row = match engine.db.get().await {
        Ok(c) => c.query_opt(
                "SELECT usd_total::float8, turns, extract(epoch FROM since)::float8, extract(epoch FROM updated_at)::float8
                   FROM ot.account_spend WHERE account = $1",
                &[&account],
            )
            .await.map_err(|_| ()),
        Err(_) => Err(()),
    };
    let mut out = match row {
        Ok(Some(r)) => json!({ "available": true, "mode": "apikey", "currency": "USD", "limits": [],
            "spend": { "usd_total": r.get::<_, f64>(0), "turns": r.get::<_, i32>(1),
                           "since": r.get::<_, Option<f64>>(2).map(|x| x as i64), "updated_at": r.get::<_, Option<f64>>(3).map(|x| x as i64) } }),
        Ok(None) => json!({"available":false,"mode":"apikey","reason":"no_recorded_spend","limits":[]}),
        Err(()) => json!({"available":false,"mode":"apikey","reason":"failed","limits":[]}),
    };
    out["observed_at"] = json!(iso(Utc::now()));
    engine.usage.put(&format!("apikey:{account}"), &out);
    out
}

/// Refresh under a permit already obtained by the tool. Public readers take
/// this same reservation; calling the inner reader avoids reacquiring it.
#[logged]
pub async fn refresh_permitted(engine: &Arc<Engine>, provider: &str, account: &str, folder: Option<&str>, apikey: bool) -> bool {
    // Preserve registered()'s rehearsal isolation: an imported scratch row
    // cannot make this path open another data root's sign-in.
    if crate::mailhub::safe_start() && folder.is_some_and(|dir| {
        let canon = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
        !canon(Path::new(dir)).starts_with(canon(&engine.cfg.data_root))
    }) {
        return false;
    }
    let out = if apikey { apikey_spend_read(engine, account).await } else {
        match provider {
            "claude" => claude_read(engine, folder, false).await,
            "openai" => codex_read(engine, account, folder, false).await,
            "google" => {
                let secondary = engine.accounts.view().get(account).cloned()
                    .filter(|a| crate::providers::agy_auth::login_of(&engine.accounts.view(), Some(&a.id)) != crate::providers::agy_auth::Login::Primary);
                match secondary {
                    Some(a) => antigravity_account_read(engine, &a, false, false).await,
                    None => antigravity_read(engine, false, false).await,
                }
            }
            // a key row's id
            "openrouter" => openrouter_key_read(engine, account, false).await,
            "muse" => muse_read(engine, account, folder, true).await,
            _ => return false,
        }
    };
    // Match existing successful-probe history behavior, no transaction spans
    // provider I/O. Primary readers record their own history already.
    if apikey {
        crate::usage_history::record(engine, account, provider, Utc::now(), &out).await;
    }
    out["available"] == true && out["error"].is_null()
        && out["reauth_required"] != true && out["reauth_evidence"] != "not_connected"
}

// ------------------------------------------------------------ what the windows read

/// One registry account's readout and standing (`registered_usage[id]`).
#[nolog]
pub async fn registered(engine: &Arc<Engine>, a: &crate::accounts::AccountInfo, force: bool) -> Value {
    registered_with(engine, a, force, force).await
}

#[nolog]
async fn registered_with(engine: &Arc<Engine>, a: &crate::accounts::AccountInfo, force: bool, user_forced: bool) -> Value {
    // a scratch copy's accounts can name another data folder's sign-ins (the
    // live install's): a safe-start engine never reads or refreshes those
    let foreign = a.config_dir.as_deref().map(|d| {
        let canon = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
        !canon(Path::new(d)).starts_with(canon(&engine.cfg.data_root))
    });
    if crate::mailhub::safe_start() && foreign == Some(true) {
        return json!({ "available": false, "account": a.id, "provider": a.provider, "label": a.display(),
                       "error": "not read in safe start: this account's sign-in belongs to another data folder" });
    }
    let mut u = if a.provider == crate::providers::catalog::OPENROUTER {
        openrouter_key_usage(engine, &a.id, force).await
    } else if a.is_apikey() {
        let spend = apikey_spend(engine, &a.id).await;
        crate::usage_history::record(engine, &a.id, &a.provider, Utc::now(), &spend).await;
        spend
    } else {
        match a.provider.as_str() {
            "claude" => claude(engine, a.config_dir.as_deref(), force).await,
            "openai" => codex(engine, &a.id, a.config_dir.as_deref(), force).await,
            "google" => if user_forced {
                antigravity_account(engine, a, force).await
            } else {
                antigravity_account_background(engine, a, force).await
            },
            "muse" => muse(engine, &a.id, a.config_dir.as_deref(), force).await,
            _ => json!({ "available": false }),
        }
    };
    let view = engine.accounts.view();
    let row = crate::accounts::row(view.get(&a.id).unwrap_or(a), Vec::new(), chrono::Utc::now());
    u["account"] = json!(a.id);
    u["label"] = json!(a.display());
    u["provider"] = json!(a.provider);
    u["standing"] = row["standing"].clone();
    u["enabled"] = json!(a.enabled);
    u
}

/// Push a lane's readout and its cache-only peek to every window.
#[nolog]
pub fn publish(engine: &Engine, lane: &str, value: &Value) {
    let (key, peek_key, cache, provider) = match lane {
        "claude" => ("usage", "usage_peek", claude_key(None), "claude"),
        "openai" => ("codex_usage", "codex_usage_peek", codex_key(None), "openai"),
        "google" => ("antigravity_usage", "antigravity_usage_peek", "agy".to_string(), "google"),
        "muse" => ("muse_usage", "muse_usage_peek", muse_key(None), "muse"),
        _ => return,
    };
    engine.app.set_value(key, value.clone());
    engine.app.set_value(peek_key, engine.usage.peek(&cache, provider));
}

/// How often a lane is read (3.x parity, supervisor `_warm_interval` plus the
/// modal's 60 s poll): paced by how close the lane is to a wall, 5 min under
/// 80 %, 2 min from 80 %, 45 s from 95 %; and a minute at most while a window
/// is open, because the windows read the pushed values and nothing else.
/// `idle_cap` keeps 4.x's own idle cadence where it was already faster (Claude 2 min).
#[nolog]
fn lane_every(pressure: f64, window_open: bool, idle_cap: u64) -> u64 {
    let paced = if pressure >= 95.0 { 45 } else if pressure >= 80.0 { 120 } else { 300 }.min(idle_cap);
    if window_open { paced.min(60) } else { paced }
}

/// Whether `resets_at` is a real (post-epoch) reset timestamp that has passed.
/// Unstarted 0% Antigravity windows carry `1970-01-01T00:00:00Z` (epoch 0),
/// which is not an expired window waiting for a fresh reading.
#[nolog]
fn is_passed_reset(resets_at: Option<&str>, grace_secs: i64, now: DateTime<Utc>) -> bool {
    resets_at
        .and_then(crate::util::parse_ts)
        .is_some_and(|t| t.timestamp() > 0 && t + chrono::Duration::seconds(grace_secs) <= now)
}

/// Subprocess-backed Antigravity lane cadence: pace by what its windows need
/// rather than forcing a 60 s subprocess spawn whenever a window is open.
#[nolog]
fn agy_lane_every(pressure: f64, reset_soon: bool, idle_cap: u64) -> u64 {
    let paced = if pressure >= 95.0 { 45 } else if reset_soon { 60 } else if pressure >= 80.0 { 120 } else { 300 };
    paced.min(idle_cap)
}

/// Whether any active (percent > 0) window on `key` has a real reset within
/// `within_secs` from now.
#[nolog]
fn lane_reset_soon(engine: &Engine, key: &str, within_secs: i64) -> bool {
    let pin = engine.usage.cache.pin();
    let Some(c) = pin.get(key) else { return false };
    let now = Utc::now();
    let horizon = now + chrono::Duration::seconds(within_secs);
    c.data["limits"].as_array().into_iter().flatten().any(|l| {
        l["percent"].as_f64().is_some_and(|p| p > 0.0)
            && l["resets_at"].as_str().and_then(crate::util::parse_ts).is_some_and(|t| t.timestamp() > 0 && t > now && t <= horizon)
    })
}

/// The lane's cached readout: its highest used percent, and whether a window
/// it showed has already reset (a reset five seconds past, 3.x `RESET_LAG`).
#[nolog]
fn lane_state(engine: &Engine, key: &str) -> (f64, bool) {
    let pin = engine.usage.cache.pin();
    let Some(c) = pin.get(key) else { return (0.0, false) };
    let now = Utc::now();
    let limits = c.data["limits"].as_array().cloned().unwrap_or_default();
    let pressure = limits.iter().filter_map(|l| l["percent"].as_f64()).fold(0.0, f64::max);
    let passed = limits.iter().any(|l| is_passed_reset(l["resets_at"].as_str(), 5, now));
    (pressure, passed)
}

/// Is this lane due? Its cadence has run out, or a window it showed reset and
/// the readout has not caught up: re-ask every 10 s, at most four times in a
/// row (3.x `WARM_MIN_SLEEP` / `RESET_RECHECKS`), then fall back to the cadence.
#[nolog]
fn lane_due(engine: &Engine, last: &mut std::collections::HashMap<&'static str, Instant>,
            misses: &mut std::collections::HashMap<&'static str, u8>, lane: &'static str, key: &str, idle_cap: u64) -> bool {
    lane_due_at(engine, last, misses, lane, key, idle_cap, crate::appfeed::windows_open() > 0)
}

#[nolog]
fn lane_due_at(engine: &Engine, last: &mut std::collections::HashMap<&'static str, Instant>,
               misses: &mut std::collections::HashMap<&'static str, u8>, lane: &'static str, key: &str, idle_cap: u64,
               window_open: bool) -> bool {
    let (pressure, passed) = lane_state(engine, key);
    let every = if lane == "google" {
        agy_lane_every(pressure, lane_reset_soon(engine, key, 120), idle_cap)
    } else {
        lane_every(pressure, window_open, idle_cap)
    };
    let since = last.get(lane).map(|t| t.elapsed());
    let Some(since) = since else { return true };
    if since >= Duration::from_secs(every) {
        misses.insert(lane, 0);
        return true;
    }
    let m = misses.get(lane).copied().unwrap_or(0);
    if passed && m < 4 && since >= Duration::from_secs(10) {
        misses.insert(lane, m + 1);
        return true;
    }
    if !passed {
        misses.insert(lane, 0);
    }
    false
}

/// Keep the usage the windows show fresh: the four provider lanes, their
/// peeks (the usage button's glow) and every registered account. The
/// windows never poll; they read these pushed values.
#[logged]
pub fn start(engine: &std::sync::Arc<Engine>) {
    let eng = engine.clone();
    tokio::spawn(async move {
        let mut last: std::collections::HashMap<&'static str, Instant> = std::collections::HashMap::new();
        let mut misses: std::collections::HashMap<&'static str, u8> = std::collections::HashMap::new();
        let mut registered = serde_json::Map::new();
        tokio::time::sleep(Duration::from_secs(if crate::rig::active() { 1 } else { 5 })).await;
        loop {
            publish_due(&eng, &mut last, &mut misses, &mut registered).await;
            tokio::select! {
                _ = tokio::time::sleep(Duration::from_secs(10)) => {}
                _ = eng.shutdown.cancelled() => break,
            }
        }
    });
}

#[nolog] // registered values contain provider readouts; never serialize them to logs
async fn publish_due(engine: &std::sync::Arc<Engine>, last: &mut std::collections::HashMap<&'static str, Instant>,
                     misses: &mut std::collections::HashMap<&'static str, u8>, map: &mut serde_json::Map<String, Value>) {
    // a rig engine reads only the canned readings: the three lanes, nothing else
    let rig = crate::rig::active();
    let due = |last: &std::collections::HashMap<&'static str, Instant>, k: &str, every: u64| {
        last.get(k).map(|t| t.elapsed() >= Duration::from_secs(every)).unwrap_or(true)
    };
    let st = engine.providers.state.load_full();
    if (rig || st.claude.installed) && (engine.usage.claude_retry_due(&claude_key(None), Instant::now())
        || lane_due(engine, last, misses, "claude", &claude_key(None), 120)) {
        let v = claude(engine, None, false).await;
        publish(engine, "claude", &v);
        // A retained/floor read is not a probe. Do not postpone the next
        // due pass by another whole cadence after a quiet floor hit.
        if let Some(at) = engine.usage.claude_attempts.pin().get(&claude_key(None)).copied() {
            last.insert("claude", at);
        }
    }
    if (rig || st.codex.installed) && lane_due(engine, last, misses, "openai", &codex_key(None), 300) {
        let v = codex(engine, "openai/primary", None, false).await;
        publish(engine, "openai", &v);
        last.insert("openai", Instant::now());
    }
    let agy_changed = st.agy.installed && crate::providers::agy_auth::changed(engine);
    let agy_recover_due = st.agy.installed
        && crate::providers::agy_auth::is_unhealthy(engine, &crate::providers::agy_auth::Login::Primary)
        && due(last, "google", 60);
    if (rig || st.agy.installed) && (agy_changed || agy_recover_due || lane_due(engine, last, misses, "google", "agy", 300)) {
        let before = engine.usage.peek("agy", "google");
        let signed_out_before = engine.usage.cached_reauth_required("agy") == Some(true);
        if signed_out_before || before["available"] != true || !before["error"].is_null() {
            crate::providers::agy_auth::note_unhealthy(engine, &crate::providers::agy_auth::Login::Primary);
        }
        let v = antigravity_background(engine, agy_changed || agy_recover_due).await;
        publish(engine, "google", &v);
        // A known full group becoming usable, or a healthy read after an outage/sign-out,
        // releases mail held at the turn gate once per recovery.
        let quota_recovered = quota_window_recovered(&before, &v);
        let net_or_auth_recovered = fresh_agy_healthy(&v)
            && crate::providers::agy_auth::take_recovery_wake(engine, &crate::providers::agy_auth::Login::Primary, false);
        if net_or_auth_recovered {
            crate::runtime::recovery::clear_google_parked_login(engine, &crate::providers::agy_auth::Login::Primary).await;
        }
        if quota_recovered || net_or_auth_recovered {
            crate::accounts::wake_waiting(engine, crate::accounts::Waiting::Native("google".into())).await;
        }
        last.insert("google", Instant::now());
    }
    // A sign-in to another account cleared the old login's model list when it
    // was checked: read the new login's now, not at the next model choice
    // (user 2026-10-27 m4db0526e54f1). Off this loop, once per checked login.
    if st.agy.installed && crate::providers::agy_models_recheck_due(engine) {
        let engine = engine.clone();
        tokio::spawn(async move { crate::providers::refresh_agy_models(&engine).await });
    }
    if (rig || st.muse.installed) && lane_due(engine, last, misses, "muse", &muse_key(None), 300) {
        // the cache as it stands: discovery and live sessions feed it
        let v = muse(engine, "muse/primary", None, false).await;
        publish(engine, "muse", &v);
        last.insert("muse", Instant::now());
    }
    if rig {
        return;
    }
    let open_every = if crate::appfeed::windows_open() > 0 { 60 } else { 300 };
    if due(last, "openrouter", open_every) {
        refresh_openrouter(engine, false).await;
        last.insert("openrouter", Instant::now());
    }
    if due(last, "langserver_usage", open_every) {
        refresh_langservers(engine).await;
        last.insert("langserver_usage", Instant::now());
    }
    if due(last, "usage_history_prune", 3600) {
        crate::usage_history::prune(engine).await;
        crate::agent_usage_history::prune_hourly(engine).await;
        crate::account_marks::prune(engine).await;
        last.insert("usage_history_prune", Instant::now());
    }
    let registered_due = due(last, "registered", open_every);
    let now = Instant::now();
    let retry_pending = engine.usage.cooldown.pin().iter()
        .any(|(key, until)| key.starts_with("claude:") && *until <= now);
    let view = engine.accounts.view();
    let accounts: Vec<crate::accounts::AccountInfo> =
        view.all().into_iter().filter(|a| a.provider != "openrouter" && !crate::accounts::is_ambient(a)).cloned().collect();
    let agy_profile_recover_tick = st.agy.installed && due(last, "registered_agy", 60);
    let mut agy_profile_changed: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut agy_profile_recover: std::collections::HashSet<String> = std::collections::HashSet::new();
    if st.agy.installed {
        for a in &accounts {
            if a.provider != "google" || a.is_apikey() {
                continue;
            }
            let login = crate::providers::agy_auth::login_of(&view, Some(&a.id));
            if login == crate::providers::agy_auth::Login::Primary {
                continue;
            }
            if crate::providers::agy_auth::changed_for(engine, &login) {
                agy_profile_changed.insert(a.id.clone());
            } else if agy_profile_recover_tick && crate::providers::agy_auth::is_unhealthy(engine, &login) {
                agy_profile_recover.insert(a.id.clone());
            }
        }
    }
    drop(view);
    if !registered_due && !retry_pending && agy_profile_changed.is_empty() && agy_profile_recover.is_empty() { return; }
    let retry_due = |a: &crate::accounts::AccountInfo| a.provider == "claude" && !a.is_apikey()
        && engine.usage.claude_retry_due(&claude_key(a.config_dir.as_deref()), Instant::now());
    if registered_due || accounts.iter().any(retry_due) || !agy_profile_changed.is_empty() || !agy_profile_recover.is_empty() {
        if registered_due { map.clear(); }
        for a in &accounts {
            let agy_changed_one = agy_profile_changed.contains(&a.id);
            let agy_recover_one = agy_profile_recover.contains(&a.id);
            if registered_due || retry_due(a) || agy_changed_one || agy_recover_one {
                if a.provider == "google" && !a.is_apikey() {
                    let login = crate::providers::agy_auth::login_of(&engine.accounts.view(), Some(&a.id));
                    let before = engine.usage.peek(&format!("agy:{}", a.id), "google");
                    let signed_out_before = engine.usage.cached_reauth_required(&format!("agy:{}", a.id)) == Some(true);
                    if login != crate::providers::agy_auth::Login::Primary
                        && (signed_out_before || before["available"] != true || !before["error"].is_null())
                    {
                        crate::providers::agy_auth::note_unhealthy(engine, &login);
                    }
                    let u = registered_with(engine, a, agy_changed_one || agy_recover_one, false).await;
                    if login != crate::providers::agy_auth::Login::Primary {
                        let quota_recovered = quota_window_recovered(&before, &u);
                        let net_or_auth_recovered = fresh_agy_healthy(&u)
                            && crate::providers::agy_auth::take_recovery_wake(engine, &login, false);
                        if net_or_auth_recovered {
                            crate::runtime::recovery::clear_google_parked_login(engine, &login).await;
                        }
                        if quota_recovered || net_or_auth_recovered {
                            crate::accounts::wake_waiting(engine, crate::accounts::Waiting::Account(a.id.clone())).await;
                        }
                    }
                    map.insert(a.id.clone(), u);
                } else {
                    map.insert(a.id.clone(), registered(engine, a, false).await);
                }
            }
        }
        engine.app.set_value("registered_usage", Value::Object(map.clone()));
        if registered_due { last.insert("registered", Instant::now()); }
        if !agy_profile_recover.is_empty() { last.insert("registered_agy", Instant::now()); }
    }
}

// ------------------------------------------------------------ the turn's usage board

/// a reading older than this is a memory, not a measurement (3.x MAX_EVIDENCE_AGE)
const BOARD_FRESH: Duration = Duration::from_secs(900);

#[nolog]
fn countdown(secs: i64) -> String {
    let s = secs.max(0);
    let (d, h, m) = (s / 86_400, (s % 86_400) / 3600, (s % 3600) / 60);
    if d > 0 {
        format!("{d}d{h}h")
    } else if h > 0 {
        format!("{h}h{m}m")
    } else {
        format!("{m}m")
    }
}

#[nolog]
fn format_u64_commas(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

#[nolog]
fn trunc_below_one(n: f64) -> String {
    let s = format!("{n}");
    let Some((int_part, frac)) = s.split_once('.') else {
        return s;
    };
    let mut out = String::from(int_part);
    out.push('.');
    let mut sig = 0usize;
    for ch in frac.chars() {
        if sig == 0 && ch == '0' {
            out.push(ch);
        } else {
            out.push(ch);
            sig += 1;
            if sig == 2 {
                break;
            }
        }
    }
    let trimmed = out.trim_end_matches('0').trim_end_matches('.');
    if trimmed.is_empty() || trimmed == "0" {
        s
    } else {
        trimmed.into()
    }
}

#[nolog]
fn format_money(n: f64) -> String {
    if n < 0.01 {
        return trunc_below_one(n);
    }
    let rounded = format!("{n:.2}");
    if let Some((whole, frac)) = rounded.split_once('.') {
        if let Ok(w) = whole.parse::<u64>() {
            return format!("{}.{frac}", format_u64_commas(w));
        }
    }
    rounded
}

/// Format an extra-credits balance for the `[PROVIDER USAGE]` amount column,
/// matching the desktop Usage panel (`accounts.tsx::creditsText`): truncated
/// whole credits from 1 up, two truncated significant digits below 1, currency
/// units with two decimals, or `"unlimited"`.
#[nolog]
fn format_credits_amount(info: &CreditsInfo) -> String {
    if info.unlimited {
        return "unlimited".into();
    }
    let n = info.balance.unwrap_or(0.0);
    if info.unit.eq_ignore_ascii_case("credits") {
        if n >= 1e15 {
            format!("{n:.0}")
        } else if n >= 1.0 {
            format_u64_commas(n.floor() as u64)
        } else {
            trunc_below_one(n)
        }
    } else {
        match info.unit.as_str() {
            "USD" => format!("${}", format_money(n)),
            "EUR" => format!("€{}", format_money(n)),
            "GBP" => format!("£{}", format_money(n)),
            u => format!("{} {u}", format_money(n)),
        }
    }
}

#[nolog]
fn format_currency_exact(n: f64, currency: &str) -> String {
    let rounded = format!("{n:.2}");
    let num = if let Some((whole, frac)) = rounded.split_once('.') {
        if let Ok(w) = whole.parse::<u64>() {
            format!("{}.{frac}", format_u64_commas(w))
        } else {
            rounded
        }
    } else {
        rounded
    };
    match currency {
        "USD" => format!("${num}"),
        "EUR" => format!("€{num}"),
        "GBP" => format!("£{num}"),
        u => format!("{num} {u}"),
    }
}

#[nolog]
fn format_extra_usage_amount(eu: &ExtraUsageInfo) -> String {
    match (eu.used, eu.monthly_limit) {
        (Some(u), Some(l)) => format!(
            "{} of {}",
            format_currency_exact(u, &eu.currency),
            format_currency_exact(l, &eu.currency)
        ),
        (Some(u), None) => format!("{} used", format_currency_exact(u, &eu.currency)),
        (None, Some(l)) => format!("limit {}", format_currency_exact(l, &eu.currency)),
        (None, None) => "-".into(),
    }
}

#[nolog]
fn amount_band(b: f64) -> String {
    if !b.is_finite() || b <= 0.0 {
        return "0".into();
    }
    if b < 1.0 {
        return "<1".into();
    }
    if b >= 1e15 {
        return format!("e{}", b.log10().floor() as i32);
    }
    let pow10 = 10_f64.powi(b.log10().floor() as i32);
    let step = (pow10 / 2.0).max(1.0);
    let bucket = ((b / step).floor() * step) as u64;
    bucket.to_string()
}

/// Coarse credit band for board delta detection: funded vs unfunded and
/// finite vs unlimited are always material, while per-cent / per-turn micro
/// ticks inside a magnitude band do not resend the board.
#[nolog]
fn credit_band(info: &CreditsInfo) -> String {
    if info.unlimited {
        return "unlimited".into();
    }
    let Some(b) = info.balance.filter(|b| b.is_finite() && *b > 0.0) else {
        return "none".into();
    };
    amount_band(b)
}

/// A usage window's length in seconds, by its kind: a reset must move into
/// another bucket of this length to count as a rollover rather than drift.
#[nolog]
fn reset_span(kind: &str) -> i64 {
    match kind {
        "session" => 5 * 3600,
        k if k.starts_with("weekly") => 7 * 86400,
        "monthly" => 30 * 86400,
        _ => 86400,
    }
}

/// The PROVIDER USAGE block a turn starts with (as in 3.x): every account's
/// cached usage windows, the agent's own account starred, and which account
/// its turns draw on. Cache-only: it never fetches. Returns the text and a
/// key of what changed materially (the readings' ages left out), so an
/// unchanged board can be sent as one line.
#[nolog]
pub fn turn_board(engine: &Engine, provider: &str, account: Option<&str>, tier: &str, org_slug: &str) -> (String, String) {
    let board = turn_board_parts(engine, provider, account, tier, org_slug);
    (board.text, board.key)
}

struct TurnBoard {
    text: String,
    key: String,
    entries: std::collections::BTreeMap<String, crate::runtime::envelope::delta::Entry>,
    own: String,
}

/// Pure cache projection. A failed send must discard the proposed record.
#[nolog]
pub(crate) fn turn_snapshot(engine: &Engine, provider: &str, account: Option<&str>, tier: &str, org_slug: &str, sid: &str, prior: &Value) -> crate::runtime::envelope::OrgState {
    let board = turn_board_parts(engine, provider, account, tier, org_slug);
    crate::runtime::envelope::delta::snapshot("PROVIDER USAGE", sid, prior, board.entries, board.text, &board.own)
}

#[nolog]
fn turn_board_parts(engine: &Engine, provider: &str, account: Option<&str>, tier: &str, org_slug: &str) -> TurnBoard {
    let now = Utc::now();
    let view = engine.accounts.view();
    let pin = engine.usage.cache.pin();
    let own = account.and_then(|a| view.get(a)).filter(|a| !crate::accounts::is_ambient(a)).map(|a| a.id.clone());
    let selected_lane = match (provider, &own) {
        // an OpenRouter seat's lane is its key's id
        ("openrouter", _) => crate::openrouter::seat_key(engine, account),
        (_, Some(id)) => id.clone(),
        ("openai", None) => "openai/primary".into(),
        ("google", None) => "google/primary".into(),
        ("muse", None) => "muse/primary".into(),
        ("langserver", _) => crate::langserver::route_of(engine, tier)
            .map(|(s, _)| format!("langserver:{}", s["id"].as_str().unwrap_or("")))
            .unwrap_or_else(|| "langserver".into()),
        _ => "claude/primary".into(),
    };
    // (lane name, provider, cache key, email)
    let mut lanes: Vec<(String, &'static str, String, Option<String>)> = vec![("claude/primary".into(), "claude", claude_key(None), None)];
    // another org's legacy org keys are not this agent's lanes (3.x list_accounts(org))
    let registered: Vec<_> = view.all().into_iter().filter(|a| a.available_to(Some(org_slug))).collect();
    for a in registered.iter().filter(|a| a.provider == "claude" && !a.is_apikey() && !crate::accounts::is_ambient(a)) {
        lanes.push((a.id.clone(), "claude", claude_key(a.config_dir.as_deref()), a.email.clone()));
    }
    lanes.push(("openai/primary".into(), "openai", codex_key(None), None));
    for a in registered.iter().filter(|a| a.provider == "openai" && !a.is_apikey() && !crate::accounts::is_ambient(a)) {
        lanes.push((a.id.clone(), "openai", codex_key(a.config_dir.as_deref()), a.email.clone()));
    }
    lanes.push(("google/primary".into(), "google", agy_key(None), None));
    // each registered Antigravity profile is its own lane, read from its own cache (`agy_key`)
    for a in registered.iter().filter(|a| a.provider == "google" && !a.is_apikey() && !crate::accounts::is_ambient(a)) {
        lanes.push((a.id.clone(), "google", agy_key(Some(a)), a.email.clone()));
    }
    if engine.providers.state.load().muse.installed || pin.get(&muse_key(None)).is_some() {
        lanes.push(("muse/primary".into(), "muse", muse_key(None), None));
    }
    for a in registered.iter().filter(|a| a.provider == "muse" && !a.is_apikey() && !crate::accounts::is_ambient(a)) {
        lanes.push((a.id.clone(), "muse", muse_key(a.config_dir.as_deref()), a.email.clone()));
    }
    // every OpenRouter key this org may see, by its id (its lane and cache key)
    for a in registered.iter().filter(|a| a.provider == "openrouter") {
        lanes.push((a.id.clone(), "openrouter", a.id.clone(), None));
    }
    // a model server that reports usage windows is a lane like the rest
    let langservers = crate::langserver::servers(engine);
    for srv in langservers.iter().filter(|s| s["enabled"].as_bool() != Some(false)) {
        let lane = format!("langserver:{}", srv["id"].as_str().unwrap_or(""));
        if pin.get(&lane).is_some() {
            lanes.push((lane.clone(), "langserver", lane, None));
        }
    }
    // only the accounts this org may use: an agent never plans onto one it
    // switched off (Org settings › Accounts)
    lanes.retain(|(lane, _, _, _)| crate::org_accounts::allowed(Some(org_slug), lane));
    let mut lines: Vec<String> = Vec::new();
    let mut key_lines: Vec<String> = Vec::new();
    let mut row_ids: Vec<String> = Vec::new();
    let mut roster: Vec<String> = Vec::new();
    for (lane, lane_provider, key, email) in &lanes {
        let star = if *lane == selected_lane { "*" } else { "" };
        let Some(c) = pin.get(key) else {
            if star == "*" {
                lines.push(format!("{lane}{star} | usage | - | - | - | - | not read yet"));
                key_lines.push(format!("{lane}|none"));
                row_ids.push(format!("{lane}|usage"));
            }
            continue;
        };
        let email = email.clone().or_else(|| c.data["email"].as_str().map(str::to_string));
        roster.push(match &email {
            Some(e) => format!("{lane} ({e})"),
            None => lane.clone(),
        });
        let (freshness, observed) = board_observation(c, now);
        let lane_account = view.get(lane).or_else(|| {
            if lane == "google/primary" {
                registered.iter().copied().find(|a| a.provider == "google" && crate::accounts::is_ambient(a))
            } else { None }
        });
        if !c.data["available"].as_bool().unwrap_or(false) {
            let why = c.data["error"].as_str().map(|e| gist(e, 60)).unwrap_or_else(|| "no reading".into());
            lines.push(format!("{lane}{star} | usage | - | - | - | {observed} | unavailable ({why})"));
            key_lines.push(format!("{lane}|unavailable|{why}|{freshness}"));
            row_ids.push(format!("{lane}|usage"));
            continue;
        }
        let reading = current_reading(key, &c.data, now);
        let limits = reading["limits"].as_array().cloned().unwrap_or_default();
        let fresh_reading = freshness == "fresh";
        let signed_out = reading["reauth_required"] == true
            || reading["reauth_evidence"] == "not_connected"
            || lane_reauth_required(engine, lane_provider, key, lane_account) == Some(true)
            || lane_account_signed_out(engine, lane_provider, lane_account);
        let has_openai_credits = fresh_reading
            && !signed_out
            && reading["error"].is_null()
            && openai_has_credits(lane_provider, &reading);
        let credits = parse_credits(&reading);
        if limits.is_empty() {
            lines.push(format!("{lane}{star} | usage | - | - | - | {observed} | unknown; no windows reported"));
            key_lines.push(format!("{lane}|empty|{freshness}"));
            row_ids.push(format!("{lane}|usage"));
        }
        for l in limits {
            let marked = lane_account.and_then(|a| {
                match (a.provider.as_str(), l["group"].as_str().unwrap_or("")) {
                    ("google", "3p-5h" | "3p-weekly") => a.limited_for_in(&engine.catalog, "agy-sonnet", now),
                    ("google", "gemini-5h" | "gemini-weekly") => a.limited_for_in(&engine.catalog, "flash", now),
                    _ => a.limited(now),
                }
            }).is_some();
            // the provider's own window name where it gives one
            let window = match (l["label"].as_str().filter(|s| !s.trim().is_empty()), l["kind"].as_str().unwrap_or("usage")) {
                (Some(label), _) => gist(label, 48),
                (None, "session") => "session".to_string(),
                (None, "weekly_all") => "weekly".to_string(),
                (None, k) => k.replace('_', " "),
            };
            let pct = l["percent"].as_f64();
            let used = pct.map(|p| format!("{}%", p.round() as i64)).unwrap_or_else(|| "-".into());
            let amount = if pct.is_none() { l["label"].as_str().map(|s| gist(s, 60)).unwrap_or_else(|| "-".into()) } else { "-".into() };
            let reset = match l["resets_at"].as_str().and_then(crate::util::parse_ts) {
                Some(t) => format!("{} (in {})", iso(t), countdown((t - now).num_seconds())),
                None => "-".into(),
            };
            // a window with a percentage is spent at 100%; one without (a prepaid
            // balance) says so itself
            let spent = match pct {
                Some(p) => p >= 100.0,
                None => l["is_active"].as_bool().unwrap_or(false),
            };
            let covered_by_credits = has_openai_credits && spends_in(&engine.catalog, lane_provider, "", &l);
            let state = if key.starts_with("muse:") && pct.is_none()
                && l["resets_at"].as_str().and_then(crate::util::parse_ts).is_some_and(|t| t <= now) {
                "reset; awaiting reading"
            } else if spent && !covered_by_credits {
                "limited"
            } else if marked {
                "limited (marked)"
            } else if spent && covered_by_credits {
                "ok (extra credits)"
            } else if pct.is_none() && l["is_active"].as_bool().is_none() {
                "unknown"
            } else {
                "ok"
            };
            lines.push(format!("{lane}{star} | {window} | {used} | {amount} | {reset} | {observed} | {state}"));
            // A 5% band plus rounded-minute reset and freshness class. No age
            // ticks; a stale/unknown/limited transition is always material.
            let band = pct.map(|p| ((p / 5.0).floor() * 5.0) as i64).map(|b| b.to_string()).unwrap_or_else(|| "-".into());
            // Only a rollover is a new reset (user 2026-10-27 m2a9b4d2d29ae:
            // "only carry changes in usage"). A rolling window's reset moves
            // forward every minute and a deadline computed as now plus the
            // remaining seconds jitters, but a fixed window's reset moves only
            // when it rolls over, by at least its own length. So the key holds
            // the reset (to the minute) bucketed by the window's length, offset
            // half a window so a round reset time sits mid-bucket. The passed
            // boundary is still compared at full precision independently below.
            let span = reset_span(l["kind"].as_str().unwrap_or(""));
            let reset_at = l["resets_at"].as_str().and_then(crate::util::parse_ts)
                .map(|t| ((t.timestamp() + 30) / 60 * 60 + span / 2).div_euclid(span));
            let reset_passed = is_passed_reset(l["resets_at"].as_str(), 0, now);
            let secondary_stop = lane == "openai-1" && l["kind"].as_str().is_some_and(|k| k.starts_with("weekly")) && pct.is_some_and(|p| p >= 80.0);
            if secondary_stop { if let Some(line) = lines.last_mut() { line.push_str("; openai-1 weekly >=80%: ineligible by policy"); } }
            if reset_passed && !key.starts_with("muse:") { if let Some(line) = lines.last_mut() { line.push_str("; reset passed, awaiting reading"); } }
            key_lines.push(format!("{lane}|{window}|{band}|{reset_at:?}|{state}|{freshness}|{reset_passed}|{secondary_stop}|{amount}"));
            row_ids.push(format!("{lane}|{}|{}|{}|{window}", l["kind"], l["group"], l["model"]));
        }
        if let Some(info) = credits {
            let amount = format_credits_amount(&info);
            let band = credit_band(&info);
            let credits_state = if signed_out {
                "signed out"
            } else if freshness != "fresh" {
                freshness
            } else if !reading["error"].is_null() {
                "unavailable"
            } else {
                "ok"
            };
            lines.push(format!("{lane}{star} | credits | - | {amount} | - | {observed} | {credits_state}"));
            key_lines.push(format!("{lane}|credits|{}|{band}|{credits_state}|{freshness}", info.unit));
            row_ids.push(format!("{lane}|credits"));
        }
        if *lane_provider == crate::providers::catalog::CLAUDE {
            if let Some(eu) = parse_extra_usage(&reading).filter(|eu| eu.enabled) {
                let used = eu
                    .utilization
                    .map(|p| format!("{}%", p.round() as i64))
                    .unwrap_or_else(|| "-".into());
                let amount = format_extra_usage_amount(&eu);
                let reset = match eu.resets_at.as_deref().and_then(crate::util::parse_ts) {
                    Some(t) => format!("{} (in {})", iso(t), countdown((t - now).num_seconds())),
                    None => "-".into(),
                };
                let spent = eu.utilization.is_some_and(|p| p >= 100.0)
                    || matches!((eu.used, eu.monthly_limit), (Some(u), Some(l)) if l > 0.0 && u >= l);
                let state = if signed_out {
                    "signed out"
                } else if spent {
                    "limited"
                } else if freshness != "fresh" {
                    freshness
                } else if !reading["error"].is_null() {
                    "unavailable"
                } else {
                    "ok"
                };
                let span = reset_span("monthly");
                let reset_at = eu
                    .resets_at
                    .as_deref()
                    .and_then(crate::util::parse_ts)
                    .map(|t| ((t.timestamp() + 30) / 60 * 60 + span / 2).div_euclid(span));
                let reset_passed = is_passed_reset(eu.resets_at.as_deref(), 0, now);
                let pct_band = eu
                    .utilization
                    .map(|p| ((p / 5.0).floor() * 5.0) as i64)
                    .map(|b| b.to_string())
                    .unwrap_or_else(|| "-".into());
                let limit_band = eu.monthly_limit.map(amount_band).unwrap_or_else(|| "-".into());
                let used_band = if eu.utilization.is_none() {
                    eu.used.map(amount_band).unwrap_or_else(|| "-".into())
                } else {
                    "-".into()
                };
                let mut line = format!("{lane}{star} | extra usage | {used} | {amount} | {reset} | {observed} | {state}");
                if reset_passed {
                    line.push_str("; reset passed, awaiting reading");
                }
                lines.push(line);
                key_lines.push(format!(
                    "{lane}|extra_usage|{}|{pct_band}|{limit_band}|{used_band}|{reset_at:?}|{state}|{freshness}|{reset_passed}",
                    eu.currency
                ));
                row_ids.push(format!("{lane}|extra_usage"));
            }
        }
    }
    // an OpenRouter key is listed above under its lane, not again here
    for a in registered.iter().filter(|a| a.is_apikey() && a.provider != "openrouter") {
        roster.push(format!("{} (API key, metered)", a.id));
    }
    // the user's own model servers: no usage window, only an agents-at-once cap
    for srv in langservers.iter().filter(|s| s["enabled"].as_bool() != Some(false)) {
        let lane = format!("langserver:{}", srv["id"].as_str().unwrap_or(""));
        if !crate::org_accounts::allowed(Some(org_slug), &lane) || pin.get(&lane).is_some() {
            continue;
        }
        let star = if lane == selected_lane { "*" } else { "" };
        let cap = srv["max_agents"].as_i64().unwrap_or(1);
        let display = format!("LM server: {}", gist(srv["label"].as_str().unwrap_or(""), 40));
        roster.push(format!("{lane} ({display}, local)"));
        lines.push(format!("{display} ({lane}){star} | local | - | - | - | - | {cap} agent(s) at once"));
        key_lines.push(format!("{lane}|local|{cap}"));
        row_ids.push(format!("{lane}|local"));
    }
    let header = format!("[PROVIDER USAGE — current as of {}; dynamic/cache-only]", iso(now));
    let mut text = header;
    if !roster.is_empty() {
        text.push_str(&format!("\n[ACCOUNTS] {}", roster.join(" · ")));
    }
    text.push_str("\naccount | window | used | amount | reset (countdown) | observed (age,freshness) | state");
    for l in &lines {
        text.push('\n');
        text.push_str(l);
    }
    text.push_str("\n* your account for this turn; - = not authoritatively reported.");
    if provider == crate::providers::catalog::LANGSERVER && pin.get(&selected_lane).is_none() {
        text.push_str(&format!(
            "
Your turns run on {selected_lane} (tier {tier}): the user's own model server. It runs a set number of agents at once and the others wait."
        ));
    } else if provider == crate::providers::catalog::MUSE {
        text.push_str(&format!("\nYour turns run on {selected_lane} (tier {tier}) and draw on its windows above; Muse reports one window set per account and does not say which models share it."));
    } else if provider == crate::providers::catalog::GOOGLE {
        let pool = engine.catalog.antigravity_pool(tier);
        let own = engine.catalog.antigravity_own_bucket(tier).map(|m| format!(", and its own {m} windows")).unwrap_or_default();
        text.push_str(&format!("\nThis turn spends: {tier} on {selected_lane} → session:{pool}-5h and weekly_scoped:{pool}-weekly{own}. Other model groups' windows do not apply to this tier."));
    } else {
        text.push_str(&format!("\nYour turns run on {selected_lane} (tier {tier}) and draw on its windows above."));
    }
    text.push_str("\n[END PROVIDER USAGE]");
    let key = format!("{selected_lane}\n{tier}\n{}\n{}", roster.join("|"), key_lines.join("\n"));
    let mut entries = std::collections::BTreeMap::new();
    for ((id, semantic), line) in row_ids.into_iter().zip(key_lines).zip(lines) {
        entries.insert(format!("window:{id}"), crate::runtime::envelope::delta::Entry::new(&id, &json!(semantic), line));
    }
    let accounts = format!("[ACCOUNTS] {}", roster.join(" · "));
    entries.insert("accounts".into(), crate::runtime::envelope::delta::Entry::new("Visible accounts", &json!(roster), accounts));
    let route = text.lines().rev().nth(1).unwrap_or("").to_string();
    entries.insert("route".into(), crate::runtime::envelope::delta::Entry::new("Turn account", &json!([selected_lane,tier,provider]), route));
    TurnBoard { text, key, entries, own: format!("turn account {selected_lane}, tier {tier}") }
}

#[cfg(test)]
mod header_delta_tests;
mod claude_failure;
#[cfg(test)]
mod claude_failure_tests;

mod langserver_usage;
#[cfg(test)]
mod langserver_usage_tests;
#[cfg(test)]
mod langserver_board_tests;

#[cfg(test)]
mod wham_tests {
    use super::{codex_limits, wham_rate_limits};
    use serde_json::json;

    /// `/wham/usage` (the fields the installed codex.exe reads) reaches the
    /// same bars, plan and credits the app-server's shape did.
    #[test]
    fn wham_usage_reads_like_the_app_server() {
        let raw = json!({
            "plan_type": "prolite",
            "rate_limit": { "allowed": true, "limit_reached": false,
                "primary_window": { "used_percent": 12, "limit_window_seconds": 18000, "reset_after_seconds": 600, "reset_at": 1_900_000_000 },
                "secondary_window": { "used_percent": 92.5, "limit_window_seconds": 604800, "reset_after_seconds": 9000, "reset_at": 1_900_500_000 } },
            "credits": { "has_credits": true, "unlimited": false, "balance": 7 },
            "additional_rate_limits": [ { "limit_name": "GPT-5 Codex Spark", "metered_feature": "codex_spark",
                "rate_limit": { "allowed": true, "limit_reached": true,
                    "primary_window": { "used_percent": 100, "limit_window_seconds": 604800, "reset_at": 1_900_600_000 } } } ],
        });
        let v = codex_limits(&wham_rate_limits(&raw));
        assert_eq!(v["available"], json!(true));
        assert_eq!(v["plan"], json!("Pro Lite"));
        assert_eq!(v["credits"]["balance"], json!(7.0));
        let limits = v["limits"].as_array().unwrap();
        assert_eq!(limits.len(), 3);
        assert_eq!((limits[0]["kind"].as_str(), limits[0]["percent"].as_f64()), (Some("session"), Some(12.0)));
        assert_eq!((limits[1]["kind"].as_str(), limits[1]["percent"].as_f64()), (Some("weekly_all"), Some(92.5)));
        assert_eq!(limits[2]["kind"], json!("weekly_scoped"));
        assert_eq!(limits[2]["model"], json!("GPT-5 Codex Spark"));
        assert_eq!(limits[2]["is_active"], json!(true));
    }

    /// The prepaid balance is the OpenRouter account's, shared by its keys:
    /// each key's row says "account balance" (ruling 2026-10-11), and every
    /// OpenRouter tier spends that one credit row.
    #[test]
    fn an_openrouter_key_row_names_the_account_balance() {
        let ks = |v: serde_json::Value| v.as_object().unwrap().clone();
        let capped = super::openrouter_limits(&ks(json!({ "usage": 8.49, "limit": 25.0, "total_credits": 30.0, "total_usage": 11.43 })));
        assert_eq!(capped[0]["label"], json!("$8.49 of $25.00 spend cap · $18.57 account balance"));
        assert!(super::spends("openrouter", "or-x", &capped[0]));
        let prepaid = super::openrouter_limits(&ks(json!({ "usage": 3.0, "total_credits": 3.0, "total_usage": 3.0 })));
        assert_eq!(prepaid[0]["label"], json!("$3.00 credits used · $0.00 account balance"));
        assert_eq!(prepaid[0]["is_active"], json!(true));
        assert!(!super::spends("claude", "opus", &prepaid[0]));
    }

    #[test]
    fn a_capped_key_with_no_account_balance_is_spent() {
        let ks = |v: serde_json::Value| v.as_object().unwrap().clone();
        let broke = super::openrouter_limits(&ks(json!({ "usage": 3.0, "limit": 10.0, "total_credits": 30.0, "total_usage": 30.0 })));
        assert_eq!(broke[0]["percent"], json!(30.0));
        assert_eq!(broke[0]["is_active"], json!(true));
        // A window a model spends at 100% is what keeps a sign-in out of every list a hire picks
        // from (`at_limit`, asked by `domain::staffing::eligible_accounts` and for the own sign-in
        // by `options`). Under 100%, and a window with no percent at all, is not at its limit.
        let window = |percent: serde_json::Value| json!({ "kind": "weekly", "label": "weekly", "percent": percent, "resets_at": "2026-11-17T18:00:00Z" });
        assert!(super::spent_window("claude", &window(json!(100.0))).is_some_and(|why| why.contains("weekly window at 100%")));
        assert!(super::spent_window("claude", &window(json!(104.2))).is_some());
        assert!(super::spent_window("claude", &window(json!(99.9))).is_none());
        assert!(super::spent_window("claude", &window(serde_json::Value::Null)).is_none());
        assert!(super::spent_window("openrouter", &broke[0]).is_some());
        let room = super::openrouter_limits(&ks(json!({ "usage": 3.0, "limit": 10.0, "total_credits": 30.0, "total_usage": 11.43 })));
        assert!(super::spent_window("openrouter", &room[0]).is_none());
        let prepaid = super::openrouter_limits(&ks(json!({ "usage": 3.0, "total_credits": 3.0, "total_usage": 3.0 })));
        assert!(super::spent_window("openrouter", &prepaid[0]).is_some());
    }

    #[test]
    fn no_rate_limits_is_not_available() {
        assert_eq!(codex_limits(&wham_rate_limits(&json!({ "plan_type": "free" })))["available"], json!(false));
    }

    #[test]
    fn claude_oauth_usage_parses_extra_usage_cents_and_spend_money_objects() {
        let obs = "2026-12-13T15:00:00.000Z".to_string();
        // 1. Flat /api/oauth/usage with extra_usage in cents.
        let raw_eu = json!({
            "five_hour": { "utilization": 12.0, "resets_at": "2026-12-13T20:00:00Z" },
            "seven_day": { "utilization": 100.0, "resets_at": "2026-12-20T00:00:00Z" },
            "extra_usage": {
                "is_enabled": true,
                "monthly_limit": 5000,
                "used_credits": 1240,
                "utilization": 24.8,
                "resets_at": "2027-01-01T00:00:00Z"
            }
        });
        let parsed = super::parse_claude_usage(&raw_eu, "max", obs.clone());
        assert_eq!(
            parsed["extra_usage"],
            json!({
                "enabled": true, "used": 12.4, "monthly_limit": 50.0,
                "utilization": 24.8, "currency": "USD", "resets_at": "2027-01-01T00:00:00.000Z"
            })
        );
        assert!(parsed.get("credits").is_none());

        // 2. Derived utilization when null and both used_credits + monthly_limit are given;
        //    never invented when used_credits or monthly_limit is null.
        let derived = super::parse_claude_usage(
            &json!({"extra_usage": {"is_enabled": true, "monthly_limit": 5000, "used_credits": 1250, "utilization": null}}),
            "", obs.clone(),
        );
        assert_eq!(derived["extra_usage"]["utilization"], json!(25.0));
        let uncapped = super::parse_claude_usage(
            &json!({"extra_usage": {"is_enabled": true, "monthly_limit": null, "used_credits": 1240, "utilization": null}}),
            "", obs.clone(),
        );
        assert_eq!(uncapped["extra_usage"]["used"], json!(12.4));
        assert_eq!(uncapped["extra_usage"]["monthly_limit"], serde_json::Value::Null);
        assert_eq!(uncapped["extra_usage"]["utilization"], serde_json::Value::Null);

        // 3. Modern limits[] + spend shape with {amount_minor, currency, exponent} money objects.
        let raw_spend = json!({
            "limits": [],
            "spend": {
                "enabled": true,
                "used": { "amount_minor": 1240, "currency": "usd", "exponent": 2 },
                "limit": { "amount_minor": 5000, "currency": "usd", "exponent": 2 },
                "percent": 24.8,
                "balance": { "amount_minor": 50000, "currency": "usd", "exponent": 2 }
            }
        });
        let parsed_spend = super::parse_claude_usage(&raw_spend, "max", obs.clone());
        assert_eq!(
            parsed_spend["extra_usage"],
            json!({
                "enabled": true, "used": 12.4, "monthly_limit": 50.0,
                "utilization": 24.8, "currency": "USD", "resets_at": null
            })
        );
        assert_eq!(
            parsed_spend["credits"],
            json!({ "balance": 500.0, "unit": "USD", "unlimited": false })
        );

        // 4. Disabled spend (measured 2026-10-01 shape) and missing block.
        let off = super::parse_claude_usage(
            &json!({"spend": {"enabled": false, "used": {"amount_minor": 0, "currency": "USD", "exponent": 2}, "limit": null, "balance": null}}),
            "", obs.clone(),
        );
        assert_eq!(off["extra_usage"]["enabled"], json!(false));
        assert_eq!(off["extra_usage"]["used"], serde_json::Value::Null);
        assert!(off.get("credits").is_none());

        let bare = super::parse_claude_usage(&json!({"limits": []}), "", obs);
        assert!(bare.get("extra_usage").is_none());
        assert!(bare.get("credits").is_none());
    }
}

#[cfg(test)]
mod agy_tests {
    use super::agy_result;
    use serde_json::json;

    fn result() -> serde_json::Value {
        json!({"status":"SUCCESS", "conversation_id":"", "num_turns":0,
            "usage":{"input_tokens":0,"output_tokens":0,"thinking_tokens":0,"cache_read_tokens":0,"total_tokens":0},
            "command":{"name":"usage","data":{"groups":[{"name":"Gemini","buckets":[
                {"id":"gemini-session","name":"5h limit remaining","window":"5h","remaining_fraction":0.3}
            ]}]}}, "extra_credential":"raw-secret-sentinel"})
    }

    #[test]
    fn structured_usage_retains_bars_without_raw_json_or_log() {
        let raw = result();
        let log = "raw-secret-sentinel\nauthenticated successfully as rig@example.invalid";
        let direct = agy_result(&raw, log).unwrap();
        assert_eq!(direct, agy_result(&json!({"result":raw}), log).unwrap());
        assert_eq!(direct["limits"][0]["percent"], json!(70.0));
        assert_eq!(direct["email"], json!("rig@example.invalid"));
        assert!(!direct.to_string().contains("raw-secret-sentinel"));
    }

    #[test]
    fn structured_usage_refuses_turns_tokens_and_incomplete_token_evidence() {
        for (key, value) in [("num_turns", json!(1)), ("conversation_id", json!("turn")), ("status", json!("FAILURE"))] {
            let mut raw = result();
            raw[key] = value;
            assert!(agy_result(&raw, "").is_err());
        }
        let mut raw = result();
        raw["usage"]["total_tokens"] = json!(1);
        assert!(agy_result(&raw, "").is_err());
        raw["usage"] = json!({});
        assert!(agy_result(&raw, "").is_err());
    }

    #[test]
    fn agy_epoch_zero_reset_does_not_thrash_and_low_pressure_paces_by_window() {
        let engine = crate::engine::Engine::for_tests(std::path::PathBuf::new());
        let now = chrono::Utc::now();
        let future = crate::util::iso(now + chrono::Duration::minutes(40));
        let reading = json!({
            "available": true,
            "account": "google/primary",
            "provider": "google",
            "observed_at": crate::util::iso(now),
            "limits": [
                {"kind": "session", "group": "gemini-5h", "percent": 9.0, "resets_at": future, "label": "Gemini Models · Five Hour"},
                {"kind": "session", "group": "3p-5h", "percent": 0.0, "resets_at": "1970-01-01T00:00:00.000Z", "label": "Claude and GPT models · Five Hour"},
            ]
        });
        engine.usage.put("agy", &reading);

        // 1970-01-01T00:00:00Z (unstarted 0% window) must NOT count as a passed reset.
        let (pressure, passed) = super::lane_state(&engine, "agy");
        assert_eq!(pressure, 9.0);
        assert!(!passed, "epoch-0 unstarted window must not trigger 10s reset-recheck thrashing");

        // Even with a desktop window open, low-pressure AGY waits out its 300 s window cadence (not 60 s).
        let mut last = std::collections::HashMap::new();
        let mut misses = std::collections::HashMap::new();
        last.insert("google", std::time::Instant::now() - std::time::Duration::from_secs(75));
        assert!(!super::lane_due_at(&engine, &mut last, &mut misses, "google", "agy", 300, true),
            "low-pressure AGY with 40m until reset must not re-spawn agy.exe every 60s");

        // High pressure (>=95%) or a window resetting within 2 min still probes promptly.
        let soon = crate::util::iso(now + chrono::Duration::seconds(90));
        let soon_reading = json!({
            "available": true, "account": "google/primary", "provider": "google", "observed_at": crate::util::iso(now),
            "limits": [{"kind": "session", "group": "gemini-5h", "percent": 25.0, "resets_at": soon, "label": "Gemini Models · Five Hour"}]
        });
        engine.usage.put("agy", &soon_reading);
        assert!(super::lane_due_at(&engine, &mut last, &mut misses, "google", "agy", 300, true),
            "AGY window resetting within 2 minutes should probe at 60s");

        // And the usage board must not stamp an epoch-0 unstarted window as "reset passed, awaiting reading".
        engine.providers.state.rcu(|cur| {
            let mut st = crate::providers::State::clone(cur);
            st.agy.installed = true;
            st.agy.connected = true;
            st
        });
        engine.usage.put("agy", &reading);
        let snap = super::turn_snapshot(&engine, "google", None, "neon", "synthetic", "s", &serde_json::Value::Null);
        assert!(snap.text.contains("Claude and GPT models · Five Hour"), "control: board rendered the unstarted row: {}", snap.text);
        assert!(!snap.text.contains("reset passed, awaiting reading"),
            "unstarted 1970-01-01 window must not report reset passed: {}", snap.text);
    }
}

#[cfg(test)]
mod query_gate_tests {
    use super::*;

    #[test]
    fn shared_reservation_and_drop_block_duplicate_probes() {
        let usage = Usage::default();
        let guard = usage.reserve("agy").unwrap();
        assert!(usage.reserve("agy").is_none());
        assert!(matches!(usage.refresh_gate("agy", "google"), RefreshGate::Skip("in_progress", None)));
        drop(guard);
        assert!(matches!(usage.refresh_gate("agy", "google"), RefreshGate::Ready(_)));
        assert!(matches!(usage.refresh_gate("agy", "google"), RefreshGate::Skip("rate_limited", Some(_))));
    }

    #[test]
    fn manual_attempt_floor_includes_failures_and_does_not_gate_automatic_reads() {
        let usage = Usage::default();
        let RefreshGate::Ready(permit) = usage.refresh_gate("key", "openai") else { panic!("first attempt") };
        drop(permit);
        assert!(matches!(usage.refresh_gate("key", "openai"), RefreshGate::Skip("rate_limited", Some(_))));
        assert!(usage.reserve("key").is_some());
        usage.manual.pin().insert("key".into(), Instant::now() - Duration::from_secs(61));
        assert!(matches!(usage.refresh_gate("key", "openai"), RefreshGate::Ready(_)));
        usage.manual.pin().insert("agy".into(), Instant::now() - Duration::from_secs(61));
        assert!(matches!(usage.refresh_gate("agy", "google"), RefreshGate::Skip("rate_limited", Some(_))));
    }

    #[test]
    fn provider_cooldown_survives_manual_floor_and_cache_reads_have_no_effect() {
        let usage = Usage::default();
        usage.cooldown.pin().insert("key".into(), Instant::now() + Duration::from_secs(3600));
        assert!(matches!(usage.refresh_gate("key", "claude"), RefreshGate::Skip("rate_limited", Some(secs)) if secs > 3500));
        let snapshot = usage.snapshot("key", Utc::now());
        assert_eq!(snapshot["reason"], "no_cache");
        assert!(usage.manual.pin().get("key").is_none());
        assert!(usage.probing.pin().get("key").is_none());
    }
}

#[cfg(test)]
mod room_tests {
    use super::*;

    /// Muse's room proof: its account-wide (model-less) windows count for any
    /// tier the account offers; a window observed under another model never
    /// does; a full window or a missing one is no proof.
    #[test]
    fn muse_room_reads_account_wide_windows_but_never_another_models() {
        let now = Utc::now();
        let ahead = iso(now + chrono::Duration::hours(1));
        let w = |kind: &str, pct: f64, model: Option<&str>| json!({ "kind": kind, "percent": pct, "is_active": false,
            "resets_at": ahead, "observed_model": model });
        let meta = vec![w("session", 10.0, None), w("weekly_all", 20.0, None)];
        assert!(room_in("muse", "wonder", &meta, now) && room_in("muse", "wonder-full", &meta, now));
        let wonder = vec![w("session", 10.0, Some("muse-wonder-1.0")), w("weekly_all", 20.0, Some("muse-wonder-1.0"))];
        assert!(room_in("muse", "wonder", &wonder, now));
        assert!(!room_in("muse", "wonder-full", &wonder, now), "Wonder's windows prove nothing for Full");
        assert!(!room_in("muse", "wonder", &[w("session", 100.0, None), w("weekly_all", 20.0, None)], now));
        assert!(!room_in("muse", "wonder", &[w("session", 10.0, None)], now), "no weekly reading, no proof");
    }

    #[test]
    fn openai_credits_count_as_room_in_at_limit_and_has_room() {
        let root = std::env::temp_dir().join(format!("orgtree-openai-credits-{}", uuid::Uuid::new_v4()));
        let engine = Engine::for_tests(root);
        let reset = iso(Utc::now() + chrono::Duration::hours(48));
        let acc = crate::accounts::AccountInfo {
            id: "openai-1".into(), provider: "openai".into(), kind: "subscription".into(),
            label: "openai-1".into(), email: Some("owner@example.com".into()), tint_ordinal: 0,
            auth: "authenticated".into(), config_dir: Some("synthetic/openai-1".into()),
            enabled: true, origin_org: None, marks: Default::default(), ord: 0, ambient: false,
            credential: 0, harness: None,
        };
        let key = codex_key(acc.config_dir.as_deref());
        let bar = json!([{ "kind": "weekly_all", "group": "codex", "label": "7 d", "percent": 100.0, "is_active": true, "resets_at": reset }]);

        // Control: 100% with no credits is at limit and has no room.
        engine.usage.put(&key, &json!({ "available": true, "limits": bar }));
        assert!(at_limit(&engine, Some(&acc), "sol").is_some(), "control: 100% without credits is at limit");
        assert!(!has_room(&engine, Some(&acc), "sol"), "control: 100% without credits has no room");

        // Control: balance == 0 does not count as room.
        engine.usage.put(&key, &json!({ "available": true, "limits": bar, "credits": { "balance": 0.0, "unit": "credits", "unlimited": false } }));
        assert!(at_limit(&engine, Some(&acc), "sol").is_some(), "zero credit balance is not room");
        assert!(!has_room(&engine, Some(&acc), "sol"));

        // Positive balance > 0 counts as room even while 7 d reads 100%.
        engine.usage.put(&key, &json!({ "available": true, "limits": bar, "credits": { "balance": 12.5, "unit": "credits", "unlimited": false } }));
        assert!(at_limit(&engine, Some(&acc), "sol").is_none(), "positive OpenAI credits must clear at_limit");
        assert!(has_room(&engine, Some(&acc), "sol"), "positive OpenAI credits must count as room");

        // Unlimited credits also counts as room.
        engine.usage.put(&key, &json!({ "available": true, "limits": bar, "credits": { "balance": null, "unit": "credits", "unlimited": true } }));
        assert!(at_limit(&engine, Some(&acc), "sol").is_none(), "unlimited OpenAI credits must clear at_limit");
        assert!(has_room(&engine, Some(&acc), "sol"), "unlimited OpenAI credits must count as room");
    }
}


#[cfg(test)]
mod freeze_cache_tests {
    use super::*;
    use crate::accounts::AccountInfo;

    fn profile(id: &str) -> AccountInfo {
        AccountInfo { id:id.into(), provider:"google".into(), kind:"subscription".into(), label:id.into(),
            email:None, tint_ordinal:0, auth:"authenticated".into(), config_dir:Some(format!("synthetic/{id}")),
            enabled:true, origin_org:None, marks:Default::default(), ord:0, ambient:false, credential:0, harness:None }
    }

    #[test]
    fn registered_agy_freeze_uses_only_its_own_cached_reset() {
        let usage=Usage::default();
        let now=crate::util::parse_ts(&iso(Utc::now())).unwrap();
        let reading=|hours| json!({"available":true,"observed_at":iso(now),"limits":[
            {"kind":"weekly_all","group":"3p-weekly","percent":100,"resets_at":iso(now+chrono::Duration::hours(hours))}]});
        usage.put("agy",&reading(24));
        usage.put("agy:synthetic-a",&reading(5));
        let a=profile("synthetic-a");
        let r=freeze_cached(&usage,"google",Some(&a)).unwrap();
        assert_eq!(crate::runtime::usage_reset::cached_reset("google","agy-opus",Some("weekly_all"),&r,now,now),
            Some(now+chrono::Duration::hours(5)));
        assert!(freeze_cached(&usage,"google",Some(&profile("synthetic-b"))).is_none(),
            "missing profile evidence must never borrow the native login's full window");
        let mut ambient=a;ambient.ambient=true;
        assert_eq!(freeze_cached(&usage,"google",Some(&ambient)).unwrap()["limits"],reading(24)["limits"]);
        ambient.ambient=false;ambient.config_dir=None;
        assert_eq!(freeze_cached(&usage,"google",Some(&ambient)).unwrap()["limits"],reading(24)["limits"]);
    }
}
