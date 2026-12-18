//! The org's value for a feed (K55 org level; interface 8.5): only the user sets it; it rewrites no agent's own
//! value; `affected` names the live subscribers whose own `references_only` is off, empty when nothing changed; it
//! works for a feed no agent is subscribed to (the row is made through subscribe's resolve), and it moves the feed's
//! `last_at` as a use does. Against the scripted fake hub and the isolated `orginbox_queue_fixture` database:
//! `cargo test -p orgtree-engine --bin orgtree-engine -- --ignored --test-threads=1 domain::hub_feeds::flags_org_tests`.
use std::sync::Arc;

use serde_json::{json, Value};

use super::*;
use crate::domain::ops::Actor;
use crate::net::feeds::fake_hub;

#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn only_the_user_sets_the_org_value_and_it_names_who_it_changes() {
    let w = rights_tests::world(json!({ "org_inbox_multi_holder": true })).await;
    w.grant("front", "@extern").await;
    w.grant("plain", "@extern").await;
    let hub = fake_hub::start(Arc::new(move |method: &str, path: &str, _b: &Value| match (method, path) {
        ("GET", p) if p.starts_with("/api/feeds/resolve") => {
            let slug = if p.contains("feed_id=ops") { "ops" } else { "build" };
            (200, json!({ "feed": { "id": slug, "state": { "mode": "off", "listed": false, "rev": "1" } }, "head": "0", "changes": "M1" }))
        }
        ("POST", "/api/feeds/read") => (200, json!({ "posts": [], "more": "0", "more_unread": "0" })),
        ("POST", "/api/feeds/subscribe") => (200, json!({ "posts": [], "more": "0", "more_unread": "0" })),
        ("POST", "/api/feeds/delivery") => (200, json!({ "changes": [], "cursor": "M2", "more": false })),
        _ => (404, json!({ "code": "feed_not_found", "detail": "no route" })),
    }))
    .await;
    fake_hub::connect(&w.e, w.org, "h1", &hub.url, "us.9");
    let f = FeedRef { hub: "h1".into(), hub_id: fake_hub::HUB_ID.into(), slug: "build".into() };
    let (front, plain) = (w.ids["front"], w.ids["plain"]);
    let me = |id: i64, name: &str| Actor::Agent { id, name: name.into() };
    subscribe(&w.e, w.org, &me(front, "front"), front, &f, SubscribeArgs::default()).await.unwrap();
    subscribe(&w.e, w.org, &me(plain, "plain"), plain, &f, SubscribeArgs { references_only: Some(true), ..SubscribeArgs::default() }).await.unwrap();
    let own = |agent: i64| {
        let e = w.e.clone();
        async move {
            e.db.get()
                .await
                .unwrap()
                .query_one("SELECT references_only FROM ot.hub_feed_agent_subs WHERE agent_id = $1 AND ended_at IS NULL", &[&agent])
                .await
                .unwrap()
                .get::<_, bool>(0)
        }
    };
    let org_value = |slug: &'static str| {
        let e = w.e.clone();
        let org = w.org;
        async move {
            e.db.get()
                .await
                .unwrap()
                .query_opt("SELECT org_references_only, inspected_at IS NOT NULL FROM ot.hub_feeds WHERE org_id = $1 AND slug = $2", &[&org, &slug])
                .await
                .unwrap()
                .map(|r| (r.get::<_, bool>(0), r.get::<_, bool>(1)))
        }
    };

    // an agent may not
    let err = set_org_references_only(&w.e, w.org, &me(front, "front"), &f, true).await.unwrap_err();
    assert!(matches!(err.downcast_ref::<crate::domain::UserError>(), Some(crate::domain::UserError::Forbidden(_))), "{err:#}");
    assert_eq!(org_value("build").await.map(|v| v.0), Some(false));

    // the user: front's delivery changes (its own is off), plain's doesn't (its own is on); nobody's own value moves
    let r = set_org_references_only(&w.e, w.org, &Actor::User, &f, true).await.unwrap();
    assert_eq!((r.was, r.now, r.affected.clone()), (false, true, vec![front]));
    assert_eq!((org_value("build").await, own(front).await, own(plain).await), (Some((true, true)), false, true));
    let r = set_org_references_only(&w.e, w.org, &Actor::User, &f, true).await.unwrap();
    assert_eq!((r.was, r.now, r.affected), (true, true, vec![]), "nothing changed: nobody affected");
    let r = set_org_references_only(&w.e, w.org, &Actor::User, &f, false).await.unwrap();
    assert_eq!((r.was, r.now, r.affected), (true, false, vec![front]));

    // a feed no agent is subscribed to, not yet known to the org: its row is made, and it counts as used
    let ops = FeedRef { hub: "h1".into(), hub_id: fake_hub::HUB_ID.into(), slug: "ops".into() };
    let r = set_org_references_only(&w.e, w.org, &Actor::User, &ops, true).await.unwrap();
    assert_eq!((r.was, r.now, r.affected), (false, true, vec![]));
    assert_eq!(org_value("ops").await, Some((true, true)), "the row exists, limited, and its last_at moved");
}
