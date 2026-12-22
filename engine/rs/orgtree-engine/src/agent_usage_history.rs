//! Per-agent (and per-project member-sum) usage history (Orgtree 4.13.0,
//! @ticket:orgtree/per-agent-usage-tracking-a-usage-history-graph-p).
//!
//! Reads directly from `ot.turns` (indexed by `turns_agent_started`) with
//! PostgreSQL `date_bin` bucketing matching `usage_history.rs` (24h/7d/30d/90d),
//! plus O(1) account-share denominators from `ot.account_usage_hourly` and
//! optional window-delta upper-bound estimates from `ot.usage_history`.
//!
//! Truthfulness invariants:
//! - Unknown turn cost (`cost_source = 'unknown'`, e.g. Muse, Antigravity Claude,
//!   unpriced ACP) is NEVER returned or plotted as `0.0`: buckets and totals
//!   return `cost_usd: null` when no turn in scope has a known cost.
//! - Killed/null-metric turns count in `turns` and `killed` without poisoning
//!   `ms_turns` / average duration or inventing `$0.00` cost.
//! - Prompt-cache keepalive rows (`kind = 'keepalive'`) contribute to tokens,
//!   cost, and `ot.account_usage_hourly`, while `turns` / `ms_turns` count real
//!   turns (`kind = 'turn'`).
//! - Deleted agents' turns remain in `ot.account_usage_hourly` so account-share
//!   denominators stay truthful.
//! - Viewer and remote-member reads never include account email addresses.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use chrono::{DateTime, Duration, Timelike, Utc};
use serde_json::{json, Value};

use crate::engine::Engine;
use crate::http::nodes::Agent;
use crate::providers::catalog;
use crate::usage_history;
use crate::util::{iso, iso_opt};

/// Maximum descendant agents included in a project's member-sum usage history.
pub const MAX_PROJECT_MEMBERS: i64 = 512;
/// Maximum distinct `(account_lane, pool)` share series returned per query.
pub const MAX_ACCOUNT_SHARES: usize = 16;
/// Prune batch size for `ot.account_usage_hourly`.
const PRUNE_BATCH: i64 = 2000;
const PRUNE_ROUNDS: usize = 20;

/// Canonical account-lane id matching `ot.usage_history.account` (`claude/primary`,
/// `claude-5`, `openai/primary`, `google/primary`, `muse/primary`, `openrouter-N`,
/// `langserver:<id>`). Pure helper so every provider branch is unit-tested.
#[nolog]
pub fn canonical_lane_pure(
    provider: &str,
    account: Option<&str>,
    openrouter_key: Option<&str>,
    langserver_id: Option<&str>,
) -> Option<String> {
    let trimmed = account.map(str::trim).filter(|s| !s.is_empty());
    match provider {
        catalog::OPENROUTER => {
            if let Some(k) = openrouter_key.map(str::trim).filter(|s| !s.is_empty()) {
                return Some(k.to_string());
            }
            if let Some(a) = trimmed.filter(|a| !a.eq_ignore_ascii_case("primary")) {
                return Some(a.to_string());
            }
            Some("openrouter".to_string())
        }
        catalog::LANGSERVER => {
            if let Some(id) = langserver_id.map(str::trim).filter(|s| !s.is_empty()) {
                return Some(format!("langserver:{id}"));
            }
            Some("langserver".to_string())
        }
        catalog::CLAUDE | catalog::OPENAI | catalog::GOOGLE | catalog::MUSE => {
            match trimmed {
                Some(a) if !a.eq_ignore_ascii_case("primary") => Some(a.to_string()),
                _ => Some(format!("{provider}/primary")),
            }
        }
        other if !other.is_empty() => match trimmed {
            Some(a) if !a.eq_ignore_ascii_case("primary") => Some(a.to_string()),
            _ => Some(format!("{other}/primary")),
        },
        _ => trimmed.map(str::to_string),
    }
}

/// Resolve the canonical `account_lane` for a running turn from live engine state.
#[nolog]
pub fn canonical_lane(engine: &Engine, provider: &str, tier: &str, account: Option<&str>) -> Option<String> {
    if provider == catalog::OPENROUTER {
        let key = crate::openrouter::seat_key(engine, account);
        return canonical_lane_pure(provider, account, (!key.is_empty()).then_some(key.as_str()), None);
    }
    if provider == catalog::LANGSERVER {
        let server_id = crate::langserver::route_of(engine, tier)
            .and_then(|(s, _)| s["id"].as_str().map(str::to_string));
        return canonical_lane_pure(provider, account, None, server_id.as_deref());
    }
    // Check whether a bound account actually belongs to this provider (matching serving_account_of).
    let valid_acct = account
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("primary"))
        .and_then(|id| {
            let view = engine.accounts.view();
            match view.get(id) {
                Some(a) if a.provider == provider && !a.ambient => Some(a.id.clone()),
                Some(a) if a.provider == provider && a.ambient => None,
                Some(_) => None,
                None => Some(id.to_string()),
            }
        });
    canonical_lane_pure(provider, valid_acct.as_deref(), None, None)
}

/// Quota pool key matching `actor.rs` (`agy:gemini`, `agy:3p`, `muse:<tier>`, `default`).
#[nolog]
pub fn account_pool_in(cat: &catalog::Catalog, provider: &str, tier: &str) -> String {
    if provider == catalog::GOOGLE {
        format!("agy:{}", cat.antigravity_pool(tier))
    } else if provider == catalog::MUSE {
        catalog::muse_pool(if tier.is_empty() { "wonder" } else { tier })
    } else {
        "default".to_string()
    }
}

#[cfg(test)]
#[nolog]
pub fn account_pool(provider: &str, tier: &str) -> String {
    account_pool_in(catalog::shipped(), provider, tier)
}

/// Resolved cost, provenance source, estimated flag, and agent `cost_unknown` bit for one completed turn.
#[derive(Clone, Debug, PartialEq)]
pub struct TurnCostResolution {
    pub cost_usd: f64,
    pub cost_source: &'static str,
    pub estimated: bool,
    pub mark_agent_cost_unknown: bool,
}

/// Single source of truth for per-turn cost & provenance across every provider/harness,
/// including Q7a: pricing OpenRouter seats on OpenCode ACP from `openrouter::prices`.
#[nolog]
#[allow(clippy::too_many_arguments)]
pub fn resolve_turn_cost_in(
    cat: &catalog::Catalog,
    provider: &str,
    serving_tier: &str,
    acp: bool,
    codex: bool,
    agy: bool,
    muse: bool,
    raw_cost: f64,
    input: i64,
    cache_read: i64,
    cache_write: i64,
    output: i64,
    openrouter_prices: Option<(f64, f64, f64)>,
) -> TurnCostResolution {
    let langserver = provider == catalog::LANGSERVER;
    let openrouter = provider == catalog::OPENROUTER;
    let has_tokens = input + cache_read + output > 0;
    if langserver {
        return TurnCostResolution {
            cost_usd: 0.0,
            cost_source: "local",
            estimated: false,
            mark_agent_cost_unknown: false,
        };
    }
    if openrouter && acp {
        return match openrouter_prices {
            Some((pi, pc, po)) => {
                let cost = ((input + cache_write) as f64 * pi + cache_read as f64 * pc + output as f64 * po) / 1e6;
                TurnCostResolution {
                    cost_usd: if cost.is_finite() && cost >= 0.0 { cost } else { 0.0 },
                    cost_source: "priced",
                    estimated: false,
                    mark_agent_cost_unknown: false,
                }
            }
            None => TurnCostResolution {
                cost_usd: 0.0,
                cost_source: "unknown",
                estimated: false,
                mark_agent_cost_unknown: true,
            },
        };
    }
    if acp {
        return TurnCostResolution {
            cost_usd: 0.0,
            cost_source: "unknown",
            estimated: false,
            mark_agent_cost_unknown: true,
        };
    }
    if muse || (agy && cat.antigravity_claude(serving_tier)) {
        return TurnCostResolution {
            cost_usd: 0.0,
            cost_source: "unknown",
            estimated: false,
            mark_agent_cost_unknown: has_tokens,
        };
    }
    if openrouter && !codex {
        let cost = match openrouter_prices {
            Some((pi, pc, po)) => ((input + cache_write) as f64 * pi + cache_read as f64 * pc + output as f64 * po) / 1e6,
            None => raw_cost,
        };
        return TurnCostResolution {
            cost_usd: if cost.is_finite() && cost >= 0.0 { cost } else { 0.0 },
            cost_source: "priced",
            estimated: false,
            mark_agent_cost_unknown: false,
        };
    }
    let cost_source = if codex || agy || openrouter { "priced" } else { "cli" };
    let estimated = agy && cat.cost_is_estimate(serving_tier);
    TurnCostResolution {
        cost_usd: if raw_cost.is_finite() && raw_cost >= 0.0 { raw_cost } else { 0.0 },
        cost_source,
        estimated,
        mark_agent_cost_unknown: false,
    }
}

