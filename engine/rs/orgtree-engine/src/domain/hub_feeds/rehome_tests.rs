//! A mail hub taken out of the org's hubs and added again gets a new hub row (`net::assign_hub_ids`), and the org's
//! feeds on it must go on under that row (ticket feed-subscriptions-stop-when-a-mail-hub-is-remov; coordinator
//! 2026-12-25 mb37a9669c713): matched by the hub's own id alone, with each agent's flags and read position, and what
//! came meanwhile as one digest. Against the scripted fake hub and the isolated `orginbox_queue_fixture` database:
//! `cargo test -p orgtree-engine --bin orgtree-engine -- --ignored --test-threads=1 domain::hub_feeds::rehome_tests`.
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};

use super::rights_tests::{world, World};
use super::*;
use crate::domain::ops::Actor;
use crate::net::feeds::fake_hub::{self, FakeHub};

/// The hub's feed `build`: head 10 when the org subscribes; `news` posts (11, 12, ...) come with a delivery page.
#[nolog]
async fn hub(news: Arc<Mutex<u64>>) -> FakeHub {
    fake_hub::start(Arc::new(move |method: &str, path: &str, b: &Value| {
        let head = 10 + *news.lock().unwrap();
        let post = |seq: u64| json!({ "id": format!("p{seq}"), "seq": seq.to_string(), "from": "bob.1", "at": "2026-12-25T10:00:00Z", "body": format!("post {seq}") });
        match (method, path) {
            ("GET", p) if p.starts_with("/api/feeds/resolve") => {
                (200, json!({ "feed": { "id": "build", "state": { "mode": "subscribe", "listed": true, "rev": "2", "start": "10" } }, "head": head.to_string(), "changes": "M1" }))
            }
            ("POST", "/api/feeds/read") => (200, json!({ "posts": (1..=head).map(post).collect::<Vec<_>>(), "more": "0", "more_unread": "0" })),
            ("POST", "/api/feeds/subscribe") => (200, json!({ "posts": [], "more": "0", "more_unread": "0" })),
            ("POST", "/api/feeds/delivery") => {
                let from: u64 = b["cursor"].as_str().and_then(|c| c.strip_prefix('D')).and_then(|c| c.parse().ok()).unwrap_or(10);
                let changes: Vec<Value> = (from + 1..=head).map(|s| json!({ "type": "post", "seq": s.to_string(), "post": post(s) })).collect();
                (200, json!({ "changes": changes, "cursor": format!("D{head}"), "more": false }))
            }
            _ => (404, json!({ "code": "feed_not_found", "detail": "no route" })),
        }
    }))
    .await
}

/// The org's hubs are exactly `ids`, as its settings hold them.
#[nolog]
async fn hubs(w: &World, ids: &[&str]) {
    let net = json!({ "hubs": ids.iter().map(|i| json!({ "id": i, "address": "http://127.0.0.1", "enabled": true })).collect::<Vec<_>>() });
    w.c.execute("UPDATE ot.orgs SET net = $2 WHERE id = $1", &[&w.org, &net]).await.unwrap();
}

#[nolog]
fn at(hub: &str) -> FeedRef {
    FeedRef { hub: hub.into(), hub_id: fake_hub::HUB_ID.into(), slug: "build".into() }
}

/// front subscribed as a holder, passive and references off, its history read; then the hub's row goes.
#[nolog]
async fn subscribed_then_removed(w: &World, hub: &FakeHub) -> i64 {
    w.grant("front", "@extern").await;
    hubs(w, &["h1"]).await;
    fake_hub::connect(&w.e, w.org, "h1", &hub.url, "us.9");
    let front = w.ids["front"];
    let args = SubscribeArgs { unread_only: Some(true), wake: Some(false), wake_on_reference: Some(false), ..Default::default() };
    subscribe(&w.e, w.org, &Actor::Agent { id: front, name: "front".into() }, front, &at("h1"), args).await.unwrap();
    hubs(w, &[]).await;
    front
}

