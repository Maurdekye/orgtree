//! Lead K42 (2026-12-17 m87535c30c9bc): a post withdrawn while its digest waits is taken out of that digest, as
//! `orginbox::cancel_inbound` takes a cancelled message out of the pending mail. The digest is written again
//! without the post (its block gone, the count one lower, the closing `read` call as it was); a digest left with
//! nothing, shown or counted, is deleted; a digest that reached a turn is never changed. Against the isolated
//! `orginbox_queue_fixture` database:
//! `cargo test -p orgtree-engine --bin orgtree-engine -- --ignored --test-threads=1 domain::hub_feed_digests::withdrawn_tests`.
use serde_json::{json, Value};

use super::*;
use crate::domain::hub_feeds::{rights_tests, FeedRef};

const FEED: &str = "@feed:96f6f426/build";
const CURSOR: &str = "B17";

#[nolog]
fn post(id: &str, seq: u64, body: &str) -> DigestPost {
    DigestPost {
        id: id.into(),
        seq,
        from: "team.123abc".into(),
        at: "2026-12-17T12:00:00Z".into(),
        body: body.into(),
        body_bytes: None,
        reply_to: None,
        files: vec![],
        ours: false,
        agent: None,
        mention_note: None, cut: false,
        reference: None,
        reactions: vec![],
    }
}

/// A digest as `digest_agent` writes it: `newest_first` of `total` pending posts, for `agent`, in `state`.
#[nolog]
async fn digest(c: &tokio_postgres::Client, org: i64, agent: i64, f: &FeedRef, newest_first: Vec<DigestPost>, total: u64, state: &str) -> i64 {
    let sel = select(newest_first, total);
    let body = render(FEED, None, &sel, CURSOR);
    let extra = json!({
        "hub": f.hub, "hub_id": f.hub_id, "slug": f.slug, "key": digest_key(f),
        "feed": FEED, "name": null, "cursor": CURSOR, "shown": sel.shown, "total": total,
    });
    c.query_one(
        "INSERT INTO ot.mail (uid, org_id, sender, recipient_kind, recipient_agent_id, recipient_name, kind, notice, body, state, extra)
         VALUES ($1, $2, $3, 'agent', $4, 'boss', 'feed', true, $5, $6, jsonb_build_object('feed_digest', $7::jsonb)) RETURNING id",
        &[&crate::util::uid("m"), &org, &FEED, &agent, &body, &state, &extra],
    )
    .await
    .unwrap()
    .get(0)
}

#[nolog]
async fn mail(c: &tokio_postgres::Client, id: i64) -> Option<(String, Value)> {
    c.query_opt("SELECT body, extra->'feed_digest' FROM ot.mail WHERE id = $1", &[&id]).await.unwrap().map(|r| (r.get(0), r.get(1)))
}

#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_withdrawn_post_leaves_the_waiting_digests_and_an_empty_one_is_deleted() {
    let w = rights_tests::world(json!({})).await;
    let boss = w.ids["boss"];
    let f = FeedRef { hub: "h1".into(), hub_id: "96f6f426-1c2b-4a5d-9e8f-0123456789ab".into(), slug: "build".into() };
    let other = FeedRef { slug: "shop".into(), ..f.clone() };

    // a passive subscriber's waiting digest shows two posts
    let two = digest(&w.c, w.org, boss, &f, vec![post("p2", 2, "second"), post("p1", 1, "first")], 2, "pending").await;
    // one that only shows p1
    let only = digest(&w.c, w.org, boss, &f, vec![post("p1", 1, "first")], 1, "pending").await;
    // one that shows p1 and counts three more
    let counted = digest(&w.c, w.org, boss, &f, vec![post("p1", 1, "first")], 4, "pending").await;
    // one that already reached a turn, and one of another feed
    let delivered = digest(&w.c, w.org, boss, &f, vec![post("p1", 1, "first")], 1, "delivered").await;
    let elsewhere = digest(&w.c, w.org, boss, &other, vec![post("p1", 1, "first")], 1, "pending").await;
    let (before_delivered, before_elsewhere) = (mail(&w.c, delivered).await, mail(&w.c, elsewhere).await);

    let mut c = w.e.db.get().await.unwrap();
    let tx = c.transaction().await.unwrap();
    withdrawn(&tx, w.org, &f, "p1").await.unwrap();
    tx.commit().await.unwrap();

    let (body, extra) = mail(&w.c, two).await.expect("a digest with a post left stays");
    assert_eq!(body, render(FEED, None, &select(vec![post("p2", 2, "second")], 1), CURSOR), "the same text without p1, the closing call as it was");
    assert!(!body.contains("first") && !body.contains("id p1"), "{body}");
    assert_eq!((extra["total"].clone(), extra["shown"].as_array().unwrap().len()), (json!(1), 1));

    assert!(mail(&w.c, only).await.is_none(), "a digest left with nothing is deleted: it is never delivered");

    let (body, extra) = mail(&w.c, counted).await.expect("posts it only counted keep it");
    assert_eq!(extra["total"], json!(3));
    assert!(!body.contains("id p1") && body.contains("3 more new posts are not shown") && body.contains(&format!("cursor={CURSOR} unread_only=true")), "{body}");

    assert_eq!(mail(&w.c, delivered).await, before_delivered, "a digest that reached a turn is never changed");
    assert_eq!(mail(&w.c, elsewhere).await, before_elsewhere, "another feed's digest is not touched");
}

