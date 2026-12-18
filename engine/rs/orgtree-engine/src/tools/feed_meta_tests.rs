//! A feed post's `create` and `return_unread` in the split shape an agent writes (4.14.0 real-hub run, lead
//! mbb45d6bdf518): the card puts both inside `metadata`, and the call
//! `{"metadata":{"to":"@feed:003de042/e2e-news","create":true},"body":"..."}` was refused ("metadata takes to, kind,
//! ...; not create"), because `flat_args` didn't know either key. Every earlier test used the flat form, which no
//! agent writes. These go through `sorted`, the step `message_impl` takes before any lookup, then `feed::post_shape`.

use super::{flat_args, sorted, typing_peers};
use crate::tools::feed::{post_shape, PostShape};
use serde_json::{json, Value};

const FEED: &str = "@feed:003de042/e2e-news";

fn refusal<T: std::fmt::Debug>(r: anyhow::Result<T>) -> String {
    format!("{}", r.expect_err("must be refused"))
}

fn shape(args: &Value, force_notice: bool) -> anyhow::Result<PostShape> {
    let (flat, feed) = sorted(args, false)?;
    assert!(feed, "a post to {FEED} is a feed post: {flat}");
    post_shape(&flat, force_notice)
}

#[test]
fn metadata_takes_create_and_return_unread() {
    for key in ["create", "return_unread"] {
        let flat = flat_args(&json!({"metadata": {"to": FEED, key: true}, "body": "x"})).expect(key);
        assert_eq!(flat, json!({"to": FEED, key: true, "body": "x"}), "{key}");
    }
}

#[test]
fn create_or_return_unread_beside_metadata_is_refused_like_any_other_key() {
    for key in ["create", "return_unread"] {
        let why = refusal(flat_args(&json!({"metadata": {"to": FEED}, key: true, "body": "x"})));
        assert_eq!(why, format!("put {key} inside metadata, not beside it"));
    }
}

#[test]
fn a_split_feed_post_hands_create_and_return_unread_to_the_post() {
    let s = shape(&json!({"metadata": {"to": FEED, "create": true}, "body": "First post from the engine"}), false).unwrap();
    assert_eq!(s, PostShape { to: FEED.into(), reply_to: None, create: true, return_unread: false });
    let s = shape(&json!({"body": "x", "metadata": {"to": [FEED], "return_unread": true}}), false).unwrap();
    assert_eq!(s, PostShape { to: FEED.into(), reply_to: None, create: false, return_unread: true });
}

#[test]
fn a_split_feed_notice_with_either_key_is_still_refused_as_a_notice() {
    for key in ["create", "return_unread"] {
        let why = refusal(shape(&json!({"metadata": {"to": FEED, key: true}, "body": "x"}), true));
        assert!(why.contains("a feed post wakes nobody by itself"), "{key}: {why}");
    }
}

#[test]
fn create_or_return_unread_on_other_mail_is_refused() {
    for to in [json!("lead"), json!(["lead", "@net:alex.3f9c2a"]), json!("@net:alex.3f9c2a")] {
        for key in ["create", "return_unread"] {
            for args in [json!({"metadata": {"to": to, key: true}, "body": "x"}), json!({"to": to, key: true, "body": "x"})] {
                let why = refusal(sorted(&args, false));
                assert_eq!(why, format!("{key} is only for a post to a feed (@feed:<hub>/<slug>)"), "{args}");
            }
            // a project broadcast is never a feed post either
            let why = refusal(sorted(&json!({"to": to, key: true, "body": "x"}), true));
            assert!(why.contains("only for a post to a feed"), "{why}");
        }
    }
}

#[test]
fn false_or_null_on_other_mail_passes() {
    for v in [json!(false), Value::Null] {
        let (flat, feed) = sorted(&json!({"metadata": {"to": "lead", "create": v, "return_unread": v}, "body": "x"}), false).unwrap();
        assert!(!feed, "{flat}");
    }
}

#[test]
fn typing_never_starts_for_a_send_that_create_or_return_unread_refuses() {
    assert!(typing_peers(&json!({"to": "@net:alex.3f9c2a"})).is_some(), "the control: a plain send to a contact shows typing");
    for key in ["create", "return_unread"] {
        assert_eq!(typing_peers(&json!({"to": "@net:alex.3f9c2a", key: true})), None, "{key}");
        assert!(typing_peers(&json!({"to": "@net:alex.3f9c2a", key: false})).is_some(), "{key}: false passes");
    }
}