#[cfg(test)]
#[nolog]
#[allow(clippy::too_many_arguments)]
pub fn resolve_turn_cost(
    provider: &str,
    serving_tier: &str,
    acp: bool,
    codex: bool,
    agy: bool,
    muse: bool,
    raw_cost: f64,
    input: i64,
    cache_read: i64,
    cache_write: i64,
    output: i64,
    openrouter_prices: Option<(f64, f64, f64)>,
) -> TurnCostResolution {
    resolve_turn_cost_in(
        catalog::shipped(),
        provider,
        serving_tier,
        acp,
        codex,
        agy,
        muse,
        raw_cost,
        input,
        cache_read,
        cache_write,
        output,
        openrouter_prices,
    )
}

/// Cache-discounted token weight used as fallback denominator when a lane is unpriced
/// (Muse, Antigravity Claude, unpriced ACP, local language servers):
/// `1.0 * input + 0.1 * cache_read + 1.25 * cache_write + 5.0 * output`.
#[nolog]
pub fn weighted_tokens(input: i64, cache_read: i64, cache_write: i64, output: i64) -> f64 {
    (input.max(0) as f64)
        + 0.1 * (cache_read.max(0) as f64)
        + 1.25 * (cache_write.max(0) as f64)
        + 5.0 * (output.max(0) as f64)
}

/// Percentage share in `[0.0, 100.0]`, or `None` when the denominator is zero or non-finite.
#[nolog]
pub fn compute_share_pct(agent_weight: f64, total_weight: f64) -> Option<f64> {
    if !agent_weight.is_finite() || !total_weight.is_finite() || total_weight <= 0.0 || agent_weight < 0.0 {
        return None;
    }
    Some(((agent_weight / total_weight) * 100.0).clamp(0.0, 100.0))
}

/// Sum positive `used_pct` increments across consecutive `'reading'` rows without
/// counting a `'reset'` drop/jump as consumption.
#[nolog]
pub fn window_delta_from_readings(rows: &[(String, f64)]) -> f64 {
    let mut total = 0.0;
    let mut prev: Option<f64> = None;
    for (event, pct) in rows {
        if !pct.is_finite() {
            continue;
        }
        if event == "reset" {
            prev = Some(*pct);
            continue;
        }
        if let Some(p) = prev {
            if *pct > p {
                total += *pct - p;
            }
        }
        prev = Some(*pct);
    }
    total
}

/// Truncate a timestamp to the start of its UTC hour (`date_trunc('hour', ts)`).
#[nolog]
fn hour_floor(ts: DateTime<Utc>) -> DateTime<Utc> {
    ts.with_minute(0)
        .and_then(|t| t.with_second(0))
        .and_then(|t| t.with_nanosecond(0))
        .unwrap_or(ts)
}

/// Atomically upsert one completed turn or keepalive into `ot.account_usage_hourly`
/// inside the caller's existing database transaction.
#[nolog]
pub async fn record_hourly_in_tx(
    tx: &tokio_postgres::Transaction<'_>,
    account_lane: Option<&str>,
    pool: &str,
    started_at: DateTime<Utc>,
    cost_usd: Option<f64>,
    cost_known: bool,
    input_tokens: i64,
    cache_read: i64,
    cache_write: i64,
    output_tokens: i64,
    ms: i64,
) -> anyhow::Result<()> {
    let Some(lane) = account_lane.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(());
    };
    let hour_ts = hour_floor(started_at);
    let known_inc: i64 = if cost_known && cost_usd.is_some() { 1 } else { 0 };
    let cost_inc: f64 = if known_inc == 1 {
        cost_usd.filter(|c| c.is_finite() && *c >= 0.0).unwrap_or(0.0)
    } else {
        0.0
    };
    tx.execute(
        "INSERT INTO ot.account_usage_hourly (
           account_lane, pool, hour_ts, turns, cost_usd, known_cost_turns,
           input_tokens, cache_read, cache_write, output_tokens, ms
         ) VALUES ($1, $2, $3, 1, $4::float8::numeric, $5, $6, $7, $8, $9, $10)
         ON CONFLICT (account_lane, pool, hour_ts) DO UPDATE SET
           turns            = ot.account_usage_hourly.turns + 1,
           cost_usd         = ot.account_usage_hourly.cost_usd + EXCLUDED.cost_usd,
           known_cost_turns = ot.account_usage_hourly.known_cost_turns + EXCLUDED.known_cost_turns,
           input_tokens     = ot.account_usage_hourly.input_tokens + EXCLUDED.input_tokens,
           cache_read       = ot.account_usage_hourly.cache_read + EXCLUDED.cache_read,
           cache_write      = ot.account_usage_hourly.cache_write + EXCLUDED.cache_write,
           output_tokens    = ot.account_usage_hourly.output_tokens + EXCLUDED.output_tokens,
           ms               = ot.account_usage_hourly.ms + EXCLUDED.ms",
        &[
            &lane,
            &pool,
            &hour_ts,
            &cost_inc,
            &known_inc,
            &input_tokens.max(0),
            &cache_read.max(0),
            &cache_write.max(0),
            &output_tokens.max(0),
            &ms.max(0),
        ],
    )
    .await?;
    Ok(())
}

/// Drop `ot.account_usage_hourly` rows older than `usage_history::RETAIN_DAYS` (90 days).
#[logged]
pub async fn prune_hourly(engine: &Engine) {
    let result: anyhow::Result<u64> = async {
        let mut total = 0u64;
        for _ in 0..PRUNE_ROUNDS {
            let client = engine.db.get().await?;
            let n = client
                .execute(
                    "DELETE FROM ot.account_usage_hourly
                      WHERE (account_lane, pool, hour_ts) IN (
                        SELECT account_lane, pool, hour_ts FROM ot.account_usage_hourly
                         WHERE hour_ts < now() - make_interval(days => $1::int)
                         ORDER BY hour_ts LIMIT $2
                      )",
                    &[&(usage_history::RETAIN_DAYS as i32), &PRUNE_BATCH],
                )
                .await?;
            drop(client);
            total += n;
            if n < PRUNE_BATCH as u64 || engine.shutdown.is_cancelled() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        }
        Ok(total)
    }
    .await;
    match result {
        Ok(0) => {}
        Ok(n) => tracing::info!(rows = n, "old hourly account usage rollups pruned"),
        Err(e) => tracing::warn!(error = %format!("{e:#}"), "hourly account usage rollups could not be pruned"),
    }
}

/// SQL expression computing canonical `account_lane` for a turn row `t` joined with `ot.agents a`.
const LANE_SQL: &str = "CASE
  WHEN t.account_lane IS NOT NULL AND btrim(t.account_lane) <> '' THEN btrim(t.account_lane)
  WHEN t.account IS NOT NULL AND btrim(t.account) <> '' AND lower(btrim(t.account)) <> 'primary' THEN btrim(t.account)
  WHEN lower(coalesce(t.model, '')) LIKE 'claude%' THEN 'claude/primary'
  WHEN lower(coalesce(t.model, '')) LIKE 'gpt%'
    OR lower(coalesce(t.model, '')) LIKE 'o1%'
    OR lower(coalesce(t.model, '')) LIKE 'o3%'
    OR lower(coalesce(t.model, '')) LIKE 'o4%'
    OR lower(coalesce(t.model, '')) LIKE 'codex%' THEN 'openai/primary'
  WHEN lower(coalesce(t.model, '')) LIKE 'gemini%' THEN 'google/primary'
  WHEN lower(coalesce(t.model, '')) LIKE 'muse%'
    OR lower(coalesce(t.model, '')) LIKE 'wonder%'
    OR lower(coalesce(t.model, '')) LIKE 'spark%' THEN 'muse/primary'
  WHEN coalesce(t.provider, a.provider) IN ('claude', 'openai', 'google', 'muse') THEN coalesce(t.provider, a.provider) || '/primary'
  WHEN coalesce(t.provider, a.provider) = 'openrouter' THEN 'openrouter'
  WHEN coalesce(t.provider, a.provider) = 'langserver' THEN 'langserver'
  ELSE ''
END";

/// SQL expression computing canonical `provider` for a turn row `t` joined with `ot.agents a`.
const PROVIDER_SQL: &str = "CASE
  WHEN t.provider IS NOT NULL AND btrim(t.provider) <> '' THEN btrim(t.provider)
  WHEN lower(coalesce(t.model, '')) LIKE 'claude%' THEN 'claude'
  WHEN lower(coalesce(t.model, '')) LIKE 'gpt%'
    OR lower(coalesce(t.model, '')) LIKE 'o1%'
    OR lower(coalesce(t.model, '')) LIKE 'o3%'
    OR lower(coalesce(t.model, '')) LIKE 'o4%'
    OR lower(coalesce(t.model, '')) LIKE 'codex%' THEN 'openai'
  WHEN lower(coalesce(t.model, '')) LIKE 'gemini%' THEN 'google'
  WHEN lower(coalesce(t.model, '')) LIKE 'muse%'
    OR lower(coalesce(t.model, '')) LIKE 'wonder%'
    OR lower(coalesce(t.model, '')) LIKE 'spark%' THEN 'muse'
  ELSE coalesce(a.provider, '')
END";

