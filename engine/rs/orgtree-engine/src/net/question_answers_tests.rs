//! Structured Hubchat question-card answers from agents (`orgtree_message` `answers`)
//! and inbound symmetry for Hubchat `meta.answers` replies
//! (docket `agents-answer-hubchat-question-cards-the-same-wa`;
//! USER 2026-12-14 `md9a6749b878c` + `m771222695ed3`).
//!
//! Unit test (no DB):
//! `cargo test --locked --offline -j1 -p orgtree-engine --bin orgtree-engine net::question_answers_tests`
//! DB-backed tests (isolated `orginbox_queue_fixture`):
//! `cargo test --locked --offline -j1 -p orgtree-engine --bin orgtree-engine -- --ignored --test-threads=1 net::question_answers_tests`

use super::cancel_recipient_tests::{setup_world, RECIPIENT_SLUG, SENDER_SLUG};
use crate::engine::Engine;
use crate::runtime::Caller;
use crate::tools::defs::{scoped_as, MailShape};
use serde_json::{json, Value};
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

const OTHER_SENDER_SLUG: &str = "carol.fake";

#[nolog]
fn know_peers(engine: &Engine, hub_addr: &str, slugs: &[&str]) {
    let entries: Vec<Value> = slugs.iter().map(|s| json!({ "slug": s })).collect();
    engine.net.rosters.pin().insert(hub_addr.to_string(), Arc::new(entries));
}

#[test]
fn answers_schema_and_typing_peers_contract() {
    for shape in [MailShape::Split, MailShape::Flat] {
        let cards = scoped_as(&json!({}), shape);
        let msg = cards
            .iter()
            .find(|c| c["name"] == "orgtree_message")
            .expect("orgtree_message card");
        let props = match shape {
            MailShape::Split => &msg["inputSchema"]["properties"]["metadata"]["properties"],
            MailShape::Flat => &msg["inputSchema"]["properties"],
        };
        let answers = props
            .get("answers")
            .unwrap_or_else(|| panic!("{shape:?}: orgtree_message schema missing `answers`"));
        assert_eq!(answers["type"], "array");
        assert_eq!(answers["minItems"], 1);
        assert_eq!(answers["maxItems"], 50);
        let item = &answers["items"];
        assert_eq!(item["type"], "object");
        assert_eq!(item["additionalProperties"], false);
        assert_eq!(item["required"], json!(["reply"]));
        assert_eq!(item["properties"]["reply"]["type"], "string");
        assert_eq!(item["properties"]["picked"]["type"], "array");
        assert_eq!(item["properties"]["picked"]["items"]["type"], "string");
        assert_eq!(item["properties"]["skip"]["type"], "boolean");
    }

    // Valid answers to one @net: peer advertise typing; invalid/non-@net:/mixed never do.
    assert_eq!(
        crate::tools::typing_peers(&json!({
            "to": "@net:bob.fake",
            "reply_to": "m1",
            "answers": [{ "reply": "m1", "picked": ["Beta"] }]
        })),
        Some(vec!["bob.fake".to_string()])
    );
    assert_eq!(
        crate::tools::typing_peers(&json!({
            "to": ["@net:bob.fake"],
            "reply_to": "m1",
            "answers": [{ "reply": "m1", "skip": true }]
        })),
        Some(vec!["bob.fake".to_string()])
    );
    for bad in [
        json!({ "to": "boss", "reply_to": "m1", "answers": [{ "reply": "m1", "picked": ["Beta"] }] }),
        json!({ "to": "user", "reply_to": "m1", "answers": [{ "reply": "m1", "picked": ["Beta"] }] }),
        json!({ "to": "@org:other", "reply_to": "m1", "answers": [{ "reply": "m1", "picked": ["Beta"] }] }),
        json!({ "to": ["@net:bob.fake", "boss"], "reply_to": "m1", "answers": [{ "reply": "m1", "picked": ["Beta"] }] }),
        json!({ "to": ["@net:bob.fake", "@net:carol.fake"], "reply_to": "m1", "answers": [{ "reply": "m1", "picked": ["Beta"] }] }),
        json!({ "to": "@net:bob.fake", "reply_to": "m1", "answers": [] }),
        json!({ "to": "@net:bob.fake", "reply_to": "m1", "answers": [{ "reply": "m1", "picked": ["Beta"], "skip": true }] }),
        json!({ "to": "@net:bob.fake", "reply_to": "m1", "answers": [{ "reply": "m1" }] }),
        json!({ "to": "@net:bob.fake", "answers": [{ "reply": "m1", "picked": ["Beta"] }] }),
    ] {
        assert_eq!(crate::tools::typing_peers(&bad), None, "typing_peers must reject {bad}");
    }
}

/// Tiny loopback `/healthz` fixture so `net::attachment_limit` completes in <1 ms
/// without external network access.
#[nolog]
async fn start_healthz_stub() -> (String, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = format!("http://{}", listener.local_addr().unwrap());
    let task = tokio::spawn(async move {
        let body = r#"{"ok":true,"features":["meta"],"max_message_bytes":10485760}"#;
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        loop {
            let Ok((mut stream, _)) = listener.accept().await else { break };
            let reply = resp.clone();
            tokio::spawn(async move {
                let mut buf = [0u8; 1024];
                let _ = stream.read(&mut buf).await;
                let _ = stream.write_all(reply.as_bytes()).await;
            });
        }
    });
    (addr, task)
}

