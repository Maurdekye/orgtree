//! The subscription flags in the intake (K55, design rev 17; interface 8.1, 8.3, 8.9): which posts reference the
//! org (the shared fixture's reply cases, decided on a real store), what `apply` writes on each row (`ref_mention`,
//! `ref_reply_to`, `held`) and how it wakes: not the org's own, and `wake` or (`wake_on_reference` and a reference);
//! under an effective `references_only` (the agent's own or the org's) a post that is no reference is written held
//! with wake false. A reply row to a weak link carries no reference fields and is never held (design 6.2). Same
//! isolated `orginbox_queue_fixture` database as the other intake tests; run them one at a time:
//! `cargo test -p orgtree-engine --bin orgtree-engine -- --ignored --test-threads=1 domain::hub_feed_intake`.
use serde_json::json;

use super::reference::reference;
use super::tests::{feed, post, US};
use super::*;
use crate::domain::hub_feeds::rights_tests::{world, World};
use crate::net::feeds::WChange;

/// A post of `post` with its own text.
#[nolog]
fn said(seq: u64, from: &str, reply_to: Option<&str>, body: &str) -> WChange {
    let mut c = post(seq, from, reply_to);
    if let WChange::Post(p) = &mut c {
        p.body = body.into();
    }
    c
}

/// One agent's rows: (post, wake, ref_mention, ref_reply_to, held), by seq.
#[nolog]
async fn flag_rows(w: &World, f: i64, who: &str) -> Vec<(String, bool, bool, Option<String>, bool)> {
    w.c.query(
        "SELECT p.post_id, d.wake, d.ref_mention, d.ref_reply_to, d.held FROM ot.hub_feed_deliveries d JOIN ot.hub_feed_posts p ON p.id = d.post_row
          WHERE d.feed_id = $1 AND d.agent_id = $2 ORDER BY p.seq",
        &[&f, &w.ids[who]],
    )
    .await
    .unwrap()
    .iter()
    .map(|r| (r.get(0), r.get(1), r.get(2), r.get(3), r.get(4)))
    .collect()
}

#[nolog]
fn r(post: &str, wake: bool, mention: bool, reply_to: Option<&str>, held: bool) -> (String, bool, bool, Option<String>, bool) {
    (post.into(), wake, mention, reply_to.map(str::to_string), held)
}

/// Applies one page in its own transaction.
#[nolog]
async fn page(w: &mut World, f: i64, changes: &[WChange]) -> Applied {
    let cx = Ctx { org: w.org, hub: "h1".into(), addr: US.into() };
    let e = w.e.clone();
    let tx = w.c.transaction().await.unwrap();
    let got = apply(&e, &tx, &cx, f, changes, &[]).await.unwrap();
    tx.commit().await.unwrap();
    got
}

/// The shared fixture's reply cases (`testdata/feed-reference-fixture.json`), decided on a real store: `front` (a
/// holder) wrote p7, `scout` (a weak link) p10, `mute` (no right at all) p20; p8 is the org's own with no recorded
/// writer, p5 someone else's.
#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn every_reply_case_of_the_shared_fixture() {
    let mut w = world(json!({ "org_inbox_multi_holder": true })).await;
    let f = feed(&w).await;
    // an agent with no right at all: under `boss` with no grant, as `plain` is before `feed` grants it (`helper`, under a
    // top-level project that holds nothing, is a weak link here: rights_tests)
    let mute: i64 = w
        .c
        .query_one(
            "INSERT INTO ot.agents(org_id,name,parent_id,kind,tier,state,scope,born) VALUES($1,'mute',$2,'agent','sol','live','{}','2026-12-17') RETURNING id",
            &[&w.org, &w.ids["boss"]],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(crate::domain::hub_feeds::right_past_switch(&w.e, &w.c, w.org, mute).await.unwrap(), None, "mute has no right");
    w.c.execute(
        "INSERT INTO ot.hub_feed_sent (org_id, feed_id, hub, slug, agent_id, agent_name, op, state, post_id) VALUES ($1, $2, 'h1', 'build', $3, 'mute', 'op-20', 'sent', 'p20')",
        &[&w.org, &f, &mute],
    )
    .await
    .unwrap();
    // the parents in the store, as the hub showed them
    page(&mut w, f, &[post(5, "bob.1", None), post(7, US, None), post(8, US, None), post(10, US, None), post(20, US, None)]).await;
    let fixture: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/testdata/feed-reference-fixture.json")).unwrap()).unwrap();
    let cases = fixture["reply"].as_array().unwrap();
    assert_eq!(cases.len(), 8);
    let e = w.e.clone();
    for (i, c) in cases.iter().enumerate() {
        let parent = match (c["parent"].as_str(), c["writer"].as_str()) {
            (Some("sent"), Some("holder")) => Some("p7"),
            (Some("sent"), Some("none")) => Some("p20"),
            (Some("sent"), Some("weak")) => Some("p10"),
            (Some("ours_unrecorded"), _) => Some("p8"),
            (Some("other"), _) => Some("p5"),
            (None, _) => None,
            other => panic!("case {i}: unknown parent {other:?}"),
        };
        let ours = c["ours"].as_bool().unwrap_or(false);
        let from = if ours { US } else { "bob.1" };
        let text = c["text"].as_str().map(|t| t.replace("lee.0b93f2", US)).unwrap_or_else(|| "a post".into());
        let WChange::Post(p) = said(100 + i as u64, from, parent, &text) else { unreachable!() };
        let tx = w.c.transaction().await.unwrap();
        let got = reference(&e, &tx, w.org, f, US, &p, ours).await.unwrap();
        tx.rollback().await.unwrap();
        assert_eq!(got.is_some(), c["reference"].as_bool().unwrap(), "case {i}: {}: {got:?}", c["case"]);
        if let Some(g) = got {
            assert_eq!(g.reply_to.as_deref(), parent, "case {i}: the reference names the org's post");
        }
    }
}

