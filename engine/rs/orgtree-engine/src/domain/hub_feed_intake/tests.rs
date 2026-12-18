//! The delivery intake (interface section 3): a page of delivered changes goes into the post store and the outbox
//! in one transaction. Who gets a row, and how: subscribed holders above their own starting point, never the
//! writer, quietly for the org's own posts and passive subscriptions, nothing already read, nothing the lockdown
//! drops, replies to a weak link's own posts; deduplicated by post and recipient. Same isolated
//! `orginbox_queue_fixture` database as `orginbox::queue_tests`; run them one at a time:
//! `cargo test -p orgtree-engine --bin orgtree-engine -- --ignored --test-threads=1 domain::hub_feed_intake`.
use serde_json::json;

use super::*;
use crate::domain::hub_feeds::rights_tests::{world, World};
use crate::net::feeds::{WChange, WPost, WReaction};

pub(crate) const US: &str = "us.9";

#[nolog]
pub(crate) fn post(seq: u64, from: &str, reply_to: Option<&str>) -> WChange {
    WChange::Post(WPost {
        id: format!("p{seq}"),
        seq,
        from: from.into(),
        author_ref: None,
        at: chrono::DateTime::parse_from_rfc3339("2026-12-17T10:00:00Z").unwrap().with_timezone(&chrono::Utc) + chrono::Duration::minutes(seq as i64),
        body: format!("post {seq}"),
        body_bytes: None,
        reply_to: reply_to.map(str::to_string),
        files: Vec::new(),
        reactions: Vec::new(),
        read: Some(false),
    })
}

/// Feed `build` on hub `h1`, the org subscribed. `front` (holder) wakeful from 0; `plain` (holder) passive from 5
/// with post 9 read; `helper` subscribed with no right at all; `scout` a weak link. `front` wrote post 7 and
/// `scout` post 10; post 8 is the org's own, recorded by nobody.
#[nolog]
pub(crate) async fn feed(w: &World) -> i64 {
    w.grant("front", "@extern").await;
    w.grant("plain", "@extern").await;
    w.grant("scout", "@extern-weak").await;
    let f: i64 = w
        .c
        .query_one("INSERT INTO ot.hub_feeds (org_id, hub, hub_id, slug) VALUES ($1, 'h1', '96f6f4261c2b4a5d9e8f0123456789ab', 'build') RETURNING id", &[&w.org])
        .await
        .unwrap()
        .get(0);
    w.c.execute("INSERT INTO ot.hub_feed_org_subs (feed_id, org_id, state, start) VALUES ($1, $2, 'on', 0)", &[&f, &w.org]).await.unwrap();
    for (who, wake, start) in [("front", true, 0i64), ("plain", false, 5), ("helper", true, 0)] {
        w.c.execute("INSERT INTO ot.hub_feed_agent_subs (org_id, feed_id, agent_id, wake, start) VALUES ($1, $2, $3, $4, $5)", &[&w.org, &f, &w.ids[who], &wake, &start])
            .await
            .unwrap();
    }
    w.c.execute("INSERT INTO ot.hub_feed_marks (feed_id, agent_id, lo, hi) VALUES ($1, $2, 9, 9)", &[&f, &w.ids["plain"]]).await.unwrap();
    for (who, op, p) in [("front", "op-7", "p7"), ("scout", "op-10", "p10")] {
        w.c.execute(
            "INSERT INTO ot.hub_feed_sent (org_id, feed_id, hub, slug, agent_id, agent_name, op, state, post_id) VALUES ($1, $2, 'h1', 'build', $3, $4, $5, 'sent', $6)",
            &[&w.org, &f, &w.ids[who], &who, &op, &p],
        )
        .await
        .unwrap();
    }
    f
}

#[nolog]
pub(crate) async fn rows(w: &World, f: i64) -> Vec<(String, String, String, bool)> {
    w.c.query(
        "SELECT a.name, p.post_id, d.why, d.wake FROM ot.hub_feed_deliveries d JOIN ot.agents a ON a.id = d.agent_id JOIN ot.hub_feed_posts p ON p.id = d.post_row
          WHERE d.feed_id = $1 ORDER BY a.name, p.seq",
        &[&f],
    )
    .await
    .unwrap()
    .iter()
    .map(|r| (r.get(0), r.get(1), r.get(2), r.get(3)))
    .collect()
}

