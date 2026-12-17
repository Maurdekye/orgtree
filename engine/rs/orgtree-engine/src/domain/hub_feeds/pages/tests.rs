//! The store's coverage (interface section 6; lead Q1): which sequence ranges of a feed the org's store holds
//! completely, filled by ordinary hub reads at the hub's cap, at most 8 pages per call, the continuation kept.
//! `merge` is pure; `fill` runs against the scripted fake hub and the isolated `orginbox_queue_fixture` database:
//! `cargo test -p orgtree-engine --bin orgtree-engine -- --ignored --test-threads=1 domain::hub_feeds::pages`.
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};

use super::*;
use crate::domain::hub_feeds::Unread;

#[nolog]
fn r(lo: i64, hi: i64, below: Option<&str>, more: Option<i64>) -> Range {
    Range { lo, hi, below: below.map(str::to_string), more }
}

#[test]
#[nolog]
fn ranges_merge_when_they_touch_and_keep_the_lowest_continuation() {
    // apart: both stay, ordered
    assert_eq!(merge(&[r(10, 20, Some("B10"), Some(9))], r(1, 5, None, Some(0))), vec![r(1, 5, None, Some(0)), r(10, 20, Some("B10"), Some(9))]);
    // adjacent below: one range with the lower one's continuation and count
    assert_eq!(merge(&[r(10, 20, Some("B10"), Some(9))], r(4, 9, Some("B4"), Some(3))), vec![r(4, 20, Some("B4"), Some(3))]);
    // overlapping above keeps the existing bottom
    assert_eq!(merge(&[r(10, 20, Some("B10"), Some(9))], r(15, 30, Some("B15"), Some(14))), vec![r(10, 30, Some("B10"), Some(9))]);
    // bridging two: all three become one
    assert_eq!(
        merge(&[r(1, 3, None, Some(0)), r(10, 20, Some("B10"), Some(9))], r(4, 9, Some("B4"), Some(3))),
        vec![r(1, 20, None, Some(0))]
    );
    // the same bottom: the newer word wins
    assert_eq!(merge(&[r(10, 20, Some("B10"), Some(9))], r(10, 25, Some("B10b"), Some(8))), vec![r(10, 25, Some("B10b"), Some(8))]);
}

#[nolog]
fn wpost(seq: u64) -> Value {
    json!({ "id": format!("p{seq}"), "seq": seq.to_string(), "from": "bob.1", "at": "2026-12-17T10:00:00Z", "body": format!("post {seq}") })
}

