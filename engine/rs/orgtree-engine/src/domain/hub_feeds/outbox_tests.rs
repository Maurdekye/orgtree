//! The delivery outbox (interface section 3): the rows intake writes and the digests (C2) take, the recheck at
//! delivery, the read marks a shown digest makes and what retirement ends. Same isolated `orginbox_queue_fixture`
//! database as `orginbox::queue_tests`; run them one at a time:
//! `cargo test -p orgtree-engine --bin orgtree-engine -- --ignored --test-threads=1 domain::hub_feeds::outbox_tests`.
use serde_json::json;

use super::rights_tests::{world, World};
use super::*;

pub(super) const HUB_ID: &str = "96f6f4261c2b4a5d9e8f0123456789ab";

/// Feed `build` on hub `h1` with posts 1 to 3 (3 is the org's own, written by `boss`); the org subscribed; `front`
/// (a holder) subscribed wakefully from 0 with pending rows for all three (the own post quietly); `scout` (a weak
/// link) with a pending reply row for post 2. Returns the feed's row id and its delivery row ids, oldest first.
#[nolog]
pub(super) async fn outbox(w: &World) -> (i64, Vec<i64>) {
    w.grant("front", "@extern").await;
    w.grant("scout", "@extern-weak").await;
    let feed: i64 = w
        .c
        .query_one("INSERT INTO ot.hub_feeds (org_id, hub, hub_id, slug, name) VALUES ($1, 'h1', $2, 'build', 'Build news') RETURNING id", &[&w.org, &HUB_ID])
        .await
        .unwrap()
        .get(0);
    w.c.execute("INSERT INTO ot.hub_feed_org_subs (feed_id, org_id, state, start) VALUES ($1, $2, 'on', 0)", &[&feed, &w.org]).await.unwrap();
    w.c.execute("INSERT INTO ot.hub_feed_agent_subs (org_id, feed_id, agent_id, wake, start) VALUES ($1, $2, $3, true, 0)", &[&w.org, &feed, &w.ids["front"]])
        .await
        .unwrap();
    let mut rows = Vec::new();
    for (seq, from, ours, files, reactions) in [
        (1i64, "@net:bob.1", false, json!([{ "id": "f1", "name": "log.txt", "bytes": 12, "mime": "text/plain", "sha256": "ab" }]), json!([])),
        (2, "@net:bob.1", false, json!([]), json!([{ "emoji": "👍", "count": 2, "actors": ["@net:ann.2"] }])),
        (3, "@net:us.9", true, json!([]), json!([])),
    ] {
        let post: i64 = w
            .c
            .query_one(
                "INSERT INTO ot.hub_feed_posts (feed_id, seq, post_id, from_addr, at, body, files, reactions, ours)
                 VALUES ($1, $2::bigint, 'p' || $2::bigint::text, $3, '2026-12-17T10:00:00Z'::timestamptz + make_interval(mins => $2::bigint::int), 'post ' || $2::bigint::text, $4, $5, $6)
                 RETURNING id",
                &[&feed, &seq, &from, &files, &reactions, &ours],
            )
            .await
            .unwrap()
            .get(0);
        let id: i64 = w
            .c
            .query_one(
                "INSERT INTO ot.hub_feed_deliveries (org_id, agent_id, feed_id, post_row, why, wake) VALUES ($1, $2, $3, $4, 'post', $5) RETURNING id",
                &[&w.org, &w.ids["front"], &feed, &post, &!ours],
            )
            .await
            .unwrap()
            .get(0);
        rows.push(id);
        if seq == 2 {
            w.c.execute(
                "INSERT INTO ot.hub_feed_deliveries (org_id, agent_id, feed_id, post_row, why, wake) VALUES ($1, $2, $3, $4, 'reply', true)",
                &[&w.org, &w.ids["scout"], &feed, &post],
            )
            .await
            .unwrap();
        }
    }
    w.c.execute(
        "INSERT INTO ot.hub_feed_sent (org_id, feed_id, hub, slug, agent_id, agent_name, op, state, post_id, seq) VALUES ($1, $2, 'h1', 'build', $3, 'boss', 'op-3', 'sent', 'p3', 3)",
        &[&w.org, &feed, &w.ids["boss"]],
    )
    .await
    .unwrap();
    (feed, rows)
}