/// (hub, live subscription's flags) of the agent's live subscriptions.
#[nolog]
async fn live(w: &World, agent: i64) -> Vec<(String, bool, bool, bool)> {
    w.c.query(
        "SELECT f.hub, s.wake, s.wake_on_reference, s.references_only FROM ot.hub_feed_agent_subs s JOIN ot.hub_feeds f ON f.id = s.feed_id
          WHERE s.agent_id = $1 AND s.ended_at IS NULL ORDER BY f.hub",
        &[&agent],
    )
    .await
    .unwrap()
    .iter()
    .map(|r| (r.get(0), r.get(1), r.get(2), r.get(3)))
    .collect()
}

/// The posts the agent's waiting digests show, one entry for each digest.
#[nolog]
async fn digests(w: &World, agent: i64) -> Vec<Vec<String>> {
    w.c.query("SELECT extra->'feed_digest'->'shown' FROM ot.mail WHERE recipient_agent_id = $1 AND kind = 'feed' AND state = 'pending' ORDER BY id", &[&agent])
        .await
        .unwrap()
        .iter()
        .map(|r| r.get::<_, Value>(0).as_array().unwrap().iter().map(|p| p["id"].as_str().unwrap().to_string()).collect())
        .collect()
}

#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_hub_added_again_goes_on_delivering_with_the_flags_and_the_read_position() {
    let w = world(json!({ "org_inbox_multi_holder": true })).await;
    let news = Arc::new(Mutex::new(0));
    let hub = hub(news.clone()).await;
    let front = subscribed_then_removed(&w, &hub).await;
    assert_eq!(live(&w, front).await, [("h1".into(), false, false, false)]);

    // three posts while the hub was away; it comes back as a new row
    *news.lock().unwrap() = 3;
    hubs(&w, &["h7"]).await;
    fake_hub::connect(&w.e, w.org, "h7", &hub.url, "us.9");
    crate::domain::hub_feed_intake::pass(&w.e, &[w.org]).await;

    assert_eq!(live(&w, front).await, [("h7".into(), false, false, false)], "the subscription goes on under the new row with its flags");
    assert_eq!(digests(&w, front).await, [["p11", "p12", "p13"]], "what came meanwhile is one digest, nothing read before is in it");
    let rows: i64 = w.c.query_one("SELECT count(*) FROM ot.hub_feeds WHERE org_id = $1 AND slug = 'build'", &[&w.org]).await.unwrap().get(0);
    assert_eq!(rows, 1, "one feed, one row");
    // and it goes on: the next post joins the same waiting digest
    *news.lock().unwrap() = 4;
    w.c.execute("UPDATE ot.hub_feed_org_subs SET due_at = now()", &[]).await.unwrap();
    crate::domain::hub_feed_intake::pass(&w.e, &[w.org]).await;
    assert_eq!(digests(&w, front).await, [["p11", "p12", "p13", "p14"]]);
}