/// SQL expression computing canonical `pool` for a turn row `t` joined with `ot.agents a`.
const POOL_SQL: &str = "CASE
  WHEN coalesce(t.provider, a.provider) = 'google' THEN
    CASE
      WHEN coalesce(t.tier, a.tier) IN ('agy-sonnet', 'agy-opus')
        OR lower(coalesce(t.model, '')) LIKE 'claude%' THEN 'agy:3p'
      ELSE 'agy:gemini'
    END
  WHEN coalesce(t.provider, a.provider) = 'muse' THEN
    'muse:' || coalesce(nullif(t.tier, ''), nullif(a.tier, ''), 'wonder')
  ELSE 'default'
END";

/// Recursive CTE returning up to `MAX_PROJECT_MEMBERS + 1` non-deleted descendant agent IDs
/// under a project node (`$1`), ordered deterministically by `(depth, id)`.
const PROJECT_MEMBERS_SQL: &str = "WITH RECURSIVE down(id, parent_id, org_id) AS (
    SELECT a.id, a.parent_id, a.org_id
      FROM ot.agents a JOIN ot.agents root ON root.id = $1
     WHERE a.parent_id = $1 AND a.id <> $1 AND a.org_id = root.org_id AND a.state <> 'deleted'
    UNION
    SELECT a.id, a.parent_id, a.org_id
      FROM ot.agents a JOIN down d ON a.parent_id = d.id
     WHERE a.id <> $1 AND a.org_id = d.org_id AND a.state <> 'deleted'
  ),
  ordered(id, depth) AS (
    SELECT id, 1 FROM down WHERE parent_id = $1
    UNION ALL
    SELECT d.id, o.depth + 1 FROM down d JOIN ordered o ON d.parent_id = o.id
  )
  SELECT a.id
    FROM ordered o JOIN ot.agents a ON a.id = o.id
   WHERE a.kind <> 'project'
   GROUP BY a.id
   ORDER BY min(o.depth), a.id
   LIMIT $2";

/// One aggregated bucket row read from `ot.turns`.
#[derive(Clone, Debug)]
pub struct BucketRow {
    pub t0: DateTime<Utc>,
    pub t1: DateTime<Utc>,
    pub turns: i64,
    pub keepalives: i64,
    pub errors: i64,
    pub killed: i64,
    pub input_tokens: i64,
    pub cache_read: i64,
    pub cache_write: i64,
    pub output_tokens: i64,
    pub known_cost_sum: f64,
    pub known_cost_turns: i64,
    pub unknown_cost_turns: i64,
    pub estimated_cost_turns: i64,
    pub ms: i64,
    pub ms_turns: i64,
}

/// One aggregated hourly/multi-hour slice for one `(account_lane, pool)`.
#[derive(Clone, Debug, Default)]
pub struct LaneTotals {
    pub turns: i64,
    pub cost_usd: f64,
    pub known_cost_turns: i64,
    pub unknown_cost_turns: i64,
    pub input_tokens: i64,
    pub cache_read: i64,
    pub cache_write: i64,
    pub output_tokens: i64,
}

#[derive(Clone, Debug)]
pub struct WindowDeltaInfo {
    pub window: String,
    pub label: String,
    pub account_delta_pts: f64,
}

#[derive(Clone, Debug)]
pub struct AccountShareInput {
    pub account: String,
    pub account_label: String,
    pub provider: String,
    pub pool: String,
    pub agent_by_bin: BTreeMap<DateTime<Utc>, LaneTotals>,
    pub total_by_bin: BTreeMap<DateTime<Utc>, LaneTotals>,
    pub share_bucket_s: i64,
    pub window_delta: Option<WindowDeltaInfo>,
}

/// Build the JSON representation of one `(account_lane, pool)` share card.
#[nolog]
pub fn build_account_share_json(input: &AccountShareInput) -> Value {
    let mut agent_cost = 0.0;
    let mut total_cost = 0.0;
    let mut agent_wt = 0.0;
    let mut total_wt = 0.0;
    let mut agent_turns = 0i64;
    let mut total_turns = 0i64;
    let mut agent_unknown = 0i64;
    let mut total_known = 0i64;
    for (bin, a) in &input.agent_by_bin {
        let t = input.total_by_bin.get(bin);
        agent_turns += a.turns;
        agent_cost += a.cost_usd;
        agent_unknown += a.unknown_cost_turns;
        agent_wt += weighted_tokens(a.input_tokens, a.cache_read, a.cache_write, a.output_tokens);
        if let Some(tot) = t {
            total_turns += tot.turns;
            total_cost += tot.cost_usd;
            total_known += tot.known_cost_turns;
            total_wt += weighted_tokens(tot.input_tokens, tot.cache_read, tot.cache_write, tot.output_tokens);
        }
    }
    // Include bins where other agents ran on this account during the same period for the period total.
    let mut period_total_turns = 0i64;
    let mut period_total_cost = 0.0;
    let mut period_total_known = 0i64;
    let mut period_total_wt = 0.0;
    for tot in input.total_by_bin.values() {
        period_total_turns += tot.turns;
        period_total_cost += tot.cost_usd;
        period_total_known += tot.known_cost_turns;
        period_total_wt += weighted_tokens(tot.input_tokens, tot.cache_read, tot.cache_write, tot.output_tokens);
    }
    // Ensure denominator is never smaller than numerator (e.g. if rollup lagged a single row).
    let denom_turns = period_total_turns.max(total_turns).max(agent_turns);
    let denom_cost = period_total_cost.max(total_cost).max(agent_cost);
    let denom_wt = period_total_wt.max(total_wt).max(agent_wt);

    let use_cost = agent_unknown == 0
        && period_total_known.max(total_known) > 0
        && denom_cost > 0.0;
    let method = if use_cost { "cost" } else { "weighted_tokens" };
    let share_pct = if use_cost {
        compute_share_pct(agent_cost, denom_cost)
    } else {
        compute_share_pct(agent_wt, denom_wt)
    };

    let mut points = Vec::new();
    for (bin_t0, a) in &input.agent_by_bin {
        let bin_t1 = *bin_t0 + Duration::seconds(input.share_bucket_s);
        let t = input.total_by_bin.get(bin_t0);
        let (aw, tw) = if use_cost {
            let aw = a.cost_usd;
            let tw = t.map(|x| x.cost_usd).unwrap_or(0.0).max(aw);
            (aw, tw)
        } else {
            let aw = weighted_tokens(a.input_tokens, a.cache_read, a.cache_write, a.output_tokens);
            let tw = t
                .map(|x| weighted_tokens(x.input_tokens, x.cache_read, x.cache_write, x.output_tokens))
                .unwrap_or(0.0)
                .max(aw);
            (aw, tw)
        };
        if let Some(pct) = compute_share_pct(aw, tw) {
            points.push(json!({
                "t0": iso(*bin_t0),
                "t1": iso(bin_t1),
                "share_pct": (pct * 10.0).round() / 10.0,
                "agent_weight": aw,
                "total_weight": tw,
            }));
        }
    }

    let window_delta_val = match (&input.window_delta, share_pct) {
        (Some(wd), Some(pct)) if wd.account_delta_pts > 0.0 => Some(json!({
            "window": wd.window,
            "label": wd.label,
            "account_delta_pts": (wd.account_delta_pts * 10.0).round() / 10.0,
            "est_agent_pts": ((pct / 100.0 * wd.account_delta_pts) * 10.0).round() / 10.0,
        })),
        _ => None,
    };

    json!({
        "account": input.account,
        "account_label": input.account_label,
        "provider": input.provider,
        "pool": input.pool,
        "method": method,
        "share_pct": share_pct.map(|p| (p * 10.0).round() / 10.0),
        "agent_turns": agent_turns,
        "total_turns": denom_turns,
        "points": points,
        "window_delta": window_delta_val,
    })
}

