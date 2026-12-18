//! The subscription flags at subscribe and in `list` (K55; interface 8.2): a new subscription stores
//! `wake_on_reference` (default on) and `references_only` (default: the org's value at that moment); an agent that
//! asks for all under a references-only org is stored off and clamped, and nothing is refused; an existing
//! subscription changes only what is given; `list` names the agent's own choices and the org's value. Against the
//! scripted fake hub and the isolated `orginbox_queue_fixture` database:
//! `cargo test -p orgtree-engine --bin orgtree-engine -- --ignored --test-threads=1 domain::hub_feeds::flags_subscribe_tests`.
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};

use super::*;
use crate::domain::ops::Actor;
use crate::net::feeds::fake_hub;

#[nolog]
fn ch(wake: bool, wake_on_reference: bool, references_only: bool) -> Choices {
    Choices { wake, wake_on_reference, references_only }
}

#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn subscribe_stores_the_flags_with_their_defaults_and_the_clamp() {
    let w = rights_tests::world(json!({ "org_inbox_multi_holder": true })).await;
    for who in ["front", "plain", "worker"] {
        w.grant(who, "@extern").await;
    }
    let state = Arc::new(Mutex::new(json!({ "mode": "off", "listed": false, "rev": "1" })));
    let st = state.clone();
    let hub = fake_hub::start(Arc::new(move |method: &str, path: &str, _b: &Value| match (method, path) {
        ("GET", p) if p.starts_with("/api/feeds/resolve") => (200, json!({ "feed": { "id": "build", "state": st.lock().unwrap().clone() }, "head": "0", "changes": "M1" })),
        ("GET", p) if p.starts_with("/api/feeds?") => (200, json!({ "items": [{ "id": "build", "name": null, "state": st.lock().unwrap().clone() }], "next": null })),
        ("POST", "/api/feeds/read") => (200, json!({ "posts": [], "more": "0", "more_unread": "0" })),
        ("POST", "/api/feeds/subscribe") => {
            *st.lock().unwrap() = json!({ "mode": "subscribe", "listed": true, "rev": "2", "start": "0" });
            (200, json!({ "posts": [], "more": "0", "more_unread": "0" }))
        }
        ("POST", "/api/feeds/delivery") => (200, json!({ "changes": [], "cursor": "M2", "more": false })),
        _ => (404, json!({ "code": "feed_not_found", "detail": "no route" })),
    }))
    .await;
    fake_hub::connect(&w.e, w.org, "h1", &hub.url, "us.9");
    let f = FeedRef { hub: "h1".into(), hub_id: fake_hub::HUB_ID.into(), slug: "build".into() };
    let (front, plain, worker) = (w.ids["front"], w.ids["plain"], w.ids["worker"]);
    let me = |id: i64, name: &str| Actor::Agent { id, name: name.into() };
    let stored = |agent: i64| {
        let e = w.e.clone();
        async move {
            let r = e
                .db
                .get()
                .await
                .unwrap()
                .query_one("SELECT wake, wake_on_reference, references_only FROM ot.hub_feed_agent_subs WHERE agent_id = $1 AND ended_at IS NULL", &[&agent])
                .await
                .unwrap();
            ch(r.get(0), r.get(1), r.get(2))
        }
    };

    // a new subscription: wake on, wake_on_reference on, references_only the org's value (off)
    let s = subscribe(&w.e, w.org, &me(front, "front"), front, &f, SubscribeArgs::default()).await.unwrap();
    assert_eq!((s.choices, s.was_choices, s.org_references_only, s.clamped()), (ch(true, true, false), None, false, false));
    assert_eq!(stored(front).await, ch(true, true, false));

    // the user limits the feed for the org; a new subscriber that doesn't say takes the org's value
    w.c.execute("UPDATE ot.hub_feeds SET org_references_only = true WHERE org_id = $1 AND slug = 'build'", &[&w.org]).await.unwrap();
    let s = subscribe(&w.e, w.org, &me(plain, "plain"), plain, &f, SubscribeArgs { wake: Some(false), ..SubscribeArgs::default() }).await.unwrap();
    assert_eq!((s.choices, s.org_references_only, s.effective_references_only(), s.clamped()), (ch(false, true, true), true, true, false));

    // one that asks for all under the org's limit: stored off, clamped, references only in effect, not refused
    let s = subscribe(&w.e, w.org, &me(worker, "worker"), worker, &f, SubscribeArgs { references_only: Some(false), ..SubscribeArgs::default() }).await.unwrap();
    assert_eq!((s.choices, s.effective_references_only(), s.clamped()), (ch(true, true, false), true, true));
    assert_eq!(stored(worker).await, ch(true, true, false));

    // an existing subscription changes only what is given
    let s = subscribe(&w.e, w.org, &me(front, "front"), front, &f, SubscribeArgs { wake_on_reference: Some(false), ..SubscribeArgs::default() }).await.unwrap();
    assert_eq!((s.was, s.was_choices, s.choices), (Mode::Wakeful, Some(ch(true, true, false)), ch(true, false, false)));
    assert_eq!(stored(front).await, ch(true, false, false));
    let s = subscribe(&w.e, w.org, &Actor::User, front, &f, SubscribeArgs { references_only: Some(true), limit: Some(0), ..SubscribeArgs::default() }).await.unwrap();
    assert_eq!((s.choices, s.clamped()), (ch(true, false, true), false), "the user tools set an agent's own value too");

    // list names the agent's own choices and the org's value; an agent off has none
    let l = list(&w.e, w.org, front, ListArgs::default()).await.unwrap();
    let it = l.items.iter().find(|i| i.feed.slug == "build").unwrap();
    assert_eq!((it.choices, it.org_references_only), (Some(ch(true, false, true)), true));
    w.grant("scout", "@extern").await;
    let l = list(&w.e, w.org, w.ids["scout"], ListArgs::default()).await.unwrap();
    let it = l.items.iter().find(|i| i.feed.slug == "build").unwrap();
    assert_eq!((it.mode, it.choices, it.org_references_only), (Mode::Off, None, true));
}
