//! The feeds wire as the contract's own examples write it (feeds-client-contract.md A2-A7, clarifications K5,
//! K7, P1, P4, P5): what the engine reads from a hub, and what it leaves out when an item does not parse.
use serde_json::json;

use super::*;

#[nolog]
fn at(s: &str) -> DateTime<Utc> {
    crate::util::parse_ts(s).unwrap()
}

#[test]
#[nolog]
fn decimal_strings_are_counts_and_nothing_else_is() {
    assert_eq!(dec(&json!("10")), Some(10));
    assert_eq!(dec(&json!("0")), Some(0));
    assert_eq!(dec(&json!(7)), Some(7), "a plain number is taken too");
    assert_eq!(dec(&json!("18446744073709551615")), Some(u64::MAX));
    for bad in [json!(""), json!("-1"), json!("1.5"), json!(" 1"), json!("1e3"), json!(-1), json!(1.5), json!(null), json!("18446744073709551616"), json!("+1")] {
        assert_eq!(dec(&bad), None, "{bad}");
    }
}

#[test]
#[nolog]
fn a_feed_and_its_callers_state() {
    let f = parse_feed(&json!({"id":"build","name":"Build updates","name_at":"2026-12-17T11:00:00Z","name_by":"team.123abc","picture_at":null,
        "state":{"mode":"off","listed":true,"rev":"4","read_rev":"9","last_inspected_at":"2026-12-17T11:00:00Z","last_seen_post":"p8"}}))
    .expect("a feed");
    assert_eq!(f.id, "build");
    assert_eq!(f.name.as_deref(), Some("Build updates"));
    assert_eq!(f.name_at, Some(at("2026-12-17T11:00:00Z")));
    assert_eq!(f.name_by.as_deref(), Some("team.123abc"));
    assert_eq!(f.picture_at, None);
    assert_eq!(
        f.state,
        WState { subscribed: false, listed: true, rev: 4, read_rev: 9, start: None, last_inspected_at: Some(at("2026-12-17T11:00:00Z")), last_seen_post: Some("p8".into()) }
    );
    let s = parse_state(&json!({"mode":"subscribe","listed":true,"rev":"5","read_rev":"9","start":"10"}));
    assert!(s.subscribed);
    assert_eq!(s.start, Some(10));
    // a first visit: off, not listed, zero revisions
    assert_eq!(parse_state(&json!({"mode":"off","listed":false,"rev":"0","read_rev":"0","last_inspected_at":null,"last_seen_post":null})), WState::default());
    // a masked name (K15) stays null; a bad slug is no feed
    assert_eq!(parse_feed(&json!({"id":"build","name":null,"name_by":null,"name_at":"2026-12-17T11:00:00Z","state":{}})).unwrap().name, None);
    assert!(parse_feed(&json!({"id":"Build","state":{}})).is_none());
    assert!(parse_feed(&json!({"state":{}})).is_none());
}

