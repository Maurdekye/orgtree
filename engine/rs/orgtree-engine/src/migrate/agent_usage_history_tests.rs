//! Schema, migration, and storage-contract tests for per-agent usage history (Orgtree 4.13.0,
//! @ticket:orgtree/per-agent-usage-tracking-a-usage-history-graph-p).

#[test]
#[nolog]
fn migration_0105_registers_agent_usage_history_schema() {
    let at = |name: &str| super::MIGRATIONS.iter().position(|(n, _)| *n == name);
    let prev = at("0104_org_inbox_question_answers").expect("0104 migration registered");
    let idx = at("0105_agent_usage_history").expect("0105_agent_usage_history migration registered");
    assert_eq!(idx, prev + 1, "0105_agent_usage_history follows 0104_org_inbox_question_answers");
    let sql = super::MIGRATIONS[idx].1;
    for needle in [
        "ALTER TABLE ot.turns",
        "ADD COLUMN IF NOT EXISTS provider text",
        "ADD COLUMN IF NOT EXISTS tier text",
        "ADD COLUMN IF NOT EXISTS account_lane text",
        "ADD COLUMN IF NOT EXISTS kind text NOT NULL DEFAULT 'turn'",
        "CREATE INDEX IF NOT EXISTS turns_agent_started",
        "ON ot.turns (agent_id, started_at DESC)",
        "CREATE TABLE IF NOT EXISTS ot.account_usage_hourly",
        "PRIMARY KEY (account_lane, pool, hour_ts)",
        "CREATE INDEX IF NOT EXISTS account_usage_hourly_hour",
    ] {
        assert!(sql.contains(needle), "0105_agent_usage_history lacks `{needle}`");
    }
}

#[test]
#[nolog]
fn portable_import_and_idle_clock_respect_turn_attribution_columns() {
    let import_src = include_str!("../portable/import.rs");
    for col in ["provider", "tier", "account_lane", "kind"] {
        assert!(
            import_src.contains("INSERT INTO ot.turns") && import_src.contains(col),
            "portable/import.rs must round-trip `{col}` on ot.turns"
        );
    }
    let feed_src = include_str!("../feed/compute.rs");
    assert!(
        feed_src.contains("FROM ot.turns WHERE agent_id = a.id AND kind = 'turn'"),
        "feed/compute.rs x_turns must exclude keepalive rows so idle clock stays accurate"
    );
    let actor_src = include_str!("../runtime/actor.rs");
    assert!(
        actor_src.contains("FROM ot.turns t WHERE t.agent_id = a.id AND t.kind = 'turn'"),
        "actor.rs keepalive scheduler must read last real turn (kind = 'turn')"
    );
    let usage_src = include_str!("../usage.rs");
    assert!(
        usage_src.contains("agent_usage_history::prune_hourly"),
        "usage.rs hourly prune loop must prune ot.account_usage_hourly"
    );
}
