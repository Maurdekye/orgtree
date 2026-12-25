//! Feed threads at the intake (docs/rust-engine/feed-threads.md; ticket
//! feed-threads-bind-one-feed-to-one-agent-read-pos): an agent with a feed thread gets the feed's posts by its own
//! flags, and nobody else's deliveries change (coordinator 2026-12-25 m1a7e06fb1d58: "a mailbox holder's deliveries and
//! wakes stay exactly the same with and without a feed thread on the same feed"). Against the isolated
//! `orginbox_queue_fixture` database:
//! `cargo test -p orgtree-engine --bin orgtree-engine -- --ignored --test-threads=1 domain::hub_feed_intake::feed_thread_tests`.
use serde_json::json;

use super::tests::{feed, post, US};
use super::*;
use crate::domain::hub_feeds::rights_tests::{world, World};
use crate::net::feeds::WChange;

/// An agent under `boss` with no right of its own.
#[nolog]
async fn hire(w: &World, name: &str) -> i64 {
    w.c.query_one(
        "INSERT INTO ot.agents(org_id,name,parent_id,kind,tier,state,scope,born) VALUES($1,$2,$3,'agent','sol','live','{}','2026-12-25') RETURNING id",
        &[&w.org, &name, &w.ids["boss"]],
    )
    .await
    .unwrap()
    .get(0)
}

#[nolog]
async fn bind(w: &World, f: i64, agent: i64) {
    w.c.execute("INSERT INTO ot.hub_feed_links (org_id, feed_id, agent_id, granted_by) VALUES ($1, $2, $3, '@user')", &[&w.org, &f, &agent]).await.unwrap();
}

/// A subscription with its flags: (wake, wake_on_reference, references_only), from post 0 on.
#[nolog]
async fn subscribed(w: &World, f: i64, agent: i64, flags: (bool, bool, bool)) {
    w.c.execute(
        "INSERT INTO ot.hub_feed_agent_subs (org_id, feed_id, agent_id, wake, start, wake_on_reference, references_only) VALUES ($1, $2, $3, $4, 0, $5, $6)",
        &[&w.org, &f, &agent, &flags.0, &flags.1, &flags.2],
    )
    .await
    .unwrap();
}

/// The agent wrote the org's post `id`, through its feed thread or not.
#[nolog]
async fn wrote(w: &World, f: i64, agent: i64, id: &str, by_thread: bool) {
    w.c.execute(
        "INSERT INTO ot.hub_feed_sent (org_id, feed_id, hub, slug, agent_id, agent_name, op, state, post_id, by_thread) VALUES ($1, $2, 'h1', 'build', $3, 'x', $4, 'sent', $5, $6)",
        &[&w.org, &f, &agent, &format!("op-{id}"), &id, &by_thread],
    )
    .await
    .unwrap();
}

#[nolog]
async fn page(w: &mut World, f: i64, changes: &[WChange]) -> Applied {
    let cx = Ctx { org: w.org, hub: "h1".into(), addr: US.into() };
    let e = w.e.clone();
    let tx = w.c.transaction().await.unwrap();
    let out = apply(&e, &tx, &cx, f, changes, &[]).await.unwrap();
    tx.commit().await.unwrap();
    out
}

#[nolog]
fn says(seq: u64, body: &str, reply_to: Option<&str>) -> WChange {
    let WChange::Post(mut p) = post(seq, "bob.1", reply_to) else { unreachable!() };
    p.body = body.into();
    WChange::Post(p)
}

/// Every delivery row but `except`'s, whole: agent, post, why, wake, mention, reply_to, held.
type Row = (String, String, String, bool, bool, Option<String>, bool);
#[nolog]
async fn all_rows(w: &World, f: i64, only: Option<&str>, except: Option<&str>) -> Vec<Row> {
    w.c.query(
        "SELECT a.name, p.post_id, d.why, d.wake, d.ref_mention, d.ref_reply_to, d.held FROM ot.hub_feed_deliveries d
           JOIN ot.agents a ON a.id = d.agent_id JOIN ot.hub_feed_posts p ON p.id = d.post_row
          WHERE d.feed_id = $1 AND ($2::text IS NULL OR a.name = $2) AND ($3::text IS NULL OR a.name <> $3) ORDER BY a.name, p.seq",
        &[&f, &only, &except],
    )
    .await
    .unwrap()
    .iter()
    .map(|r| (r.get(0), r.get(1), r.get(2), r.get(3), r.get(4), r.get(5), r.get(6)))
    .collect()
}

/// The posts every case is walked with: plain, a mention, replies to a holder's post (p7), to a weak link's (p10) and to
/// a post this Orgtree doesn't know (p8), and the org's own.
#[nolog]
fn posts() -> Vec<WChange> {
    vec![
        says(11, "plain", None),
        says(12, "hello @net:us.9, look", None),
        says(13, "to a holder", Some("p7")),
        says(14, "to a weak link", Some("p10")),
        says(15, "to an unknown post", Some("p8")),
        post(16, US, None),
        says(17, "plain again", None),
    ]
}

