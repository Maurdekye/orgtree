//! The subscription flags in the digest (K55 rev 17; lead mdcf44567cdcf approving m88b88a3f72e2 and m33311048a739 A):
//! a reference says why it is there, in today's form and in the read form; for an agent that is references only a
//! digest looks like the answer of `orgtree_feed read` (first line, the same object and field names, posts oldest
//! first, `reference` and `cut` the only fields `read` lacks, `more_unread` and `before_cursor`, then `read`'s own
//! line); what the engine can't know without the hub is left out; the caps count the rendered JSON; a waiting digest
//! remembers its form. Pure: no database.
use serde_json::{json, Value};

use super::*;

const FEED: &str = "@feed:96f6f426/shop-app";

fn post(id: &str, seq: u64, from: &str, body: &str) -> DigestPost {
    DigestPost {
        id: id.into(),
        seq,
        from: from.into(),
        at: format!("2026-12-18T12:{:02}:00Z", seq % 60),
        body: body.into(),
        body_bytes: None,
        reply_to: None,
        files: vec![],
        ours: false,
        agent: None,
        mention_note: None, cut: false,
        reference: None,
        reactions: vec![],
    }
}

fn reply_ref(id: &str) -> Option<DigestRef> {
    Some(DigestRef { mention: false, reply_to: Some(id.into()) })
}

/// The first line, the JSON object under it, and the lines after the object.
fn parts(text: &str) -> (String, Value, Vec<String>) {
    let (first, rest) = text.split_once('\n').expect("a first line");
    let mut values = serde_json::Deserializer::from_str(rest).into_iter::<Value>();
    let v = values.next().expect("the object").expect("valid JSON");
    let after = &rest[values.byte_offset()..];
    (first.to_owned(), v, after.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_owned).collect())
}

/// m33311048a739 A, approved as written: the reason in today's head line; a reply to a post that isn't the org's
/// (a weak link's, say) keeps its plain words.
#[test]
fn todays_head_line_says_why_a_reference_is_there() {
    let mut reply = post("p43", 43, "lee.0b93f2", "does your checkout send the tax line?");
    reply.reply_to = Some("p7".into());
    reply.reference = reply_ref("p7");
    let block = post_block(FEED, &reply);
    assert!(block.contains(" · reply to p7 (your org's post)"), "{block}");
    assert!(!block.contains("mentions your org"), "{block}");

    let mut mention = post("p44", 44, "lee.0b93f2", "@net:acme.4f1e2d ping");
    mention.reply_to = Some("p5".into());
    mention.reference = Some(DigestRef { mention: true, reply_to: None });
    let block = post_block(FEED, &mention);
    assert!(block.contains(" · reply to p5 · mentions your org"), "a plain reply, then the reason: {block}");
    assert!(!block.contains("(your org's post)"), "{block}");

    let mut both = reply.clone();
    both.reference = Some(DigestRef { mention: true, reply_to: Some("p7".into()) });
    assert!(post_block(FEED, &both).contains(" · reply to p7 (your org's post) · mentions your org"));

    let plain = post("p45", 45, "lee.0b93f2", "thanks");
    assert!(!post_block(FEED, &plain).contains("your org"), "not a reference: no reason");
}

#[test]
fn the_reason_in_words() {
    assert_eq!(reason_words(&DigestRef { mention: true, reply_to: None }), "mentions your org");
    assert_eq!(reason_words(&DigestRef { mention: false, reply_to: Some("p7".into()) }), "reply to p7 (your org's post)");
    assert_eq!(reason_words(&DigestRef { mention: true, reply_to: Some("p7".into()) }), "reply to p7 (your org's post); mentions your org");
}

