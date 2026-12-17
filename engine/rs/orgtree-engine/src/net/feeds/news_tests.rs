//! Feed news on the poll (A6), opt-in: only a member org holding a subscription on a hub that lists `feeds` asks,
//! with its saved cursor; a poll without one is today's, byte for byte; what the answer says is noted before the
//! cursor moves (`hub_feed_intake::note_news`). Same isolated `orginbox_queue_fixture` database as
//! `orginbox::queue_tests`; run them one at a time:
//! `cargo test -p orgtree-engine --bin orgtree-engine -- --ignored --test-threads=1 net::feeds::news_tests`.
use std::sync::Arc;

use serde_json::{json, Value};

use super::*;
use crate::domain::hub_feeds::rights_tests::world;

#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn the_poll_asks_for_feed_news_only_while_the_org_holds_a_subscription() {
    let w = world(json!({ "org_inbox_multi_holder": true })).await;
    let hub = fake_hub::start(Arc::new(|_: &str, _: &str, _: &Value| (404, json!({})))).await;
    fake_hub::connect(&w.e, w.org, "h1", &hub.url, "us.9");
    let members: Vec<(crate::net::Part, String)> = w.e.net.parts.load_full().iter().map(|p| (p.clone(), "h1".to_string())).collect();

    // no subscription: today's poll
    let mut ask: Option<Value> = None;
    assert!(attach_poll(&w.e, &members, &hub.url, &mut ask).await.is_empty());
    assert_eq!(ask, None, "byte for byte the poll it was");

    let f: i64 = w
        .c
        .query_one("INSERT INTO ot.hub_feeds (org_id, hub, hub_id, slug) VALUES ($1, 'h1', $2, 'build') RETURNING id", &[&w.org, &fake_hub::HUB_ID])
        .await
        .unwrap()
        .get(0);
    w.c.execute("INSERT INTO ot.hub_feed_org_subs (feed_id, org_id, state, start) VALUES ($1, $2, 'on', 0)", &[&f, &w.org]).await.unwrap();
    let mut ask = Some(json!({ "threads": { "us.9": "T1" } }));
    let asked = attach_poll(&w.e, &members, &hub.url, &mut ask).await;
    assert_eq!(asked, vec![(w.org, "h1".to_string(), "us.9".to_string())]);
    assert_eq!(ask, Some(json!({ "threads": { "us.9": "T1" }, "feeds": { "us.9": "" } })), "the start cursor beside what the poll already asks");

    let answer = json!({ "feeds": { "us.9": { "cursor": "N1", "changes": [{ "feed_id": "build", "type": "dirty" }], "more": true, "reset": false } } });
    assert!(heard(&w.e, &answer, &asked).await, "more at once");
    let (due, cursor): (bool, String) = w
        .c
        .query_one(
            "SELECT (SELECT due_at IS NOT NULL FROM ot.hub_feed_org_subs WHERE feed_id = $1), (SELECT cursor FROM ot.hub_feed_news WHERE org_id = $2 AND hub = 'h1')",
            &[&f, &w.org],
        )
        .await
        .map(|r| (r.get(0), r.get(1)))
        .unwrap();
    assert!(due && cursor == "N1");
    let mut ask = None;
    attach_poll(&w.e, &members, &hub.url, &mut ask).await;
    assert_eq!(ask, Some(json!({ "feeds": { "us.9": "N1" } })), "the saved cursor next time");

    // an answer without the member's news changes nothing
    assert!(!heard(&w.e, &json!({ "feeds": {} }), &asked).await);
    let cursor: String = w.c.query_one("SELECT cursor FROM ot.hub_feed_news WHERE org_id = $1", &[&w.org]).await.unwrap().get(0);
    assert_eq!(cursor, "N1");
}