/// The holders and the weak link get byte for byte the same rows with and without a feed thread on the feed, for every
/// combination of the holder's own flags; and nothing of theirs ends.
#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_feed_thread_changes_nothing_for_the_mailbox_holders_and_the_weak_link() {
    for flags in [(true, true, false), (false, true, false), (false, false, false), (true, true, true), (false, true, true)] {
        let mut seen = Vec::new();
        for with in [false, true] {
            let mut w = world(json!({ "org_inbox_multi_holder": true })).await;
            let f = feed(&w).await;
            w.c.execute(
                "UPDATE ot.hub_feed_agent_subs SET wake = $2, wake_on_reference = $3, references_only = $4 WHERE agent_id = $1",
                &[&w.ids["plain"], &flags.0, &flags.1, &flags.2],
            )
            .await
            .unwrap();
            let reader = hire(&w, "reader").await;
            if with {
                bind(&w, f, reader).await;
                subscribed(&w, f, reader, (true, true, false)).await;
            }
            let out = page(&mut w, f, &posts()).await;
            assert!(!out.lost_right.contains(&reader), "a feed thread's subscription is not a lost right");
            seen.push((all_rows(&w, f, None, Some("reader")).await, out.lost_right));
            let own = all_rows(&w, f, Some("reader"), None).await;
            assert_eq!(own.len(), if with { 7 } else { 0 }, "{flags:?}: the feed thread's agent gets the feed's posts: {own:?}");
        }
        assert!(!seen[0].0.is_empty());
        assert_eq!(seen[0], seen[1], "{flags:?}: the others' rows with and without the feed thread");
    }
}

/// What the agent of a feed thread gets by its own flags: a mention of the org and a reply to a post IT wrote are
/// references; a reply to a holder's or a weak link's post is not. And a reply to its post is none for the holders.
#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn only_replies_to_its_own_posts_count_for_a_feed_thread_and_for_nobody_else() {
    let mut w = world(json!({ "org_inbox_multi_holder": true })).await;
    let f = feed(&w).await;
    let (reader, second) = (hire(&w, "reader").await, hire(&w, "second").await);
    for a in [reader, second] {
        bind(&w, f, a).await;
        subscribed(&w, f, a, (false, true, false)).await;
    }
    let mut all = posts();
    all.push(post(18, US, None));
    wrote(&w, f, reader, "p18", true).await;
    all.push(says(19, "to the reader", Some("p18")));
    page(&mut w, f, &all).await;

    let wakes = |rows: &[Row]| rows.iter().filter(|r| r.3).map(|r| r.1.clone()).collect::<Vec<_>>();
    let mine = all_rows(&w, f, Some("reader"), None).await;
    assert_eq!(wakes(&mine), ["p12", "p19"], "passive: the mention and the reply to its own post wake it: {mine:?}");
    assert!(!mine.iter().any(|r| r.1 == "p18"), "its own post doesn't come back to it: {mine:?}");
    assert_eq!(mine.last().unwrap().5.as_deref(), Some("p18"), "the row says which post was answered");
    let other = all_rows(&w, f, Some("second"), None).await;
    assert_eq!(wakes(&other), ["p12"], "another agent's feed thread: the reply isn't to its post: {other:?}");
    // `plain`, a passive holder: woken by the mention and the reply to a holder's post, not by the one to the reader's
    let plain = all_rows(&w, f, Some("plain"), None).await;
    assert_eq!(wakes(&plain), ["p12", "p13"], "{plain:?}");
    assert_eq!(plain.iter().find(|r| r.1 == "p19").map(|r| (r.3, r.5.clone())), Some((false, None)), "a reply to a feed thread's post is a plain post for a holder");

    // the thread closed: what it wrote stays its own, and a reply still counts for no holder
    w.c.execute("UPDATE ot.hub_feed_links SET ended_at = now()", &[]).await.unwrap();
    page(&mut w, f, &[says(20, "late", Some("p18"))]).await;
    let plain = all_rows(&w, f, Some("plain"), None).await;
    assert_eq!(plain.last().map(|r| (r.1.as_str(), r.3)), Some(("p20", false)), "{plain:?}");
}

