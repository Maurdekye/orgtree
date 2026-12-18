//! The delivery raises the store's coverage (ticket feeds-an-agent-s-unread-count-of-a-subscribed-fe; design 6
//! "your unread count"): a delivered page only raises the top of a range a hub read made, never makes or lowers one
//! (lead m1d7ceb168a73). The range is the one that holds the page's lowest post or ends right under it; else the one
//! that holds the head found before the page, when that head is at least the org subscription's start. The send never
//! claims: its copy of the org's own post is not in the hub's form, so the post's page or a read covers it. Sound because the hub numbers a feed's posts and logs them
//! strictly in commit order (a send holds the feed's row lock from `seq = head + 1` to commit: hub
//! `hub/src/api/feeds/send.rs`), a delivery page is a contiguous piece of that log (K5) and a change in what the org
//! sees comes as Refresh (a new `scope_gen`). What stays unknown is unknown, never wrong, until the next read.
//! Against the isolated `orginbox_queue_fixture` database:
//! `cargo test -p orgtree-engine --bin orgtree-engine -- --ignored --test-threads=1 domain::hub_feed_intake::coverage_tests`.
use serde_json::json;

use super::tests::{feed, post, US};
use super::*;
use crate::domain::hub_feeds::rights_tests::{world, World};
use crate::domain::hub_feeds::{FeedRef, Unread};
use crate::net::feeds::{Unreadable, WChange};

/// Applies one delivered page in its own transaction.
#[nolog]
async fn page(w: &mut World, f: i64, changes: &[WChange], lost: &[Unreadable]) {
    let cx = Ctx { org: w.org, hub: "h1".into(), addr: US.into() };
    let e = w.e.clone();
    let tx = w.c.transaction().await.unwrap();
    apply(&e, &tx, &cx, f, changes, lost).await.unwrap();
    tx.commit().await.unwrap();
}

/// Stores the org's own post `seq` as `send` does, in its own transaction.
#[nolog]
async fn sent(w: &mut World, f: i64, seq: u64) {
    let WChange::Post(p) = post(seq, US, None) else { unreachable!() };
    let tx = w.c.transaction().await.unwrap();
    store_sent(&tx, f, &p).await.unwrap();
    tx.commit().await.unwrap();
}

/// The head as `resolve` gives it, remembered as `join` and `refresh` do (no post stored).
#[nolog]
async fn resolved(w: &World, f: i64, head: u64) {
    let hd = crate::net::feeds::parse_head(&json!({ "feed": { "id": "build", "state": { "mode": "off" } }, "head": head.to_string(), "changes": "M1" })).unwrap();
    remember(&w.c, f, &hd).await.unwrap();
}

#[nolog]
async fn cover(w: &World, f: i64) -> Vec<(i64, i64, Option<i64>)> {
    w.c.query("SELECT lo, hi, below_more FROM ot.hub_feed_coverage WHERE feed_id = $1 ORDER BY lo", &[&f])
        .await
        .unwrap()
        .iter()
        .map(|r| (r.get(0), r.get(1), r.get(2)))
        .collect()
}

#[nolog]
async fn head(w: &World, f: i64) -> i64 {
    w.c.query_one("SELECT coalesce(head, 0) FROM ot.hub_feeds WHERE id = $1", &[&f]).await.unwrap().get(0)
}

#[nolog]
async fn unread(w: &World, f: i64, who: &str) -> Unread {
    let h = head(w, f).await;
    crate::domain::hub_feeds::pages::unread_total(&w.c, f, w.ids[who], h).await.unwrap()
}

