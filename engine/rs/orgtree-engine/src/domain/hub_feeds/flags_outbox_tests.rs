//! The digest pass's inputs under the subscription flags (K55; interface 8.3, 8.4): held rows are not due until a row
//! that isn't held arrives, and then come with it (`through_row`, `count`, `wakes`, `references_only`); `lock_due`
//! locks exactly the due rows by ascending id and returns that set; a loaded row says why it is a reference, whether
//! it was held and whether its post was read, and `may_receive` refuses a read post; `unread_behind` counts what
//! `read` calls `more_unread`. Same isolated `orginbox_queue_fixture` database as the other feed tests; run them one
//! at a time: `cargo test -p orgtree-engine --bin orgtree-engine -- --ignored --test-threads=1 domain::hub_feeds`.
use serde_json::json;

use super::rights_tests::{world, World};
use super::*;

const HUB_ID: &str = "96f6f4261c2b4a5d9e8f0123456789ab";

/// Feed `slug` on hub `h1`, the org subscribed; `front` (holder) subscribed with its own `references_only`.
#[nolog]
async fn feed(w: &World, slug: &str, references_only: bool) -> (i64, FeedRef) {
    let f: i64 = w
        .c
        .query_one("INSERT INTO ot.hub_feeds (org_id, hub, hub_id, slug) VALUES ($1, 'h1', $2, $3) RETURNING id", &[&w.org, &HUB_ID, &slug])
        .await
        .unwrap()
        .get(0);
    w.c.execute("INSERT INTO ot.hub_feed_org_subs (feed_id, org_id, state, start) VALUES ($1, $2, 'on', 0)", &[&f, &w.org]).await.unwrap();
    w.c.execute(
        "INSERT INTO ot.hub_feed_agent_subs (org_id, feed_id, agent_id, wake, start, references_only) VALUES ($1, $2, $3, false, 0, $4)",
        &[&w.org, &f, &w.ids["front"], &references_only],
    )
    .await
    .unwrap();
    (f, FeedRef { hub: "h1".into(), hub_id: HUB_ID.into(), slug: slug.into() })
}

/// Post `seq` of the feed and front's row for it; returns the row id.
#[nolog]
async fn row(w: &World, f: i64, seq: i64, held: bool, wake: bool, mention: bool) -> i64 {
    let post: i64 = w
        .c
        .query_one(
            "INSERT INTO ot.hub_feed_posts (feed_id, seq, post_id, from_addr, at, body, ours)
             VALUES ($1, $2::bigint, 'p' || $2::bigint::text, 'bob.1', '2026-12-18T10:00:00Z'::timestamptz + make_interval(mins => $2::bigint::int), 'post ' || $2::bigint::text, false)
             RETURNING id",
            &[&f, &seq],
        )
        .await
        .unwrap()
        .get(0);
    w.c.execute("UPDATE ot.hub_feeds SET head = greatest(coalesce(head, 0), $2) WHERE id = $1", &[&f, &seq]).await.unwrap();
    w.c.query_one(
        "INSERT INTO ot.hub_feed_deliveries (org_id, agent_id, feed_id, post_row, why, wake, held, ref_mention) VALUES ($1, $2, $3, $4, 'post', $5, $6, $7) RETURNING id",
        &[&w.org, &w.ids["front"], &f, &post, &wake, &held, &mention],
    )
    .await
    .unwrap()
    .get(0)
}

#[nolog]
async fn due(w: &mut World) -> (Vec<i64>, Vec<(String, i64, u64, bool, bool)>) {
    let agents = pending_agents(&w.c, w.org, None, 50).await.unwrap();
    let front = w.ids["front"];
    let tx = w.c.transaction().await.unwrap();
    let feeds = pending_feeds(&tx, w.org, front).await.unwrap();
    tx.rollback().await.unwrap();
    (agents, feeds.into_iter().map(|p| (p.feed.slug, p.through_row, p.count, p.wakes, p.references_only)).collect())
}

#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn held_rows_are_not_due_and_come_with_the_next_row() {
    let mut w = world(json!({ "org_inbox_multi_holder": true })).await;
    w.grant("front", "@extern").await;
    let (f, _) = feed(&w, "build", true).await;
    row(&w, f, 1, true, false, false).await;
    row(&w, f, 2, true, false, false).await;
    assert_eq!(due(&mut w).await, (vec![], vec![]), "only held rows: the agent and the feed are not due");

    let d3 = row(&w, f, 3, false, true, true).await;
    let front = w.ids["front"];
    assert_eq!(
        due(&mut w).await,
        (vec![front], vec![("build".into(), d3, 3, true, true)]),
        "a reference makes the feed due: through it, every pending row at or below counted, wakes from the rows not held"
    );
    let d4 = row(&w, f, 4, true, false, false).await;
    assert_eq!(due(&mut w).await.1, vec![("build".into(), d3, 3, true, true)], "a held row above it changes nothing");

    // references_only is the effective value: own OR the org's
    w.c.execute("UPDATE ot.hub_feed_agent_subs SET references_only = false WHERE feed_id = $1", &[&f]).await.unwrap();
    w.c.execute("UPDATE ot.hub_feeds SET org_references_only = true WHERE id = $1", &[&f]).await.unwrap();
    assert_eq!(due(&mut w).await.1, vec![("build".into(), d3, 3, true, true)], "the org's value");
    w.c.execute("UPDATE ot.hub_feeds SET org_references_only = false WHERE id = $1", &[&f]).await.unwrap();
    assert_eq!(due(&mut w).await.1, vec![("build".into(), d3, 3, true, false)], "neither");
    let _ = d4;
}

