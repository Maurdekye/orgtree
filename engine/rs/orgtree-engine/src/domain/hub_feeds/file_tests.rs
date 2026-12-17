//! A post's file for an agent (interface section 2 `fetch_file`; contract A3 Download): fetched once for the org,
//! checked against the post's size and digest, kept, and opened again from the copy with the right checked each
//! time; a file whose bytes don't match is never kept. Against the scripted fake hub and the isolated
//! `orginbox_queue_fixture` database:
//! `cargo test -p orgtree-engine --bin orgtree-engine -- --ignored --test-threads=1 domain::hub_feeds::file_tests`.
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use super::*;
use crate::net::feeds::fake_hub;

#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_file_is_fetched_once_checked_and_kept() {
    let w = rights_tests::world(json!({ "org_inbox_multi_holder": true })).await;
    w.grant("front", "@extern").await;
    w.grant("scout", "@extern-weak").await;
    let content = Arc::new(Mutex::new("hello feed file".to_string()));
    let served = content.clone();
    let hub = fake_hub::start(Arc::new(move |method: &str, path: &str, _b: &Value| match (method, path) {
        ("GET", p) if p.starts_with("/api/feeds/files/") => (200, Value::String(served.lock().unwrap().clone())),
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
    let good = "hello feed file";
    let files = json!([
        { "id": "f1", "name": "../notes.txt", "bytes": good.len(), "mime": "text/plain", "sha256": hex::encode(Sha256::digest(good.as_bytes())) },
        { "id": "f2", "name": "bad.bin", "bytes": 3, "mime": "application/octet-stream", "sha256": hex::encode(Sha256::digest(b"abc")) },
    ]);
    w.c.execute("INSERT INTO ot.hub_feed_posts (feed_id, seq, post_id, from_addr, at, files, ours) VALUES ($1, 4, 'p4', 'bob.1', now(), $2, false)", &[&feed, &files])
        .await
        .unwrap();
    let (front, scout) = (w.ids["front"], w.ids["scout"]);

    let path = fetch_file(&w.e, w.org, front, &f, "p4", "f1").await.unwrap();
    assert_eq!(tokio::fs::read_to_string(&path).await.unwrap(), good);
    assert_eq!(path.file_name().and_then(|n| n.to_str()), Some("notes.txt"), "the name is the file's own, never a path");
    // opened again (another agent, the copy): the hub is not asked again
    let again = fetch_file(&w.e, w.org, scout, &f, "p4", "f1").await.unwrap();
    assert_eq!(again, path);
    assert_eq!(hub.asked.lock().unwrap().len(), 1);
    // the right is checked on every open of the copy
    assert!(fetch_file(&w.e, w.org, w.ids["worker"], &f, "p4", "f1").await.is_err());
    // bytes that don't match the post's digest are never kept
    *content.lock().unwrap() = "xyz".into();
    assert!(fetch_file(&w.e, w.org, front, &f, "p4", "f2").await.is_err());
    let kept: i64 = w.c.query_one("SELECT count(*) FROM ot.hub_feed_files WHERE feed_id = $1", &[&feed]).await.unwrap().get(0);
    assert_eq!(kept, 1);
    // a file the post doesn't carry
    assert!(fetch_file(&w.e, w.org, front, &f, "p4", "nope").await.is_err());
}
