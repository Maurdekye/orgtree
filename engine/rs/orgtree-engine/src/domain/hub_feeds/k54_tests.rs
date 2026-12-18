//! K54 (USER 2026-12-18 11:07:05Z mcc1b3a0fd06b): "if youre not subscribed to a feed, no message in that feed can
//! ever alert / notify / wake you, under any circumstances", which covers the moment after an unsubscribe: what
//! was queued before must not alert after. A subscription that ends takes its waiting digest and its pending
//! delivery rows with it; the org's subscription leaving with its last agent takes every waiting digest and row of
//! the feed, a weak link's reply copy included. A digest that reached a turn and a taken row stay; the posts stay
//! unread. Same isolated `orginbox_queue_fixture` database as `outbox_tests`; run them one at a time:
//! `cargo test -p orgtree-engine --bin orgtree-engine -- --ignored --test-threads=1 domain::hub_feeds::k54_tests`.
use serde_json::json;

use super::outbox_tests::{build, outbox, HUB_ID};
use super::rights_tests::{world, World};
use super::*;
use crate::domain::ops::Actor;

/// A digest of `slug` waiting for `agent` (or in another `state`), keyed as the digest writer keys it.
#[nolog]
async fn digest(w: &World, agent: i64, slug: &str, state: &str) -> i64 {
    let extra = json!({ "hub": "h1", "hub_id": HUB_ID, "slug": slug, "key": format!("{HUB_ID}/{slug}"), "shown": [], "total": 1 });
    w.c.query_one(
        "INSERT INTO ot.mail (uid, org_id, sender, recipient_kind, recipient_agent_id, recipient_name, kind, notice, body, state, extra)
         VALUES ($1, $2, '@feed:96f6f426/build', 'agent', $3, 'x', 'feed', false, 'a digest', $4, jsonb_build_object('feed_digest', $5::jsonb)) RETURNING id",
        &[&crate::util::uid("m"), &w.org, &agent, &state, &extra],
    )
    .await
    .unwrap()
    .get(0)
}

#[nolog]
async fn kept(w: &World, mail: i64) -> bool {
    w.c.query_opt("SELECT 1 FROM ot.mail WHERE id = $1", &[&mail]).await.unwrap().is_some()
}

/// The agent's delivery rows of the feed in `state`.
#[nolog]
async fn rows(w: &World, agent: i64, feed: i64, state: &str) -> i64 {
    w.c.query_one("SELECT count(*) FROM ot.hub_feed_deliveries WHERE agent_id = $1 AND feed_id = $2 AND state = $3", &[&agent, &feed, &state]).await.unwrap().get(0)
}

/// `boss` subscribed to the feed too (quietly), so the org's subscription stays when `front` leaves.
#[nolog]
async fn boss_subscribed(w: &World, feed: i64) -> i64 {
    let boss = w.ids["boss"];
    w.grant("boss", "@extern").await;
    w.c.execute("INSERT INTO ot.hub_feed_agent_subs (org_id, feed_id, agent_id, wake, start) VALUES ($1, $2, $3, false, 0)", &[&w.org, &feed, &boss]).await.unwrap();
    boss
}

#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn an_unsubscribe_takes_the_agents_waiting_digest_and_rows_with_it() {
    let w = world(json!({ "org_inbox_multi_holder": true })).await;
    let (feed, rows_of_front) = outbox(&w).await;
    let (front, scout) = (w.ids["front"], w.ids["scout"]);
    let boss = boss_subscribed(&w, feed).await;
    // one of front's rows was taken already (its digest reached a turn)
    w.c.execute("UPDATE ot.hub_feed_deliveries SET state = 'taken' WHERE id = $1", &[&rows_of_front[0]]).await.unwrap();
    let waiting = digest(&w, front, "build", "pending").await;
    let reached = digest(&w, front, "build", "delivered").await;
    let other_feed = digest(&w, front, "shop", "pending").await;
    let other_agent = digest(&w, boss, "build", "pending").await;

    unsubscribe(&w.e, w.org, &Actor::Agent { id: front, name: "front".into() }, front, &build()).await.unwrap();

    assert!(!kept(&w, waiting).await, "the waiting digest of the feed left goes with the subscription");
    assert_eq!(rows(&w, front, feed, "pending").await, 0, "and its pending rows");
    assert!(kept(&w, reached).await, "a digest that reached a turn stays");
    assert_eq!(rows(&w, front, feed, "taken").await, 1, "a taken row stays");
    assert!(kept(&w, other_feed).await, "the agent's digest of another feed stays");
    assert!(kept(&w, other_agent).await, "another agent's digest of the same feed stays");
    assert_eq!(rows(&w, scout, feed, "pending").await, 1, "the org is still subscribed: the weak link's reply row stays");
    let marks: i64 = w.c.query_one("SELECT count(*) FROM ot.hub_feed_marks WHERE feed_id = $1 AND agent_id = $2", &[&feed, &front]).await.unwrap().get(0);
    assert_eq!(marks, 0, "the posts of the deleted digest stay unread for the agent");
}

/// The same through `end_subs`, by a lost holder's right (`end_lost`, K37): the path the intake, the digest pass
/// and every right check take.
#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_lost_right_takes_the_agents_waiting_digest_and_rows_with_it() {
    let w = world(json!({ "org_inbox_multi_holder": true })).await;
    let (feed, _) = outbox(&w).await;
    let front = w.ids["front"];
    let boss = boss_subscribed(&w, feed).await;
    let waiting = digest(&w, front, "build", "pending").await;
    let other_feed = digest(&w, front, "shop", "pending").await;
    let other_agent = digest(&w, boss, "build", "pending").await;

    end_lost(&w.c, w.org, front).await.unwrap();

    assert!(!kept(&w, waiting).await, "the waiting digest goes with the subscription");
    assert_eq!(rows(&w, front, feed, "pending").await, 0, "and its pending rows");
    assert!(kept(&w, other_feed).await, "the agent's digest of another feed stays");
    assert!(kept(&w, other_agent).await, "another agent's digest of the same feed stays");
}

#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn the_org_leaving_takes_the_weak_links_waiting_reply_digest() {
    let w = world(json!({ "org_inbox_multi_holder": true })).await;
    let (feed, _) = outbox(&w).await;
    let (front, scout) = (w.ids["front"], w.ids["scout"]);
    let boss = boss_subscribed(&w, feed).await;
    let reply = digest(&w, scout, "build", "pending").await;

    // another agent still subscribed: the org stays subscribed, and the weak link's reply digest stays
    unsubscribe(&w.e, w.org, &Actor::Agent { id: front, name: "front".into() }, front, &build()).await.unwrap();
    assert!(kept(&w, reply).await, "the org is still subscribed");
    assert_eq!(rows(&w, scout, feed, "pending").await, 1);

    // the last subscribed agent leaves: the org's subscription leaves, and the reply digest and row go with it
    unsubscribe(&w.e, w.org, &Actor::Agent { id: boss, name: "boss".into() }, boss, &build()).await.unwrap();
    // (the hub call after commit fails here, as no hub is connected; the row is `leaving`, or gone if it got through)
    let on: bool = w.c.query_one("SELECT EXISTS (SELECT 1 FROM ot.hub_feed_org_subs WHERE feed_id = $1 AND state = 'on')", &[&feed]).await.unwrap().get(0);
    assert!(!on, "the last agent gone ends the org's subscription");
    assert!(!kept(&w, reply).await, "no subscription of the org: the weak link's reply digest goes");
    assert_eq!(rows(&w, scout, feed, "pending").await, 0, "and its reply row");
}