#[nolog]
pub(super) fn build() -> FeedRef {
    FeedRef { hub: "h1".into(), hub_id: HUB_ID.into(), slug: "build".into() }
}

#[nolog]
async fn marks(w: &World, feed: i64, agent: &str) -> Vec<(i64, i64)> {
    w.c.query("SELECT lo, hi FROM ot.hub_feed_marks WHERE feed_id = $1 AND agent_id = $2 ORDER BY lo", &[&feed, &w.ids[agent]])
        .await
        .unwrap()
        .iter()
        .map(|r| (r.get(0), r.get(1)))
        .collect()
}

#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn pending_rows_are_paged_by_agent_and_read_newest_first() {
    let mut w = world(json!({ "org_inbox_multi_holder": true })).await;
    let (_, rows) = outbox(&w).await;
    let (front, scout) = (w.ids["front"], w.ids["scout"]);
    assert_eq!(pending_agents(&w.c, w.org, None, 10).await.unwrap(), vec![front, scout]);
    assert_eq!(pending_agents(&w.c, w.org, None, 1).await.unwrap(), vec![front], "paged by agent id");
    assert_eq!(pending_agents(&w.c, w.org, Some(front), 10).await.unwrap(), vec![scout]);

    let tx = w.c.transaction().await.unwrap();
    let pf = pending_feeds(&tx, w.org, front).await.unwrap();
    assert_eq!(pf.len(), 1);
    assert_eq!(pf[0].feed, build());
    assert_eq!(pf[0].feed_name.as_deref(), Some("Build news"));
    assert_eq!((pf[0].count, pf[0].through_row, pf[0].wakes), (3, rows[2], true));

    let newest = pending_for_feed(&tx, w.org, front, &build(), pf[0].through_row, 2).await.unwrap();
    assert_eq!(newest.iter().map(|d| d.post.seq).collect::<Vec<_>>(), vec![3, 2], "newest first, at most the limit");
    let own = &newest[0];
    assert_eq!((own.why, own.wake, own.post.ours, own.post.agent.as_deref()), (Why::Post, false, true, Some("boss")), "the org's own post, quietly, with its writer");
    assert_eq!(newest[1].post.reactions, vec![Reaction { emoji: "👍".into(), count: 2, actors: vec!["@net:ann.2".into()] }]);
    assert!(!newest[1].post.read && !newest[1].post.removed && newest[1].post.agent.is_none());
    let upto = pending_for_feed(&tx, w.org, front, &build(), rows[0], 10).await.unwrap();
    assert_eq!(upto.len(), 1, "nothing past through_row");
    assert_eq!(upto[0].post.files, vec![FeedFile { id: "f1".into(), name: "log.txt".into(), bytes: 12, mime: "text/plain".into(), sha256: "ab".into() }]);
    assert_eq!(upto[0].post.body, "post 1");
    assert_eq!(upto[0].feed, build());

    // taking up to the second row leaves the third pending
    // front has read post 1 meanwhile (its marks): take_feed says so for that row
    tx.execute("INSERT INTO ot.hub_feed_marks (feed_id, agent_id, lo, hi) SELECT feed_id, $2, 1, 1 FROM ot.hub_feed_deliveries WHERE id = $1", &[&rows[0], &front]).await.unwrap();
    assert_eq!(
        take_feed(&tx, w.org, front, &build(), rows[1]).await.unwrap(),
        vec![Taken { id: rows[0], wake: true, read: true }, Taken { id: rows[1], wake: true, read: false }],
        "what it took, by id, and whether each post was read"
    );
    let pf = pending_feeds(&tx, w.org, front).await.unwrap();
    assert_eq!((pf[0].count, pf[0].wakes), (1, false), "only the quiet own post is left");
    let scout_rows = pending_feeds(&tx, w.org, scout).await.unwrap();
    assert_eq!(scout_rows.len(), 1, "another agent's rows are untouched");
    assert_eq!(pending_for_feed(&tx, w.org, scout, &build(), scout_rows[0].through_row, 10).await.unwrap()[0].why, Why::Reply);
    tx.commit().await.unwrap();
}

/// The recheck as the digest pass makes it: the agent's right read once, then the row's feed part.
#[nolog]
async fn recheck(w: &World, agent: i64, d: &Delivery) -> bool {
    let right = match standing(&w.e, &w.c, w.org, agent).await.unwrap() {
        Standing::Gated => return false,
        Standing::Has(r) => r,
    };
    may_receive(&w.c, w.org, agent, right, d).await.unwrap()
}