/// With `references_only` the posts wait for a reference, as for a holder; the org's value limits a feed thread too.
#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn references_only_and_the_orgs_limit_hold_a_feed_threads_posts() {
    for org_wide in [false, true] {
        let mut w = world(json!({ "org_inbox_multi_holder": true })).await;
        let f = feed(&w).await;
        let reader = hire(&w, "reader").await;
        bind(&w, f, reader).await;
        subscribed(&w, f, reader, (true, true, !org_wide)).await;
        w.c.execute("UPDATE ot.hub_feeds SET org_references_only = $2 WHERE id = $1", &[&f, &org_wide]).await.unwrap();
        page(&mut w, f, &posts()).await;
        let held: Vec<(String, bool)> = all_rows(&w, f, Some("reader"), None).await.into_iter().map(|r| (r.1, r.6)).collect();
        let free: Vec<&str> = held.iter().filter(|r| !r.1).map(|r| r.0.as_str()).collect();
        assert_eq!(free, ["p12"], "org-wide {org_wide}: only the mention comes; a reply to a holder's post waits: {held:?}");
    }
}

/// A weak link's replies come with a holder's subscription, never with a feed thread's alone: an org that nobody of the
/// mailbox has subscribed delivers a weak link nothing, as before.
#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_feed_thread_alone_brings_the_weak_link_no_replies() {
    let mut w = world(json!({ "org_inbox_multi_holder": true })).await;
    let f = feed(&w).await;
    w.c.execute("UPDATE ot.hub_feed_agent_subs SET ended_at = now()", &[]).await.unwrap();
    let reader = hire(&w, "reader").await;
    bind(&w, f, reader).await;
    subscribed(&w, f, reader, (true, true, false)).await;
    page(&mut w, f, &posts()).await;
    assert!(all_rows(&w, f, None, Some("reader")).await.is_empty(), "only the feed thread's agent has rows");
    assert_eq!(all_rows(&w, f, Some("reader"), None).await.len(), 7);
}

/// A weak link's reply that waits goes when the last mailbox subscription ends, also while a feed thread keeps the org
/// subscribed; the feed thread's own rows stay.
#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn the_mailbox_leaving_takes_the_weak_links_replies_and_leaves_the_feed_thread() {
    use crate::domain::ops::Actor;
    let mut w = world(json!({ "org_inbox_multi_holder": true })).await;
    let f = feed(&w).await;
    w.c.execute("UPDATE ot.hub_feed_agent_subs SET ended_at = now() WHERE agent_id = $1", &[&w.ids["helper"]]).await.unwrap();
    let reader = hire(&w, "reader").await;
    bind(&w, f, reader).await;
    subscribed(&w, f, reader, (true, true, false)).await;
    page(&mut w, f, &posts()).await;
    assert_eq!(all_rows(&w, f, Some("scout"), None).await.len(), 1, "a holder is subscribed: the weak link's reply came");
    let build = hub_feeds::FeedRef { hub: "h1".into(), hub_id: "96f6f4261c2b4a5d9e8f0123456789ab".into(), slug: "build".into() };
    let (front, plain) = (w.ids["front"], w.ids["plain"]);
    hub_feeds::unsubscribe(&w.e, w.org, &Actor::Agent { id: front, name: "front".into() }, front, &build).await.unwrap();
    assert_eq!(all_rows(&w, f, Some("scout"), None).await.len(), 1, "plain still holds the mailbox's subscription");
    let left = hub_feeds::unsubscribe(&w.e, w.org, &Actor::Agent { id: plain, name: "plain".into() }, plain, &build).await.unwrap();
    assert!(!left.org_unsubscribed_now, "the feed thread keeps the org subscribed on the hub");
    assert!(all_rows(&w, f, Some("scout"), None).await.is_empty(), "no mailbox subscription: the weak link's waiting reply goes");
    assert_eq!(all_rows(&w, f, Some("reader"), None).await.len(), 7, "the feed thread's own rows stay");
}

/// Who counts as the mailbox's when the last holder leaves is who `hub_feeds::standing` calls a holder: not a top-level
/// agent beside a holder, nor an agent whose mailbox grant is paused. Subscribed through a feed thread, they keep the
/// weak link's waiting reply no longer than anybody else's feed thread.
#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_top_level_agent_beside_a_holder_or_a_paused_holder_is_no_mailbox_subscription() {
    use crate::domain::ops::Actor;
    for who in ["boss", "plain"] {
        let mut w = world(json!({ "org_inbox_multi_holder": true })).await;
        let f = feed(&w).await;
        let agent = w.ids[who];
        w.c.execute("UPDATE ot.hub_feed_agent_subs SET ended_at = now() WHERE agent_id <> $1", &[&w.ids["front"]]).await.unwrap();
        w.c.execute("UPDATE ot.audiences SET paused = true WHERE grantee = 'plain'", &[]).await.unwrap();
        bind(&w, f, agent).await;
        subscribed(&w, f, agent, (true, true, false)).await;
        assert_ne!(hub_feeds::right(&w.e, w.org, agent).await.unwrap(), Some(Right::Holder), "{who}");
        page(&mut w, f, &posts()).await;
        assert_eq!(all_rows(&w, f, Some("scout"), None).await.len(), 1, "{who}: front, a holder, is subscribed");
        let build = hub_feeds::FeedRef { hub: "h1".into(), hub_id: "96f6f4261c2b4a5d9e8f0123456789ab".into(), slug: "build".into() };
        let front = w.ids["front"];
        hub_feeds::unsubscribe(&w.e, w.org, &Actor::Agent { id: front, name: "front".into() }, front, &build).await.unwrap();
        assert!(all_rows(&w, f, Some("scout"), None).await.is_empty(), "{who}: the last holder left, so the weak link's waiting reply goes");
    }
}