/// The feed of `tests::feed` read down to its bottom: posts 1 to 10 stored and covered (`more` 0), the head 10, the
/// org's subscription starting at 10; `front` has read all ten, `plain` only post 9 (the fixture's mark).
#[nolog]
async fn read_to_bottom(w: &mut World) -> i64 {
    let f = feed(w).await;
    w.c.execute("UPDATE ot.hub_feed_org_subs SET start = 10 WHERE feed_id = $1", &[&f]).await.unwrap();
    let tx = w.c.transaction().await.unwrap();
    for s in 1..=10 {
        let WChange::Post(p) = post(s, "bob.1", None) else { unreachable!() };
        store_post(&tx, f, &p, false).await.unwrap();
    }
    tx.commit().await.unwrap();
    w.c.execute("INSERT INTO ot.hub_feed_coverage (feed_id, lo, hi, below_more, scope_gen) VALUES ($1, 1, 10, 0, 0)", &[&f]).await.unwrap();
    w.c.execute("INSERT INTO ot.hub_feed_marks (feed_id, agent_id, lo, hi) VALUES ($1, $2, 1, 10)", &[&f, &w.ids["front"]]).await.unwrap();
    f
}

#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn delivered_posts_keep_each_agents_unread_number_exact() {
    let mut w = world(json!({ "org_inbox_multi_holder": true })).await;
    let f = read_to_bottom(&mut w).await;
    assert_eq!((unread(&w, f, "front").await, unread(&w, f, "plain").await), (Unread::Exact(0), Unread::Exact(9)));
    page(&mut w, f, &[post(11, "bob.1", None), post(12, "bob.1", None), post(13, "bob.1", None)], &[]).await;
    page(&mut w, f, &[post(14, "bob.1", None), post(15, "bob.1", None)], &[]).await;
    assert_eq!(cover(&w, f).await, vec![(1, 15, Some(0))], "the delivery raised the range read to the bottom");
    assert_eq!(
        (unread(&w, f, "front").await, unread(&w, f, "plain").await),
        (Unread::Exact(5), Unread::Exact(14)),
        "each agent's own number from its own marks, at once, without a read"
    );
    // the number behind a digest's page whose oldest post is 15
    let r = FeedRef { hub: "h1".into(), hub_id: "96f6f4261c2b4a5d9e8f0123456789ab".into(), slug: "build".into() };
    let behind = crate::domain::hub_feeds::unread_behind(&w.c, w.org, w.ids["front"], &r, 15).await.unwrap();
    assert_eq!(behind, Unread::Exact(4));
}

#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn the_orgs_own_post_stored_before_its_page_is_claimed_with_it() {
    let mut w = world(json!({ "org_inbox_multi_holder": true })).await;
    let f = read_to_bottom(&mut w).await;
    // 11 by another, 12 ours: the send stores 12 first, above the gap at 11, and claims nothing there
    sent(&mut w, f, 12).await;
    assert_eq!((cover(&w, f).await, head(&w, f).await), (vec![(1, 10, Some(0))], 12));
    page(&mut w, f, &[post(11, "bob.1", None), post(12, US, None)], &[]).await;
    assert_eq!(cover(&w, f).await, vec![(1, 12, Some(0))], "one range to 12, although the head was 12 before the page");
    assert_eq!(unread(&w, f, "front").await, Unread::Exact(2));
}

#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_head_resolved_before_the_page_does_not_stop_the_claim() {
    let mut w = world(json!({ "org_inbox_multi_holder": true })).await;
    let f = read_to_bottom(&mut w).await;
    resolved(&w, f, 12).await;
    assert_eq!(head(&w, f).await, 12);
    page(&mut w, f, &[post(11, "bob.1", None), post(12, "bob.1", None)], &[]).await;
    assert_eq!(cover(&w, f).await, vec![(1, 12, Some(0))]);
    assert_eq!(unread(&w, f, "front").await, Unread::Exact(2));
}

#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_page_above_an_uncovered_head_claims_nothing() {
    let mut w = world(json!({ "org_inbox_multi_holder": true })).await;
    let f = read_to_bottom(&mut w).await;
    // 11 to 15 delivered or resolved but never read: nothing covers the head
    resolved(&w, f, 15).await;
    page(&mut w, f, &[post(16, "bob.1", None), post(17, "bob.1", None), post(18, "bob.1", None)], &[]).await;
    assert_eq!(cover(&w, f).await, vec![(1, 10, Some(0))], "no range of the delivery's own");
    assert!(matches!(unread(&w, f, "front").await, Unread::Unavailable(_)), "unknown until a read");
}

