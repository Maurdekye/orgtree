//! The smaller feed calls for an agent (interface section 2; contract A3, P1): the subscriber list, withdrawing one
//! of the org's own posts, reactions, the display name and a long post's whole text, each with its right, each
//! keeping the org's store in step. Against the scripted fake hub and the isolated `orginbox_queue_fixture`
//! database: `cargo test -p orgtree-engine --bin orgtree-engine -- --ignored --test-threads=1 domain::hub_feeds::ops_tests`.
use std::sync::Arc;

use serde_json::{json, Value};

use super::*;
use crate::net::feeds::fake_hub;

#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn the_smaller_calls_go_to_the_hub_and_keep_the_store_in_step() {
    let w = rights_tests::world(json!({ "org_inbox_multi_holder": true })).await;
    w.grant("front", "@extern").await;
    w.grant("scout", "@extern-weak").await;
    let hub = fake_hub::start(Arc::new(|method: &str, path: &str, b: &Value| match (method, path) {
        ("GET", p) if p.starts_with("/api/feeds/subscribers") => {
            (200, json!({ "items": [{ "from": "team.123abc", "author_ref": "u2" }, { "from": "us.9" }], "count": "2", "next": null }))
        }
        ("POST", "/api/feeds/remove") => (200, json!({ "feed_id": "build", "post_id": b["post_id"], "removed": true, "duplicate": false })),
        ("POST", "/api/feeds/reactions") => {
            (200, json!({ "post_id": b["post_id"], "changed": true, "reactions": [{ "emoji": "👍", "count": "2", "actors": ["team.123abc", "us.9"] }], "duplicate": false }))
        }
        ("POST", "/api/feeds/name") => (200, json!({ "feed_id": "build", "name": b["name"], "by": "us.9", "at": "2026-12-17T12:00:00Z", "duplicate": false })),
        ("GET", p) if p.starts_with("/api/feeds/body") => (200, Value::String("the whole long text".into())),
        _ => (404, json!({ "code": "feed_not_found", "detail": "no route" })),
    }))
    .await;
    fake_hub::connect(&w.e, w.org, "h1", &hub.url, "us.9");
    let f = FeedRef { hub: "h1".into(), hub_id: fake_hub::HUB_ID.into(), slug: "build".into() };
    let feed: i64 = w
        .c
        .query_one("INSERT INTO ot.hub_feeds (org_id, hub, hub_id, slug) VALUES ($1, 'h1', $2, 'build') RETURNING id", &[&w.org, &fake_hub::HUB_ID])
        .await
        .unwrap()
        .get(0);
    w.c.execute("INSERT INTO ot.hub_feed_posts (feed_id, seq, post_id, from_addr, at, ours) VALUES ($1, 3, 'p3', 'us.9', now(), true)", &[&feed]).await.unwrap();
    let (front, scout, worker) = (w.ids["front"], w.ids["scout"], w.ids["worker"]);

    let page = subscribers(&w.e, w.org, Some(scout), &f, None, None).await.unwrap();
    assert_eq!(page.items, vec![Subscriber { from: "team.123abc".into(), author_ref: Some("u2".into()) }, Subscriber { from: "us.9".into(), author_ref: None }]);
    assert_eq!((page.count, page.next.clone()), (2, None));
    assert!(subscribers(&w.e, w.org, None, &f, None, None).await.is_ok(), "the desktop reads it for the org");
    assert!(subscribers(&w.e, w.org, Some(worker), &f, None, None).await.is_err(), "no right, no list");

    let r = react(&w.e, w.org, scout, &f, "p3", true, "👍", "e1").await.unwrap();
    assert_eq!(r, vec![Reaction { emoji: "👍".into(), count: 2, actors: vec!["team.123abc".into(), "us.9".into()] }]);
    let stored: Value = w.c.query_one("SELECT reactions FROM ot.hub_feed_posts WHERE feed_id = $1 AND post_id = 'p3'", &[&feed]).await.unwrap().get(0);
    assert_eq!(stored[0]["count"], json!(2));

    let n = set_name(&w.e, w.org, front, &f, Some("Build news"), "n1").await.unwrap();
    assert_eq!((n.name.as_deref(), n.by.as_str(), n.duplicate), (Some("Build news"), "us.9", false));
    let name: Option<String> = w.c.query_one("SELECT name FROM ot.hub_feeds WHERE id = $1", &[&feed]).await.unwrap().get(0);
    assert_eq!(name.as_deref(), Some("Build news"));

    remove(&w.e, w.org, front, &f, "p3", "d1").await.unwrap();
    let removed: bool = w.c.query_one("SELECT removed_at IS NOT NULL FROM ot.hub_feed_posts WHERE feed_id = $1 AND post_id = 'p3'", &[&feed]).await.unwrap().get(0);
    assert!(removed);
    assert!(remove(&w.e, w.org, worker, &f, "p3", "d2").await.is_err(), "no right, no withdrawal");

    assert_eq!(body(&w.e, w.org, Some(front), &f, "p3").await.unwrap(), "the whole long text");
    let asked: Vec<(String, Value)> = hub.asked.lock().unwrap().iter().map(|a| (a.1.clone(), a.2.clone())).collect();
    let rm = asked.iter().find(|a| a.0 == "/api/feeds/remove").map(|a| a.1.clone()).unwrap();
    assert_eq!((rm["post_id"].clone(), rm["op"].clone(), rm["feed_id"].clone()), (json!("p3"), json!("d1"), json!("build")));
    let rx = asked.iter().find(|a| a.0 == "/api/feeds/reactions").map(|a| a.1.clone()).unwrap();
    assert_eq!((rx["action"].clone(), rx["emoji"].clone()), (json!("add"), json!("👍")));
}
