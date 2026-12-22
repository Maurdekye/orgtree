//! Synchronous atomic hub read-claim verification before agent turn delivery
//! (docket `unsend-refused-as-already-delivered-for-a-messag`; @integ-sol-d bounce
//! `m7b4b6149a1b1`; @coordinator-opus ruling `m5e1d2e5e2994`).
//!
//! Covers all four required intervals on real `Actor` delivery paths (`steer_agy`,
//! `on_hook`, `start_turn`) plus `orgtree_inbox` (`fetch` and Org-DND `pull`):
//!   1. Cancel before the claim (withdrawn locally, never marked `delivering`, never enters turn).
//!   2. Cancel racing the claim (exactly one wins, verified both ways + unassisted concurrent loop).
//!   3. Cancel after the claim (refuses `409 already_read` even while `state = 'delivering'` before ack).
//!   4. Hub unreachable (~3 s timeout -> delivered locally for availability, limit logged, read retried
//!      as today -> hub records `late_read_at` on the cancelled message).

use super::{Actor, Startup, Turn};
use crate::net::cancel_recipient_tests as hub_fx;
use crate::runtime::Caller;
use serde_json::{json, Value};
use std::io::Write;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::Notify;
use tracing::instrument::WithSubscriber;

#[derive(Clone, Default)]
struct LogCapture(Arc<Mutex<Vec<u8>>>);

impl LogCapture {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().unwrap()).into_owned()
    }
}

struct CaptureWriter(Arc<Mutex<Vec<u8>>>);

impl Write for CaptureWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for LogCapture {
    type Writer = CaptureWriter;
    fn make_writer(&'a self) -> Self::Writer {
        CaptureWriter(self.0.clone())
    }
}

#[nolog]
async fn build_actor(w: &hub_fx::World) -> Actor {
    let client = w.engine.db.get().await.unwrap();
    let row = client
        .query_one(
            "SELECT name, coalesce((extra->>'cost_seen')::float8, 0), tier, extra->'cache_receipt', kind FROM ot.agents WHERE id = $1",
            &[&w.front],
        )
        .await
        .unwrap();
    Actor::new(w.engine.clone(), w.handle.clone(), Startup { connection: client, row })
        .await
        .unwrap()
}

#[nolog]
async fn insert_turn(w: &hub_fx::World) -> i64 {
    w.c.query_one(
        "INSERT INTO ot.turns (agent_id, started_at, account, api_key, model) VALUES ($1, now(), NULL, false, 'sol') RETURNING id",
        &[&w.front],
    )
    .await
    .unwrap()
    .get(0)
}