/// With today's flags (`wake_on_reference` on, `references_only` off): a reference wakes a passive subscription and
/// its row says why; nothing is held; a reply to a weak link's post is an ordinary post for the subscribers and the
/// weak link's row carries no reference fields.
#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_reference_wakes_a_passive_subscription_and_says_why() {
    let mut w = world(json!({ "org_inbox_multi_holder": true })).await;
    let f = feed(&w).await;
    let got = page(
        &mut w,
        f,
        &[
            post(7, US, None),
            post(8, US, None),
            post(10, US, None),
            said(12, "bob.1", None, "a question for @NET:US.9, please"),
            post(13, "bob.1", Some("p7")),
            post(14, "bob.1", Some("p10")),
            said(15, "bob.1", Some("p8"), "and @net:us.9 too"),
            said(16, "bob.1", None, "`@net:us.9` in code"),
        ],
    )
    .await;
    assert_eq!(got.rows, 16);
    assert_eq!(
        flag_rows(&w, f, "plain").await,
        vec![
            r("p7", false, false, None, false),
            r("p8", false, false, None, false),
            r("p10", false, false, None, false),
            r("p12", true, true, None, false),
            r("p13", true, false, Some("p7"), false),
            r("p14", false, false, None, false),
            r("p15", true, true, Some("p8"), false),
            r("p16", false, false, None, false),
        ],
        "plain is passive: only references wake it, each row saying why; the org's own posts never are references"
    );
    assert_eq!(
        flag_rows(&w, f, "front").await,
        vec![
            r("p8", false, false, None, false),
            r("p10", false, false, None, false),
            r("p12", true, true, None, false),
            r("p13", true, false, Some("p7"), false),
            r("p14", true, false, None, false),
            r("p15", true, true, Some("p8"), false),
            r("p16", true, false, None, false),
        ],
        "front is wakeful: everything not the org's own wakes, references say why"
    );
    assert_eq!(flag_rows(&w, f, "scout").await, vec![r("p14", true, false, None, false)], "the weak link's reply row: no reference fields");
}

/// Under an effective `references_only` (the agent's own, then the org's value) a post that is no reference is held
/// with wake false; a reference is not held and wakes as `wake_on_reference` says; a weak link's reply row is never
/// held.
#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn under_references_only_what_is_no_reference_is_held() {
    let mut w = world(json!({ "org_inbox_multi_holder": true })).await;
    let f = feed(&w).await;
    w.c.execute("UPDATE ot.hub_feed_agent_subs SET references_only = true WHERE feed_id = $1 AND agent_id = $2", &[&f, &w.ids["plain"]]).await.unwrap();
    page(&mut w, f, &[post(6, "bob.1", None), post(8, US, None), said(12, "bob.1", None, "@net:us.9 look"), post(14, "bob.1", Some("p10"))]).await;
    assert_eq!(
        flag_rows(&w, f, "plain").await,
        vec![r("p6", false, false, None, true), r("p8", false, false, None, true), r("p12", true, true, None, false), r("p14", false, false, None, true)],
        "plain's own references_only: what is no reference waits held, the org's own post included"
    );
    assert_eq!(
        flag_rows(&w, f, "front").await,
        vec![r("p6", true, false, None, false), r("p8", false, false, None, false), r("p12", true, true, None, false), r("p14", true, false, None, false)],
        "front is on all: nothing held"
    );
    assert_eq!(flag_rows(&w, f, "scout").await, vec![r("p14", true, false, None, false)], "the weak link's reply row is never held");

    // the org's value limits front too; plain asks no wake for references
    w.c.execute("UPDATE ot.hub_feeds SET org_references_only = true WHERE id = $1", &[&f]).await.unwrap();
    w.c.execute("UPDATE ot.hub_feed_agent_subs SET wake_on_reference = false WHERE feed_id = $1 AND agent_id = $2", &[&f, &w.ids["plain"]]).await.unwrap();
    page(&mut w, f, &[post(17, "bob.1", None), said(18, "bob.1", Some("p7"), "thanks")]).await;
    let tail = |v: Vec<(String, bool, bool, Option<String>, bool)>| v.into_iter().filter(|x| x.0 == "p17" || x.0 == "p18").collect::<Vec<_>>();
    assert_eq!(
        tail(flag_rows(&w, f, "front").await),
        vec![r("p17", false, false, None, true), r("p18", true, false, Some("p7"), false)],
        "the org's references_only: front's plain post is held, the reply to its org's post wakes it"
    );
    assert_eq!(
        tail(flag_rows(&w, f, "plain").await),
        vec![r("p17", false, false, None, true), r("p18", false, false, Some("p7"), false)],
        "plain passive with wake_on_reference off: the reference comes quietly, not held"
    );
}

