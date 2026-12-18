//! An agent's own subscription (interface section 2; A4 "Orgtree"; design 6.2, 6.3): only a holder subscribes;
//! its starting point is a fresh H from resolve; the subscribing page is the agent's own unread history up to H,
//! marked read for it alone; the org holds ONE hub subscription (limit 0) while any agent is subscribed and the
//! last departure ends it; an agent already subscribed changes only its wake choice. Against the scripted fake hub
//! and the isolated `orginbox_queue_fixture` database:
//! `cargo test -p orgtree-engine --bin orgtree-engine -- --ignored --test-threads=1 domain::hub_feeds::subscribe_tests`.
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};

use super::*;
use crate::domain::ops::Actor;
use crate::net::feeds::fake_hub;

#[nolog]
fn wpost(seq: u64) -> Value {
    json!({ "id": format!("p{seq}"), "seq": seq.to_string(), "from": "bob.1", "at": "2026-12-17T10:00:00Z", "body": format!("post {seq}") })
}

#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn agents_subscribe_and_the_org_follows() {
    let w = rights_tests::world(json!({ "org_inbox_multi_holder": true })).await;
    w.grant("front", "@extern").await;
    w.grant("plain", "@extern").await;
    w.grant("scout", "@extern-weak").await;
    // the hub's state for the org's address: off until subscribed
    let state = Arc::new(Mutex::new(json!({ "mode": "off", "listed": false, "rev": "1" })));
    let st = state.clone();
    let hub = fake_hub::start(Arc::new(move |method: &str, path: &str, _b: &Value| match (method, path) {
        ("GET", p) if p.starts_with("/api/feeds/resolve") => (200, json!({ "feed": { "id": "build", "state": st.lock().unwrap().clone() }, "head": "10", "changes": "M1" })),
        ("POST", "/api/feeds/read") => (200, json!({ "posts": (1..=10).map(wpost).collect::<Vec<_>>(), "more": "0", "more_unread": "0" })),
        ("POST", "/api/feeds/subscribe") => {
            *st.lock().unwrap() = json!({ "mode": "subscribe", "listed": true, "rev": "2", "start": "10" });
            (200, json!({ "posts": [], "more": "0", "more_unread": "0" }))
        }
        ("POST", "/api/feeds/delivery") => (200, json!({ "changes": [], "cursor": "M2", "more": false })),
        ("POST", "/api/feeds/state") => {
            *st.lock().unwrap() = json!({ "mode": "off", "listed": true, "rev": "3" });
            (200, json!({ "feed_id": "build", "mode": "off", "listed": true, "rev": "3", "duplicate": false }))
        }
        _ => (404, json!({ "code": "feed_not_found", "detail": "no route" })),
    }))
    .await;
    fake_hub::connect(&w.e, w.org, "h1", &hub.url, "us.9");
    let f = FeedRef { hub: "h1".into(), hub_id: fake_hub::HUB_ID.into(), slug: "build".into() };
    let (front, plain, scout) = (w.ids["front"], w.ids["plain"], w.ids["scout"]);
    let me = |id: i64, name: &str| Actor::Agent { id, name: name.into() };
    async fn org_sub(c: &tokio_postgres::Client) -> Option<String> {
        c.query_opt("SELECT o.state FROM ot.hub_feed_org_subs o JOIN ot.hub_feeds f ON f.id = o.feed_id WHERE f.slug = 'build'", &[])
            .await
            .unwrap()
            .map(|r| r.get::<_, String>(0))
    }

    // a weak link may not subscribe
    let e = subscribe(&w.e, w.org, &me(scout, "scout"), scout, &f, SubscribeArgs::default()).await.unwrap_err();
    assert!(e.to_string().contains("subscribing to a feed needs the org mailbox"), "{e}");

    // front subscribes: its unread history up to H (all ten), the org's own subscription taken with limit 0
    let s = subscribe(&w.e, w.org, &me(front, "front"), front, &f, SubscribeArgs::default()).await.unwrap();
    assert_eq!((s.was, s.wake, s.org_subscribed_now), (Mode::Off, true, true));
    assert_eq!(s.page.posts.iter().map(|p| p.seq).collect::<Vec<_>>(), (1..=10).collect::<Vec<u64>>());
    assert!(s.page.newer.is_none() && s.page.unread_cursor.is_none(), "a subscribe never says newer nor the unread shortcut");
    assert_eq!(org_sub(&w.c).await.as_deref(), Some("on"), "the hub subscription is taken at once");
    let start: i64 = w.c.query_one("SELECT start FROM ot.hub_feed_agent_subs WHERE agent_id = $1 AND ended_at IS NULL", &[&front]).await.unwrap().get(0);
    assert_eq!(start, 10, "H fresh from resolve");
    let subscribes: Vec<Value> = hub.asked.lock().unwrap().iter().filter(|a| a.1 == "/api/feeds/subscribe").map(|a| a.2.clone()).collect();
    assert_eq!(subscribes.len(), 1);
    assert_eq!(subscribes[0]["limit"], json!(0));

    // again with wake false: only the wake choice changes
    let s = subscribe(&w.e, w.org, &me(front, "front"), front, &f, SubscribeArgs { wake: Some(false), ..SubscribeArgs::default() }).await.unwrap();
    assert_eq!((s.was, s.wake, s.org_subscribed_now, s.page.posts.len()), (Mode::Wakeful, false, false, 0));

    // plain, for the user (K31), with no posts: the org is already subscribed
    let s = subscribe(&w.e, w.org, &Actor::User, plain, &f, SubscribeArgs { limit: Some(0), ..SubscribeArgs::default() }).await.unwrap();
    assert_eq!((s.was, s.org_subscribed_now, s.page.posts.len()), (Mode::Off, false, 0));
    assert_eq!(subscribes.len(), 1);

    // the first leaves: the org stays; the last leaves: the org's subscription ends on the hub
    let u = unsubscribe(&w.e, w.org, &me(front, "front"), front, &f).await.unwrap();
    assert_eq!((u.was, u.org_unsubscribed_now), (Mode::Passive, false));
    assert_eq!(org_sub(&w.c).await.as_deref(), Some("on"));
    let u = unsubscribe(&w.e, w.org, &Actor::User, plain, &f).await.unwrap();
    assert_eq!((u.was, u.org_unsubscribed_now), (Mode::Wakeful, true));
    assert_eq!(org_sub(&w.c).await, None, "off on the hub");
    let why: Vec<String> = w.c.query("SELECT ended_why FROM ot.hub_feed_agent_subs ORDER BY id", &[]).await.unwrap().iter().map(|r| r.get(0)).collect();
    assert_eq!(why, vec!["unsubscribed", "unsubscribed"]);
    // not subscribed: nothing to end
    let u = unsubscribe(&w.e, w.org, &me(front, "front"), front, &f).await.unwrap();
    assert_eq!((u.was, u.org_unsubscribed_now), (Mode::Off, false));
}

