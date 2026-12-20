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
async fn pair() -> (World, [FakeHub290; 2]) {
    let h = [
        spawn_hub_290(&["cancel_send"]).await,
        spawn_hub_290(&["cancel_send"]).await,
    ];
    let mut w = setup_world(&h[0].addr).await;
    w.part.hubs.push(("h2".into(), h[1].addr.clone()));
    w.part.registered.insert("h2".into());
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
fn message(mid: &str) -> Value {
    let wire: Value = serde_json::from_str(include_str!("routing-wire-v1.json")).unwrap();
    json!({"id":mid,"from":SENDER_SLUG,"to":RECIPIENT_SLUG,"body":wire["body"],"kind":"message","sent_at":wire["input"][6],"meta":wire["input"][9],"reply_to":"m0"})
}
#[nolog]
async fn inject(w: &World, i: usize, m: &Value) -> Result<Option<String>> {
    let (hid, addr) = &w.part.hubs[i];
    deliver_inbound(&w.engine, &w.part, hid, addr, m).await
}
#[nolog]
async fn publish(w: &World) {
    if let Some((job, p)) = incoming::claim(&w.engine, &HashSet::new()).await.unwrap() {
        let mid = incoming::run(&w.engine, &p, &job).await.unwrap();
        incoming::settle(&w.engine, &job, Ok(mid)).await.unwrap();
    }
}
#[nolog]
async fn count(w: &World, mid: &str) -> (i64, i64) {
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
async fn partial_cancel_preserves_other_claim_and_late_holder_read() {
    let (w, h) = pair().await;
    for mid in ["partial", "late"] {
        let m = message(mid);
        for hub in &h {
            assert_eq!(sender_send(&hub.addr, m.clone()).await.0, 200);
        }
        inject(&w, 0, &m).await.unwrap();
        publish(&w).await;
        if mid == "partial" {
            inject(&w, 1, &m).await.unwrap();
            assert_eq!(sender_cancel(&h[0].addr, mid).await.0, 200);
        }
        let batch = claim(&w, mid).await;
        assert_eq!(batch.hub_claimed_ids.len(), 1);
        assert_eq!(count(&w, mid).await, (1, 1));
        if mid == "late" {
            inject(&w, 1, &m).await.unwrap();
        }
        flush_receipts_for_test(&w.engine, &w.part).await;
        assert_eq!(sent(&h[1], mid, "read"), 1);
        assert_eq!(sent(&h[0], mid, "read"), 1);
    }
}
