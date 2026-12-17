//! Lead K44 (2026-12-17 me0c701ad1d4e; design 6.3: the org's gates apply as they do to outside mail): the kill
//! switch holds feed digests as it holds outside mail. Rows wait under the switch, nothing is taken or dropped,
//! and they become one digest when it is released, written as mail without waking anyone: the agent finds it at
//! its next turn, as outside mail that arrived under the switch. Against the isolated `orginbox_queue_fixture` database:
//! `cargo test -p orgtree-engine --bin orgtree-engine -- --ignored --test-threads=1 domain::hub_feed_digests::killswitch_tests`.
use serde_json::json;

use super::*;
use crate::domain::hub_feeds::rights_tests;

#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn the_kill_switch_holds_the_rows_and_its_release_makes_one_digest() {
    let w = rights_tests::world(json!({})).await;
    w.grant("front", "@extern").await;
    let front = w.ids["front"];
    let feed: i64 = w
        .c
        .query_one("INSERT INTO ot.hub_feeds (org_id, hub, hub_id, slug) VALUES ($1, 'h1', '96f6f4261c2b4a5d9e8f0123456789ab', 'build') RETURNING id", &[&w.org])
        .await
        .unwrap()
        .get(0);
    w.c.execute("INSERT INTO ot.hub_feed_org_subs (feed_id, org_id, state, start) VALUES ($1, $2, 'on', 0)", &[&feed, &w.org]).await.unwrap();
    w.c.execute("INSERT INTO ot.hub_feed_agent_subs (org_id, feed_id, agent_id, wake, start) VALUES ($1, $2, $3, true, 0)", &[&w.org, &feed, &front]).await.unwrap();
    for seq in [1i64, 2] {
        let post: i64 = w
            .c
            .query_one(
                "INSERT INTO ot.hub_feed_posts (feed_id, seq, post_id, from_addr, at, body, ours)
                 VALUES ($1, $2::bigint, 'p' || $2::bigint::text, '@net:bob.1', now(), 'post ' || $2::bigint::text, false) RETURNING id",
                &[&feed, &seq],
            )
            .await
            .unwrap()
            .get(0);
        w.c.execute("INSERT INTO ot.hub_feed_deliveries (org_id, agent_id, feed_id, post_row, why, wake) VALUES ($1, $2, $3, $4, 'post', true)", &[&w.org, &front, &feed, &post])
            .await
            .unwrap();
    }
    let waiting = "SELECT count(*) FROM ot.hub_feed_deliveries WHERE agent_id = $1";
    let digests = "SELECT count(*) FROM ot.mail WHERE recipient_agent_id = $1 AND kind = 'feed'";

    w.c.execute("UPDATE ot.orgs SET killswitch = '{\"by\":\"fixture\"}'::jsonb WHERE id = $1", &[&w.org]).await.unwrap();
    pending(&w.e, w.org).await.unwrap();
    assert_eq!(w.c.query_one(digests, &[&front]).await.unwrap().get::<_, i64>(0), 0, "no digest under the kill switch");
    assert_eq!(w.c.query_one(waiting, &[&front]).await.unwrap().get::<_, i64>(0), 2, "the rows wait: nothing taken, nothing dropped");

    // an event watchdog's view of the engine's events: a fire would be a turn, so the release tells nothing
    let (_sub, mut events) = crate::runtime::watchdogs::events::subscribe(&w.e, 991_001);
    w.c.execute("UPDATE ot.orgs SET killswitch = NULL WHERE id = $1", &[&w.org]).await.unwrap();
    pending_without_waking(&w.e, w.org).await.unwrap();
    // other events (mail, changes) may come; only the feed's own counts
    let told = |rx: &mut tokio::sync::mpsc::Receiver<crate::runtime::watchdogs::events::Event>| {
        std::iter::from_fn(|| rx.try_recv().ok()).filter(|e| e.name == crate::domain::hub_feed_events::POST_WAITING).count()
    };
    assert_eq!(told(&mut events), 0, "no feed.post_waiting for posts that came under the kill switch");
    // control: the same receiver does see the event when it is told
    crate::domain::hub_feed_events::post_waiting(&w.e, w.org, front, "@feed:96f6f426/build", 2);
    assert_eq!(told(&mut events), 1, "the control event arrives");
    let r = w.c.query_one("SELECT body, notice FROM ot.mail WHERE recipient_agent_id = $1 AND kind = 'feed'", &[&front]).await.expect("one digest after the release");
    let (body, notice): (String, bool) = (r.get(0), r.get(1));
    assert!(body.contains("2 new posts") && body.contains("id p1") && body.contains("id p2"), "{body}");
    assert!(!notice, "a wakeful subscription's digest stays waking mail for the next turn");
    assert!(w.e.agents.get(front).is_none(), "the release woke nobody: no actor was loaded for the subscriber");
}