/// Somebody used the feed on the new row before the old one moved (an install that already added its hub again): both
/// rows become one, an agent's newer subscription wins, and the read positions of both are kept.
#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_feed_already_used_on_the_new_row_takes_the_old_ones_subscriptions_in() {
    let w = world(json!({ "org_inbox_multi_holder": true })).await;
    let news = Arc::new(Mutex::new(0));
    let hub = hub(news.clone()).await;
    let front = subscribed_then_removed(&w, &hub).await;
    let old: i64 = w.c.query_one("SELECT id FROM ot.hub_feeds WHERE hub = 'h1'", &[]).await.unwrap().get(0);
    let plain = w.ids["plain"];
    w.grant("plain", "@extern").await;
    // plain was subscribed on the old row too (wakeful), and subscribes on the new one (passive)
    w.c.execute("INSERT INTO ot.hub_feed_agent_subs (org_id, feed_id, agent_id, wake, start) VALUES ($1, $2, $3, true, 10)", &[&w.org, &old, &plain]).await.unwrap();
    w.c.execute("INSERT INTO ot.hub_feed_marks (feed_id, agent_id, lo, hi) VALUES ($1, $2, 1, 4)", &[&old, &plain]).await.unwrap();
    hubs(&w, &["h7"]).await;
    fake_hub::connect(&w.e, w.org, "h7", &hub.url, "us.9");
    let args = SubscribeArgs { limit: Some(0), wake: Some(false), ..Default::default() };
    subscribe(&w.e, w.org, &Actor::Agent { id: plain, name: "plain".into() }, plain, &at("h7"), args).await.unwrap();

    *news.lock().unwrap() = 1;
    w.c.execute("UPDATE ot.hub_feed_org_subs SET due_at = now()", &[]).await.unwrap();
    crate::domain::hub_feed_intake::pass(&w.e, &[w.org]).await;
    assert_eq!(live(&w, front).await, [("h7".into(), false, false, false)]);
    assert_eq!(live(&w, plain).await, [("h7".into(), false, true, false)], "the newer choice stays, and there is one subscription");
    assert_eq!((digests(&w, front).await, digests(&w, plain).await), (vec![vec!["p11".to_string()]], vec![vec!["p11".to_string()]]));
    let marks: Vec<(i64, i64)> = w
        .c
        .query("SELECT m.lo, m.hi FROM ot.hub_feed_marks m JOIN ot.hub_feeds f ON f.id = m.feed_id WHERE m.agent_id = $1 AND f.hub = 'h7' AND m.lo < 11 ORDER BY m.lo", &[&plain])
        .await
        .unwrap()
        .iter()
        .map(|r| (r.get(0), r.get(1)))
        .collect();
    assert_eq!(marks, [(1, 4)], "what it had read before stays read");
    let rows: i64 = w.c.query_one("SELECT count(*) FROM ot.hub_feeds WHERE org_id = $1 AND slug = 'build'", &[&w.org]).await.unwrap().get(0);
    assert_eq!(rows, 1);
}

/// What was handed to an agent under the old row is not handed to it again after the two rows became one, also when the
/// new row stored the same posts for itself: an unread post a digest only counted, and one in a digest still waiting.
#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn posts_already_handed_over_do_not_come_again_when_both_rows_have_them() {
    let w = world(json!({ "org_inbox_multi_holder": true })).await;
    let news = Arc::new(Mutex::new(2));
    let hub = hub(news.clone()).await;
    w.grant("front", "@extern").await;
    w.grant("plain", "@extern").await;
    let (front, plain) = (w.ids["front"], w.ids["plain"]);
    hubs(&w, &["h1"]).await;
    fake_hub::connect(&w.e, w.org, "h1", &hub.url, "us.9");
    *news.lock().unwrap() = 0;
    subscribe(&w.e, w.org, &Actor::Agent { id: front, name: "front".into() }, front, &at("h1"), SubscribeArgs::default()).await.unwrap();
    *news.lock().unwrap() = 2;
    w.c.execute("UPDATE ot.hub_feed_org_subs SET due_at = now()", &[]).await.unwrap();
    crate::domain::hub_feed_intake::pass(&w.e, &[w.org]).await;
    assert_eq!(digests(&w, front).await, [["p11", "p12"]], "both taken into one digest, unread until it reaches a turn");

    // the hub again under a new row, used by plain before the pass: that row stores p11 and p12 for itself
    hubs(&w, &["h7"]).await;
    fake_hub::connect(&w.e, w.org, "h7", &hub.url, "us.9");
    subscribe(&w.e, w.org, &Actor::Agent { id: plain, name: "plain".into() }, plain, &at("h7"), SubscribeArgs { limit: Some(0), ..Default::default() }).await.unwrap();
    let twice: i64 = w.c.query_one("SELECT count(*) FROM ot.hub_feed_posts WHERE post_id = 'p12'", &[]).await.unwrap().get(0);
    assert_eq!(twice, 2, "both rows hold the post");
    let total = |agent: i64| {
        let c = &w.c;
        async move { c.query("SELECT (extra->'feed_digest'->>'total')::bigint FROM ot.mail WHERE recipient_agent_id = $1 AND kind = 'feed' AND state = 'pending'", &[&agent]).await.unwrap().iter().map(|r| r.get::<_, i64>(0)).collect::<Vec<_>>() }
    };
    crate::domain::hub_feed_intake::pass(&w.e, &[w.org]).await;
    crate::domain::hub_feed_intake::pass(&w.e, &[w.org]).await;
    assert_eq!(live(&w, front).await, [("h7".into(), true, true, false)]);
    assert_eq!((digests(&w, front).await, total(front).await), (vec![vec!["p11".to_string(), "p12".to_string()]], vec![2]), "the waiting digest counts them once");
    // and one that reached a turn, whose posts the agent has not read, brings nothing new
    w.c.execute("UPDATE ot.mail SET state = 'delivered' WHERE recipient_agent_id = $1", &[&front]).await.unwrap();
    w.c.execute("UPDATE ot.hub_feed_org_subs SET due_at = now(), delivery_cursor = ''", &[]).await.unwrap();
    crate::domain::hub_feed_intake::pass(&w.e, &[w.org]).await;
    assert!(digests(&w, front).await.is_empty(), "no new digest for old posts");
}

