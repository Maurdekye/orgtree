//! The desktop's feed routes, their pure parts (interface section 5.2, as C3's client reads them at
//! feeds-ot-desktop-opus/desktop `renderer/src/api.ts`): the pinned `ViewPost` and the repeated `ref=` query.
use serde_json::json;

use super::*;
use crate::domain::hub_feeds::{FeedFile, Post, Reaction};

#[nolog]
fn post() -> Post {
    Post {
        id: "p11".into(),
        seq: 11,
        from: "bob.1".into(),
        author_ref: Some("u2".into()),
        at: chrono::DateTime::parse_from_rfc3339("2026-12-17T10:00:00Z").unwrap().with_timezone(&chrono::Utc),
        body: "x".repeat(10),
        body_bytes: Some(70000),
        reply_to: Some("p9".into()),
        files: vec![FeedFile { id: "f1".into(), name: "log.txt".into(), bytes: 12, mime: "text/plain".into(), sha256: "ab".into() }],
        reactions: vec![Reaction { emoji: "👍".into(), count: 2, actors: vec!["ann.2".into()] }],
        read: true,
        ours: false,
        agent: None,
        removed: false,
    }
}

#[test]
#[nolog]
fn a_view_post_is_the_pinned_shape() {
    let v = view_post(&post(), Some("the parent's first words"));
    assert_eq!(
        v,
        json!({
            "id": "p11", "seq": "11", "sender": "bob.1", "at": "2026-12-17T10:00:00.000Z", "body": "xxxxxxxxxx", "body_bytes": "70000",
            "reply_to": { "id": "p9", "quote": "the parent's first words" }, "removed": false,
            "reactions": [{ "emoji": "👍", "count": 2, "actors": ["ann.2"] }],
            "files": [{ "id": "f1", "name": "log.txt", "mime": "text/plain", "bytes": "12" }],
            "ours": false, "agent": null, "agent_unrecorded": false
        })
    );
    // the org's own post without a record of its agent; no reply, no cut
    let own = Post { ours: true, reply_to: None, body_bytes: None, ..post() };
    let v = view_post(&own, None);
    assert_eq!((v["agent_unrecorded"].clone(), v.get("reply_to").cloned(), v.get("body_bytes").cloned()), (json!(true), Some(json!(null)), None));
    let mine = Post { ours: true, agent: Some("front".into()), ..post() };
    assert_eq!((view_post(&mine, None)["agent"].clone(), view_post(&mine, None)["agent_unrecorded"].clone()), (json!("front"), json!(false)));
}

#[test]
#[nolog]
fn repeated_refs_are_read_in_order_and_decoded() {
    assert_eq!(
        query_values("ref=%40feed%3A96f6f426%2Fbuild&x=1&ref=%40feed%3Achat&ref=a+b", "ref"),
        vec!["@feed:96f6f426/build".to_string(), "@feed:chat".into(), "a b".into()]
    );
    assert!(query_values("", "ref").is_empty());
    assert_eq!(query_values("ref=%zz", "ref"), vec!["%zz".to_string()], "a broken escape stays as it is");
}

/// Lead mc21e9c9217e1: the `file` route names a download with `scratch_files::disposition`, so a kept copy whose
/// name has a letter outside ASCII keeps it through `filename*=UTF-8''` (the header wins over the link's own
/// `download` name). Against the scripted fake hub and the isolated `orginbox_queue_fixture` database.
#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_kept_file_downloads_under_its_own_name() {
    use sha2::Digest;
    use crate::net::feeds::fake_hub;
    let w = crate::domain::hub_feeds::rights_tests::world(json!({ "org_inbox_multi_holder": true })).await;
    let hub = fake_hub::start(Arc::new(|method: &str, path: &str, _b: &serde_json::Value| match method {
        "GET" if path.starts_with("/api/feeds/files/") => (200, serde_json::Value::String("hello".into())),
        _ => (404, json!({ "code": "feed_not_found", "detail": "no route" })),
    }))
    .await;
    fake_hub::connect(&w.e, w.org, "h1", &hub.url, "us.9");
    // the route's feed_of reads the hub's id from the features cache only; one read of the hub fills it, as the
    // desktop's list does before any file is asked for
    crate::net::feeds::hub(&w.e, w.org, "h1").await.unwrap();
    let feed: i64 = w
        .c
        .query_one("INSERT INTO ot.hub_feeds (org_id, hub, hub_id, slug) VALUES ($1, 'h1', '96f6f4261c2b4a5d9e8f0123456789ab', 'build') RETURNING id", &[&w.org])
        .await
        .unwrap()
        .get(0);
    let sha = hex::encode(sha2::Sha256::digest(b"hello"));
    let files = json!([{ "id": "f1", "name": "Gr\u{f6}\u{df}e.txt", "bytes": 5, "sha256": sha }]);
    w.c.execute(
        "INSERT INTO ot.hub_feed_posts (feed_id, seq, post_id, from_addr, at, files, ours) VALUES ($1, 1, 'p1', 'bob.1', now(), $2, false)",
        &[&feed, &files],
    )
    .await
    .unwrap();
    let q = FeedQuery { hub: "h1".into(), feed: "build".into(), cursor: None, limit: None, post: Some("p1".into()), file: Some("f1".into()), revision: None };
    let answer = file(State(w.e.clone()), Path("feeds-r".to_string()), Query(q)).await.unwrap();
    let got = answer.headers().get(header::CONTENT_DISPOSITION).unwrap().to_str().unwrap().to_string();
    assert_eq!(got, "attachment; filename=\"Gr__e.txt\"; filename*=UTF-8''Gr%C3%B6%C3%9Fe%2Etxt");
}