/// The intake's half and the writer's together (lead m1e063b8bc572, fault 1): a post that ARRIVES under the switch
/// gets its rows (C1's `a_post_under_the_kill_switch_waits_as_a_row`), and the release turns them into one digest
/// per agent and feed, waking nobody and telling no event.
#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_post_that_arrives_under_the_kill_switch_is_a_digest_after_the_release() {
    use crate::domain::hub_feed_intake::tests::{feed, post, US};
    let mut w = rights_tests::world(json!({ "org_inbox_multi_holder": true })).await;
    let f = feed(&w).await;
    w.c.execute("UPDATE ot.orgs SET killswitch = '{\"by\": \"user\"}' WHERE id = $1", &[&w.org]).await.unwrap();
    let cx = crate::domain::hub_feed_intake::Ctx { org: w.org, hub: "h1".into(), addr: US.into() };
    let e = w.e.clone();
    let tx = w.c.transaction().await.unwrap();
    crate::domain::hub_feed_intake::apply(&e, &tx, &cx, f, &[post(12, "bob.1", Some("p10"))], &[]).await.unwrap();
    tx.commit().await.unwrap();
    pending(&w.e, w.org).await.unwrap();
    let mails = "SELECT a.name, m.body, m.notice FROM ot.mail m JOIN ot.agents a ON a.id = m.recipient_agent_id WHERE m.org_id = $1 AND m.kind = 'feed' ORDER BY a.name";
    assert!(w.c.query(mails, &[&w.org]).await.unwrap().is_empty(), "no digest while the switch is latched");

    let (_sub, mut events) = crate::runtime::watchdogs::events::subscribe(&w.e, 991_002);
    w.c.execute("UPDATE ot.orgs SET killswitch = NULL WHERE id = $1", &[&w.org]).await.unwrap();
    pending_without_waking(&w.e, w.org).await.unwrap();
    let got: Vec<(String, String, bool)> = w.c.query(mails, &[&w.org]).await.unwrap().iter().map(|r| (r.get(0), r.get(1), r.get(2))).collect();
    let names: Vec<&str> = got.iter().map(|g| g.0.as_str()).collect();
    assert_eq!(names, vec!["front", "plain", "scout"], "one digest per agent with a row: {got:#?}");
    for (name, body, notice) in &got {
        assert!(body.contains("id p12"), "{name}: {body}");
        assert_eq!(*notice, name == "plain", "{name}: only the passive subscription's digest is a notice");
    }
    let left: i64 = w.c.query_one("SELECT count(*) FROM ot.hub_feed_deliveries WHERE feed_id = $1 AND state = 'pending'", &[&f]).await.unwrap().get(0);
    assert_eq!(left, 0, "the release took every row");
    for name in ["front", "plain", "scout"] {
        assert!(w.e.agents.get(w.ids[name]).is_none(), "{name}: the release woke nobody");
    }
    let told = std::iter::from_fn(|| events.try_recv().ok()).filter(|e| e.name == crate::domain::hub_feed_events::POST_WAITING).count();
    assert_eq!(told, 0, "no feed.post.waiting at the release");
}