#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn fill_walks_older_pages_until_it_covers_what_is_needed() {
    let w = crate::domain::hub_feeds::rights_tests::world(json!({ "org_inbox_multi_holder": true })).await;
    let f: i64 = w
        .c
        .query_one(
            "INSERT INTO ot.hub_feeds (org_id, hub, hub_id, slug) VALUES ($1, 'h1', $2, 'build') RETURNING id",
            &[&w.org, &crate::net::feeds::fake_hub::HUB_ID],
        )
        .await
        .unwrap()
        .get(0);
    // a stored post 6 that the hub no longer shows
    w.c.execute(
        "INSERT INTO ot.hub_feed_posts (feed_id, seq, post_id, from_addr, at, ours) VALUES ($1, 6, 'p6', 'bob.1', now(), false)",
        &[&f],
    )
    .await
    .unwrap();
    // posts 1..10, 6 invisible; pages of 3 from the newest
    let pages: Arc<Mutex<VecDeque<Value>>> = Arc::new(Mutex::new(VecDeque::from(vec![
        json!({ "posts": [wpost(8), wpost(9), wpost(10)], "more": "6", "more_unread": "0", "before_cursor": "B8" }),
        json!({ "posts": [wpost(4), wpost(5), wpost(7)], "more": "3", "more_unread": "0", "before_cursor": "B4" }),
        json!({ "posts": [wpost(1), wpost(2), wpost(3)], "more": "0", "more_unread": "0" }),
    ])));
    let p2 = pages.clone();
    let hub = crate::net::feeds::fake_hub::start(Arc::new(move |method: &str, path: &str, _b: &Value| match (method, path) {
        ("POST", "/api/feeds/read") => (200, p2.lock().unwrap().pop_front().unwrap_or(json!({ "posts": [], "more": "0", "more_unread": "0" }))),
        _ => (404, json!({ "code": "feed_not_found", "detail": "no route" })),
    }))
    .await;
    crate::net::feeds::fake_hub::connect(&w.e, w.org, "h1", &hub.url, "us.9");
    let h = crate::net::feeds::hub(&w.e, w.org, "h1").await.unwrap();

    // what a read at the top needs: one page
    let c = fill(&w.e, w.org, &h, f, "build", 10, 8, 3, false).await.unwrap();
    assert_eq!(c, Cover { lo: 8, bottom: false, more: Some(6) });
    // down to post 2: two more pages, the last one reaching the bottom
    let c = fill(&w.e, w.org, &h, f, "build", 10, 2, 3, false).await.unwrap();
    assert_eq!(c, Cover { lo: 1, bottom: true, more: Some(0) });
    let ranges: Vec<(i64, i64)> = w
        .c
        .query("SELECT lo, hi FROM ot.hub_feed_coverage WHERE feed_id = $1 ORDER BY lo", &[&f])
        .await
        .unwrap()
        .iter()
        .map(|r| (r.get(0), r.get(1)))
        .collect();
    assert_eq!(ranges, vec![(1, 10)], "one merged range");
    let asked: Vec<Value> = hub.asked.lock().unwrap().iter().map(|a| a.2.clone()).collect();
    assert_eq!(asked.len(), 3);
    assert_eq!((asked[0].get("cursor"), asked[1]["cursor"].clone(), asked[2]["cursor"].clone()), (None, json!("B8"), json!("B4")));
    assert!(asked.iter().all(|a| a["limit"] == json!(3) && a["unread_only"] == json!(false)), "ordinary reads at the cap");
    let hidden: bool = w.c.query_one("SELECT hidden FROM ot.hub_feed_posts WHERE feed_id = $1 AND seq = 6", &[&f]).await.unwrap().get(0);
    assert!(hidden, "a stored post the hub no longer shows in a covered range is hidden");
    let n: i64 = w.c.query_one("SELECT count(*) FROM ot.hub_feed_posts WHERE feed_id = $1 AND NOT hidden", &[&f]).await.unwrap().get(0);
    assert_eq!(n, 9);
    // covered: asking again reads nothing
    fill(&w.e, w.org, &h, f, "build", 10, 1, 3, false).await.unwrap();
    assert_eq!(hub.asked.lock().unwrap().len(), 3);
    // a refresh hint (scope_gen raised) makes the old coverage stale
    w.c.execute("UPDATE ot.hub_feeds SET scope_gen = scope_gen + 1 WHERE id = $1", &[&f]).await.unwrap();
    pages.lock().unwrap().push_back(json!({ "posts": [wpost(9), wpost(10)], "more": "7", "more_unread": "0", "before_cursor": "B9" }));
    let c = fill(&w.e, w.org, &h, f, "build", 10, 9, 3, false).await.unwrap();
    assert_eq!(c, Cover { lo: 9, bottom: false, more: Some(7) });
}

#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn fill_stops_after_eight_pages() {
    let w = crate::domain::hub_feeds::rights_tests::world(json!({ "org_inbox_multi_holder": true })).await;
    let f: i64 = w
        .c
        .query_one("INSERT INTO ot.hub_feeds (org_id, hub, hub_id, slug) VALUES ($1, 'h1', $2, 'build') RETURNING id", &[&w.org, &crate::net::feeds::fake_hub::HUB_ID])
        .await
        .unwrap()
        .get(0);
    // 100 posts, one per page
    let next = Arc::new(Mutex::new(100u64));
    let n2 = next.clone();
    let hub = crate::net::feeds::fake_hub::start(Arc::new(move |_: &str, path: &str, _b: &Value| {
        if path != "/api/feeds/read" {
            return (404, json!({}));
        }
        let mut n = n2.lock().unwrap();
        let s = *n;
        *n -= 1;
        (200, json!({ "posts": [wpost(s)], "more": (s - 1).to_string(), "more_unread": "0", "before_cursor": format!("B{s}") }))
    }))
    .await;
    crate::net::feeds::fake_hub::connect(&w.e, w.org, "h1", &hub.url, "us.9");
    let h = crate::net::feeds::hub(&w.e, w.org, "h1").await.unwrap();
    let c = fill(&w.e, w.org, &h, f, "build", 100, 1, 1, false).await.unwrap();
    assert_eq!(c, Cover { lo: 93, bottom: false, more: Some(92) }, "8 pages, then the continuation is kept for the next call");
    assert_eq!(hub.asked.lock().unwrap().len(), 8);
    let below: Option<String> = w.c.query_one("SELECT below_cursor FROM ot.hub_feed_coverage WHERE feed_id = $1", &[&f]).await.unwrap().get(0);
    assert_eq!(below.as_deref(), Some("B93"));
}

