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
