-- Per-agent usage history (Orgtree 4.13.0, @ticket:orgtree/per-agent-usage-tracking-a-usage-history-graph-p):
--   1. Immutable per-turn attribution columns (`provider`, `tier`, `account_lane`, `kind`) on `ot.turns`.
--   2. Time-range index `turns_agent_started` on `ot.turns (agent_id, started_at DESC)` for O(agent turns in window) reads.
--   3. Incremental hourly account-pool rollup `ot.account_usage_hourly` for O(1) account-share denominators at scale.

ALTER TABLE ot.turns
  ADD COLUMN IF NOT EXISTS provider text,
  ADD COLUMN IF NOT EXISTS tier text,
  ADD COLUMN IF NOT EXISTS account_lane text,
  ADD COLUMN IF NOT EXISTS kind text NOT NULL DEFAULT 'turn';

CREATE INDEX IF NOT EXISTS turns_agent_started
  ON ot.turns (agent_id, started_at DESC);

CREATE TABLE IF NOT EXISTS ot.account_usage_hourly (
  account_lane     text           NOT NULL,
  pool             text           NOT NULL DEFAULT 'default',
  hour_ts          timestamptz    NOT NULL,
  turns            bigint         NOT NULL DEFAULT 0,
  cost_usd         numeric(16, 6) NOT NULL DEFAULT 0,
  known_cost_turns bigint         NOT NULL DEFAULT 0,
  input_tokens     bigint         NOT NULL DEFAULT 0,
  cache_read       bigint         NOT NULL DEFAULT 0,
  cache_write      bigint         NOT NULL DEFAULT 0,
  output_tokens    bigint         NOT NULL DEFAULT 0,
  ms               bigint         NOT NULL DEFAULT 0,
  PRIMARY KEY (account_lane, pool, hour_ts)
);

CREATE INDEX IF NOT EXISTS account_usage_hourly_hour
  ON ot.account_usage_hourly (hour_ts);

-- Seed the hourly rollup from the last 90 days of completed turns so upgrades have immediate account-share history.
INSERT INTO ot.account_usage_hourly (
  account_lane, pool, hour_ts, turns, cost_usd, known_cost_turns,
  input_tokens, cache_read, cache_write, output_tokens, ms
)
SELECT lane,
       pool,
       date_trunc('hour', started_at) AS hour_ts,
       count(*)::bigint,
       coalesce(sum(CASE WHEN cost_usd IS NOT NULL AND coalesce(cost_source, '') <> 'unknown' THEN cost_usd ELSE 0 END), 0),
       count(*) FILTER (WHERE cost_usd IS NOT NULL AND coalesce(cost_source, '') <> 'unknown')::bigint,
       coalesce(sum(coalesce(input_tokens, 0)), 0)::bigint,
       coalesce(sum(coalesce(cache_read, 0)), 0)::bigint,
       coalesce(sum(coalesce(cache_write, 0)), 0)::bigint,
       coalesce(sum(coalesce(toks, 0)), 0)::bigint,
       coalesce(sum(coalesce(ms, 0)), 0)::bigint
  FROM (
    SELECT t.started_at,
           t.cost_usd,
           t.cost_source,
           t.input_tokens,
           t.cache_read,
           t.cache_write,
           t.toks,
           t.ms,
           CASE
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
             WHEN a.provider IN ('claude', 'openai', 'google', 'muse') THEN a.provider || '/primary'
             ELSE NULL
           END AS lane,
           CASE
             WHEN coalesce(t.provider, a.provider) = 'google' THEN
               CASE
                 WHEN coalesce(t.tier, a.tier) IN ('agy-sonnet', 'agy-opus')
                   OR lower(coalesce(t.model, '')) LIKE 'claude%' THEN 'agy:3p'
                 ELSE 'agy:gemini'
               END
             WHEN coalesce(t.provider, a.provider) = 'muse' THEN
               'muse:' || coalesce(nullif(t.tier, ''), nullif(a.tier, ''), 'wonder')
             ELSE 'default'
           END AS pool
      FROM ot.turns t
      LEFT JOIN ot.agents a ON a.id = t.agent_id
     WHERE t.ended_at IS NOT NULL
       AND t.started_at >= now() - interval '90 days'
  ) s
 WHERE lane IS NOT NULL
 GROUP BY lane, pool, date_trunc('hour', started_at)
ON CONFLICT (account_lane, pool, hour_ts) DO NOTHING;
