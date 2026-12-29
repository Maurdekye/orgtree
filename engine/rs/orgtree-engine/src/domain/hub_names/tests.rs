//! What Orgtree keeps of its hubs' short names and what it says below someone else's text. The rules themselves are
//! pinned by the shared fixture (`hub_feeds/tests.rs`). The database tests use the isolated `orginbox_queue_fixture`:
//! `cargo test -p orgtree-engine --bin orgtree-engine -- --ignored --test-threads=1 domain::hub_names`.
use std::sync::Arc;

use serde_json::json;

use super::*;
use crate::domain::hub_feeds::{self, rights_tests, FeedRef};
use crate::net::feeds::{self as wire, fake_hub};

const STAR: &str = "c4d1e2f3-0a1b-4c2d-8e3f-000000000001";
const OFFICE: &str = "a0b1c2d3-e4f5-4061-8273-000000000005";

#[nolog]
fn hub(id: &str, slug: &str) -> HubName {
    HubName { hub_id: id.into(), slug: Some(slug.into()), former: vec![] }
}

#[test]
fn healthz_gives_the_names_and_a_silence_keeps_the_earlier_ones() {
    let told = HubName::of_health(&json!({ "hub_id": STAR, "slug": "star-hub", "former_slugs": ["galaxy", "Not One"] }), None).unwrap();
    assert_eq!((told.slug.as_deref(), told.former.clone()), (Some("star-hub"), vec!["galaxy".to_string()]));
    assert_eq!(HubName::of_health(&told.to_json(), None).unwrap(), told, "as it is saved");
    // a secure hub tells an unadmitted caller no earlier names
    assert_eq!(HubName::of_health(&json!({ "hub_id": STAR, "slug": "star-hub" }), Some(&told)).unwrap(), told);
    assert!(HubName::of_health(&json!({ "hub_id": OFFICE, "slug": "star-hub" }), Some(&told)).unwrap().former.is_empty(), "another hub at that row");
    assert_eq!(HubName::of_health(&json!({ "hub_id": STAR }), Some(&told)).unwrap(), HubName::id_only(STAR), "an older hub announces none");
    assert_eq!(HubName::of_health(&json!({ "hub_id": STAR, "slug": "deadbeef" }), None).unwrap().slug, None);
    assert!(HubName::of_health(&json!({ "slug": "star-hub" }), None).is_none());
}

#[test]
fn only_a_short_name_its_writer_cannot_mean_gets_a_line() {
    let hubs = [hub(STAR, "star-hub"), hub(OFFICE, "office")];
    let say = |text: &str, on: &[usize]| words(&unproven(&hubs, text, on));
    assert_eq!(
        say("see @feed:star-hub/shop-app.", &[1]).as_deref(),
        Some("[Orgtree: @feed:star-hub/shop-app may be on a different hub. You're on a hub called star-hub, but the writer isn't.]")
    );
    for (text, on) in [
        ("see @feed:star-hub/shop-app", &[0][..]),
        ("see @feed:star-hub_c4d1e2/shop-app", &[]),
        ("see @feed:c4d1e2f3/shop-app", &[]),
        ("see @feed:elsewhere/shop-app", &[]),
        ("see @feed:shop-app", &[]),
        ("star-hub/shop-app", &[]),
    ] {
        assert_eq!(say(text, on), None, "{text}");
    }
    let many = say("@feed:star-hub/a @feed:star-hub/b @feed:star-hub/c @feed:star-hub/d @feed:star-hub/a @feed:office/x", &[]).unwrap();
    assert_eq!(many.lines().count(), 2, "one line per hub name: {many}");
    assert!(many.contains("@feed:star-hub/a, @feed:star-hub/b, @feed:star-hub/c and 1 more may be"), "{many}");
}

