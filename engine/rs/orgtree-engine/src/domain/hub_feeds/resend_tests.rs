//! K43 (lead m83a9b8820a04): a post whose answer was lost is finished by the same call again, never posted twice.
//! The tool makes a fresh op on every call, so the engine finds the unanswered post by agent, feed and content and
//! sends it again under its first hub key. Against the scripted fake hub and the isolated `orginbox_queue_fixture`
//! database: `cargo test -p orgtree-engine --bin orgtree-engine -- --ignored --test-threads=1 domain::hub_feeds::resend_tests`.
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};

use super::*;
use crate::net::feeds::fake_hub;

#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_lost_answer_is_finished_by_the_same_call_again() {
    let w = rights_tests::world(json!({ "org_inbox_multi_holder": true })).await;
    w.grant("front", "@extern").await;
    // the hub keeps each post by its key; the first answer for a key is lost (503), the next one replays it
    let posts: Arc<Mutex<BTreeMap<String, u64>>> = Arc::default();
    let answered: Arc<Mutex<Vec<String>>> = Arc::default();
    let (p2, a2) = (posts.clone(), answered.clone());
    let hub = fake_hub::start(Arc::new(move |method: &str, path: &str, b: &Value| match (method, path) {
        ("GET", p) if p.starts_with("/api/feeds/resolve") => (200, json!({ "feed": { "id": "build", "state": { "mode": "off" } }, "head": "0", "changes": "M0" })),
        ("POST", "/api/feeds/read") => (200, json!({ "posts": [], "more": "0", "more_unread": "0" })),
        ("POST", "/api/feeds/send") => {
            let op = b["op"].as_str().unwrap_or("").to_string();
            let mut posts = p2.lock().unwrap();
            let n = posts.len() as u64 + 1;
            let (seq, duplicate) = match posts.get(&op) {
                Some(s) => (*s, true),
                None => {
                    posts.insert(op.clone(), n);
                    (n, false)
                }
            };
            let mut answered = a2.lock().unwrap();
            if !answered.contains(&op) {
                answered.push(op);
                return (503, json!({ "code": "feed_unavailable", "detail": "the answer was lost" }));
            }
            (200, json!({ "feed_id": "build", "post_id": format!("p{seq}"), "seq": seq.to_string(), "at": "2026-12-17T11:00:00Z", "created": false, "duplicate": duplicate }))
        }
        _ => (404, json!({ "code": "feed_not_found", "detail": "no route" })),
    }))
    .await;
    fake_hub::connect(&w.e, w.org, "h1", &hub.url, "us.9");
    let f = FeedRef { hub: "h1".into(), hub_id: fake_hub::HUB_ID.into(), slug: "build".into() };
    let front = w.ids["front"];
    let post = |op: &str, body: &str| SendArgs { op: op.into(), body: body.into(), reply_to: Some("p0".into()), ..SendArgs::default() };

    // the answer is lost: a refusal the tool can tell from the hub's own
    let e = send(&w.e, w.org, front, &f, post("call-1", "Ready")).await.unwrap_err();
    let coded = e.downcast_ref::<crate::domain::undo::Coded>().expect("a coded refusal");
    assert_eq!(coded.code, "feed_unanswered");
    // the same call again (a fresh op from the tool): finished under the first hub key
    let r = send(&w.e, w.org, front, &f, post("call-2", "Ready")).await.unwrap();
    assert_eq!(r.post_id, "p1");
    assert_eq!(posts.lock().unwrap().len(), 1, "the hub holds one post");
    let keys: Vec<String> = hub.asked.lock().unwrap().iter().filter(|a| a.1 == "/api/feeds/send").map(|a| a.2["op"].as_str().unwrap_or("").to_string()).collect();
    assert_eq!((keys.len(), keys[0] == keys[1]), (2, true), "one key, sent twice");
    // a finished post is finished: the same text again is a new post
    let e = send(&w.e, w.org, front, &f, post("call-3", "Ready")).await.unwrap_err();
    assert_eq!(e.downcast_ref::<crate::domain::undo::Coded>().map(|c| c.code), Some("feed_unanswered"));
    assert_eq!(posts.lock().unwrap().len(), 2, "a second post");
    // a changed text is another post
    let _ = send(&w.e, w.org, front, &f, post("call-4", "Changed")).await;
    assert_eq!(posts.lock().unwrap().len(), 3);
}

