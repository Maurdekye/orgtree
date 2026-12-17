//! A known item the engine cannot read is never dropped silently (lead review 2026-12-17 m384fcf8fc57f): a post
//! or a withdrawal that doesn't parse is reported beside the page with what of it could be read, so the intake logs
//! it and its range is not claimed as covered. A change of a kind the engine doesn't know is skipped (A7).
use serde_json::json;

use super::*;

#[test]
#[nolog]
fn a_delivery_reports_the_known_changes_it_could_not_read() {
    let d = parse_delivery(&json!({"changes":[
            {"type":"post","post":{"id":"p9","seq":"9","from":"a.1","at":"2026-12-17T11:10:00Z","body":"b"}},
            {"type":"post","post":{"id":"p12","seq":"12","from":"a.1"}},
            {"type":"post","post":{"seq":"13"}},
            {"type":"post"},
            {"type":"removed","post":{"seq":"8","removed":true}},
            {"type":"reactions","reactions":[]},
            {"type":"typing"},
            {"other":1}
        ],"cursor":"M21","more":false}))
    .expect("a delivery page");
    assert_eq!(d.changes.len(), 1, "{:?}", d.changes);
    assert_eq!(
        d.unreadable,
        vec![
            Unreadable { kind: "post", id: Some("p12".into()), seq: Some(12) },
            Unreadable { kind: "post", id: None, seq: Some(13) },
            Unreadable { kind: "post", id: None, seq: None },
            Unreadable { kind: "removed", id: None, seq: Some(8) },
            Unreadable { kind: "reactions", id: None, seq: None },
        ],
        "an unknown kind is skipped, a known one that doesn't parse is reported"
    );
}

#[test]
#[nolog]
fn a_page_reports_the_posts_it_could_not_read() {
    let p = parse_page(&json!({"posts":[
            {"id":"p41","seq":"41","from":"a.1","at":"2026-12-17T11:10:00Z","body":"b"},
            {"id":"p42","seq":"42","from":"a.1","body":"no time"}
        ],"more":"0","more_unread":"0"}))
    .expect("a page");
    assert_eq!(p.posts.len(), 1);
    assert_eq!(p.unreadable, vec![Unreadable { kind: "post", id: Some("p42".into()), seq: Some(42) }]);
    // a file that can't be read leaves its post and is reported with it (lead m9469b043260f)
    let file = json!({"id":"f1","name":"a.txt","bytes":"3","mime":"text/plain","sha256":"ab"});
    let p = parse_page(&json!({"posts":[
            {"id":"p43","seq":"43","from":"a.1","at":"2026-12-17T11:10:00Z","body":"b","files":[file.clone(), {"id":"f2","name":"b.txt","bytes":"3"}]}
        ],"more":"0","more_unread":"0"}))
    .expect("a page");
    assert_eq!(p.posts[0].files.len(), 1, "the readable file stays");
    assert_eq!(p.unreadable, vec![Unreadable { kind: "file", id: Some("p43".into()), seq: Some(43) }]);
    let d = parse_delivery(&json!({"changes":[{"type":"post","post":{"id":"p44","seq":"44","from":"a.1","at":"2026-12-17T11:10:00Z","files":[{"name":"x"}]}}],"cursor":"M22"}))
        .expect("a delivery page");
    assert_eq!(d.changes.len(), 1);
    assert_eq!(d.unreadable, vec![Unreadable { kind: "file", id: Some("p44".into()), seq: Some(44) }]);
    // a whole page reads nothing as unreadable
    assert!(parse_page(&json!({"posts":[],"more":0,"more_unread":0})).unwrap().unreadable.is_empty());
}

/// Lead meea0a9c08b6c (8): a feed list's row or a subscriber row that doesn't parse is reported beside the rows
/// that do (the caller logs them with the hub), never dropped silently; the answer still goes out.
#[test]
#[nolog]
fn a_list_and_a_subscriber_page_report_the_rows_they_could_not_read() {
    let (feeds, lost) = parse_list(&json!({"items":[
        {"id":"build","state":{"mode":"off"}},
        {"id":"Not A Slug","state":{"mode":"off"}},
        {"name":"no id"}
    ]}));
    assert_eq!(feeds.iter().map(|f| f.id.as_str()).collect::<Vec<_>>(), vec!["build"]);
    assert_eq!(lost, vec![Unreadable { kind: "feed", id: Some("Not A Slug".into()), seq: None }, Unreadable { kind: "feed", id: None, seq: None }]);
    let (subs, lost) = parse_subscribers(&json!({"items":[{"from":"a.1"},{"author_ref":"x"},{"from":""}],"count":"3"}));
    assert_eq!(subs, vec![("a.1".to_string(), None)]);
    assert_eq!(lost.len(), 2, "both rows without a sender are reported");
    assert!(lost.iter().all(|u| u.kind == "subscriber"));
}
