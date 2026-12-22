//! Evidence-based clearing and thawing from fresh provider usage readings.
//! Never infer room from missing or stale usage.
use std::collections::HashMap;
use std::sync::Arc;

use chrono::{DateTime, Utc};
use serde_json::Value;

use crate::engine::Engine;

/// Only known subscription pools are interchangeable with the current default pool.
/// Reserve/unknown imported pools require their own evidence and are left alone.
#[nolog]
fn usage_allows(provider: &str, pool: &str, win: Option<&str>, usage: &Value) -> bool {
    if usage["available"] != true || !usage["error"].is_null() || usage["reauth_required"] == true {
        return false;
    }
    if provider == "google" && matches!(pool, "agy:3p" | "agy:gemini") {
        let prefix = pool.trim_start_matches("agy:");
        let Some(bars) = usage["limits"].as_array() else { return false };
        return [format!("{prefix}-5h"), format!("{prefix}-weekly")].iter().all(|id| {
            bars.iter().any(|b| b["group"].as_str() == Some(id.as_str())
                && b["percent"].as_f64().is_some_and(|p| p.is_finite() && p >= 0.0 && p < 100.0)
                && b["is_active"] != true)
        });
    }
    let supported = pool == "default"
        || (provider == "openai" && pool == "openai-plan")
        || (provider == "claude" && pool == "pooled");
    if !supported {
        return false;
    }
    // OpenAI extra credits (unlimited or balance > 0) count as room even while
    // the 7-day plan bar reads 100%.
    if crate::usage::openai_has_credits(provider, usage) {
        return true;
    }
    let Some(bars) = usage["limits"].as_array().filter(|b| !b.is_empty()) else {
        return false;
    };
    // Conservatively require every reported window to have room, even when the
    // mark names one window: a still-full shared window is not a recovered pool.
    if !bars.iter().all(|b| {
        b["percent"]
            .as_f64()
            .is_some_and(|p| p.is_finite() && p >= 0.0 && p < 100.0)
            && b["is_active"] != true
    }) {
        return false;
    }
    if matches!(provider, "claude" | "openai") && !bars.iter().any(|b| b["kind"] == "weekly_all") {
        return false;
    }
    if provider == "claude" && !bars.iter().any(|b| b["kind"] == "session") {
        return false;
    }
    match win {
        None => true,
        Some(w) => {
            let kind = match w {
                "five_hour" => "session",
                "seven_day" => "weekly_all",
                _ => w,
            };
            bars.iter().any(|b| b["kind"] == kind || b["group"] == w)
        }
    }
}

/// True limit signals are sticky for a turn; an earlier turn's signal is not evidence.
#[nolog]
pub fn limit_signal(value: &Value) -> bool {
    value["status"] == "rejected"
        || !value["rateLimitReachedType"].is_null()
        || ["primary", "secondary"].iter().any(|w| {
            value[*w]["usedPercent"]
                .as_f64()
                .is_some_and(|p| p >= 100.0)
        })
}

/// Associate a provider's native/profile probe only with registry rows for that login,
/// clear matching marks, and thaw limit-frozen seats when the fresh reading proves room.
#[nolog]
pub async fn profile_usage(
    engine: &Arc<Engine>,
    provider: &str,
    profile: Option<&str>,
    observed: DateTime<Utc>,
    value: &Value,
) {
    let accounts = logins(engine, provider, profile);
    for account in &accounts {
        usage(engine, account, provider, observed, value).await;
    }
    thaw_for_fresh_usage(engine, provider, profile, &accounts, observed, value).await;
    profile_history(engine, provider, profile, observed, value).await;
}