/// Assemble the complete response JSON from queried parts (pure, unit-tested directly).
#[nolog]
#[allow(clippy::too_many_arguments)]
pub fn assemble_response(
    node_name: &str,
    node_kind: &str,
    member_count: usize,
    members_truncated: bool,
    range: &str,
    since: DateTime<Utc>,
    until: DateTime<Utc>,
    bucket_s: i64,
    oldest: Option<DateTime<Utc>>,
    latest: Option<DateTime<Utc>>,
    models: Vec<String>,
    accounts: Vec<(String, String, String)>,
    buckets: Vec<BucketRow>,
    cost_sources: BTreeSet<String>,
    agent_cost_usd_total: f64,
    turns_cost_usd_total: f64,
    account_shares: Vec<Value>,
) -> Value {
    let mut tot_turns = 0i64;
    let mut tot_keepalives = 0i64;
    let mut tot_errors = 0i64;
    let mut tot_killed = 0i64;
    let mut tot_in = 0i64;
    let mut tot_cr = 0i64;
    let mut tot_cw = 0i64;
    let mut tot_out = 0i64;
    let mut tot_cost = 0.0f64;
    let mut tot_known_cost_turns = 0i64;
    let mut tot_unknown_cost_turns = 0i64;
    let mut tot_estimated_cost_turns = 0i64;
    let mut tot_ms = 0i64;
    let mut tot_ms_turns = 0i64;

    let mut buckets_out = Vec::with_capacity(buckets.len());
    for b in buckets {
        let total_tokens = b.input_tokens + b.cache_read + b.cache_write + b.output_tokens;
        let cost_usd = (b.known_cost_turns > 0).then_some(b.known_cost_sum);
        tot_turns += b.turns;
        tot_keepalives += b.keepalives;
        tot_errors += b.errors;
        tot_killed += b.killed;
        tot_in += b.input_tokens;
        tot_cr += b.cache_read;
        tot_cw += b.cache_write;
        tot_out += b.output_tokens;
        if b.known_cost_turns > 0 {
            tot_cost += b.known_cost_sum;
        }
        tot_known_cost_turns += b.known_cost_turns;
        tot_unknown_cost_turns += b.unknown_cost_turns;
        tot_estimated_cost_turns += b.estimated_cost_turns;
        tot_ms += b.ms;
        tot_ms_turns += b.ms_turns;

        buckets_out.push(json!({
            "t0": iso(b.t0),
            "t1": iso(b.t1),
            "turns": b.turns,
            "keepalives": b.keepalives,
            "errors": b.errors,
            "killed": b.killed,
            "input_tokens": b.input_tokens,
            "cache_read": b.cache_read,
            "cache_write": b.cache_write,
            "output_tokens": b.output_tokens,
            "total_tokens": total_tokens,
            "cost_usd": cost_usd,
            "known_cost_turns": b.known_cost_turns,
            "unknown_cost_turns": b.unknown_cost_turns,
            "ms": b.ms,
        }));
    }

    let tot_tokens = tot_in + tot_cr + tot_cw + tot_out;
    let tot_cost_opt = (tot_known_cost_turns > 0).then_some(tot_cost);
    let accounts_out: Vec<Value> = accounts
        .into_iter()
        .map(|(id, label, provider)| json!({ "id": id, "label": label, "provider": provider }))
        .collect();
    let sources_out: Vec<String> = cost_sources.into_iter().collect();

    json!({
        "node": node_name,
        "node_kind": node_kind,
        "member_count": member_count,
        "members_truncated": members_truncated,
        "range": range,
        "since": iso(since),
        "until": iso(until),
        "bucket_s": bucket_s,
        "oldest": iso_opt(oldest),
        "latest": iso_opt(latest),
        "filters": {
            "models": models,
            "accounts": accounts_out,
        },
        "buckets": buckets_out,
        "totals": {
            "turns": tot_turns,
            "keepalives": tot_keepalives,
            "errors": tot_errors,
            "killed": tot_killed,
            "input_tokens": tot_in,
            "cache_read": tot_cr,
            "cache_write": tot_cw,
            "output_tokens": tot_out,
            "total_tokens": tot_tokens,
            "cost_usd": tot_cost_opt,
            "known_cost_turns": tot_known_cost_turns,
            "unknown_cost_turns": tot_unknown_cost_turns,
            "cost_sources": sources_out,
            "estimated_cost_turns": tot_estimated_cost_turns,
            "ms": tot_ms,
            "ms_turns": tot_ms_turns,
            "agent_cost_usd_total": agent_cost_usd_total,
            "turns_cost_usd_total": turns_cost_usd_total,
            "cost_unknown": tot_unknown_cost_turns > 0,
        },
        "account_shares": account_shares,
    })
}

/// Safe account label lookup: uses registry display/label when allowed, or bare account id
/// when `hide_emails` is set (viewer tokens and remote members).
#[nolog]
pub fn account_label_for(
    engine: &Engine,
    history_labels: &HashMap<String, String>,
    account: &str,
    hide_emails: bool,
) -> String {
    if hide_emails {
        return account.to_string();
    }
    let view = engine.accounts.view();
    let a = view.get(account);
    a.filter(|a| a.email.as_deref().is_some_and(|e| !e.is_empty()))
        .map(|a| a.display())
        .or_else(|| history_labels.get(account).cloned())
        .or_else(|| a.map(|a| a.display()))
        .unwrap_or_else(|| account.to_string())
}

/// Query per-agent or per-project usage history from PostgreSQL.
#[nolog]
pub async fn query_history(
    engine: &Engine,
    node: &Agent,
    range: &str,
    model_filter: Option<&str>,
    account_filter: Option<&str>,
    hide_emails: bool,
) -> anyhow::Result<Value> {
    let (span, bucket_s) = usage_history::range_secs(range)
        .ok_or_else(|| anyhow::anyhow!("unknown range {range}"))?;
    let until = Utc::now();
    let since = until - Duration::seconds(span);
    let client = engine.db.get().await?;
    query_history_with_client(
        engine,
        &client,
        node,
        range,
        since,
        until,
        bucket_s,
        model_filter,
        account_filter,
        hide_emails,
    )
    .await
}

