//! Posting files and long texts (contract A3 Send and Upload, P1): each file is staged on the hub for this feed
//! with its size and digest under a key of the post's own (so a retry stages nothing twice), then named in the
//! post; a text over 64 KiB goes as a `body_part`. Against the scripted fake hub and the isolated
//! `orginbox_queue_fixture` database:
//! `cargo test -p orgtree-engine --bin orgtree-engine -- --ignored --test-threads=1 domain::hub_feeds::upload_tests`.
use std::sync::Arc;

use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use super::*;
use crate::net::feeds::fake_hub;

#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn files_and_a_long_text_are_staged_then_posted() {
    let w = rights_tests::world(json!({ "org_inbox_multi_holder": true })).await;
    w.grant("front", "@extern").await;
    let hub = fake_hub::start(Arc::new(|method: &str, path: &str, _b: &Value| match (method, path) {
        ("GET", p) if p.starts_with("/api/feeds/resolve") => (200, json!({ "feed": { "id": "build", "state": { "mode": "off" } }, "head": "0", "changes": "M0" })),
        ("POST", "/api/feeds/read") => (200, json!({ "posts": [], "more": "0", "more_unread": "0" })),
        ("POST", p) if p.starts_with("/api/feeds/files?") => {
            let id = if p.contains("name=message.txt") { "b1" } else { "a1" };
            (200, json!({ "file": { "id": id, "name": "x", "bytes": "1", "mime": "text/plain", "sha256": "00" }, "expires_at": "2026-12-24T11:00:00Z", "duplicate": false }))
        }
        ("POST", "/api/feeds/send") => (200, json!({ "feed_id": "build", "post_id": "p1", "seq": "1", "at": "2026-12-17T11:00:00Z", "created": false, "duplicate": false })),
        _ => (404, json!({ "code": "feed_not_found", "detail": "no route" })),
    }))
    .await;
    fake_hub::connect(&w.e, w.org, "h1", &hub.url, "us.9");
    let f = FeedRef { hub: "h1".into(), hub_id: fake_hub::HUB_ID.into(), slug: "build".into() };
    let dir = std::env::temp_dir().join(format!("feeds-upload-{}", uuid::Uuid::new_v4().simple()));
    tokio::fs::create_dir_all(&dir).await.unwrap();
    let path = dir.join("plan.txt");
    tokio::fs::write(&path, b"the plan").await.unwrap();
    let long = "z".repeat(INLINE_BODY + 1);

    let r = send(&w.e, w.org, w.ids["front"], &f, SendArgs { op: "u1".into(), body: long.clone(), files: vec![path.clone()], ..SendArgs::default() }).await.unwrap();
    assert_eq!(r.post_id, "p1");
    let asked: Vec<(String, Value)> = hub.asked.lock().unwrap().iter().map(|a| (a.1.clone(), a.2.clone())).collect();
    let uploads: Vec<&String> = asked.iter().map(|a| &a.0).filter(|p| p.starts_with("/api/feeds/files?")).collect();
    assert_eq!(uploads.len(), 2, "{uploads:?}");
    let file = uploads.iter().find(|p| p.contains("name=plan.txt")).expect("the file staged");
    assert!(file.contains("feed_id=build") && file.contains("bytes=8") && file.contains(&format!("sha256={}", hex::encode(Sha256::digest(b"the plan")))), "{file}");
    assert!(file.contains("op=ot-s"), "a key of the post's own: {file}");
    let text = uploads.iter().find(|p| p.contains("name=message.txt")).expect("the long text staged");
    assert!(text.contains(&format!("bytes={}", long.len())), "{text}");
    let sent = asked.iter().find(|a| a.0 == "/api/feeds/send").map(|a| a.1.clone()).unwrap();
    assert_eq!((sent["files"].clone(), sent["body_part"].clone(), sent.get("body").cloned()), (json!(["a1"]), json!("b1"), None));
    // the store keeps the whole text the agent wrote
    let body: String = w.c.query_one("SELECT body FROM ot.hub_feed_posts WHERE post_id = 'p1'", &[]).await.unwrap().get(0);
    assert_eq!(body.len(), long.len());
    let _ = tokio::fs::remove_dir_all(&dir).await;
}
