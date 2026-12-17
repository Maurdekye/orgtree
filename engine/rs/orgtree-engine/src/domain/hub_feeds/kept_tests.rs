//! A post's file kept on disk (lead m4f039f462332): the copy's name follows the upload route's rule and is one
//! Windows neither changes nor reserves; the name shown stays the post's own. Against the scripted fake hub and the
//! isolated `orginbox_queue_fixture` database:
//! `cargo test -p orgtree-engine --bin orgtree-engine -- --ignored --test-threads=1 domain::hub_feeds::kept_tests`.
use std::sync::Arc;

use serde_json::{json, Value};
use sha2::Digest;

use super::*;
use crate::net::feeds::fake_hub;

#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_kept_file_gets_a_name_windows_keeps() {
    let w = rights_tests::world(json!({ "org_inbox_multi_holder": true })).await;
    let hub = fake_hub::start(Arc::new(|method: &str, path: &str, _b: &Value| match method {
        "GET" if path.starts_with("/api/feeds/files/") => (200, Value::String("hello".into())),
        _ => (404, json!({ "code": "feed_not_found", "detail": "no route" })),
    }))
    .await;
    fake_hub::connect(&w.e, w.org, "h1", &hub.url, "us.9");
    let feed: i64 = w
        .c
        .query_one("INSERT INTO ot.hub_feeds (org_id, hub, hub_id, slug) VALUES ($1, 'h1', '96f6f4261c2b4a5d9e8f0123456789ab', 'build') RETURNING id", &[&w.org])
        .await
        .unwrap()
        .get(0);
    let sha = hex::encode(sha2::Sha256::digest(b"hello"));
    let files = json!([
        { "id": "f1", "name": "..\\..\\a:b?.txt", "bytes": 5, "sha256": sha },
        { "id": "f2", "name": "NUL.txt", "bytes": 5, "sha256": sha },
    ]);
    w.c.execute(
        "INSERT INTO ot.hub_feed_posts (feed_id, seq, post_id, from_addr, at, files, ours) VALUES ($1, 1, 'p1', 'bob.1', now(), $2, false)",
        &[&feed, &files],
    )
    .await
    .unwrap();
    let f = FeedRef { hub: "h1".into(), hub_id: fake_hub::HUB_ID.into(), slug: "build".into() };
    let base = w.e.cfg.path("uploads").join("feeds-r").join("@feeds").join(feed.to_string()).join("p1");
    for (file_id, want) in [("f1", None), ("f2", Some("file.txt"))] {
        let to = kept_file(&w.e, w.org, &f, "p1", file_id).await.unwrap();
        assert_eq!(to.parent(), Some(base.join(file_id).as_path()), "{file_id}: inside its own folder");
        let name = to.file_name().unwrap().to_string_lossy().to_string();
        assert!(crate::http::scratch_files::upload_name(&name), "{file_id}: {name:?} is a name Windows keeps");
        if let Some(want) = want {
            assert_eq!(name, want, "a reserved name becomes file with its extension");
        }
        assert_eq!(std::fs::read(&to).unwrap(), b"hello", "{file_id}: the bytes, checked against the digest");
        assert_eq!(kept_file(&w.e, w.org, &f, "p1", file_id).await.unwrap(), to, "{file_id}: the kept copy is found again");
    }
    #[cfg(windows)]
    assert!(base.join("f1").join("a_b_.txt").is_file(), "the last part by the upload route's rule");
}

/// Lead mc20d0540969b: a kept name is at most 100 UTF-16 units, counted by character; the stem is cut and the
/// extension kept, and a name of exactly 100 units stays as it is.
#[test]
#[nolog]
fn a_kept_name_is_bounded_with_its_extension() {
    let long = format!("{}.pdf", "a".repeat(296));
    let k = kept_name(&long);
    assert_eq!((k.encode_utf16().count(), k.ends_with(".pdf")), (100, true), "{k}");
    let exact = format!("{}.pdf", "b".repeat(96));
    assert_eq!(kept_name(&exact), exact);
    // two units a character (an alphanumeric one, which clean_name keeps), never cut inside one
    let wide = format!("{}.pdf", "\u{1D400}".repeat(150));
    let k = kept_name(&wide);
    assert_eq!((k.encode_utf16().count(), k.ends_with(".pdf")), (100, true), "{k}");
}
