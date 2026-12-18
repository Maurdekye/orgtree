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

// ---------------------------------------------------------------- retire, dissolve, delete (design 6.2, K54)
//
// Design 6.2: "A retired agent's subscriptions end." The three operations end the subscriptions of the nodes that
// go, and what waits for those nodes goes for EVERY feed, not only the ones they were subscribed to: a weak link
// has reply rows and digests without a subscription. Run through the op itself, as the desktop, the tools and
// undo run it.

/// One op as the user runs it.
#[nolog]
async fn op(w: &World, req: serde_json::Value) {
    let h = w.e.orgs.by_id(w.org).expect("the fixture's org handle");
    crate::domain::ops::run(&w.e, &h, Actor::User, &req).await.unwrap();
}

/// Why the agent's newest subscription to the feed ended (None: it is live, or there is none).
#[nolog]
async fn ended_why(w: &World, agent: i64, feed: i64) -> Option<String> {
    w.c.query_opt("SELECT ended_why FROM ot.hub_feed_agent_subs WHERE agent_id = $1 AND feed_id = $2 ORDER BY id DESC LIMIT 1", &[&agent, &feed])
        .await
        .unwrap()
        .and_then(|r| r.get(0))
}

#[nolog]
async fn org_on(w: &World, feed: i64) -> bool {
    w.c.query_one("SELECT EXISTS (SELECT 1 FROM ot.hub_feed_org_subs WHERE feed_id = $1 AND state = 'on')", &[&feed]).await.unwrap().get(0)
}

/// A reply row for `agent` (as the intake makes one for a weak link's post), copied from the fixture's own.
#[nolog]
async fn reply_row(w: &World, agent: i64, feed: i64) {
    w.c.execute(
        "INSERT INTO ot.hub_feed_deliveries (org_id, agent_id, feed_id, post_row, why, wake)
         SELECT org_id, $1, feed_id, post_row, 'reply', true FROM ot.hub_feed_deliveries WHERE feed_id = $2 AND why = 'reply' LIMIT 1",
        &[&agent, &feed],
    )
    .await
    .unwrap();
}

#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn retiring_an_agent_ends_its_subscriptions_and_takes_what_waits_for_every_feed() {
    let w = world(json!({ "org_inbox_multi_holder": true })).await;
    let (feed, _) = outbox(&w).await;
    let (front, scout) = (w.ids["front"], w.ids["scout"]);
    let boss = boss_subscribed(&w, feed).await;
    let waiting = digest(&w, front, "build", "pending").await;
    let other_feed = digest(&w, front, "shop", "pending").await;
    let reached = digest(&w, front, "build", "delivered").await;
    let others = digest(&w, boss, "build", "pending").await;

    op(&w, json!({ "op": "retire", "node": "front" })).await;

    assert_eq!(ended_why(&w, front, feed).await.as_deref(), Some("retired"), "a retired agent's subscriptions end (design 6.2)");
    assert_eq!(rows(&w, front, feed, "pending").await, 0, "its pending rows go");
    assert!(!kept(&w, waiting).await, "its waiting digest goes");
    assert!(!kept(&w, other_feed).await, "for every feed: also a waiting digest of a feed it held no subscription to");
    assert!(kept(&w, reached).await, "a digest that reached a turn stays");
    assert!(kept(&w, others).await, "another agent's digest stays");
    assert!(org_on(&w, feed).await, "boss is still subscribed: the org stays");
    assert_eq!(rows(&w, scout, feed, "pending").await, 1, "and the weak link's reply row stays");
}

#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn retiring_the_last_subscriber_ends_the_orgs_subscription_and_the_weak_links_reply_digest() {
    let w = world(json!({ "org_inbox_multi_holder": true })).await;
    let (feed, _) = outbox(&w).await;
    let (front, scout) = (w.ids["front"], w.ids["scout"]);
    let reply = digest(&w, scout, "build", "pending").await;

    op(&w, json!({ "op": "retire", "node": "front" })).await;

    assert_eq!(ended_why(&w, front, feed).await.as_deref(), Some("retired"));
    // (the hub call after commit fails here, as no hub is connected: the row stays `leaving`)
    assert!(!org_on(&w, feed).await, "the last subscriber gone ends the org's subscription");
    assert!(!kept(&w, reply).await, "no subscription of the org: the weak link's reply digest goes");
    assert_eq!(rows(&w, scout, feed, "pending").await, 0, "and its reply row");
}

#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn dissolving_a_project_takes_its_members_reply_rows_and_digests() {
    let w = world(json!({ "org_inbox_multi_holder": true })).await;
    let (feed, _) = outbox(&w).await;
    let (worker, scout) = (w.ids["worker"], w.ids["scout"]);
    reply_row(&w, worker, feed).await;
    let waiting = digest(&w, worker, "build", "pending").await;

    op(&w, json!({ "op": "dissolve", "node": "pool" })).await;

    assert_eq!(rows(&w, worker, feed, "pending").await, 0, "a gone node's reply rows go, though it held no subscription");
    assert!(!kept(&w, waiting).await, "and its waiting digest");
    assert!(org_on(&w, feed).await, "front is still subscribed");
    assert_eq!(rows(&w, scout, feed, "pending").await, 1, "another weak link's reply row stays");
}

#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn deleting_an_agent_ends_its_subscriptions_and_its_rows() {
    let w = world(json!({ "org_inbox_multi_holder": true })).await;
    let (feed, _) = outbox(&w).await;
    let front = w.ids["front"];
    boss_subscribed(&w, feed).await;

    op(&w, json!({ "op": "delete", "node": "front" })).await;

    assert_eq!(ended_why(&w, front, feed).await.as_deref(), Some("retired"), "a deleted agent's subscriptions end");
    assert_eq!(rows(&w, front, feed, "pending").await, 0, "and its pending rows go");
    assert!(org_on(&w, feed).await, "boss is still subscribed");
}