/// Feed `build`: posts `seqs` stored (ours where listed, replies as given), covered from `lo` up with `more` below.
#[nolog]
async fn store(w: &crate::domain::hub_feeds::rights_tests::World, seqs: &[i64], ours: &[i64], replies: &[(i64, i64)], lo: i64, more: i64) -> i64 {
    let f: i64 = w
        .c
        .query_one("INSERT INTO ot.hub_feeds (org_id, hub, hub_id, slug) VALUES ($1, 'h1', 'x', 'build') RETURNING id", &[&w.org])
        .await
        .unwrap()
        .get(0);
    for s in seqs {
        let reply: Option<String> = replies.iter().find(|r| r.0 == *s).map(|r| format!("p{}", r.1));
        w.c.execute(
            "INSERT INTO ot.hub_feed_posts (feed_id, seq, post_id, from_addr, at, body, reply_to, ours) VALUES ($1, $2::bigint, 'p' || $2::bigint::text, 'bob.1', now(), 'b', $3, $4)",
            &[&f, s, &reply, &ours.contains(s)],
        )
        .await
        .unwrap();
    }
    let hi = seqs.iter().copied().max().unwrap_or(0);
    w.c.execute("INSERT INTO ot.hub_feed_coverage (feed_id, lo, hi, below_more, scope_gen) VALUES ($1, $2, $3, $4, 0)", &[&f, &lo, &hi, &more]).await.unwrap();
    f
}

#[nolog]
async fn read_runs(w: &crate::domain::hub_feeds::rights_tests::World, f: i64, agent: i64, runs: &[(i64, i64)]) {
    for (lo, hi) in runs {
        w.c.execute("INSERT INTO ot.hub_feed_marks (feed_id, agent_id, lo, hi) VALUES ($1, $2, $3, $4)", &[&f, &agent, lo, hi]).await.unwrap();
    }
}

#[nolog]
fn seqs(s: &Selected) -> Vec<u64> {
    s.posts.iter().map(|p| p.seq).collect()
}

#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn the_unread_pages_of_the_contract_example_for_one_agent() {
    // A3: "With only 4, 8 and 10 unread out of ten, limit 2 returns 8 and 10, with more=7, more_unread=1 and a
    // cursor. ... the next unread page returns 4 with more=3, more_unread=0, newer=6 and newer_unread=0."
    let w = crate::domain::hub_feeds::rights_tests::world(json!({})).await;
    let f = store(&w, &(1..=10).collect::<Vec<_>>(), &[], &[], 1, 0).await;
    let (front, plain) = (w.ids["front"], w.ids["plain"]);
    read_runs(&w, f, front, &[(1, 3), (5, 7), (9, 9)]).await;
    let cover = covered(&w.c, f, 10).await.unwrap().unwrap();
    let s = select(&w.c, f, front, &Ask { before: None, unread_only: true, limit: 2, ours: false, incoming: false }, &cover).await.unwrap();
    assert_eq!(seqs(&s), vec![8, 10], "oldest first");
    assert!(s.posts.iter().all(|p| !p.read), "the agent's state before");
    assert_eq!((s.more, s.more_unread.clone(), s.before, s.newer, s.newer_unread.clone()), (7, Unread::Exact(1), Some(8), None, None));
    // the read wrapper marks what it returned; here by hand
    read_runs(&w, f, front, &[(8, 8), (10, 10)]).await;
    let s = select(&w.c, f, front, &Ask { before: Some(8), unread_only: true, limit: 2, ours: false, incoming: false }, &cover).await.unwrap();
    assert_eq!(seqs(&s), vec![4]);
    assert_eq!((s.more, s.more_unread.clone(), s.newer, s.newer_unread.clone()), (3, Unread::Exact(0), Some(6), Some(Unread::Exact(0))));
    assert_eq!(s.before, Some(4), "more > 0: a continuation");
    // another agent's marks are its own: plain has read nothing
    let s = select(&w.c, f, plain, &Ask { before: None, unread_only: true, limit: 2, ours: false, incoming: false }, &cover).await.unwrap();
    assert_eq!((seqs(&s), s.more_unread.clone()), (vec![9, 10], Unread::Exact(8)));
    // nothing left unread: an empty page, no continuation
    read_runs(&w, f, front, &[(4, 4)]).await;
    let s = select(&w.c, f, front, &Ask { before: None, unread_only: true, limit: 2, ours: false, incoming: false }, &cover).await.unwrap();
    assert_eq!((seqs(&s), s.more, s.more_unread.clone(), s.before), (vec![], 0, Unread::Exact(0), None));
}