/// Lead m3e995b728e92 (4), design 6.2 "with nothing skipped": an agent's starting point never leaves a post on no
/// page. The first subscriber: a post that came between its resolve (H0 = 10) and the hub's boundary taken by the
/// org's subscription (H1 = 11) raises its start to H1 and is in its subscribing page. A later subscriber: a page
/// the org's delivery stored above this call's resolve (the store's head 12, resolve still 10) starts it there.
#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn the_starting_point_skips_nothing() {
    let w = rights_tests::world(json!({ "org_inbox_multi_holder": true })).await;
    w.grant("front", "@extern").await;
    w.grant("plain", "@extern").await;
    // post 11 arrives while the org subscribes: resolve said 10, the hub's boundary is 11
    let state = Arc::new(Mutex::new((json!({ "mode": "off", "listed": false, "rev": "1" }), 10u64)));
    let st = state.clone();
    let hub = fake_hub::start(Arc::new(move |method: &str, path: &str, _b: &Value| match (method, path) {
        ("GET", p) if p.starts_with("/api/feeds/resolve") => {
            let (s, head) = st.lock().unwrap().clone();
            (200, json!({ "feed": { "id": "build", "state": s }, "head": head.to_string(), "changes": "M1" }))
        }
        ("POST", "/api/feeds/read") => (200, json!({ "posts": (1..=11).map(wpost).collect::<Vec<_>>(), "more": "0", "more_unread": "0" })),
        ("POST", "/api/feeds/subscribe") => {
            *st.lock().unwrap() = (json!({ "mode": "subscribe", "listed": true, "rev": "2", "start": "11" }), 11);
            (200, json!({ "posts": [], "more": "0", "more_unread": "0" }))
        }
        ("POST", "/api/feeds/delivery") => (200, json!({ "changes": [], "cursor": "M2", "more": false })),
        _ => (404, json!({ "code": "feed_not_found", "detail": "no route" })),
    }))
    .await;
    fake_hub::connect(&w.e, w.org, "h1", &hub.url, "us.9");
    let f = FeedRef { hub: "h1".into(), hub_id: fake_hub::HUB_ID.into(), slug: "build".into() };
    let (front, plain) = (w.ids["front"], w.ids["plain"]);
    async fn start(c: &tokio_postgres::Client, agent: i64) -> i64 {
        c.query_one("SELECT start FROM ot.hub_feed_agent_subs WHERE agent_id = $1 AND ended_at IS NULL", &[&agent]).await.unwrap().get(0)
    }

    let s = subscribe(&w.e, w.org, &Actor::Agent { id: front, name: "front".into() }, front, &f, SubscribeArgs::default()).await.unwrap();
    assert_eq!(start(&w.c, front).await, 11, "raised to the hub's boundary");
    assert_eq!(s.page.posts.iter().map(|p| p.seq).collect::<Vec<_>>(), (1..=11).collect::<Vec<u64>>(), "post 11 is in the subscribing page");

    // the org's delivery stored post 12 (the store's head) after the resolve of plain's call, which still says 11
    w.c.execute("UPDATE ot.hub_feeds SET head = 12 WHERE org_id = $1 AND slug = 'build'", &[&w.org]).await.unwrap();
    subscribe(&w.e, w.org, &Actor::User, plain, &f, SubscribeArgs { limit: Some(0), ..SubscribeArgs::default() }).await.unwrap();
    assert_eq!(start(&w.c, plain).await, 12, "no page can have missed it: its start is the store's head");
}

