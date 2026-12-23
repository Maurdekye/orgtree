//! Two independent loopback hubs, disposable database and inert actor.
//! routing-wire-v1.json from Maurdekye/orgtree-mailhub
//! 08f855aa4760e92146f896c23ac043f791f36d01:docs/routing-wire-v1.json.
use super::cancel_recipient_tests::*;
use super::*;
use crate::domain::mail::{prepare_hub_read_claims, PendingHubCandidate};

const UUIDS: [&str; 2] = [
    "95ab826a-1406-46a2-b5be-dfb138ae3d98",
    "2a7169e3-4577-4c22-b259-ce157f130718",
];
#[nolog]
pub(crate) async fn pair() -> (World, [FakeHub290; 2]) {
    let h = [
        spawn_hub_290(&["cancel_send"]).await,
        spawn_hub_290(&["cancel_send"]).await,
    ];
    let mut w = setup_world(&h[0].addr).await;
    w.part.hubs.push(("h2".into(), h[1].addr.clone()));
    w.part.registered.insert("h2".into());
    // both hubs are on the list the organization saved
    configured(&w, &w.part.hubs).await;
    w.engine.net.parts.store(Arc::new(vec![w.part.clone()]));
    for (i, hub) in h.iter().enumerate() {
        hub.state.lock().unwrap().hub_id = Some(UUIDS[i].into());
        let id = &w.part.hubs[i].0;
        presence::hub_features_known(&w.engine, w.org, id, &hub.addr)
            .await
            .unwrap();
        assert_eq!(
            w.engine.net.presence.hub_id_read(w.org, id).as_deref(),
            Some(UUIDS[i])
        );
    }
    (w, h)
}
#[nolog]
pub(crate) fn message(mid: &str) -> Value {
    let wire: Value = serde_json::from_str(include_str!("routing-wire-v1.json")).unwrap();
    json!({"id":mid,"from":SENDER_SLUG,"to":RECIPIENT_SLUG,"body":wire["body"],"kind":"message","sent_at":wire["input"][6],"meta":wire["input"][9],"reply_to":"m0"})
}
#[nolog]
pub(crate) async fn inject(w: &World, i: usize, m: &Value) -> Result<Option<String>> {
    let (hid, addr) = &w.part.hubs[i];
    let wire: Value = serde_json::from_str(include_str!("routing-wire-v1.json")).unwrap();
    let sender = wire["viewer"].as_str().unwrap();
    let recipient = receiver::owner(&w.part);
    let conversation = m["thread"]
        .as_str()
        .map(|s| format!("thread:{s}"))
        .unwrap_or_else(|| "main".into());
    let files: Vec<_> = m["attachments"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|a| json!([a["name"], a["bytes"], a["sha256"]]))
        .collect();
    let body = sha(m["body"].as_str().unwrap().as_bytes());
    let projected = json!([
        "mailhub/content/v1",
        sender,
        recipient,
        conversation,
        m["id"],
        m["kind"],
        m["sent_at"],
        null,
        m["reply_to"],
        m["meta"],
        body,
        files
    ]);
    receiver::accept(
        &w.engine,
        &w.part,
        hid,
        addr,
        receiver::Verified {
            envelope: m,
            instance: UUIDS[i].parse().unwrap(),
            sender_owner: sender,
            recipient_owner: &recipient,
            digest: &sha(&canonical(projected)),
            accepted_at: chrono::Utc::now(),
        },
    )
    .await
}