/// A hub removed and added again twice: the newest of the old rows is the one that decides.
#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn of_two_old_rows_the_newer_subscription_wins() {
    let w = world(json!({ "org_inbox_multi_holder": true })).await;
    let hub = hub(Arc::new(Mutex::new(0))).await;
    let front = subscribed_then_removed(&w, &hub).await;
    let second: i64 = w
        .c
        .query_one("INSERT INTO ot.hub_feeds (org_id, hub, hub_id, slug, head) VALUES ($1, 'h2', $2, 'build', 10) RETURNING id", &[&w.org, &fake_hub::HUB_ID])
        .await
        .unwrap()
        .get(0);
    w.c.execute("INSERT INTO ot.hub_feed_agent_subs (org_id, feed_id, agent_id, wake, start) VALUES ($1, $2, $3, true, 10)", &[&w.org, &second, &front]).await.unwrap();
    w.c.execute("INSERT INTO ot.hub_feed_org_subs (feed_id, org_id, state, start) VALUES ($1, $2, 'on', 10)", &[&second, &w.org]).await.unwrap();
    hubs(&w, &["h7"]).await;
    fake_hub::connect(&w.e, w.org, "h7", &hub.url, "us.9");
    crate::domain::hub_feed_intake::pass(&w.e, &[w.org]).await;
    assert_eq!(live(&w, front).await, [("h7".into(), true, true, false)]);
}

/// Only the hub's own id counts: another hub at the same address inherits nothing, and a hub that is still one of the
/// org's hubs (switched off, not removed) keeps its feeds.
#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn another_hub_or_one_only_switched_off_takes_no_feeds_over() {
    let w = world(json!({ "org_inbox_multi_holder": true })).await;
    let hub = hub(Arc::new(Mutex::new(2))).await;
    let front = subscribed_then_removed(&w, &hub).await;
    // the hub that was there had another id than the one that answers at the address now
    w.c.execute("UPDATE ot.hub_feeds SET hub_id = 'ffffffff1c2b4a5d9e8f0123456789ab'", &[]).await.unwrap();
    hubs(&w, &["h7"]).await;
    fake_hub::connect(&w.e, w.org, "h7", &hub.url, "us.9");
    crate::domain::hub_feed_intake::pass(&w.e, &[w.org]).await;
    assert_eq!(live(&w, front).await, [("h1".into(), false, false, false)], "another hub at the same address");
    // the same hub id, but the old row is still one of the org's hubs
    w.c.execute("UPDATE ot.hub_feeds SET hub_id = $1", &[&fake_hub::HUB_ID]).await.unwrap();
    hubs(&w, &["h1", "h7"]).await;
    crate::domain::hub_feed_intake::pass(&w.e, &[w.org]).await;
    assert_eq!(live(&w, front).await, [("h1".into(), false, false, false)], "the old row is not gone");
    assert!(digests(&w, front).await.is_empty());
}
