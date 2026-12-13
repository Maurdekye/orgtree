//! Retire `kind="request"` red/green tests (Orgtree 4.12.0, docket
//! `retire-the-request-message-kind-mail-hub-rejects`).

use super::*;
use crate::tools::defs::{scoped_as, MailShape};
use serde_json::json;

#[test]
fn retire_request_removed_from_orgtree_message_schema_and_kind_validator() {
    for shape in [MailShape::Flat, MailShape::Split] {
        let card = scoped_as(&json!(["messaging"]), shape)
            .into_iter()
            .find(|c| c["name"] == "orgtree_message")
            .expect("orgtree_message tool card");
        let kind_schema = if shape == MailShape::Flat {
            &card["inputSchema"]["properties"]["kind"]
        } else {
            &card["inputSchema"]["properties"]["metadata"]["properties"]["kind"]
        };
        assert_eq!(kind_schema["enum"], json!(["message", "question"]), "{shape:?}: {kind_schema}");
    }

    // Stored kind must refuse "request" (never silently map it to "message").
    assert_eq!(stored_kind("message"), Some("message"));
    assert_eq!(stored_kind("question"), Some("question"));
    assert_eq!(stored_kind("request"), None, "kind=request must be refused, never silently mapped");

    // Typing preview must not fire for retired kind=request.
    assert_eq!(
        typing_peers(&json!({ "to": "@net:a.1", "kind": "request" })),
        None,
        "typing_peers must reject kind=request"
    );

    // Historical stored kind="request" rows must display as plain "message".
    assert_eq!(crate::domain::mail::shown_kind("request"), "message");
    assert_eq!(crate::domain::mail::shown_kind("question"), "question");
    assert_eq!(crate::domain::mail::shown_kind("message"), "message");

    // Hire/rehire/staff kickoff_kind must refuse retired "request" with a clear error.
    let err = crate::domain::ops::validate_kickoff_kind("request")
        .expect_err("kickoff_kind=request must be refused")
        .to_string();
    assert!(err.contains("retired") && err.contains("message"), "unexpected error: {err}");
    assert_eq!(crate::domain::ops::validate_kickoff_kind("message").unwrap(), "message");
    assert_eq!(crate::domain::ops::validate_kickoff_kind("question").unwrap(), "question");

    // New ordinary events must not emit ordinary.request.
    assert_eq!(crate::events::ordinary("a", "request", false, "hi")["variant"], json!("ordinary.message"));
}