/// The org's gates and a lost mailbox: a closed mailbox writes no rows for a feed thread, the kill switch writes them to
/// wait, and an agent that loses the org mailbox keeps its subscription where it has a feed thread and loses the others.
#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn the_orgs_gates_hold_a_feed_thread_and_a_lost_mailbox_leaves_it() {
    let mut w = world(json!({ "org_inbox_multi_holder": true })).await;
    let f = feed(&w).await;
    let reader = hire(&w, "reader").await;
    bind(&w, f, reader).await;
    subscribed(&w, f, reader, (true, true, false)).await;
    w.c.execute("UPDATE ot.orgs SET settings = settings || '{\"org_inbox_enabled\": false}' WHERE id = $1", &[&w.org]).await.unwrap();
    page(&mut w, f, &[says(11, "closed", None)]).await;
    assert!(all_rows(&w, f, Some("reader"), None).await.is_empty(), "a closed org mailbox");
    w.c.execute("UPDATE ot.orgs SET settings = settings || '{\"org_inbox_enabled\": true}', killswitch = '{}' WHERE id = $1", &[&w.org]).await.unwrap();
    page(&mut w, f, &[says(12, "switched off", None)]).await;
    assert_eq!(all_rows(&w, f, Some("reader"), None).await.len(), 1, "under the kill switch the row is written and waits");
    w.c.execute("UPDATE ot.orgs SET killswitch = NULL WHERE id = $1", &[&w.org]).await.unwrap();

    // front, a holder, has a feed thread with `build` and is subscribed to `other` as a holder only
    let front = w.ids["front"];
    bind(&w, f, front).await;
    let other: i64 = w
        .c
        .query_one("INSERT INTO ot.hub_feeds (org_id, hub, hub_id, slug) VALUES ($1, 'h1', '96f6f4261c2b4a5d9e8f0123456789ab', 'other') RETURNING id", &[&w.org])
        .await
        .unwrap()
        .get(0);
    subscribed(&w, other, front, (true, true, false)).await;
    w.c.execute("UPDATE ot.audiences SET revoked_at = now() WHERE grantee = 'front'", &[]).await.unwrap();
    hub_feeds::standing_ending(&w.e, w.org, front).await.unwrap();
    let live: Vec<i64> = w
        .c
        .query("SELECT feed_id FROM ot.hub_feed_agent_subs WHERE agent_id = $1 AND ended_at IS NULL", &[&front])
        .await
        .unwrap()
        .iter()
        .map(|r| r.get(0))
        .collect();
    assert_eq!(live, [f], "the subscription with a feed thread stays, the mailbox's other one ends");
    page(&mut w, f, &[says(13, "after", None)]).await;
    assert!(all_rows(&w, f, Some("front"), None).await.iter().any(|r| r.1 == "p13"), "and goes on receiving");
}

/// The digest pass writes the feed thread's digest beside the holder's, each from its own rows.
#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn the_digest_pass_writes_a_feed_threads_digest() {
    let mut w = world(json!({ "org_inbox_multi_holder": true })).await;
    let f = feed(&w).await;
    let reader = hire(&w, "reader").await;
    bind(&w, f, reader).await;
    subscribed(&w, f, reader, (false, false, false)).await;
    page(&mut w, f, &[says(11, "news for all", None)]).await;
    crate::domain::hub_feed_digests::pending_without_waking(&w.e, w.org).await.unwrap();
    let mails: Vec<(String, bool, bool)> = w
        .c
        .query("SELECT recipient_name, notice, strpos(body, 'news for all') > 0 FROM ot.mail WHERE org_id = $1 AND kind = 'feed' AND state = 'pending' ORDER BY recipient_name", &[&w.org])
        .await
        .unwrap()
        .iter()
        .map(|r| (r.get(0), r.get(1), r.get(2)))
        .collect();
    assert_eq!(mails, [("front".into(), false, true), ("plain".into(), true, true), ("reader".into(), true, true)], "each by its own flags");
    let live: i64 = w.c.query_one("SELECT count(*) FROM ot.hub_feed_agent_subs WHERE agent_id = $1 AND ended_at IS NULL", &[&reader]).await.unwrap().get(0);
    assert_eq!(live, 1, "the pass ends nothing of the feed thread's");
}
