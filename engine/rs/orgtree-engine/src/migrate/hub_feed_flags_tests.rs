//! Migration 0108: the feed subscription flags (K55, design rev 17; docket
//! feeds-flags-engine-the-reference-test-delivery-s; interface _teams/2029/orgtree/c1-interface-draft.md section 8.1,
//! approved by the lead 2026-12-18). A new file: 0107 is applied on alpha installs and never changes.
//! The pure test reads the registered text. The database test runs the engine's own runner in the isolated
//! `orginbox_queue_fixture` database (never live data):
//! `cargo test -p orgtree-engine --bin orgtree-engine -- --ignored --test-threads=1 migrate::hub_feed_flags_tests`.
use tokio_postgres::NoTls;

#[nolog]
fn sql_0108() -> &'static str {
    let at = |name: &str| super::MIGRATIONS.iter().position(|(n, _)| *n == name);
    let prev = at("0107_hub_feeds").expect("0107 registered");
    let idx = at("0108_hub_feed_flags").expect("0108_hub_feed_flags registered");
    assert_eq!(idx, prev + 1, "0108_hub_feed_flags follows 0107_hub_feeds");
    super::MIGRATIONS[idx].1
}

#[test]
#[nolog]
fn migration_0108_registers_the_subscription_flags() {
    let sql = sql_0108();
    for needle in [
        // the agent's own choices beside `wake`: alpha installs keep today's delivery exactly
        "ADD COLUMN wake_on_reference boolean NOT NULL DEFAULT true",
        "ADD COLUMN references_only   boolean NOT NULL DEFAULT false",
        // the org's value, on the org's permanent row for the feed (it survives the org leaving)
        "ALTER TABLE ot.hub_feeds",
        "ADD COLUMN org_references_only boolean NOT NULL DEFAULT false",
        // why a row is a reference, and whether it is held
        "ADD COLUMN ref_mention  boolean NOT NULL DEFAULT false",
        "ADD COLUMN ref_reply_to text",
        "ADD COLUMN held         boolean NOT NULL DEFAULT false",
        // K55 point 12: finding what is due never scans held rows
        "CREATE INDEX hub_feed_deliveries_due ON ot.hub_feed_deliveries (org_id, agent_id, feed_id, id)",
        "WHERE state = 'pending' AND NOT held",
    ] {
        assert!(sql.contains(needle), "0108 lacks: {needle}");
    }
}

#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn migration_0108_gives_every_existing_row_todays_behaviour() {
    let url = std::env::var("ORGTREE_ORGINBOX_TEST_URL").expect("explicit synthetic fixture URL");
    let cfg: tokio_postgres::Config = url.parse().unwrap();
    assert_eq!(cfg.get_dbname(), Some("orginbox_queue_fixture"));
    let (mut c, connection) = cfg.connect(NoTls).await.unwrap();
    tokio::spawn(async move {
        let _ = connection.await;
    });
    c.batch_execute("DROP SCHEMA IF EXISTS ot CASCADE; DROP TABLE IF EXISTS public.ot_migrations").await.unwrap();
    super::run(&mut c, &|_| {}).await.unwrap();
    let col = |table: &'static str, column: &'static str| {
        let c = &c;
        async move {
            c.query_opt(
                "SELECT column_default, is_nullable FROM information_schema.columns WHERE table_schema = 'ot' AND table_name = $1 AND column_name = $2",
                &[&table, &column],
            )
            .await
            .unwrap()
            .map(|r| (r.get::<_, Option<String>>(0), r.get::<_, String>(1)))
        }
    };
    assert_eq!(col("hub_feed_agent_subs", "wake_on_reference").await, Some((Some("true".into()), "NO".into())), "on by default");
    assert_eq!(col("hub_feed_agent_subs", "references_only").await, Some((Some("false".into()), "NO".into())));
    assert_eq!(col("hub_feeds", "org_references_only").await, Some((Some("false".into()), "NO".into())));
    assert_eq!(col("hub_feed_deliveries", "held").await, Some((Some("false".into()), "NO".into())), "nothing is held until a flag says so");
    assert_eq!(col("hub_feed_deliveries", "ref_mention").await, Some((Some("false".into()), "NO".into())));
    assert_eq!(col("hub_feed_deliveries", "ref_reply_to").await.map(|c| c.1), Some("YES".into()));
    let due: bool = c
        .query_one("SELECT EXISTS (SELECT 1 FROM pg_indexes WHERE schemaname = 'ot' AND indexname = 'hub_feed_deliveries_due')", &[])
        .await
        .unwrap()
        .get(0);
    assert!(due, "the index the pass reads instead of held rows");
}