#[nolog]
async fn mail_and_inbox_counts(w: &hub_fx::World, net_id: &str) -> (i64, i64) {
    let row = w
        .c
        .query_one(
            "SELECT (SELECT count(*) FROM ot.mail WHERE org_id=$1 AND net_id=$2),
                    (SELECT count(*) FROM ot.org_inbox WHERE org_id=$1 AND dir='in' AND net_id=$2)",
            &[&w.org, &net_id],
        )
        .await
        .unwrap();
    (row.get(0), row.get(1))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn red_cancel_before_claim_withdraws_locally_and_never_enters_turn() {
    let hub = hub_fx::spawn_hub_290(&["poll", "stream", "threads", "client_kinds", "cancel_send"]).await;
    let w = hub_fx::setup_world(&hub.addr).await;

    // 1a. Mid-turn steer_agy: delivered-but-unread (read receipts ON -> delivered_at set,
    // read_at unset) -> sender unsends (200 cancelled) -> withdrawn locally, never delivering, no pending.json.
    hub_fx::deliver_one_via_poller(&hub, &w, "m-pre-agy", "secret before steer_agy", true).await;
    {
        let st = hub.state.lock().unwrap();
        let row = st.messages.iter().find(|m| m.id == "m-pre-agy").expect("m-pre-agy present on hub");
        assert!(row.delivered_at.is_some(), "delivered receipt must be recorded on hub before unsend");
        assert!(row.read_at.is_none(), "message must still be unread before actor read claim");
        assert!(row.polled_at.is_none(), "cancel-aware poll leaves polled_at unset");
    }
    let (code, body) = hub_fx::sender_cancel(&hub.addr, "m-pre-agy").await;
    assert_eq!((code, body["cancelled"].clone()), (200, json!(true)), "delivered-but-unread agent message must be unsendable: {body}");

    let turn_id = insert_turn(&w).await;
    let steer_dir = w.engine.cfg.data_root.join("agy-steer-pre");
    let mut actor = build_actor(&w).await;
    actor.turn = Some(Turn::new(turn_id, false));
    actor.agy_steer_dir = Some(steer_dir.clone());
    actor.steer_agy().await.unwrap();

    assert!(
        actor.turn.as_ref().unwrap().agy_steer.is_none(),
        "cancelled message must never be staged into agy_steer"
    );
    assert!(
        !steer_dir.join("pending.json").exists(),
        "cancelled message body must never be copied into pending.json"
    );
    assert_eq!(
        mail_and_inbox_counts(&w, "m-pre-agy").await,
        (0, 0),
        "cancelled message must be withdrawn from ot.mail and ot.org_inbox"
    );
    assert_eq!(
        hub.state.lock().unwrap().cancelled.get("m-pre-agy").and_then(|e| e.late_read_at.clone()),
        None,
        "pre-delivery rejected claim must NOT record a late read"
    );

    // 1b. Mid-turn PostToolUse on_hook: cancelled before claim -> returns {}, withdrawn locally.
    hub_fx::deliver_one_via_poller(&hub, &w, "m-pre-hook", "secret before on_hook", true).await;
    assert_eq!(hub_fx::sender_cancel(&hub.addr, "m-pre-hook").await.0, 200);
    let hook_out = actor.on_hook(&json!({})).await.unwrap();
    assert_eq!(
        hook_out,
        json!({}),
        "on_hook must not return additionalContext for a cancelled message: {hook_out}"
    );
    assert_eq!(mail_and_inbox_counts(&w, "m-pre-hook").await, (0, 0));

    // 1c. Opening batch selection (`prepare_opening_batch` after provider admission):
    // cancelled before claim -> withdrawn, Ok(None), return_mail removes the uncommitted ot.turns row.
    actor.turn = None;
    let turns_before: i64 = w.c.query_one("SELECT count(*) FROM ot.turns WHERE agent_id=$1", &[&w.front]).await.unwrap().get(0);
    hub_fx::deliver_one_via_poller(&hub, &w, "m-pre-start", "secret before start_turn", true).await;
    assert_eq!(hub_fx::sender_cancel(&hub.addr, "m-pre-start").await.0, 200);
    let open_turn_id = insert_turn(&w).await;
    let opened = actor
        .prepare_opening_batch(open_turn_id, "", None, &[], crate::runtime::prompt::OTHER_INPUT_BYTES)
        .await
        .unwrap();
    assert!(opened.is_none(), "prepare_opening_batch must return Ok(None) when the only waking mail was cancelled");
    actor.return_mail(open_turn_id, true).await;
    let turns_after: i64 = w.c.query_one("SELECT count(*) FROM ot.turns WHERE agent_id=$1", &[&w.front]).await.unwrap().get(0);
    assert_eq!(turns_after, turns_before, "uncommitted ot.turns row must be removed when opening mail was cancelled");
    assert_eq!(mail_and_inbox_counts(&w, "m-pre-start").await, (0, 0));

    // 1d. Explicit orgtree_inbox action=fetch on pending mail: cancelled before claim -> not_found, body hidden.
    hub_fx::deliver_one_via_poller(&hub, &w, "m-pre-fetch", "secret before fetch", true).await;
    let uid: String = w
        .c
        .query_one("SELECT uid FROM ot.mail WHERE org_id=$1 AND net_id='m-pre-fetch'", &[&w.org])
        .await
        .unwrap()
        .get(0);
    assert_eq!(hub_fx::sender_cancel(&hub.addr, "m-pre-fetch").await.0, 200);
    let caller = Caller { org_id: w.org, org_slug: "acme".into(), agent_id: w.front, name: "front".into() };
    let (ok, text) = crate::tools::call_tool(
        &w.engine,
        &caller,
        "orgtree_inbox",
        &json!({ "action": "fetch", "message_ids": [uid] }),
        None,
    )
    .await;
    assert!(ok, "fetch failed unexpectedly: {text}");
    let parsed: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(parsed["messages"], json!([]), "cancelled mail must never be returned by inbox fetch: {parsed}");
    assert_eq!(parsed["not_found"], json!([uid]), "cancelled mail should report not_found: {parsed}");
    assert_eq!(mail_and_inbox_counts(&w, "m-pre-fetch").await, (0, 0));

    // 1e. Explicit orgtree_inbox action=pull under Org DND: cancelled before claim -> withdrawn, never returned.
    w.c.execute("UPDATE ot.orgs SET settings = '{\"org_inbox_mode\":\"dnd\"}'::jsonb WHERE id=$1", &[&w.org])
        .await
        .unwrap();
    hub_fx::deliver_one_via_poller(&hub, &w, "m-pre-pull", "secret before pull", false).await;
    assert_eq!(hub_fx::sender_cancel(&hub.addr, "m-pre-pull").await.0, 200);
    let (ok, text) = crate::tools::call_tool(
        &w.engine,
        &caller,
        "orgtree_inbox",
        &json!({ "action": "pull" }),
        None,
    )
    .await;
    assert!(ok, "pull failed unexpectedly: {text}");
    let parsed: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(parsed["messages"], json!([]), "cancelled mail must never be returned by inbox pull: {parsed}");
    assert_eq!(mail_and_inbox_counts(&w, "m-pre-pull").await, (0, 0));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn red_cancel_racing_claim_exactly_one_wins_both_ways() {
    let hub = hub_fx::spawn_hub_290(&["poll", "stream", "threads", "client_kinds", "cancel_send"]).await;
    let w = hub_fx::setup_world(&hub.addr).await;
    let turn_id = insert_turn(&w).await;
    let steer_dir = w.engine.cfg.data_root.join("agy-steer-race");

    // Way A: Cancel wins the race while Orgtree's synchronous read claim is in flight.
    hub_fx::deliver_one_via_poller(&hub, &w, "m-race-cancel", "cancel wins body", true).await;
    let (paused, release) = {
        let mut st = hub.state.lock().unwrap();
        st.pause_next_claim = true;
        (st.claim_paused.clone(), st.release_claim.clone())
    };
    let mut actor_a = build_actor(&w).await;
    actor_a.turn = Some(Turn::new(turn_id, false));
    actor_a.agy_steer_dir = Some(steer_dir.clone());

    let steer_task = tokio::spawn(async move {
        actor_a.steer_agy().await.unwrap();
        actor_a
    });
    tokio::time::timeout(Duration::from_secs(2), paused.notified())
        .await
        .expect("expected Orgtree to issue a synchronous hub read claim before marking delivering");
    // While the claim is paused, sender cancels on the hub -> 200 cancelled!
    // Also inject a second inbound hub message while the claim is in flight: it MUST
    // NOT slip into `delivering` un-claimed when the first claim finishes.
    hub_fx::deliver_one_via_poller(&hub, &w, "m-mid-arrival", "arrived during claim", true).await;
    let (c_code, c_body) = hub_fx::sender_cancel(&hub.addr, "m-race-cancel").await;
    assert_eq!((c_code, c_body["cancelled"].clone()), (200, json!(true)));
    release.notify_waiters();

    let actor_a = steer_task.await.unwrap();
    assert!(actor_a.turn.as_ref().unwrap().agy_steer.is_none(), "Way A: cancel won so steer must not stage message");
    assert!(!steer_dir.join("pending.json").exists(), "Way A: cancel won so pending.json must not exist");
    assert_eq!(mail_and_inbox_counts(&w, "m-race-cancel").await, (0, 0), "Way A: local rows must be withdrawn");
    assert_eq!(
        hub.state.lock().unwrap().cancelled.get("m-race-cancel").and_then(|e| e.late_read_at.clone()),
        None,
        "Way A: rejected claim must not record late_read_at"
    );
    let mid_state: String = w
        .c
        .query_one("SELECT state FROM ot.mail WHERE org_id=$1 AND net_id='m-mid-arrival'", &[&w.org])
        .await
        .unwrap()
        .get(0);
    assert_eq!(mid_state, "pending", "message arriving mid-claim must stay pending until its own claim");
    // Cancel the mid-claim arrival before continuing so it does not pollute later subcases.
    assert_eq!(hub_fx::sender_cancel(&hub.addr, "m-mid-arrival").await.0, 200);
    crate::domain::orginbox::cancel_inbound(&w.engine, w.org, "h1", "m-mid-arrival").await.unwrap();

    // Way B: Claim wins the race; sender cancel fires immediately after hub commits read_at
    // (before Orgtree finishes delivery/ack) -> cancel gets 409 already_read, agent gets message.
    hub_fx::deliver_one_via_poller(&hub, &w, "m-race-claim", "claim wins body", true).await;
    let after_claim = Arc::new(Notify::new());
    hub.state.lock().unwrap().after_claim_notify = Some(after_claim.clone());

    let addr = hub.addr.clone();
    let after_wait = after_claim.clone();
    let cancel_task = tokio::spawn(async move {
        tokio::time::timeout(Duration::from_secs(2), after_wait.notified())
            .await
            .expect("expected synchronous hub read claim to commit read_at");
        hub_fx::sender_cancel(&addr, "m-race-claim").await
    });

    let mut actor_b = build_actor(&w).await;
    actor_b.turn = Some(Turn::new(turn_id, false));
    actor_b.agy_steer_dir = Some(steer_dir.clone());
    actor_b.steer_agy().await.unwrap();

    let (c_code, c_body) = cancel_task.await.unwrap();
    assert_eq!(c_code, 409, "Way B: cancel after winning claim must refuse 409 (got {c_code} {c_body})");
    assert_eq!(c_body["reason"], json!("already_read"));
    assert_eq!(c_body["detail"], json!("Already read, so it can't be unsent"));
    assert!(actor_b.turn.as_ref().unwrap().agy_steer.is_some(), "Way B: winning claim must deliver into turn");
    let staged = std::fs::read_to_string(steer_dir.join("pending.json")).unwrap();
    assert!(staged.contains("claim wins body"));
    assert_eq!(mail_and_inbox_counts(&w, "m-race-claim").await, (1, 1));
    let _ = std::fs::remove_file(steer_dir.join("pending.json"));

    // Clean up delivering row before unassisted concurrent race loop.
    w.c.execute("UPDATE ot.mail SET state='delivered', delivered_at=now() WHERE org_id=$1 AND net_id='m-race-claim'", &[&w.org])
        .await
        .unwrap();

    // Unassisted concurrent race loop (10 rounds): strictly one winner per round.
    for i in 0..10 {
        let mid = format!("m-race-free-{i}");
        hub_fx::deliver_one_via_poller(&hub, &w, &mid, &format!("free race body {i}"), true).await;
        let mut actor_r = build_actor(&w).await;
        actor_r.turn = Some(Turn::new(turn_id, false));
        let addr = hub.addr.clone();
        let mid_c = mid.clone();
        let (hook_res, cancel_res) = tokio::join!(
            tokio::spawn(async move { actor_r.on_hook(&json!({})).await.unwrap() }),
            tokio::spawn(async move { hub_fx::sender_cancel(&addr, &mid_c).await })
        );
        let hook_out = hook_res.unwrap();
        let (code, body) = cancel_res.unwrap();
        let delivered = hook_out.pointer("/hookSpecificOutput/additionalContext").is_some();
        match (delivered, code) {
            (false, 200) => {
                assert_eq!(mail_and_inbox_counts(&w, &mid).await, (0, 0), "cancelled {mid} must be withdrawn");
            }
            (true, 409) => {
                assert_eq!(body["reason"], json!("already_read"));
                assert_eq!(mail_and_inbox_counts(&w, &mid).await, (1, 1), "delivered {mid} must stay intact");
            }
            other => panic!("non-atomic free race for {mid}: {other:?} hook={hook_out} cancel={body}"),
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn red_cancel_after_claim_refuses_already_read_during_delivering_before_ack() {
    let hub = hub_fx::spawn_hub_290(&["poll", "stream", "threads", "client_kinds", "cancel_send"]).await;
    let w = hub_fx::setup_world(&hub.addr).await;
    let turn_id = insert_turn(&w).await;
    let steer_dir = w.engine.cfg.data_root.join("agy-steer-after");

    hub_fx::deliver_one_via_poller(&hub, &w, "m-delivering", "already claimed into delivering", true).await;

    let mut actor = build_actor(&w).await;
    actor.turn = Some(Turn::new(turn_id, false));
    actor.agy_steer_dir = Some(steer_dir.clone());
    actor.steer_agy().await.unwrap();

    // Row is now `delivering` (NOT yet acknowledged!) and NO manual note_read/flush_receipts was called.
    // Cancel DURING delivering (before ack) MUST refuse 409 already_read!
    let (code, body) = hub_fx::sender_cancel(&hub.addr, "m-delivering").await;
    assert_eq!(code, 409, "cancel during delivering must refuse 409 already_read (got {code} {body})");
    assert_eq!(body["reason"], json!("already_read"));
    assert_eq!(body["detail"], json!("Already read, so it can't be unsent"));
    let (state, claimed_flag): (String, bool) = w
        .c
        .query_one(
            "SELECT state, COALESCE(extra->>'hub_read_claimed'='true', false) FROM ot.mail WHERE org_id=$1 AND net_id='m-delivering'",
            &[&w.org],
        )
        .await
        .map(|r| (r.get(0), r.get(1)))
        .unwrap();
    assert_eq!(state, "delivering");
    assert!(claimed_flag, "hub_read_claimed must be recorded once synchronous claim succeeds");
    assert!(
        !hub_fx::read_owed_contains(&w.engine, w.org, "m-delivering"),
        "synchronous claim must send read immediately, not queue it in read_owed"
    );

    // Complete local acknowledgement (commit_agy_steer) -> still no redundant queued read receipt.
    let pending: Value = serde_json::from_slice(&std::fs::read(steer_dir.join("pending.json")).unwrap()).unwrap();
    std::fs::write(
        steer_dir.join("emitted.json"),
        json!({ "id": pending["id"], "at": chrono::Utc::now().to_rfc3339() }).to_string(),
    )
    .unwrap();
    assert!(actor.commit_agy_steer().await.unwrap());
    assert!(
        !hub_fx::read_owed_contains(&w.engine, w.org, "m-delivering"),
        "already-claimed read must not re-queue in read_owed on acknowledge"
    );
    let (code2, body2) = hub_fx::sender_cancel(&hub.addr, "m-delivering").await;
    assert_eq!((code2, body2["reason"].clone()), (409, json!("already_read")));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn red_hub_unreachable_delivers_after_3s_logs_limit_and_retries_late_read() {
    let hub = hub_fx::spawn_hub_290(&["poll", "stream", "threads", "client_kinds", "cancel_send"]).await;
    let w = hub_fx::setup_world(&hub.addr).await;
    let turn_id = insert_turn(&w).await;
    let steer_dir = w.engine.cfg.data_root.join("agy-steer-outage");

    hub_fx::deliver_one_via_poller(&hub, &w, "m-outage", "delivered despite hub outage", true).await;

    // Make /api/receipts hang for 10 s to trigger Orgtree's ~3 s claim timeout.
    hub.state.lock().unwrap().hang_receipts = Some(Duration::from_secs(10));

    let capture = LogCapture::default();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::WARN)
        .with_ansi(false)
        .with_writer(capture.clone())
        .finish();

    let mut actor = build_actor(&w).await;
    actor.turn = Some(Turn::new(turn_id, false));
    actor.agy_steer_dir = Some(steer_dir.clone());

    let t0 = Instant::now();
    actor.steer_agy().with_subscriber(subscriber).await.unwrap();
    let elapsed = t0.elapsed();

    assert!(
        elapsed >= Duration::from_millis(2500) && elapsed < Duration::from_secs(6),
        "unreachable hub claim must wait ~3 s (bounded, not 0 ms and not 10 s); measured {elapsed:?}"
    );
    assert!(actor.turn.as_ref().unwrap().agy_steer.is_some(), "availability wins: message must be delivered");
    let staged = std::fs::read_to_string(steer_dir.join("pending.json")).unwrap();
    assert!(staged.contains("delivered despite hub outage"));
    let (state, claimed_flag): (String, bool) = w
        .c
        .query_one(
            "SELECT state, COALESCE(extra->>'hub_read_claimed'='true', false) FROM ot.mail WHERE org_id=$1 AND net_id='m-outage'",
            &[&w.org],
        )
        .await
        .map(|r| (r.get(0), r.get(1)))
        .unwrap();
    assert_eq!(state, "delivering");
    assert!(!claimed_flag, "outage fallback must NOT mark hub_read_claimed so read retry still runs");

    let logs = capture.text();
    assert!(
        logs.contains("m-outage") && logs.to_ascii_lowercase().contains("unreachable"),
        "outage fallback must log the limit with message id; got logs:\n{logs}"
    );

    // Documented outage limit: sender cancels while hub was unreachable to Orgtree -> 200 cancelled.
    let (c_code, c_body) = hub_fx::sender_cancel(&hub.addr, "m-outage").await;
    assert_eq!((c_code, c_body["cancelled"].clone()), (200, json!(true)));

    // Local delivery settles -> queues read receipt retry as today.
    let pending: Value = serde_json::from_slice(&std::fs::read(steer_dir.join("pending.json")).unwrap()).unwrap();
    std::fs::write(
        steer_dir.join("emitted.json"),
        json!({ "id": pending["id"], "at": chrono::Utc::now().to_rfc3339() }).to_string(),
    )
    .unwrap();
    assert!(actor.commit_agy_steer().await.unwrap());
    assert!(
        hub_fx::read_owed_contains(&w.engine, w.org, "m-outage"),
        "outage-delivered message must queue read receipt retry on acknowledge"
    );

    // Hub recovers -> inbound cancel news is applied BEFORE the owed read receipt flushes.
    // `cancel_inbound` must preserve both the consumed local rows AND the queued `read_owed`
    // retry so `flush_receipts` still records `late_read_at` on the hub!
    hub.state.lock().unwrap().hang_receipts = None;
    let cancel_payload = json!({
        "cancels": {
            hub_fx::RECIPIENT_SLUG: {
                "ids": ["m-outage"],
                "cursor": "1",
                "more": false
            }
        }
    });
    let sent_cancel = vec![crate::net::cancels::SentCancel {
        origin: None,
        org_id: w.org,
        hub_id: "h1".into(),
        net_slug: hub_fx::RECIPIENT_SLUG.into(),
    }];
    let _ = crate::net::cancels::heard(&w.engine, &[(w.part.clone(), "h1".into())], &cancel_payload, &sent_cancel).await;
    assert!(
        hub_fx::read_owed_contains(&w.engine, w.org, "m-outage"),
        "applying inbound cancel news for an already-consumed outage message must preserve read_owed retry"
    );
    assert_eq!(
        mail_and_inbox_counts(&w, "m-outage").await,
        (1, 1),
        "already-delivered outage message must remain intact locally after cancel news"
    );

    // Now flush owed receipts -> hub records late_read_at on the cancelled message.
    hub_fx::flush_receipts_for_test(&w.engine, &w.part).await;
    let late = hub
        .state
        .lock()
        .unwrap()
        .cancelled
        .get("m-outage")
        .and_then(|e| e.late_read_at.clone());
    assert!(
        late.is_some(),
        "hub must record late_read_at when retried read flushes after inbound cancel news"
    );
    assert_eq!(
        mail_and_inbox_counts(&w, "m-outage").await,
        (1, 1),
        "already-delivered outage message must remain intact locally"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn red_rejected_chunk_deferred_fetch_and_overbudget_pull_keep_unsend_available() {
    let hub = hub_fx::spawn_hub_290(&["poll", "stream", "threads", "client_kinds", "cancel_send"]).await;
    let w = hub_fx::setup_world(&hub.addr).await;
    let caller = Caller { org_id: w.org, org_slug: "acme".into(), agent_id: w.front, name: "front".into() };

    // 1. Rejected `orgtree_inbox action=chunk`: invalid `chunk_index` AND invalid `delivery_id`
    //    must fail BEFORE any hub read claim, keeping delivered-unread Unsend available!
    hub_fx::deliver_one_via_poller(&hub, &w, "m-bad-chunk", "short body for chunk test", true).await;
    let bad_chunk_uid: String = w
        .c
        .query_one("SELECT uid FROM ot.mail WHERE org_id=$1 AND net_id='m-bad-chunk'", &[&w.org])
        .await
        .unwrap()
        .get(0);
    let (ok_idx, err_idx) = crate::tools::call_tool(
        &w.engine,
        &caller,
        "orgtree_inbox",
        &json!({ "action": "chunk", "message_id": bad_chunk_uid, "chunk_index": 99, "delivery_id": "inbox:bogus" }),
        None,
    )
    .await;
    assert!(!ok_idx, "out-of-range chunk_index must fail: {err_idx}");
    let (ok_did, err_did) = crate::tools::call_tool(
        &w.engine,
        &caller,
        "orgtree_inbox",
        &json!({ "action": "chunk", "message_id": bad_chunk_uid, "chunk_index": 0, "delivery_id": "inbox:wrong-hash" }),
        None,
    )
    .await;
    assert!(!ok_did, "mismatched delivery_id must fail: {err_did}");
    {
        let st = hub.state.lock().unwrap();
        let row = st.messages.iter().find(|m| m.id == "m-bad-chunk").unwrap();
        assert!(row.read_at.is_none(), "rejected chunk request must NEVER stamp hub read_at");
    }
    let (code, body) = hub_fx::sender_cancel(&hub.addr, "m-bad-chunk").await;
    assert_eq!(
        (code, body["cancelled"].clone()),
        (200, json!(true)),
        "rejected chunk request must keep delivered-unread Unsend available: {code} {body}"
    );
    crate::domain::orginbox::cancel_inbound(&w.engine, w.org, "h1", "m-bad-chunk").await.unwrap();

    // 2. Deferred IDs in `orgtree_inbox action=fetch`: 5 x 64 KiB exceeds the 256 KiB budget,
    //    so only the first 4 return in `messages` and the 5th is returned in `deferred_ids`.
    //    Only the first 4 may be claimed; the 5th MUST stay unsendable!
    let chunk_body = "A".repeat(64 * 1024);
    let mut fetch_uids = Vec::new();
    for i in 0..5 {
        let mid = format!("m-fetch-{i}");
        hub_fx::deliver_one_via_poller(&hub, &w, &mid, &chunk_body, true).await;
        let uid: String = w
            .c
            .query_one("SELECT uid FROM ot.mail WHERE org_id=$1 AND net_id=$2", &[&w.org, &mid])
            .await
            .unwrap()
            .get(0);
        fetch_uids.push(uid);
    }
    let (ok_fetch, fetch_text) = crate::tools::call_tool(
        &w.engine,
        &caller,
        "orgtree_inbox",
        &json!({ "action": "fetch", "message_ids": fetch_uids }),
        None,
    )
    .await;
    assert!(ok_fetch, "fetch failed unexpectedly: {fetch_text}");
    let parsed_fetch: Value = serde_json::from_str(&fetch_text).unwrap();
    assert_eq!(parsed_fetch["messages"].as_array().unwrap().len(), 4, "first 4 fill 256 KiB budget");
    assert_eq!(parsed_fetch["deferred_ids"], json!([fetch_uids[4]]), "5th must be deferred");
    let (c0, b0) = hub_fx::sender_cancel(&hub.addr, "m-fetch-0").await;
    assert_eq!((c0, b0["reason"].clone()), (409, json!("already_read")), "returned message must be claimed");
    {
        let st = hub.state.lock().unwrap();
        let row4 = st.messages.iter().find(|m| m.id == "m-fetch-4").unwrap();
        assert!(row4.read_at.is_none(), "deferred fetch row must NOT stamp hub read_at");
    }
    let (c4, b4) = hub_fx::sender_cancel(&hub.addr, "m-fetch-4").await;
    assert_eq!(
        (c4, b4["cancelled"].clone()),
        (200, json!(true)),
        "deferred fetch row must keep delivered-unread Unsend available: {c4} {b4}"
    );
    crate::domain::orginbox::cancel_inbound(&w.engine, w.org, "h1", "m-fetch-4").await.unwrap();

    // 3. Over-budget Org-DND `orgtree_inbox action=pull`: 5 x 64 KiB held in Org-DND;
    //    `pull` returns 4 (256 KiB) and leaves the 5th `dnd_held=true` and unclaimed!
    w.c.execute("UPDATE ot.orgs SET settings = '{\"org_inbox_mode\":\"dnd\"}'::jsonb WHERE id=$1", &[&w.org])
        .await
        .unwrap();
    for i in 0..5 {
        let mid = format!("m-pull-{i}");
        hub_fx::deliver_one_via_poller(&hub, &w, &mid, &chunk_body, false).await;
    }
    let (ok_pull, pull_text) = crate::tools::call_tool(
        &w.engine,
        &caller,
        "orgtree_inbox",
        &json!({ "action": "pull" }),
        None,
    )
    .await;
    assert!(ok_pull, "pull failed unexpectedly: {pull_text}");
    let parsed_pull: Value = serde_json::from_str(&pull_text).unwrap();
    assert_eq!(parsed_pull["messages"].as_array().unwrap().len(), 4, "pull returns first 4 within 256 KiB");
    assert_eq!(parsed_pull["has_more"], json!(true));
    let (cp0, bp0) = hub_fx::sender_cancel(&hub.addr, "m-pull-0").await;
    assert_eq!((cp0, bp0["reason"].clone()), (409, json!("already_read")), "pulled row must be claimed");
    {
        let st = hub.state.lock().unwrap();
        let row4 = st.messages.iter().find(|m| m.id == "m-pull-4").unwrap();
        assert!(row4.read_at.is_none(), "over-budget Org-DND pull row must NOT stamp hub read_at");
    }
    let (cp4, bp4) = hub_fx::sender_cancel(&hub.addr, "m-pull-4").await;
    assert_eq!(
        (cp4, bp4["cancelled"].clone()),
        (200, json!(true)),
        "over-budget Org-DND pull row must keep delivered-unread Unsend available: {cp4} {bp4}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn red_input_budget_deferred_midturn_and_cold_start_keep_unsend_available() {
    let hub = hub_fx::spawn_hub_290(&["poll", "stream", "threads", "client_kinds", "cancel_send"]).await;
    let w = hub_fx::setup_world(&hub.addr).await;
    let turn_id = insert_turn(&w).await;

    // 1. Mid-turn `on_hook` input-budget deferral: 6 x 50 KiB (~300 KiB > 256 KiB OTHER_INPUT_BYTES,
    //    each <= 64 KiB MAIL_INLINE_BYTES so inlined). Only the selected prefix may be claimed;
    //    the deferred tail MUST keep delivered-unread Unsend available!
    let body_50k = "B".repeat(50 * 1024);
    for i in 0..6 {
        hub_fx::deliver_one_via_poller(&hub, &w, &format!("m-mid-{i}"), &body_50k, true).await;
    }
    let mut actor = build_actor(&w).await;
    actor.turn = Some(Turn::new(turn_id, false));
    let hook_out = actor.on_hook(&json!({})).await.unwrap();
    assert!(
        hook_out.pointer("/hookSpecificOutput/additionalContext").is_some(),
        "selected prefix must enter turn: {hook_out}"
    );
    let (cm0, bm0) = hub_fx::sender_cancel(&hub.addr, "m-mid-0").await;
    assert_eq!((cm0, bm0["reason"].clone()), (409, json!("already_read")), "delivered prefix must be claimed");
    let (m5_state, m5_deferred, m5_claimed): (String, bool, bool) = w
        .c
        .query_one(
            "SELECT state, COALESCE(extra->>'input_budget_deferred'='true', false), COALESCE(extra->>'hub_read_claimed'='true', false)
               FROM ot.mail WHERE org_id=$1 AND net_id='m-mid-5'",
            &[&w.org],
        )
        .await
        .map(|r| (r.get(0), r.get(1), r.get(2)))
        .unwrap();
    assert_eq!(m5_state, "pending", "over-budget mid-turn tail must stay pending");
    assert!(m5_deferred, "over-budget mid-turn tail must be marked input_budget_deferred");
    assert!(!m5_claimed, "over-budget mid-turn tail must NOT be marked hub_read_claimed");
    let (cm5, bm5) = hub_fx::sender_cancel(&hub.addr, "m-mid-5").await;
    assert_eq!(
        (cm5, bm5["cancelled"].clone()),
        (200, json!(true)),
        "mid-turn input-budget deferred mail must keep delivered-unread Unsend available: {cm5} {bm5}"
    );

    // Clean up remaining pending mid-turn rows before OpenCode control.
    w.c.execute("DELETE FROM ot.mail WHERE org_id=$1", &[&w.org]).await.unwrap();
    w.c.execute("DELETE FROM ot.org_inbox WHERE org_id=$1", &[&w.org]).await.unwrap();

    // 2. OpenCode `claim_opencode_batch` input-budget deferral: 4 x 45 KiB (~180 KiB > 128 KiB ceiling).
    //    Only the selected prefix may be claimed; deferred `m-oc-3` stays pending, unclaimed, and unsendable!
    let body_45k = "O".repeat(45 * 1024);
    for i in 0..4 {
        hub_fx::deliver_one_via_poller(&hub, &w, &format!("m-oc-{i}"), &body_45k, true).await;
    }
    let oc_batch = actor
        .claim_opencode_batch(turn_id, "oc-sess-1")
        .await
        .unwrap()
        .expect("OpenCode prefix must be persisted");
    assert!(!oc_batch.text.is_empty());
    let (coc0, boc0) = hub_fx::sender_cancel(&hub.addr, "m-oc-0").await;
    assert_eq!((coc0, boc0["reason"].clone()), (409, json!("already_read")), "selected OpenCode prefix must be claimed");
    let (oc3_state, oc3_deferred, oc3_claimed): (String, bool, bool) = w
        .c
        .query_one(
            "SELECT state, COALESCE(extra->>'input_budget_deferred'='true', false), COALESCE(extra->>'hub_read_claimed'='true', false)
               FROM ot.mail WHERE org_id=$1 AND net_id='m-oc-3'",
            &[&w.org],
        )
        .await
        .map(|r| (r.get(0), r.get(1), r.get(2)))
        .unwrap();
    assert_eq!(oc3_state, "pending", "deferred OpenCode row must stay pending");
    assert!(oc3_deferred, "deferred OpenCode row must be marked input_budget_deferred");
    assert!(!oc3_claimed, "deferred OpenCode row must NOT be marked hub_read_claimed");
    let (coc3, boc3) = hub_fx::sender_cancel(&hub.addr, "m-oc-3").await;
    assert_eq!(
        (coc3, boc3["cancelled"].clone()),
        (200, json!(true)),
        "deferred OpenCode mail must keep delivered-unread Unsend available: {coc3} {boc3}"
    );

    // Clean up before cold-start control.
    w.c.execute("DELETE FROM ot.opencode_mail_batches WHERE agent_id=$1", &[&w.front]).await.unwrap();
    w.c.execute("DELETE FROM ot.mail WHERE org_id=$1", &[&w.org]).await.unwrap();
    w.c.execute("DELETE FROM ot.org_inbox WHERE org_id=$1", &[&w.org]).await.unwrap();

    // 3. Cold start with 65 eligible hub messages (~292 KiB > 256 KiB OTHER_INPUT_BYTES):
    //    3a. When provider admission (`ensure_proc`) fails, ZERO rows may be claimed on the hub.
    //    3b. When opening selection (`prepare_opening_batch`) runs, ONLY the budget-fitting oldest
    //        prefix (< 65) is claimed, while the 65th (`m-cold-64`) stays deferred, unclaimed, and unsendable!
    actor.turn = None;
    let body_4500 = "C".repeat(4500);
    for i in 0..65 {
        hub_fx::deliver_one_via_poller(&hub, &w, &format!("m-cold-{i:02}"), &body_4500, true).await;
    }
    let _ = actor.start_turn().await;
    {
        let st = hub.state.lock().unwrap();
        let row0 = st.messages.iter().find(|m| m.id == "m-cold-00").unwrap();
        let row64 = st.messages.iter().find(|m| m.id == "m-cold-64").unwrap();
        assert!(row0.read_at.is_none(), "failed provider admission must NOT claim even the 1st message");
        assert!(row64.read_at.is_none(), "failed provider admission must NOT claim the 65th message");
    }
    let cold_turn_id = insert_turn(&w).await;
    let (cold_raw, _) = actor
        .prepare_opening_batch(cold_turn_id, "", None, &[], crate::runtime::prompt::OTHER_INPUT_BYTES)
        .await
        .unwrap()
        .expect("cold-start prefix must be selected");
    assert!(
        cold_raw.len() > 0 && cold_raw.len() < 65,
        "292 KiB queue must select a strict prefix < 65 (selected {})",
        cold_raw.len()
    );
    let (cc0, bc0) = hub_fx::sender_cancel(&hub.addr, "m-cold-00").await;
    assert_eq!((cc0, bc0["reason"].clone()), (409, json!("already_read")), "selected 1st message must be claimed");
    let (c64_state, c64_deferred, c64_claimed): (String, bool, bool) = w
        .c
        .query_one(
            "SELECT state, COALESCE(extra->>'input_budget_deferred'='true', false), COALESCE(extra->>'hub_read_claimed'='true', false)
               FROM ot.mail WHERE org_id=$1 AND net_id='m-cold-64'",
            &[&w.org],
        )
        .await
        .map(|r| (r.get(0), r.get(1), r.get(2)))
        .unwrap();
    assert_eq!(c64_state, "pending", "65th cold-start message must stay pending");
    assert!(c64_deferred, "65th cold-start message must be marked input_budget_deferred");
    assert!(!c64_claimed, "65th cold-start message must NOT be marked hub_read_claimed");
    let (cc64, bc64) = hub_fx::sender_cancel(&hub.addr, "m-cold-64").await;
    assert_eq!(
        (cc64, bc64["cancelled"].clone()),
        (200, json!(true)),
        "65th queued hub message must stay unsendable until actually selected for a turn: {cc64} {bc64}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn red_not_found_with_local_cancel_news_is_not_approved() {
    let hub = hub_fx::spawn_hub_290(&["poll", "stream", "threads", "client_kinds", "cancel_send"]).await;
    let w = hub_fx::setup_world(&hub.addr).await;
    let turn_id = insert_turn(&w).await;
    let steer_dir = w.engine.cfg.data_root.join("agy-steer-pre25");

    // Record local cancel news via `net::cancels::heard` for `m-pre25-cancelled`, then
    // simulate a stale/racy pending copy arriving locally while the hub holds a pre-25
    // tombstone (`to_slug` missing -> hub answers `"not_found"` to `claim: true`).
    let news = json!({
        "cancels": {
            hub_fx::RECIPIENT_SLUG: {
                "ids": ["m-pre25-cancelled"],
                "cursor": "1",
                "more": false
            }
        }
    });
    let sent = vec![crate::net::cancels::SentCancel {
        origin: None,
        org_id: w.org,
        hub_id: "h1".into(),
        net_slug: hub_fx::RECIPIENT_SLUG.into(),
    }];
    let _ = crate::net::cancels::heard(&w.engine, &[(w.part.clone(), "h1".into())], &news, &sent).await;

    hub_fx::deliver_one_via_poller(&hub, &w, "m-pre25-cancelled", "cancelled pre-25 secret", true).await;
    hub_fx::deliver_one_via_poller(&hub, &w, "m-retention-pruned", "aged legitimate mail", true).await;
    // Remove both from hub `messages` WITHOUT setting recipient `to_slug` in `cancelled`,
    // so `/api/receipts` with `claim: true` answers `"not_found"` for both.
    {
        let mut st = hub.state.lock().unwrap();
        st.messages.retain(|m| m.id != "m-pre25-cancelled" && m.id != "m-retention-pruned");
    }

    let mut actor = build_actor(&w).await;
    actor.turn = Some(Turn::new(turn_id, false));
    actor.agy_steer_dir = Some(steer_dir.clone());
    actor.steer_agy().await.unwrap();

    let staged = std::fs::read_to_string(steer_dir.join("pending.json"))
        .expect("positive control m-retention-pruned (not_found without cancel news) must deliver");
    assert!(
        staged.contains("aged legitimate mail"),
        "positive control without local cancel news must still be approved: {staged}"
    );
    assert!(
        !staged.contains("cancelled pre-25 secret"),
        "not_found message with local cancel news must NEVER reach an agent: {staged}"
    );
    assert_eq!(
        mail_and_inbox_counts(&w, "m-pre25-cancelled").await,
        (0, 0),
        "not_found message with local cancel news must be withdrawn locally"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn red_take_once_binds_commit_to_approved_source_ids_across_queue_changes() {
    let hub = hub_fx::spawn_hub_290(&["poll", "stream", "threads", "client_kinds", "cancel_send"]).await;
    let w = hub_fx::setup_world(&hub.addr).await;

    // Create a project holding `@extern` with two live child workers (`front` and `worker_b`).
    let proj_id: i64 = w
        .c
        .query_one(
            "INSERT INTO ot.agents(org_id,name,kind,tier,state,scope,born)
             VALUES($1,'proj','project','project','live','{}','2026-12-07') RETURNING id",
            &[&w.org],
        )
        .await
        .unwrap()
        .get(0);
    w.c.execute("UPDATE ot.agents SET parent_id=$1 WHERE id=$2", &[&proj_id, &w.front])
        .await
        .unwrap();
    let worker_b: i64 = w
        .c
        .query_one(
            "INSERT INTO ot.agents(org_id,name,parent_id,tier,state,born)
             VALUES($1,'worker_b',$2,'sol','live','2026-12-07') RETURNING id",
            &[&w.org, &proj_id],
        )
        .await
        .unwrap()
        .get(0);
    w.c.execute(
        "UPDATE ot.audiences SET grantee='proj' WHERE org_id=$1 AND grantor='@extern'",
        &[&w.org],
    )
    .await
    .unwrap();

    // Helper: deliver one hub message into `proj`'s queue via the real poller.
    async fn deliver_to_proj(hub: &hub_fx::FakeHub290, w: &hub_fx::World, proj_id: i64, id: &str, body: &str) {
        hub_fx::deliver_one_via_poller(hub, w, id, body, false).await;
        let n: i64 = w
            .c
            .query_one(
                "SELECT count(*) FROM ot.mail WHERE org_id=$1 AND recipient_agent_id=$2 AND net_id=$3 AND state='pending'",
                &[&w.org, &proj_id, &id],
            )
            .await
            .unwrap()
            .get(0);
        assert_eq!(n, 1, "expected {id} to land as pending project job");
    }

    // Helper: another listener (`worker_b`) takes 1 job via `projects::dispatch`.
    // `deliver_to_proj` spawns a detached `projects::dispatch` in `orginbox_jobs::wake_projects`,
    // which may already consume the newly inserted `dog_uid` before our direct `dispatch` call
    // acquires the project lock; verify the durable handout in PostgreSQL.
    async fn worker_b_takes_one(w: &hub_fx::World, proj_id: i64, worker_b: i64, dog_uid: &str) {
        w.c.execute(
            "INSERT INTO ot.watchdogs (uid, org_id, owner_agent_id, name, kind, target, interval_s, once, state, memo, owner_kind)
             VALUES ($1, $2, $3, $1, 'fair_queue', 'proj', 15, true, 'armed',
                     jsonb_build_object('target_id', $4::bigint, 'batch', 1), 'agent')",
            &[&dog_uid, &w.org, &worker_b, &proj_id],
        )
        .await
        .unwrap();
        let _handed = crate::domain::projects::dispatch(&w.engine, w.org, proj_id)
            .await
            .unwrap();
        let got: i64 = w
            .c
            .query_one(
                "SELECT count(*) FROM ot.mail
                  WHERE org_id=$1 AND recipient_agent_id=$2 AND extra->'via_project'->>'dog'=$3",
                &[&w.org, &worker_b, &dog_uid],
            )
            .await
            .unwrap()
            .get(0);
        assert_eq!(got, 1, "worker_b should take exactly 1 job ({dog_uid})");
        let dog_state: String = w
            .c
            .query_one(
                "SELECT state FROM ot.watchdogs WHERE org_id=$1 AND uid=$2",
                &[&w.org, &dog_uid],
            )
            .await
            .unwrap()
            .get(0);
        assert_eq!(dog_state, "spent", "one-shot listener {dog_uid} should be spent");
    }

    // 1. Complete loss between preview and commit (`batch = 1`):
    //    `take_once` previews & claims `m-proj-1`. While the claim is in flight, `worker_b`
    //    takes `m-proj-1`. Pass 2 MUST return `Ok(None)` and NEVER substitute unclaimed `m-proj-2`.
    deliver_to_proj(&hub, &w, proj_id, "m-proj-1", "proj job 1").await;
    deliver_to_proj(&hub, &w, proj_id, "m-proj-2", "proj job 2 unclaimed secret").await;
    let (paused1, release1) = {
        let mut st = hub.state.lock().unwrap();
        st.pause_next_claim = true;
        (st.claim_paused.clone(), st.release_claim.clone())
    };
    let paused1_fut = paused1.notified();
    tokio::pin!(paused1_fut);
    paused1_fut.as_mut().enable();
    let eng1 = w.engine.clone();
    let org1 = w.org;
    let front1 = w.front;
    let take1 = tokio::spawn(async move {
        crate::domain::projects::take_once(&eng1, org1, proj_id, front1, "front", "dog-a1", 1).await
    });
    tokio::time::timeout(Duration::from_secs(2), paused1_fut)
        .await
        .expect("take_once must pause on synchronous hub read claim for m-proj-1");
    worker_b_takes_one(&w, proj_id, worker_b, "wb-1").await;
    release1.notify_waiters();

    let res1 = take1.await.unwrap().unwrap();
    assert!(
        res1.is_none(),
        "when the sole approved row was taken between passes, take_once must return None, never substitute m-proj-2: {res1:?}"
    );
    let (p2_state, p2_claimed): (String, bool) = w
        .c
        .query_one(
            "SELECT state, COALESCE(extra->>'hub_read_claimed'='true', false)
               FROM ot.mail WHERE org_id=$1 AND recipient_agent_id=$2 AND net_id='m-proj-2'",
            &[&w.org, &proj_id],
        )
        .await
        .map(|r| (r.get(0), r.get(1)))
        .unwrap();
    assert_eq!(p2_state, "pending", "unapproved m-proj-2 must remain pending for a fresh claim");
    assert!(!p2_claimed, "unapproved m-proj-2 must remain unclaimed");
    {
        let st = hub.state.lock().unwrap();
        let row = st.messages.iter().find(|m| m.id == "m-proj-2").unwrap();
        assert!(row.read_at.is_none(), "unapproved m-proj-2 must not have hub read_at");
    }
    let (c2, b2) = hub_fx::sender_cancel(&hub.addr, "m-proj-2").await;
    assert_eq!((c2, b2["cancelled"].clone()), (200, json!(true)), "unapproved m-proj-2 must stay unsendable: {c2} {b2}");
    crate::domain::orginbox::cancel_inbound(&w.engine, w.org, "h1", "m-proj-2").await.unwrap();

    // 2. Partial loss between preview and commit (`batch = 2`):
    //    `take_once` previews & claims `[m-part-1, m-part-2]` while `m-part-3` waits.
    //    While the claim is in flight, `worker_b` takes `m-part-1`.
    //    Pass 2 MUST return ONLY `[m-part-2]` and NEVER substitute unclaimed `m-part-3`.
    deliver_to_proj(&hub, &w, proj_id, "m-part-1", "part 1 body").await;
    deliver_to_proj(&hub, &w, proj_id, "m-part-2", "part 2 body").await;
    deliver_to_proj(&hub, &w, proj_id, "m-part-3", "part 3 unclaimed secret").await;
    let (paused2, release2) = {
        let mut st = hub.state.lock().unwrap();
        st.pause_next_claim = true;
        (st.claim_paused.clone(), st.release_claim.clone())
    };
    let paused2_fut = paused2.notified();
    tokio::pin!(paused2_fut);
    paused2_fut.as_mut().enable();
    let eng2 = w.engine.clone();
    let take2 = tokio::spawn(async move {
        crate::domain::projects::take_once(&eng2, org1, proj_id, front1, "front", "dog-a2", 2).await
    });
    tokio::time::timeout(Duration::from_secs(2), paused2_fut)
        .await
        .expect("take_once must pause on synchronous hub read claim for [m-part-1, m-part-2]");
    worker_b_takes_one(&w, proj_id, worker_b, "wb-2").await;
    release2.notify_waiters();

    let res2 = take2
        .await
        .unwrap()
        .unwrap()
        .expect("remaining approved row m-part-2 must still be returned");
    assert_eq!(res2.len(), 1, "must return only surviving approved row m-part-2, never substitute m-part-3: {res2:?}");
    assert_eq!(res2[0]["body"], json!("part 2 body"));
    let (cp2, bp2) = hub_fx::sender_cancel(&hub.addr, "m-part-2").await;
    assert_eq!((cp2, bp2["reason"].clone()), (409, json!("already_read")), "returned m-part-2 must be claimed");
    let (p3_state, p3_claimed): (String, bool) = w
        .c
        .query_one(
            "SELECT state, COALESCE(extra->>'hub_read_claimed'='true', false)
               FROM ot.mail WHERE org_id=$1 AND recipient_agent_id=$2 AND net_id='m-part-3'",
            &[&w.org, &proj_id],
        )
        .await
        .map(|r| (r.get(0), r.get(1)))
        .unwrap();
    assert_eq!(p3_state, "pending", "unapproved m-part-3 must stay pending");
    assert!(!p3_claimed, "unapproved m-part-3 must stay unclaimed");
    let (cp3, bp3) = hub_fx::sender_cancel(&hub.addr, "m-part-3").await;
    assert_eq!((cp3, bp3["cancelled"].clone()), (200, json!(true)), "unapproved m-part-3 must stay unsendable: {cp3} {bp3}");
    crate::domain::orginbox::cancel_inbound(&w.engine, w.org, "h1", "m-part-3").await.unwrap();

    // 3a. Signed 3 s hub-unreachable fallback (no queue interference):
    //     `m-fb-1` is approved via the signed fallback -> Pass 2 MUST still return `m-fb-1`
    //     and queue its read retry, while leaving `m-fb-2` pending and unsendable.
    deliver_to_proj(&hub, &w, proj_id, "m-fb-1", "fallback 1 body").await;
    deliver_to_proj(&hub, &w, proj_id, "m-fb-2", "fallback 2 untouched").await;
    let paused3a = {
        let mut st = hub.state.lock().unwrap();
        st.pause_next_claim = true;
        st.claim_paused.clone()
    };
    let paused3a_fut = paused3a.notified();
    tokio::pin!(paused3a_fut);
    paused3a_fut.as_mut().enable();
    let eng3a = w.engine.clone();
    let take3a = tokio::spawn(async move {
        crate::domain::projects::take_once(&eng3a, org1, proj_id, front1, "front", "dog-fb1", 1).await
    });
    tokio::time::timeout(Duration::from_secs(2), paused3a_fut)
        .await
        .expect("take_once must issue hub read claim for m-fb-1");
    // Do NOT release: let Orgtree's ~3 s claim timeout trigger the signed availability fallback.
    let res3a = take3a
        .await
        .unwrap()
        .unwrap()
        .expect("signed 3 s fallback must approve and return m-fb-1");
    assert_eq!(res3a.len(), 1);
    assert_eq!(res3a[0]["body"], json!("fallback 1 body"));
    assert!(
        hub_fx::read_owed_contains(&w.engine, w.org, "m-fb-1"),
        "signed fallback return must queue read receipt retry"
    );
    let (cfb2, bfb2) = hub_fx::sender_cancel(&hub.addr, "m-fb-2").await;
    assert_eq!((cfb2, bfb2["cancelled"].clone()), (200, json!(true)), "unselected m-fb-2 must stay unsendable: {cfb2} {bfb2}");
    crate::domain::orginbox::cancel_inbound(&w.engine, w.org, "h1", "m-fb-2").await.unwrap();

    // 3b. Signed 3 s hub-unreachable fallback WITH queue change during the hang:
    //     `m-fbrace-1` is approved via fallback, but `worker_b` takes `m-fbrace-1` while the
    //     claim hangs. Pass 2 MUST return `Ok(None)` and NEVER substitute `m-fbrace-2`.
    deliver_to_proj(&hub, &w, proj_id, "m-fbrace-1", "fallback race 1").await;
    deliver_to_proj(&hub, &w, proj_id, "m-fbrace-2", "fallback race 2 unclaimed").await;
    let paused3b = {
        let mut st = hub.state.lock().unwrap();
        st.pause_next_claim = true;
        st.claim_paused.clone()
    };
    let paused3b_fut = paused3b.notified();
    tokio::pin!(paused3b_fut);
    paused3b_fut.as_mut().enable();
    let eng3b = w.engine.clone();
    let take3b = tokio::spawn(async move {
        crate::domain::projects::take_once(&eng3b, org1, proj_id, front1, "front", "dog-fb2", 1).await
    });
    tokio::time::timeout(Duration::from_secs(2), paused3b_fut)
        .await
        .expect("take_once must issue hub read claim for m-fbrace-1");
    worker_b_takes_one(&w, proj_id, worker_b, "wb-3b").await;
    let res3b = take3b.await.unwrap().unwrap();
    assert!(
        res3b.is_none(),
        "when fallback-approved m-fbrace-1 was taken between passes, take_once must return None, never substitute m-fbrace-2: {res3b:?}"
    );
    let (fbr2_state, fbr2_claimed): (String, bool) = w
        .c
        .query_one(
            "SELECT state, COALESCE(extra->>'hub_read_claimed'='true', false)
               FROM ot.mail WHERE org_id=$1 AND recipient_agent_id=$2 AND net_id='m-fbrace-2'",
            &[&w.org, &proj_id],
        )
        .await
        .map(|r| (r.get(0), r.get(1)))
        .unwrap();
    assert_eq!(fbr2_state, "pending", "unapproved m-fbrace-2 must stay pending");
    assert!(!fbr2_claimed, "unapproved m-fbrace-2 must stay unclaimed");
    let (cfbr2, bfbr2) = hub_fx::sender_cancel(&hub.addr, "m-fbrace-2").await;
    assert_eq!((cfbr2, bfbr2["cancelled"].clone()), (200, json!(true)), "unapproved m-fbrace-2 must stay unsendable: {cfbr2} {bfbr2}");
}

/// A sender takes a message back while one of its two hubs is off: the agent asks once, and is not started
/// again and again for it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn mail_taken_back_on_one_hub_while_the_other_is_off_starts_no_loop() {
    use crate::net::receiver_tests as rx;
    let (mut w, h) = rx::pair().await;
    hub_fx::lists_hubs(&w, 2).await;
    for mid in ["taken", "removed"] {
        let m = rx::message(mid);
        for i in 0..2 {
            assert_eq!(hub_fx::sender_send(&h[i].addr, m.clone()).await.0, 200);
            rx::inject(&w, i, &m).await.unwrap();
        }
        rx::publish(&w).await;
        // only the first hub hears it
        assert_eq!(hub_fx::sender_cancel(&h[0].addr, mid).await.0, 200);
        rx::cancel_news(&w, &rx::cancel_request(&w).await, &[mid]).await;
        assert_eq!(rx::count(&w, mid).await, (1, 1));
        h[1].state.lock().unwrap().hang_receipts = Some(Duration::from_secs(5));
        while w.front_rx.try_recv().is_ok() {}

        let mut actor = build_actor(&w).await;
        let turn = insert_turn(&w).await;
        let opened = actor.prepare_opening_batch(turn, "", None, &[], crate::runtime::prompt::OTHER_INPUT_BYTES).await.unwrap();
        assert!(opened.is_none(), "the text is not given");
        actor.return_mail(turn, true).await;
        actor.wake_for_the_rest().await;
        assert!(w.front_rx.try_recv().is_err(), "it does not start itself again for what it held back");
        crate::net::held_back_for_test(&w.engine).await;
        assert!(w.front_rx.try_recv().is_err());
        assert_eq!(rx::count(&w, mid).await, (1, 1));

        // POSITIVE CONTROL: other mail that came meanwhile does start it
        w.c.execute("INSERT INTO ot.mail (uid,org_id,recipient_kind,recipient_agent_id,recipient_name,sender,kind,body,state) VALUES ('other',$1,'agent',$2,'front','boss','message','hello','pending')", &[&w.org, &w.front]).await.unwrap();
        actor.wake_for_the_rest().await;
        assert!(w.front_rx.try_recv().is_ok());
        w.c.execute("DELETE FROM ot.mail WHERE uid='other'", &[]).await.unwrap();

        h[1].state.lock().unwrap().hang_receipts = None;
        if mid == "taken" {
            // the other hub is back and says the same
            assert_eq!(hub_fx::sender_cancel(&h[1].addr, mid).await.0, 200);
            let turn = insert_turn(&w).await;
            assert!(actor.prepare_opening_batch(turn, "", None, &[], crate::runtime::prompt::OTHER_INPUT_BYTES).await.unwrap().is_none());
            actor.return_mail(turn, true).await;
        } else {
            // the other hub is removed from the organization
            hub_fx::lists_hubs(&w, 1).await;
            crate::net::held_back_for_test(&w.engine).await;
        }
        assert_eq!(rx::count(&w, mid).await, (0, 0), "{mid}");
    }
}