// Only for these offline test vectors. Real peers must come through the
// shared canonicalizer and pinned direct acceptance verifier.
#[nolog]
fn sha(input: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    hex::encode(Sha256::digest(input))
}
#[nolog]
fn canonical(mut m: Value) -> Vec<u8> {
    m.sort_all_objects();
    serde_json::to_vec(&m).unwrap()
}
#[test]
#[nolog]
fn exact_frozen_fixture() {
    let bytes = include_str!("routing-wire-v1.json").replace("\r\n", "\n");
    assert_eq!(
        sha(bytes.as_bytes()),
        "923e2909fa8363e3d3cd6a0e5a4ededfad9ceff89e78b39df1323db230571abd"
    );
    let wire: Value = serde_json::from_str(&bytes).unwrap();
    for v in [&wire, &wire["controls"]] {
        let raw = canonical(v["input"].clone());
        assert_eq!(raw, v["canonical"].as_str().unwrap().as_bytes());
        assert_eq!(sha(&raw), v["content_digest"]);
    }
}
#[nolog]
pub(crate) async fn publish(w: &World) {
    if let Some((job, p)) = incoming::claim(&w.engine, &HashSet::new()).await.unwrap() {
        let mid = incoming::run(&w.engine, &p, &job).await.unwrap();
        incoming::settle(&w.engine, &job, Ok(mid)).await.unwrap();
    }
}
#[nolog]
pub(crate) async fn count(w: &World, mid: &str) -> (i64, i64) {
    let r=w.c.query_one("SELECT (SELECT count(*) FROM ot.org_inbox WHERE org_id=$1 AND net_id=$2 AND dir='in'), (SELECT count(*) FROM ot.mail WHERE org_id=$1 AND net_id=$2)", &[&w.org,&mid]).await.unwrap();
    (r.get(0), r.get(1))
}
#[nolog]
fn sent(h: &FakeHub290, mid: &str, state: &str) -> usize {
    h.state
        .lock()
        .unwrap()
        .receipts
        .iter()
        .filter(|v| v["id"] == mid && v["state"] == state)
        .count()
}
#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn two_orders_concurrent_replay_and_receipt_retry() {
    let (mut w, h) = pair().await;
    for (n, mid) in ["first", "second", "both"].iter().copied().enumerate() {
        let m = message(mid);
        if n == 2 {
            let (a, b) = tokio::join!(inject(&w, 0, &m), inject(&w, 1, &m));
            assert_eq!(a.unwrap().as_deref(), Some(mid));
            assert_eq!(b.unwrap().as_deref(), Some(mid));
        } else {
            inject(&w, n, &m).await.unwrap();
            publish(&w).await;
            inject(&w, 1 - n, &m).await.unwrap();
        }
        publish(&w).await;
        assert_eq!(count(&w, mid).await, (1, 1));
        assert!(w.front_rx.try_recv().is_ok());
        assert!(w.front_rx.try_recv().is_err());
        let mut one = w.part.clone();
        one.registered.remove("h2");
        flush_receipts_for_test(&w.engine, &one).await;
        assert_eq!(
            [sent(&h[0], mid, "delivered"), sent(&h[1], mid, "delivered")],
            [1, 0]
        );
        for i in [1, 0] {
            inject(&w, i, &m).await.unwrap();
        }
        publish(&w).await;
        assert_eq!(count(&w, mid).await, (1, 1));
        assert!(w.front_rx.try_recv().is_err());
        for _ in 0..2 {
            flush_receipts_for_test(&w.engine, &w.part).await;
        }
        assert_eq!(
            [sent(&h[0], mid, "delivered"), sent(&h[1], mid, "delivered")],
            [1, 1]
        );
    }
}
#[nolog]
async fn claim(w: &World, mid: &str) -> crate::domain::mail::HubClaimBatch {
    let id =
        w.c.query_one(
            "SELECT id FROM ot.mail WHERE org_id=$1 AND net_id=$2",
            &[&w.org, &mid],
        )
        .await
        .unwrap()
        .get(0);
    let candidate = PendingHubCandidate {
        id,
        net_id: Some(mid.into()),
        net_hub: Some("h1".into()),
        already_claimed: false,
    };
    prepare_hub_read_claims(&w.engine, w.org, &[candidate])
        .await
        .unwrap()
}
#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_hub_whose_copy_comes_after_the_read_is_told_of_it() {
    let (w, h) = pair().await;
    let m = message("late");
    for hub in &h {
        assert_eq!(sender_send(&hub.addr, m.clone()).await.0, 200);
    }
    inject(&w, 0, &m).await.unwrap();
    publish(&w).await;
    assert_eq!(claim(&w, "late").await.hub_claimed_ids.len(), 1);
    inject(&w, 1, &m).await.unwrap();
    flush_receipts_for_test(&w.engine, &w.part).await;
    assert_eq!((count(&w, "late").await, sent(&h[0], "late", "read"), sent(&h[1], "late", "read")), ((1, 1), 1, 1));
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_message_one_hub_says_was_taken_back_is_never_read() {
    let (w, h) = pair().await;
    // the other hub doesn't know it, or says the same
    for mid in ["unknown", "allgone"] {
        let m = message(mid);
        for i in 0..2 {
            if i == 0 || mid == "allgone" {
                assert_eq!(sender_send(&h[i].addr, m.clone()).await.0, 200);
            }
            inject(&w, i, &m).await.unwrap();
        }
        publish(&w).await;
        assert_eq!(sender_cancel(&h[0].addr, mid).await.0, 200);
        if mid == "allgone" {
            assert_eq!(sender_cancel(&h[1].addr, mid).await.0, 200);
        }
        let b = claim(&w, mid).await;
        assert!(b.approved_ids.is_empty());
        assert_eq!(b.cancelled_ids.len(), 1);
        for i in 0..2 {
            inject(&w, i, &m).await.unwrap();
        }
        publish(&w).await;
        assert_eq!(count(&w, mid).await, (0, 0));
    }
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn conflicting_content_and_untrusted_routes_do_not_earn_receipts() {
    let (mut w, h) = pair().await;
    let mid = "conflict";
    let m = message(mid);
    inject(&w, 0, &m).await.unwrap();
    let mut other = m.clone();
    other["body"] = json!("different");
    inject(&w, 1, &other).await.unwrap();
    other = m.clone();
    other["from"] = json!("another-sender");
    inject(&w, 1, &other).await.unwrap();
    publish(&w).await;
    let r=w.c.query_one("SELECT (SELECT count(*) FROM ot.net_receive_conflicts WHERE org_id=$1),(SELECT count(*) FROM ot.net_received_holders WHERE org_id=$1)",&[&w.org]).await.unwrap();
    assert_eq!((r.get::<_, i64>(0), r.get::<_, i64>(1)), (1, 1));
    let mut legacy = m.clone();
    legacy["route_facts"] = json!({"hub":UUIDS[1]});
    assert!(
        deliver_inbound(&w.engine, &w.part, "h2", &h[1].addr, &legacy)
            .await
            .unwrap()
            .is_some()
    );
    flush_receipts_for_test(&w.engine, &w.part).await;
    assert_eq!(sent(&h[1], mid, "delivered"), 0);
    w.part.registered.remove("h2");
    assert!(inject(&w, 1, &m).await.is_err());
    w.part.registered.insert("h2".into());
    w.part.secret.push('x');
    assert!(inject(&w, 1, &m).await.is_err());
    assert_eq!(count(&w, mid).await, (1, 1));
    assert_eq!(
        w.c.query_one(
            "SELECT count(*) FROM ot.net_received_holders WHERE org_id=$1",
            &[&w.org]
        )
        .await
        .unwrap()
        .get::<_, i64>(0),
        1
    );
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn attachment_fails_closed_and_a_paused_download_goes_with_its_message() {
    let (mut w, h) = pair().await;
    let give = |bytes: &[u8]| h[0].state.lock().unwrap().attachments.insert("corrupt-0".into(), bytes.to_vec());
    for mid in ["paused", "corrupt"] {
        for i in 0..2 {
            let mut m = message(mid);
            m["attachments"] = json!([{"id":format!("{mid}-{i}"),"name":"one.txt","bytes":3,"sha256":sha(b"abc")}]);
            inject(&w, i, &m).await.unwrap();
        }
    }
    let id: String = w.c.query_one("SELECT id FROM ot.net_incoming WHERE org_id=$1 AND net_id='paused'", &[&w.org]).await.unwrap().get(0);
    control::change(&w.engine, w.org, Some(w.front), &id, "cancel").await.unwrap();
    cancel_news(&w, &cancel_request(&w).await, &["paused"]).await;
    assert_eq!(left(&w, "paused").await, (0, 0, 0, 0));
    give(b"xyz");
    let (job, p) = incoming::claim(&w.engine, &HashSet::new()).await.unwrap().unwrap();
    let err = incoming::run(&w.engine, &p, &job).await.unwrap_err();
    assert!(err.to_string().contains("file differs"), "{err}");
    incoming::settle(&w.engine, &job, Err(err)).await.unwrap();
    assert_eq!(count(&w, "corrupt").await, (0, 0));
    assert!(w.front_rx.try_recv().is_err());
    assert!(w.c.query_one(
        "SELECT NOT complete AND processed=0 AND confirmed=0 AND validator IS NULL AND total=3
           FROM ot.net_downloads WHERE incoming_id=$1", &[&job.id],
    ).await.unwrap().get::<_,bool>(0));
    // The bad three-byte file is still on disk. A complete shortcut
    // or stale resume will fail to publish the corrected bytes.
    give(b"abc");
    control::change(&w.engine, w.org, None, &job.id, "retry").await.unwrap();
    publish(&w).await;
    assert_eq!(count(&w, "corrupt").await, (1, 1));
    assert!(w.front_rx.try_recv().is_ok());
    assert!(w.front_rx.try_recv().is_err());
    flush_receipts_for_test(&w.engine, &w.part).await;
    assert_eq!((sent(&h[0], "corrupt", "delivered"), sent(&h[1], "corrupt", "delivered")), (1, 1));
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn lockdown_and_thread_incarnation_precede_publication() {
    let (mut w, _h) = pair().await;
    w.c.execute(
        "INSERT INTO ot.net_lockdown(org_id,user_mode,set_aside) VALUES ($1,'on',true)",
        &[&w.org],
    )
    .await
    .unwrap();
    for i in 0..2 {
        inject(&w, i, &message("blocked")).await.unwrap();
    }
    assert_eq!(count(&w, "blocked").await, (1, 0));
    w.c.execute(
        "UPDATE ot.net_lockdown SET user_mode='off' WHERE org_id=$1",
        &[&w.org],
    )
    .await
    .unwrap();
    let mut m = message("named");
    m["thread"] = json!("review");
    m["thread_ref"] = json!("r0");
    assert!(inject(&w, 0, &m).await.unwrap().is_none());
    for i in 0..2 {
        let reference = format!("r{i}");
        w.c.execute("INSERT INTO ot.hub_threads(org_id,hub,peer,name,hub_ref,open,thread_of) VALUES ($1,$2,$3,'review',$4,true,$5)",&[&w.org,&w.part.hubs[i].0,&format!("@net:{SENDER_SLUG}"),&reference,&format!("t{i}")]).await.unwrap();
        m["thread_ref"] = json!(reference);
        inject(&w, i, &m).await.unwrap();
    }
    assert_eq!(
        w.c.query_one(
            "SELECT count(*) FROM ot.net_received_holders WHERE org_id=$1",
            &[&w.org]
        )
        .await
        .unwrap()
        .get::<_, i64>(0),
        1
    );
    w.c.execute(
        "UPDATE ot.hub_threads SET thread_of='recreated' WHERE org_id=$1",
        &[&w.org],
    )
    .await
    .unwrap();
    let (job, p) = incoming::claim(&w.engine, &HashSet::new())
        .await
        .unwrap()
        .unwrap();
    assert!(incoming::run(&w.engine, &p, &job)
        .await
        .unwrap_err()
        .to_string()
        .contains("thread changed"));
    assert_eq!(count(&w, "named").await, (0, 0));
    assert!(w.front_rx.try_recv().is_err());
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn failed_receipt_retries_only_on_the_original_instance() {
    let (w, h) = pair().await;
    let mid = "retry";
    for i in 0..2 {
        inject(&w, i, &message(mid)).await.unwrap();
    }
    publish(&w).await;
    h[0].state.lock().unwrap().reject_next_receipts = true;
    flush_receipts_for_test(&w.engine, &w.part).await;
    assert!(!h[0].state.lock().unwrap().reject_next_receipts);
    assert_eq!(sent(&h[0], mid, "delivered"), 0);
    assert_eq!(sent(&h[1], mid, "delivered"), 1);
    assert_eq!(
        w.c.execute(
            "UPDATE ot.net_received_holders SET next_at=now()
         WHERE org_id=$1 AND net_id=$2 AND NOT delivered_sent AND next_at>now()",
            &[&w.org, &mid]
        )
        .await
        .unwrap(),
        1
    );
    for id in [UUIDS[1], UUIDS[0]] {
        w.engine.net.presence.forget(w.org, "h1");
        h[0].state.lock().unwrap().hub_id = Some(id.into());
        presence::hub_features_known(&w.engine, w.org, "h1", &h[0].addr)
            .await
            .unwrap();
        assert_eq!(
            w.engine.net.presence.hub_id_read(w.org, "h1").as_deref(),
            Some(id)
        );
        if id != UUIDS[0] {
            cancel_news(&w, &cancel_request(&w).await, &[mid]).await;
        }
        flush_receipts_for_test(&w.engine, &w.part).await;
        assert_eq!(sent(&h[0], mid, "delivered"), usize::from(id == UUIDS[0]));
        assert_eq!(sent(&h[1], mid, "delivered"), 1);
    }
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn same_id_in_two_orgs_keeps_custody_and_cancellation_separate() {
    let (mut w, h) = pair().await;
    let mid = "overlap";
    let a = w.part.clone();
    inject(&w, 0, &message(mid)).await.unwrap();
    publish(&w).await;
    assert_eq!(count(&w, mid).await, (1, 1));
    assert!(w.front_rx.try_recv().is_ok());
    // The second org deliberately has no external mailbox audience.
    w.org =
        w.c.query_one(
            "INSERT INTO ot.orgs(uuid,slug,name,settings,net)
        SELECT gen_random_uuid(),'other','Other','{}',net FROM ot.orgs WHERE id=$1 RETURNING id",
            &[&a.org_id],
        )
        .await
        .unwrap()
        .get(0);
    w.engine.orgs.insert(crate::orgs::provisional(
        w.org,
        "other".into(),
        "other".into(),
        "Other".into(),
    ));
    w.part.org_id = w.org;
    w.part.slug = "other".into();
    w.engine
        .net
        .parts
        .store(Arc::new(vec![a.clone(), w.part.clone()]));
    presence::hub_features_known(&w.engine, w.org, "h1", &h[0].addr)
        .await
        .unwrap();
    let mut other = message(mid);
    other["body"] = json!("other content");
    inject(&w, 0, &other).await.unwrap();
    publish(&w).await;
    assert_eq!(count(&w, mid).await, (1, 0));
    assert!(w.front_rx.try_recv().is_err());
    cancel_news(&w, &cancel_request(&w).await, &[mid]).await;
    assert_eq!(count(&w, mid).await, (0, 0));
    w.org = a.org_id;
    assert_eq!(count(&w, mid).await, (1, 1));
    flush_receipts_for_test(&w.engine, &w.part).await;
    assert_eq!(sent(&h[0], mid, "delivered"), 0);
    flush_receipts_for_test(&w.engine, &a).await;
    assert_eq!(sent(&h[0], mid, "delivered"), 1);
}

// Capture exactly what the poller sent. The reply may arrive after the slot
// has been rebound, so constructing a new identity at response time is unsafe.
#[nolog]
pub(crate) async fn cancel_request(w: &World) -> Vec<cancels::SentCancel> {
    cancel_page(w).await.0
}

#[nolog]
async fn cancel_page(w: &World) -> (Vec<cancels::SentCancel>, String) {
    let members = [(w.part.clone(), "h1".to_owned())];
    let mut ask = None;
    let sent = cancels::attach_poll(
        &w.engine,
        &members,
        &w.part.hubs[0].1,
        &mut ask,
        &[],
        &HashSet::new(),
        &[payload::capture(&w.engine, &w.part, "h1", &w.part.hubs[0].1).map(|s| s.epoch)],
    )
    .await;
    assert_eq!(sent.len(), 1);
    (sent, ask.unwrap()["cancels"][RECIPIENT_SLUG].as_str().unwrap().to_owned())
}

#[nolog]
pub(crate) async fn cancel_news(w: &World, sent: &[cancels::SentCancel], ids: &[&str]) {
    let data = json!({"cancels":{RECIPIENT_SLUG:{"ids":ids,"cursor":"7","more":false}}});
    let members = [(w.part.clone(), "h1".to_owned())];
    assert!(!cancels::heard(&w.engine, &members, &data, sent).await.0);
}

#[nolog]
async fn replace_uuid(w: &World, h: &FakeHub290, uuid: &str) {
    w.engine.net.presence.forget(w.org, "h1");
    h.state.lock().unwrap().hub_id = Some(uuid.to_owned());
    presence::hub_features_known(&w.engine, w.org, "h1", &h.addr)
        .await
        .unwrap();
    assert_eq!(
        w.engine.net.presence.hub_id_read(w.org, "h1").as_deref(),
        Some(uuid)
    );
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn review_cancel_news_from_replaced_slot_cannot_win_claim_or_suppress_first_copy() {
    let (w, h) = pair().await;
    let mid = "resident";
    let m = message(mid);
    assert_eq!(sender_send(&h[0].addr, m.clone()).await.0, 200);
    inject(&w, 0, &m).await.unwrap();
    publish(&w).await;
    replace_uuid(&w, &h[0], UUIDS[1]).await;
    let request = cancel_request(&w).await;
    cancel_news(&w, &request, &[mid, "before"]).await;
    // The old, unscoped memory ring must continue serving single-copy reads.
    assert!(cancels::has_local_cancel_news(&w.engine, w.org, "h1", mid).await);
    assert_eq!(count(&w, mid).await, (1, 1));
    replace_uuid(&w, &h[0], UUIDS[0]).await;
    let result = claim(&w, mid).await;
    assert_eq!(sent(&h[0], mid, "read"), 1);
    assert_eq!(result.hub_claimed_ids.len(), 1);
    assert_eq!(count(&w, mid).await, (1, 1));
    inject(&w, 0, &message("before")).await.unwrap();
    publish(&w).await;
    assert_eq!(count(&w, "before").await, (1, 1));
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn review_cancel_news_uses_owner_at_request_and_matching_early_tombstones() {
    let (mut w, _h) = pair().await;
    let old = w.part.clone();
    w.part.secret.push('x');
    w.engine.net.parts.store(Arc::new(vec![w.part.clone()]));
    let other = cancel_request(&w).await;
    cancel_news(&w, &other, &["old-owner"]).await;
    w.part = old;
    w.engine.net.parts.store(Arc::new(vec![w.part.clone()]));
    let mine = cancel_request(&w).await;
    cancel_news(&w, &mine, &["early"]).await;
    w.engine.net.local_cancels.pin().retain(|_| false);
    inject(&w, 0, &message("early")).await.unwrap();
    publish(&w).await;
    assert_eq!(count(&w, "early").await, (0, 0));
    inject(&w, 0, &message("old-owner")).await.unwrap();
    publish(&w).await;
    assert_eq!(count(&w, "old-owner").await, (1, 1));
    cancel_news(&w, &mine, &["old-owner"]).await;
    assert_eq!(count(&w, "old-owner").await, (0, 0));
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn review_delayed_cancel_reply_keeps_poll_identity() {
    let (w, h) = pair().await;
    let mid = "delayed";
    inject(&w, 0, &message(mid)).await.unwrap();
    publish(&w).await;
    replace_uuid(&w, &h[0], UUIDS[1]).await;
    let sent = cancel_request(&w).await;
    replace_uuid(&w, &h[0], UUIDS[0]).await;
    cancel_news(&w, &sent, &[mid]).await;
    assert_eq!(count(&w, mid).await, (1, 1));
    assert!(!cancels::has_local_cancel_news(&w.engine, w.org, "h1", mid).await);
    assert!(w
        .c
        .query_one(
            "SELECT (net->'cancel_cursors'->>'h1') IS DISTINCT FROM '7' FROM ot.orgs WHERE id=$1",
            &[&w.org]
        )
        .await
        .unwrap()
        .get::<_, bool>(0));
    signed_cancellation_session(&w, &h[0]).await;
}

// Exercise the normal binder, signed envelope, poll ingestion and admission
// on this same disposable database. No new fixture startup or DDL here.
#[nolog]
async fn signed_cancellation_session(w: &World, h: &FakeHub290) {
    let text = payload::decode(include_bytes!("receiver-text-v1.json")).unwrap();
    let config = &text["config"];
    let pin = &config["pins"][0];
    let case = &text["cases"][0];
    let fact = &case["copies"][0]["fact"];
    let mid = fact["id"].as_str().unwrap();
    let mut m = case["envelope"].clone();
    let mut body = text["recipe"]["repeat"].as_str().unwrap().repeat(text["recipe"]["count"].as_u64().unwrap() as usize);
    body.push_str(case["suffix"].as_str().unwrap());
    m["body"] = json!(body);
    m["received_at"] = fact["accepted_at"].clone();
    m["route_facts"] = json!({"generation":"1","settled":false,"facts":[fact]});
    let roster: Vec<_> = ["from","to"].iter().map(|&side| {
        json!({"slug":config[side]["slug"],"picture_owner":config[side]["owner"]})
    }).collect();
    let poll = json!({"roster":roster});
    replace_uuid(w, h, pin["hub_id"].as_str().unwrap()).await;
    w.engine.net.rosters.pin().insert(h.addr.clone(), Arc::new(roster));
    let key = json!({"version":pin["key_version"],"public_key":pin["public_key"]});
    let health = serde_json::to_vec(&json!({
        "ok":true,"secure":false,"hub_id":pin["hub_id"],"route_key":key,"route_keys":[key],
        "features":["message_copies_v1","route_facts_v1"],"max_message_bytes":1000000
    })).unwrap();
    let bind = || {
        payload::bind_fixture(&w.engine, &w.part, "h1", &h.addr, pin, &health, None, 1_000_000).unwrap();
        payload::capture(&w.engine, &w.part, "h1", &h.addr).unwrap()
    };
    // Unbound evidence for this exact slot, UUID, owner and message is
    // legitimate legacy news, but has no authority over signed custody.
    let unbound = cancel_request(w).await;
    cancel_news(w, &unbound, &[mid]).await;
    assert_eq!(cancel_page(w).await.1, "7");
    assert!(cancels::has_local_cancel_news(&w.engine, w.org, "h1", mid).await);
    let first = bind();
    let (early, cursor) = cancel_page(w).await;
    assert_eq!(cursor, "0");
    cancel_news(w, &unbound, &[mid]).await;
    assert_eq!(cancel_page(w).await.1, "0");
    {
        let mut db = w.engine.db.get().await.unwrap();
        let tx = db.transaction().await.unwrap();
        assert!(!early[0].origin.as_ref().unwrap().seen(&tx, w.org, "h1", mid).await.unwrap());
    }
    // A matching early withdrawal earns ACK only. No holder is inserted.
    cancel_news(w, &early, &[mid]).await;
    assert_eq!(cancel_page(w).await.1, "7");
    assert_eq!(payload::receive(&w.engine, &w.part, &first, &poll, &m).await.unwrap().as_deref(), Some(mid));
    assert_eq!(w.c.query_one("SELECT count(*) FROM ot.net_received WHERE org_id=$1 AND net_id=$2",
        &[&w.org, &mid]).await.unwrap().get::<_,i64>(0), 0);
    // It counts in a later session too, though that one reads the unsends from the start again.
    let second = bind();
    assert_eq!(payload::receive(&w.engine, &w.part, &second, &poll, &m).await.unwrap().as_deref(), Some(mid));
    assert_eq!(left(w, mid).await, (0, 0, 0, 0));
    // Same identity and key, different session: a delayed poll of the old
    // one says nothing any more. Without it, the copy is taken.
    w.c.execute("DELETE FROM ot.net_unsent", &[]).await.unwrap();
    assert_ne!(first.epoch, second.epoch);
    cancel_news(w, &early, &[mid]).await;
    let (now, cursor) = cancel_page(w).await;
    assert_eq!(cursor, "0");
    assert_eq!(payload::receive(&w.engine, &w.part, &second, &poll, &m).await.unwrap().as_deref(), Some(mid));
    let pending = "SELECT count(*) FROM ot.net_received_holders h JOIN ot.net_incoming n USING(org_id,net_id,hub)
                   WHERE h.org_id=$1 AND h.net_id=$2 AND NOT h.cancelled AND n.state='queued'";
    assert_eq!(w.c.query_one(pending, &[&w.org,&mid]).await.unwrap().get::<_,i64>(0), 1);
    // A late poll and a direct claim from the old session also fail
    // after custody. A fresh matching cancellation removes the stage.
    cancel_news(w, &early, &[mid]).await;
    assert!(crate::domain::orginbox::cancel_inbound_from(&w.engine,w.org,"h1",mid,early[0].origin.as_ref()).await.is_err());
    assert_eq!(cancel_page(w).await.1, "0");
    assert_eq!(w.c.query_one(pending, &[&w.org,&mid]).await.unwrap().get::<_,i64>(0), 1);
    // Lose the binding entirely. Neither a late bound response nor an
    // ordinary page under the same UUID can withdraw this tagged holder.
    assert!(payload::bind_fixture(&w.engine, &w.part, "h1", &h.addr, pin, b"{}", None, 1_000_000).is_err());
    assert!(payload::capture(&w.engine, &w.part, "h1", &h.addr).is_none());
    cancel_news(w, &now, &[mid]).await;
    cancel_news(w, &cancel_request(w).await, &[mid]).await;
    assert_eq!(w.c.query_one(pending, &[&w.org,&mid]).await.unwrap().get::<_,i64>(0), 1);
    let _fresh = bind();
    let (fresh, cursor) = cancel_page(w).await;
    assert_eq!(cursor, "0");
    cancel_news(w, &fresh, &[mid]).await;
    assert_eq!(cancel_page(w).await.1, "7");
    assert!(w.c.query_one(
        "SELECT cancelled AND NOT EXISTS(SELECT 1 FROM ot.net_incoming WHERE org_id=$1 AND net_id=$2)
           FROM ot.net_received_holders WHERE org_id=$1 AND net_id=$2 AND hub='h1'", &[&w.org,&mid],
    ).await.unwrap().get::<_,bool>(0));
    assert_eq!(count(w,mid).await, (0,0));
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn review_inline_admission_before_phone_and_delivery_effects() {
    let (mut w, h) = pair().await;
    for (id, accepted) in [("ordinary", true), ("race", false)] {
        // Reproduce the instant after B's seen check, with A winning admission.
        if !accepted {
            inject(&w, 0, &message(id)).await.unwrap();
        }
        let body = "Synthetic\nSetup code: TEST-0000";
        let m = json!({"from":SENDER_SLUG,"to":RECIPIENT_SLUG,"id":id,"body":body});
        publish_inbound(
            &w.engine,
            &w.part,
            "h2",
            &h[1].addr,
            &m,
            body.to_owned(),
            vec![],
            None,
            false,
        )
        .await
        .unwrap();
        let owed = w
            .engine
            .net
            .owed
            .pin()
            .contains_key(&(w.org, id.to_owned(), "delivered"));
        assert_eq!(
            (crate::phone::answered_in_test(&w.engine, id), owed),
            (accepted, accepted)
        );
        assert_eq!(w.front_rx.try_recv().is_ok(), accepted);
        if !accepted {
            publish(&w).await;
            assert!(w.front_rx.try_recv().is_ok());
        }
        assert_eq!(count(&w, id).await, (1, 1));
        flush_receipts_for_test(&w.engine, &w.part).await;
        assert_eq!(sent(&h[1], id, "delivered"), usize::from(accepted));
        assert_eq!(sent(&h[0], id, "delivered"), usize::from(!accepted));
    }
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn late_lockdown_reserves_set_aside_for_the_winning_stage() {
    let (mut w, h) = pair().await;
    let mid = "aside";
    let m = message(mid);
    inject(&w, 0, &m).await.unwrap();
    w.c.execute(
        "INSERT INTO ot.net_lockdown(org_id,user_mode,set_aside) VALUES ($1,'on',true)",
        &[&w.org],
    )
    .await
    .unwrap();
    // B passed its early ID check before A was staged. Now lockdown applies.
    publish_inbound(
        &w.engine,
        &w.part,
        "h2",
        &h[1].addr,
        &m,
        "other".into(),
        vec![],
        None,
        false,
    )
    .await
    .unwrap();
    assert_eq!(count(&w, mid).await, (0, 0));
    publish(&w).await;
    assert_eq!(count(&w, mid).await, (1, 0));
    assert!(w.c.query_one("SELECT hub='h1' AND set_aside_at IS NOT NULL FROM ot.org_inbox WHERE org_id=$1 AND net_id=$2", &[&w.org,&mid]).await.unwrap().get::<_,bool>(0));
    assert!(w.front_rx.try_recv().is_err());
}

// ---------------------------------------------------------------- a hub's key on a live connection

struct HubKey(ring::signature::Ed25519KeyPair, u64);

#[nolog]
impl HubKey {
    fn new(seed: u8, version: u64) -> Self {
        Self(ring::signature::Ed25519KeyPair::from_seed_unchecked(&[seed; 32]).unwrap(), version)
    }
    fn b64(b: &[u8]) -> String {
        use base64::Engine as _;
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(b)
    }
    fn public(&self) -> String {
        use ring::signature::KeyPair;
        Self::b64(self.0.public_key().as_ref())
    }
    fn wire(&self) -> Value {
        json!({"version": self.1.to_string(), "public_key": self.public()})
    }
    /// `next` as this key endorses it.
    fn endorses(&self, hub: &str, next: &HubKey) -> Value {
        let mut w = next.wire();
        let input = json!(["mailhub/rotation/v1", hub, self.1.to_string(), next.1.to_string(), next.public()]);
        w["previous"] = json!(self.1.to_string());
        w["endorsement"] = json!(Self::b64(self.0.sign(&canonical(input)).as_ref()));
        w
    }
}

#[nolog]
fn health_of(hub: &str, keys: &[Value]) -> Value {
    let last = keys.last().unwrap();
    json!({"ok": true, "secure": false, "hub_id": hub, "max_message_bytes": 1_000_000,
        "features": ["message_copies_v1", "route_facts_v1"], "route_keys": keys,
        "route_key": {"version": last["version"], "public_key": last["public_key"]}})
}

#[nolog]
async fn saved_keys(w: &World, instance: &str) -> Option<(Value, String)> {
    let id: uuid::Uuid = instance.parse().unwrap();
    w.c.query_opt("SELECT keys, accepted FROM ot.net_hub_keys WHERE org_id=$1 AND hub='h1' AND instance=$2", &[&w.org, &id])
        .await
        .unwrap()
        .map(|r| (r.get(0), r.get(1)))
}

/// Coordinator decision 2026-12-21 m7d8731b3f91a: the key is remembered on the first connection, later keys need the
/// old key's signature, and a refused key leaves the saved one alone and the hub on single-hub delivery.
#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_hubs_key_is_remembered_on_first_connection_and_changes_only_when_signed() {
    let (w, h) = pair().await;
    let (hub, addr) = (UUIDS[0], h[0].addr.as_str());
    let observe = |health: Value| {
        let (e, org) = (w.engine.clone(), w.org);
        async move { payload::live::observe(&e, org, "h1", addr, &health, None).await }
    };
    let session = || payload::capture(&w.engine, &w.part, "h1", addr);
    let (one, two, other) = (HubKey::new(1, 1), HubKey::new(2, 2), HubKey::new(3, 2));
    // a hub that offers no copies opens nothing and saves nothing
    let mut plain = health_of(hub, &[one.wire()]);
    plain["features"] = json!(["cancel_send"]);
    observe(plain.clone()).await;
    assert!(session().is_none() && saved_keys(&w, hub).await.is_none());
    // the first connection remembers the key and opens the session
    observe(health_of(hub, &[one.wire()])).await;
    let first = session().expect("a session opens on the first connection");
    assert_eq!(saved_keys(&w, hub).await.unwrap(), (json!({"1": one.public()}), "first_use".into()));
    // the same answer again keeps the session as it is
    observe(health_of(hub, &[one.wire()])).await;
    assert_eq!(session().unwrap().epoch, first.epoch);
    // only for the hub that answered: the org's other hub has none
    assert!(payload::capture(&w.engine, &w.part, "h2", &h[1].addr).is_none());
    // the hub is told that this org shows a message once
    let members = [(w.part.clone(), "h1".to_string())];
    let mut ask = None;
    payload::live::attach_poll(&members, &[session()], &mut ask);
    assert_eq!(ask.unwrap()["receiver_dedup_v1"], json!({ (RECIPIENT_SLUG): true }));
    let mut ask = None;
    payload::live::attach_poll(&members, &[None], &mut ask);
    assert!(ask.is_none(), "a hub without a session is polled as before");
    // read before the org is registered there (registering reads the hub's features), an offer waits for that
    let mut early = w.part.clone();
    early.registered.remove("h1");
    w.engine.net.payload.close_for_test(w.org, "h1");
    w.engine.net.parts.store(Arc::new(vec![early]));
    observe(health_of(hub, &[one.wire()])).await;
    w.engine.net.parts.store(Arc::new(vec![w.part.clone()]));
    assert!(session().is_none());
    payload::live::open(&w.engine, &w.part, "h1", addr).await;
    assert!(session().is_some(), "opened with the first poll after registering");
    // an unsigned change is refused: the saved key stays and the session closes
    for bad in [vec![other.wire()], vec![one.wire(), { let mut x = other.wire(); x["previous"] = json!("1"); x["endorsement"] = json!(HubKey::b64(&[0; 64])); x }], vec![HubKey::new(9, 1).wire()]] {
        observe(health_of(hub, &bad)).await;
        assert!(session().is_none(), "{bad:?}");
        assert_eq!(saved_keys(&w, hub).await.unwrap().0, json!({"1": one.public()}));
    }
    // the hub with its own key again is taken back, and a change that key signed is accepted and saved
    observe(health_of(hub, &[one.wire()])).await;
    assert!(session().is_some());
    observe(health_of(hub, &[one.wire(), one.endorses(hub, &two)])).await;
    assert!(session().is_some());
    assert_eq!(saved_keys(&w, hub).await.unwrap().0, json!({"1": one.public(), "2": two.public()}));
    // going back to the old key alone is no longer accepted
    observe(health_of(hub, &[one.wire()])).await;
    assert!(session().is_none());
    assert_eq!(saved_keys(&w, hub).await.unwrap().0, json!({"1": one.public(), "2": two.public()}));
    // an answer that names another instance than the connection's opens nothing
    observe(health_of(UUIDS[1], &[one.wire()])).await;
    assert!(session().is_none() && saved_keys(&w, UUIDS[1]).await.is_none());
    // a rebuilt hub at the same address is a new hub with its own key; the old instance keeps its own
    let rebuilt = "0b0e7c1e-9a53-4d0f-8f5e-2f7f3f9f1a11";
    replace_uuid(&w, &h[0], rebuilt).await;
    observe(health_of(rebuilt, &[other.wire()])).await;
    assert!(session().is_some());
    assert_eq!(saved_keys(&w, rebuilt).await.unwrap().0, json!({"2": other.public()}));
    assert_eq!(saved_keys(&w, hub).await.unwrap().0, json!({"1": one.public(), "2": two.public()}));
    // back as the old instance, the new one's key does not speak for it
    replace_uuid(&w, &h[0], hub).await;
    observe(health_of(hub, &[other.wire()])).await;
    assert!(session().is_none());
    // the hub turned the feature off
    observe(health_of(hub, &[one.wire(), one.endorses(hub, &two)])).await;
    assert!(session().is_some());
    observe(plain).await;
    assert!(session().is_none());
    // taken off the org's list, its key is forgotten; what is still on it stays
    w.c.execute("UPDATE ot.orgs SET net = net || '{\"hubs\":[{\"id\":\"h1\"},{\"id\":\"h2\"}]}' WHERE id=$1", &[&w.org]).await.unwrap();
    forget_removed_hub_keys(&w.c, w.org).await.unwrap();
    assert!(saved_keys(&w, hub).await.is_some());
    w.c.execute("UPDATE ot.orgs SET net = net || '{\"hubs\":[{\"id\":\"h2\"}]}' WHERE id=$1", &[&w.org]).await.unwrap();
    forget_removed_hub_keys(&w.c, w.org).await.unwrap();
    assert!(saved_keys(&w, hub).await.is_none());
    observe(health_of(hub, &[other.wire()])).await;
    assert!(session().is_some(), "added again, the hub starts with the key it has now");
}

/// Mail keeps flowing: a signed copy whose hub has no session is ordinary mail of that hub, once, and a copy whose
/// proof does not hold up never enters the verified path.
#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_copy_without_a_session_or_with_a_bad_proof_is_ordinary_mail_once() {
    let (w, h) = pair().await;
    let (hub, key) = (UUIDS[0], HubKey::new(1, 1));
    payload::live::observe(&w.engine, w.org, "h1", &h[0].addr, &health_of(hub, &[key.wire()]), None).await;
    let session = payload::capture(&w.engine, &w.part, "h1", &h[0].addr).unwrap();
    let wire: Value = serde_json::from_str(include_str!("routing-wire-v1.json")).unwrap();
    let (sender, recipient) = (wire["viewer"].as_str().unwrap(), receiver::owner(&w.part));
    let poll = json!({"roster": [{"slug": SENDER_SLUG, "picture_owner": sender}, {"slug": RECIPIENT_SLUG, "picture_owner": recipient}]});
    w.engine.net.rosters.pin().insert(h[0].addr.clone(), Arc::new(poll["roster"].as_array().unwrap().clone()));
    let copy = |mid: &str| {
        let mut m = message(mid);
        let digest = sha(&canonical(json!(["mailhub/content/v1", sender, recipient, "main", mid, m["kind"], m["sent_at"], null, m["reply_to"], m["meta"],
            sha(m["body"].as_str().unwrap().as_bytes()), []])));
        let at = "2026-12-21T00:00:00.000Z";
        let signed = json!(["mailhub/fact/v1", hub, "Public", mid, sender, recipient, digest, at, "1"]);
        m["attachments"] = json!([]);
        m["conversation"] = json!("main");
        m["content_digest"] = json!(digest);
        m["received_at"] = json!(at);
        m["route_facts"] = json!({"generation": "1", "settled": false, "facts": [{"hub_id": hub, "name": "Public", "id": mid, "from_owner": sender,
            "to_owner": recipient, "content_digest": digest, "accepted_at": at, "key_version": "1", "signature": HubKey::b64(key.0.sign(&canonical(signed)).as_ref())}]});
        m
    };
    // POSITIVE CONTROL: a good copy takes the verified path and becomes one entry with a holder
    let good = copy("good");
    assert!(payload::live::verifiable(&session, &w.part, &poll, &good));
    assert_eq!(payload::receive(&w.engine, &w.part, &session, &poll, &good).await.unwrap().as_deref(), Some("good"));
    publish(&w).await;
    assert_eq!(count(&w, "good").await, (1, 1));
    // the same message through a hub without a session adds nothing once the verified one is here
    assert_eq!(deliver_inbound(&w.engine, &w.part, "h2", &h[1].addr, &good).await.unwrap().as_deref(), Some("good"));
    assert_eq!(count(&w, "good").await, (1, 1));
    // a proof that does not hold up: ordinary mail, delivered once
    let mut bad = copy("bad");
    bad["route_facts"]["facts"][0]["signature"] = json!(HubKey::b64(&[0; 64]));
    assert!(!payload::live::verifiable(&session, &w.part, &poll, &bad));
    for _ in 0..2 {
        assert_eq!(deliver_inbound(&w.engine, &w.part, "h1", &h[0].addr, &bad).await.unwrap().as_deref(), Some("bad"));
    }
    assert_eq!(count(&w, "bad").await, (1, 1));
    // the real message, coming later, is not kept out by it: both stand, and only the real one has the ID
    let bodies = || async {
        w.c.query("SELECT body, net_id, uid FROM ot.org_inbox WHERE org_id=$1 AND dir='in' AND body LIKE '%forged%' OR net_id='bad' ORDER BY id", &[&w.org])
            .await
            .unwrap()
            .iter()
            .map(|r| (r.get::<_, String>(0).contains("forged"), r.get::<_, Option<String>>(1)))
            .collect::<Vec<_>>()
    };
    w.c.execute("UPDATE ot.org_inbox SET body='forged' WHERE org_id=$1 AND net_id='bad'", &[&w.org]).await.unwrap();
    assert_eq!(payload::receive(&w.engine, &w.part, &session, &poll, &copy("bad")).await.unwrap().as_deref(), Some("bad"));
    publish(&w).await;
    assert_eq!(count(&w, "bad").await, (1, 1));
    assert_eq!(bodies().await, vec![(true, None), (false, Some("bad".into()))]);
    // the failed one earned nothing: the real message has its one holder, and no agent copy of the other claims or cancels it
    let r = w.c.query_one("SELECT (SELECT count(*) FROM ot.net_received_holders WHERE org_id=$1 AND net_id='bad'),
        (SELECT count(*) FROM ot.mail WHERE org_id=$1 AND sender='@net:bob.fake' AND net_id IS NULL AND net_hub IS NULL)", &[&w.org]).await.unwrap();
    assert_eq!((r.get::<_, i64>(0), r.get::<_, i64>(1)), (1, 1));
    // the failed one again, from either hub: the real message stays as it is
    for (hub, h) in [("h1", &h[0]), ("h2", &h[1])] {
        assert_eq!(deliver_inbound(&w.engine, &w.part, hub, &h.addr, &bad).await.unwrap().as_deref(), Some("bad"));
    }
    assert_eq!(bodies().await, vec![(true, None), (false, Some("bad".into()))]);
    // the sender takes the real message back: the other one is not touched
    let asked = cancel_request(&w).await;
    cancel_news(&w, &asked, &["bad"]).await;
    assert_eq!(bodies().await.first(), Some(&(true, None)));
    // unmarked mail never takes the verified path
    assert!(!payload::live::verifiable(&session, &w.part, &poll, &message("plain")));
}

// ---------------------------------------------------------------- files of verified copies

/// Two hubs with a session each, and what their polls say of who is there.
#[nolog]
async fn signed_pair() -> (World, [FakeHub290; 2], Value) {
    let (w, h) = pair().await;
    let wire: Value = serde_json::from_str(include_str!("routing-wire-v1.json")).unwrap();
    let poll = json!({"roster": [{"slug": SENDER_SLUG, "picture_owner": wire["viewer"]}, {"slug": RECIPIENT_SLUG, "picture_owner": receiver::owner(&w.part)}]});
    for (i, hub) in h.iter().enumerate() {
        w.engine.net.rosters.pin().insert(hub.addr.clone(), Arc::new(poll["roster"].as_array().unwrap().clone()));
        let key = HubKey::new(i as u8 + 1, 1);
        payload::live::observe(&w.engine, w.org, &w.part.hubs[i].0, &hub.addr, &health_of(UUIDS[i], &[key.wire()]), None).await;
    }
    (w, h, poll)
}

/// Hub `i`'s own copy of the message with one file, which it calls `{mid}-{i}`.
#[nolog]
async fn receive_file(w: &World, poll: &Value, i: usize, mid: &str, bytes: &[u8]) -> Option<String> {
    let (hub, key) = (UUIDS[i], HubKey::new(i as u8 + 1, 1));
    let (sender, recipient) = (poll["roster"][0]["picture_owner"].as_str().unwrap(), receiver::owner(&w.part));
    let mut m = message(mid);
    let digest = sha(&canonical(json!(["mailhub/content/v1", sender, recipient, "main", mid, m["kind"], m["sent_at"], null, m["reply_to"], m["meta"],
        sha(m["body"].as_str().unwrap().as_bytes()), [["one.txt", bytes.len(), sha(bytes)]]])));
    let at = "2026-12-22T00:00:00.000Z";
    let signed = json!(["mailhub/fact/v1", hub, "Public", mid, sender, recipient, digest, at, "1"]);
    m["attachments"] = json!([{"id": file_id(mid, i), "name": "one.txt", "bytes": bytes.len(), "sha256": sha(bytes)}]);
    m["conversation"] = json!("main");
    m["content_digest"] = json!(digest);
    m["received_at"] = json!(at);
    m["route_facts"] = json!({"generation": "1", "settled": false, "facts": [{"hub_id": hub, "name": "Public", "id": mid, "from_owner": sender,
        "to_owner": recipient, "content_digest": digest, "accepted_at": at, "key_version": "1", "signature": HubKey::b64(key.0.sign(&canonical(signed)).as_ref())}]});
    let session = payload::capture(&w.engine, &w.part, &w.part.hubs[i].0, &w.part.hubs[i].1).unwrap();
    assert!(payload::live::verifiable(&session, &w.part, poll, &m));
    payload::receive(&w.engine, &w.part, &session, poll, &m).await.unwrap()
}

/// 32 hex digits, as a hub names files.
#[nolog]
fn file_id(mid: &str, i: usize) -> String {
    sha(format!("{mid}-{i}").as_bytes())[..32].into()
}

/// Run the next download to its end, whatever it is.
#[nolog]
async fn download(w: &World) -> Option<String> {
    let (job, p) = incoming::claim(&w.engine, &HashSet::new()).await.unwrap()?;
    let outcome = incoming::run(&w.engine, &p, &job).await;
    incoming::settle(&w.engine, &job, outcome).await.unwrap();
    Some(job.hub)
}

#[nolog]
async fn job_state(w: &World, mid: &str) -> (String, String) {
    let r = w.c.query_one("SELECT hub, state FROM ot.net_incoming WHERE org_id=$1 AND net_id=$2", &[&w.org, &mid]).await.unwrap();
    (r.get(0), r.get(1))
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_verified_files_download_waits_for_nobody_and_happens_once() {
    let (mut w, h, poll) = signed_pair().await;
    // neither hub has the file yet: taking the message doesn't ask for it
    assert_eq!(receive_file(&w, &poll, 0, "one", b"abc").await.as_deref(), Some("one"));
    assert_eq!(count(&w, "one").await, (0, 0), "not shown before its file is here");
    h[0].state.lock().unwrap().attachments.insert(file_id("one", 0), b"abc".to_vec());
    assert_eq!(download(&w).await.as_deref(), Some("h1"));
    assert_eq!(count(&w, "one").await, (1, 1));
    assert!(w.front_rx.try_recv().is_ok());
    let file: String = w.c.query_one("SELECT attachments->0->>'path' FROM ot.org_inbox WHERE org_id=$1 AND net_id='one'", &[&w.org]).await.unwrap().get(0);
    assert_eq!(std::fs::read(file).unwrap(), b"abc");
    // the second hub's copy is recognized by its signed content; that hub doesn't even have the file
    assert_eq!(receive_file(&w, &poll, 1, "one", b"abc").await.as_deref(), Some("one"));
    assert_eq!(download(&w).await, None);
    assert_eq!(count(&w, "one").await, (1, 1));
    assert_eq!(w.c.query_one("SELECT count(*) FROM ot.net_received_holders WHERE net_id='one'", &[]).await.unwrap().get::<_, i64>(0), 2);
    assert!(w.front_rx.try_recv().is_err());
    // POSITIVE CONTROL: wrong bytes never pass
    receive_file(&w, &poll, 0, "bad", b"abc").await;
    h[0].state.lock().unwrap().attachments.insert(file_id("bad", 0), b"xyz".to_vec());
    download(&w).await;
    assert_eq!((count(&w, "bad").await, job_state(&w, "bad").await), ((0, 0), ("h1".into(), "failed".into())));
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_file_one_hub_cannot_give_comes_from_the_next_hub_that_has_it() {
    let (mut w, h, poll) = signed_pair().await;
    let age = "UPDATE ot.net_incoming SET updated_at=now()-interval '1 minute', next_at=now()";
    // the first hub no longer has it
    receive_file(&w, &poll, 0, "gone", b"abc").await;
    receive_file(&w, &poll, 1, "gone", b"abc").await;
    h[1].state.lock().unwrap().attachments.insert(file_id("gone", 1), b"abc".to_vec());
    assert_eq!(download(&w).await.as_deref(), Some("h1"));
    assert_eq!(job_state(&w, "gone").await, ("h2".into(), "queued".into()));
    assert_eq!(download(&w).await.as_deref(), Some("h2"));
    assert_eq!(count(&w, "gone").await, (1, 1));
    assert!(w.front_rx.try_recv().is_ok() && w.front_rx.try_recv().is_err());
    // it had already failed when the other hub's copy came
    receive_file(&w, &poll, 0, "late", b"abc").await;
    download(&w).await;
    assert_eq!(job_state(&w, "late").await, ("h1".into(), "failed".into()));
    receive_file(&w, &poll, 1, "late", b"abc").await;
    h[1].state.lock().unwrap().attachments.insert(file_id("late", 1), b"abc".to_vec());
    w.c.batch_execute(age).await.unwrap();
    incoming::reroute(&w.engine).await.unwrap();
    assert_eq!(download(&w).await.as_deref(), Some("h2"));
    assert_eq!(count(&w, "late").await, (1, 1));
    assert_eq!(w.c.query_one("SELECT count(*) FROM ot.net_transfer_failures WHERE NOT resolved", &[]).await.unwrap().get::<_, i64>(0), 0);
    // neither has it: it fails once, and does not go round
    receive_file(&w, &poll, 0, "none", b"abc").await;
    receive_file(&w, &poll, 1, "none", b"abc").await;
    assert_eq!((download(&w).await.as_deref(), download(&w).await.as_deref(), download(&w).await), (Some("h1"), Some("h2"), None));
    assert_eq!(job_state(&w, "none").await, ("h2".into(), "failed".into()));
    // somebody retries it: both are asked again
    let id: String = w.c.query_one("SELECT id FROM ot.net_incoming WHERE net_id='none'", &[]).await.unwrap().get(0);
    h[0].state.lock().unwrap().attachments.insert(file_id("none", 0), b"abc".to_vec());
    control::change(&w.engine, w.org, None, &id, "retry").await.unwrap();
    assert_eq!((download(&w).await.as_deref(), download(&w).await.as_deref()), (Some("h2"), Some("h1")));
    assert_eq!(count(&w, "none").await, (1, 1));
    // the first hub goes away: not at once, then from the other
    receive_file(&w, &poll, 0, "away", b"abc").await;
    receive_file(&w, &poll, 1, "away", b"abc").await;
    h[1].state.lock().unwrap().attachments.insert(file_id("away", 1), b"abc".to_vec());
    w.c.batch_execute(age).await.unwrap();
    incoming::reroute(&w.engine).await.unwrap();
    assert_eq!(job_state(&w, "away").await.0, "h1", "the hub is there: nothing moves");
    w.engine.net.payload.close_for_test(w.org, "h1");
    w.c.batch_execute("UPDATE ot.net_incoming SET updated_at=now()").await.unwrap();
    incoming::reroute(&w.engine).await.unwrap();
    assert_eq!(job_state(&w, "away").await.0, "h1", "a short break moves nothing");
    w.c.batch_execute(age).await.unwrap();
    incoming::reroute(&w.engine).await.unwrap();
    assert_eq!(download(&w).await.as_deref(), Some("h2"));
    assert_eq!(count(&w, "away").await, (1, 1));
}

// ---------------------------------------------------------------- a sender who has left the hub

/// The hub's list no longer holds the sender.
#[nolog]
fn sender_leaves(w: &World, poll: &Value) {
    w.engine.net.rosters.pin().insert(w.part.hubs[0].1.clone(), Arc::new(vec![poll["roster"][1].clone()]));
}

/// The first hub's session ends and a new one begins, as after a restart: every unsend is told again.
#[nolog]
async fn new_session(w: &World) {
    let key = HubKey::new(1, 1);
    w.engine.net.payload.close_for_test(w.org, "h1");
    payload::live::observe(&w.engine, w.org, "h1", &w.part.hubs[0].1, &health_of(UUIDS[0], &[key.wire()]), None).await;
    assert_eq!(cancel_page(w).await.1, "0", "it reads the unsends from the start");
}

#[nolog]
async fn arrives(w: &World, h: &FakeHub290, poll: &Value, mid: &str) {
    h.state.lock().unwrap().attachments.insert(file_id(mid, 0), b"abc".to_vec());
    receive_file(w, poll, 0, mid, b"abc").await;
    download(w).await;
    assert_eq!(count(w, mid).await, (1, 1));
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn an_unsend_from_somebody_who_left_the_hub_ends_and_the_next_ones_are_reached() {
    let (w, h, poll) = signed_pair().await;
    for mid in ["earlier", "left", "later"] {
        arrives(&w, &h[0], &poll, mid).await;
    }
    // taken back while the sender was there
    cancel_news(&w, &cancel_request(&w).await, &["earlier"]).await;
    assert_eq!((cancel_page(&w).await.1.as_str(), count(&w, "earlier").await), ("7", (0, 0)));
    sender_leaves(&w, &poll);
    new_session(&w).await;
    cancel_news(&w, &cancel_request(&w).await, &["earlier"]).await;
    assert_eq!(cancel_page(&w).await.1, "7", "nothing is left to do for it, so it is not asked for again");
    // taken back, and the sender left before this was heard
    new_session(&w).await;
    cancel_news(&w, &cancel_request(&w).await, &["earlier", "left", "later"]).await;
    assert_eq!((count(&w, "left").await, count(&w, "later").await), ((0, 0), (0, 0)));
    assert_eq!(cancel_page(&w).await.1, "7");
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_message_whose_sender_leaves_during_its_download_is_shown() {
    let (w, h, poll) = signed_pair().await;
    h[0].state.lock().unwrap().attachments.insert(file_id("leaves", 0), b"abc".to_vec());
    assert_eq!(receive_file(&w, &poll, 0, "leaves", b"abc").await.as_deref(), Some("leaves"));
    receive_file(&w, &poll, 0, "altered", b"abc").await;
    h[0].state.lock().unwrap().attachments.insert(file_id("altered", 0), b"abc".to_vec());
    sender_leaves(&w, &poll);
    download(&w).await;
    assert_eq!((count(&w, "leaves").await, job_state(&w, "leaves").await.1), ((1, 1), "complete".into()));
    // POSITIVE CONTROL: a stored sender the hub did not sign is refused
    w.c.execute("UPDATE ot.net_received SET from_owner=$1 WHERE net_id='altered'", &[&"0".repeat(64)]).await.unwrap();
    download(&w).await;
    assert_eq!(count(&w, "altered").await, (0, 0));
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_connection_lost_while_a_message_is_claimed_still_delivers_it() {
    let (w, h, poll) = signed_pair().await;
    arrives(&w, &h[0], &poll, "lost").await;
    let (paused, release) = {
        let mut st = h[0].state.lock().unwrap();
        st.pause_next_claim = true;
        (st.claim_paused.clone(), st.release_claim.clone())
    };
    let (batch, ()) = tokio::join!(claim(&w, "lost"), async {
        paused.notified().await;
        w.engine.net.payload.close_for_test(w.org, "h1");
        release.notify_one();
    });
    assert_eq!((batch.approved_ids.len(), batch.cancelled_ids.len()), (1, 0));
    let unsent: bool = w.c.query_one("SELECT read_at IS NOT NULL AND NOT read_sent FROM ot.net_received_holders WHERE net_id='lost'", &[]).await.unwrap().get(0);
    assert!(unsent, "the hub is told of the reading later");
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_poller_pauses_while_an_answer_leaves_a_message_behind() {
    let hub = spawn_hub_290(&["poll", "threads", "client_kinds", "cancel_send"]).await;
    let w = setup_world(&hub.addr).await;
    assert_eq!(sender_send(&hub.addr, json!({"id": "twice", "to": RECIPIENT_SLUG, "body": "later"})).await.0, 200);
    {
        // two messages under one ID: neither is taken, and the hub gives both with every answer
        let mut st = hub.state.lock().unwrap();
        let again = st.messages[0].clone();
        st.messages.push(again);
    }
    let stop = CancellationToken::new();
    let task = tokio::spawn(super::poller(w.engine.clone(), hub.addr.clone(), stop.clone()));
    let polls = |secs| {
        let hub = &hub;
        async move {
            let before = hub.state.lock().unwrap().http_polls;
            tokio::time::sleep(Duration::from_secs(secs)).await;
            hub.state.lock().unwrap().http_polls - before
        }
    };
    // POSITIVE CONTROL: without the pause it asks again and again
    super::WITHOUT_PAUSE.store(true, std::sync::atomic::Ordering::SeqCst);
    let fast = polls(5).await;
    super::WITHOUT_PAUSE.store(false, std::sync::atomic::Ordering::SeqCst);
    let slow = polls(9).await;
    assert!(fast > 20 && (1..=4).contains(&slow), "{fast} polls in five seconds without the pause, {slow} in nine with it");
    // taken as soon as it can be
    hub.state.lock().unwrap().messages.pop();
    wait_for("the message is taken", Duration::from_secs(8), || async { hub.state.lock().unwrap().acked.iter().any(|x| x == "twice") }).await;
    stop.cancel();
    task.await.unwrap();
}

// ---------------------------------------------------------------- one hub's unsend counts for every hub (USER 2026-12-23 m45c0c25e3600)

/// What is left of a message: inbox rows, agent mail, downloads, copies that still count.
#[nolog]
async fn left(w: &World, mid: &str) -> (i64, i64, i64, i64) {
    let r = w.c.query_one("SELECT (SELECT count(*) FROM ot.net_incoming WHERE org_id=$1 AND net_id=$2 AND state<>'complete'),
        (SELECT count(*) FROM ot.net_received_holders WHERE org_id=$1 AND net_id=$2 AND NOT cancelled)", &[&w.org, &mid]).await.unwrap();
    let (inbox, mail) = count(w, mid).await;
    (inbox, mail, r.get(0), r.get(1))
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn one_hubs_unsend_removes_the_message_and_every_later_copy() {
    let (w, h, poll) = signed_pair().await;
    for hub in 0..2 {
        for mid in ["both", "download", "one"] {
            h[hub].state.lock().unwrap().attachments.insert(file_id(mid, hub), b"abc".to_vec());
        }
    }
    // unread, with a copy from each hub
    arrives(&w, &h[0], &poll, "both").await;
    receive_file(&w, &poll, 1, "both", b"abc").await;
    // unread, the other hub's copy comes later
    arrives(&w, &h[0], &poll, "one").await;
    // still to be downloaded, with a copy from each hub
    receive_file(&w, &poll, 0, "download", b"abc").await;
    receive_file(&w, &poll, 1, "download", b"abc").await;
    cancel_news(&w, &cancel_request(&w).await, &["both", "one", "download", "never"]).await;
    for mid in ["both", "one", "download"] {
        assert_eq!(left(&w, mid).await, (0, 0, 0, 0), "{mid}");
    }
    // after a restart too, and from the hub that said so as well; the hub is told that it needn't give it again
    new_session(&w).await;
    for (mid, hub) in [("one", 1), ("never", 1), ("never", 0)] {
        assert_eq!(receive_file(&w, &poll, hub, mid, b"abc").await.as_deref(), Some(mid));
        assert!(download(&w).await.is_none());
        assert_eq!(left(&w, mid).await, (0, 0, 0, 0), "{mid} from hub {hub}");
    }
    // a hub whose key was refused is polled as an ordinary one
    super::deliver_inbound(&w.engine, &w.part, "h2", &h[1].addr, &message("never")).await.unwrap();
    assert_eq!(left(&w, "never").await, (0, 0, 0, 0));
    // POSITIVE CONTROL: other mail comes both ways
    receive_file(&w, &poll, 1, "wanted", b"abc").await;
    h[1].state.lock().unwrap().attachments.insert(file_id("wanted", 1), b"abc".to_vec());
    download(&w).await;
    super::deliver_inbound(&w.engine, &w.part, "h2", &h[1].addr, &message("ordinary")).await.unwrap();
    assert_eq!((count(&w, "wanted").await, count(&w, "ordinary").await), ((1, 1), (1, 1)));
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_message_already_read_stays_and_a_later_hub_is_told_it_was_read() {
    let (w, h, poll) = signed_pair().await;
    arrives(&w, &h[0], &poll, "read").await;
    assert_eq!(claim(&w, "read").await.approved_ids.len(), 1);
    cancel_news(&w, &cancel_request(&w).await, &["read"]).await;
    assert_eq!(count(&w, "read").await, (1, 1));
    // the sender's app asks this hub as well, and must hear "Already read"
    assert_eq!(receive_file(&w, &poll, 1, "read", b"abc").await.as_deref(), Some("read"));
    flush_receipts_for_test(&w.engine, &w.part).await;
    assert_eq!((count(&w, "read").await, sent(&h[1], "read", "read")), ((1, 1), 1));
}

/// The two hubs disagree while the agent opens it: read anywhere means read, and it stays (USER 2026-12-23 m8adb7aaa0ad0).
#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_message_one_hub_recorded_as_read_stays_though_the_other_says_unsent() {
    let (w, h, poll) = signed_pair().await;
    for mid in ["accepted", "refused"] {
        for (i, hub) in h.iter().enumerate() {
            // the first hub doesn't know the second message
            if i == 1 || mid == "accepted" {
                assert_eq!(sender_send(&hub.addr, json!({"id": mid, "to": RECIPIENT_SLUG, "body": "x"})).await.0, 200);
            }
        }
        arrives(&w, &h[0], &poll, mid).await;
        receive_file(&w, &poll, 1, mid, b"abc").await;
        // the news of it has not come yet
        assert_eq!(sender_cancel(&h[1].addr, mid).await.0, 200);
    }
    let batch = claim(&w, "accepted").await;
    assert_eq!((batch.approved_ids.len(), batch.cancelled_ids.len()), (1, 0));
    assert_eq!(left(&w, "accepted").await, (1, 1, 0, 1));
    assert_eq!((sent(&h[0], "accepted", "read"), sender_cancel(&h[0].addr, "accepted").await.0), (1, 409));
    let batch = claim(&w, "refused").await;
    assert_eq!((batch.approved_ids.len(), batch.cancelled_ids.len()), (0, 1), "nobody recorded a read");
    assert_eq!(left(&w, "refused").await, (0, 0, 0, 0));
}

/// Somebody else's message under the same ID isn't a copy, so its sender can't take ours back.
#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn the_unsend_of_a_different_message_under_the_same_id_changes_nothing() {
    let (w, h, poll) = signed_pair().await;
    h[1].state.lock().unwrap().attachments.insert(file_id("same", 1), b"abc".to_vec());
    receive_file(&w, &poll, 1, "same", b"abc").await;
    download(&w).await;
    receive_file(&w, &poll, 0, "same", b"other").await;
    cancel_news(&w, &cancel_request(&w).await, &["same"]).await;
    assert_eq!(left(&w, "same").await, (1, 1, 0, 1));
}

/// 4.15 kept an unread message that one of two hubs said was taken back; the update removes it.
#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn the_update_removes_what_waited_for_a_second_hub() {
    let (w, h, poll) = signed_pair().await;
    for mid in ["waits", "was-read", "wanted"] {
        arrives(&w, &h[0], &poll, mid).await;
        receive_file(&w, &poll, 1, mid, b"abc").await;
    }
    assert_eq!(claim(&w, "was-read").await.approved_ids.len(), 1);
    for i in 0..2 {
        receive_file(&w, &poll, i, "download", b"abc").await;
    }
    w.c.execute("UPDATE ot.net_received_holders SET cancelled=true WHERE hub='h1' AND net_id<>'wanted'", &[]).await.unwrap();
    // unsends 4.15 had heard before any copy from that hub; one of these messages has been read
    let mine = receiver::owner(&w.part);
    let list: Vec<String> = ["early", "was-read"].iter().map(|m| format!("{}:{}:{mine}:{m}", UUIDS[0], UUIDS[0])).collect();
    w.c.execute("UPDATE ot.orgs SET net=jsonb_set(net,'{cancel_seen_verified}',$2) WHERE id=$1", &[&w.org, &json!({"h1": list})]).await.unwrap();
    let sql = include_str!("../../migrations/0118_net_unsent.sql");
    w.c.batch_execute(&format!("BEGIN; {} COMMIT", &sql[sql.find("-- it replaces").unwrap()..])).await.unwrap();
    assert_eq!((left(&w, "waits").await, left(&w, "download").await), ((0, 0, 0, 0), (0, 0, 0, 0)));
    assert_eq!((left(&w, "was-read").await, left(&w, "wanted").await), ((1, 1, 0, 1), (1, 1, 0, 2)));
    for mid in ["waits", "early"] {
        assert_eq!(receive_file(&w, &poll, 1, mid, b"abc").await.as_deref(), Some(mid));
        assert_eq!(left(&w, mid).await, (0, 0, 0, 0), "{mid}");
    }
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn the_unsend_of_somebody_elses_ordinary_message_under_the_same_id_changes_nothing() {
    let (w, h, poll) = signed_pair().await;
    for mid in ["after-ours", "before-ours", "own"] {
        h[1].state.lock().unwrap().attachments.insert(file_id(mid, 1), b"abc".to_vec());
        let mut ordinary = message(mid);
        if mid != "own" {
            ordinary["from"] = json!("mallory.fake");
        }
        if mid == "before-ours" {
            super::deliver_inbound(&w.engine, &w.part, "h1", &h[0].addr, &ordinary).await.unwrap();
        }
        receive_file(&w, &poll, 1, mid, b"abc").await;
        download(&w).await;
        if mid != "before-ours" {
            super::deliver_inbound(&w.engine, &w.part, "h1", &h[0].addr, &ordinary).await.unwrap();
        }
        assert_eq!(count(&w, mid).await, (1, 1));
    }
    cancel_news(&w, &cancel_request(&w).await, &["after-ours", "before-ours", "own"]).await;
    assert_eq!((left(&w, "after-ours").await, left(&w, "before-ours").await), ((1, 1, 0, 1), (1, 1, 0, 1)));
    // POSITIVE CONTROL: the same sender's message is the same message
    assert_eq!(left(&w, "own").await, (0, 0, 0, 0));
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn an_unsend_also_removes_an_ordinary_copy_from_the_other_hub() {
    let (w, h, _poll) = signed_pair().await;
    super::deliver_inbound(&w.engine, &w.part, "h2", &h[1].addr, &message("here")).await.unwrap();
    let mut file = message("loading");
    file["attachments"] = json!([{"id": file_id("loading", 1), "name": "one.txt", "bytes": 3, "sha256": sha(b"abc")}]);
    super::deliver_inbound(&w.engine, &w.part, "h2", &h[1].addr, &file).await.unwrap();
    assert_eq!((left(&w, "here").await, left(&w, "loading").await), ((1, 1, 0, 0), (0, 0, 1, 0)));
    cancel_news(&w, &cancel_request(&w).await, &["here", "loading"]).await;
    assert_eq!((left(&w, "here").await, left(&w, "loading").await), ((0, 0, 0, 0), (0, 0, 0, 0)));
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn an_impossible_id_in_the_news_does_not_hold_up_the_next_unsend() {
    let (w, h, poll) = signed_pair().await;
    arrives(&w, &h[0], &poll, "next").await;
    let long: String = (0..200).map(|i| sha(&[i as u8])).collect();
    cancel_news(&w, &cancel_request(&w).await, &[&long, "next"]).await;
    assert_eq!((count(&w, "next").await, cancel_page(&w).await.1.as_str()), ((0, 0), "7"));
}

/// The hub was removed from the organization and added again: a new entry for the same hub.
#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn the_unsend_from_a_hub_that_was_added_again_counts() {
    let (w, h, poll) = signed_pair().await;
    arrives(&w, &h[0], &poll, "again").await;
    w.c.batch_execute("UPDATE ot.net_received_holders SET hub='was'; UPDATE ot.net_received SET anchor='was';
        UPDATE ot.org_inbox SET hub='was'; UPDATE ot.mail SET net_hub='was'").await.unwrap();
    assert_eq!(receive_file(&w, &poll, 0, "again", b"abc").await.as_deref(), Some("again"));
    assert_eq!(left(&w, "again").await, (1, 1, 0, 1));
    cancel_news(&w, &cancel_request(&w).await, &["again"]).await;
    assert_eq!(left(&w, "again").await, (0, 0, 0, 0));
}
