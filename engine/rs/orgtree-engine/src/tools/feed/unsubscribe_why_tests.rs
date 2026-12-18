//! The reason a manual unsubscribe gives its `feed.unsubscribed` event (lead mf5a25ff78796 finding 1): `agent` when
//! the agent left by its own tool, `user` when the user did, through the user tools or the desktop route. The events
//! module keeps `why` only when it is one of `agent`, `user`, `retired`, `right lost`, and `unsubscribe` handed on
//! `"unsubscribed"`, so the event carried no reason. Same isolated `orginbox_queue_fixture` database as the other
//! feed tool tests:
//! `cargo test -p orgtree-engine --bin orgtree-engine -- --ignored --test-threads=1 tools::feed::unsubscribe_why_tests`.
use std::sync::Arc;

use serde_json::{json, Value};

use super::*;
use crate::domain::hub_feeds::rights_tests;
use crate::net::feeds::fake_hub;

#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn each_manual_unsubscribe_tells_who_left_it() {
    let w = rights_tests::world(json!({ "org_inbox_multi_holder": true })).await;
    for name in ["front", "boss", "scout"] {
        w.grant(name, "@extern").await;
    }
    let hub = fake_hub::start(Arc::new(|_: &str, _: &str, _: &Value| (404, json!({ "code": "feed_not_found", "detail": "no route" })))).await;
    fake_hub::connect(&w.e, w.org, "h1", &hub.url, "us.9");
    let feed: i64 = w
        .c
        .query_one("INSERT INTO ot.hub_feeds (org_id, hub, hub_id, slug) VALUES ($1, 'h1', $2, 'build') RETURNING id", &[&w.org, &fake_hub::HUB_ID])
        .await
        .unwrap()
        .get(0);
    w.c.execute("INSERT INTO ot.hub_feed_org_subs (feed_id, org_id, state, start) VALUES ($1, $2, 'on', 0)", &[&feed, &w.org]).await.unwrap();
    for name in ["front", "boss", "scout"] {
        w.c.execute("INSERT INTO ot.hub_feed_agent_subs (org_id, feed_id, agent_id, wake, start) VALUES ($1, $2, $3, true, 0)", &[&w.org, &feed, &w.ids[name]])
            .await
            .unwrap();
    }
    let mention = format!("@feed:{}/build", &fake_hub::HUB_ID[..8]);
    let (_sub, mut events) = crate::runtime::watchdogs::events::subscribe(&w.e, 991_201);
    let whys = |rx: &mut tokio::sync::mpsc::Receiver<crate::runtime::watchdogs::events::Event>| -> Vec<(String, Option<String>)> {
        std::iter::from_fn(|| rx.try_recv().ok())
            .filter(|e| e.name == crate::domain::hub_feed_events::UNSUBSCRIBED)
            .map(|e| (e.payload["agent"].as_str().unwrap_or("").to_string(), e.payload["why"].as_str().map(str::to_string)))
            .collect()
    };

    // the agent's own tool
    let front = Caller { org_id: w.org, org_slug: "feeds-r".into(), agent_id: w.ids["front"], name: "front".into() };
    run(&w.e, &front, &json!({ "action": "unsubscribe", "feed": mention })).await.expect("front leaves");
    assert_eq!(whys(&mut events), vec![("front".to_string(), Some("agent".to_string()))], "the agent left it");

    // the user tools, for a named agent
    let org = w.e.orgs.by_id(w.org).expect("the fixture's org handle");
    run_as_user(&w.e, &org, &json!({ "action": "unsubscribe", "feed": mention, "agent": "boss" })).await.expect("the user unsubscribes boss");
    assert_eq!(whys(&mut events), vec![("boss".to_string(), Some("user".to_string()))], "the user left it for boss");

    // the desktop route, for a named agent
    let act = crate::http::hub_feeds::Act {
        action: "unsubscribe".into(),
        hub: "h1".into(),
        feed: "build".into(),
        agent: Some("scout".into()),
        wake: None,
        wake_on_reference: None,
        references_only: None,
        org_references_only: None,
    };
    let _ = crate::http::hub_feeds::act(axum::extract::State(w.e.clone()), axum::extract::Path("feeds-r".to_string()), axum::Json(act))
        .await
        .map_err(|_| "the route refused")
        .expect("the desktop unsubscribes scout");
    assert_eq!(whys(&mut events), vec![("scout".to_string(), Some("user".to_string()))], "the user left it for scout, from the desktop");
}
