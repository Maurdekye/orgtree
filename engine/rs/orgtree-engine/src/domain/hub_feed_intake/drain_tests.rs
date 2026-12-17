//! The delivery drain against a scripted fake hub on a local port: pages in order with their cursor, the
//! subscription's `rev` on each, the metadata read again after a name change, a stale subscription (K4) started
//! again from its boundary, and a reset (K5) rebuilt from the boundary with the posts it no longer shows hidden.
//! Same isolated `orginbox_queue_fixture` database as `orginbox::queue_tests`; run them one at a time:
//! `cargo test -p orgtree-engine --bin orgtree-engine -- --ignored --test-threads=1 domain::hub_feed_intake`.
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};

use super::*;
use crate::domain::hub_feeds::rights_tests::world;
use crate::net::feeds::fake_hub;

#[nolog]
fn wpost(seq: u64) -> Value {
    json!({ "id": format!("p{seq}"), "seq": seq.to_string(), "from": "bob.1", "at": format!("2026-12-17T10:{seq:02}:00Z"), "body": format!("post {seq}") })
}

#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn the_drain_follows_the_cursor_a_stale_subscription_and_a_reset() {
    let w = world(json!({ "org_inbox_multi_holder": true })).await;
    w.grant("front", "@extern").await;
    let f: i64 = w
        .c
        .query_one("INSERT INTO ot.hub_feeds (org_id, hub, hub_id, slug) VALUES ($1, 'h1', $2, 'build') RETURNING id", &[&w.org, &fake_hub::HUB_ID])
        .await
        .unwrap()
        .get(0);
    w.c.execute("INSERT INTO ot.hub_feed_org_subs (feed_id, org_id, state, start, rev) VALUES ($1, $2, 'on', 0, '5')", &[&f, &w.org]).await.unwrap();
    w.c.execute("INSERT INTO ot.hub_feed_agent_subs (org_id, feed_id, agent_id, wake, start) VALUES ($1, $2, $3, true, 0)", &[&w.org, &f, &w.ids["front"]])
        .await
        .unwrap();

    // the delivery answers in order; resolve answers the feed's current state
    let script: Arc<Mutex<VecDeque<(u16, Value)>>> = Arc::new(Mutex::new(VecDeque::from(vec![
        (200, json!({ "changes": [{ "type": "post", "post": wpost(1) }], "cursor": "M1", "more": true })),
        (200, json!({ "changes": [{ "type": "post", "post": wpost(2) }, { "type": "name", "at": "2026-12-17T10:30:00Z" }], "cursor": "M2", "more": false })),
    ])));
    let state = Arc::new(Mutex::new(json!({ "mode": "subscribe", "listed": true, "rev": "5", "start": "0" })));
    let (s2, st2) = (script.clone(), state.clone());
    let hub = fake_hub::start(Arc::new(move |method: &str, path: &str, _body: &Value| {
        if method == "POST" && path == "/api/feeds/delivery" {
            return s2.lock().unwrap().pop_front().unwrap_or((500, json!({ "detail": "script ended" })));
        }
        if method == "GET" && path.starts_with("/api/feeds/resolve") {
            let st = st2.lock().unwrap().clone();
            return (200, json!({ "feed": { "id": "build", "name": "Build news", "name_by": "bob.1", "name_at": "2026-12-17T10:30:00Z", "state": st }, "head": "2", "changes": "M2" }));
        }
        (404, json!({ "code": "feed_not_found", "detail": "no route" }))
    }))
    .await;
    fake_hub::connect(&w.e, w.org, "h1", &hub.url, "us.9");
    async fn sub(c: &tokio_postgres::Client, f: i64) -> (String, Option<String>, String, bool) {
        let r = c.query_one("SELECT state, rev, delivery_cursor, reset_pending FROM ot.hub_feed_org_subs WHERE feed_id = $1", &[&f]).await.unwrap();
        (r.get::<_, String>(0), r.get::<_, Option<String>>(1), r.get::<_, String>(2), r.get::<_, bool>(3))
    }

    w.c.execute("UPDATE ot.hub_feed_org_subs SET due_at = now() WHERE feed_id = $1", &[&f]).await.unwrap();
    let d = drain(&w.e, w.org, f).await.unwrap();
    assert_eq!((d.pages, d.rows), (2, 2));
    let due: bool = w.c.query_one("SELECT due_at IS NOT NULL FROM ot.hub_feed_org_subs WHERE feed_id = $1", &[&f]).await.unwrap().get(0);
    assert!(!due, "a completed drain is no longer due");
    assert_eq!(sub(&w.c, f).await, ("on".into(), Some("5".into()), "M2".into(), false));
    let asked: Vec<(String, String)> = hub
        .asked
        .lock()
        .unwrap()
        .iter()
        .filter(|a| a.1 == "/api/feeds/delivery")
        .map(|a| (a.2["rev"].as_str().unwrap_or("?").to_string(), a.2["cursor"].as_str().unwrap_or("?").to_string()))
        .collect();
    assert_eq!(asked, vec![("5".into(), "".into()), ("5".into(), "M1".into())], "rev on every page, an empty cursor at the boundary");
    let name: Option<String> = w.c.query_one("SELECT name FROM ot.hub_feeds WHERE id = $1", &[&f]).await.unwrap().get(0);
    assert_eq!(name.as_deref(), Some("Build news"), "a name change reads the feed again");

    // K4: the subscription is stale; resolve says it is still on, with a new rev: start again at its boundary
    *state.lock().unwrap() = json!({ "mode": "subscribe", "listed": true, "rev": "6", "start": "0" });
    script.lock().unwrap().extend([
        (409, json!({ "code": "feed_conflict", "reason": "scope", "detail": "stale subscription" })),
        (200, json!({ "changes": [{ "type": "post", "post": wpost(1) }, { "type": "post", "post": wpost(2) }], "cursor": "M9", "more": false })),
    ]);
    let d = drain(&w.e, w.org, f).await.unwrap();
    assert_eq!(d.rows, 0, "what came again is not delivered again");
    assert_eq!(sub(&w.c, f).await, ("on".into(), Some("6".into()), "M9".into(), false));

    // K5: a reset starts again from the boundary; a post the rebuild no longer shows is hidden
    script.lock().unwrap().extend([
        (200, json!({ "changes": [], "cursor": "", "more": true, "reset": true })),
        (200, json!({ "changes": [{ "type": "post", "post": wpost(2) }, { "type": "post", "post": wpost(3) }], "cursor": "M12", "more": false })),
    ]);
    let d = drain(&w.e, w.org, f).await.unwrap();
    assert_eq!(d.rows, 1, "only post 3 is new");
    assert_eq!(sub(&w.c, f).await, ("on".into(), Some("6".into()), "M12".into(), false));
    let hidden: Vec<(String, bool)> = w
        .c
        .query("SELECT post_id, hidden FROM ot.hub_feed_posts WHERE feed_id = $1 ORDER BY seq", &[&f])
        .await
        .unwrap()
        .iter()
        .map(|r| (r.get(0), r.get(1)))
        .collect();
    assert_eq!(hidden, vec![("p1".into(), true), ("p2".into(), false), ("p3".into(), false)]);

    // the subscription is gone on the hub: the drain leaves it for the subscription worker
    *state.lock().unwrap() = json!({ "mode": "off", "listed": true, "rev": "7" });
    script.lock().unwrap().push_back((409, json!({ "code": "feed_conflict", "reason": "scope", "detail": "not subscribed" })));
    let d = drain(&w.e, w.org, f).await.unwrap();
    assert_eq!(d.pages, 0);
    assert_eq!(sub(&w.c, f).await.0, "joining", "the org subscribes again (limit 0) through the worker");
}