#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn an_ordinary_read_offers_the_skip_to_older_unread() {
    // A3: the page begins at 41, post 40 is read and the nearest older unread post is 37: B41 and U37 (a boundary
    // just above 37); if 40 itself is unread, only the normal continuation
    let w = crate::domain::hub_feeds::rights_tests::world(json!({})).await;
    let f = store(&w, &(30..=45).collect::<Vec<_>>(), &[], &[], 30, 29).await;
    let front = w.ids["front"];
    read_runs(&w, f, front, &[(38, 40)]).await;
    let cover = covered(&w.c, f, 45).await.unwrap().unwrap();
    let s = select(&w.c, f, front, &Ask { before: None, unread_only: false, limit: 5, ours: false, incoming: false }, &cover).await.unwrap();
    assert_eq!(seqs(&s), vec![41, 42, 43, 44, 45]);
    assert_eq!((s.before, s.unread_at), (Some(41), Some(38)));
    assert_eq!(s.more, 11 + 29, "the stored ones under the page and the hub's count under the coverage");
    assert!(matches!(s.more_unread, Unread::Unavailable(_)), "the store does not reach the bottom: unavailable, never guessed");
    let w2 = crate::domain::hub_feeds::rights_tests::world(json!({})).await;
    let f = store(&w2, &(30..=45).collect::<Vec<_>>(), &[], &[], 1, 0).await;
    read_runs(&w2, f, w2.ids["front"], &[(38, 39)]).await;
    let cover = covered(&w2.c, f, 45).await.unwrap().unwrap();
    let s = select(&w2.c, f, w2.ids["front"], &Ask { before: None, unread_only: false, limit: 5, ours: false, incoming: false }, &cover).await.unwrap();
    assert_eq!((s.before, s.unread_at), (Some(41), None), "40 is unread: only the normal continuation");
    assert_eq!(s.more_unread, Unread::Exact(9), "30..37 and 40");
}

#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn ours_is_the_org_s_own_posts_and_the_replies_to_them() {
    let w = crate::domain::hub_feeds::rights_tests::world(json!({})).await;
    let f = store(&w, &[50, 51, 52, 53], &[50], &[(51, 50), (53, 52)], 1, 0).await;
    w.c.execute("UPDATE ot.hub_feed_posts SET hidden = true WHERE feed_id = $1 AND seq = 52", &[&f]).await.unwrap();
    let cover = covered(&w.c, f, 53).await.unwrap().unwrap();
    let s = select(&w.c, f, w.ids["front"], &Ask { before: None, unread_only: false, limit: 10, ours: true, incoming: false }, &cover).await.unwrap();
    assert_eq!(seqs(&s), vec![50, 51]);
    let s = select(&w.c, f, w.ids["front"], &Ask { before: None, unread_only: false, limit: 10, ours: false, incoming: false }, &cover).await.unwrap();
    assert_eq!(seqs(&s), vec![50, 51, 53], "a hidden post is not shown");
}