#[nolog]
async fn deliver_card(
    w: &super::cancel_recipient_tests::World,
    hub_addr: &str,
    from: &str,
    net_id: &str,
    kind: &str,
    body: &str,
    meta: Option<Value>,
) -> String {
    let mut env = json!({
        "id": net_id,
        "from": from,
        "to": RECIPIENT_SLUG,
        "kind": kind,
        "body": body,
        "sent_at": chrono::Utc::now().to_rfc3339(),
        "attachments": []
    });
    if let Some(m) = meta {
        env["meta"] = m;
    }
    let ack = crate::util::boxed(|| super::deliver_inbound(&w.engine, &w.part, "h1", hub_addr, &env))
        .await
        .unwrap();
    assert_eq!(ack.as_deref(), Some(net_id));
    w.c.query_one(
        "SELECT uid FROM ot.mail WHERE org_id = $1 AND recipient_agent_id = $2 AND net_id = $3 ORDER BY id DESC LIMIT 1",
        &[&w.org, &w.front, &net_id],
    )
    .await
    .unwrap()
    .get(0)
}

#[nolog]
async fn latest_outgoing_payload(w: &super::cancel_recipient_tests::World) -> Value {
    let row = w
        .c
        .query_one(
            "SELECT id, org_id, peer, body, at, attachments, net_id, last_err, kind, reply_to, hub, replies, hub_thread, thread_refs, to_jsonb(i)->'answers' AS answers
               FROM ot.org_inbox i
              WHERE org_id = $1 AND dir = 'out'
              ORDER BY id DESC LIMIT 1",
            &[&w.org],
        )
        .await
        .unwrap();
    let net_id: String = row.get(6);
    super::outgoing_payload(&row, &net_id, RECIPIENT_SLUG, vec![], None).unwrap()
}

#[nolog]
async fn call_tool_boxed(engine: &Arc<Engine>, caller: &Caller, tool: &str, args: &Value) -> (bool, String) {
    crate::util::boxed(|| crate::tools::call_tool(engine, caller, tool, args, None)).await
}

