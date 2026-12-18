//! The digest pass under the subscription flags (K55 rev 17; interface 8.3, 8.4; lead mdcf44567cdcf, m36fa9feb1ba8,
//! ma145a5f51ca4 and m87717b99bfbe for the held-row bound, K55 point 13): a reference says why it is there; for an
//! agent that is references only, the reference brings the held posts as one digest in the read form, with
//! `more_unread` from `unread_behind`; the bound of 32 held rows can't be seen in any digest; a withdrawal asks the
//! number behind the page again; and the pass locks only the due feeds' rows and then their waiting digests, by
//! ascending id. Same isolated `orginbox_queue_fixture` database as the other feed tests; run them one at a time:
//! `cargo test -p orgtree-engine --bin orgtree-engine -- --ignored --test-threads=1 domain::hub_feed_digests::flags_pass_tests`.
use serde_json::{json, Value};

use super::*;
use crate::domain::hub_feeds::rights_tests::{world, World};
use crate::domain::hub_feeds::FeedRef;

const HUB_ID: &str = "96f6f4261c2b4a5d9e8f0123456789ab";

/// Feed `build` on hub `h1`, the org subscribed; `front` (holder) subscribed, quiet, with its own `references_only`.
#[nolog]
async fn feed(w: &World, references_only: bool) -> (i64, FeedRef) {
    w.grant("front", "@extern").await;
    let f: i64 = w
        .c
        .query_one("INSERT INTO ot.hub_feeds (org_id, hub, hub_id, slug) VALUES ($1, 'h1', $2, 'build') RETURNING id", &[&w.org, &HUB_ID])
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
    (f, FeedRef { hub: "h1".into(), hub_id: HUB_ID.into(), slug: "build".into() })
}

/// Post `seq` (`p<seq>`, from another account) in the store, with no delivery row; the feed's head and the store's
/// coverage reach it.
#[nolog]
async fn post(w: &World, f: i64, seq: i64) -> i64 {
    let id: i64 = w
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
    w.c.execute("DELETE FROM ot.hub_feed_coverage WHERE feed_id = $1", &[&f]).await.unwrap();
    w.c.execute(
        "INSERT INTO ot.hub_feed_coverage (feed_id, lo, hi, below_more, scope_gen) SELECT $1, 1, $2, 0, scope_gen FROM ot.hub_feeds WHERE id = $1",
        &[&f, &seq],
    )
    .await
    .unwrap();
    id
}

/// Post `seq` and front's row for it (`held`, `wake`, a mention of the org).
#[nolog]
async fn row(w: &World, f: i64, seq: i64, held: bool, wake: bool, mention: bool) -> i64 {
    let p = post(w, f, seq).await;
    w.c.query_one(
        "INSERT INTO ot.hub_feed_deliveries (org_id, agent_id, feed_id, post_row, why, wake, held, ref_mention) VALUES ($1, $2, $3, $4, 'post', $5, $6, $7) RETURNING id",
        &[&w.org, &w.ids["front"], &f, &p, &wake, &held, &mention],
    )
    .await
    .unwrap()
    .get(0)
}

/// Front's rows of the posts `lo..=hi`, deleted as the bound deletes them (K55 point 13).
#[nolog]
async fn drop_rows(w: &World, f: i64, lo: i64, hi: i64) {
    w.c.execute(
        "DELETE FROM ot.hub_feed_deliveries d USING ot.hub_feed_posts p WHERE p.id = d.post_row AND d.feed_id = $1 AND d.agent_id = $2 AND p.seq BETWEEN $3 AND $4",
        &[&f, &w.ids["front"], &lo, &hi],
    )
    .await
    .unwrap();
}

#[nolog]
async fn read_marks(w: &World, f: i64, lo: i64, hi: i64) {
    w.c.execute("INSERT INTO ot.hub_feed_marks (feed_id, agent_id, lo, hi) VALUES ($1, $2, $3, $4)", &[&f, &w.ids["front"], &lo, &hi]).await.unwrap();
}