/// Installs that ran 4.14.0-alpha.1 or alpha.2 retired agents without ending their subscriptions. The start-up
/// repair ends them, queues the org's leaving where no subscribed agent is left and takes what waits; it sends no
/// `unsubscribed` events (lead m04e854a00402) and a second run changes nothing.
#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn the_start_up_repair_ends_what_the_alphas_left_for_gone_nodes() {
    let w = world(json!({ "org_inbox_multi_holder": true })).await;
    let (feed, _) = outbox(&w).await;
    let (front, scout, worker) = (w.ids["front"], w.ids["scout"], w.ids["worker"]);
    reply_row(&w, worker, feed).await;
    let waiting = digest(&w, front, "build", "pending").await;
    let workers = digest(&w, worker, "build", "pending").await;
    let scouts = digest(&w, scout, "build", "pending").await;
    // what an alpha's retire left: the nodes archived, everything of feeds untouched
    w.c.execute("UPDATE ot.agents SET state = 'archived', archived_at = now() WHERE id = ANY($1)", &[&vec![front, worker]]).await.unwrap();

    repair_gone(&w.e, w.org).await.unwrap();

    assert_eq!(ended_why(&w, front, feed).await.as_deref(), Some("retired"), "a gone node's subscription ends");
    assert_eq!(rows(&w, front, feed, "pending").await, 0, "its rows go");
    assert!(!kept(&w, waiting).await, "its waiting digest goes");
    assert_eq!(rows(&w, worker, feed, "pending").await, 0, "a gone node's reply rows go too");
    assert!(!kept(&w, workers).await);
    assert!(!org_on(&w, feed).await, "no subscribed agent left: the org's subscription leaves");
    assert!(!kept(&w, scouts).await, "and with it a live weak link's waiting reply digest");

    repair_gone(&w.e, w.org).await.unwrap();
    assert_eq!(ended_why(&w, front, feed).await.as_deref(), Some("retired"), "a second run changes nothing");
}

// ---------------------------------------------------------------- an org subscription left with nobody (lead me31306fc9d89)
//
// Two last subscribers ending at the same moment each see the other still live, so neither marks the org's
// subscription `leaving`: it stays `on` with no subscribed agent. The drain and the start-up repair close it under the
// org subscription's row lock. The stuck state is built here with plain rows; no race is needed.

/// A fake hub whose delivery has nothing new, so a drain at the base runs to its end and the test fails on its own
/// assertion (lead m6b6ae1b17ee6), not on a missing hub.
#[nolog]
async fn quiet_hub(w: &World) -> crate::net::feeds::fake_hub::FakeHub {
    use crate::net::feeds::fake_hub;
    let hub = fake_hub::start(std::sync::Arc::new(|method: &str, path: &str, _body: &serde_json::Value| {
        if method == "POST" && path == "/api/feeds/delivery" {
            return (200, json!({ "changes": [], "cursor": "M1", "more": false }));
        }
        (404, json!({ "code": "feed_not_found", "detail": "no route" }))
    }))
    .await;
    fake_hub::connect(&w.e, w.org, "h1", &hub.url, "us.9");
    hub
}

/// `outbox`'s feed with front's subscription ended as such a race leaves it: the org's row still `on`.
#[nolog]
async fn stuck(w: &World) -> i64 {
    let (feed, _) = outbox(w).await;
    w.c.execute("UPDATE ot.hub_feed_agent_subs SET ended_at = now(), ended_why = 'unsubscribed' WHERE feed_id = $1", &[&feed]).await.unwrap();
    feed
}

#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_drain_ends_an_org_subscription_no_agent_holds() {
    let w = world(json!({ "org_inbox_multi_holder": true })).await;
    let feed = stuck(&w).await;
    let scout = w.ids["scout"];
    let reply = digest(&w, scout, "build", "pending").await;
    let _hub = quiet_hub(&w).await;

    crate::domain::hub_feed_intake::drain(&w.e, w.org, feed).await.unwrap();

    assert!(!org_on(&w, feed).await, "nobody subscribed: the org's subscription leaves");
    assert!(!kept(&w, reply).await, "and what waits goes with it (K54): the weak link's reply digest");
    assert_eq!(rows(&w, scout, feed, "pending").await, 0, "and its reply row");
}

#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_drain_leaves_an_org_subscription_an_agent_holds() {
    let w = world(json!({ "org_inbox_multi_holder": true })).await;
    let (feed, _) = outbox(&w).await;
    let scout = w.ids["scout"];
    let _hub = quiet_hub(&w).await;
    crate::domain::hub_feed_intake::drain(&w.e, w.org, feed).await.unwrap();
    assert!(org_on(&w, feed).await, "an agent holds a subscription: the org's stays");
    assert_eq!(rows(&w, scout, feed, "pending").await, 1);
}

#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn the_start_up_repair_ends_an_org_subscription_no_agent_holds() {
    let w = world(json!({ "org_inbox_multi_holder": true })).await;
    let feed = stuck(&w).await;
    let scout = w.ids["scout"];
    let reply = digest(&w, scout, "build", "pending").await;

    repair_gone(&w.e, w.org).await.unwrap();

    assert!(!org_on(&w, feed).await, "nobody subscribed: the org's subscription leaves");
    assert!(!kept(&w, reply).await, "and the weak link's reply digest goes");
}