#[nolog]
fn row(who: &str, post: &str, why: &str, wake: bool) -> (String, String, String, bool) {
    (who.into(), post.into(), why.into(), wake)
}

#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_page_reaches_exactly_the_agents_it_should() {
    let mut w = world(json!({ "org_inbox_multi_holder": true })).await;
    let f = feed(&w).await;
    let cx = Ctx { org: w.org, hub: "h1".into(), addr: US.into() };
    let page = vec![
        post(5, "bob.1", None),
        post(6, "bob.1", None),
        post(7, US, None),
        post(8, US, None),
        post(9, "bob.1", None),
        post(10, US, None),
        post(11, "bob.1", Some("p10")),
    ];
    let e = w.e.clone();
    let tx = w.c.transaction().await.unwrap();
    let got = apply(&e, &tx, &cx, f, &page, &[]).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(got.rows, 12);
    assert_eq!(
        rows(&w, f).await,
        vec![
            row("front", "p5", "post", true),
            row("front", "p6", "post", true),
            row("front", "p8", "post", false),
            row("front", "p9", "post", true),
            row("front", "p10", "post", false),
            row("front", "p11", "post", true),
            row("plain", "p6", "post", false),
            row("plain", "p7", "post", false),
            row("plain", "p8", "post", false),
            row("plain", "p10", "post", false),
            row("plain", "p11", "post", false),
            row("scout", "p11", "reply", true),
        ],
        "front never gets its own p7; plain nothing at or below its start nor what it read; helper has no right; the \
         org's own posts are quiet; scout gets the reply to its own post, waking as the org's wakeful subscription does"
    );
    let (head, ours): (Option<i64>, i64) = w
        .c
        .query_one("SELECT f.head, (SELECT count(*) FROM ot.hub_feed_posts p WHERE p.feed_id = f.id AND p.ours) FROM ot.hub_feeds f WHERE f.id = $1", &[&f])
        .await
        .map(|r| (r.get(0), r.get(1)))
        .unwrap();
    assert_eq!((head, ours), (Some(11), 3));

    // the same page again (a retry, or a rebuild after a reset) adds nothing
    let tx = w.c.transaction().await.unwrap();
    assert_eq!(apply(&e, &tx, &cx, f, &page, &[]).await.unwrap().rows, 0);
    tx.commit().await.unwrap();
    let n: i64 = w.c.query_one("SELECT count(*) FROM ot.hub_feed_posts WHERE feed_id = $1", &[&f]).await.unwrap().get(0);
    assert_eq!(n, 7);
}

#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn withdrawals_reactions_metadata_and_the_lockdown() {
    let mut w = world(json!({ "org_inbox_multi_holder": true })).await;
    let f = feed(&w).await;
    let cx = Ctx { org: w.org, hub: "h1".into(), addr: US.into() };
    let e = w.e.clone();
    let tx = w.c.transaction().await.unwrap();
    apply(&e, &tx, &cx, f, &[post(5, "bob.1", None), post(6, "bob.1", None)], &[]).await.unwrap();
    let got = apply(
        &e,
        &tx,
        &cx,
        f,
        &[
            WChange::Removed { post_id: "p6".into(), seq: Some(6) },
            WChange::Reactions { post_id: "p5".into(), reactions: Some(vec![WReaction { emoji: "👍".into(), count: 1, actors: vec!["ann.2".into()] }]) },
            WChange::Name { at: None },
        ],
        &[],
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
    assert!(got.meta, "a name or picture change asks for the feed's metadata again");
    let (removed, reactions): (bool, serde_json::Value) = w
        .c
        .query_one(
            "SELECT (SELECT removed_at IS NOT NULL FROM ot.hub_feed_posts WHERE feed_id = $1 AND post_id = 'p6'),
                    (SELECT reactions FROM ot.hub_feed_posts WHERE feed_id = $1 AND post_id = 'p5')",
            &[&f],
        )
        .await
        .map(|r| (r.get(0), r.get(1)))
        .unwrap();
    assert!(removed);
    assert_eq!(reactions, json!([{ "emoji": "👍", "count": 1, "actors": ["ann.2"] }]));

    // in lockdown an outside post is stored but reaches nobody; the org's own still does, quietly
    w.c.execute("INSERT INTO ot.net_lockdown (org_id, user_mode) VALUES ($1, 'on')", &[&w.org]).await.unwrap();
    let tx = w.c.transaction().await.unwrap();
    let got = apply(&e, &tx, &cx, f, &[post(12, "bob.1", None), post(13, US, None)], &[]).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(got.rows, 2);
    let late: Vec<_> = rows(&w, f).await.into_iter().filter(|r| r.1 == "p12" || r.1 == "p13").collect();
    assert_eq!(late, vec![row("front", "p13", "post", false), row("plain", "p13", "post", false)]);
}