/// Thaw live limit-frozen seats on `(provider, profile)` when a genuine fresh
/// provider usage reading proves room for each seat's tier. Respects monotonic
/// timestamps (`frozen.at < observed`), non-limit causes (`auth`, `balance`,
/// `org_accounts`), surviving tier marks, and each org's `auto_resume` setting.
#[nolog]
async fn thaw_for_fresh_usage(
    engine: &Arc<Engine>,
    provider: &str,
    profile: Option<&str>,
    accounts: &[String],
    observed: DateTime<Utc>,
    value: &Value,
) {
    let now = Utc::now();
    if observed > now
        || now - observed > chrono::Duration::seconds(30)
        || value["available"] != true
        || !value["error"].is_null()
        || value["reauth_required"] == true
    {
        return;
    }
    let is_primary = profile.is_none();
    if !is_primary && accounts.is_empty() {
        return;
    }
    let rows = match engine.db.get().await {
        Ok(client) => client
            .query(
                "SELECT a.id, a.org_id, a.tier, a.account, a.frozen
                   FROM ot.agents a
                   JOIN ot.orgs o ON o.id = a.org_id
                  WHERE o.state <> 'trashed'
                    AND a.state = 'live'
                    AND a.provider = $1
                    AND a.frozen IS NOT NULL
                    AND coalesce((a.frozen ->> 'limit')::boolean, false) = true
                    AND coalesce(a.frozen ->> 'cause', '') NOT IN ('auth', 'balance', 'org_accounts')
                    AND (($2::boolean AND a.account IS NULL) OR a.account = ANY($3::text[]))
                  ORDER BY a.id
                  LIMIT 256",
                &[&provider, &is_primary, &accounts],
            )
            .await,
        Err(_) => return,
    };
    let rows = match rows {
        Ok(r) => r,
        Err(e) => {
            tracing::warn!(provider, error = %e, "fresh-usage thaw scan failed");
            return;
        }
    };
    if rows.is_empty() {
        return;
    }
    let view = engine.accounts.view();
    let mut auto_resume_cache: HashMap<i64, bool> = HashMap::new();
    for r in rows {
        let agent_id: i64 = r.get(0);
        let org_id: i64 = r.get(1);
        let tier: String = r.get(2);
        let account: Option<String> = r.get(3);
        let frozen: Value = r.get(4);
        let Some(frozen_at) = frozen["at"].as_str().and_then(crate::util::parse_ts) else {
            continue;
        };
        // A refusal that happened at or after probe start always wins.
        if frozen_at >= observed {
            continue;
        }
        if !crate::usage::fresh_reading_has_room_in(&engine.catalog, provider, &tier, value) {
            continue;
        }
        if let Some(acct_id) = account.as_deref() {
            if view.get(acct_id).is_some_and(|a| a.limited_for_in(&engine.catalog, &tier, now).is_some()) {
                continue;
            }
        }
        let auto_resume = match auto_resume_cache.get(&org_id) {
            Some(&v) => v,
            None => {
                let v = crate::runtime::freeze::auto_resume_on(engine, org_id).await.unwrap_or(false);
                auto_resume_cache.insert(org_id, v);
                v
            }
        };
        if !auto_resume {
            continue;
        }
        match crate::runtime::freeze::thaw_matching(engine, org_id, agent_id, Some(&frozen)).await {
            Ok(true) => tracing::info!(
                org = org_id, agent = agent_id, provider, tier = %tier, %observed,
                "limit-frozen agent thawed by fresh provider usage with room"
            ),
            Ok(false) => {}
            Err(e) => tracing::warn!(
                org = org_id, agent = agent_id, provider, error = %format!("{e:#}"),
                "could not thaw limit-frozen agent after fresh provider usage"
            ),
        }
    }
}

/// Record a probe's readout in the usage history: under each registry row of
/// that login, and the provider's own login (no registry row of its own, or an
/// ambient one) once, under the name the usage board gives it (`claude/primary`).
#[nolog]
pub async fn profile_history(
    engine: &Engine,
    provider: &str,
    profile: Option<&str>,
    observed: DateTime<Utc>,
    value: &Value,
) {
    let ambient: std::collections::HashSet<String> = engine.accounts.view().all().into_iter()
        .filter(|a| a.ambient).map(|a| a.id.clone()).collect();
    for account in logins(engine, provider, profile).into_iter().filter(|a| !ambient.contains(a)) {
        crate::usage_history::record(engine, &account, provider, observed, value).await;
    }
    if profile.is_none() {
        crate::usage_history::record(engine, &format!("{provider}/primary"), provider, observed, value).await;
    }
}

/// The registry rows signed in with `profile` (None: the machine's own login).
#[logged]
fn logins(engine: &Engine, provider: &str, profile: Option<&str>) -> Vec<String> {
    engine
        .accounts
        .view()
        .all()
        .into_iter()
        .filter(|a| {
            a.provider == provider
                && !a.is_apikey()
                && (a.config_dir.as_deref() == profile || (profile.is_none() && a.ambient))
        })
        .map(|a| a.id.clone())
        .collect()
}

