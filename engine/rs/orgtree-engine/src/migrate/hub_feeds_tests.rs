//! Migration 0107: the whole schema of hub feeds (Mail hub 2.11.0 `feeds`, Orgtree 4.14.0; docket
//! feeds-c1-orgtree-engine-hub-client-for-feeds-sto; design feeds-design.md rev 14 sections 6.2, 6.3, 6.5;
//! interface draft _teams/2029/orgtree/c1-interface-draft.md section 4).
//! The pure test reads the registered text. The database test runs the engine's own runner in the isolated
//! `orginbox_queue_fixture` database (never live data):
//! `cargo test -p orgtree-engine --bin orgtree-engine -- --ignored --test-threads=1 migrate::hub_feeds_tests`.
use tokio_postgres::NoTls;

#[nolog]
fn sql_0107() -> &'static str {
    let at = |name: &str| super::MIGRATIONS.iter().position(|(n, _)| *n == name);
    let prev = at("0106_opencode_reaction_notices").expect("0106 registered");
    let idx = at("0107_hub_feeds").expect("0107_hub_feeds registered");
    assert_eq!(idx, prev + 1, "0107_hub_feeds follows 0106_opencode_reaction_notices");
    super::MIGRATIONS[idx].1
}

#[test]
#[nolog]
fn migration_0107_registers_the_hub_feeds_schema() {
    let sql = sql_0107();
    for needle in [
        // the feeds the org knows per hub
        "CREATE TABLE ot.hub_feeds (",
        "UNIQUE (org_id, hub, slug)",
        // the desktop's order, stored and indexed (no sort by an expression over every row on each push)
        "last_at       timestamptz GENERATED ALWAYS AS (greatest(first_used_at, newest_at, inspected_at)) STORED",
        "CREATE INDEX hub_feeds_recent ON ot.hub_feeds (org_id, last_at DESC, id)",
        // the org's one hub subscription
        "CREATE TABLE ot.hub_feed_org_subs (",
        "CHECK (state IN ('joining', 'on', 'leaving'))",
        // each agent's own subscription: wakeful by default, its own starting point
        "CREATE TABLE ot.hub_feed_agent_subs (",
        "wake        boolean NOT NULL DEFAULT true",
        "CREATE UNIQUE INDEX hub_feed_agent_subs_live ON ot.hub_feed_agent_subs (feed_id, agent_id) WHERE ended_at IS NULL",
        // exact read marks per agent
        "CREATE TABLE ot.hub_feed_marks (",
        "PRIMARY KEY (feed_id, agent_id, lo)",
        // the post store, deduplicated per feed by the hub's post id and sequence
        "CREATE TABLE ot.hub_feed_posts (",
        "UNIQUE (feed_id, post_id)",
        "UNIQUE (feed_id, seq)",
        "CREATE TABLE ot.hub_feed_coverage (",
        // the hub's count of visible posts under a range when it was read (0: the bottom)
        "below_more   bigint,",
        // the writing agent of each own post (design 6.5), and the send's retry record
        "CREATE TABLE ot.hub_feed_sent (",
        "UNIQUE (org_id, op)",
        // the delivery outbox, deduplicated by post and recipient
        "CREATE TABLE ot.hub_feed_deliveries (",
        "UNIQUE (agent_id, post_row)",
        "CREATE INDEX hub_feed_deliveries_pending",
        // the cursors
        "CREATE TABLE ot.hub_feed_news (",
        "PRIMARY KEY (org_id, hub)",
        "delivery_cursor text NOT NULL DEFAULT ''",
        // feed news noted before the news cursor moves: the drain it asks for is due until one completes
        "due_at          timestamptz,",
        "CREATE TABLE ot.hub_feed_files (",
        // K43: an unanswered post is found by its writer, feed and content
        "digest      text,",
        "request     jsonb,",
        "CREATE INDEX hub_feed_sent_pending ON ot.hub_feed_sent (org_id, agent_id, digest) WHERE state = 'pending'",
    ] {
        assert!(sql.contains(needle), "0107_hub_feeds lacks `{needle}`");
    }
    // `@feed:` mentions join the @ menu's recency table (C2's mention scan, kind `feed`): its kind check widens
    // as 0080 widened it, and that is the only existing thing this migration touches
    assert!(sql.contains("ALTER TABLE ot.mention_recency ADD CONSTRAINT mention_recency_kind_check"));
    assert!(sql.contains("CHECK (kind IN ('node','item','doc','app','panel','net','org','feed'));"));
    // every other statement creates: additive and one-way
    let code: String = sql.lines().filter(|l| !l.trim_start().starts_with("--")).collect::<Vec<_>>().join("\n");
    let statements: Vec<&str> = code.split(';').map(str::trim).filter(|s| !s.is_empty()).collect();
    assert!(statements.len() >= 14, "parsed only {} statements", statements.len());
    for s in statements {
        let allowed = s.starts_with("CREATE TABLE ot.hub_feed")
            || s.starts_with("CREATE INDEX hub_feed")
            || s.starts_with("CREATE UNIQUE INDEX hub_feed")
            || s.starts_with("ALTER TABLE ot.mention_recency DROP CONSTRAINT mention_recency_kind_check")
            || s.starts_with("ALTER TABLE ot.mention_recency ADD CONSTRAINT mention_recency_kind_check");
        assert!(allowed, "0107_hub_feeds is additive and one-way; it must not run `{}`", s.lines().next().unwrap_or(""));
    }
}