/// m88b88a3f72e2 section 1, the approved example: three held posts and the mention that brings them, two older
/// unread posts behind the page.
#[test]
fn the_read_form_is_a_read_answer() {
    let p40 = post("p40", 40, "dana.7c21aa", "Cart totals moved to the server.");
    let mut p41 = post("p41", 41, "lee.0b93f2", "Including tax?");
    p41.reply_to = Some("p40".into());
    p41.reactions = vec![DigestReaction { emoji: "👍".into(), count: 1, actors: vec!["dana.7c21aa".into()] }];
    let mut p42 = post("p42", 42, "dana.7c21aa", &"x".repeat(5000));
    p42.files = vec![DigestFile { id: "f9".into(), name: "totals.md".into(), mime: "text/markdown".into(), bytes: 5120 }];
    let mut p43 = post("p43", 43, "lee.0b93f2", "@net:acme.4f1e2d does your checkout send the tax line?");
    p43.reply_to = Some("p38".into());
    p43.reference = Some(DigestRef { mention: true, reply_to: Some("p38".into()) });
    let sel = select_in(Form::Read, vec![p43, p42, p41, p40], 4);
    let text = render_read(FEED, Some("Shop app"), &sel, Some(2), Some("B40"));
    let (first, v, lines) = parts(&text);
    assert_eq!(
        first,
        "Feed #shop-app \"Shop app\" (@feed:96f6f426/shop-app) · references only: 4 new posts up to the newest that references your org, as orgtree_feed action=read answers them:"
    );
    assert_eq!(v["feed"], FEED);
    let ids: Vec<&str> = v["posts"].as_array().unwrap().iter().map(|p| p["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["p40", "p41", "p42", "p43"], "oldest first, as read");
    assert_eq!(v["more_unread"], 2);
    assert_eq!(v["before_cursor"], "B40");
    for absent in ["more", "newer", "newer_unread", "unread_cursor"] {
        assert!(v.get(absent).is_none(), "{absent}: the engine can't know it without the hub, or it doesn't apply");
    }
    let posts = v["posts"].as_array().unwrap();
    assert!(posts.iter().all(|p| p["read"] == false), "unread before this, as read says it");
    assert!(posts[0].get("reference").is_none() && posts[0].get("cut").is_none());
    assert_eq!(posts[1]["reply_to"], "p40");
    assert_eq!(posts[1]["reactions"], json!([{"emoji": "👍", "count": 1, "actors": ["dana.7c21aa"]}]));
    assert_eq!(posts[2]["cut"], "at 4 KB: orgtree_feed action=read feed=@feed:96f6f426/shop-app shows it whole");
    assert!(posts[2]["body"].as_str().unwrap().len() <= POST_MAX);
    assert_eq!(posts[2]["files"], json!([{"id": "f9", "name": "totals.md", "mime": "text/markdown", "bytes": 5120}]));
    assert_eq!(posts[3]["reference"], "reply to p38 (your org's post); mentions your org");
    assert_eq!(lines, ["2 more unread behind this page: orgtree_feed action=read feed=@feed:96f6f426/shop-app cursor=B40 unread_only=true"]);
}

/// The first line's forms: one reference; the edge where no shown post is a reference (it was read meanwhile, or
/// withdrawn), lead mdcf44567cdcf point 3; no display name.
#[test]
fn the_first_line_forms() {
    let mut r = post("p9", 9, "lee.0b93f2", "@net:acme.4f1e2d hi");
    r.reference = Some(DigestRef { mention: true, reply_to: None });
    let one = render_read(FEED, None, &select_in(Form::Read, vec![r], 1), Some(0), Some("B9"));
    assert_eq!(parts(&one).0, "Feed #shop-app (@feed:96f6f426/shop-app) · references only: 1 new post that references your org, as orgtree_feed action=read answers them:");
    let held: Vec<DigestPost> = (6..=8).rev().map(|s| post(&format!("p{s}"), s, "dana.7c21aa", "held")).collect();
    let three = render_read(FEED, None, &select_in(Form::Read, held, 3), Some(0), Some("B6"));
    assert_eq!(parts(&three).0, "Feed #shop-app (@feed:96f6f426/shop-app) · references only: 3 new posts held for you, as orgtree_feed action=read answers them:");
    let single = render_read(FEED, None, &select_in(Form::Read, vec![post("p6", 6, "dana.7c21aa", "held")], 1), Some(0), Some("B6"));
    assert_eq!(parts(&single).0, "Feed #shop-app (@feed:96f6f426/shop-app) · references only: 1 new post held for you, as orgtree_feed action=read answers them:");
}

/// `more_unread` as read gives it: null with read's own line while unknown; no line at 0; no `before_cursor` below
/// the feed's first post.
#[test]
fn more_unread_and_the_cursor_as_read_gives_them() {
    let sel = select_in(Form::Read, vec![post("p5", 5, "dana.7c21aa", "a")], 1);
    let (_, v, lines) = parts(&render_read(FEED, None, &sel, None, Some("B5")));
    assert_eq!(v["more_unread"], Value::Null);
    // lead K59: the digest is about one feed, so the call names it
    assert_eq!(lines, [format!("An unread count of null is not known until you read that feed: orgtree_feed action=read feed={FEED} unread_only=true")]);
    let (_, v, lines) = parts(&render_read(FEED, None, &sel, Some(0), Some("B5")));
    assert_eq!(v["more_unread"], 0);
    assert!(lines.is_empty(), "{lines:?}");
    let first = select_in(Form::Read, vec![post("p1", 1, "dana.7c21aa", "first")], 1);
    let (_, v, _) = parts(&render_read(FEED, None, &first, Some(0), None));
    assert!(v.get("before_cursor").is_none());
}

/// "A field that read has means in the digest what it means in read": a post in the read form has exactly the keys
/// `post_json` gives the same post, plus `reference` and `cut` when they apply.
#[test]
fn a_post_has_reads_own_fields() {
    let p = crate::domain::hub_feeds::Post {
        id: "p7".into(),
        seq: 7,
        from: "acme.4f1e2d".into(),
        author_ref: None,
        at: chrono::DateTime::parse_from_rfc3339("2026-12-18T12:00:00Z").unwrap().with_timezone(&chrono::Utc),
        body: "Long text preview".into(),
        body_bytes: Some(90_000),
        reply_to: Some("p3".into()),
        files: vec![crate::domain::hub_feeds::FeedFile { id: "f1".into(), name: "a.txt".into(), mime: "text/plain".into(), bytes: 3, sha256: "0".repeat(64) }],
        reactions: vec![crate::domain::hub_feeds::Reaction { emoji: "👀".into(), count: 2, actors: vec!["a.1".into(), "b.2".into()] }],
        read: false,
        ours: true,
        agent: Some("scout".into()),
        removed: false,
    };
    let read = crate::tools::feed::post_json(FEED, &p);
    let ours = read_post_json(FEED, &digest_post(&p, None));
    let keys = |v: &Value| v.as_object().unwrap().keys().cloned().collect::<Vec<_>>();
    assert_eq!(keys(&ours), keys(&read), "the same fields in the same order");
    for k in ["id", "seq", "from", "at", "by", "reply_to", "body", "body_bytes", "whole", "files", "reactions", "read"] {
        assert_eq!(ours[k], read[k], "{k}");
    }
}

/// The caps count what the read form renders: the run stops at 32 KB of rendered posts, and today's form is unchanged.
#[test]
fn the_caps_count_the_rendered_json() {
    let newest_first: Vec<DigestPost> = (1..=40).rev().map(|s| post(&format!("p{s}"), s, "dana.7c21aa", &"y".repeat(2000))).collect();
    let sel = select_in(Form::Read, newest_first.clone(), 40);
    assert!(sel.shown.len() < 40 && !sel.shown.is_empty(), "{}", sel.shown.len());
    let bytes: usize = sel.shown.iter().map(|p| serde_json::to_string_pretty(&read_post_json(FEED, p)).unwrap().len()).sum();
    assert!(bytes <= MAX_BYTES, "{bytes}");
    assert_eq!(sel.counted, 40 - sel.shown.len() as u64);
    assert_eq!(select_in(Form::Digest, newest_first.clone(), 40), select(newest_first, 40));
}

/// A waiting digest remembers its form; one written before the flags has none and is today's form. Its stored posts
/// read back without the new fields.
#[test]
fn a_waiting_digest_remembers_its_form() {
    assert_eq!(form_of(&json!({})), Form::Digest);
    assert_eq!(form_of(&json!({"form": "digest"})), Form::Digest);
    assert_eq!(form_of(&json!({"form": "read"})), Form::Read);
    assert_eq!(json!(Form::Read), json!("read"));
    let old = json!({"id": "p1", "seq": 1, "from": "a.1", "at": "2026-12-17T12:00:00Z", "body": "x", "body_bytes": null,
        "reply_to": null, "files": [], "ours": false, "agent": null, "cut": false});
    let p: DigestPost = serde_json::from_value(old).expect("a post stored before the flags");
    assert_eq!((p.reference, p.reactions.len()), (None, 0));
}