/// Front's newest digest: body, notice, `extra.feed_digest`.
#[nolog]
async fn digest(w: &World) -> (String, bool, Value) {
    let r = w
        .c
        .query_one("SELECT body, notice, extra->'feed_digest' FROM ot.mail WHERE recipient_agent_id = $1 AND kind = 'feed' ORDER BY id DESC LIMIT 1", &[&w.ids["front"]])
        .await
        .expect("front has a digest");
    (r.get(0), r.get(1), r.get(2))
}

/// The read form's object (the JSON after the first line) and its posts as (id, reference).
#[nolog]
fn read_answer(body: &str) -> (Value, Vec<(String, Value)>) {
    let rest = body.split_once('\n').map(|x| x.1).unwrap_or("");
    let o: Value = serde_json::Deserializer::from_str(rest).into_iter::<Value>().next().and_then(Result::ok).unwrap_or_else(|| panic!("no read answer: {body}"));
    let posts = o["posts"]
        .as_array()
        .map(|ps| ps.iter().map(|p| (p["id"].as_str().unwrap_or("").to_owned(), p.get("reference").cloned().unwrap_or(Value::Null))).collect())
        .unwrap_or_default();
    (o, posts)
}

#[nolog]
fn ids(lo: i64, hi: i64) -> Vec<String> {
    (lo..=hi).map(|s| format!("p{s}")).collect()
}

#[nolog]
fn first_line(body: &str) -> &str {
    body.lines().next().unwrap_or("")
}

/// Today's form: a reference among the posts says why it is there, in its head line.
#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn todays_form_says_why_a_reference_is_there() {
    let w = world(json!({ "org_inbox_multi_holder": true })).await;
    let (f, _) = feed(&w, false).await;
    row(&w, f, 1, false, false, false).await;
    row(&w, f, 2, false, true, true).await;
    pending_without_waking(&w.e, w.org).await.unwrap();
    let (body, notice, extra) = digest(&w).await;
    let head = body.lines().find(|l| l.starts_with("— id p2 ")).unwrap_or_else(|| panic!("{body}"));
    assert!(head.ends_with(" · mentions your org"), "{head}");
    assert!(!body.lines().find(|l| l.starts_with("— id p1 ")).unwrap().contains("mentions"), "{body}");
    assert!(!notice, "the reference wakes");
    assert_eq!(form_of(&extra), Form::Digest, "{extra}");
}

/// K55 points 1 to 3: two held posts, then a mention: one digest in the read form, oldest first, the mention with its
/// reason, `more_unread` from the store (0: nothing unread behind).
#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_reference_brings_the_held_posts_as_one_read_form_digest() {
    let w = world(json!({ "org_inbox_multi_holder": true })).await;
    let (f, _) = feed(&w, true).await;
    row(&w, f, 1, true, false, false).await;
    row(&w, f, 2, true, false, false).await;
    row(&w, f, 3, false, true, true).await;
    pending_without_waking(&w.e, w.org).await.unwrap();
    let (body, notice, extra) = digest(&w).await;
    assert!(
        first_line(&body).starts_with("Feed #build (") && first_line(&body).ends_with(" · references only: 3 new posts up to the newest that references your org, as orgtree_feed action=read answers them:"),
        "{body}"
    );
    let (o, posts) = read_answer(&body);
    assert_eq!(posts, vec![("p1".into(), Value::Null), ("p2".into(), Value::Null), ("p3".into(), json!("mentions your org"))], "{o}");
    assert_eq!(o["more_unread"], json!(0), "{o}");
    assert!(!notice, "the reference wakes");
    assert_eq!((form_of(&extra), extra["more_unread"].clone()), (Form::Read, json!(0)), "{extra}");
}