/// Called only after a provider request, never on cache hits or stale fallback.
/// Use request start, not completion, so a concurrent new refusal always wins.
#[nolog]
pub async fn usage(
    engine: &Engine,
    account: &str,
    provider: &str,
    observed: DateTime<Utc>,
    value: &Value,
) {
    if observed > Utc::now()
        || Utc::now() - observed > chrono::Duration::seconds(30)
        || value["available"] != true
        || !value["error"].is_null()
        || value["reauth_required"] == true
    {
        return;
    }
    let result: anyhow::Result<u64> = async {
        let client = engine.db.get().await?;
        let rows = client.query(
            "SELECT pool, win, at FROM ot.account_marks WHERE account = $1 AND at < $2 AND until > now() ORDER BY pool LIMIT 32",
            &[&account, &observed],
        ).await?;
        let mut cleared = 0;
        for r in rows {
            let pool: String = r.get(0);
            let win: Option<String> = r.get(1);
            let at: DateTime<Utc> = r.get(2);
            if usage_allows(provider, &pool, win.as_deref(), value) {
                let n = client.execute(
                    "DELETE FROM ot.account_marks WHERE account = $1 AND pool = $2 AND at = $3 AND until > now()",
                    &[&account, &pool, &at],
                ).await?;
                cleared += n;
                if n > 0 { tracing::info!(account, pool, %observed, "account limit mark cleared by fresh provider usage"); }
            }
        }
        Ok(cleared)
    }.await;
    refreshed(engine, result).await;
}

/// The captured account of a successful admitted turn, not its current binding.
/// Current Rust turns spend the default pool (legacy plan/pooled alias); never
/// clear an imported reserve or Fable-only mark from a different pool.
#[logged]
pub async fn success(engine: &Engine, account: &str, provider: &str, tier: &str, admitted: DateTime<Utc>) {
    let result: anyhow::Result<u64> = async {
        let client = engine.db.get().await?;
        let legacy_pool = match provider {
            "google" => format!("agy:{}", engine.catalog.antigravity_pool(tier)),
            // a Muse tier's own pool only: another model's limit stays marked
            "muse" => crate::providers::catalog::muse_pool(tier),
            "openai" => "openai-plan".into(), "claude" => "pooled".into(), _ => "default".into()
        };
        let default_pool = if matches!(provider, "google" | "muse") { legacy_pool.as_str() } else { "default" };
        let n = client.execute(
            "DELETE FROM ot.account_marks WHERE account = $1 AND pool IN ($4, $3) AND at < $2 AND until > now()",
            &[&account, &admitted, &legacy_pool, &default_pool],
        ).await?;
        if n > 0 { tracing::info!(account, %admitted, "account limit mark cleared by successful turn"); }
        Ok(n)
    }.await;
    refreshed(engine, result).await;
}

#[logged]
async fn refreshed(engine: &Engine, result: anyhow::Result<u64>) {
    match result {
        Ok(n) if n > 0 => match engine.accounts.reload(engine).await {
            Ok(()) => crate::accounts::publish(engine),
            Err(e) => tracing::warn!(error = %e, "cleared account marks could not be published"),
        },
        Err(e) => tracing::warn!(error = %e, "account mark reconciliation failed"),
        _ => {}
    }
}

/// Delete marks whose horizon passed more than a day ago, a small batch at a
/// time. A mark that has just passed stays a while, so `inspect` can still
/// show it as expired; one from days ago is only clutter.
#[logged]
pub async fn prune(engine: &Engine) {
    let result: anyhow::Result<u64> = async {
        let client = engine.db.get().await?;
        Ok(client.execute(
            "DELETE FROM ot.account_marks WHERE ctid IN (
               SELECT ctid FROM ot.account_marks WHERE until < now() - interval '1 day' LIMIT 500)",
            &[],
        ).await?)
    }.await;
    if let Ok(n) = &result {
        if *n > 0 { tracing::info!(pruned = n, "expired account marks pruned"); }
    }
    refreshed(engine, result).await;
}

// ------------------------------------------------------------ manual clear (3.x parity F01)

/// The fable mark a pooled/default mark carries when it was inferred with it.
const FABLE: &str = "fable";

