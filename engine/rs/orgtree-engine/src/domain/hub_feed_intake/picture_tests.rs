//! A feed picture someone outside the org sets reaches the org's row (lead m3053fa255bb7, after the Hubchat twin):
//! a delivered `picture` change used to only read the name again, `picture_meta` was written only by the org's own
//! set or a picture read, and the desktop asks for a picture only when the row already names one, so the picture
//! never came. The engine now fetches it wherever it has just heard the feed's head and the row is owed one (the
//! head has a `picture_at`, the row no picture). Against the scripted fake hub and the isolated
//! `orginbox_queue_fixture` database, one at a time:
//! `cargo test -p orgtree-engine --bin orgtree-engine -- --ignored --test-threads=1 domain::hub_feed_intake::picture_tests`.
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use base64::Engine as _;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use super::*;
use crate::domain::hub_feeds::rights_tests::world;
use crate::domain::hub_feeds::FeedRef;
use crate::net::feeds::fake_hub;

const R1: &str = "00000000000000000001-1234567890abcdef1234567890abcdef";
const R2: &str = "00000000000000000002-1234567890abcdef1234567890abcdef";
const T1: &str = "2026-12-18T10:00:00Z";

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

/// The hub's picture answer for a set picture.
#[nolog]
fn set(revision: &str, img: &[u8]) -> (u16, Value) {
    let b64 = base64::engine::general_purpose::STANDARD.encode(img);
    (200, json!({ "revision": revision, "by": "bob.1", "at": T1, "sha256": hex::encode(Sha256::digest(img)), "width": 4, "height": 4, "bytes": img.len().to_string(), "data": b64 }))
}

/// The hub's picture answer for a cleared one: its revision, nothing else.
#[nolog]
fn cleared(revision: &str) -> (u16, Value) {
    (200, json!({ "revision": revision, "by": "bob.1", "at": T1, "sha256": null, "width": 0, "height": 0, "bytes": "0", "data": null }))
}

/// A page with one picture change, or none.
#[nolog]
fn page(cursor: &str, revision: Option<&str>) -> (u16, Value) {
    let changes = match revision {
        Some(r) => json!([{ "type": "picture", "revision": r, "at": T1 }]),
        None => json!([]),
    };
    (200, json!({ "changes": changes, "cursor": cursor, "more": false }))
}

/// The fake hub's state: the delivery pages in order, the head's `picture_at`, the picture route's answer.
struct Hub {
    script: Arc<Mutex<VecDeque<(u16, Value)>>>,
    picture_at: Arc<Mutex<Value>>,
    picture: Arc<Mutex<(u16, Value)>>,
    hub: fake_hub::FakeHub,
}

impl Hub {
    #[nolog]
    fn pictures_asked(&self) -> usize {
        self.hub.asked.lock().unwrap().iter().filter(|a| a.0 == "GET" && a.1.starts_with("/api/feeds/picture")).count()
    }
}

#[nolog]
async fn hub(w: &crate::domain::hub_feeds::rights_tests::World) -> Hub {
    let script: Arc<Mutex<VecDeque<(u16, Value)>>> = Arc::default();
    let picture_at = Arc::new(Mutex::new(Value::Null));
    let picture = Arc::new(Mutex::new((500, json!({ "detail": "not scripted" }))));
    let (s2, at2, p2) = (script.clone(), picture_at.clone(), picture.clone());
    let hub = fake_hub::start(Arc::new(move |method: &str, path: &str, _body: &Value| {
        if method == "POST" && path == "/api/feeds/delivery" {
            return s2.lock().unwrap().pop_front().unwrap_or((500, json!({ "detail": "script ended" })));
        }
        if method == "GET" && path.starts_with("/api/feeds/resolve") {
            let state = json!({ "mode": "subscribe", "listed": true, "rev": "5", "start": "0" });
            let feed = json!({ "id": "build", "name": "Build news", "name_by": "bob.1", "name_at": T1, "picture_at": at2.lock().unwrap().clone(), "state": state });
            return (200, json!({ "feed": feed, "head": "0", "changes": "M0" }));
        }
        if method == "GET" && path.starts_with("/api/feeds/picture") {
            return p2.lock().unwrap().clone();
        }
        (404, json!({ "code": "feed_not_found", "detail": "no route" }))
    }))
    .await;
    fake_hub::connect(&w.e, w.org, "h1", &hub.url, "us.9");
    Hub { script, picture_at, picture, hub }
}

/// The org's subscribed feed `build`, without a picture.
#[nolog]
async fn subscribed(w: &crate::domain::hub_feeds::rights_tests::World) -> i64 {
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
    f
}

/// The row's kept picture: its revision and digest.
#[nolog]
async fn kept(w: &crate::domain::hub_feeds::rights_tests::World, f: i64) -> Option<(String, Option<String>)> {
    let v: Option<Value> = w.c.query_one("SELECT picture_meta FROM ot.hub_feeds WHERE id = $1", &[&f]).await.unwrap().get(0);
    v.map(|v| (v["revision"].as_str().unwrap_or("?").to_string(), v["sha256"].as_str().map(str::to_string)))
}