/// Lead m3e995b728e92 (5): an op used again with another content is refused like an op of another agent or feed,
/// in every state, and changes nothing: a sent op doesn't replay its receipt for a new text, and a pending one is
/// neither sent under its old hub key with other arguments nor marked failed, so the same post can still finish it.
#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn an_op_used_again_with_another_content_is_refused() {
    let w = rights_tests::world(json!({ "org_inbox_multi_holder": true })).await;
    w.grant("front", "@extern").await;
    // the hub answers, or loses its answers while `lose` is set
    let lose = Arc::new(Mutex::new(false));
    let sent: Arc<Mutex<Vec<(String, String)>>> = Arc::default();
    let (l2, s2) = (lose.clone(), sent.clone());
    let hub = fake_hub::start(Arc::new(move |method: &str, path: &str, b: &Value| match (method, path) {
        ("GET", p) if p.starts_with("/api/feeds/resolve") => (200, json!({ "feed": { "id": "build", "state": { "mode": "off" } }, "head": "0", "changes": "M0" })),
        ("POST", "/api/feeds/read") => (200, json!({ "posts": [], "more": "0", "more_unread": "0" })),
        ("POST", "/api/feeds/send") => {
            let mut sent = s2.lock().unwrap();
            sent.push((b["op"].as_str().unwrap_or("").to_string(), b["body"].as_str().unwrap_or("").to_string()));
            if *l2.lock().unwrap() {
                return (503, json!({ "code": "feed_unavailable", "detail": "the answer was lost" }));
            }
            let n = sent.len();
            (200, json!({ "feed_id": "build", "post_id": format!("p{n}"), "seq": n.to_string(), "at": "2026-12-17T11:00:00Z", "created": false, "duplicate": false }))
        }
        _ => (404, json!({ "code": "feed_not_found", "detail": "no route" })),
    }))
    .await;
    fake_hub::connect(&w.e, w.org, "h1", &hub.url, "us.9");
    let f = FeedRef { hub: "h1".into(), hub_id: fake_hub::HUB_ID.into(), slug: "build".into() };
    let front = w.ids["front"];
    let post = |op: &str, body: &str| SendArgs { op: op.into(), body: body.into(), ..SendArgs::default() };
    async fn state(c: &tokio_postgres::Client, op: &str) -> String {
        c.query_one("SELECT state FROM ot.hub_feed_sent WHERE op = $1", &[&op]).await.unwrap().get(0)
    }

    // a sent op: the same op with another text is refused, the hub asked nothing
    send(&w.e, w.org, front, &f, post("op-1", "Ready")).await.unwrap();
    let e = send(&w.e, w.org, front, &f, post("op-1", "Changed")).await.unwrap_err();
    assert!(e.to_string().contains("already used for another post"), "{e}");
    assert_eq!(sent.lock().unwrap().len(), 1);
    assert_eq!(state(&w.c, "op-1").await, "sent");

    // a pending op: the same refusal, and the post stays pending
    *lose.lock().unwrap() = true;
    assert!(send(&w.e, w.org, front, &f, post("op-2", "Later")).await.is_err());
    let e = send(&w.e, w.org, front, &f, post("op-2", "Other")).await.unwrap_err();
    assert!(e.to_string().contains("already used for another post"), "{e}");
    assert_eq!(sent.lock().unwrap().len(), 2, "nothing sent under the old key with other arguments");
    assert_eq!(state(&w.c, "op-2").await, "pending", "still the unanswered post K43 lets the same call finish");
    // the same post again finishes it under its first hub key
    *lose.lock().unwrap() = false;
    send(&w.e, w.org, front, &f, post("op-3", "Later")).await.unwrap();
    let sends = sent.lock().unwrap().clone();
    assert_eq!((sends[1].0 == sends[2].0, sends[2].1.as_str()), (true, "Later"));
    assert_eq!(state(&w.c, "op-2").await, "sent");
}