#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn lock_due_locks_exactly_the_due_rows_and_returns_their_set() {
    let mut w = world(json!({ "org_inbox_multi_holder": true })).await;
    w.grant("front", "@extern").await;
    let (f, _) = feed(&w, "build", true).await;
    let (g, _) = feed(&w, "ops", true).await;
    let d1 = row(&w, f, 1, true, false, false).await;
    let d2 = row(&w, f, 2, false, true, true).await;
    let d3 = row(&w, f, 3, true, false, false).await;
    let d5 = row(&w, g, 1, true, false, false).await;
    let front = w.ids["front"];
    let other = w.e.db.get().await.unwrap();
    let tx = w.c.transaction().await.unwrap();
    let set = lock_due(&tx, w.org, front).await.unwrap();
    assert_eq!(
        set.iter().map(|p| (p.feed.slug.clone(), p.through_row, p.references_only)).collect::<Vec<_>>(),
        vec![("build".to_string(), d2, true)],
        "the due set: build up to its reference; ops has only a held row"
    );
    let locked = |id: i64| {
        let other = &other;
        async move { other.query_opt("SELECT id FROM ot.hub_feed_deliveries WHERE id = $1 FOR UPDATE NOWAIT", &[&id]).await.is_err() }
    };
    assert_eq!((locked(d1).await, locked(d2).await, locked(d3).await, locked(d5).await), (true, true, false, false), "rows at or below through_row, held included; nothing else");
    tx.rollback().await.unwrap();
}

#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_loaded_row_says_why_whether_held_and_whether_read() {
    let mut w = world(json!({ "org_inbox_multi_holder": true })).await;
    w.grant("front", "@extern").await;
    let (f, fr) = feed(&w, "build", true).await;
    let d1 = row(&w, f, 1, true, false, false).await;
    let d2 = row(&w, f, 2, false, true, true).await;
    w.c.execute("UPDATE ot.hub_feed_deliveries SET ref_reply_to = 'p0' WHERE id = $1", &[&d2]).await.unwrap();
    // front read post 1 meanwhile (in Hubchat or by a read)
    w.c.execute("INSERT INTO ot.hub_feed_marks (feed_id, agent_id, lo, hi) VALUES ($1, $2, 1, 1)", &[&f, &w.ids["front"]]).await.unwrap();
    let front = w.ids["front"];
    let tx = w.c.transaction().await.unwrap();
    let rows = pending_for_feed(&tx, w.org, front, &fr, d2, 32).await.unwrap();
    assert_eq!(
        rows.iter().map(|d| (d.id, d.held, d.reference.clone(), d.post.read)).collect::<Vec<_>>(),
        vec![(d2, false, Some(Reference { mention: true, reply_to: Some("p0".into()) }), false), (d1, true, None, true)],
        "newest first; the reference and the held flag from the row, read from the agent's marks"
    );
    let right = Some(Right::Holder);
    assert!(may_receive(&tx, w.org, front, right, &rows[0]).await.unwrap(), "the unread reference is received");
    assert!(!may_receive(&tx, w.org, front, right, &rows[1]).await.unwrap(), "a post the agent read meanwhile is not (point 5)");
    tx.rollback().await.unwrap();
}

#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn unread_behind_counts_what_read_calls_more_unread() {
    let w = world(json!({ "org_inbox_multi_holder": true })).await;
    w.grant("front", "@extern").await;
    let (f, fr) = feed(&w, "build", true).await;
    for s in 1..=6 {
        row(&w, f, s, true, false, false).await;
    }
    let front = w.ids["front"];
    assert!(matches!(unread_behind(&w.c, w.org, front, &fr, 5).await.unwrap(), Unread::Unavailable(_)), "no coverage: not known, nothing fetched");
    w.c.execute("INSERT INTO ot.hub_feed_marks (feed_id, agent_id, lo, hi) VALUES ($1, $2, 2, 2)", &[&f, &front]).await.unwrap();
    w.c.execute(
        "INSERT INTO ot.hub_feed_coverage (feed_id, lo, hi, below_more, scope_gen) SELECT $1, 1, 6, 0, scope_gen FROM ot.hub_feeds WHERE id = $1",
        &[&f],
    )
    .await
    .unwrap();
    assert_eq!(unread_behind(&w.c, w.org, front, &fr, 5).await.unwrap(), Unread::Exact(3), "posts 1, 3 and 4 are unread below post 5");
    w.c.execute("UPDATE ot.hub_feed_coverage SET lo = 3, below_more = 2 WHERE feed_id = $1", &[&f]).await.unwrap();
    assert!(matches!(unread_behind(&w.c, w.org, front, &fr, 5).await.unwrap(), Unread::Unavailable(_)), "the store doesn't reach the bottom and the agent hasn't read below it");
}