/// A `refresh` hint (a block either way or the org's lockdown changed what the org sees; the hub's "Feed news"
/// rule for a client that keeps posts) rebuilds the delivery from the empty cursor (lead m61c1fcd4597c): a stored
/// post the rebuild leaves out is hidden (and, through K42, leaves the waiting digests: C2's half), and a post the
/// hub held back above the live cursor gets its row.
#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_refresh_hint_rebuilds_the_delivery() {
    let mut w = world(json!({ "org_inbox_multi_holder": true })).await;
    w.grant("front", "@extern").await;
    let f: i64 = w
        .c
        .query_one("INSERT INTO ot.hub_feeds (org_id, hub, hub_id, slug) VALUES ($1, 'h1', $2, 'build') RETURNING id", &[&w.org, &fake_hub::HUB_ID])
        .await
        .unwrap()
        .get(0);
    w.c.execute("INSERT INTO ot.hub_feed_org_subs (feed_id, org_id, state, start, rev) VALUES ($1, $2, 'on', 0, '5')", &[&f, &w.org]).await.unwrap();
    w.c.execute("INSERT INTO ot.hub_feed_agent_subs (org_id, feed_id, agent_id, wake, start) VALUES ($1, $2, $3, true, 0)", &[&w.org, &f, &w.ids["front"]])
        .await
        .unwrap();
    let script: Arc<Mutex<VecDeque<(u16, Value)>>> = Arc::new(Mutex::new(VecDeque::from(vec![
        // the live delivery: posts 1 and 2; post 3 is held back (its sender blocked), the cursor passes it
        (200, json!({ "changes": [{ "type": "post", "post": wpost(1) }, { "type": "post", "post": wpost(2) }], "cursor": "M4", "more": false })),
        // after the refresh, from the empty cursor: post 2's sender is blocked now, post 3's no longer
        (200, json!({ "changes": [{ "type": "post", "post": wpost(1) }, { "type": "post", "post": wpost(3) }], "cursor": "M5", "more": false })),
    ])));
    let s2 = script.clone();
    let hub = fake_hub::start(Arc::new(move |method: &str, path: &str, _body: &Value| {
        if method == "POST" && path == "/api/feeds/delivery" {
            return s2.lock().unwrap().pop_front().unwrap_or((500, json!({ "detail": "script ended" })));
        }
        (404, json!({ "code": "feed_not_found", "detail": "no route" }))
    }))
    .await;
    fake_hub::connect(&w.e, w.org, "h1", &hub.url, "us.9");
    // the rows are held (the kill switch, K44), so the hiding below has a waiting row to take with it; without a
    // hold the digest writer takes them at the drain
    w.c.execute("UPDATE ot.orgs SET killswitch = '{\"by\": \"user\"}' WHERE id = $1", &[&w.org]).await.unwrap();
    let d = drain(&w.e, w.org, f).await.unwrap();
    assert_eq!(d.rows, 2);

    use crate::net::feeds::{Hint, WNews};
    let tx = w.c.transaction().await.unwrap();
    note_news(&tx, w.org, "h1", &WNews { cursor: "N7".into(), changes: vec![("build".into(), Hint::Refresh)], more: false, reset: false, unreadable: 0 }).await.unwrap();
    tx.commit().await.unwrap();
    let pending: bool = w.c.query_one("SELECT reset_pending FROM ot.hub_feed_org_subs WHERE feed_id = $1", &[&f]).await.unwrap().get(0);
    assert!(pending, "a refresh makes the delivery rebuild");
    let d = drain(&w.e, w.org, f).await.unwrap();
    assert_eq!(d.rows, 1, "only post 3 is new to front");
    let cursors: Vec<String> = hub
        .asked
        .lock()
        .unwrap()
        .iter()
        .filter(|a| a.1 == "/api/feeds/delivery")
        .map(|a| a.2["cursor"].as_str().unwrap_or("?").to_string())
        .collect();
    assert_eq!(cursors, vec!["".to_string(), "".to_string()], "the rebuild starts again from the empty cursor, not from M4");
    let posts: Vec<(String, bool)> = w
        .c
        .query("SELECT post_id, hidden FROM ot.hub_feed_posts WHERE feed_id = $1 ORDER BY seq", &[&f])
        .await
        .unwrap()
        .iter()
        .map(|r| (r.get(0), r.get(1)))
        .collect();
    assert_eq!(posts, vec![("p1".into(), false), ("p2".into(), true), ("p3".into(), false)], "what the rebuild leaves out is hidden");
    let rows: i64 = w
        .c
        .query_one(
            "SELECT count(*) FROM ot.hub_feed_deliveries d JOIN ot.hub_feed_posts p ON p.id = d.post_row WHERE d.feed_id = $1 AND p.post_id = 'p3' AND d.agent_id = $2",
            &[&f, &w.ids["front"]],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(rows, 1, "the post held back before reaches front");
    let (cursor, pending): (String, bool) =
        w.c.query_one("SELECT delivery_cursor, reset_pending FROM ot.hub_feed_org_subs WHERE feed_id = $1", &[&f]).await.map(|r| (r.get(0), r.get(1))).unwrap();
    assert_eq!((cursor.as_str(), pending), ("M5", false));
    // lead m3e995b728e92 (3): the hidden post's row still waiting goes with it
    let waiting: Vec<String> = w
        .c
        .query(
            "SELECT p.post_id FROM ot.hub_feed_deliveries d JOIN ot.hub_feed_posts p ON p.id = d.post_row WHERE d.feed_id = $1 AND d.state = 'pending' ORDER BY p.seq",
            &[&f],
        )
        .await
        .unwrap()
        .iter()
        .map(|r| r.get(0))
        .collect();
    assert_eq!(waiting, vec!["p1".to_string(), "p3".to_string()], "p2's waiting row left with its hiding");
}
