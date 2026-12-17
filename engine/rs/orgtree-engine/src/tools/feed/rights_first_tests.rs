//! Lead K41 (2026-12-17 m1512bdfcfec3; design 6.3): an agent's right is checked before any feed is looked up. An
//! agent without the right gets the same `feed_right` refusal whatever it names, a feed that exists or one that
//! doesn't, on every action of `orgtree_feed`, on a post through `orgtree_message` and on a reaction; the engine
//! asks no hub and reads no stored post for it. Against the scripted fake hub and the isolated
//! `orginbox_queue_fixture` database:
//! `cargo test -p orgtree-engine --bin orgtree-engine -- --ignored --test-threads=1 tools::feed::rights_first_tests`.
use std::sync::Arc;

use serde_json::{json, Value};

use super::*;
use crate::domain::hub_feeds::rights_tests;
use crate::net::feeds::fake_hub;

#[nolog]
fn right_refusal(what: &str, r: Result<Done>) -> String {
    let e = match r {
        Ok(_) => panic!("{what}: an agent without a right was answered"),
        Err(e) => e,
    };
    let coded = e.downcast_ref::<crate::domain::undo::Coded>().unwrap_or_else(|| panic!("{what}: not the feed_right refusal: {e}"));
    assert_eq!((coded.status, coded.code), (403, "feed_right"), "{what}: {e}");
    coded.detail.clone()
}

#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn an_agent_without_a_right_learns_nothing_about_any_feed_and_no_hub_is_asked() {
    let w = rights_tests::world(json!({ "org_inbox_multi_holder": true })).await;
    // every answer would be a real one: only the absence of a request proves the check came first
    let hub = fake_hub::start(Arc::new(|_: &str, _: &str, _: &Value| (200, json!({ "items": [], "next": null })))).await;
    fake_hub::connect(&w.e, w.org, "h1", &hub.url, "us.9");
    let feed: i64 = w
        .c
        .query_one("INSERT INTO ot.hub_feeds (org_id, hub, hub_id, slug) VALUES ($1, 'h1', $2, 'build') RETURNING id", &[&w.org, &fake_hub::HUB_ID])
        .await
        .unwrap()
        .get(0);
    w.c.execute("INSERT INTO ot.hub_feed_posts (feed_id, seq, post_id, from_addr, at, ours) VALUES ($1, 3, 'p3', 'us.9', now(), true)", &[&feed]).await.unwrap();
    // `plain` sits under `boss` with no grant: neither holder nor weak link (`worker`, under the top-level project
    // `pool`, counts as top-level and has a right)
    let worker = Caller { org_id: w.org, org_slug: "feeds-r".into(), agent_id: w.ids["plain"], name: "plain".into() };
    let short = &fake_hub::HUB_ID[..8];

    let mut seen = std::collections::BTreeSet::new();
    for list in [json!({ "action": "list" }), json!({ "action": "list", "q": "bu" })] {
        seen.insert(right_refusal(&format!("{list}"), run(&w.e, &worker, &list).await));
    }
    for name in [format!("@feed:{short}/build"), "@feed:build".to_string(), format!("@feed:{short}/ghost"), "@feed:ghost".to_string()] {
        for args in [
            json!({ "action": "read", "feed": name }),
            json!({ "action": "fetch", "feed": name, "post": "p3", "file": "f1" }),
            json!({ "action": "subscribe", "feed": name }),
            json!({ "action": "subscribers", "feed": name }),
            json!({ "action": "remove", "feed": name, "post": "p3" }),
            json!({ "action": "name", "feed": name, "name": "Build news" }),
            json!({ "action": "picture", "feed": name, "clear": true }),
        ] {
            seen.insert(right_refusal(&format!("{args}"), run(&w.e, &worker, &args).await));
        }
        let to = name.clone();
        // leaving needs no right and asks no hub: the agent's own subscriptions are looked up in the store only
        let left = run(&w.e, &worker, &json!({ "action": "unsubscribe", "feed": name })).await.expect("unsubscribe needs no right");
        assert!(format!("{left:?}").contains(&format!("You were not subscribed to {name}; nothing changed.")), "{left:?}");
        seen.insert(right_refusal("a post", post(&w.e, &worker, &json!({ "to": to, "body": "hello" }), false).await));
        seen.insert(right_refusal("a reply to a stored post", post(&w.e, &worker, &json!({ "to": to, "body": "hi", "reply_to": "p3" }), false).await));
        seen.insert(right_refusal("a reaction", react(&w.e, &worker, &json!(to), "p3", "👍", false).await));
    }
    // C1's refusal for an agent with neither right is one text for every need: nothing depends on the name
    assert_eq!(seen.len(), 1, "one refusal whatever is named: {seen:#?}");

    // a stored post's id as reply_to on other mail: an agent without a right isn't told it is a feed post
    refuse_post_id_elsewhere(&w.e, &worker, "p3").await.expect("no stored post is read for an agent without a right");

    assert!(hub.asked.lock().unwrap().is_empty(), "the hub was asked: {:?}", hub.asked.lock().unwrap());
}