#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn an_unreadable_item_is_never_claimed_as_covered() {
    let mut w = world(json!({ "org_inbox_multi_holder": true })).await;
    let f = feed(&w).await;
    let cx = Ctx { org: w.org, hub: "h1".into(), addr: US.into() };
    w.c.execute("INSERT INTO ot.hub_feed_coverage (feed_id, lo, hi, below_cursor, scope_gen) VALUES ($1, 1, 20, 'B1', 0)", &[&f]).await.unwrap();
    let e = w.e.clone();
    async fn cover(c: &tokio_postgres::Client, f: i64) -> Vec<(i64, i64, Option<String>)> {
        c.query("SELECT lo, hi, below_cursor FROM ot.hub_feed_coverage WHERE feed_id = $1 ORDER BY lo", &[&f])
            .await
            .unwrap()
            .iter()
            .map(|r| (r.get::<_, i64>(0), r.get::<_, i64>(1), r.get::<_, Option<String>>(2)))
            .collect::<Vec<_>>()
    }
    let lost = [crate::net::feeds::Unreadable { kind: "post", id: Some("p12".into()), seq: Some(12) }];
    let tx = w.c.transaction().await.unwrap();
    let got = apply(&e, &tx, &cx, f, &[], &lost).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(got.lost, lost.to_vec());
    assert_eq!(cover(&w.c, f).await, vec![(1, 11, Some("B1".into())), (13, 20, None)], "the range around it stays; nothing claims post 12");
    let tx = w.c.transaction().await.unwrap();
    apply(&e, &tx, &cx, f, &[], &[crate::net::feeds::Unreadable { kind: "removed", id: None, seq: None }]).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(cover(&w.c, f).await, vec![], "a lost item with no sequence could be anywhere: nothing stays claimed");
}

#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn an_agent_that_stops_being_a_holder_is_unsubscribed() {
    // K37 (lead mdc938adaad71): a subscribed top-level agent, then a second holder appointed; the next post
    let mut w = world(json!({})).await;
    let f: i64 = w
        .c
        .query_one("INSERT INTO ot.hub_feeds (org_id, hub, hub_id, slug) VALUES ($1, 'h1', '96f6f4261c2b4a5d9e8f0123456789ab', 'build') RETURNING id", &[&w.org])
        .await
        .unwrap()
        .get(0);
    w.c.execute("INSERT INTO ot.hub_feed_org_subs (feed_id, org_id, state, start) VALUES ($1, $2, 'on', 0)", &[&f, &w.org]).await.unwrap();
    let boss = w.ids["boss"];
    w.c.execute("INSERT INTO ot.hub_feed_agent_subs (org_id, feed_id, agent_id, wake, start) VALUES ($1, $2, $3, true, 0)", &[&w.org, &f, &boss]).await.unwrap();
    assert_eq!(hub_feeds::right(&w.e, w.org, boss).await.unwrap(), Some(Right::Holder), "a top-level agent while nobody holds the mailbox");
    w.grant("front", "@extern").await;
    let cx = Ctx { org: w.org, hub: "h1".into(), addr: US.into() };
    let e = w.e.clone();
    let tx = w.c.transaction().await.unwrap();
    let got = apply(&e, &tx, &cx, f, &[post(1, "bob.1", None)], &[]).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!((got.rows, got.lost_right.clone()), (0, vec![boss]), "no row, and the agent reported without the right");
    // the drain ends its subscriptions after the page's commit, in a transaction of its own (K54, lead m83bb2763986a)
    hub_feeds::standing_ending(&e, w.org, boss).await.unwrap();
    let (why, org_state): (Option<String>, String) = w
        .c
        .query_one(
            "SELECT (SELECT ended_why FROM ot.hub_feed_agent_subs WHERE agent_id = $2), (SELECT state FROM ot.hub_feed_org_subs WHERE feed_id = $1)",
            &[&f, &boss],
        )
        .await
        .map(|r| (r.get(0), r.get(1)))
        .unwrap();
    assert_eq!((why.as_deref(), org_state.as_str()), (Some("right lost"), "leaving"), "the last one gone, the org leaves");

    // a right that comes back restores nothing
    w.c.execute("UPDATE ot.audiences SET revoked_at = now() WHERE org_id = $1 AND grantee = 'front'", &[&w.org]).await.unwrap();
    let tx = w.c.transaction().await.unwrap();
    let got = apply(&e, &tx, &cx, f, &[post(2, "bob.1", None)], &[]).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!((got.rows, got.lost_right.len()), (0, 0));

    // any feed call by such an agent ends its subscriptions too: subscribed again as a holder, then not
    w.c.execute("INSERT INTO ot.hub_feed_agent_subs (org_id, feed_id, agent_id, wake, start) VALUES ($1, $2, $3, true, 2)", &[&w.org, &f, &boss]).await.unwrap();
    w.grant("front", "@extern").await;
    assert_eq!(hub_feeds::require(&w.e, w.org, boss, hub_feeds::Need::Inspect).await.unwrap(), Right::Weak, "a weak link may still inspect");
    let live: i64 = w.c.query_one("SELECT count(*) FROM ot.hub_feed_agent_subs WHERE agent_id = $1 AND ended_at IS NULL", &[&boss]).await.unwrap().get(0);
    assert_eq!(live, 0, "and its subscription ended at the call");
}

