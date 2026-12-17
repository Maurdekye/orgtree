//! The org's one hub subscription per feed (contract A4 "Orgtree": "Maintain one hub subscription with limit=0
//! while any agent subscribes. Only the last departure stops it"; K28), against a scripted fake hub: joining
//! subscribes with limit 0 and its retry key, takes the boundary and rev from resolve and drains; leaving sets the
//! state off with if_rev, reads the feed again on a stale revision and asks once more with a fresh op; an agent
//! back meanwhile keeps it on; joining with nobody left asks nothing. Same isolated `orginbox_queue_fixture`
//! database as `orginbox::queue_tests`; run them one at a time:
//! `cargo test -p orgtree-engine --bin orgtree-engine -- --ignored --test-threads=1 domain::hub_feed_intake`.
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};

use super::*;
use crate::domain::hub_feeds::rights_tests::{world, World};
use crate::net::feeds::fake_hub;

#[nolog]
async fn sub(w: &World, f: i64) -> Option<(String, Option<i64>, Option<String>, String, Option<String>)> {
    w.c.query_opt("SELECT state, start, rev, delivery_cursor, key FROM ot.hub_feed_org_subs WHERE feed_id = $1", &[&f])
        .await
        .unwrap()
        .map(|r| (r.get(0), r.get(1), r.get(2), r.get(3), r.get(4)))
}

#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn the_org_joins_and_leaves_with_its_agents() {
    let w = world(json!({ "org_inbox_multi_holder": true })).await;
    w.grant("front", "@extern").await;
    let mut feeds = Vec::new();
    for slug in ["build", "ops"] {
        let f: i64 = w
            .c
            .query_one("INSERT INTO ot.hub_feeds (org_id, hub, hub_id, slug) VALUES ($1, 'h1', $2, $3) RETURNING id", &[&w.org, &fake_hub::HUB_ID, &slug])
            .await
            .unwrap()
            .get(0);
        w.c.execute("INSERT INTO ot.hub_feed_org_subs (feed_id, org_id, state) VALUES ($1, $2, 'joining')", &[&f, &w.org]).await.unwrap();
        feeds.push(f);
    }
    let (build, ops) = (feeds[0], feeds[1]);
    // front wants build; nobody wants ops any more
    w.c.execute("INSERT INTO ot.hub_feed_agent_subs (org_id, feed_id, agent_id, wake, start) VALUES ($1, $2, $3, true, 7)", &[&w.org, &build, &w.ids["front"]])
        .await
        .unwrap();

    let states: Arc<Mutex<VecDeque<(u16, Value)>>> = Arc::default();
    let state = Arc::new(Mutex::new(json!({ "mode": "subscribe", "listed": true, "rev": "3", "start": "7" })));
    let (q, st) = (states.clone(), state.clone());
    let hub = fake_hub::start(Arc::new(move |method: &str, path: &str, _body: &Value| match (method, path) {
        ("POST", "/api/feeds/subscribe") => (200, json!({ "posts": [], "more": "0", "more_unread": "0" })),
        ("POST", "/api/feeds/delivery") => (200, json!({ "changes": [], "cursor": "M1", "more": false })),
        ("POST", "/api/feeds/state") => q.lock().unwrap().pop_front().unwrap_or((500, json!({ "detail": "script ended" }))),
        ("GET", p) if p.starts_with("/api/feeds/resolve") => (200, json!({ "feed": { "id": "build", "state": st.lock().unwrap().clone() }, "head": "9", "changes": "M1" })),
        _ => (404, json!({ "code": "feed_not_found", "detail": "no route" })),
    }))
    .await;
    fake_hub::connect(&w.e, w.org, "h1", &hub.url, "us.9");

    settle(&w.e, w.org).await.unwrap();
    assert_eq!(sub(&w, build).await, Some(("on".into(), Some(7), Some("3".into()), "M1".into(), None)), "the boundary and rev from resolve, then drained");
    assert_eq!(sub(&w, ops).await, None, "joining for nobody: forgotten, nothing asked");
    let asked: Vec<(String, String, Value)> = hub.asked.lock().unwrap().clone();
    let subscribes: Vec<&Value> = asked.iter().filter(|a| a.1 == "/api/feeds/subscribe").map(|a| &a.2).collect();
    assert_eq!(subscribes.len(), 1);
    assert_eq!(subscribes[0]["limit"], json!(0), "the org's subscription brings no history and marks nothing");
    assert_eq!(subscribes[0]["feed_id"], "build");

    // front leaves; the hub's revision moved meanwhile (K28): read again, ask once more with a fresh op
    w.c.execute("UPDATE ot.hub_feed_agent_subs SET ended_at = now(), ended_why = 'unsubscribed' WHERE feed_id = $1", &[&build]).await.unwrap();
    w.c.execute("UPDATE ot.hub_feed_org_subs SET state = 'leaving' WHERE feed_id = $1", &[&build]).await.unwrap();
    *state.lock().unwrap() = json!({ "mode": "subscribe", "listed": true, "rev": "4", "start": "7" });
    states.lock().unwrap().extend([
        (409, json!({ "code": "feed_conflict", "reason": "revision", "rev": "4", "detail": "stale" })),
        (200, json!({ "feed_id": "build", "mode": "off", "listed": true, "rev": "5", "duplicate": false })),
    ]);
    settle(&w.e, w.org).await.unwrap();
    assert_eq!(sub(&w, build).await, None, "off on the hub: the org holds no subscription");
    let calls: Vec<Value> = hub.asked.lock().unwrap().iter().filter(|a| a.1 == "/api/feeds/state").map(|a| a.2.clone()).collect();
    assert_eq!(calls.len(), 2);
    assert_eq!((calls[0]["if_rev"].clone(), calls[0]["mode"].clone()), (json!("3"), json!("off")));
    assert_eq!(calls[1]["if_rev"], json!("4"), "re-decided from the current state, never a blind repeat");
    assert!(calls[0]["op"].as_str().is_some_and(|o| !o.is_empty()) && calls[0]["op"] != calls[1]["op"], "a new op for the new request");
    assert!(calls.iter().all(|c| c.get("listed").is_none()), "the listing is left as it is");

    // leaving, but an agent is back meanwhile: it stays on and the hub is not asked
    w.c.execute("INSERT INTO ot.hub_feed_org_subs (feed_id, org_id, state, start, rev, delivery_cursor) VALUES ($1, $2, 'leaving', 7, '5', 'M1')", &[&build, &w.org])
        .await
        .unwrap();
    w.c.execute("INSERT INTO ot.hub_feed_agent_subs (org_id, feed_id, agent_id, wake, start) VALUES ($1, $2, $3, true, 9)", &[&w.org, &build, &w.ids["front"]])
        .await
        .unwrap();
    settle(&w.e, w.org).await.unwrap();
    assert_eq!(sub(&w, build).await.map(|s| s.0), Some("on".into()));
    assert_eq!(hub.asked.lock().unwrap().iter().filter(|a| a.1 == "/api/feeds/state").count(), 2, "no new state call");
}