#[test]
#[nolog]
fn a_post_with_its_files_reactions_and_long_body() {
    let p = parse_post(&json!({"id":"p9","feed_id":"build","seq":"9","from":"team.123abc","author_ref":"u2","at":"2026-12-17T11:10:00Z","body":"Ready",
        "reply_to":"p8","files":[{"id":"a1","name":"plan.pdf","bytes":"1040","mime":"application/pdf","sha256":"ab"}],
        "reactions":[{"emoji":"👍","count":2,"actors":["team.123abc","dev.11abcd"]}],"read":false}), &mut Vec::new())
    .expect("a post");
    assert_eq!((p.id.as_str(), p.seq, p.from.as_str(), p.author_ref.as_deref()), ("p9", 9, "team.123abc", Some("u2")));
    assert_eq!(p.at, at("2026-12-17T11:10:00Z"));
    assert_eq!((p.body.as_str(), p.body_bytes, p.reply_to.as_deref(), p.read), ("Ready", None, Some("p8"), Some(false)));
    assert_eq!(p.files, vec![WFile { id: "a1".into(), name: "plan.pdf".into(), bytes: 1040, mime: "application/pdf".into(), sha256: "ab".into() }]);
    assert_eq!(p.reactions, vec![WReaction { emoji: "👍".into(), count: 2, actors: vec!["team.123abc".into(), "dev.11abcd".into()] }]);
    // P1: a cut body carries the whole text's size; no reply is null; reactions without actors (replay, K10)
    let long = parse_post(&json!({"id":"p10","seq":"10","from":"dev.11abcd","at":"2026-12-17T11:11:00Z","body":"x","body_bytes":"70000","reply_to":null,
        "files":[],"reactions":[{"emoji":"🎉","count":1}]}), &mut Vec::new())
    .unwrap();
    assert_eq!((long.body_bytes, long.reply_to, long.read), (Some(70000), None, None));
    assert_eq!(long.reactions, vec![WReaction { emoji: "🎉".into(), count: 1, actors: vec![] }]);
    // a file that does not parse is left out and reported; a post without an id, a sequence, a sender or a time is
    // no post
    let mut lost = Vec::new();
    let half = parse_post(&json!({"id":"p11","seq":"11","from":"x.1","at":"2026-12-17T11:12:00Z","body":"y","files":[{"id":"a2"}]}), &mut lost).unwrap();
    assert!(half.files.is_empty());
    assert_eq!(lost, vec![Unreadable { kind: "file", id: Some("p11".into()), seq: Some(11) }]);
    for bad in [
        json!({"seq":"9","from":"a.1","at":"2026-12-17T11:10:00Z","body":""}),
        json!({"id":"p9","seq":"x","from":"a.1","at":"2026-12-17T11:10:00Z","body":""}),
        json!({"id":"p9","seq":"9","at":"2026-12-17T11:10:00Z","body":""}),
        json!({"id":"p9","seq":"9","from":"a.1","at":"yesterday","body":""}),
    ] {
        assert!(parse_post(&bad, &mut Vec::new()).is_none(), "{bad}");
    }
}

#[test]
#[nolog]
fn a_read_page_and_its_counts() {
    let page = parse_page(&json!({"posts":[{"id":"p41","seq":"41","from":"a.1","at":"2026-12-17T11:10:00Z","body":"b","files":[],"reactions":[]}],
        "more_unread":3,"more":38,"newer":9,"newer_unread":4,"before_cursor":"B41","unread_cursor":"U37"}))
    .expect("a page");
    assert_eq!(page.posts.len(), 1);
    assert_eq!((page.more, page.more_unread, page.newer, page.newer_unread), (38, 3, Some(9), Some(4)));
    assert_eq!((page.before_cursor.as_deref(), page.unread_cursor.as_deref()), (Some("B41"), Some("U37")));
    // an empty unread answer, and decimal strings for the counts
    assert_eq!(parse_page(&json!({"posts":[],"more_unread":0,"more":0})), Some(WPage::default()));
    assert_eq!(parse_page(&json!({"posts":[],"more_unread":"2","more":"8","before_cursor":"B9"})).unwrap().more, 8);
    // a page without its counts is not a page
    assert!(parse_page(&json!({"posts":[]})).is_none());
}

#[test]
#[nolog]
fn a_delivery_page_with_every_kind_of_change() {
    let d = parse_delivery(&json!({"changes":[
            {"type":"post","post":{"id":"p9","seq":"9","from":"a.1","at":"2026-12-17T11:10:00Z","body":"b","files":[],"reactions":[]}},
            {"type":"removed","post":{"id":"p8","feed_id":"build","seq":"8","removed":true}},
            {"type":"reactions","post_id":"p9","reactions":[{"emoji":"👍","count":2,"actors":["team.123abc","dev.11abcd"]}]},
            {"type":"reactions","post_id":"p7"},
            {"type":"name","at":"2026-12-17T11:12:00Z"},
            {"type":"picture","revision":"r1","at":"2026-12-17T11:13:00Z"},
            {"type":"typing"},
            {"type":"post","post":{"id":"bad"}}
        ],"cursor":"M21","more":false,"reset":false,"truncated":false}))
    .expect("a delivery page");
    assert_eq!(d.cursor, "M21");
    assert!(!d.more && !d.reset && !d.truncated);
    assert_eq!(d.changes.len(), 6, "an unknown kind and a post that does not parse are left out: {:?}", d.changes);
    assert!(matches!(&d.changes[0], WChange::Post(p) if p.id == "p9"));
    assert_eq!(d.changes[1], WChange::Removed { post_id: "p8".into(), seq: Some(8) });
    assert!(matches!(&d.changes[2], WChange::Reactions { post_id, reactions: Some(r) } if post_id == "p9" && r[0].actors.len() == 2));
    assert_eq!(d.changes[3], WChange::Reactions { post_id: "p7".into(), reactions: None });
    assert_eq!(d.changes[4], WChange::Name { at: Some(at("2026-12-17T11:12:00Z")) });
    assert_eq!(d.changes[5], WChange::Picture { revision: Some("r1".into()), at: Some(at("2026-12-17T11:13:00Z")) });
    // K5: truncated at the byte bound means more too; a page without a cursor is not a page
    let t = parse_delivery(&json!({"changes":[],"cursor":"M30","more":true,"reset":false,"truncated":true})).unwrap();
    assert!(t.more && t.truncated);
    assert!(parse_delivery(&json!({"changes":[],"more":false})).is_none());
}

