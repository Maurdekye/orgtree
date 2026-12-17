//! `read` for one agent end to end against the scripted fake hub (interface section 2; A3; A4 "Orgtree"): the
//! right, the hub's head from resolve, the store filled from ordinary hub reads, the agent's own selection and
//! counts, exactly the returned posts marked read for that agent alone, the feed inspected, Orgtree's own cursors
//! bound to the feed and the agent. Same isolated `orginbox_queue_fixture` database as `orginbox::queue_tests`:
//! `cargo test -p orgtree-engine --bin orgtree-engine -- --ignored --test-threads=1 domain::hub_feeds::read_tests`.
use std::sync::Arc;

use serde_json::{json, Value};

use super::*;
use crate::net::feeds::fake_hub;

#[nolog]
fn wpost(seq: u64) -> Value {
    json!({ "id": format!("p{seq}"), "seq": seq.to_string(), "from": "bob.1", "at": "2026-12-17T10:00:00Z", "body": format!("post {seq}") })
}

#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn an_agent_reads_with_its_own_marks() {
    let w = rights_tests::world(json!({ "org_inbox_multi_holder": true })).await;
    w.grant("front", "@extern").await;
    w.grant("scout", "@extern-weak").await;
    let hub = fake_hub::start(Arc::new(|method: &str, path: &str, _b: &Value| match (method, path) {
        ("GET", p) if p.starts_with("/api/feeds/resolve") => (200, json!({ "feed": { "id": "build", "name": "Build", "state": { "mode": "off" } }, "head": "10", "changes": "M1" })),
        ("POST", "/api/feeds/read") => (200, json!({ "posts": (1..=10).map(wpost).collect::<Vec<_>>(), "more": "0", "more_unread": "0" })),
        _ => (404, json!({ "code": "feed_not_found", "detail": "no route" })),
    }))
    .await;
    fake_hub::connect(&w.e, w.org, "h1", &hub.url, "us.9");
    let f = FeedRef { hub: "h1".into(), hub_id: fake_hub::HUB_ID.into(), slug: "build".into() };
    let (front, scout) = (w.ids["front"], w.ids["scout"]);

    // a weak link inspects: the newest page, all unread for it
    let p = read(&w.e, w.org, scout, &f, ReadArgs { limit: Some(3), ..ReadArgs::default() }).await.unwrap();
    assert_eq!(p.posts.iter().map(|p| p.seq).collect::<Vec<_>>(), vec![8, 9, 10]);
    assert!(p.posts.iter().all(|p| !p.read));
    assert_eq!((p.more, p.more_unread.clone(), p.max_feed_history), (7, Unread::Exact(7), 256));
    assert!(p.before_cursor.is_some() && p.newer.is_none());
    let feed: i64 = w.c.query_one("SELECT id FROM ot.hub_feeds WHERE org_id = $1 AND slug = 'build'", &[&w.org]).await.unwrap().get(0);
    let marks = |agent: i64| {
        let c = &w.c;
        async move {
            c.query("SELECT lo, hi FROM ot.hub_feed_marks WHERE feed_id = $1 AND agent_id = $2 ORDER BY lo", &[&feed, &agent])
                .await
                .unwrap()
                .iter()
                .map(|r| (r.get::<_, i64>(0), r.get::<_, i64>(1)))
                .collect::<Vec<_>>()
        }
    };
    assert_eq!(marks(scout).await, vec![(8, 10)], "exactly the returned posts, for this agent");
    assert_eq!(marks(front).await, vec![], "never another agent's");
    let inspected: bool = w.c.query_one("SELECT inspected_at IS NOT NULL FROM ot.hub_feeds WHERE id = $1", &[&feed]).await.unwrap().get(0);
    assert!(inspected, "an agent's read moves inspected_at (P-6)");

    // front's own unread pages (A3's example)
    for (lo, hi) in [(1i64, 3i64), (5, 7), (9, 9)] {
        w.c.execute("INSERT INTO ot.hub_feed_marks (feed_id, agent_id, lo, hi) VALUES ($1, $2, $3, $4)", &[&feed, &front, &lo, &hi]).await.unwrap();
    }
    let p = read(&w.e, w.org, front, &f, ReadArgs { unread_only: true, limit: Some(2), ..ReadArgs::default() }).await.unwrap();
    assert_eq!(p.posts.iter().map(|p| p.seq).collect::<Vec<_>>(), vec![8, 10]);
    assert_eq!((p.more, p.more_unread.clone()), (7, Unread::Exact(1)));
    let next = p.before_cursor.clone().expect("a continuation");
    let p = read(&w.e, w.org, front, &f, ReadArgs { cursor: Some(next.clone()), unread_only: true, limit: Some(2), ..ReadArgs::default() }).await.unwrap();
    assert_eq!(p.posts.iter().map(|p| p.seq).collect::<Vec<_>>(), vec![4]);
    assert_eq!((p.more, p.more_unread.clone(), p.newer, p.newer_unread.clone()), (3, Unread::Exact(0), Some(6), Some(Unread::Exact(0))));
    assert_eq!(marks(front).await, vec![(1, 10)]);
    let reads = hub.asked.lock().unwrap().iter().filter(|a| a.1 == "/api/feeds/read").count();
    assert_eq!(reads, 2, "a read from the newest asks the hub for its newest page; a positioned one reads the covered store");

    // Orgtree's cursors are bound to the feed and the agent
    let e = read(&w.e, w.org, scout, &f, ReadArgs { cursor: Some(next), ..ReadArgs::default() }).await.unwrap_err();
    assert!(e.downcast_ref::<crate::domain::UserError>().is_some(), "another agent's cursor is refused: {e}");
    let e = read(&w.e, w.org, front, &f, ReadArgs { limit: Some(257), ..ReadArgs::default() }).await.unwrap_err();
    assert!(e.to_string().contains("256"), "the hub's cap: {e}");
    // no right, nothing read
    let e = read(&w.e, w.org, w.ids["plain"], &f, ReadArgs::default()).await.unwrap_err();
    assert!(e.to_string().contains("outside mail"), "{e}");
}