/// K55 point 13 (lead ma145a5f51ca4, per stretch mb54c077647d8): an agent keeps at most the digest's post cap
/// (`MAX_POSTS`, 32) of held rows per stretch; writing a held row deletes that agent's held rows in that feed that have
/// 32 held rows of their own stretch above them, a stretch ending at each pending row that isn't held. Never a
/// reference's row, never a row under "all", never another agent's.
#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn an_agent_keeps_at_most_32_held_rows_per_stretch() {
    use crate::domain::hub_feed_digests::MAX_POSTS;
    let mut w = world(json!({ "org_inbox_multi_holder": true })).await;
    let f = feed(&w).await;
    w.c.execute("UPDATE ot.hub_feed_agent_subs SET references_only = true WHERE feed_id = $1 AND agent_id = $2", &[&f, &w.ids["plain"]]).await.unwrap();
    let plain_posts = |from: u64, to: u64| (from..=to).map(|s| post(s, "bob.1", None)).collect::<Vec<_>>();
    page(&mut w, f, &plain_posts(10, 44)).await;
    let held = |v: &[(String, bool, bool, Option<String>, bool)]| v.iter().filter(|x| x.4).map(|x| x.0.clone()).collect::<Vec<_>>();
    let names = |from: u64, to: u64| (from..=to).map(|s| format!("p{s}")).collect::<Vec<_>>();
    assert_eq!(MAX_POSTS, 32);
    assert_eq!(held(&flag_rows(&w, f, "plain").await), names(13, 44), "35 posts held: the newest 32 rows stay");
    assert_eq!(flag_rows(&w, f, "front").await.len(), 35, "front is on all: every row stays");

    page(&mut w, f, &[said(45, "bob.1", None, "@net:us.9 here")]).await;
    page(&mut w, f, &plain_posts(46, 49)).await;
    let plain = flag_rows(&w, f, "plain").await;
    let mut want = names(13, 44);
    want.extend(names(46, 49));
    assert_eq!(held(&plain), want, "the mention ends a stretch: the 32 held rows nearest it stay, and the 4 after it are their own");
    page(&mut w, f, &plain_posts(50, 77)).await;
    let mut want = names(13, 44);
    want.extend(names(46, 77));
    assert_eq!(held(&flag_rows(&w, f, "plain").await), want, "32 held rows after the mention: none goes yet");
    page(&mut w, f, &plain_posts(78, 80)).await;
    let plain = flag_rows(&w, f, "plain").await;
    let mut want = names(13, 44);
    want.extend(names(49, 80));
    assert_eq!(held(&plain), want, "35 after it: the oldest 3 of that stretch go, the stretch before it stays");
    assert!(plain.iter().any(|x| x.0 == "p45" && x.2 && !x.4), "the reference's row stays");
    assert_eq!(flag_rows(&w, f, "front").await.len(), 71, "front's rows are untouched");
}

/// K55 point 13, per stretch (lead mb54c077647d8): a held row goes only when 32 held rows of its own stretch lie above
/// it, a stretch ending at each pending row that isn't held. A catch-up page with 99 plain posts, a mention and 100
/// plain posts keeps the 32 held rows nearest the mention, the mention's row, and the newest 32 after it.
#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn the_held_rows_nearest_a_reference_stay_whatever_follows_it() {
    let mut w = world(json!({ "org_inbox_multi_holder": true })).await;
    let f = feed(&w).await;
    w.c.execute("UPDATE ot.hub_feed_agent_subs SET references_only = true WHERE feed_id = $1 AND agent_id = $2", &[&f, &w.ids["plain"]]).await.unwrap();
    let mut changes: Vec<WChange> = (10..=108).map(|s| post(s, "bob.1", None)).collect();
    changes.push(said(109, "bob.1", None, "@net:us.9 a question"));
    changes.extend((110..=209).map(|s| post(s, "bob.1", None)));
    page(&mut w, f, &changes).await;
    let plain = flag_rows(&w, f, "plain").await;
    let held: Vec<String> = plain.iter().filter(|x| x.4).map(|x| x.0.clone()).collect();
    let mut want: Vec<String> = (77..=108).map(|s| format!("p{s}")).collect();
    want.extend((178..=209).map(|s| format!("p{s}")));
    assert_eq!(held, want, "the 32 held rows just before the mention and the newest 32 after it");
    assert!(plain.iter().any(|x| x.0 == "p109" && x.2 && !x.4), "the mention's row");
    assert_eq!(plain.len(), 65);
    assert_eq!(flag_rows(&w, f, "front").await.len(), 200, "front is on all: every row stays");
}