#[nolog]
#[allow(clippy::too_many_arguments)]
pub(crate) async fn query_history_with_client(
    engine: &Engine,
    client: &tokio_postgres::Client,
    node: &Agent,
    range: &str,
    since: DateTime<Utc>,
    until: DateTime<Utc>,
    bucket_s: i64,
    model_filter: Option<&str>,
    account_filter: Option<&str>,
    hide_emails: bool,
) -> anyhow::Result<Value> {
    let is_project = node.kind == "project";
    let (target_ids, members_truncated) = if is_project {
        let rows = client
            .query(PROJECT_MEMBERS_SQL, &[&node.id, &(MAX_PROJECT_MEMBERS + 1)])
            .await?;
        let truncated = rows.len() as i64 > MAX_PROJECT_MEMBERS;
        let ids: Vec<i64> = rows
            .iter()
            .take(MAX_PROJECT_MEMBERS as usize)
            .map(|r| r.get(0))
            .collect();
        (ids, truncated)
    } else {
        (vec![node.id], false)
    };
    let member_count = target_ids.len();
    let node_kind = if is_project { "project" } else { "agent" };

    if target_ids.is_empty() {
        return Ok(assemble_response(
            &node.name,
            node_kind,
            0,
            false,
            range,
            since,
            until,
            bucket_s,
            None,
            None,
            Vec::new(),
            Vec::new(),
            Vec::new(),
            BTreeSet::new(),
            0.0,
            0.0,
            Vec::new(),
        ));
    }

    let model_f = model_filter.map(str::trim).filter(|s| !s.is_empty()).unwrap_or("");
    let account_f = account_filter.map(str::trim).filter(|s| !s.is_empty()).unwrap_or("");

    // 1. Unfiltered lifetime bounds + cost totals for empty-period & historical keepalive footnotes.
    let bounds = client
        .query_one(
            "SELECT min(started_at),
                    max(started_at),
                    coalesce(sum(CASE WHEN cost_usd IS NOT NULL AND coalesce(cost_source, '') <> 'unknown' THEN cost_usd ELSE 0 END), 0)::float8
               FROM ot.turns
              WHERE agent_id = ANY($1)",
            &[&target_ids],
        )
        .await?;
    let oldest: Option<DateTime<Utc>> = bounds.get(0);
    let latest: Option<DateTime<Utc>> = bounds.get(1);
    let turns_cost_usd_total: f64 = bounds.get(2);
    let agent_cost_usd_total: f64 = client
        .query_one(
            "SELECT coalesce(sum(cost_usd), 0)::float8 FROM ot.agents WHERE id = ANY($1)",
            &[&target_ids],
        )
        .await?
        .get(0);

    // 2. Available filter values in [since, until] (unfiltered by model/account so dropdowns stay populated).
    let filter_sql = format!(
        "SELECT DISTINCT coalesce(t.model, '') AS model,
                ({LANE_SQL}) AS lane,
                ({PROVIDER_SQL}) AS prov
           FROM ot.turns t
           LEFT JOIN ot.agents a ON a.id = t.agent_id
          WHERE t.agent_id = ANY($1)
            AND t.started_at >= $2 AND t.started_at <= $3
          LIMIT 256"
    );
    let filter_rows = client.query(&filter_sql, &[&target_ids, &since, &until]).await?;
    let mut model_set: BTreeSet<String> = BTreeSet::new();
    let mut acct_providers: BTreeMap<String, String> = BTreeMap::new();
    for r in &filter_rows {
        let m: String = r.get(0);
        let lane: String = r.get(1);
        let prov: String = r.get(2);
        if !m.is_empty() {
            model_set.insert(m);
        }
        if !lane.is_empty() {
            acct_providers.entry(lane).or_insert(prov);
        }
    }

    // Account labels from recent ot.usage_history (same pattern as usage_history.rs:332).
    let lane_keys: Vec<String> = acct_providers.keys().cloned().collect();
    let history_labels: HashMap<String, String> = if hide_emails || lane_keys.is_empty() {
        HashMap::new()
    } else {
        client
            .query(
                "SELECT DISTINCT ON (account) account, label
                   FROM ot.usage_history
                  WHERE account = ANY($1) AND event = 'reading' AND win = '' AND label IS NOT NULL
                  ORDER BY account, observed_at DESC, id DESC",
                &[&lane_keys],
            )
            .await?
            .iter()
            .map(|r| (r.get(0), r.get(1)))
            .collect()
    };

    let models: Vec<String> = model_set.into_iter().collect();
    let accounts: Vec<(String, String, String)> = acct_providers
        .iter()
        .map(|(lane, prov)| {
            (
                lane.clone(),
                account_label_for(engine, &history_labels, lane, hide_emails),
                prov.clone(),
            )
        })
        .collect();

    // 3. Bucketed turn metrics via date_bin (exact parity with usage_history.rs).
    let buckets_sql = format!(
        "SELECT date_bin(make_interval(secs => $4), t.started_at, $2) AS b0,
                count(*) FILTER (WHERE t.kind = 'turn')::bigint AS turns,
                count(*) FILTER (WHERE t.kind = 'keepalive')::bigint AS keepalives,
                count(*) FILTER (WHERE t.kind = 'turn' AND t.error IS NOT NULL)::bigint AS errors,
                count(*) FILTER (WHERE t.kind = 'turn' AND t.killed)::bigint AS killed,
                coalesce(sum(coalesce(t.input_tokens, 0)), 0)::bigint AS inp,
                coalesce(sum(coalesce(t.cache_read, 0)), 0)::bigint AS cr,
                coalesce(sum(coalesce(t.cache_write, 0)), 0)::bigint AS cw,
                coalesce(sum(coalesce(t.toks, 0)), 0)::bigint AS out_toks,
                coalesce(sum(CASE WHEN t.cost_usd IS NOT NULL AND coalesce(t.cost_source, '') <> 'unknown' THEN t.cost_usd ELSE 0 END), 0)::float8 AS cost_sum,
                count(*) FILTER (WHERE t.cost_usd IS NOT NULL AND coalesce(t.cost_source, '') <> 'unknown')::bigint AS known_cost_turns,
                count(*) FILTER (WHERE t.cost_source = 'unknown')::bigint AS unknown_cost_turns,
                count(*) FILTER (WHERE t.estimated)::bigint AS estimated_cost_turns,
                coalesce(sum(CASE WHEN t.kind = 'turn' THEN coalesce(t.ms, 0) ELSE 0 END), 0)::bigint AS ms_sum,
                count(*) FILTER (WHERE t.kind = 'turn' AND t.ms IS NOT NULL)::bigint AS ms_turns
           FROM ot.turns t
           LEFT JOIN ot.agents a ON a.id = t.agent_id
          WHERE t.agent_id = ANY($1)
            AND t.started_at >= $2 AND t.started_at <= $3
            AND ($5 = '' OR coalesce(t.model, '') = $5)
            AND ($6 = '' OR ({LANE_SQL}) = $6)
          GROUP BY 1
          ORDER BY 1
          LIMIT 400"
    );
    let bucket_rows = client
        .query(
            &buckets_sql,
            &[&target_ids, &since, &until, &(bucket_s as f64), &model_f, &account_f],
        )
        .await?;
    let buckets: Vec<BucketRow> = bucket_rows
        .iter()
        .map(|r| {
            let t0: DateTime<Utc> = r.get(0);
            BucketRow {
                t0,
                t1: t0 + Duration::seconds(bucket_s),
                turns: r.get(1),
                keepalives: r.get(2),
                errors: r.get(3),
                killed: r.get(4),
                input_tokens: r.get(5),
                cache_read: r.get(6),
                cache_write: r.get(7),
                output_tokens: r.get(8),
                known_cost_sum: r.get(9),
                known_cost_turns: r.get(10),
                unknown_cost_turns: r.get(11),
                estimated_cost_turns: r.get(12),
                ms: r.get(13),
                ms_turns: r.get(14),
            }
        })
        .collect();

    // 4. Distinct cost_sources in filtered period.
    let sources_sql = format!(
        "SELECT DISTINCT t.cost_source
           FROM ot.turns t
           LEFT JOIN ot.agents a ON a.id = t.agent_id
          WHERE t.agent_id = ANY($1)
            AND t.started_at >= $2 AND t.started_at <= $3
            AND t.cost_source IS NOT NULL AND t.cost_source <> ''
            AND ($4 = '' OR coalesce(t.model, '') = $4)
            AND ($5 = '' OR ({LANE_SQL}) = $5)
          LIMIT 16"
    );
    let source_rows = client
        .query(&sources_sql, &[&target_ids, &since, &until, &model_f, &account_f])
        .await?;
    let cost_sources: BTreeSet<String> = source_rows.iter().map(|r| r.get(0)).collect();

    // 5. Account share series (aligned to whole hours: max(bucket_s, 3600) so ot.account_usage_hourly aligns cleanly).
    let share_bucket_s = bucket_s.max(3600);
    let share_origin = hour_floor(since);
    let agent_share_sql = format!(
        "SELECT ({LANE_SQL}) AS lane,
                ({POOL_SQL}) AS pool,
                ({PROVIDER_SQL}) AS prov,
                date_bin(make_interval(secs => $4), date_trunc('hour', t.started_at), $5) AS b0,
                count(*)::bigint AS turns,
                coalesce(sum(CASE WHEN t.cost_usd IS NOT NULL AND coalesce(t.cost_source, '') <> 'unknown' THEN t.cost_usd ELSE 0 END), 0)::float8 AS cost_sum,
                count(*) FILTER (WHERE t.cost_usd IS NOT NULL AND coalesce(t.cost_source, '') <> 'unknown')::bigint AS known_cost_turns,
                count(*) FILTER (WHERE t.cost_source = 'unknown')::bigint AS unknown_cost_turns,
                coalesce(sum(coalesce(t.input_tokens, 0)), 0)::bigint AS inp,
                coalesce(sum(coalesce(t.cache_read, 0)), 0)::bigint AS cr,
                coalesce(sum(coalesce(t.cache_write, 0)), 0)::bigint AS cw,
                coalesce(sum(coalesce(t.toks, 0)), 0)::bigint AS out_toks
           FROM ot.turns t
           LEFT JOIN ot.agents a ON a.id = t.agent_id
          WHERE t.agent_id = ANY($1)
            AND t.started_at >= $2 AND t.started_at <= $3
            AND ({LANE_SQL}) <> ''
            AND ($6 = '' OR coalesce(t.model, '') = $6)
            AND ($7 = '' OR ({LANE_SQL}) = $7)
          GROUP BY 1, 2, 3, 4
          ORDER BY 1, 2, 4
          LIMIT 4096"
    );
    let share_rows = client
        .query(
            &agent_share_sql,
            &[
                &target_ids,
                &since,
                &until,
                &(share_bucket_s as f64),
                &share_origin,
                &model_f,
                &account_f,
            ],
        )
        .await?;

    let mut per_lane: HashMap<(String, String), (String, BTreeMap<DateTime<Utc>, LaneTotals>, i64)> = HashMap::new();
    for r in &share_rows {
        let lane: String = r.get(0);
        let pool: String = r.get(1);
        let prov: String = r.get(2);
        let b0: DateTime<Utc> = r.get(3);
        let turns: i64 = r.get(4);
        let entry = per_lane
            .entry((lane, pool))
            .or_insert_with(|| (prov, BTreeMap::new(), 0));
        entry.2 += turns;
        let cell = entry.1.entry(b0).or_default();
        cell.turns += turns;
        cell.cost_usd += r.get::<_, f64>(5);
        cell.known_cost_turns += r.get::<_, i64>(6);
        cell.unknown_cost_turns += r.get::<_, i64>(7);
        cell.input_tokens += r.get::<_, i64>(8);
        cell.cache_read += r.get::<_, i64>(9);
        cell.cache_write += r.get::<_, i64>(10);
        cell.output_tokens += r.get::<_, i64>(11);
    }

    let mut ranked_lanes: Vec<((String, String), (String, BTreeMap<DateTime<Utc>, LaneTotals>, i64))> =
        per_lane.into_iter().collect();
    ranked_lanes.sort_by(|a, b| b.1 .2.cmp(&a.1 .2).then_with(|| a.0.cmp(&b.0)));
    ranked_lanes.truncate(MAX_ACCOUNT_SHARES);

    let mut account_shares = Vec::with_capacity(ranked_lanes.len());
    if !ranked_lanes.is_empty() {
        let wanted_lanes: Vec<String> = ranked_lanes
            .iter()
            .map(|((l, _), _)| l.clone())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let rollup_rows = client
            .query(
                "SELECT account_lane, pool,
                        date_bin(make_interval(secs => $3), hour_ts, $4) AS b0,
                        coalesce(sum(turns), 0)::bigint,
                        coalesce(sum(cost_usd), 0)::float8,
                        coalesce(sum(known_cost_turns), 0)::bigint,
                        coalesce(sum(input_tokens), 0)::bigint,
                        coalesce(sum(cache_read), 0)::bigint,
                        coalesce(sum(cache_write), 0)::bigint,
                        coalesce(sum(output_tokens), 0)::bigint
                   FROM ot.account_usage_hourly
                  WHERE account_lane = ANY($1)
                    AND hour_ts >= $2 AND hour_ts <= $5
                  GROUP BY 1, 2, 3
                  ORDER BY 1, 2, 3",
                &[&wanted_lanes, &share_origin, &(share_bucket_s as f64), &share_origin, &until],
            )
            .await?;
        let mut rollup_map: HashMap<(String, String), BTreeMap<DateTime<Utc>, LaneTotals>> = HashMap::new();
        for r in &rollup_rows {
            let lane: String = r.get(0);
            let pool: String = r.get(1);
            let b0: DateTime<Utc> = r.get(2);
            rollup_map.entry((lane, pool)).or_default().insert(
                b0,
                LaneTotals {
                    turns: r.get(3),
                    cost_usd: r.get(4),
                    known_cost_turns: r.get(5),
                    unknown_cost_turns: 0,
                    input_tokens: r.get(6),
                    cache_read: r.get(7),
                    cache_write: r.get(8),
                    output_tokens: r.get(9),
                },
            );
        }

        // Optional window delta from ot.usage_history for these account lanes in [since, until].
        let uh_rows = client
            .query(
                "SELECT account, win, grp, label, event, used_pct
                   FROM ot.usage_history
                  WHERE account = ANY($1)
                    AND observed_at >= $2 AND observed_at <= $3
                    AND state = 'ok' AND win <> '' AND used_pct IS NOT NULL
                  ORDER BY account, win, grp, observed_at, id
                  LIMIT 8192",
                &[&wanted_lanes, &since, &until],
            )
            .await?;
        let mut uh_series: HashMap<(String, String, String), (Option<String>, Vec<(String, f64)>)> = HashMap::new();
        for r in &uh_rows {
            let acct: String = r.get(0);
            let win: String = r.get(1);
            let grp: String = r.get(2);
            let label: Option<String> = r.get(3);
            let event: String = r.get(4);
            let pct: f64 = r.get(5);
            let e = uh_series.entry((acct, win, grp)).or_insert_with(|| (label.clone(), Vec::new()));
            if e.0.is_none() && label.is_some() {
                e.0 = label;
            }
            e.1.push((event, pct));
        }

        for ((lane, pool), (prov, agent_by_bin, _)) in ranked_lanes {
            let total_by_bin = rollup_map.remove(&(lane.clone(), pool.clone())).unwrap_or_default();
            let window_delta = pick_window_delta(&uh_series, &lane, &pool);
            let label = account_label_for(engine, &history_labels, &lane, hide_emails);
            account_shares.push(build_account_share_json(&AccountShareInput {
                account: lane,
                account_label: label,
                provider: prov,
                pool,
                agent_by_bin,
                total_by_bin,
                share_bucket_s,
                window_delta,
            }));
        }
    }

    Ok(assemble_response(
        &node.name,
        node_kind,
        member_count,
        members_truncated,
        range,
        since,
        until,
        bucket_s,
        oldest,
        latest,
        models,
        accounts,
        buckets,
        cost_sources,
        agent_cost_usd_total,
        turns_cost_usd_total,
        account_shares,
    ))
}