/// The bound, case 1 (lead ma145a5f51ca4, m87717b99bfbe): 40 held posts, a mention, then 39 more held posts before the
/// pass; the bound left the 32 held rows nearest the mention. The digest shows the 32 nearest posts (p10 to p41)
/// and counts the 9 behind them (from the store, rows or not); the held posts after the mention wait.
#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn more_than_32_held_then_a_reference_shows_the_32_nearest_and_counts_the_rest() {
    let w = world(json!({ "org_inbox_multi_holder": true })).await;
    let (f, _) = feed(&w, true).await;
    for s in 1..=40 {
        row(&w, f, s, true, false, false).await;
    }
    row(&w, f, 41, false, true, true).await;
    for s in 42..=80 {
        row(&w, f, s, true, false, false).await;
    }
    drop_rows(&w, f, 1, 8).await;
    drop_rows(&w, f, 42, 48).await;
    pending_without_waking(&w.e, w.org).await.unwrap();
    let (body, _, _) = digest(&w).await;
    assert!(first_line(&body).contains(" · references only: 32 new posts up to the newest that references your org,"), "{}", first_line(&body));
    let (o, posts) = read_answer(&body);
    assert_eq!(posts.iter().map(|p| p.0.clone()).collect::<Vec<_>>(), ids(10, 41), "{o}");
    assert_eq!(o["more_unread"], json!(9), "p1 to p9 are behind the page, unread: {o}");
    let waiting: i64 = w
        .c
        .query_one("SELECT count(*) FROM ot.hub_feed_deliveries WHERE agent_id = $1 AND state = 'pending' AND held", &[&w.ids["front"]])
        .await
        .unwrap()
        .get(0);
    assert_eq!(waiting, 32, "the held rows after the mention wait for the next reference");
}

/// The bound, case 2 (the leaving case, K55 point 8): 40 held posts (the bound kept 32), the agent left the mode, and
/// a plain post arrives. Today's form states the agent's own number (41 unread), never the rows that are left.
#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn leaving_the_mode_with_dropped_rows_states_the_agents_own_number() {
    let w = world(json!({ "org_inbox_multi_holder": true })).await;
    let (f, _) = feed(&w, false).await;
    for s in 1..=40 {
        row(&w, f, s, true, false, false).await;
    }
    drop_rows(&w, f, 1, 8).await;
    row(&w, f, 41, false, false, false).await;
    pending_without_waking(&w.e, w.org).await.unwrap();
    let (body, notice, extra) = digest(&w).await;
    assert!(first_line(&body).ends_with(" · 41 new posts, the newest 32 shown"), "{}", first_line(&body));
    assert!(body.contains("— id p10 ") && body.contains("— id p41 ") && !body.contains("— id p9 "), "{body}");
    assert!(notice, "nothing in it wakes");
    assert_eq!((form_of(&extra), extra["total"].clone()), (Form::Digest, json!(41)), "{extra}");
}

/// The leaving case after a catch-up page (lead md241d806598f): 40 held posts (the bound kept 32), the mode left,
/// then 33 plain posts before the pass, so no loaded row is held: still the agent's own number (73).
#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn leaving_the_mode_then_a_catch_up_page_still_states_the_agents_own_number() {
    let w = world(json!({ "org_inbox_multi_holder": true })).await;
    let (f, _) = feed(&w, false).await;
    for s in 1..=40 {
        row(&w, f, s, true, false, false).await;
    }
    drop_rows(&w, f, 1, 8).await;
    for s in 41..=73 {
        row(&w, f, s, false, false, false).await;
    }
    pending_without_waking(&w.e, w.org).await.unwrap();
    let (body, _, extra) = digest(&w).await;
    assert!(first_line(&body).ends_with(" · 73 new posts, the newest 32 shown"), "{}", first_line(&body));
    assert!(body.contains("— id p42 ") && body.contains("— id p73 ") && !body.contains("— id p41 "), "{body}");
    assert_eq!(extra["total"], json!(73), "{extra}");
}