#[nolog]
fn micros(t: DateTime<Utc>) -> i64 {
    t.timestamp_micros()
}

#[nolog]
fn secs(t: DateTime<Utc>) -> f64 {
    t.timestamp_micros() as f64 / 1e6
}

/// A stored mark, as read under the clear's row lock or for inspect.
struct Mark {
    pool: String,
    until: DateTime<Utc>,
    provenance: String,
    win: Option<String>,
    at: DateTime<Utc>,
}

#[logged]
impl Mark {
    #[nolog]
    fn of(r: &tokio_postgres::Row) -> Mark {
        Mark { pool: r.get(0), until: r.get(1), provenance: r.get(2), win: r.get(3), at: r.get(4) }
    }
    /// The exact values a clear must present back (3.x `mark_fingerprint`):
    /// any write to the mark since it was read changes at least one of them.
    #[nolog]
    fn fingerprint(&self) -> Value {
        serde_json::json!({ "until": secs(self.until), "observed_at": secs(self.at),
                            "provenance": self.provenance, "window": self.win.clone().unwrap_or_default() })
    }
    /// Does a caller's `expected` still name this exact mark? Times compare at
    /// the microsecond the database stores; a malformed fingerprint never matches.
    #[nolog]
    fn matches(&self, expected: &Value) -> bool {
        let us = |k: &str| expected[k].as_f64().filter(|v| v.is_finite()).map(|v| (v * 1e6).round() as i64);
        us("until") == Some(micros(self.until))
            && us("observed_at") == Some(micros(self.at))
            && expected["provenance"].as_str() == Some(self.provenance.as_str())
            && expected["window"].as_str().unwrap_or("") == self.win.as_deref().unwrap_or("")
    }
    #[nolog]
    fn snapshot(&self) -> Value {
        serde_json::json!({ "until": secs(self.until), "observed_at": secs(self.at),
                            "provenance": self.provenance, "window": self.win })
    }
}

/// Is this fable mark the inferred companion of this pooled mark? Same rule
/// as 3.x `_rides_with`: inferred, with the same horizon.
#[nolog]
fn rides_with(pooled: &Mark, fable: &Mark) -> bool {
    fable.provenance == "inferred" && fable.until == pooled.until
}

#[nolog]
fn pooled(pool: &str) -> bool {
    pool == "pooled" || pool == "default"
}

/// Every stored mark on one exact account row, with its freshness and the
/// `expected` fingerprint a clear must present (3.x `describe_marks`).
#[logged]
pub async fn describe(client: &deadpool_postgres::Object, account: &str) -> anyhow::Result<Vec<Value>> {
    let rows = client
        .query("SELECT pool, until, provenance, win, at FROM ot.account_marks WHERE account = $1 ORDER BY pool LIMIT 64", &[&account])
        .await?;
    let marks: Vec<Mark> = rows.iter().map(Mark::of).collect();
    let now = Utc::now();
    let fable = marks.iter().find(|m| m.pool == FABLE);
    Ok(marks
        .iter()
        .map(|m| {
            let mut e = serde_json::json!({
                "source": "registry", "account": account, "pool": m.pool,
                "state": if m.until > now { "active" } else { "expired" },
                "until": secs(m.until), "until_iso": crate::util::iso(m.until),
                "remaining_s": ((m.until - now).num_milliseconds() as f64 / 1000.0).max(0.0),
                "observed_at": secs(m.at), "age_s": (now - m.at).num_milliseconds() as f64 / 1000.0,
                "provenance": m.provenance, "window": m.win.clone().unwrap_or_default(),
                "expected": m.fingerprint() });
            if let (true, Some(f)) = (pooled(&m.pool), fable) {
                e["companion"] = serde_json::json!({ "pool": FABLE, "cleared_with_this": rides_with(m, f), "expected": f.fingerprint() });
            }
            e
        })
        .collect())
}

/// Who asked for a manual clear; kept in the audit row.
pub struct ClearBy<'a> {
    pub actor: &'a str,
    pub org_slug: Option<&'a str>,
    /// the clearing org's events log, for the agent tool
    pub org_id: Option<i64>,
    pub via: &'a str,
}

#[nolog]
fn with(mut v: Value, extra: Value) -> Value {
    if let (Some(o), Value::Object(x)) = (v.as_object_mut(), extra) {
        o.extend(x);
    }
    v
}