/// Select the most representative percentage window for `(lane, pool)` from `ot.usage_history`
/// and sum its positive increments across non-reset consecutive readings.
#[nolog]
fn pick_window_delta(
    uh_series: &HashMap<(String, String, String), (Option<String>, Vec<(String, f64)>)>,
    lane: &str,
    pool: &str,
) -> Option<WindowDeltaInfo> {
    let mut best: Option<(i32, usize, WindowDeltaInfo)> = None;
    for ((acct, win, grp), (label, rows)) in uh_series {
        if acct != lane || rows.len() < 2 {
            continue;
        }
        let g = grp.to_ascii_lowercase();
        let w = win.to_ascii_lowercase();
        if pool == "agy:3p" && !(g.contains("claude") || g.contains("3p") || g.contains("gpt")) {
            continue;
        }
        if pool == "agy:gemini" && !g.contains("gemini") {
            continue;
        }
        let delta = window_delta_from_readings(rows);
        if delta <= 0.0 {
            continue;
        }
        let rank = match w.as_str() {
            "weekly_all" | "weekly" => 3,
            "weekly_scoped" => 2,
            "session" => 1,
            _ => 0,
        };
        let display_label = label
            .clone()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| match w.as_str() {
                "weekly_all" | "weekly" => "Weekly".to_string(),
                "weekly_scoped" => "Weekly (scoped)".to_string(),
                "session" => "Session".to_string(),
                _ => win.clone(),
            });
        let cand = (
            rank,
            rows.len(),
            WindowDeltaInfo {
                window: win.clone(),
                label: display_label,
                account_delta_pts: delta,
            },
        );
        if best.as_ref().is_none_or(|b| (cand.0, cand.1) > (b.0, b.1)) {
            best = Some(cand);
        }
    }
    best.map(|(_, _, info)| info)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn ts(h: u32, m: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 14, h, m, 0).unwrap()
    }

    #[test]
    fn canonical_lane_and_pool_cover_every_provider() {
        assert_eq!(canonical_lane_pure(catalog::CLAUDE, None, None, None).as_deref(), Some("claude/primary"));
        assert_eq!(canonical_lane_pure(catalog::CLAUDE, Some("primary"), None, None).as_deref(), Some("claude/primary"));
        assert_eq!(canonical_lane_pure(catalog::CLAUDE, Some("claude-5"), None, None).as_deref(), Some("claude-5"));
        assert_eq!(canonical_lane_pure(catalog::OPENAI, None, None, None).as_deref(), Some("openai/primary"));
        assert_eq!(canonical_lane_pure(catalog::GOOGLE, None, None, None).as_deref(), Some("google/primary"));
        assert_eq!(canonical_lane_pure(catalog::MUSE, None, None, None).as_deref(), Some("muse/primary"));
        assert_eq!(canonical_lane_pure(catalog::OPENROUTER, None, Some("openrouter-1"), None).as_deref(), Some("openrouter-1"));
        assert_eq!(canonical_lane_pure(catalog::OPENROUTER, Some("openrouter-2"), Some("openrouter-2"), None).as_deref(), Some("openrouter-2"));
        assert_eq!(canonical_lane_pure(catalog::LANGSERVER, None, None, Some("ollama-local")).as_deref(), Some("langserver:ollama-local"));

        assert_eq!(account_pool(catalog::GOOGLE, "neon"), "agy:gemini");
        assert_eq!(account_pool(catalog::GOOGLE, "agy-opus"), "agy:3p");
        assert_eq!(account_pool(catalog::GOOGLE, "agy-sonnet"), "agy:3p");
        assert_eq!(account_pool(catalog::MUSE, "wonder"), "muse:wonder");
        assert_eq!(account_pool(catalog::CLAUDE, "opus"), "default");
        assert_eq!(account_pool(catalog::OPENAI, "sol"), "default");
    }

    #[test]
    fn resolve_turn_cost_is_truthful_across_providers_and_prices_openrouter_acp() {
        // Q7a: OpenRouter on OpenCode ACP with known prices -> priced, not unknown!
        let or_acp = resolve_turn_cost(
            catalog::OPENROUTER,
            "or-deepseek",
            true,
            false,
            false,
            false,
            0.0,
            1_000_000,
            500_000,
            0,
            200_000,
            Some((2.0, 0.2, 10.0)),
        );
        assert_eq!(or_acp.cost_source, "priced");
        assert!(!or_acp.estimated);
        assert!(!or_acp.mark_agent_cost_unknown);
        assert!((or_acp.cost_usd - 4.1).abs() < 1e-9, "got {}", or_acp.cost_usd);

        // OpenRouter on OpenCode ACP without prices -> unknown (never $0 priced).
        let or_acp_missing = resolve_turn_cost(
            catalog::OPENROUTER,
            "or-custom",
            true,
            false,
            false,
            false,
            0.0,
            1000,
            0,
            0,
            500,
            None,
        );
        assert_eq!(or_acp_missing.cost_source, "unknown");
        assert!(or_acp_missing.mark_agent_cost_unknown);

        // Muse & Antigravity Claude -> unknown.
        let muse = resolve_turn_cost(catalog::MUSE, "wonder", false, false, false, true, 0.0, 500, 0, 0, 200, None);
        assert_eq!(muse.cost_source, "unknown");
        assert!(muse.mark_agent_cost_unknown);

        let agy_claude = resolve_turn_cost(catalog::GOOGLE, "agy-opus", false, false, true, false, 0.0, 500, 0, 0, 200, None);
        assert_eq!(agy_claude.cost_source, "unknown");
        assert!(agy_claude.mark_agent_cost_unknown);

        // Hydrogen -> priced + estimated = true.
        let hydrogen = resolve_turn_cost(catalog::GOOGLE, "hydrogen", false, false, true, false, 0.42, 1000, 0, 0, 500, None);
        assert_eq!(hydrogen.cost_source, "priced");
        assert!(hydrogen.estimated);
        assert!(!hydrogen.mark_agent_cost_unknown);
        assert!((hydrogen.cost_usd - 0.42).abs() < 1e-9);

        // Local langserver -> local $0.
        let local = resolve_turn_cost(catalog::LANGSERVER, "ls-1", true, false, false, false, 0.0, 1000, 0, 0, 500, None);
        assert_eq!(local.cost_source, "local");
        assert_eq!(local.cost_usd, 0.0);
        assert!(!local.mark_agent_cost_unknown);

        // Claude CLI -> cli.
        let claude = resolve_turn_cost(catalog::CLAUDE, "opus", false, false, false, false, 1.25, 1000, 5000, 500, 300, None);
        assert_eq!(claude.cost_source, "cli");
        assert!((claude.cost_usd - 1.25).abs() < 1e-9);
    }

    #[test]
    fn share_and_window_delta_handle_zero_denominators_and_resets() {
        assert_eq!(compute_share_pct(10.0, 0.0), None);
        assert_eq!(compute_share_pct(10.0, -5.0), None);
        assert_eq!(compute_share_pct(f64::NAN, 10.0), None);
        assert_eq!(compute_share_pct(25.0, 100.0), Some(25.0));
        assert_eq!(compute_share_pct(120.0, 100.0), Some(100.0));

        // Cache-discounted weights: 1.0*in + 0.1*cr + 1.25*cw + 5.0*out
        assert!((weighted_tokens(100, 1000, 40, 20) - 350.0).abs() < 1e-9);

        // Window delta: 10->25 (+15), reset to 2 (not counted!), 2->14 (+12), dip to 13 (ignored), 13->18 (+5) => 32.0
        let rows = vec![
            ("reading".into(), 10.0),
            ("reading".into(), 25.0),
            ("reset".into(), 2.0),
            ("reading".into(), 14.0),
            ("reading".into(), 13.0),
            ("reading".into(), 18.0),
        ];
        assert!((window_delta_from_readings(&rows) - 32.0).abs() < 1e-9);
    }

    #[test]
    fn assemble_response_never_plots_unknown_cost_as_zero_and_keeps_killed_separate() {
        let b_unknown = BucketRow {
            t0: ts(10, 0),
            t1: ts(10, 40),
            turns: 2,
            keepalives: 0,
            errors: 0,
            killed: 1,
            input_tokens: 1000,
            cache_read: 500,
            cache_write: 0,
            output_tokens: 300,
            known_cost_sum: 0.0,
            known_cost_turns: 0,
            unknown_cost_turns: 1,
            estimated_cost_turns: 0,
            ms: 12_000,
            ms_turns: 1,
        };
        let out = assemble_response(
            "muse-agent",
            "agent",
            1,
            false,
            "7d",
            ts(0, 0),
            ts(12, 0),
            2400,
            Some(ts(10, 0)),
            Some(ts(10, 15)),
            vec!["wonder".into()],
            vec![("muse/primary".into(), "muse/primary".into(), "muse".into())],
            vec![b_unknown],
            BTreeSet::from(["unknown".into()]),
            0.0,
            0.0,
            vec![],
        );
        assert!(out["buckets"][0]["cost_usd"].is_null(), "unknown-only bucket must have null cost_usd");
        assert!(out["totals"]["cost_usd"].is_null(), "unknown-only total must have null cost_usd");
        assert_eq!(out["totals"]["cost_unknown"], true);
        assert_eq!(out["totals"]["turns"], 2);
        assert_eq!(out["totals"]["killed"], 1);
        assert_eq!(out["totals"]["ms_turns"], 1, "killed null-ms turn excluded from ms_turns");
    }

    #[test]
    fn account_share_uses_cost_when_priced_and_weighted_tokens_when_unpriced() {
        let mut a_bins = BTreeMap::new();
        let mut t_bins = BTreeMap::new();
        a_bins.insert(
            ts(10, 0),
            LaneTotals {
                turns: 2,
                cost_usd: 3.0,
                known_cost_turns: 2,
                unknown_cost_turns: 0,
                input_tokens: 100,
                cache_read: 0,
                cache_write: 0,
                output_tokens: 50,
            },
        );
        t_bins.insert(
            ts(10, 0),
            LaneTotals {
                turns: 6,
                cost_usd: 10.0,
                known_cost_turns: 6,
                unknown_cost_turns: 0,
                input_tokens: 1000,
                cache_read: 0,
                cache_write: 0,
                output_tokens: 500,
            },
        );
        let priced = build_account_share_json(&AccountShareInput {
            account: "claude/primary".into(),
            account_label: "claude/primary".into(),
            provider: "claude".into(),
            pool: "default".into(),
            agent_by_bin: a_bins,
            total_by_bin: t_bins,
            share_bucket_s: 3600,
            window_delta: Some(WindowDeltaInfo {
                window: "weekly".into(),
                label: "Weekly".into(),
                account_delta_pts: 20.0,
            }),
        });
        assert_eq!(priced["method"], "cost");
        assert_eq!(priced["share_pct"], 30.0);
        assert_eq!(priced["window_delta"]["est_agent_pts"], 6.0);

        let mut u_a = BTreeMap::new();
        let mut u_t = BTreeMap::new();
        u_a.insert(
            ts(10, 0),
            LaneTotals {
                turns: 1,
                cost_usd: 0.0,
                known_cost_turns: 0,
                unknown_cost_turns: 1,
                input_tokens: 100,
                cache_read: 0,
                cache_write: 0,
                output_tokens: 20, // weight = 200
            },
        );
        u_t.insert(
            ts(10, 0),
            LaneTotals {
                turns: 4,
                cost_usd: 0.0,
                known_cost_turns: 0,
                unknown_cost_turns: 4,
                input_tokens: 300,
                cache_read: 0,
                cache_write: 0,
                output_tokens: 100, // weight = 800
            },
        );
        let unpriced = build_account_share_json(&AccountShareInput {
            account: "muse/primary".into(),
            account_label: "muse/primary".into(),
            provider: "muse".into(),
            pool: "muse:wonder".into(),
            agent_by_bin: u_a,
            total_by_bin: u_t,
            share_bucket_s: 3600,
            window_delta: None,
        });
        assert_eq!(unpriced["method"], "weighted_tokens");
        assert_eq!(unpriced["share_pct"], 25.0);
        assert!(unpriced["window_delta"].is_null());
    }

    #[tokio::test]
    #[ignore = "requires ORGTREE_TEST_PG_BIN pointing to a PostgreSQL bin directory"]
    async fn real_postgres_migration_query_and_portable_roundtrip() {
        use std::process::Command;
        use tokio_postgres::NoTls;

        let pg_bin = std::path::PathBuf::from(
            std::env::var("ORGTREE_TEST_PG_BIN").expect("ORGTREE_TEST_PG_BIN must point to postgres bin dir"),
        );
        let base = std::env::temp_dir().join(format!("orgtree-agent-usage-pg-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let data_dir = base.join("pgdata");
        std::fs::create_dir_all(&data_dir).unwrap();

        let status = Command::new(pg_bin.join("initdb"))
            .args(["-D", data_dir.to_str().unwrap(), "-U", "postgres", "-A", "trust", "--encoding=UTF8", "--no-locale"])
            .status()
            .unwrap();
        assert!(status.success(), "initdb failed");

        // Reserve an ephemeral loopback port.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);

        let log_file = base.join("pg.log");
        let start = Command::new(pg_bin.join("pg_ctl"))
            .args([
                "-D", data_dir.to_str().unwrap(),
                "-l", log_file.to_str().unwrap(),
                "-o", &format!("-h 127.0.0.1 -p {port} -k \"\""),
                "-w", "start",
            ])
            .status()
            .unwrap();
        assert!(start.success(), "pg_ctl start failed: {}", std::fs::read_to_string(&log_file).unwrap_or_default());

        struct StopGuard(std::path::PathBuf, std::path::PathBuf, std::path::PathBuf);
        impl Drop for StopGuard {
            fn drop(&mut self) {
                let _ = Command::new(self.0.join("pg_ctl"))
                    .args(["-D", self.1.to_str().unwrap(), "-m", "immediate", "stop"])
                    .status();
                let _ = std::fs::remove_dir_all(&self.2);
            }
        }
        let _guard = StopGuard(pg_bin.clone(), data_dir.clone(), base.clone());

        let conn_str = format!("host=127.0.0.1 port={port} user=postgres dbname=postgres");
        let (mut client, conn) = tokio_postgres::connect(&conn_str, NoTls).await.unwrap();
        let conn_task = tokio::spawn(async move { let _ = conn.await; });

        // Run all embedded migrations including 0105_agent_usage_history (twice for idempotence).
        crate::migrate::run(&mut client, &|_| {}).await.expect("migrations 0001..0105");
        crate::migrate::run(&mut client, &|_| {}).await.expect("migrations idempotent");

        // Seed org, project, live agent, archived agent, deleted agent.
        let org_id: i64 = client
            .query_one(
                "INSERT INTO ot.orgs (uuid, slug, name) VALUES (gen_random_uuid(), 'acme', 'Acme') RETURNING id",
                &[],
            )
            .await
            .unwrap()
            .get(0);
        let proj_id: i64 = client
            .query_one(
                "INSERT INTO ot.agents (org_id, name, tier, state, born, kind) VALUES ($1, 'core-team', 'project', 'live', 'test', 'project') RETURNING id",
                &[&org_id],
            )
            .await
            .unwrap()
            .get(0);
        let live_id: i64 = client
            .query_one(
                "INSERT INTO ot.agents (org_id, name, parent_id, tier, provider, state, born, cost_usd)
                 VALUES ($1, 'coder', $2, 'opus', 'claude', 'live', 'test', 3.50) RETURNING id",
                &[&org_id, &proj_id],
            )
            .await
            .unwrap()
            .get(0);
        let arch_id: i64 = client
            .query_one(
                "INSERT INTO ot.agents (org_id, name, parent_id, tier, provider, state, born, cost_usd)
                 VALUES ($1, 'retired-muse', $2, 'wonder', 'muse', 'archived', 'test', 0.0) RETURNING id",
                &[&org_id, &proj_id],
            )
            .await
            .unwrap()
            .get(0);
        let del_id: i64 = client
            .query_one(
                "INSERT INTO ot.agents (org_id, name, parent_id, tier, provider, state, born, cost_usd)
                 VALUES ($1, 'deleted-peer', NULL, 'opus', 'claude', 'deleted', 'test', 6.00) RETURNING id",
                &[&org_id],
            )
            .await
            .unwrap()
            .get(0);

        let now = Utc::now();
        let t1 = now - Duration::hours(2);
        let t2 = now - Duration::hours(1);

        // Insert turns + hourly rollups: live coder ($2.00 + $1.00 keepalive + 1 killed), archived muse (unknown cost), deleted peer ($6.00 on same claude/primary).
        let tx = client.transaction().await.unwrap();
        tx.execute(
            "INSERT INTO ot.turns (agent_id, started_at, ended_at, cost_usd, cost_source, estimated, toks, input_tokens, cache_read, cache_write, ms, killed, model, provider, tier, account_lane, kind)
             VALUES
               ($1, $4::timestamptz, $4::timestamptz + interval '15 seconds', 2.00, 'cli', false, 1000, 4000, 50000, 2000, 15000, false, 'claude-opus-4-6', 'claude', 'opus', 'claude/primary', 'turn'),
               ($1, $5::timestamptz, $5::timestamptz + interval '2 seconds',  1.00, 'cli', false, 20,   100,  40000, 0,    2000,  false, 'claude-opus-4-6', 'claude', 'opus', 'claude/primary', 'keepalive'),
               ($1, $5::timestamptz + interval '5 minutes', $5::timestamptz + interval '5 minutes', NULL, NULL, false, NULL, NULL, NULL, NULL, NULL, true, 'claude-opus-4-6', 'claude', 'opus', 'claude/primary', 'turn'),
               ($2, $4::timestamptz, $4::timestamptz + interval '10 seconds', 0.0, 'unknown', false, 800, 2000, 0, 0, 10000, false, 'wonder', 'muse', 'wonder', 'muse/primary', 'turn'),
               ($3, $4::timestamptz, $4::timestamptz + interval '20 seconds', 6.00, 'cli', false, 3000, 8000, 100000, 4000, 20000, false, 'claude-opus-4-6', 'claude', 'opus', 'claude/primary', 'turn')",
            &[&live_id, &arch_id, &del_id, &t1, &t2],
        ).await.unwrap();
        record_hourly_in_tx(&tx, Some("claude/primary"), "default", t1, Some(2.00), true, 4000, 50000, 2000, 1000, 15000).await.unwrap();
        record_hourly_in_tx(&tx, Some("claude/primary"), "default", t2, Some(1.00), true, 100, 40000, 0, 20, 2000).await.unwrap();
        record_hourly_in_tx(&tx, Some("muse/primary"), "muse:wonder", t1, None, false, 2000, 0, 0, 800, 10000).await.unwrap();
        // Deleted agent stays in account denominator ($6.00).
        record_hourly_in_tx(&tx, Some("claude/primary"), "default", t1, Some(6.00), true, 8000, 100000, 4000, 3000, 20000).await.unwrap();
        tx.commit().await.unwrap();

        // Seed account usage_history with a reading -> reading -> reset -> reading sequence.
        client.execute(
            "INSERT INTO ot.usage_history (observed_at, provider, account, win, grp, model, event, state, used_pct, label)
             VALUES
               ($1, 'claude', 'claude/primary', 'weekly', '', '', 'reading', 'ok', 10.0, 'Weekly'),
               ($2, 'claude', 'claude/primary', 'weekly', '', '', 'reading', 'ok', 40.0, 'Weekly')",
            &[&(now - Duration::hours(3)), &(now - Duration::minutes(30))],
        ).await.unwrap();

        let engine = Engine::for_tests(base.join("engine"));
        let coder = Agent { id: live_id, name: "coder".into(), state: "live".into(), parent_id: Some(proj_id), kind: "agent".into() };
        let res = query_history_with_client(&engine, &client, &coder, "7d", now - Duration::days(7), now, 2400, None, None, false).await.unwrap();
        assert_eq!(res["node"], "coder");
        assert_eq!(res["node_kind"], "agent");
        assert_eq!(res["totals"]["turns"], 2, "real turns = 1 done + 1 killed");
        assert_eq!(res["totals"]["keepalives"], 1);
        assert_eq!(res["totals"]["killed"], 1);
        assert_eq!(res["totals"]["ms_turns"], 1);
        assert!((res["totals"]["cost_usd"].as_f64().unwrap() - 3.0).abs() < 1e-6);
        assert!((res["totals"]["agent_cost_usd_total"].as_f64().unwrap() - 3.5).abs() < 1e-6, "lifetime > summed turns for keepalive drift");
        // Account share: coder $3.00 / ($3.00 + deleted peer $6.00) = 33.3%
        let share = &res["account_shares"][0];
        assert_eq!(share["account"], "claude/primary");
        assert_eq!(share["method"], "cost");
        assert!((share["share_pct"].as_f64().unwrap() - 33.3).abs() < 0.2, "got {share}");
        assert!((share["window_delta"]["account_delta_pts"].as_f64().unwrap() - 30.0).abs() < 0.2);
        assert!((share["window_delta"]["est_agent_pts"].as_f64().unwrap() - 10.0).abs() < 0.2);

        // Archived Muse agent: returns 200 data with cost_usd = null (never $0) and token-weighted share.
        let archived = Agent { id: arch_id, name: "retired-muse".into(), state: "archived".into(), parent_id: Some(proj_id), kind: "agent".into() };
        let arch_res = query_history_with_client(&engine, &client, &archived, "7d", now - Duration::days(7), now, 2400, None, None, true).await.unwrap();
        assert!(arch_res["totals"]["cost_usd"].is_null(), "Muse must never report $0");
        assert_eq!(arch_res["totals"]["cost_unknown"], true);
        assert_eq!(arch_res["account_shares"][0]["method"], "weighted_tokens");
        assert_eq!(arch_res["account_shares"][0]["share_pct"], 100.0);

        // Project rollup: sums live coder + archived retired-muse (member_count = 2, excludes deleted-peer).
        let proj = Agent { id: proj_id, name: "core-team".into(), state: "live".into(), parent_id: None, kind: "project".into() };
        let proj_res = query_history_with_client(&engine, &client, &proj, "7d", now - Duration::days(7), now, 2400, None, None, false).await.unwrap();
        assert_eq!(proj_res["node_kind"], "project");
        assert_eq!(proj_res["member_count"], 2);
        assert_eq!(proj_res["members_truncated"], false);
        assert_eq!(proj_res["totals"]["turns"], 3);
        assert_eq!(proj_res["totals"]["unknown_cost_turns"], 1);
        assert_eq!(proj_res["totals"]["known_cost_turns"], 2);

        // Portable export/import SQL round-trip for ot.turns attribution columns.
        let exported: Value = client
            .query_one(
                "SELECT jsonb_agg(to_jsonb(t) - 'agent_id' - 'id') FROM ot.turns t WHERE agent_id = $1",
                &[&live_id],
            )
            .await
            .unwrap()
            .get(0);
        let clone_id: i64 = client
            .query_one(
                "INSERT INTO ot.agents (org_id, name, tier, provider, state, born) VALUES ($1, 'coder-import', 'opus', 'claude', 'live', 'import') RETURNING id",
                &[&org_id],
            )
            .await
            .unwrap()
            .get(0);
        client.execute(
            "INSERT INTO ot.turns (agent_id, started_at, ended_at, cost_usd, cost_source, estimated, toks, input_tokens, cache_read, cache_write,
                                   cache_ttl_s, ms, denials, approvals, killed, error, account, api_key, model, sent_at, do_not_disturb,
                                   provider, tier, account_lane, kind)
             SELECT $1::bigint, least(coalesce(r.started_at, $3::timestamptz), $3::timestamptz), least(coalesce(r.ended_at, r.started_at, $3::timestamptz), $3::timestamptz),
                    r.cost_usd, r.cost_source, coalesce(r.estimated, false), r.toks, r.input_tokens, r.cache_read, r.cache_write,
                    r.cache_ttl_s, r.ms, coalesce(r.denials, 0), r.approvals, coalesce(r.killed, false), r.error, r.account,
                    coalesce(r.api_key, false), r.model, least(r.sent_at, $3::timestamptz), coalesce(r.do_not_disturb, false),
                    r.provider, r.tier, r.account_lane, coalesce(r.kind, 'turn')
               FROM jsonb_array_elements($2::jsonb) e, jsonb_populate_record(NULL::ot.turns, e) r",
            &[&clone_id, &exported, &now],
        ).await.unwrap();
        let imported_keepalives: i64 = client
            .query_one("SELECT count(*) FROM ot.turns WHERE agent_id = $1 AND kind = 'keepalive' AND account_lane = 'claude/primary'", &[&clone_id])
            .await
            .unwrap()
            .get(0);
        assert_eq!(imported_keepalives, 1);

        drop(client);
        conn_task.await.unwrap();
    }
}