#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_page_above_a_covered_head_raises_its_range() {
    let mut w = world(json!({ "org_inbox_multi_holder": true })).await;
    let f = read_to_bottom(&mut w).await;
    // post 11 isn't visible to the org: the page starts at 12, and the range holds the head 10 it found
    page(&mut w, f, &[post(12, "bob.1", None), post(13, "bob.1", None)], &[]).await;
    assert_eq!(cover(&w, f).await, vec![(1, 13, Some(0))]);
    assert_eq!(unread(&w, f, "front").await, Unread::Exact(2));
}

#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_raised_range_keeps_its_continuation_and_count() {
    let mut w = world(json!({ "org_inbox_multi_holder": true })).await;
    let f = read_to_bottom(&mut w).await;
    w.c.execute("UPDATE ot.hub_feed_coverage SET lo = 5, below_cursor = 'c5', below_more = 4 WHERE feed_id = $1", &[&f]).await.unwrap();
    page(&mut w, f, &[post(11, "bob.1", None), post(12, "bob.1", None)], &[]).await;
    let got: Vec<(i64, i64, Option<String>, Option<i64>)> = w
        .c
        .query("SELECT lo, hi, below_cursor, below_more FROM ot.hub_feed_coverage WHERE feed_id = $1 ORDER BY lo", &[&f])
        .await
        .unwrap()
        .iter()
        .map(|r| (r.get(0), r.get(1), r.get(2), r.get(3)))
        .collect();
    assert_eq!(got, vec![(5, 12, Some("c5".to_string()), Some(4))]);
}

#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn the_posts_between_the_head_and_the_start_stay_unclaimed() {
    let mut w = world(json!({ "org_inbox_multi_holder": true })).await;
    let f = read_to_bottom(&mut w).await;
    // the org left and joined again at 20: posts 11 to 20 were never delivered nor read; the head 10 is under the start
    w.c.execute("UPDATE ot.hub_feed_org_subs SET start = 20 WHERE feed_id = $1", &[&f]).await.unwrap();
    page(&mut w, f, &[post(21, "bob.1", None), post(22, "bob.1", None)], &[]).await;
    assert_eq!(cover(&w, f).await, vec![(1, 10, Some(0))], "nothing claims 11 to 22");
    assert!(matches!(unread(&w, f, "front").await, Unread::Unavailable(_)), "the gap is unknown until a read");
}

#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn an_unreadable_post_keeps_its_hole_through_later_pages() {
    let mut w = world(json!({ "org_inbox_multi_holder": true })).await;
    let f = read_to_bottom(&mut w).await;
    // post 12 is the page's newest and can't be read: the head goes to 12, which no range holds
    page(&mut w, f, &[post(11, "bob.1", None)], &[Unreadable { kind: "post", id: Some("p12".into()), seq: Some(12) }]).await;
    assert_eq!((cover(&w, f).await, head(&w, f).await), (vec![(1, 11, Some(0))], 12));
    page(&mut w, f, &[post(13, "bob.1", None), post(14, "bob.1", None)], &[]).await;
    assert_eq!(cover(&w, f).await, vec![(1, 11, Some(0))], "nothing above post 12 is claimed until a read");
    assert!(matches!(unread(&w, f, "front").await, Unread::Unavailable(_)));
}

#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn an_unreadable_post_inside_a_page_splits_the_raised_range() {
    let mut w = world(json!({ "org_inbox_multi_holder": true })).await;
    let f = read_to_bottom(&mut w).await;
    page(&mut w, f, &[post(11, "bob.1", None), post(13, "bob.1", None)], &[Unreadable { kind: "post", id: Some("p12".into()), seq: Some(12) }]).await;
    assert_eq!(cover(&w, f).await, vec![(1, 11, Some(0)), (13, 13, None)], "the part under the hole keeps its count");
}

