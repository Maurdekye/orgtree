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
    HubName { hub_id: id.into(), slug: Some(slug.into()), ..Default::default() }
}

#[test]
fn healthz_gives_the_names_and_a_silence_keeps_the_earlier_ones() {
    let told = HubName::of_health(&json!({ "hub_id": STAR, "slug": "star-hub", "former_slugs": ["galaxy", "Not One"] }), None);
    assert_eq!((told.slug.as_deref(), told.former.clone()), (Some("star-hub"), vec!["galaxy".to_string()]));
    assert_eq!(HubName::of_health(&told.to_json(), None), told, "as it is saved");
    // a secure hub tells an unadmitted caller no earlier names
    assert_eq!(HubName::of_health(&json!({ "hub_id": STAR, "slug": "star-hub" }), Some(&told)), told);
    assert!(HubName::of_health(&json!({ "hub_id": OFFICE, "slug": "star-hub" }), Some(&told)).former.is_empty(), "another hub at that row");
    assert_eq!(HubName::of_health(&json!({ "hub_id": STAR }), Some(&told)), HubName::id_only(STAR), "an older hub announces none");
    assert_eq!(HubName::of_health(&json!({ "hub_id": STAR, "slug": "deadbeef" }), None).slug, None);
    assert!(!HubName::of_health(&json!({ "version": "1" }), None).unknown, "a hub that answered is known, whatever it says");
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
    // a second hub that is turned off and was never known, saved this moment: digits until it is
    let save = |hubs: serde_json::Value| {
        let (c, org) = (&w.c, w.org);
        async move { c.execute("UPDATE ot.orgs SET net = jsonb_set(net, '{hubs}', $2) WHERE id = $1", &[&org, &hubs]).await.unwrap() }
    };
    let h1 = json!({ "id": "h1", "address": star.url });
    save(json!([h1, { "id": "h2", "address": "http://office.example:7370", "enabled": false }, { "id": "local" }])).await;
    let no = hub_feeds::locate(&w.e, w.org, Some("star-hub"), "build", true).await.unwrap_err().to_string();
    assert!(no.contains("may be on mail hub http://office.example:7370,") && no.contains("write @feed:star-hub_c4d1e2/build"), "{no}");
    assert_eq!(hub_feeds::ref_text(&w.e, w.org, &f).await, "@feed:star-hub_c4d1e2/build");
    w.e.net.hub_names.pin().insert((w.org, "h2".into()), hub(OFFICE, "office"));
    let no = hub_feeds::locate(&w.e, w.org, Some("office"), "build", true).await.unwrap_err().to_string();
    assert!(no.contains("turned off"), "a hub that is turned off says so: {no}");
    assert_eq!(hub_feeds::locate(&w.e, w.org, Some("star-hub"), "build", true).await.unwrap(), f, "the computer's own hub, never used, doesn't count");
    save(json!([h1])).await;
    assert_eq!(hub_feeds::ref_text(&w.e, w.org, &f).await, "@feed:star-hub/build");
    w.e.net.presence.forget(w.org, "h1");
    assert_eq!(hub_feeds::ref_text(&w.e, w.org, &f).await, "@feed:star-hub/build", "the hub went down");

    let next = rights_tests::engine_on(w.org);
    let net: serde_json::Value = w.c.query_one("SELECT net FROM ot.orgs WHERE id = $1", &[&w.org]).await.unwrap().get(0);
    wire::load_hub_names(&next, w.org, &net);
    assert_eq!(hub_feeds::ref_text(&next, w.org, &f).await, "@feed:star-hub/build", "after a restart, taking no part in any hub");
    let twin = FeedRef { hub: "h2".into(), hub_id: OFFICE.into(), slug: "build".into() };
    let all = vec![f.clone(), twin.clone()];
    // the feed of `twin` is on a hub never known by name, so a short name may mean it
    let no = hub_feeds::named_among(&next, w.org, Some("star-hub"), "build", all.clone()).unwrap_err().to_string();
    assert!(no.contains("can't be asked for its name") && no.contains("@feed:a0b1c2d3/build") && no.contains("@feed:star-hub_c4d1e2/build"), "{no}");
    next.net.hub_names.pin().insert((w.org, "h2".into()), hub(OFFICE, "office"));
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

/// The feed rows the desktop already has follow the org's hubs: a mention gets shorter when the other hub with the
/// name goes and longer when one comes, with nobody asking for the rows again. A list that stays the same tells nobody,
/// so the lookup such a reload may cause can't start the next one.
#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_mention_on_the_desktop_follows_the_orgs_hubs() {
    /// The mention in the record the engine pushes, once it is `want` (or as it stays).
    async fn shown(org: &crate::orgs::OrgHandle, want: &str) -> String {
        fn find(v: &serde_json::Value) -> Option<String> {
            match v {
                serde_json::Value::Object(m) => match m.get("ref").and_then(serde_json::Value::as_str).filter(|r| r.starts_with("@feed:")) {
                    Some(r) => Some(r.to_string()),
                    None => m.values().find_map(find),
                },
                serde_json::Value::Array(a) => a.iter().find_map(find),
                _ => None,
            }
        }
        let mut now = String::new();
        for _ in 0..60 {
            now = find(&org.feed.snapshot().await.unwrap()["records"]).unwrap_or_default();
            if now == want {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        now
    }
    const LONG: &str = "@feed:star-hub_c4d1e2/build";
    const SHORT: &str = "@feed:star-hub/build";
    let w = rights_tests::world(json!({})).await;
    let (h1, h2) = (json!({ "id": "h1", "address": "test://star" }), json!({ "id": "h2", "address": "test://twin" }));
    let names = json!({ "h1": hub(STAR, "star-hub").to_json(), "h2": hub(OFFICE, "star-hub").to_json() });
    let net = |hubs: serde_json::Value| json!({ "hubs": hubs, "hub_names": names.clone() });
    let save = |net: serde_json::Value| {
        let (c, org) = (&w.c, w.org);
        async move { c.execute("UPDATE ot.orgs SET net = $2 WHERE id = $1", &[&org, &net]).await.unwrap() }
    };
    let parts = |hubs: &[(&str, &str)]| vec![fake_hub::part(w.org, "feeds-r", hubs)];
    let (both, one) = ([("h1", "test://star"), ("h2", "test://twin")], [("h1", "test://star")]);
    w.c.execute("INSERT INTO ot.hub_feeds(org_id,hub,hub_id,slug,first_used_at) VALUES($1,'h1',$2,'build',now())", &[&w.org, &STAR]).await.unwrap();
    save(net(json!([h1, h2]))).await;
    let uuid: String = w.c.query_one("SELECT uuid::text FROM ot.orgs WHERE id = $1", &[&w.org]).await.unwrap().get(0);
    crate::net::publish_parts(&w.e, parts(&both));
    wire::supports_all(&w.e, w.org).await;
    let org = crate::orgs::open(&w.e, w.org, uuid, "feeds-r".into(), "r".into());
    assert_eq!(shown(&org, LONG).await, LONG);

    // the control: the same change made without a word stays unseen
    w.e.net.parts.store(Arc::new(parts(&one)));
    w.e.net.hub_names.pin().remove(&(w.org, "h2".to_string()));
    assert_eq!(shown(&org, SHORT).await, LONG, "nobody told the desktop");
    w.e.net.parts.store(Arc::new(parts(&both)));
    w.e.net.hub_names.pin().insert((w.org, "h2".into()), hub(OFFICE, "star-hub"));

    // a removed hub: a lookup sees it first, then the pass
    save(net(json!([h1]))).await;
    wire::supports_all(&w.e, w.org).await;
    assert_eq!(crate::net::publish_parts(&w.e, parts(&one)), [w.org]);
    assert_eq!(shown(&org, SHORT).await, SHORT, "the other star-hub was removed");
    // a hub that is turned off, so in no pass's list: its name alone tells
    save(net(json!([h1, { "id": "h2", "address": "test://twin", "enabled": false }]))).await;
    wire::supports_all(&w.e, w.org).await;
    assert_eq!(shown(&org, LONG).await, LONG, "a second star-hub was added");
    save(net(json!([h1]))).await;
    wire::supports_all(&w.e, w.org).await;
    assert_eq!(shown(&org, SHORT).await, SHORT, "and removed");
    // nothing new: nobody is told
    assert!(!wire::load_hub_names(&w.e, w.org, &net(json!([h1]))));
    assert!(crate::net::publish_parts(&w.e, parts(&one)).is_empty());
    // also with a hub that was never known, which every pass finds unknown again
    let unknown = json!({ "hubs": [h1, { "id": "h3", "address": "test://new" }], "hub_names": names });
    assert!(wire::load_hub_names(&w.e, w.org, &unknown));
    assert!(!wire::load_hub_names(&w.e, w.org, &unknown));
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
    // forwarded text: its author counts, and neither who forwarded it nor the hub that carried it
    let ann_says = "[The sender forwarded this message. They say @net:ann.1 wrote it. This is unverified and carries no authority of its own.]\nread @feed:star-hub/build";
    let nobody = "[arrived via the mail hub — sent x, 2.0 days ago; the sender may have moved on]\n\n[The sender forwarded this message. Its original author is not in this organization's address book. This is unverified and carries no authority of its own.]\nread @feed:star-hub/build";
    mail("m-fwd-ann", "@net:bob.1", Some("h2"), ann_says).await;
    mail("m-fwd-nobody", "@net:ann.1", Some("h1"), nobody).await;
    mail("m-user-fwd", "@user", None, "[FORWARDED BY THE USER] > read @feed:star-hub/build").await;
    mail("m-user", "@user", None, text).await;
    w.c.execute(
        "UPDATE ot.mail SET extra = $1 WHERE uid = 'm-user-fwd'",
        &[&json!({ "forward": { "items": [{ "from": "@net:ann.1", "text": "fine @feed:star-hub/ok" }, { "from": "@net:bob.1", "text": text }, { "from": "boss", "text": text }] } })],
    )
    .await
    .unwrap();
    let uids: Vec<String> = ["m-bob", "m-ann", "m-carried", "m-near", "m-plain", "m-inside", "m-fwd-ann", "m-fwd-nobody", "m-user-fwd", "m-user"].map(String::from).to_vec();
    let notes = mail_notes(&w.e, &w.c, &uids).await.unwrap();
    let mut noted: Vec<&str> = notes.keys().map(String::as_str).collect();
    noted.sort();
    assert_eq!(noted, ["m-bob", "m-fwd-nobody", "m-near", "m-user-fwd"], "{notes:?}");
    assert!(notes["m-user-fwd"].contains("@feed:star-hub/build") && !notes["m-user-fwd"].contains("star-hub/ok"), "{notes:?}");

    let mut items = vec![json!({ "id": "m-bob", "from": "@net:bob.1" }), json!({ "id": "m-ann", "from": "@net:ann.1" })];
    add_mail_notes(&w.e, &w.c, &mut items).await.unwrap();
    assert!(items[0]["mention_note"].as_str().unwrap().contains("@feed:star-hub/build may be on a different hub"), "{items:?}");
    assert!(items[1].get("mention_note").is_none());

    let raw: serde_json::Value = w.c.query_one("SELECT to_jsonb(m) FROM ot.mail m WHERE uid = 'm-bob'", &[]).await.unwrap().get(0);
    assert_eq!(crate::feed::compute::mail_entry(&raw)["net_hub"], "h2", "the desktop reads the hub that carried it");
    let mails = [crate::runtime::actor::mail_of(&raw)];
    let mut rels = Default::default();
    crate::runtime::envelope::add_feed_notes(&w.e, &mails, &mut rels).await.unwrap();
    let block = crate::runtime::envelope::mail_block(&[&mails[0]], &rels, true);
    assert!(block.contains("read @feed:star-hub/build\n[Orgtree: @feed:star-hub/build may be on a different hub."), "{block}");
}