#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn feed_news_marks_the_drains_due_before_its_cursor_moves() {
    let mut w = world(json!({ "org_inbox_multi_holder": true })).await;
    let mut ids = std::collections::BTreeMap::new();
    for slug in ["build", "ops", "quiet", "other"] {
        let f: i64 = w
            .c
            .query_one("INSERT INTO ot.hub_feeds (org_id, hub, hub_id, slug) VALUES ($1, 'h1', '96f6f4261c2b4a5d9e8f0123456789ab', $2) RETURNING id", &[&w.org, &slug])
            .await
            .unwrap()
            .get(0);
        if slug != "other" {
            w.c.execute("INSERT INTO ot.hub_feed_org_subs (feed_id, org_id, state, start) VALUES ($1, $2, 'on', 0)", &[&f, &w.org]).await.unwrap();
        }
        ids.insert(slug, f);
    }
    async fn due(c: &tokio_postgres::Client, org: i64) -> Vec<String> {
        c.query("SELECT f.slug FROM ot.hub_feed_org_subs o JOIN ot.hub_feeds f ON f.id = o.feed_id WHERE o.org_id = $1 AND o.due_at IS NOT NULL ORDER BY f.slug", &[&org])
            .await
            .unwrap()
            .iter()
            .map(|r| r.get::<_, String>(0))
            .collect::<Vec<_>>()
    }
    async fn cursor(c: &tokio_postgres::Client, org: i64) -> Option<String> {
        c.query_opt("SELECT cursor FROM ot.hub_feed_news WHERE org_id = $1 AND hub = 'h1'", &[&org]).await.unwrap().map(|r| r.get::<_, String>(0))
    }
    use crate::net::feeds::{Hint, WNews};
    let news = WNews {
        cursor: "N3".into(),
        changes: vec![("build".into(), Hint::Dirty), ("ops".into(), Hint::Refresh), ("other".into(), Hint::Dirty), ("nobody".into(), Hint::State)],
        more: false,
        reset: false,
        unreadable: 0,
    };
    let tx = w.c.transaction().await.unwrap();
    note_news(&tx, w.org, "h1", &news).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(due(&w.c, w.org).await, vec!["build", "ops"], "only the subscribed feeds it names; an unknown feed is ignored");
    assert_eq!(cursor(&w.c, w.org).await.as_deref(), Some("N3"));
    let gen: i64 = w.c.query_one("SELECT scope_gen FROM ot.hub_feeds WHERE id = $1", &[&ids["ops"]]).await.unwrap().get(0);
    assert_eq!(gen, 1, "refresh: the org's view changed, older cursors are refused");

    w.c.execute("UPDATE ot.hub_feed_org_subs SET due_at = NULL WHERE org_id = $1", &[&w.org]).await.unwrap();
    let tx = w.c.transaction().await.unwrap();
    note_news(&tx, w.org, "h1", &WNews { cursor: "".into(), changes: vec![], more: false, reset: true, unreadable: 0 }).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(due(&w.c, w.org).await, vec!["build", "ops", "quiet"], "a reset makes every subscribed feed due");
    assert_eq!(cursor(&w.c, w.org).await.as_deref(), Some(""));

    w.c.execute("UPDATE ot.hub_feed_org_subs SET due_at = NULL WHERE org_id = $1", &[&w.org]).await.unwrap();
    let tx = w.c.transaction().await.unwrap();
    note_news(&tx, w.org, "h1", &WNews { cursor: "N4".into(), changes: vec![("quiet".into(), Hint::Gone)], more: false, reset: false, unreadable: 1 }).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(due(&w.c, w.org).await, vec!["build", "ops", "quiet"], "a hint that could not be read could be any feed's");
    let gone: bool = w.c.query_one("SELECT gone_at IS NOT NULL FROM ot.hub_feeds WHERE id = $1", &[&ids["quiet"]]).await.unwrap().get(0);
    assert!(gone);
}

