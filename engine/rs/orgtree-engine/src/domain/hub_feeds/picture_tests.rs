//! A feed's picture (contract A3 Picture read and write, K10, K29) and a digest's cursor (interface section 2,
//! `cursor_before`), against the scripted fake hub and the isolated `orginbox_queue_fixture` database:
//! `cargo test -p orgtree-engine --bin orgtree-engine -- --ignored --test-threads=1 domain::hub_feeds::picture_tests`.
use std::sync::{Arc, Mutex};

use base64::Engine as _;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use super::*;
use crate::net::feeds::fake_hub;

/// A square RGB PNG with only IHDR, IDAT and IEND, as the hub's validator wants.
#[nolog]
fn png(size: u32) -> Vec<u8> {
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, size, size);
        enc.set_color(png::ColorType::Rgb);
        enc.set_depth(png::BitDepth::Eight);
        let mut w = enc.write_header().unwrap();
        w.write_image_data(&vec![200u8; (size * size * 3) as usize]).unwrap();
    }
    out
}

#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn the_picture_is_read_verified_and_written() {
    let w = rights_tests::world(json!({ "org_inbox_multi_holder": true })).await;
    w.grant("front", "@extern").await;
    let img = png(4);
    let b64 = base64::engine::general_purpose::STANDARD.encode(&img);
    let sha = hex::encode(Sha256::digest(&img));
    let current = Arc::new(Mutex::new(json!({ "revision": null, "by": null, "at": null, "sha256": null, "width": 0, "height": 0, "bytes": "0", "data": null })));
    let cur = current.clone();
    let hub = fake_hub::start(Arc::new(move |method: &str, path: &str, b: &Value| match (method, path) {
        ("GET", p) if p.starts_with("/api/feeds/picture") => (200, cur.lock().unwrap().clone()),
        ("POST", "/api/feeds/picture") => (200, json!({ "feed_id": "build", "revision": "00000000000000000002-1234567890abcdef1234567890abcdef", "at": "2026-12-17T11:30:00Z", "by": "us.9", "duplicate": false, "echo": b["data"].clone() })),
        _ => (404, json!({ "code": "feed_not_found", "detail": "no route" })),
    }))
    .await;
    fake_hub::connect(&w.e, w.org, "h1", &hub.url, "us.9");
    let f = FeedRef { hub: "h1".into(), hub_id: fake_hub::HUB_ID.into(), slug: "build".into() };
    let feed: i64 = w
        .c
        .query_one("INSERT INTO ot.hub_feeds (org_id, hub, hub_id, slug, head) VALUES ($1, 'h1', $2, 'build', 9) RETURNING id", &[&w.org, &fake_hub::HUB_ID])
        .await
        .unwrap()
        .get(0);
    let front = w.ids["front"];

    assert!(picture(&w.e, w.org, None, &f).await.unwrap().is_none(), "never set");
    *current.lock().unwrap() = json!({ "revision": "00000000000000000001-1234567890abcdef1234567890abcdef", "by": "bob.1", "at": "2026-12-17T11:00:00Z",
        "sha256": sha, "width": 4, "height": 4, "bytes": img.len().to_string(), "data": b64 });
    let p = picture(&w.e, w.org, Some(front), &f).await.unwrap().expect("a picture");
    assert_eq!((p.meta.width, p.meta.bytes as usize, p.meta.sha256.as_deref()), (4, img.len(), Some(sha.as_str())));
    assert_eq!(p.decoded().unwrap().as_deref(), Some(img.as_slice()), "verified");
    let stored: Option<Value> = w.c.query_one("SELECT picture_meta FROM ot.hub_feeds WHERE id = $1", &[&feed]).await.unwrap().get(0);
    assert_eq!(stored.as_ref().and_then(|s| s["revision"].as_str()), Some("00000000000000000001-1234567890abcdef1234567890abcdef"));
    // a picture whose bytes don't match its hash is not shown
    *current.lock().unwrap() = json!({ "revision": "00000000000000000003-1234567890abcdef1234567890abcdef", "sha256": "00", "width": 4, "height": 4, "bytes": img.len().to_string(), "data": b64 });
    assert!(picture(&w.e, w.org, None, &f).await.is_err());

    // written: checked here first, sent as base64; cleared with an explicit null (K10)
    let m = set_picture(&w.e, w.org, front, &f, Some(img.clone()), "i1").await.unwrap();
    assert_eq!((m.width, m.bytes as usize, m.sha256.as_deref()), (4, img.len(), Some(sha.as_str())));
    let m = set_picture(&w.e, w.org, front, &f, None, "i2").await.unwrap();
    assert_eq!((m.width, m.bytes, m.sha256.clone()), (0, 0, None));
    let writes: Vec<Value> = hub.asked.lock().unwrap().iter().filter(|a| a.0 == "POST" && a.1 == "/api/feeds/picture").map(|a| a.2.clone()).collect();
    assert_eq!((writes[0]["data"].clone(), writes[0]["op"].clone()), (json!(b64), json!("i1")));
    assert!(writes[1].get("data").is_some_and(Value::is_null), "an explicit null clears");
    assert!(set_picture(&w.e, w.org, front, &f, Some(b"not a png".to_vec()), "i3").await.is_err());
    assert_eq!(hub.asked.lock().unwrap().iter().filter(|a| a.0 == "POST").count(), 2, "an invalid picture is refused here, before the hub");
    assert!(set_picture(&w.e, w.org, w.ids["worker"], &f, None, "i4").await.is_err(), "no right");

    // a digest's cursor: an ordinary read from just below a post, for that agent
    let c = cursor_before(&w.e, w.org, front, &f, 5).await.unwrap();
    assert_eq!(cursor_in(&c, feed, front, 0).unwrap(), 5);
    assert!(cursor_in(&c, feed, w.ids["plain"], 0).is_err());
}