/// Ticket feeds-an-agent-s-unread-count-of-a-subscribed-fe (lead m1d7ceb168a73, "subscribe fill"): a subscribe reads
/// the org's copy of the feed down to its oldest post also with `limit: 0`, after the org's subscription is taken and
/// best-effort, so the agent's unread number is known at once; a second subscriber finds it covered and reads nothing.
#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_subscribe_without_a_page_still_reads_the_history_to_the_bottom() {
    let w = rights_tests::world(json!({ "org_inbox_multi_holder": true })).await;
    w.grant("front", "@extern").await;
    w.grant("plain", "@extern").await;
    let state = Arc::new(Mutex::new(json!({ "mode": "off", "listed": false, "rev": "1" })));
    let st = state.clone();
    let hub = fake_hub::start(Arc::new(move |method: &str, path: &str, _b: &Value| match (method, path) {
        ("GET", p) if p.starts_with("/api/feeds/resolve") => (200, json!({ "feed": { "id": "build", "state": st.lock().unwrap().clone() }, "head": "10", "changes": "M1" })),
        ("POST", "/api/feeds/read") => (200, json!({ "posts": (1..=10).map(wpost).collect::<Vec<_>>(), "more": "0", "more_unread": "0" })),
        ("POST", "/api/feeds/subscribe") => {
            *st.lock().unwrap() = json!({ "mode": "subscribe", "listed": true, "rev": "2", "start": "10" });
            (200, json!({ "posts": [], "more": "0", "more_unread": "0" }))
        }
        ("POST", "/api/feeds/delivery") => (200, json!({ "changes": [], "cursor": "M2", "more": false })),
        _ => (404, json!({ "code": "feed_not_found", "detail": "no route" })),
    }))
    .await;
    fake_hub::connect(&w.e, w.org, "h1", &hub.url, "us.9");
    let f = FeedRef { hub: "h1".into(), hub_id: fake_hub::HUB_ID.into(), slug: "build".into() };
    let (front, plain) = (w.ids["front"], w.ids["plain"]);
    let paths = || hub.asked.lock().unwrap().iter().map(|a| a.1.clone()).filter(|p| p == "/api/feeds/read" || p == "/api/feeds/subscribe").collect::<Vec<String>>();

    let s = subscribe(&w.e, w.org, &Actor::Agent { id: front, name: "front".into() }, front, &f, SubscribeArgs { limit: Some(0), ..SubscribeArgs::default() }).await.unwrap();
    assert!(s.page.posts.is_empty(), "the answer is as before: no page");
    assert_eq!(paths(), vec!["/api/feeds/subscribe", "/api/feeds/read"], "one read, after the org's subscription is taken");
    let feed: i64 = w.c.query_one("SELECT id FROM ot.hub_feeds WHERE slug = 'build'", &[]).await.unwrap().get(0);
    let cover: Vec<(i64, i64, Option<i64>)> = w
        .c
        .query("SELECT lo, hi, below_more FROM ot.hub_feed_coverage WHERE feed_id = $1", &[&feed])
        .await
        .unwrap()
        .iter()
        .map(|r| (r.get(0), r.get(1), r.get(2)))
        .collect();
    assert_eq!(cover, vec![(1, 10, Some(0))], "the org's copy reaches the bottom");
    assert_eq!(pages::unread_total(&w.c, feed, front, 10).await.unwrap(), Unread::Exact(10), "known at once, nothing marked read");

    // a second subscriber: already covered, no read
    subscribe(&w.e, w.org, &Actor::User, plain, &f, SubscribeArgs { limit: Some(0), ..SubscribeArgs::default() }).await.unwrap();
    assert_eq!(paths().len(), 2);
    assert_eq!(pages::unread_total(&w.c, feed, plain, 10).await.unwrap(), Unread::Exact(10));
}