#[test]
#[nolog]
fn resolve_send_and_news_answers() {
    let h = parse_head(&json!({"feed":{"id":"build","name":null,"state":{"mode":"subscribe","listed":true,"rev":"5","read_rev":"0","start":"10"}},
        "head":"10","changes":"M17","now":"2026-12-17T11:15:00Z"}))
    .expect("a head");
    assert_eq!((h.head, h.changes.as_str(), h.feed.state.start), (10, "M17", Some(10)));
    let s = parse_sent(&json!({"feed_id":"build","post_id":"p9","seq":"9","at":"2026-12-17T11:10:00Z","created":false,"duplicate":false,"unread":3}))
        .expect("a receipt");
    assert_eq!((s.post_id.as_str(), s.seq, s.created, s.duplicate, s.unread), ("p9", 9, false, false, Some(3)));
    assert_eq!((s.posts.clone(), s.more, s.more_unread), (None, None, None));
    let r = parse_sent(&json!({"feed_id":"build","post_id":"p1","seq":"1","at":"2026-12-17T11:10:00Z","created":true,"duplicate":false,"posts":[],"more_unread":0,"more":0}))
        .unwrap();
    assert_eq!((r.created, r.posts.map(|p| p.len()), r.more, r.more_unread, r.unread), (true, Some(0), Some(0), Some(0), None));
    let n = parse_news(&json!({"cursor":"N3","changes":[{"feed_id":"build","type":"dirty"},{"feed_id":"ops","type":"state"},
        {"feed_id":"old","type":"gone"},{"feed_id":"x","type":"refresh"},{"feed_id":"y","type":"mystery"},{"type":"dirty"}],"more":false,"reset":false}))
    .expect("news");
    assert_eq!(n.cursor, "N3");
    assert_eq!(n.changes, vec![("build".into(), Hint::Dirty), ("ops".into(), Hint::State), ("old".into(), Hint::Gone), ("x".into(), Hint::Refresh)]);
    assert_eq!(n.unreadable, 1, "a known hint without a feed is counted (the mystery kind is skipped)");
    assert!(parse_news(&json!({"changes":[]})).is_none(), "news without a cursor");
}

#[test]
#[nolog]
fn a_refusal_in_the_feeds_envelope() {
    let e = parse_error(409, &json!({"code":"feed_conflict","reason":"revision","rev":"6","detail":"the subscription changed"}));
    assert_eq!(e, WError { status: 409, code: "feed_conflict".into(), reason: Some("revision".into()), rev: Some("6".into()), detail: "the subscription changed".into() });
    let old = parse_error(403, &json!({"detail":"This hub requires an access token.","code":"hub_token_required"}));
    assert_eq!((old.code.as_str(), old.detail.as_str(), old.reason), ("hub_token_required", "This hub requires an access token.", None));
    // no body at all: the default code for the status (A7), and the status as the detail
    let bare = parse_error(410, &serde_json::Value::Null);
    assert_eq!((bare.code.as_str(), bare.detail.as_str()), ("feed_gone", "HTTP 410"));
    assert_eq!(parse_error(404, &json!({})).code, "feed_not_found");
    assert_eq!(parse_error(422, &json!({})).code, "feed_invalid");
}