#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn an_unreadable_item_without_a_seq_leaves_no_range() {
    let mut w = world(json!({ "org_inbox_multi_holder": true })).await;
    let f = read_to_bottom(&mut w).await;
    page(&mut w, f, &[post(11, "bob.1", None)], &[Unreadable { kind: "post", id: Some("px".into()), seq: None }]).await;
    assert_eq!(cover(&w, f).await, vec![], "it could be anywhere: no range stands");
    page(&mut w, f, &[post(12, "bob.1", None), post(13, "bob.1", None)], &[]).await;
    assert_eq!(cover(&w, f).await, vec![], "no later page finds a range to raise");
    let reset: bool = w.c.query_one("SELECT reset_pending FROM ot.hub_feed_org_subs WHERE feed_id = $1", &[&f]).await.unwrap().get(0);
    assert!(!reset, "no flag and no rebuild: a read from the top makes the next range");
    assert!(matches!(unread(&w, f, "front").await, Unread::Unavailable(_)));
}

#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_post_created_and_removed_between_pages_leaves_the_range_whole() {
    let mut w = world(json!({ "org_inbox_multi_holder": true })).await;
    let f = read_to_bottom(&mut w).await;
    page(&mut w, f, &[post(11, "bob.1", None), WChange::Removed { post_id: "p12".into(), seq: Some(12) }, post(13, "bob.1", None)], &[]).await;
    assert_eq!(cover(&w, f).await, vec![(1, 13, Some(0))], "a removed post is not visible: the range around it is whole");
    assert_eq!(unread(&w, f, "front").await, Unread::Exact(2), "posts 11 and 13; the removed one counts nowhere");
}

#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_page_without_a_post_claims_nothing() {
    let mut w = world(json!({ "org_inbox_multi_holder": true })).await;
    let f = read_to_bottom(&mut w).await;
    w.c.execute("UPDATE ot.hub_feed_coverage SET hi = 9 WHERE feed_id = $1", &[&f]).await.unwrap();
    page(&mut w, f, &[WChange::Reactions { post_id: "p5".into(), reactions: Some(Vec::new()) }, WChange::Name { at: None }], &[]).await;
    assert_eq!((cover(&w, f).await, head(&w, f).await), (vec![(1, 9, Some(0))], 10), "nothing stored, nothing claimed");
}

#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn the_send_never_claims_the_orgs_own_post_its_page_does() {
    let mut w = world(json!({ "org_inbox_multi_holder": true })).await;
    let f = read_to_bottom(&mut w).await;
    // coverage only covers posts stored in the hub's own form; the send's copy from its receipt is not (no files, no
    // body_bytes, no reactions), so a covered copy would be served to a read instead of the hub's post
    sent(&mut w, f, 11).await;
    assert_eq!((cover(&w, f).await, head(&w, f).await), (vec![(1, 10, Some(0))], 11), "right above the covered top, still not covered");
    assert!(matches!(unread(&w, f, "front").await, Unread::Unavailable(_)));
    page(&mut w, f, &[post(11, US, None)], &[]).await;
    assert_eq!(cover(&w, f).await, vec![(1, 11, Some(0))], "its page claims it");
    assert_eq!(unread(&w, f, "front").await, Unread::Exact(1));
}

#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_page_of_old_posts_never_lowers_or_splits_a_range() {
    let mut w = world(json!({ "org_inbox_multi_holder": true })).await;
    let f = read_to_bottom(&mut w).await;
    // a rebuild delivers retained posts again
    page(&mut w, f, &[post(3, "bob.1", None), post(4, "bob.1", None), post(5, "bob.1", None)], &[]).await;
    assert_eq!(cover(&w, f).await, vec![(1, 10, Some(0))], "inside the range: nothing changes");
    page(&mut w, f, &[post(8, "bob.1", None), post(9, "bob.1", None), post(10, "bob.1", None), post(11, "bob.1", None), post(12, "bob.1", None)], &[]).await;
    assert_eq!(cover(&w, f).await, vec![(1, 12, Some(0))], "the range holds the page's lowest post: its top rises");
}
