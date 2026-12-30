//! Posting (interface section 2 `send`; contract A3 Send, A4 "Orgtree send result"; design 6.5): the writing agent
//! is recorded and never sent outside; a retry of the same op replays without a second post; an inspecting sender
//! gets its own unread count before the post, or with `return_unread` its own unread posts (marked read for it
//! alone); a subscribed sender gets none of the four fields; `return_unread` is never forwarded to the hub. Against
//! the scripted fake hub and the isolated `orginbox_queue_fixture` database:
//! `cargo test -p orgtree-engine --bin orgtree-engine -- --ignored --test-threads=1 domain::hub_feeds::send_tests`.
use std::sync::{Arc, Mutex};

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
async fn an_agent_posts_and_learns_what_it_has_not_read() {
    let w = rights_tests::world(json!({ "org_inbox_multi_holder": true })).await;
    w.grant("front", "@extern").await;
    w.grant("plain", "@extern").await;
    w.grant("scout", "@extern-weak").await;
    let head = Arc::new(Mutex::new(5u64));
    let hd = head.clone();
    let hub = fake_hub::start(Arc::new(move |method: &str, path: &str, b: &Value| match (method, path) {
        ("GET", p) if p.starts_with("/api/feeds/resolve") => {
            (200, json!({ "feed": { "id": "build", "name": "Build news", "state": { "mode": "off" } }, "head": hd.lock().unwrap().to_string(), "changes": "M1" }))
        }
        // the hub shows the org's own posts too (6 on, from its address)
        ("POST", "/api/feeds/read") => {
            let h = *hd.lock().unwrap();
            let posts: Vec<Value> = (1..=h).map(|s| if s <= 5 { wpost(s) } else { json!({ "id": format!("p{s}"), "seq": s.to_string(), "from": "us.9", "at": "2026-12-17T11:00:00Z", "body": "ours" }) }).collect();
            (200, json!({ "posts": posts, "more": "0", "more_unread": "0" }))
        }
        ("POST", "/api/feeds/send") => {
            let mut h = hd.lock().unwrap();
            *h += 1;
            let created = b["create_if_missing"] == json!(true) && b["feed_id"] == "fresh";
            (200, json!({ "feed_id": b["feed_id"], "post_id": format!("p{h}"), "seq": h.to_string(), "at": "2026-12-17T11:00:00Z", "created": created, "duplicate": false, "unread": 99 }))
        }
        _ => (404, json!({ "code": "feed_not_found", "detail": "no route" })),
    }))
    .await;
    fake_hub::connect(&w.e, w.org, "h1", &hub.url, "us.9");
    let f = FeedRef { hub: "h1".into(), hub_id: fake_hub::HUB_ID.into(), slug: "build".into() };
    let (front, plain) = (w.ids["front"], w.ids["plain"]);
    let args = |op: &str, body: &str| SendArgs { op: op.into(), body: body.into(), ..SendArgs::default() };

    // an inspecting sender: its own unread count before the post, the hub's account count unused
    let r = send(&w.e, w.org, front, &f, SendArgs { reply_to: Some("p5".into()), ..args("op-1", "Ready") }).await.unwrap();
    assert_eq!((r.post_id.as_str(), r.seq, r.created, r.duplicate, r.subscribed), ("p6", 6, false, false, false));
    assert_eq!(r.unread, Some(Unread::Exact(5)));
    assert!(r.posts.is_none() && r.more.is_none() && r.more_unread.is_none());
    // a feed that was only posted to gets its name, beside the answer
    let mut name: Option<String> = None;
    for _ in 0..100 {
        name = w.c.query_one("SELECT name FROM ot.hub_feeds WHERE slug = 'build'", &[]).await.unwrap().get(0);
        if name.is_some() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert_eq!(name.as_deref(), Some("Build news"));
    let sends: Vec<Value> = hub.asked.lock().unwrap().iter().filter(|a| a.1 == "/api/feeds/send").map(|a| a.2.clone()).collect();
    assert_eq!(sends.len(), 1);
    assert_eq!((sends[0]["body"].clone(), sends[0]["reply_to"].clone()), (json!("Ready"), json!("p5")));
    assert!(sends[0].get("return_unread").is_none() && sends[0]["op"].as_str().is_some_and(|o| !o.is_empty()));
    assert!(!sends[0].to_string().contains("front"), "no agent identity leaves the org");
    let (agent, ours, state): (Option<String>, bool, String) = w
        .c
        .query_one(
            "SELECT s.agent_name, p.ours, s.state FROM ot.hub_feed_sent s JOIN ot.hub_feed_posts p ON p.feed_id = s.feed_id AND p.post_id = s.post_id WHERE s.op = 'op-1'",
            &[],
        )
        .await
        .map(|r| (r.get(0), r.get(1), r.get(2)))
        .unwrap();
    assert_eq!((agent.as_deref(), ours, state.as_str()), (Some("front"), true, "sent"), "the writer recorded with the org's own post");

    // the same op again: replayed, no second post
    let again = send(&w.e, w.org, front, &f, SendArgs { reply_to: Some("p5".into()), ..args("op-1", "Ready") }).await.unwrap();
    assert_eq!((again.post_id.as_str(), again.duplicate), ("p6", true));
    assert_eq!(hub.asked.lock().unwrap().iter().filter(|a| a.1 == "/api/feeds/send").count(), 1);
    // the same op from another agent is refused
    assert!(send(&w.e, w.org, plain, &f, args("op-1", "Mine")).await.is_err());

    // return_unread: its own unread posts before the post, oldest first, marked read for it alone; own posts excluded
    let r = send(&w.e, w.org, front, &f, SendArgs { return_unread: true, ..args("op-2", "Again") }).await.unwrap();
    assert_eq!(r.posts.as_ref().map(|p| p.iter().map(|p| p.seq).collect::<Vec<_>>()), Some(vec![1, 2, 3, 4, 5]));
    assert_eq!((r.more, r.more_unread.clone(), r.unread.clone()), (Some(0), Some(Unread::Exact(0)), None));
    let feed: i64 = w.c.query_one("SELECT id FROM ot.hub_feeds WHERE slug = 'build'", &[]).await.unwrap().get(0);
    let runs: Vec<(i64, i64)> = w
        .c
        .query("SELECT lo, hi FROM ot.hub_feed_marks WHERE feed_id = $1 AND agent_id = $2 ORDER BY lo", &[&feed, &front])
        .await
        .unwrap()
        .iter()
        .map(|r| (r.get(0), r.get(1)))
        .collect();
    assert_eq!(runs, vec![(1, 7)], "the returned posts and its own two");
    let none: i64 = w.c.query_one("SELECT count(*) FROM ot.hub_feed_marks WHERE agent_id = $1", &[&plain]).await.unwrap().get(0);
    assert_eq!(none, 0);

    // a subscribed sender gets none of the four fields
    w.c.execute("INSERT INTO ot.hub_feed_agent_subs (org_id, feed_id, agent_id, wake, start) VALUES ($1, $2, $3, true, 7)", &[&w.org, &feed, &plain]).await.unwrap();
    let r = send(&w.e, w.org, plain, &f, SendArgs { return_unread: true, ..args("op-3", "Sub") }).await.unwrap();
    assert!(r.subscribed && r.unread.is_none() && r.posts.is_none() && r.more.is_none() && r.more_unread.is_none());

    // a weak link may post; an agent without the right may not
    assert!(send(&w.e, w.org, w.ids["scout"], &f, args("op-4", "Weak")).await.is_ok());
    // (not worker: under the top-level project pool it counts as top-level and has a right; the shared tip build)
    let nobody: i64 = w
        .c
        .query_one(
            "INSERT INTO ot.agents(org_id,name,parent_id,kind,tier,state,scope,born) VALUES($1,'nobody',$2,'agent','sol','live','{}','2026-12-17') RETURNING id",
            &[&w.org, &w.ids["boss"]],
        )
        .await
        .unwrap()
        .get(0);
    let e = send(&w.e, w.org, nobody, &f, args("op-5", "No")).await.unwrap_err();
    assert!(e.to_string().contains("outside mail"), "{e}");

    // a first post creates the feed with its name
    let fresh = FeedRef { slug: "fresh".into(), ..f.clone() };
    let r = send(&w.e, w.org, front, &fresh, SendArgs { create: true, name: Some("Fresh".into()), ..args("op-6", "Hello") }).await.unwrap();
    assert!(r.created);
    let named = hub.asked.lock().unwrap().iter().any(|a| a.1 == "/api/feeds/send" && a.2["name"] == "Fresh" && a.2["create_if_missing"] == json!(true));
    assert!(named);
}
