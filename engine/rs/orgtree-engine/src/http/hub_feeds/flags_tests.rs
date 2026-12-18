//! The desktop route's flags (K55; interface 8.7): `subscribe` takes `wake_on_reference` and `references_only` and
//! changes only what is given, its answer names the agent's own two values and the org's; the new action
//! `org_references_only` takes no agent and answers the value and how many agents it affected; `subscribe`, `wake`
//! and `unsubscribe` still need an agent. The body is read as the desktop sends it (JSON, unknown fields refused).
//! Against the scripted fake hub and the isolated `orginbox_queue_fixture` database:
//! `cargo test -p orgtree-engine --bin orgtree-engine -- --ignored --test-threads=1 http::hub_feeds::flags_tests`.
use std::sync::Arc;

use axum::extract::{Path, State};
use serde_json::{json, Value};

use crate::domain::hub_feeds::rights_tests::world;
use crate::net::feeds::fake_hub;

#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn the_route_sets_an_agents_flags_and_the_orgs_value() {
    let w = world(json!({ "org_inbox_multi_holder": true })).await;
    w.grant("front", "@extern").await;
    w.grant("plain", "@extern").await;
    let hub = fake_hub::start(Arc::new(move |method: &str, path: &str, _b: &Value| match (method, path) {
        ("GET", p) if p.starts_with("/api/feeds/resolve") => {
            (200, json!({ "feed": { "id": "build", "state": { "mode": "off", "listed": false, "rev": "1" } }, "head": "0", "changes": "M1" }))
        }
        ("POST", "/api/feeds/read") => (200, json!({ "posts": [], "more": "0", "more_unread": "0" })),
        ("POST", "/api/feeds/subscribe") => (200, json!({ "posts": [], "more": "0", "more_unread": "0" })),
        ("POST", "/api/feeds/delivery") => (200, json!({ "changes": [], "cursor": "M2", "more": false })),
        _ => (404, json!({ "code": "feed_not_found", "detail": "no route" })),
    }))
    .await;
    fake_hub::connect(&w.e, w.org, "h1", &hub.url, "us.9");
    // the route's feed_of reads the hub's id from the features cache only; one read of the hub fills it, as the
    // desktop's list does first
    crate::net::feeds::hub(&w.e, w.org, "h1").await.unwrap();
    let act = |body: Value| {
        let e = w.e.clone();
        async move {
            let b: super::Act = serde_json::from_value(body).expect("the desktop's body");
            super::act(State(e), Path("feeds-r".to_string()), axum::Json(b)).await.map(|j| j.0)
        }
    };

    let got = act(json!({ "action": "subscribe", "hub": "h1", "feed": "build", "agent": "front", "references_only": true })).await.unwrap();
    assert_eq!(
        (got["mode"].clone(), got["wake_on_reference"].clone(), got["references_only"].clone(), got["org_references_only"].clone()),
        (json!("wakeful"), json!(true), json!(true), json!(false))
    );
    let got = act(json!({ "action": "subscribe", "hub": "h1", "feed": "build", "agent": "front", "wake_on_reference": false })).await.unwrap();
    assert_eq!(
        (got["mode"].clone(), got["wake_on_reference"].clone(), got["references_only"].clone()),
        (json!("wakeful"), json!(false), json!(true)),
        "only what is given changes: wake stays on"
    );
    act(json!({ "action": "subscribe", "hub": "h1", "feed": "build", "agent": "plain" })).await.unwrap();

    let got = act(json!({ "action": "org_references_only", "hub": "h1", "feed": "build", "org_references_only": true })).await.unwrap();
    assert_eq!(got, json!({ "org_references_only": true, "affected": 1 }), "plain's own is off: its delivery changes");

    assert!(act(json!({ "action": "subscribe", "hub": "h1", "feed": "build" })).await.is_err(), "subscribe needs an agent");
}