/// K42 in the read form (K55 rev 17 point 3; lead mdcf44567cdcf): a digest written for an agent that is references
/// only remembers its form, and the rewrite after a withdrawal renders it as a read answer again; its number behind
/// the page is asked again (lead m36fa9feb1ba8), and this feed has no store row, so it is unknown (null) instead of
/// the stored 4. `before_cursor` stays; the reference that brought it may itself go, and the first line then says so.
#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_withdrawal_rewrites_a_read_form_digest_in_its_form() {
    let w = rights_tests::world(json!({})).await;
    let boss = w.ids["boss"];
    let f = FeedRef { hub: "h1".into(), hub_id: "96f6f426-1c2b-4a5d-9e8f-0123456789ab".into(), slug: "build".into() };
    let mut reference = post("p3", 3, "@net:acme.4f1e2d look");
    reference.reference = Some(DigestRef { mention: true, reply_to: None });
    let sel = select_in(Form::Read, vec![reference, post("p2", 2, "second"), post("p1", 1, "first")], 3);
    let body = render_read(FEED, None, &sel, Some(4), Some(CURSOR));
    let extra = json!({
        "hub": f.hub, "hub_id": f.hub_id, "slug": f.slug, "key": digest_key(&f), "form": "read", "more_unread": 4,
        "feed": FEED, "name": null, "cursor": CURSOR, "shown": sel.shown, "total": 3,
    });
    let id: i64 = w
        .c
        .query_one(
            "INSERT INTO ot.mail (uid, org_id, sender, recipient_kind, recipient_agent_id, recipient_name, kind, notice, body, state, extra)
             VALUES ($1, $2, $3, 'agent', $4, 'boss', 'feed', false, $5, 'pending', jsonb_build_object('feed_digest', $6::jsonb)) RETURNING id",
            &[&crate::util::uid("m"), &w.org, &FEED, &boss, &body, &extra],
        )
        .await
        .unwrap()
        .get(0);

    let mut c = w.e.db.get().await.unwrap();
    let tx = c.transaction().await.unwrap();
    withdrawn(&tx, w.org, &f, "p2").await.unwrap();
    tx.commit().await.unwrap();
    let (body, extra) = mail(&w.c, id).await.expect("two posts are left");
    let left = vec![sel.shown[0].clone(), sel.shown[2].clone()];
    assert_eq!(body, render_read(FEED, None, &Selection { shown: left, counted: 0 }, None, Some(CURSOR)), "a read answer again");
    assert_eq!((extra["form"].clone(), extra["more_unread"].clone(), extra["total"].clone()), (json!("read"), serde_json::Value::Null, json!(2)));

    // the reference itself is withdrawn: what it brought stays, and the first line no longer claims a reference
    let mut c = w.e.db.get().await.unwrap();
    let tx = c.transaction().await.unwrap();
    withdrawn(&tx, w.org, &f, "p3").await.unwrap();
    tx.commit().await.unwrap();
    let (body, _) = mail(&w.c, id).await.expect("p1 is left");
    assert!(body.starts_with("Feed #build (@feed:96f6f426/build) · references only: 1 new post held for you, as orgtree_feed action=read answers them:"), "{body}");
}