/// K44 (lead m61c1fcd4597c): a post that arrives under the kill switch waits as a row for each subscribed holder,
/// by its right with the switch left out, so the release can make the digest (C2's writer); a reply to a weak
/// link's own post waits the same way. The switch ends nothing (K37): `helper`, with no right, stays subscribed
/// until a pass with the gates open.
#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_post_under_the_kill_switch_waits_as_a_row() {
    let mut w = world(json!({ "org_inbox_multi_holder": true })).await;
    let f = feed(&w).await;
    w.c.execute("UPDATE ot.orgs SET killswitch = '{\"by\": \"user\"}' WHERE id = $1", &[&w.org]).await.unwrap();
    let cx = Ctx { org: w.org, hub: "h1".into(), addr: US.into() };
    let e = w.e.clone();
    let tx = w.c.transaction().await.unwrap();
    let got = apply(&e, &tx, &cx, f, &[post(12, "bob.1", Some("p10"))], &[]).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(
        rows(&w, f).await,
        vec![row("front", "p12", "post", true), row("plain", "p12", "post", false), row("scout", "p12", "reply", true)],
        "under the switch the rows are written and wait"
    );
    assert_eq!((got.rows, got.lost_right.len()), (3, 0), "and nothing is ended under a gate");
    let live: i64 = w.c.query_one("SELECT count(*) FROM ot.hub_feed_agent_subs WHERE feed_id = $1 AND ended_at IS NULL", &[&f]).await.unwrap().get(0);
    assert_eq!(live, 3);
    let pending: i64 = w.c.query_one("SELECT count(*) FROM ot.hub_feed_deliveries WHERE feed_id = $1 AND state = 'pending'", &[&f]).await.unwrap().get(0);
    assert_eq!(pending, 3, "pending until the release takes them");
}

/// Lead m3e995b728e92 (3): a withdrawn post's rows still waiting (a hold: Do not disturb, the kill switch) go with
/// it in the page's transaction, so a digest made later can't show it; a row already taken stays, so nothing is
/// delivered twice if the post comes back.
#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_withdrawn_post_takes_its_waiting_rows_with_it() {
    let mut w = world(json!({ "org_inbox_multi_holder": true })).await;
    let f = feed(&w).await;
    let cx = Ctx { org: w.org, hub: "h1".into(), addr: US.into() };
    let e = w.e.clone();
    let tx = w.c.transaction().await.unwrap();
    apply(&e, &tx, &cx, f, &[post(5, "bob.1", None), post(6, "bob.1", None)], &[]).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(rows(&w, f).await, vec![row("front", "p5", "post", true), row("front", "p6", "post", true), row("plain", "p6", "post", false)]);
    // front's p5 already went into a digest
    w.c.execute(
        "UPDATE ot.hub_feed_deliveries d SET state = 'taken' FROM ot.hub_feed_posts p WHERE p.id = d.post_row AND d.agent_id = $1 AND p.post_id = 'p5'",
        &[&w.ids["front"]],
    )
    .await
    .unwrap();
    let gone = vec![WChange::Removed { post_id: "p5".into(), seq: Some(5) }, WChange::Removed { post_id: "p6".into(), seq: Some(6) }];
    let tx = w.c.transaction().await.unwrap();
    apply(&e, &tx, &cx, f, &gone, &[]).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(rows(&w, f).await, vec![row("front", "p5", "post", true)], "the waiting rows are gone; the taken one stays");
}