/// The bound, case 3, pinned as the lead chose it: the agent read newer held posts itself (p35 to p40); the 32 rows
/// loaded reach down to p10, so the older held posts beyond them (p1 to p9) are not shown, and stay unread and counted.
#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn held_posts_read_meanwhile_are_not_brought_and_older_ones_stay_counted() {
    let w = world(json!({ "org_inbox_multi_holder": true })).await;
    let (f, _) = feed(&w, true).await;
    for s in 1..=40 {
        row(&w, f, s, true, false, false).await;
    }
    read_marks(&w, f, 35, 40).await;
    row(&w, f, 41, false, true, true).await;
    pending_without_waking(&w.e, w.org).await.unwrap();
    let (body, _, _) = digest(&w).await;
    assert!(first_line(&body).contains(" · references only: 26 new posts up to the newest that references your org,"), "{}", first_line(&body));
    let (o, posts) = read_answer(&body);
    let mut want = ids(10, 34);
    want.push("p41".into());
    assert_eq!(posts.iter().map(|p| p.0.clone()).collect::<Vec<_>>(), want, "{o}");
    assert_eq!(o["more_unread"], json!(9), "{o}");
}

/// K42 in the read form (lead m36fa9feb1ba8): the rewrite asks the number behind the page again, on the
/// intake's transaction, instead of keeping the stored one.
#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_withdrawal_asks_the_number_behind_the_page_again() {
    let mut w = world(json!({ "org_inbox_multi_holder": true })).await;
    let (f, fr) = feed(&w, true).await;
    post(&w, f, 1).await;
    post(&w, f, 2).await;
    row(&w, f, 3, true, false, false).await;
    row(&w, f, 4, true, false, false).await;
    row(&w, f, 5, false, true, true).await;
    pending_without_waking(&w.e, w.org).await.unwrap();
    let (body, _, extra) = digest(&w).await;
    assert_eq!((read_answer(&body).0["more_unread"].clone(), extra["more_unread"].clone()), (json!(2), json!(2)), "{body}");
    read_marks(&w, f, 1, 1).await;
    let tx = w.c.transaction().await.unwrap();
    withdrawn(&tx, w.org, &fr, "p4").await.unwrap();
    tx.commit().await.unwrap();
    let (body, _, extra) = digest(&w).await;
    let (o, posts) = read_answer(&body);
    assert_eq!(posts.iter().map(|p| p.0.clone()).collect::<Vec<_>>(), vec!["p3".to_string(), "p5".to_string()], "{o}");
    assert_eq!((o["more_unread"].clone(), extra["more_unread"].clone()), (json!(1), json!(1)), "asked again: only p2 is unread behind p3");
}

/// The pass's locks (lead m1906606ab404, interface 8.4): `lock_due` first (the due rows by ascending id, and the set
/// the pass then works on), then only those feeds' waiting digests by ascending id, before anything else; never a
/// lock of every pending row, never `pending_feeds` again.
#[test]
fn the_pass_locks_the_due_rows_then_their_waiting_digests_by_ascending_id() {
    let src = include_str!("../hub_feed_digests.rs").replace("\r\n", "\n");
    let start = src.find("async fn digest_agent(").expect("digest_agent");
    let end = start + src[start..].find("\n}\n").expect("its end");
    let body = &src[start..end];
    let due = body.find("feeds::lock_due(&tx, org, agent)").expect("the pass asks lock_due");
    let mail = body.find("extra->'feed_digest'->>'key' = ANY($3)").expect("the due feeds' waiting digests are locked");
    let lock = &body[mail..mail + body[mail..].find(".await").unwrap()];
    assert!(lock.contains("ORDER BY id FOR UPDATE"), "by ascending id: {lock}");
    let first_loop = body.find("for pf in").expect("the loop");
    assert!(due < mail && mail < first_loop, "rows, then digests, then the work");
    assert!(!body.contains("pending_feeds("), "the pass works on lock_due's set only");
    assert!(!body.contains("state = 'pending' ORDER BY id FOR UPDATE\", &[&org, &agent]"), "no lock of every pending row (point 12)");
}