#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn the_recheck_at_delivery_follows_the_right_and_the_subscriptions() {
    let mut w = world(json!({ "org_inbox_multi_holder": true })).await;
    let (feed, _) = outbox(&w).await;
    let (front, scout) = (w.ids["front"], w.ids["scout"]);
    let tx = w.c.transaction().await.unwrap();
    let pf = pending_feeds(&tx, w.org, front).await.unwrap();
    let post = pending_for_feed(&tx, w.org, front, &build(), pf[0].through_row, 1).await.unwrap().remove(0);
    let pf = pending_feeds(&tx, w.org, scout).await.unwrap();
    let reply = pending_for_feed(&tx, w.org, scout, &build(), pf[0].through_row, 1).await.unwrap().remove(0);
    tx.commit().await.unwrap();
    assert!(recheck(&w, front, &post).await, "a subscribed holder");
    assert!(recheck(&w, scout, &reply).await, "a weak link's reply while the org is subscribed");

    // the org's subscription ends: the reply stops, the agent's own subscription still carries its post
    w.c.execute("UPDATE ot.hub_feed_org_subs SET state = 'leaving' WHERE feed_id = $1", &[&feed]).await.unwrap();
    assert!(!recheck(&w, scout, &reply).await, "no reply once the org is unsubscribed");
    w.c.execute("UPDATE ot.hub_feed_org_subs SET state = 'on' WHERE feed_id = $1", &[&feed]).await.unwrap();

    // the weak link loses its right
    w.c.execute("UPDATE ot.audiences SET revoked_at = now() WHERE org_id = $1 AND grantee = 'scout'", &[&w.org]).await.unwrap();
    assert!(!recheck(&w, scout, &reply).await, "no right, no reply");

    // the org mailbox closes (the org's own gate): nothing is delivered, and nothing ends (K37)
    w.c.execute("UPDATE ot.orgs SET killswitch = '{}'::jsonb WHERE id = $1", &[&w.org]).await.unwrap();
    assert!(!recheck(&w, front, &post).await, "kill switch");
    assert_eq!(standing_ending(&w.e, w.org, front).await.unwrap(), Standing::Gated);
    let why: Option<String> = w.c.query_one("SELECT ended_why FROM ot.hub_feed_agent_subs WHERE agent_id = $1", &[&front]).await.unwrap().get(0);
    assert!(why.is_none(), "a gate ends no subscription");
    w.c.execute("UPDATE ot.orgs SET killswitch = NULL WHERE id = $1", &[&w.org]).await.unwrap();
    assert!(recheck(&w, front, &post).await, "the gate open again, the subscription carries again");

    // the agent's subscription ends
    w.c.execute("UPDATE ot.hub_feed_agent_subs SET ended_at = now(), ended_why = 'unsubscribed' WHERE agent_id = $1", &[&front]).await.unwrap();
    assert!(!recheck(&w, front, &post).await, "unsubscribed");
    w.c.execute("UPDATE ot.hub_feed_agent_subs SET ended_at = NULL, ended_why = NULL WHERE agent_id = $1", &[&front]).await.unwrap();

    // K37: the holder becomes a weak link: a weak link cannot hold a subscription (design 6.3), so it carries nothing
    // and is ended, "right lost", by `standing_ending` (the digest pass and the intake call it after their commit);
    // a right that comes back restores nothing
    w.c.execute("UPDATE ot.audiences SET revoked_at = now() WHERE org_id = $1 AND grantee = 'front'", &[&w.org]).await.unwrap();
    w.grant("front", "@extern-weak").await;
    assert!(!recheck(&w, front, &post).await, "a weak link's subscription carries nothing");
    standing_ending(&w.e, w.org, front).await.unwrap();
    let why: Option<String> = w.c.query_one("SELECT ended_why FROM ot.hub_feed_agent_subs WHERE agent_id = $1", &[&front]).await.unwrap().get(0);
    assert_eq!(why.as_deref(), Some("right lost"));
    w.grant("front", "@extern").await;
    assert!(!recheck(&w, front, &post).await, "the right is back; the subscription is not");
}