/// Remove ONE stored mark only if it is still exactly `expected` (3.x
/// `registry.clear_mark`). `changed` and `missing` write nothing; an expired
/// mark is deleted like an active one (user 2026-10-10), `was_expired` saying so.
/// Clearing pooled/default also removes an inferred fable companion with the
/// same horizon; any other fable mark is kept and reported. The delete and its
/// audit row commit in ONE transaction. Adds no capacity and resumes no agent.
#[logged]
pub async fn clear(
    engine: &Engine,
    account: &str,
    pool: &str,
    expected: &Value,
    companion_expected: Option<&Value>,
    reason: &str,
    by: &ClearBy<'_>,
) -> anyhow::Result<Value> {
    if pool.is_empty() {
        crate::refuse!(BadRequest, "name the pool to clear");
    }
    if !expected.is_object() {
        crate::refuse!(BadRequest, "expected must be the `expected` object inspect returned");
    }
    if reason.chars().count() > 500 {
        crate::refuse!(BadRequest, "reason is limited to 500 characters");
    }
    let base = serde_json::json!({ "account": account, "source": "registry", "pool": pool });
    let mut client = engine.db.get().await?;
    let tx = client.transaction().await?;
    let rows = tx
        .query(
            "SELECT pool, until, provenance, win, at FROM ot.account_marks WHERE account = $1 AND pool IN ($2, $3) FOR UPDATE",
            &[&account, &pool, &FABLE],
        )
        .await?;
    let marks: Vec<Mark> = rows.iter().map(Mark::of).collect();
    let Some(mark) = marks.iter().find(|m| m.pool == pool) else {
        return Ok(with(base, serde_json::json!({ "result": "missing", "current": null })));
    };
    if !mark.matches(expected) {
        return Ok(with(base, serde_json::json!({ "result": "changed", "current": mark.snapshot() })));
    }
    // an expired mark limits nothing any more; clearing it just removes the
    // record (user 2026-10-10: a refusal left it on the card for good)
    let expired = mark.until <= Utc::now();
    let mut cleared = serde_json::Map::new();
    let mut kept = serde_json::Map::new();
    cleared.insert(pool.to_string(), mark.snapshot());
    if let (true, Some(f)) = (pooled(pool), marks.iter().find(|m| m.pool == FABLE)) {
        if companion_expected.is_some_and(|c| !f.matches(c)) {
            return Ok(with(
                base,
                serde_json::json!({ "result": "changed", "current": mark.snapshot(), "companion_current": f.snapshot() }),
            ));
        }
        if rides_with(mark, f) {
            cleared.insert(FABLE.to_string(), f.snapshot());
        } else {
            kept.insert(FABLE.to_string(), f.snapshot());
        }
    }
    let pools: Vec<String> = cleared.keys().cloned().collect();
    tx.execute("DELETE FROM ot.account_marks WHERE account = $1 AND pool = ANY($2)", &[&account, &pools]).await?;
    let (cleared, kept) = (Value::Object(cleared), Value::Object(kept));
    let audit = tx
        .query_one(
            "INSERT INTO ot.account_mark_audit (actor, org, via, account, pool, cleared, kept, reason)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8) RETURNING id, at",
            &[&by.actor, &by.org_slug, &by.via, &account, &pool, &cleared, &kept, &reason],
        )
        .await?;
    let entry = serde_json::json!({ "id": audit.get::<_, i64>(0), "at": crate::util::iso(audit.get(1)), "actor": by.actor,
                                    "org": by.org_slug, "via": by.via, "account": account, "source": "registry",
                                    "pool": pool, "cleared": cleared, "kept": kept, "reason": reason });
    if let Some(org_id) = by.org_id {
        tx.execute(
            "INSERT INTO ot.events (org_id, op, actor, detail, via) VALUES ($1, 'account_mark_cleared', $2, $3, $4)",
            &[&org_id, &by.actor, &entry, &crate::caller::via_of(&by.actor)],
        )
        .await?;
    }
    tx.commit().await?;
    drop(client);
    refreshed(engine, Ok(1)).await;
    Ok(with(base, serde_json::json!({ "result": "cleared", "was_expired": expired, "cleared": cleared, "kept": kept, "audit": entry })))
}

