//! Inbound Mail hub `kind` preservation (docket
//! `hubchat-options-attachment-people-can-ask-questi`, decision 4a):
//! Hubchat questions (`kind: "question"`) must be stored as `'question'` in
//! `ot.org_inbox` and delivered to agents as `'question'` (`ordinary.question`),
//! while `"message"`, omitted, retired `"request"`, and unknown kinds normalize to
//! `'message'`.
//!
//! Run with isolated fixture DB:
//! `cargo test -p orgtree-engine --bin orgtree-engine -- --ignored --test-threads=1 net::inbound_kind_tests`

use super::cancel_recipient_tests::{setup_world, SENDER_SLUG};
use serde_json::json;

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn inbound_hub_question_preserves_question_kind_and_normalizes_others() {
    let w = setup_world("http://hub.invalid").await;

    let q_env = json!({
        "id": "hc-q-1",
        "from": SENDER_SLUG,
        "to": "acme.fake",
        "kind": "question",
        "body": "Which release window?\n\nPick one:\n1. Tonight\n2. Monday",
        "sent_at": "2026-12-13T17:00:00Z",
        "attachments": []
    });
    let ack = super::deliver_inbound(&w.engine, &w.part, "h1", "http://hub.invalid", &q_env)
        .await
        .unwrap();
    assert_eq!(ack.as_deref(), Some("hc-q-1"));

    let inbox_kind: String = w
        .c
        .query_one("SELECT kind FROM ot.org_inbox WHERE org_id = $1 AND dir = 'in' AND net_id = 'hc-q-1'", &[&w.org])
        .await
        .unwrap()
        .get(0);
    assert_eq!(inbox_kind, "question", "ot.org_inbox must preserve inbound kind=question");

    let mail_row = w
        .c
        .query_one("SELECT kind, ev->>'variant' FROM ot.mail WHERE org_id = $1 AND net_id = 'hc-q-1'", &[&w.org])
        .await
        .unwrap();
    let mail_kind: String = mail_row.get(0);
    let ev_variant: Option<String> = mail_row.get(1);
    assert_eq!(mail_kind, "question", "agent copy in ot.mail must receive kind=question");
    assert_eq!(ev_variant.as_deref(), Some("ordinary.question"));

    for (id, raw_kind) in [
        ("hc-m-plain", Some("message")),
        ("hc-m-none", None),
        ("hc-m-req", Some("request")),
        ("hc-m-bogus", Some("bogus")),
    ] {
        let mut env = json!({
            "id": id,
            "from": SENDER_SLUG,
            "to": "acme.fake",
            "body": format!("body {id}"),
            "sent_at": "2026-12-13T17:01:00Z",
            "attachments": []
        });
        if let Some(k) = raw_kind {
            env["kind"] = json!(k);
        }
        super::deliver_inbound(&w.engine, &w.part, "h1", "http://hub.invalid", &env)
            .await
            .unwrap();
        let got_inbox: String = w
            .c
            .query_one("SELECT kind FROM ot.org_inbox WHERE org_id = $1 AND dir = 'in' AND net_id = $2", &[&w.org, &id])
            .await
            .unwrap()
            .get(0);
        let got_mail: String = w
            .c
            .query_one("SELECT kind FROM ot.mail WHERE org_id = $1 AND net_id = $2", &[&w.org, &id])
            .await
            .unwrap()
            .get(0);
        assert_eq!((got_inbox.as_str(), got_mail.as_str()), ("message", "message"), "{id} ({raw_kind:?})");
    }
}