#[nolog]
fn feed_ref() -> FeedRef {
    FeedRef { hub: "h1".into(), hub_id: fake_hub::HUB_ID.into(), slug: "build".into() }
}

#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_delivered_picture_change_brings_the_picture_once() {
    let w = world(json!({ "org_inbox_multi_holder": true })).await;
    w.grant("front", "@extern").await;
    let f = subscribed(&w).await;
    let h = hub(&w).await;
    let img = png(4);
    let sha = hex::encode(Sha256::digest(&img));

    // someone outside the org sets the picture: the delivery says so, the head has its time
    h.script.lock().unwrap().push_back(page("M1", Some(R1)));
    *h.picture_at.lock().unwrap() = json!(T1);
    *h.picture.lock().unwrap() = set(R1, &img);
    drain(&w.e, w.org, f).await.unwrap();
    assert_eq!(kept(&w, f).await, Some((R1.to_string(), Some(sha.clone()))), "the row names the picture nobody in the org asked for");
    assert_eq!(h.pictures_asked(), 1);

    // nothing new: nothing is asked
    h.script.lock().unwrap().push_back(page("M2", None));
    drain(&w.e, w.org, f).await.unwrap();
    assert_eq!(h.pictures_asked(), 1, "a kept picture is not asked for again");

    // cleared outside the org: the row keeps the clear's revision, without a digest
    h.script.lock().unwrap().push_back(page("M3", Some(R2)));
    *h.picture.lock().unwrap() = cleared(R2);
    drain(&w.e, w.org, f).await.unwrap();
    assert_eq!(kept(&w, f).await, Some((R2.to_string(), None)), "a clear supersedes the kept picture");
    assert_eq!(h.pictures_asked(), 2);

    // the kept revision again (the org's own set comes back in its delivery): nothing is asked
    h.script.lock().unwrap().push_back(page("M4", Some(R2)));
    drain(&w.e, w.org, f).await.unwrap();
    assert_eq!(kept(&w, f).await, Some((R2.to_string(), None)));
    assert_eq!(h.pictures_asked(), 2, "the revision the row keeps costs no second request");
}

#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn opening_a_feed_that_has_a_picture_brings_it_once() {
    let w = world(json!({ "org_inbox_multi_holder": true })).await;
    w.grant("front", "@extern").await;
    let h = hub(&w).await;
    let img = png(4);
    *h.picture_at.lock().unwrap() = json!(T1);
    *h.picture.lock().unwrap() = set(R1, &img);
    // the org's first use of a feed that has had a picture all along
    let o = crate::domain::hub_feeds::open(&w.e, w.org, &feed_ref()).await.unwrap();
    assert_eq!(kept(&w, o.feed).await, Some((R1.to_string(), Some(hex::encode(Sha256::digest(&img))))));
    assert_eq!(h.pictures_asked(), 1);
    crate::domain::hub_feeds::open(&w.e, w.org, &feed_ref()).await.unwrap();
    assert_eq!(h.pictures_asked(), 1, "opened again: the kept picture is not asked for again");
}

#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_picture_that_fails_never_fails_the_drain_or_the_open() {
    let w = world(json!({ "org_inbox_multi_holder": true })).await;
    w.grant("front", "@extern").await;
    let f = subscribed(&w).await;
    let h = hub(&w).await;
    *h.picture_at.lock().unwrap() = json!(T1);

    // the picture route answers 500: the drain still succeeds and the name still lands
    h.script.lock().unwrap().push_back(page("M1", Some(R1)));
    *h.picture.lock().unwrap() = (500, json!({ "code": "internal", "detail": "boom" }));
    drain(&w.e, w.org, f).await.expect("a failing picture never fails the drain");
    let name: Option<String> = w.c.query_one("SELECT name FROM ot.hub_feeds WHERE id = $1", &[&f]).await.unwrap().get(0);
    assert_eq!(name.as_deref(), Some("Build news"));
    assert_eq!(kept(&w, f).await, None);
    assert_eq!(h.pictures_asked(), 1);

    // its bytes don't match its digest: open still succeeds, the row stays owed, and the next open asks again
    let img = png(4);
    let (code, mut bad) = set(R1, &img);
    bad["sha256"] = json!("00".repeat(32));
    *h.picture.lock().unwrap() = (code, bad);
    crate::domain::hub_feeds::open(&w.e, w.org, &feed_ref()).await.expect("a picture that doesn't verify never fails the open");
    assert_eq!(kept(&w, f).await, None);
    assert_eq!(h.pictures_asked(), 2);
    crate::domain::hub_feeds::open(&w.e, w.org, &feed_ref()).await.unwrap();
    assert_eq!(h.pictures_asked(), 3, "still owed: asked again");
}
