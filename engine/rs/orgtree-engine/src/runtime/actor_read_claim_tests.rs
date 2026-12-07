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

    // 1c. Opening start_turn: cancelled before claim -> withdrawn, Ok(false), zero new ot.turns rows.
    actor.turn = None;
    let turns_before: i64 = w.c.query_one("SELECT count(*) FROM ot.turns WHERE agent_id=$1", &[&w.front]).await.unwrap().get(0);
    hub_fx::deliver_one_via_poller(&hub, &w, "m-pre-start", "secret before start_turn", true).await;
    assert_eq!(hub_fx::sender_cancel(&hub.addr, "m-pre-start").await.0, 200);
    let started = actor.start_turn().await.unwrap();
    assert!(!started, "start_turn must return Ok(false) when the only waking mail was cancelled");
    let turns_after: i64 = w.c.query_one("SELECT count(*) FROM ot.turns WHERE agent_id=$1", &[&w.front]).await.unwrap().get(0);
    assert_eq!(turns_after, turns_before, "no ot.turns row should be created for cancelled mail");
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

    // Hub recovers -> flush_receipts sends the retried read -> hub records late_read_at on cancelled message.
    hub.state.lock().unwrap().hang_receipts = None;
    hub_fx::flush_receipts_for_test(&w.engine, &w.part).await;
    let late = hub
        .state
        .lock()
        .unwrap()
        .cancelled
        .get("m-outage")
        .and_then(|e| e.late_read_at.clone());
    assert!(late.is_some(), "hub must record late_read_at on cancelled message when retried read arrives");
    assert_eq!(
        mail_and_inbox_counts(&w, "m-outage").await,
        (1, 1),
        "already-delivered outage message must remain intact locally"
    );
}