/// A fresh database with every migration, as the engine's own runner makes it.
#[nolog]
async fn migrated() -> tokio_postgres::Client {
    let url = std::env::var("ORGTREE_ORGINBOX_TEST_URL").expect("explicit synthetic fixture URL");
    let cfg: tokio_postgres::Config = url.parse().unwrap();
    assert_eq!(cfg.get_dbname(), Some("orginbox_queue_fixture"));
    let (mut c, connection) = cfg.connect(NoTls).await.unwrap();
    tokio::spawn(async move {
        let _ = connection.await;
    });
    c.batch_execute("DROP SCHEMA IF EXISTS ot CASCADE; DROP TABLE IF EXISTS public.ot_migrations").await.unwrap();
    super::run(&mut c, &|_| {}).await.unwrap();
    c
}

#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn the_hub_feeds_schema_keeps_one_live_subscription_per_agent_and_one_delivery_per_post() {
    let c = migrated().await;
    let org: i64 = c
        .query_one("INSERT INTO ot.orgs(uuid,slug,name,settings) VALUES(gen_random_uuid(),'feeds-a','a','{}') RETURNING id", &[])
        .await
        .unwrap()
        .get(0);
    let agent: i64 = c
        .query_one("INSERT INTO ot.agents(org_id,name,tier,state,born) VALUES($1,'boss','sol','live','2026-12-17') RETURNING id", &[&org])
        .await
        .unwrap()
        .get(0);
    let feed: i64 = c
        .query_one("INSERT INTO ot.hub_feeds(org_id,hub,slug) VALUES($1,'hub1','build') RETURNING id", &[&org])
        .await
        .unwrap()
        .get(0);
    // a slug is one feed per hub
    assert!(c.execute("INSERT INTO ot.hub_feeds(org_id,hub,slug) VALUES($1,'hub1','build')", &[&org]).await.is_err());
    c.execute("INSERT INTO ot.hub_feeds(org_id,hub,slug) VALUES($1,'hub2','build')", &[&org]).await.unwrap();

    // wakeful by default; one live subscription per agent and feed, a new one after the old ended
    let wake: bool = c
        .query_one("INSERT INTO ot.hub_feed_agent_subs(org_id,feed_id,agent_id,start) VALUES($1,$2,$3,10) RETURNING wake", &[&org, &feed, &agent])
        .await
        .unwrap()
        .get(0);
    assert!(wake, "an agent's subscription is wakeful unless it chose passive");
    assert!(c
        .execute("INSERT INTO ot.hub_feed_agent_subs(org_id,feed_id,agent_id,start) VALUES($1,$2,$3,11)", &[&org, &feed, &agent])
        .await
        .is_err());
    c.execute("UPDATE ot.hub_feed_agent_subs SET ended_at = now(), ended_why = 'unsubscribed' WHERE agent_id = $1", &[&agent]).await.unwrap();
    c.execute("INSERT INTO ot.hub_feed_agent_subs(org_id,feed_id,agent_id,start,wake) VALUES($1,$2,$3,12,false)", &[&org, &feed, &agent])
        .await
        .unwrap();

    // one org subscription per feed, in a known state
    assert!(c.execute("INSERT INTO ot.hub_feed_org_subs(feed_id,org_id,state) VALUES($1,$2,'maybe')", &[&feed, &org]).await.is_err());
    c.execute("INSERT INTO ot.hub_feed_org_subs(feed_id,org_id,state) VALUES($1,$2,'joining')", &[&feed, &org]).await.unwrap();
    assert!(c.execute("INSERT INTO ot.hub_feed_org_subs(feed_id,org_id,state) VALUES($1,$2,'on')", &[&feed, &org]).await.is_err());

    // a post once per feed, by the hub's id and by its sequence
    let post: i64 = c
        .query_one(
            "INSERT INTO ot.hub_feed_posts(feed_id,seq,post_id,from_addr,at,ours) VALUES($1,11,'p11','dev.11abcd',now(),false) RETURNING id",
            &[&feed],
        )
        .await
        .unwrap()
        .get(0);
    assert!(c
        .execute("INSERT INTO ot.hub_feed_posts(feed_id,seq,post_id,from_addr,at,ours) VALUES($1,12,'p11','dev.11abcd',now(),false)", &[&feed])
        .await
        .is_err());
    assert!(c
        .execute("INSERT INTO ot.hub_feed_posts(feed_id,seq,post_id,from_addr,at,ours) VALUES($1,11,'p12','dev.11abcd',now(),false)", &[&feed])
        .await
        .is_err());

    // one delivery per post and recipient
    c.execute("INSERT INTO ot.hub_feed_deliveries(org_id,agent_id,feed_id,post_row,why,wake) VALUES($1,$2,$3,$4,'post',false)", &[&org, &agent, &feed, &post])
        .await
        .unwrap();
    assert!(c
        .execute("INSERT INTO ot.hub_feed_deliveries(org_id,agent_id,feed_id,post_row,why,wake) VALUES($1,$2,$3,$4,'reply',true)", &[&org, &agent, &feed, &post])
        .await
        .is_err());

    // a mark run is never empty or reversed
    assert!(c.execute("INSERT INTO ot.hub_feed_marks(feed_id,agent_id,lo,hi) VALUES($1,$2,5,4)", &[&feed, &agent]).await.is_err());
    c.execute("INSERT INTO ot.hub_feed_marks(feed_id,agent_id,lo,hi) VALUES($1,$2,1,4)", &[&feed, &agent]).await.unwrap();

    // a send's operation id is used once per org; the writing agent's name stays when the agent is gone
    c.execute(
        "INSERT INTO ot.hub_feed_sent(org_id,feed_id,hub,slug,agent_id,agent_name,op,state) VALUES($1,$2,'hub1','build',$3,'boss','m1','pending')",
        &[&org, &feed, &agent],
    )
    .await
    .unwrap();
    assert!(c
        .execute(
            "INSERT INTO ot.hub_feed_sent(org_id,feed_id,hub,slug,agent_id,agent_name,op,state) VALUES($1,$2,'hub1','build',$3,'boss','m1','pending')",
            &[&org, &feed, &agent],
        )
        .await
        .is_err());
    c.execute("DELETE FROM ot.agents WHERE id = $1", &[&agent]).await.unwrap();
    let kept: (Option<i64>, String) = c
        .query_one("SELECT agent_id, agent_name FROM ot.hub_feed_sent WHERE org_id = $1 AND op = 'm1'", &[&org])
        .await
        .map(|r| (r.get(0), r.get(1)))
        .unwrap();
    assert_eq!(kept, (None, "boss".to_string()));

    // a feed mention is remembered by the @ menu like a contact's
    c.execute("INSERT INTO ot.mention_recency(org_id,kind,key,at) VALUES($1,'feed','6f1c2a90/build',now())", &[&org]).await.unwrap();
    assert!(c.execute("INSERT INTO ot.mention_recency(org_id,kind,key,at) VALUES($1,'feeds','x',now())", &[&org]).await.is_err());

    // removing the org removes everything of its feeds
    c.execute("DELETE FROM ot.orgs WHERE id = $1", &[&org]).await.unwrap();
    for t in ["hub_feeds", "hub_feed_org_subs", "hub_feed_agent_subs", "hub_feed_posts", "hub_feed_sent", "hub_feed_deliveries", "hub_feed_news"] {
        let n: i64 = c.query_one(&format!("SELECT count(*) FROM ot.{t}"), &[]).await.unwrap().get(0);
        assert_eq!(n, 0, "ot.{t} keeps rows of a removed org");
    }
}
