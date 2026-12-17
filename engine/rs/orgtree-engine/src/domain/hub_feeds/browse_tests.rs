//! Finding and looking at feeds (interface sections 2 and 5.2; contract A3 List; K12, K18, K21, K31): an agent's
//! list across the org's feeds hubs with its own subscription and unread count (exact or unavailable, never
//! guessed); the desktop's search; the mention lookup for chips; the desktop's view, which marks nothing for any
//! agent and never moves inspected_at. Against the scripted fake hub and the isolated `orginbox_queue_fixture`
//! database: `cargo test -p orgtree-engine --bin orgtree-engine -- --ignored --test-threads=1 domain::hub_feeds::browse_tests`.
use std::sync::Arc;

use serde_json::{json, Value};

use super::*;
use crate::net::feeds::fake_hub;

#[nolog]
fn wfeed(slug: &str, name: Option<&str>) -> Value {
    json!({ "id": slug, "name": name, "state": { "mode": "off" } })
}

#[nolog]
fn wpost(seq: u64) -> Value {
    json!({ "id": format!("p{seq}"), "seq": seq.to_string(), "from": "bob.1", "at": "2026-12-17T10:00:00Z", "body": format!("post {seq}") })
}

#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn list_search_lookup_and_view() {
    let w = rights_tests::world(json!({ "org_inbox_multi_holder": true })).await;
    w.grant("front", "@extern").await;
    let hub = fake_hub::start(Arc::new(|method: &str, path: &str, b: &Value| match (method, path) {
        ("GET", p) if p.starts_with("/api/feeds/resolve") && p.contains("feed_id=build") => (200, json!({ "feed": wfeed("build", Some("Build news")), "head": "3", "changes": "M1" })),
        ("GET", p) if p.starts_with("/api/feeds/resolve") && p.contains("feed_id=old") => (410, json!({ "code": "feed_gone", "detail": "retired" })),
        ("GET", p) if p.starts_with("/api/feeds/resolve") => (404, json!({ "code": "feed_not_found", "detail": "no such feed" })),
        ("GET", p) if p.starts_with("/api/feeds?") && p.contains("cursor=L2") => (200, json!({ "items": [wfeed("deploy", None)], "next": null })),
        ("GET", p) if p.starts_with("/api/feeds?") => (200, json!({ "items": [wfeed("build", Some("Build news")), wfeed("chat", None)], "next": "L2" })),
        // the newest `limit` of three posts
        ("POST", "/api/feeds/read") => {
            let n = b["limit"].as_u64().unwrap_or(32).min(3);
            let posts: Vec<Value> = (4 - n..=3).map(wpost).collect();
            let more = 3 - n;
            let mut page = json!({ "posts": posts, "more": more.to_string(), "more_unread": "0" });
            if more > 0 {
                page["before_cursor"] = json!(format!("B{}", 4 - n));
            }
            (200, page)
        }
        _ => (404, json!({ "code": "feed_not_found", "detail": "no route" })),
    }))
    .await;
    fake_hub::connect(&w.e, w.org, "h1", &hub.url, "us.9");
    let front = w.ids["front"];
    let build = FeedRef { hub: "h1".into(), hub_id: fake_hub::HUB_ID.into(), slug: "build".into() };

    // the desktop's view of a feed the org doesn't know yet: nothing stored, nothing marked
    let v = view(&w.e, w.org, &build, None, Some(2)).await.unwrap();
    assert_eq!(v.posts.iter().map(|p| p.seq).collect::<Vec<_>>(), vec![2, 3]);
    assert!(v.posts.iter().all(|p| !p.read) && v.newer.is_none() && v.before_cursor.is_some());
    let rows: i64 = w.c.query_one("SELECT count(*) FROM ot.hub_feeds WHERE org_id = $1", &[&w.org]).await.unwrap().get(0);
    assert_eq!(rows, 0, "looking from the desktop doesn't make the org use a feed");

    // front reads it, then the view of a known feed comes from the store and still marks nothing
    read(&w.e, w.org, front, &build, ReadArgs { limit: Some(1), ..ReadArgs::default() }).await.unwrap();
    let (inspected, marks): (Option<chrono::DateTime<chrono::Utc>>, i64) = w
        .c
        .query_one("SELECT inspected_at, (SELECT count(*) FROM ot.hub_feed_marks) FROM ot.hub_feeds WHERE slug = 'build'", &[])
        .await
        .map(|r| (r.get(0), r.get(1)))
        .unwrap();
    let v = view(&w.e, w.org, &build, None, None).await.unwrap();
    assert_eq!(v.posts.iter().map(|p| p.seq).collect::<Vec<_>>(), vec![1, 2, 3]);
    let after: (Option<chrono::DateTime<chrono::Utc>>, i64) = w
        .c
        .query_one("SELECT inspected_at, (SELECT count(*) FROM ot.hub_feed_marks) FROM ot.hub_feeds WHERE slug = 'build'", &[])
        .await
        .map(|r| (r.get(0), r.get(1)))
        .unwrap();
    assert_eq!(after, (inspected, marks), "the view never moves inspected_at nor marks");

    // the agent's list: its own mode and unread count; one cursor across the hub's pages (K21)
    let l = list(&w.e, w.org, front, ListArgs { q: Some("b".into()), ..ListArgs::default() }).await.unwrap();
    assert_eq!(l.items.iter().map(|i| i.feed.slug.as_str()).collect::<Vec<_>>(), vec!["build", "chat"]);
    assert_eq!((l.items[0].mode, l.items[0].unread.clone(), l.items[0].name.as_deref()), (Mode::Off, Unread::Exact(2), Some("Build news")));
    assert!(matches!(l.items[1].unread, Unread::Unavailable(_)), "a feed the store doesn't cover: unavailable");
    assert_eq!(l.hubs.len(), 1);
    let q: Vec<String> = hub.asked.lock().unwrap().iter().filter(|a| a.1.starts_with("/api/feeds?")).map(|a| a.1.clone()).collect();
    assert!(q[0].contains("q=b"), "{q:?}");
    let l2 = list(&w.e, w.org, front, ListArgs { cursor: l.next.clone(), ..ListArgs::default() }).await.unwrap();
    assert_eq!((l2.items.iter().map(|i| i.feed.slug.as_str()).collect::<Vec<_>>(), l2.next.clone()), (vec!["deploy"], None));
    // plain, under boss with no grant here (worker counts as top-level under the project pool and has a right)
    assert!(list(&w.e, w.org, w.ids["plain"], ListArgs::default()).await.is_err(), "no right, no list");

    // the desktop's search
    let s = search(&w.e, w.org, "bu", None).await.unwrap();
    assert_eq!(s.items[0].ref_text, "@feed:96f6f426/build");
    assert_eq!(s.items[0].name.as_deref(), Some("Build news"));

    // lookup for chips: ready from the store, absent, gone, a hub not connected
    let got = lookup(&w.e, w.org, &["@feed:96f6f426/build".into(), "@feed:nothing".into(), "@feed:96f6f426/old".into(), "@feed:deadbeef/x".into()]).await.unwrap();
    assert_eq!(got.iter().map(|i| i.outcome.clone()).collect::<Vec<_>>()[..2], [Outcome::Ready, Outcome::Absent]);
    assert_eq!((got[0].name.as_deref(), got[0].slug.as_str()), (Some("Build news"), "build"));
    assert!(matches!(&got[2].outcome, Outcome::Unavailable(r) if r.contains("removed")), "{:?}", got[2].outcome);
    assert!(matches!(&got[3].outcome, Outcome::Unavailable(r) if r.contains("not on a hub you're connected to")), "{:?}", got[3].outcome);
    assert_eq!(got[1].ref_text, "@feed:nothing", "in the asked order, as asked");
}