#[nolog]
async fn out_count(w: &super::cancel_recipient_tests::World) -> i64 {
    w.c.query_one("SELECT count(*) FROM ot.org_inbox WHERE org_id = $1 AND dir = 'out'", &[&w.org])
        .await
        .unwrap()
        .get(0)
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn agent_answers_payload_matches_hubchat_wire_contract() {
    crate::util::boxed(|| agent_answers_payload_matches_hubchat_wire_contract_inner()).await;
}

#[nolog]
async fn agent_answers_payload_matches_hubchat_wire_contract_inner() {
    let (hub_addr, _hub_task) = start_healthz_stub().await;
    let w = crate::util::boxed(|| setup_world(&hub_addr)).await;
    know_peers(&w.engine, &hub_addr, &[SENDER_SLUG]);
    let caller = Caller {
        org_id: w.org,
        org_slug: "acme".into(),
        agent_id: w.front,
        name: "front".into(),
    };
    let peer = format!("@net:{SENDER_SLUG}");

    // Seed inbound Hubchat question cards and an ordinary message.
    let single_body = "test question\n\nPick one:\n1. option 1\n2. option 2";
    let m_single = deliver_card(
        &w,
        &hub_addr,
        SENDER_SLUG,
        "hc-q-single",
        "question",
        single_body,
        Some(json!({
            "question": { "options": ["option 1", "option 2"], "multiple": false },
            "fallback": [13, single_body.len()]
        })),
    )
    .await;

    let multi_body = "Pick any?\n\nPick one or more:\n1. A, B\n2. C\n3. 🚀 Tonight";
    let m_multi = deliver_card(
        &w,
        &hub_addr,
        SENDER_SLUG,
        "hc-q-multi",
        "question",
        multi_body,
        Some(json!({
            "question": { "options": ["A, B", "C", "🚀 Tonight"], "multiple": true },
            "fallback": [9, multi_body.len()]
        })),
    )
    .await;

    let m_open = deliver_card(
        &w,
        &hub_addr,
        SENDER_SLUG,
        "hc-q-open",
        "question",
        "Anything else for release notes?",
        None,
    )
    .await;

    // Legacy / non-meta hub card (no `meta` key, options in body suffix).
    let legacy_body = "Which channel?\n\nPick one:\n1. Beta\n2. Stable";
    let m_legacy = deliver_card(&w, &hub_addr, SENDER_SLUG, "hc-q-legacy", "question", legacy_body, None).await;

    let m_plain = deliver_card(&w, &hub_addr, SENDER_SLUG, "hc-m-plain", "message", "hello", None).await;

    let mut exported_cases = Vec::new();

    // 1. Single-choice pick + note text (split shape; exact user repro from 2026-12-14).
    let (ok, text) = call_tool_boxed(
        &w.engine,
        &caller,
        "orgtree_message",
        &json!({
            "metadata": {
                "to": peer,
                "reply_to": m_single,
                "answers": [{ "reply": m_single, "picked": ["option 1"] }]
            },
            "body": "Also checking the logs."
        }),
    )
    .await;
    assert!(ok, "case 1 single pick + note failed: {text}");
    let p1 = latest_outgoing_payload(&w).await;
    let want_prefix1 = "> test question\nAnswer: option 1\n";
    assert_eq!(p1["reply_to"], "hc-q-single");
    assert_eq!(p1["body"], format!("{want_prefix1}Also checking the logs."));
    assert_eq!(
        p1["meta"],
        json!({
            "answers": [{ "question": "hc-q-single", "picked": ["option 1"] }],
            "fallback": [0, want_prefix1.len()]
        })
    );
    exported_cases.push(json!({ "name": "single_pick_with_note", "payload": p1 }));

    // 2. Single-choice pick + empty body (flat shape).
    let (ok, text) = call_tool_boxed(
        &w.engine,
        &caller,
        "orgtree_message",
        &json!({
            "to": peer,
            "reply_to": m_single,
            "answers": [{ "reply": m_single, "picked": ["option 2"] }],
            "body": ""
        }),
    )
    .await;
    assert!(ok, "case 2 single pick empty body failed: {text}");
    let p2 = latest_outgoing_payload(&w).await;
    let want_prefix2 = "> test question\nAnswer: option 2\n";
    assert_eq!(p2["reply_to"], "hc-q-single");
    assert_eq!(p2["body"], want_prefix2);
    assert_eq!(
        p2["meta"],
        json!({
            "answers": [{ "question": "hc-q-single", "picked": ["option 2"] }],
            "fallback": [0, want_prefix2.len()]
        })
    );
    exported_cases.push(json!({ "name": "single_pick_empty_body", "payload": p2 }));

    // 3. Multi-select picks (comma label + multi-byte Unicode) + note text.
    let (ok, text) = call_tool_boxed(
        &w.engine,
        &caller,
        "orgtree_message",
        &json!({
            "metadata": {
                "to": peer,
                "reply_to": m_multi,
                "answers": [{ "reply": m_multi, "picked": ["A, B", "🚀 Tonight"] }]
            },
            "body": "Both work for me."
        }),
    )
    .await;
    assert!(ok, "case 3 multi-select pick + note failed: {text}");
    let p3 = latest_outgoing_payload(&w).await;
    let want_prefix3 = "> Pick any?\nAnswer: A, B, 🚀 Tonight\n";
    assert_eq!(p3["reply_to"], "hc-q-multi");
    assert_eq!(p3["body"], format!("{want_prefix3}Both work for me."));
    assert_eq!(
        p3["meta"],
        json!({
            "answers": [{ "question": "hc-q-multi", "picked": ["A, B", "🚀 Tonight"] }],
            "fallback": [0, want_prefix3.len()]
        })
    );
    exported_cases.push(json!({ "name": "multi_select_comma_unicode_with_note", "payload": p3 }));

    // 4. Single skip on preset-option card (empty body; no meta.answers, yes meta.fallback).
    let (ok, text) = call_tool_boxed(
        &w.engine,
        &caller,
        "orgtree_message",
        &json!({
            "metadata": {
                "to": peer,
                "reply_to": m_single,
                "answers": [{ "reply": m_single, "skip": true }]
            },
            "body": ""
        }),
    )
    .await;
    assert!(ok, "case 4 single skip failed: {text}");
    let p4 = latest_outgoing_payload(&w).await;
    let want_prefix4 = "> test question\nSkipped\n";
    assert_eq!(p4["reply_to"], "hc-q-single");
    assert_eq!(p4["body"], want_prefix4);
    assert_eq!(p4["meta"], json!({ "fallback": [0, want_prefix4.len()] }));
    exported_cases.push(json!({ "name": "single_skip_preset_card", "payload": p4 }));

    // 5. Single skip on free-response question card (empty body).
    let (ok, text) = call_tool_boxed(
        &w.engine,
        &caller,
        "orgtree_message",
        &json!({
            "metadata": {
                "to": peer,
                "reply_to": m_open,
                "answers": [{ "reply": m_open, "skip": true }]
            },
            "body": ""
        }),
    )
    .await;
    assert!(ok, "case 5 free-response skip failed: {text}");
    let p5 = latest_outgoing_payload(&w).await;
    let want_prefix5 = "> Anything else for release notes?\nSkipped\n";
    assert_eq!(p5["reply_to"], "hc-q-open");
    assert_eq!(p5["body"], want_prefix5);
    assert_eq!(p5["meta"], json!({ "fallback": [0, want_prefix5.len()] }));
    exported_cases.push(json!({ "name": "single_skip_open_card", "payload": p5 }));

    // 6. Multi-reply combining picked card + skipped card + ordinary message (empty body).
    // Mirrors Hubchat's own `questions.rs::a_reply_writes_what_older_clients_read`.
    let (ok, text) = call_tool_boxed(
        &w.engine,
        &caller,
        "orgtree_message",
        &json!({
            "metadata": {
                "to": peer,
                "replies": [m_single, m_open, m_plain],
                "answers": [
                    { "reply": m_single, "picked": ["option 1"] },
                    { "reply": m_open, "skip": true }
                ]
            },
            "body": ""
        }),
    )
    .await;
    assert!(ok, "case 6 multi-reply pick+skip+plain failed: {text}");
    let p6 = latest_outgoing_payload(&w).await;
    let want_prefix6 = "> test question\nAnswer: option 1\n> Anything else for release notes?\nSkipped\n> hello\n";
    assert_eq!(p6["reply_to"], "hc-q-single");
    assert_eq!(p6["body"], want_prefix6);
    assert_eq!(
        p6["meta"],
        json!({
            "replies": ["hc-q-single", "hc-q-open", "hc-m-plain"],
            "answers": [{ "question": "hc-q-single", "picked": ["option 1"] }],
            "fallback": [0, want_prefix6.len()]
        })
    );
    exported_cases.push(json!({ "name": "multi_reply_pick_skip_plain", "payload": p6 }));

    // 7. Multi-reply combining picked card + text-answered card + note text.
    let (ok, text) = call_tool_boxed(
        &w.engine,
        &caller,
        "orgtree_message",
        &json!({
            "metadata": {
                "to": peer,
                "replies": [m_single, m_open],
                "answers": [{ "reply": m_single, "picked": ["option 1"] }]
            },
            "body": "For release notes: add migration 0104."
        }),
    )
    .await;
    assert!(ok, "case 7 multi-reply pick + text-answered card failed: {text}");
    let p7 = latest_outgoing_payload(&w).await;
    let want_prefix7 = "> test question\nAnswer: option 1\n> Anything else for release notes?\n";
    assert_eq!(p7["reply_to"], "hc-q-single");
    assert_eq!(p7["body"], format!("{want_prefix7}For release notes: add migration 0104."));
    assert_eq!(
        p7["meta"],
        json!({
            "replies": ["hc-q-single", "hc-q-open"],
            "answers": [{ "question": "hc-q-single", "picked": ["option 1"] }],
            "fallback": [0, want_prefix7.len()]
        })
    );
    exported_cases.push(json!({ "name": "multi_reply_pick_and_text_answer", "payload": p7 }));

    // 8. Dual-range: picked answer + outgoing question with preset options (Hubchat 1.8.0 `fallbacks`).
    let (ok, text) = call_tool_boxed(
        &w.engine,
        &caller,
        "orgtree_message",
        &json!({
            "metadata": {
                "to": peer,
                "kind": "question",
                "options": ["Yes", "No"],
                "reply_to": m_single,
                "answers": [{ "reply": m_single, "picked": ["option 1"] }]
            },
            "body": "Include migration 0104?"
        }),
    )
    .await;
    assert!(ok, "case 8 dual-range pick + outgoing options failed: {text}");
    let p8 = latest_outgoing_payload(&w).await;
    let want_prefix8 = "> test question\nAnswer: option 1\n";
    let want_q_text8 = "Include migration 0104?";
    let want_suffix8 = "\n\nPick one:\n1. Yes\n2. No";
    let want_body8 = format!("{want_prefix8}{want_q_text8}{want_suffix8}");
    assert_eq!(p8["kind"], "question");
    assert_eq!(p8["reply_to"], "hc-q-single");
    assert_eq!(p8["body"], want_body8);
    let suffix_start8 = want_prefix8.len() + want_q_text8.len();
    assert_eq!(
        p8["meta"],
        json!({
            "question": { "options": ["Yes", "No"], "multiple": false },
            "answers": [{ "question": "hc-q-single", "picked": ["option 1"] }],
            "fallback": [0, want_prefix8.len()],
            "fallbacks": [[0, want_prefix8.len()], [suffix_start8, want_body8.len()]]
        })
    );
    exported_cases.push(json!({ "name": "dual_range_pick_and_outgoing_options", "payload": p8 }));

    // 9. Legacy/non-meta inbound card (options parsed from body suffix).
    let (ok, text) = call_tool_boxed(
        &w.engine,
        &caller,
        "orgtree_message",
        &json!({
            "metadata": {
                "to": peer,
                "reply_to": m_legacy,
                "answers": [{ "reply": m_legacy, "picked": ["Beta"] }]
            },
            "body": "Going with Beta."
        }),
    )
    .await;
    assert!(ok, "case 9 legacy card pick failed: {text}");
    let p9 = latest_outgoing_payload(&w).await;
    let want_prefix9 = "> Which channel?\nAnswer: Beta\n";
    assert_eq!(p9["reply_to"], "hc-q-legacy");
    assert_eq!(p9["body"], format!("{want_prefix9}Going with Beta."));
    assert_eq!(
        p9["meta"],
        json!({
            "answers": [{ "question": "hc-q-legacy", "picked": ["Beta"] }],
            "fallback": [0, want_prefix9.len()]
        })
    );
    exported_cases.push(json!({ "name": "legacy_card_pick_with_note", "payload": p9 }));

    if let Ok(path) = std::env::var("ORGTREE_ANSWERS_EXPORT_JSON") {
        let normalized = path.replace('\\', "/");
        assert!(
            normalized.starts_with("S:/orgtree/build/"),
            "export path must stay in S:/orgtree/build/: {path}"
        );
        let bundle = json!({
            "cards": {
                "hc-q-single": { "body": "test question", "kind": "question", "question": { "options": ["option 1", "option 2"], "multiple": false } },
                "hc-q-multi": { "body": "Pick any?", "kind": "question", "question": { "options": ["A, B", "C", "🚀 Tonight"], "multiple": true } },
                "hc-q-open": { "body": "Anything else for release notes?", "kind": "question" },
                "hc-q-legacy": { "body": "Which channel?", "kind": "question", "question": { "options": ["Beta", "Stable"], "multiple": false } },
                "hc-m-plain": { "body": "hello", "kind": "message" }
            },
            "cases": exported_cases
        });
        std::fs::write(&path, serde_json::to_vec_pretty(&bundle).unwrap()).unwrap();
    }
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn agent_answers_refuses_invalid_calls_before_queuing() {
    crate::util::boxed(|| agent_answers_refuses_invalid_calls_before_queuing_inner()).await;
}

#[nolog]
async fn agent_answers_refuses_invalid_calls_before_queuing_inner() {
    let (hub_addr, _hub_task) = start_healthz_stub().await;
    let w = crate::util::boxed(|| setup_world(&hub_addr)).await;
    know_peers(&w.engine, &hub_addr, &[SENDER_SLUG, OTHER_SENDER_SLUG]);
    let caller = Caller {
        org_id: w.org,
        org_slug: "acme".into(),
        agent_id: w.front,
        name: "front".into(),
    };
    let peer = format!("@net:{SENDER_SLUG}");

    // Seed cards and ordinary mail.
    let single_body = "test question\n\nPick one:\n1. option 1\n2. option 2";
    let m_single = deliver_card(
        &w,
        &hub_addr,
        SENDER_SLUG,
        "hc-q-single",
        "question",
        single_body,
        Some(json!({
            "question": { "options": ["option 1", "option 2"], "multiple": false },
            "fallback": [13, single_body.len()]
        })),
    )
    .await;

    let multi_body = "Pick any?\n\nPick one or more:\n1. A, B\n2. C";
    let m_multi = deliver_card(
        &w,
        &hub_addr,
        SENDER_SLUG,
        "hc-q-multi",
        "question",
        multi_body,
        Some(json!({
            "question": { "options": ["A, B", "C"], "multiple": true },
            "fallback": [9, multi_body.len()]
        })),
    )
    .await;

    let m_open = deliver_card(&w, &hub_addr, SENDER_SLUG, "hc-q-open", "question", "Open Q?", None).await;
    // Explicitly free-response on a meta-capable hub even though prose ends with a Pick one list.
    let m_prose_list = deliver_card(
        &w,
        &hub_addr,
        SENDER_SLUG,
        "hc-q-prose",
        "question",
        "Notes?\n\nPick one:\n1. X\n2. Y",
        Some(json!({})),
    )
    .await;
    let m_plain = deliver_card(&w, &hub_addr, SENDER_SLUG, "hc-m-plain", "message", "hello", None).await;
    let m_other_peer = deliver_card(
        &w,
        &hub_addr,
        OTHER_SENDER_SLUG,
        "hc-q-other",
        "question",
        "Other?\n\nPick one:\n1. Yes\n2. No",
        Some(json!({ "question": { "options": ["Yes", "No"], "multiple": false } })),
    )
    .await;

    // Seed a received local agent question from `boss`.
    let m_local_q = crate::util::uid("m");
    w.c.execute(
        "INSERT INTO ot.mail(uid,org_id,sender,recipient_kind,recipient_agent_id,recipient_name,kind,body,state)
         VALUES($1,$2,'boss','agent',$3,'front','question','Local?\n\nPick one:\n1. A\n2. B','delivered')",
        &[&m_local_q, &w.org, &w.front],
    )
    .await
    .unwrap();

    // Seed an outgoing question card sent BY `front` (cannot be answered by `front`).
    let (ok, sent_text) = call_tool_boxed(
        &w.engine,
        &caller,
        "orgtree_message",
        &json!({
            "metadata": { "to": peer, "kind": "question", "options": ["Alpha", "Beta"] },
            "body": "My own question?"
        }),
    )
    .await;
    assert!(ok, "setup own outgoing question failed: {sent_text}");
    let m_own_sent: String = w
        .c
        .query_one("SELECT uid FROM ot.org_inbox WHERE org_id = $1 AND dir = 'out' ORDER BY id DESC LIMIT 1", &[&w.org])
        .await
        .unwrap()
        .get(0);

    let baseline_out = out_count(&w).await;

    let cases: Vec<(&str, &str, Value, &str)> = vec![
        (
            "non-net agent recipient",
            "orgtree_message",
            json!({ "metadata": { "to": "boss", "reply_to": m_local_q, "answers": [{ "reply": m_local_q, "picked": ["A"] }] }, "body": "" }),
            "@net:",
        ),
        (
            "non-net user recipient",
            "orgtree_message",
            json!({ "metadata": { "to": "user", "reply_to": m_single, "answers": [{ "reply": m_single, "picked": ["option 1"] }] }, "body": "" }),
            "@net:",
        ),
        (
            "non-net @org recipient",
            "orgtree_message",
            json!({ "metadata": { "to": "@org:other", "reply_to": m_single, "answers": [{ "reply": m_single, "picked": ["option 1"] }] }, "body": "" }),
            "@net:",
        ),
        (
            "mixed recipient list with non-net",
            "orgtree_message",
            json!({ "metadata": { "to": [peer, "boss"], "reply_to": m_single, "answers": [{ "reply": m_single, "picked": ["option 1"] }] }, "body": "" }),
            "@net:",
        ),
        (
            "multiple @net recipients",
            "orgtree_message",
            json!({ "metadata": { "to": [peer, format!("@net:{OTHER_SENDER_SLUG}")], "reply_to": m_single, "answers": [{ "reply": m_single, "picked": ["option 1"] }] }, "body": "" }),
            "single @net:",
        ),
        (
            "orgtree_send_notice with answers",
            "orgtree_send_notice",
            json!({ "metadata": { "to": peer, "reply_to": m_single, "answers": [{ "reply": m_single, "picked": ["option 1"] }] }, "body": "" }),
            "answers",
        ),
        (
            "batch call with answers",
            "orgtree_message",
            json!({ "metadata": { "to": "proj", "jobs": ["job 1"], "answers": [{ "reply": m_single, "picked": ["option 1"] }] }, "body": "" }),
            "answers",
        ),
        (
            "answers placed beside metadata",
            "orgtree_message",
            json!({ "metadata": { "to": peer, "reply_to": m_single }, "answers": [{ "reply": m_single, "picked": ["option 1"] }], "body": "" }),
            "put answers inside metadata",
        ),
        (
            "empty answers array",
            "orgtree_message",
            json!({ "metadata": { "to": peer, "reply_to": m_single, "answers": [] }, "body": "hi" }),
            "answers",
        ),
        (
            "non-array answers",
            "orgtree_message",
            json!({ "metadata": { "to": peer, "reply_to": m_single, "answers": "option 1" }, "body": "hi" }),
            "answers",
        ),
        (
            "unknown key in answer entry",
            "orgtree_message",
            json!({ "metadata": { "to": peer, "reply_to": m_single, "answers": [{ "reply": m_single, "picked": ["option 1"], "bogus": 1 }] }, "body": "" }),
            "bogus",
        ),
        (
            "both picked and skip",
            "orgtree_message",
            json!({ "metadata": { "to": peer, "reply_to": m_single, "answers": [{ "reply": m_single, "picked": ["option 1"], "skip": true }] }, "body": "" }),
            "both",
        ),
        (
            "neither picked nor skip",
            "orgtree_message",
            json!({ "metadata": { "to": peer, "reply_to": m_single, "answers": [{ "reply": m_single }] }, "body": "" }),
            "picked",
        ),
        (
            "skip false without picked",
            "orgtree_message",
            json!({ "metadata": { "to": peer, "reply_to": m_single, "answers": [{ "reply": m_single, "skip": false }] }, "body": "" }),
            "picked",
        ),
        (
            "missing reply_to and replies",
            "orgtree_message",
            json!({ "metadata": { "to": peer, "answers": [{ "reply": m_single, "picked": ["option 1"] }] }, "body": "" }),
            "reply_to",
        ),
        (
            "answer reply not in reply_to",
            "orgtree_message",
            json!({ "metadata": { "to": peer, "reply_to": m_plain, "answers": [{ "reply": m_single, "picked": ["option 1"] }] }, "body": "" }),
            "reply_to or replies",
        ),
        (
            "duplicate reply entry in answers",
            "orgtree_message",
            json!({ "metadata": { "to": peer, "reply_to": m_multi, "answers": [{ "reply": m_multi, "picked": ["A, B"] }, { "reply": m_multi, "picked": ["C"] }] }, "body": "" }),
            "more than once",
        ),
        (
            "reply is ordinary non-question @net mail",
            "orgtree_message",
            json!({ "metadata": { "to": peer, "reply_to": m_plain, "answers": [{ "reply": m_plain, "picked": ["option 1"] }] }, "body": "" }),
            "not a question card",
        ),
        (
            "reply is local agent question, not @net",
            "orgtree_message",
            json!({ "metadata": { "to": peer, "reply_to": m_local_q, "answers": [{ "reply": m_local_q, "picked": ["A"] }] }, "body": "" }),
            "@net:",
        ),
        (
            "reply is own sent @net question card",
            "orgtree_message",
            json!({ "metadata": { "to": peer, "reply_to": m_own_sent, "answers": [{ "reply": m_own_sent, "picked": ["Alpha"] }] }, "body": "" }),
            "received",
        ),
        (
            "reply is question card from another @net contact",
            "orgtree_message",
            json!({ "metadata": { "to": peer, "reply_to": m_other_peer, "answers": [{ "reply": m_other_peer, "picked": ["Yes"] }] }, "body": "" }),
            OTHER_SENDER_SLUG,
        ),
        (
            "picked on free-response @net question card",
            "orgtree_message",
            json!({ "metadata": { "to": peer, "reply_to": m_open, "answers": [{ "reply": m_open, "picked": ["Yes"] }] }, "body": "" }),
            "no preset options",
        ),
        (
            "picked on meta-explicit free-response card whose prose ends in Pick one list",
            "orgtree_message",
            json!({ "metadata": { "to": peer, "reply_to": m_prose_list, "answers": [{ "reply": m_prose_list, "picked": ["X"] }] }, "body": "" }),
            "no preset options",
        ),
        (
            "unknown option label",
            "orgtree_message",
            json!({ "metadata": { "to": peer, "reply_to": m_single, "answers": [{ "reply": m_single, "picked": ["option 3"] }] }, "body": "" }),
            "unknown option",
        ),
        (
            "wrong-case option label",
            "orgtree_message",
            json!({ "metadata": { "to": peer, "reply_to": m_single, "answers": [{ "reply": m_single, "picked": ["OPTION 1"] }] }, "body": "" }),
            "unknown option",
        ),
        (
            "empty picked array",
            "orgtree_message",
            json!({ "metadata": { "to": peer, "reply_to": m_single, "answers": [{ "reply": m_single, "picked": [] }] }, "body": "" }),
            "picked",
        ),
        (
            "two options on single-choice card",
            "orgtree_message",
            json!({ "metadata": { "to": peer, "reply_to": m_single, "answers": [{ "reply": m_single, "picked": ["option 1", "option 2"] }] }, "body": "" }),
            "single-choice",
        ),
        (
            "duplicate option in picked",
            "orgtree_message",
            json!({ "metadata": { "to": peer, "reply_to": m_multi, "answers": [{ "reply": m_multi, "picked": ["A, B", "A, B"] }] }, "body": "" }),
            "duplicate",
        ),
        (
            "skip combined with non-empty body text",
            "orgtree_message",
            json!({ "metadata": { "to": peer, "reply_to": m_single, "answers": [{ "reply": m_single, "skip": true }] }, "body": "I will answer later." }),
            "skip",
        ),
        (
            "empty body with unlisted received question card in replies",
            "orgtree_message",
            json!({ "metadata": { "to": peer, "replies": [m_single, m_open], "answers": [{ "reply": m_single, "picked": ["option 1"] }] }, "body": "" }),
            "skip",
        ),
    ];

    for (label, tool_name, args, expect_substr) in cases {
        let (ok, err_text) = call_tool_boxed(&w.engine, &caller, tool_name, &args).await;
        assert!(!ok, "refusal case `{label}` unexpectedly succeeded: {err_text}");
        assert!(
            err_text.to_lowercase().contains(&expect_substr.to_lowercase()),
            "refusal case `{label}` error `{err_text}` missing expected hint `{expect_substr}`"
        );
        assert_eq!(
            out_count(&w).await,
            baseline_out,
            "refusal case `{label}` queued a row before refusing"
        );
    }

    // META_MAX > 4096 bytes refusal before queuing: 5 multi-select cards with 10x100-char labels.
    let mut big_replies = Vec::new();
    let mut big_answers = Vec::new();
    for i in 0..5 {
        let opts: Vec<String> = (0..10).map(|j| format!("{i}{j}{}", "x".repeat(98))).collect();
        let mut body = format!("Big card {i}?\n\nPick one or more:");
        for (idx, o) in opts.iter().enumerate() {
            body.push_str(&format!("\n{}. {o}", idx + 1));
        }
        let m = deliver_card(
            &w,
            &hub_addr,
            SENDER_SLUG,
            &format!("hc-q-big-{i}"),
            "question",
            &body,
            Some(json!({ "question": { "options": opts, "multiple": true } })),
        )
        .await;
        big_answers.push(json!({ "reply": m, "picked": opts }));
        big_replies.push(m);
    }
    let (ok, err_text) = call_tool_boxed(
        &w.engine,
        &caller,
        "orgtree_message",
        &json!({
            "metadata": { "to": peer, "replies": big_replies, "answers": big_answers },
            "body": ""
        }),
    )
    .await;
    assert!(!ok, "oversized meta (>4096 bytes) unexpectedly succeeded: {err_text}");
    assert!(err_text.contains("4096"), "oversized meta error should mention 4096 bytes: {err_text}");
    assert_eq!(out_count(&w).await, baseline_out, "oversized meta must not queue a row");
}

#[nolog]
async fn deliver_and_render_inbound_answer(
    w: &super::cancel_recipient_tests::World,
    hub_addr: &str,
    net_id: &str,
    body: &str,
    reply_to: &str,
    meta: Value,
) -> (String, String) {
    let env = json!({
        "id": net_id,
        "from": SENDER_SLUG,
        "to": RECIPIENT_SLUG,
        "kind": "message",
        "reply_to": reply_to,
        "body": body,
        "meta": meta,
        "sent_at": chrono::Utc::now().to_rfc3339(),
        "attachments": []
    });
    let ack = crate::util::boxed(|| super::deliver_inbound(&w.engine, &w.part, "h1", hub_addr, &env))
        .await
        .unwrap();
    assert_eq!(ack.as_deref(), Some(net_id));
    let raw: Value = w
        .c
        .query_one(
            "SELECT to_jsonb(m) FROM ot.mail m WHERE org_id = $1 AND recipient_agent_id = $2 AND net_id = $3",
            &[&w.org, &w.front, &net_id],
        )
        .await
        .unwrap()
        .get(0);
    let mail = crate::runtime::actor::mail_of(&raw);
    let rendered = crate::runtime::envelope::mail_block(&[&mail], &Default::default(), true);
    (mail.body, rendered)
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn inbound_hubchat_structured_answers_reach_agent_readable() {
    let (hub_addr, _hub_task) = start_healthz_stub().await;
    let w = crate::util::boxed(|| setup_world(&hub_addr)).await;
    know_peers(&w.engine, &hub_addr, &[SENDER_SLUG]);
    let caller = Caller {
        org_id: w.org,
        org_slug: "acme".into(),
        agent_id: w.front,
        name: "front".into(),
    };
    let peer = format!("@net:{SENDER_SLUG}");

    // Agent sends two question cards to the person.
    for (body, opts) in [
        ("Which channel should rc4 go to?", json!(["Beta", "Stable"])),
        ("Anything else for rc4?", json!(["Keep", "Drop"])),
    ] {
        let (ok, text) = call_tool_boxed(
            &w.engine,
            &caller,
            "orgtree_message",
            &json!({ "metadata": { "to": peer, "kind": "question", "options": opts }, "body": body }),
        )
        .await;
        assert!(ok, "sending agent question card failed: {text}");
    }
    let out_rows = w
        .c
        .query("SELECT net_id FROM ot.org_inbox WHERE org_id = $1 AND dir = 'out' ORDER BY id ASC", &[&w.org])
        .await
        .unwrap();
    let q1_net: String = out_rows[0].get(0);
    let q2_net: String = out_rows[1].get(0);

    // 1. Person picks "Beta" with no note text.
    let p1 = "> Which channel should rc4 go to?\nAnswer: Beta\n";
    let (body1, block1) = deliver_and_render_inbound_answer(
        &w,
        &hub_addr,
        "hc-ans-1",
        p1,
        &q1_net,
        json!({ "answers": [{ "question": q1_net, "picked": ["Beta"] }], "fallback": [0, p1.len()] }),
    )
    .await;
    assert_eq!(body1, "Answer: Beta\n", "redundant quote line stripped; Answer stays readable");
    assert!(block1.contains("↩ IN REPLY TO"), "{block1}");
    assert!(block1.contains("Answer: Beta"), "{block1}");

    // 2. Person picks "Beta" AND writes a note.
    let p2_pre = "> Which channel should rc4 go to?\nAnswer: Beta\n";
    let p2_body = format!("{p2_pre}Ship it tonight.");
    let (body2, block2) = deliver_and_render_inbound_answer(
        &w,
        &hub_addr,
        "hc-ans-2",
        &p2_body,
        &q1_net,
        json!({ "answers": [{ "question": q1_net, "picked": ["Beta"] }], "fallback": [0, p2_pre.len()] }),
    )
    .await;
    assert_eq!(body2, "Answer: Beta\nShip it tonight.");
    assert!(block2.contains("↩ IN REPLY TO") && block2.contains("Answer: Beta") && block2.contains("Ship it tonight."), "{block2}");

    // 3. Person skips with empty reply.
    let p3 = "> Which channel should rc4 go to?\nSkipped\n";
    let (body3, block3) = deliver_and_render_inbound_answer(
        &w,
        &hub_addr,
        "hc-ans-3",
        p3,
        &q1_net,
        json!({ "fallback": [0, p3.len()] }),
    )
    .await;
    assert_eq!(body3, "Skipped\n");
    assert!(block3.contains("↩ IN REPLY TO") && block3.contains("Skipped"), "{block3}");

    // 4. Person multi-replies: picks "Beta" on q1, skips q2, adds note.
    let p4_pre = "> Which channel should rc4 go to?\nAnswer: Beta\n> Anything else for rc4?\nSkipped\n";
    let p4_body = format!("{p4_pre}Let's go.");
    let (body4, block4) = deliver_and_render_inbound_answer(
        &w,
        &hub_addr,
        "hc-ans-4",
        &p4_body,
        &q1_net,
        json!({
            "replies": [q1_net, q2_net],
            "answers": [{ "question": q1_net, "picked": ["Beta"] }],
            "fallback": [0, p4_pre.len()]
        }),
    )
    .await;
    assert!(body4.contains("Answer: Beta") && body4.contains("Skipped") && body4.contains("Let's go."), "{body4}");
    assert_eq!(block4.matches("↩ IN REPLY TO").count(), 2, "both answered cards quoted in turn envelope: {block4}");
}
