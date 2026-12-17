//! The feed requests the engine sends, as the contract's own examples write them (feeds-client-contract.md A1, A3,
//! A4 with clarifications K5, K8, K9, K10, K16, K28): the common selector beside every field, booleans in a query
//! only when true, decimal strings for revisions and sequences, and explicit nulls only where a clear needs one.
use serde_json::json;

use super::*;

const S: Sel<'static> = Sel { slug: "team", hub_id: "1f0c2a9e-0000-4000-8000-00000000abcd" };

#[nolog]
fn q(pairs: &[(&'static str, &str)]) -> Vec<(&'static str, String)> {
    pairs.iter().map(|(k, v)| (*k, v.to_string())).collect()
}

#[test]
fn list_carries_the_selector_and_only_the_filters_given() {
    let hub = S.hub_id;
    assert_eq!(
        list_query(S, Some("bu"), true, Some(50), Some("L1")),
        q(&[("slug", "team"), ("hub_id", hub), ("q", "bu"), ("mine", "true"), ("limit", "50"), ("cursor", "L1")])
    );
    // K8: a false boolean is left out, not sent as "false"
    assert_eq!(list_query(S, None, false, None, None), q(&[("slug", "team"), ("hub_id", hub)]));
}

#[test]
fn resolve_picture_and_subscribers_select_the_feed() {
    let hub = S.hub_id;
    assert_eq!(feed_query(S, "build"), q(&[("slug", "team"), ("hub_id", hub), ("feed_id", "build")]));
    assert_eq!(
        subscribers_query(S, "build", Some(50), Some("F1")),
        q(&[("slug", "team"), ("hub_id", hub), ("feed_id", "build"), ("limit", "50"), ("cursor", "F1")])
    );
    assert_eq!(subscribers_query(S, "build", None, None), q(&[("slug", "team"), ("hub_id", hub), ("feed_id", "build")]));
}

#[test]
fn naming_sends_the_name_or_an_explicit_null() {
    let hub = S.hub_id;
    assert_eq!(
        name_body(S, "build", Some("Build updates"), "n1"),
        json!({"slug": "team", "hub_id": hub, "feed_id": "build", "name": "Build updates", "op": "n1"})
    );
    // K10: clearing sends null, it does not leave the key out
    assert_eq!(name_body(S, "build", None, "n2"), json!({"slug": "team", "hub_id": hub, "feed_id": "build", "name": null, "op": "n2"}));
}

#[test]
fn send_to_an_existing_feed_and_a_first_post() {
    let hub = S.hub_id;
    let files = vec!["a1".to_string()];
    let existing = SendReq { feed: "build", op: "m2", text: Some(Text::Body("Ready")), reply_to: Some("p8"), files: &files, create: None };
    assert_eq!(
        send_body(S, existing),
        json!({"slug": "team", "hub_id": hub, "feed_id": "build", "op": "m2", "body": "Ready", "reply_to": "p8", "files": ["a1"]})
    );
    let first = SendReq { feed: "build", op: "m1", text: Some(Text::Body("Starting")), reply_to: None, files: &[], create: Some(Some("Build updates")) };
    assert_eq!(
        send_body(S, first),
        json!({"slug": "team", "hub_id": hub, "feed_id": "build", "op": "m1", "body": "Starting", "name": "Build updates", "create_if_missing": true})
    );
    // a first post without a name, and long text as a staged upload
    let long = SendReq { feed: "build", op: "m3", text: Some(Text::Part("u7")), reply_to: None, files: &[], create: Some(None) };
    assert_eq!(
        send_body(S, long),
        json!({"slug": "team", "hub_id": hub, "feed_id": "build", "op": "m3", "body_part": "u7", "create_if_missing": true})
    );
    // files alone, and never return_unread (A4: resolved locally, not forwarded under the org's identity)
    let files_only = SendReq { feed: "build", op: "m4", text: None, reply_to: None, files: &files, create: None };
    let b = send_body(S, files_only);
    assert_eq!(b, json!({"slug": "team", "hub_id": hub, "feed_id": "build", "op": "m4", "files": ["a1"]}));
    assert!(b.get("return_unread").is_none());
}

#[test]
fn read_and_subscribe_carry_only_their_options() {
    let hub = S.hub_id;
    assert_eq!(
        read_body(S, "build", Some("B51"), false, Some(32)),
        json!({"slug": "team", "hub_id": hub, "feed_id": "build", "cursor": "B51", "unread_only": false, "limit": 32})
    );
    assert_eq!(read_body(S, "build", None, true, None), json!({"slug": "team", "hub_id": hub, "feed_id": "build", "unread_only": true}));
    // the org's one hub subscription: live delivery only, no history and no marks (A4)
    assert_eq!(subscribe_body(S, "build", None, Some(0)), json!({"slug": "team", "hub_id": hub, "feed_id": "build", "limit": 0}));
    assert_eq!(
        subscribe_body(S, "build", Some(true), Some(32)),
        json!({"slug": "team", "hub_id": hub, "feed_id": "build", "unread_only": true, "limit": 32})
    );
    assert_eq!(IDEMPOTENCY_KEY, "Idempotency-Key");
}

#[test]
fn state_always_carries_if_rev_as_a_decimal_string() {
    let hub = S.hub_id;
    // the contract's example
    assert_eq!(
        state_body(S, "build", "s1", 5, true, Some(true)),
        json!({"slug": "team", "hub_id": hub, "feed_id": "build", "op": "s1", "if_rev": "5", "mode": "off", "listed": true})
    );
    // K28: "0" for an account with no state on the feed yet; listed alone (the hub decides whether it ends off)
    assert_eq!(
        state_body(S, "build", "s2", 0, false, Some(false)),
        json!({"slug": "team", "hub_id": hub, "feed_id": "build", "op": "s2", "if_rev": "0", "listed": false})
    );
    assert_eq!(state_body(S, "build", "s3", 7, true, None), json!({"slug": "team", "hub_id": hub, "feed_id": "build", "op": "s3", "if_rev": "7", "mode": "off"}));
}

#[test]
fn delivery_always_carries_rev_and_cursor() {
    let hub = S.hub_id;
    assert_eq!(
        delivery_body(S, "build", 5, "M17", Some(50)),
        json!({"slug": "team", "hub_id": hub, "feed_id": "build", "rev": "5", "cursor": "M17", "limit": 50})
    );
    // K5: an empty cursor starts at the subscription's boundary, and is sent, not left out
    assert_eq!(delivery_body(S, "build", 6, "", None), json!({"slug": "team", "hub_id": hub, "feed_id": "build", "rev": "6", "cursor": ""}));
}

#[test]
fn mark_read_by_ids_through_a_sequence_or_inspected() {
    let hub = S.hub_id;
    let ids = vec!["p9".to_string(), "p10".to_string()];
    assert_eq!(
        mark_read_body(S, "build", "r1", &ids, None, true),
        json!({"slug": "team", "hub_id": hub, "feed_id": "build", "op": "r1", "ids": ["p9", "p10"], "inspected": true})
    );
    assert_eq!(mark_read_body(S, "build", "r2", &[], Some(10), false), json!({"slug": "team", "hub_id": hub, "feed_id": "build", "op": "r2", "through": "10"}));
    // K9: ids and through together are a union
    assert_eq!(
        mark_read_body(S, "build", "r3", &ids, Some(4), false),
        json!({"slug": "team", "hub_id": hub, "feed_id": "build", "op": "r3", "ids": ["p9", "p10"], "through": "4"})
    );
}