#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn the_recheck_reads_a_changed_app_wide_default() {
    // lead ma42e6919583d answer: the recheck must agree with `right()` when only the app-wide default changes
    let w = world(json!({})).await;
    let mut c = w.e.db.get().await.unwrap();
    w.e.settings.merge(&mut c, json!({ "defaults": { "org_inbox_multi_holder": true } })).await.unwrap();
    drop(c);
    let (_, _) = outbox(&w).await;
    // a newer primary grant beside front: with several holders allowed both hold the mailbox
    w.grant("plain", "@extern").await;
    let front = w.ids["front"];
    let post = {
        let mut c = w.e.db.get().await.unwrap();
        let tx = c.transaction().await.unwrap();
        let pf = pending_feeds(&tx, w.org, front).await.unwrap();
        let d = pending_for_feed(&tx, w.org, front, &build(), pf[0].through_row, 1).await.unwrap().remove(0);
        tx.commit().await.unwrap();
        d
    };
    assert_eq!(right(&w.e, w.org, front).await.unwrap(), Some(Right::Holder));
    assert!(recheck(&w, front, &post).await);
    // only the app-wide default changes: the newest grant alone holds the mailbox, and front has no right left
    let mut c = w.e.db.get().await.unwrap();
    w.e.settings.merge(&mut c, json!({ "defaults": { "org_inbox_multi_holder": false } })).await.unwrap();
    drop(c);
    assert_eq!(right(&w.e, w.org, front).await.unwrap(), None);
    assert!(!recheck(&w, front, &post).await, "the recheck agrees with right()");
}

#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_shown_digest_marks_exactly_its_posts_read() {
    let mut w = world(json!({ "org_inbox_multi_holder": true })).await;
    let (feed, _) = outbox(&w).await;
    let front = w.ids["front"];
    let tx = w.c.transaction().await.unwrap();
    mark_delivered(&tx, w.org, front, &build(), &["p1".into(), "p3".into(), "nope".into()]).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(marks(&w, feed, "front").await, vec![(1, 1), (3, 3)], "no hole is bridged; an unknown id marks nothing");
    let tx = w.c.transaction().await.unwrap();
    mark_delivered(&tx, w.org, front, &build(), &["p2".into()]).await.unwrap();
    mark_delivered(&tx, w.org, front, &build(), &["p2".into()]).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(marks(&w, feed, "front").await, vec![(1, 3)], "runs merge, and marking twice changes nothing");
    assert_eq!(marks(&w, feed, "scout").await, vec![], "another agent's marks are its own");
}

#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn retirement_ends_the_subscriptions_and_the_last_one_queues_the_org_leaving() {
    let mut w = world(json!({ "org_inbox_multi_holder": true })).await;
    let (feed, _) = outbox(&w).await;
    let (front, boss) = (w.ids["front"], w.ids["boss"]);
    w.c.execute("INSERT INTO ot.hub_feed_agent_subs (org_id, feed_id, agent_id, wake, start) VALUES ($1, $2, $3, false, 2)", &[&w.org, &feed, &boss]).await.unwrap();
    let tx = w.c.transaction().await.unwrap();
    assert_eq!(nodes_gone(&tx, w.org, &[front]).await.unwrap().ended, vec![(front, build())]);
    tx.commit().await.unwrap();
    let state: String = w.c.query_one("SELECT state FROM ot.hub_feed_org_subs WHERE feed_id = $1", &[&feed]).await.unwrap().get(0);
    assert_eq!(state, "on", "boss is still subscribed");
    let why: Option<String> = w.c.query_one("SELECT ended_why FROM ot.hub_feed_agent_subs WHERE agent_id = $1", &[&front]).await.unwrap().get(0);
    assert_eq!(why.as_deref(), Some("retired"));
    let pending: i64 = w.c.query_one("SELECT count(*) FROM ot.hub_feed_deliveries WHERE agent_id = $1 AND state = 'pending'", &[&front]).await.unwrap().get(0);
    assert_eq!(pending, 0, "the rows go with the subscription (K54): nothing queued before alerts after");

    let tx = w.c.transaction().await.unwrap();
    assert_eq!(nodes_gone(&tx, w.org, &[boss, front]).await.unwrap().ended, vec![(boss, build())], "what already ended is not ended again");
    tx.commit().await.unwrap();
    let state: String = w.c.query_one("SELECT state FROM ot.hub_feed_org_subs WHERE feed_id = $1", &[&feed]).await.unwrap().get(0);
    assert_eq!(state, "leaving", "the last agent gone queues the org's unsubscribe");
}