/// The names stay while the hub is down, after a restart and with the org mailbox closed.
#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_short_name_outlives_its_connection() {
    let w = rights_tests::world(json!({})).await;
    w.c.execute("UPDATE ot.orgs SET net = $2 WHERE id = $1", &[&w.org, &json!({ "hubs": [{ "id": "h1", "address": "http://127.0.0.1:1" }] })]).await.unwrap();
    let star = fake_hub::start_as(json!({ "hub_id": STAR, "slug": "star-hub", "former_slugs": ["galaxy"] }), Arc::new(|_: &str, _: &str, _: &serde_json::Value| (404, json!({})))).await;
    fake_hub::connect(&w.e, w.org, "h1", &star.url, "us.9");
    let f = FeedRef { hub: "h1".into(), hub_id: STAR.into(), slug: "build".into() };
    assert_eq!(hub_feeds::ref_text(&w.e, w.org, &f).await, "@feed:c4d1e2f3/build", "nothing read yet");
    wire::supports(&w.e, w.org).await;
    assert_eq!(hub_feeds::ref_text(&w.e, w.org, &f).await, "@feed:star-hub/build");
    w.e.net.presence.forget(w.org, "h1");
    assert_eq!(hub_feeds::ref_text(&w.e, w.org, &f).await, "@feed:star-hub/build", "the hub went down");

    let next = rights_tests::engine_on(w.org);
    let net: serde_json::Value = w.c.query_one("SELECT net FROM ot.orgs WHERE id = $1", &[&w.org]).await.unwrap().get(0);
    wire::load_hub_names(&next, w.org, &net);
    assert_eq!(hub_feeds::ref_text(&next, w.org, &f).await, "@feed:star-hub/build", "after a restart, taking no part in any hub");
    let twin = FeedRef { hub: "h2".into(), hub_id: OFFICE.into(), slug: "build".into() };
    let all = vec![f.clone(), twin.clone()];
    for part in ["star-hub", "galaxy", "star-hub_c4d1e2", "c4d1e2f3"] {
        assert_eq!(hub_feeds::named_among(&next, w.org, Some(part), "build", all.clone()).unwrap(), vec![f.clone()], "{part}");
    }
    // a second hub with the name: refused with the exact mention
    next.net.hub_names.pin().insert((w.org, "h2".into()), hub(OFFICE, "star-hub"));
    let no = hub_feeds::named_among(&next, w.org, Some("star-hub"), "build", vec![f.clone()]).unwrap_err().to_string();
    assert!(no.contains("more than one of your hubs") && no.contains("@feed:star-hub_c4d1e2/build"), "{no}");
    // a hub row the org no longer has is forgotten
    wire::load_hub_names(&next, w.org, &json!({ "hubs": [] }));
    assert_eq!(hub_feeds::ref_text(&next, w.org, &f).await, "@feed:c4d1e2f3/build");
}

/// Outside mail that names a hub its writer isn't on says so to the agent, in a delivery and in an inbox read.
#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn outside_mail_says_when_a_mention_may_mean_another_hub() {
    let w = rights_tests::world(json!({})).await;
    w.e.net.parts.store(Arc::new(vec![fake_hub::part(w.org, "feeds-r", &[("h1", "test://star"), ("h2", "test://office")]), fake_hub::part(w.org + 1, "near", &[("x1", "test://office")])]));
    for (org, row, h) in [(w.org, "h1", hub(STAR, "star-hub")), (w.org, "h2", hub(OFFICE, "office")), (w.org + 1, "x1", hub(OFFICE, "office"))] {
        w.e.net.hub_names.pin().insert((org, row.into()), h);
    }
    crate::net::set_test_roster(&w.e, "test://star", &["ann.1"]);
    crate::net::set_test_roster(&w.e, "test://office", &["ann.1", "bob.1"]);
    let mail = |uid: &'static str, sender: &'static str, hub: Option<&'static str>, body: &'static str| {
        let (c, org, to) = (&w.c, w.org, w.ids["front"]);
        async move {
            c.execute(
                "INSERT INTO ot.mail(uid,org_id,sender,recipient_kind,recipient_agent_id,recipient_name,kind,body,state,net_hub) VALUES($1,$2,$3,'agent',$4,'front','message',$5,'pending',$6)",
                &[&uid, &org, &sender, &to, &body, &hub],
            )
            .await
            .unwrap();
        }
    };
    let text = "read @feed:star-hub/build";
    mail("m-bob", "@net:bob.1", Some("h2"), text).await;
    mail("m-ann", "@net:ann.1", Some("h2"), text).await;
    mail("m-carried", "@net:bob.1", Some("h1"), text).await;
    mail("m-near", "@org:near", None, text).await;
    mail("m-plain", "@net:bob.1", Some("h2"), "read @feed:office/build").await;
    mail("m-inside", "boss", None, text).await;
    let uids: Vec<String> = ["m-bob", "m-ann", "m-carried", "m-near", "m-plain", "m-inside"].map(String::from).to_vec();
    let notes = mail_notes(&w.e, &w.c, &uids).await.unwrap();
    let mut noted: Vec<&str> = notes.keys().map(String::as_str).collect();
    noted.sort();
    assert_eq!(noted, ["m-bob", "m-near"], "{notes:?}");

    let mut items = vec![json!({ "id": "m-bob", "from": "@net:bob.1" }), json!({ "id": "m-ann", "from": "@net:ann.1" })];
    add_mail_notes(&w.e, &w.c, &mut items).await.unwrap();
    assert!(items[0]["mention_note"].as_str().unwrap().contains("@feed:star-hub/build may be on a different hub"), "{items:?}");
    assert!(items[1].get("mention_note").is_none());

    let raw: serde_json::Value = w.c.query_one("SELECT to_jsonb(m) FROM ot.mail m WHERE uid = 'm-bob'", &[]).await.unwrap().get(0);
    let mails = [crate::runtime::actor::mail_of(&raw)];
    let mut rels = Default::default();
    crate::runtime::envelope::add_feed_notes(&w.e, &mails, &mut rels).await.unwrap();
    let block = crate::runtime::envelope::mail_block(&[&mails[0]], &rels, true);
    assert!(block.contains("read @feed:star-hub/build\n[Orgtree: @feed:star-hub/build may be on a different hub."), "{block}");
}