#[cfg(test)]
mod room_and_thaw_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn openai_credits_allow_clearing_plan_marks_at_100_percent() {
        let reset = crate::util::iso(Utc::now() + chrono::Duration::hours(36));
        let bar = json!([{ "kind": "weekly_all", "group": "codex", "label": "7 d", "percent": 100.0, "is_active": true, "resets_at": reset }]);
        let bare = json!({ "available": true, "limits": bar });
        assert!(!usage_allows("openai", "default", Some("seven_day"), &bare));
        assert!(!usage_allows("openai", "openai-plan", None, &bare));

        let zero = json!({ "available": true, "limits": bar, "credits": { "balance": 0.0, "unit": "credits", "unlimited": false } });
        assert!(!usage_allows("openai", "default", Some("seven_day"), &zero));

        let funded = json!({ "available": true, "limits": bar, "credits": { "balance": 5.0, "unit": "credits", "unlimited": false } });
        assert!(usage_allows("openai", "default", Some("seven_day"), &funded), "balance > 0 must clear default mark");
        assert!(usage_allows("openai", "openai-plan", None, &funded), "balance > 0 must clear openai-plan mark");
        assert!(!usage_allows("openai", "reserve", None, &funded), "unsupported reserve pool stays untouched");

        let unlimited = json!({ "available": true, "limits": bar, "credits": { "balance": null, "unit": "credits", "unlimited": true } });
        assert!(usage_allows("openai", "default", None, &unlimited), "unlimited credits must clear default mark");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "requires an isolated orginbox_queue_fixture database"]
    async fn fresh_usage_with_room_thaws_limit_frozen_agents_respecting_race_causes_and_auto_resume() {
        let url = std::env::var("ORGTREE_ORGINBOX_TEST_URL").expect("explicit synthetic fixture URL");
        let cfg: tokio_postgres::Config = url.parse().unwrap();
        assert_eq!(cfg.get_dbname(), Some("orginbox_queue_fixture"));
        assert_eq!(cfg.get_user(), Some("orginbox_queue_fixture"));
        let (mut c, connection) = cfg.connect(tokio_postgres::NoTls).await.unwrap();
        tokio::spawn(async move { let _ = connection.await; });
        c.batch_execute("DROP SCHEMA IF EXISTS ot CASCADE; DROP TABLE IF EXISTS public.ot_migrations").await.unwrap();
        crate::migrate::run(&mut c, &|_| {}).await.unwrap();

        let root = std::path::PathBuf::from(std::env::var("ORGTREE_ORGINBOX_TEST_ROOT").expect("owned engine root"));
        let mut engine = Engine::for_tests(root.clone());
        let mgr = deadpool_postgres::Manager::from_config(
            cfg,
            tokio_postgres::NoTls,
            deadpool_postgres::ManagerConfig { recycling_method: deadpool_postgres::RecyclingMethod::Fast },
        );
        std::sync::Arc::get_mut(&mut engine).unwrap().db = deadpool_postgres::Pool::builder(mgr)
            .max_size(8)
            .runtime(deadpool_postgres::Runtime::Tokio1)
            .build()
            .unwrap();

        let org_auto: i64 = c
            .query_one("INSERT INTO ot.orgs(uuid,slug,name,settings) VALUES(gen_random_uuid(),'thaw-auto','Thaw Auto','{\"auto_resume\":true}') RETURNING id", &[])
            .await.unwrap().get(0);
        let org_manual: i64 = c
            .query_one("INSERT INTO ot.orgs(uuid,slug,name,settings) VALUES(gen_random_uuid(),'thaw-manual','Thaw Manual','{\"auto_resume\":false}') RETURNING id", &[])
            .await.unwrap().get(0);
        engine.orgs.insert(crate::orgs::provisional(org_auto, "thaw-auto".into(), "thaw-auto".into(), "Thaw Auto".into()));
        engine.orgs.insert(crate::orgs::provisional(org_manual, "thaw-manual".into(), "thaw-manual".into(), "Thaw Manual".into()));

        let profile_dir = root.join("openai-1-profile").to_string_lossy().to_string();
        c.execute(
            "INSERT INTO ot.accounts(id,provider,kind,label,identity,tint_ordinal,auth,config_dir,enabled,ord)
             VALUES('openai-1','openai','subscription','openai-1','{}'::jsonb,0,'authenticated',$1,true,0)",
            &[&profile_dir],
        ).await.unwrap();
        let now = Utc::now();
        let observed = now - chrono::Duration::seconds(2);
        let older_at = crate::util::iso(observed - chrono::Duration::seconds(60));
        let newer_at = crate::util::iso(observed + chrono::Duration::seconds(1));
        let future = crate::util::iso(now + chrono::Duration::hours(24));

        c.execute(
            "INSERT INTO ot.account_marks(account,pool,until,provenance,win,at) VALUES('openai-1','default',$1,'observed','seven_day',$2)",
            &[&(now + chrono::Duration::hours(24)), &(observed - chrono::Duration::seconds(60))],
        ).await.unwrap();
        engine.accounts.reload(&engine).await.unwrap();

        let insert_agent = |org_id: i64, name: &str, frozen: Value| {
            let c = &c;
            let name = name.to_string();
            async move {
                c.query_one(
                    "INSERT INTO ot.agents(org_id,name,tier,provider,account,state,born,frozen,limit_locked)
                     VALUES($1,$2,'sol','openai','openai-1','live','2026-12-08',$3,true) RETURNING id",
                    &[&org_id, &name, &frozen],
                ).await.unwrap().get::<_, i64>(0)
            }
        };
        let older_id = insert_agent(org_auto, "frozen-older", json!({
            "at": older_at, "until": future, "limit": true, "account": "openai-1", "resume_texts": ["retry me"]
        })).await;
        let newer_id = insert_agent(org_auto, "frozen-newer", json!({
            "at": newer_at, "until": future, "limit": true, "account": "openai-1"
        })).await;
        let auth_id = insert_agent(org_auto, "frozen-auth", json!({
            "at": older_at, "until": null, "limit": false, "cause": "auth", "account": "openai-1"
        })).await;
        let manual_id = insert_agent(org_manual, "frozen-manual", json!({
            "at": older_at, "until": future, "limit": true, "account": "openai-1"
        })).await;

        // Fresh read with OpenAI credits > 0 while 7 d bar stays 100%: must clear mark AND thaw older_id only.
        let credits_reading = json!({
            "available": true,
            "limits": [{ "kind": "weekly_all", "group": "codex", "label": "7 d", "percent": 100.0, "is_active": true, "resets_at": future }],
            "credits": { "balance": 20.0, "unit": "credits", "unlimited": false },
        });
        profile_usage(&engine, "openai", Some(&profile_dir), observed, &credits_reading).await;

        let is_frozen = |id: i64| {
            let c = &c;
            async move {
                c.query_one("SELECT frozen IS NOT NULL FROM ot.agents WHERE id = $1", &[&id]).await.unwrap().get::<_, bool>(0)
            }
        };
        assert!(!is_frozen(older_id).await, "older limit-frozen agent must thaw when fresh usage shows OpenAI credits room");
        assert!(is_frozen(newer_id).await, "newer refusal after observed start must stay frozen");
        assert!(is_frozen(auth_id).await, "auth-frozen agent must not thaw from usage room");
        assert!(is_frozen(manual_id).await, "org with auto_resume=false must not auto-thaw");

        let wake: Option<String> = c.query_opt(
            "SELECT body FROM ot.mail WHERE org_id = $1 AND recipient_agent_id = $2 ORDER BY id DESC LIMIT 1",
            &[&org_auto, &older_id],
        ).await.unwrap().map(|r| r.get(0));
        assert!(wake.as_deref().is_some_and(|b| b.contains("retry me")), "thaw must replay held request: {wake:?}");

        // Second scenario: ordinary < 100% read without extra credits also thaws a newly limit-frozen seat.
        let older_2 = insert_agent(org_auto, "frozen-older-bar", json!({
            "at": older_at, "until": future, "limit": true, "account": "openai-1"
        })).await;
        let bar_room = json!({
            "available": true,
            "limits": [{ "kind": "weekly_all", "group": "codex", "label": "7 d", "percent": 15.0, "is_active": false, "resets_at": future }],
        });
        profile_usage(&engine, "openai", Some(&profile_dir), observed, &bar_room).await;
        assert!(!is_frozen(older_2).await, "limit-frozen agent must thaw when fresh usage bar drops under 100%");
    }
}
