//! One message through several hubs, against two small hubs that record what
//! they are asked. Same disposable database as `receiver_tests`.
use super::cancel_recipient_tests::{configured, setup_world, World, RECIPIENT_SLUG};
use super::*;
use axum::{extract::State as Ax, http::StatusCode, response::IntoResponse, routing::any, Json, Router};
use std::sync::Mutex as StdMutex;

const PEER: &str = "alex.3f9c2a";
const OWNER: &str = "aa11aa11aa11aa11aa11aa11aa11aa11aa11aa11aa11aa11aa11aa11aa11aa11";
const UUIDS: [&str; 2] = ["95ab826a-1406-46a2-b5be-dfb138ae3d98", "2a7169e3-4577-4c22-b259-ce157f130718"];

struct Hub {
    addr: String,
    seen: Arc<StdMutex<Vec<(String, Value)>>>,
    /// what the next sends answer; 200 when empty
    codes: Arc<StdMutex<Vec<u16>>>,
}

type Shared = (String, Arc<StdMutex<Vec<(String, Value)>>>, Arc<StdMutex<Vec<u16>>>);

#[nolog]
async fn answer(Ax((id, seen, codes)): Ax<Shared>, uri: axum::http::Uri, body: axum::body::Bytes) -> axum::response::Response {
    if uri.path() == "/healthz" {
        // any 32 bytes: these tests verify no signature
        let key = json!({"version": "1", "public_key": "AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE"});
        return Json(json!({"ok": true, "secure": false, "hub_id": id, "version": "2.12.0", "max_message_bytes": 1_000_000, "route_key": key, "route_keys": [key],
            "features": ["message_copies_v1", "route_facts_v1", "device_routes_v1", "push_ids_v1"]})).into_response();
    }
    let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    seen.lock().unwrap().push((uri.path().to_string(), body.clone()));
    let mut left = codes.lock().unwrap();
    let code = if uri.path() == "/api/send" && !left.is_empty() { left.remove(0) } else { 200 };
    drop(left);
    let mut out = json!({"id": body["id"], "received_at": "2026-12-22T00:00:00.000Z", "detail": "said no"});
    if body.get("copy").is_some() {
        out["route_facts"] = json!({"generation": "1", "settled": false, "facts": [{"hub_id": id, "id": body["id"]}]});
    }
    (StatusCode::from_u16(code).unwrap(), Json(out)).into_response()
}

#[nolog]
async fn hub(id: &str) -> Hub {
    let (seen, codes) = (Arc::new(StdMutex::new(Vec::new())), Arc::new(StdMutex::new(Vec::new())));
    let app = Router::new().fallback(any(answer)).with_state((id.to_string(), seen.clone(), codes.clone()));
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = format!("http://{}", l.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    Hub { addr, seen, codes }
}

#[nolog]
impl Hub {
    fn sends(&self) -> Vec<Value> {
        self.seen.lock().unwrap().iter().filter(|(p, _)| p == "/api/send").map(|(_, b)| b.clone()).collect()
    }
    fn settled(&self, id: &str) -> Vec<Value> {
        let path = format!("/api/messages/{id}/routes");
        self.seen.lock().unwrap().iter().filter(|(p, _)| *p == path).map(|(_, b)| b.clone()).collect()
    }
    fn clear(&self) {
        self.seen.lock().unwrap().clear();
    }
}

#[nolog]
async fn two() -> (World, [Hub; 2]) {
    let hubs = [hub(UUIDS[0]).await, hub(UUIDS[1]).await];
    let mut w = setup_world(&hubs[0].addr).await;
    w.part.hubs.push(("h2".into(), hubs[1].addr.clone()));
    w.part.registered.insert("h2".into());
    configured(&w, &w.part.hubs).await;
    w.engine.net.parts.store(Arc::new(vec![w.part.clone()]));
    let roster = json!([{"slug": PEER, "picture_owner": OWNER}, {"slug": RECIPIENT_SLUG, "picture_owner": receiver::owner(&w.part)}]);
    for (i, h) in hubs.iter().enumerate() {
        let id = w.part.hubs[i].0.clone();
        w.engine.net.rosters.pin().insert(h.addr.clone(), Arc::new(roster.as_array().unwrap().clone()));
        set_status(&w.engine, w.org, &id, true, None);
        presence::hub_features_known(&w.engine, w.org, &id, &h.addr).await.unwrap();
        assert!(payload::capture(&w.engine, &w.part, &id, &h.addr).is_some(), "the hub's health opens a session");
    }
    (w, hubs)
}

#[nolog]
fn alias(n: u8) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode([n; 16])
}

/// Each hub says which of the contact's devices it reaches; `old`: also one that may show a message twice.
#[nolog]
fn reach(w: &World, devices: [&[u8]; 2], old: [bool; 2]) {
    for (i, (id, addr)) in w.part.hubs.iter().enumerate() {
        let members = [(w.part.clone(), id.clone())];
        let sessions = [payload::capture(&w.engine, &w.part, id, addr)];
        let mut ask = None;
        let asked = payload::routes::attach_poll(&w.engine, &members, &sessions, &mut ask);
        let ask = ask.unwrap();
        let mine = &ask["routes"][RECIPIENT_SLUG];
        assert!(mine["advertise"].as_str().is_some_and(|n| n.len() == 22) && mine["generation"].is_string(), "{ask}");
        let day = mine["epoch"].clone();
        let row = |owner: &str, on: &[u8], old: bool| {
            json!({"address": "x", "owner": owner, "ttl_ms": 60_000, "legacy_present": old, "all_duplicate_safe": !old,
                "devices": on.iter().map(|n| json!({"alias": alias(*n), "ttl_ms": 60_000})).collect::<Vec<_>>()})
        };
        let me = receiver::owner(&w.part);
        let rev = format!("r{}", uuid::Uuid::new_v4().simple());
        let page = |peers: Value| json!({ (RECIPIENT_SLUG): {"epoch": day, "rev": rev, "reset": true, "next": null, "peers": peers} });
        let data = json!({
            "routes": page(json!([row(OWNER, devices[i], old[i]), row(&me, &[200], false)])),
            "push_dedup": page(json!([{"address": "x", "owner": OWNER, "ttl_ms": 60_000, "entries": [{"group": alias(100), "selector": alias(110 + i as u8)}]},
                {"address": "x", "owner": me, "ttl_ms": 60_000, "entries": []}])),
        });
        assert!(!payload::routes::heard(&w.engine, &data, &asked));
    }
}

#[nolog]
async fn write(w: &World, body: &str) -> i64 {
    w.c.query_one(
        "INSERT INTO ot.org_inbox (uid,org_id,dir,peer,body,state,kind) VALUES ($1,$2,'out',$3,$4,'queued','message') RETURNING id",
        &[&crate::util::uid("o"), &w.org, &format!("@net:{PEER}"), &body],
    )
    .await
    .unwrap()
    .get(0)
}

#[nolog]
async fn pass(w: &World) {
    let parts = vec![w.part.clone()];
    drain(&w.engine, &parts).await.unwrap();
    legs::drain(&w.engine, &parts).await.unwrap();
}

#[nolog]
async fn state(w: &World, row: i64) -> (String, Option<String>, Vec<(String, String)>) {
    let r = w.c.query_one("SELECT state, hub FROM ot.org_inbox WHERE id=$1", &[&row]).await.unwrap();
    let legs = w.c.query("SELECT hub, state FROM ot.net_sent_legs WHERE inbox_id=$1 ORDER BY hub", &[&row]).await.unwrap();
    (r.get(0), r.get(1), legs.iter().map(|l| (l.get(0), l.get(1))).collect())
}

#[nolog]
fn leg(hub: &str, state: &str) -> (String, String) {
    (hub.into(), state.into())
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_message_takes_the_fewest_hubs_that_reach_every_device() {
    let (w, h) = two().await;
    // nothing said yet: one hub, an ordinary message, as before
    let row = write(&w, "zero").await;
    pass(&w).await;
    assert_eq!((h[0].sends().len(), h[1].sends().len()), (1, 0));
    assert!(h[0].sends()[0].get("copy").is_none());
    assert_eq!(state(&w, row).await, ("sent".into(), Some("h1".into()), vec![]));
    // each hub reaches a device the other does not: both, the same message once each
    h.iter().for_each(Hub::clear);
    reach(&w, [&[1], &[2]], [false, false]);
    let row = write(&w, "both").await;
    pass(&w).await;
    let (a, b) = (h[0].sends(), h[1].sends());
    assert_eq!((a.len(), b.len()), (1, 1));
    for k in ["id", "body", "sent_at", "to", "from", "kind"] {
        assert_eq!(a[0][k], b[0][k], "{k}");
    }
    assert_eq!(a[0]["copy"]["content_digest"], b[0]["copy"]["content_digest"]);
    assert_eq!((&a[0]["copy"]["intended_legs"], &a[0]["copy"]["conversation"], &a[0]["copy"]["to_owner"]), (&json!(2), &json!("main"), &json!(OWNER)));
    // the browser both hubs know is told by one of them
    assert_eq!((&a[0]["copy"]["push_selectors"]["to"], &b[0]["copy"]["push_selectors"]["to"]), (&json!([alias(110)]), &json!([])));
    assert_eq!(state(&w, row).await, ("sent".into(), Some("h1".into()), vec![leg("h1", "accepted"), leg("h2", "accepted")]));
    // both hubs learn the whole list, once
    let id = a[0]["id"].as_str().unwrap();
    pass(&w).await;
    for hub in &h {
        let told = hub.settled(id);
        assert_eq!(told.len(), 1);
        assert_eq!((&told[0]["settled"], told[0]["facts"].as_array().unwrap().len()), (&json!(true), 2));
    }
    // the second hub reaches everyone: that hub alone, and no copy
    h.iter().for_each(Hub::clear);
    reach(&w, [&[1], &[1, 2]], [false, false]);
    let row = write(&w, "one").await;
    pass(&w).await;
    assert_eq!((h[0].sends().len(), h[1].sends().len()), (0, 1));
    assert!(h[1].sends()[0].get("copy").is_none());
    assert_eq!(state(&w, row).await, ("sent".into(), Some("h2".into()), vec![]));
    // a device that may show a message twice is on both: never two copies
    h.iter().for_each(Hub::clear);
    reach(&w, [&[1], &[2]], [true, true]);
    write(&w, "old app").await;
    pass(&w).await;
    assert_eq!(h[0].sends().len() + h[1].sends().len(), 1);
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_leg_that_fails_is_repeated_alone_and_a_message_all_hubs_refuse_goes_through_one() {
    let (w, h) = two().await;
    reach(&w, [&[1], &[2]], [false, false]);
    *h[1].codes.lock().unwrap() = vec![503];
    let row = write(&w, "late").await;
    pass(&w).await;
    assert_eq!(state(&w, row).await, ("sent".into(), Some("h1".into()), vec![leg("h1", "accepted"), leg("h2", "queued")]), "sent with the first hub, the other still owed");
    let id = h[0].sends()[0]["id"].as_str().unwrap().to_string();
    assert!(h[0].settled(&id).is_empty(), "nothing is closed while a leg is open");
    // not before its time, and what the contact does meanwhile changes no request
    pass(&w).await;
    assert_eq!(h[1].sends().len(), 1);
    reach(&w, [&[1, 2], &[]], [false, false]);
    w.c.execute("UPDATE ot.net_sent_legs SET next_at=now()", &[]).await.unwrap();
    pass(&w).await;
    let mut sent = h[1].sends();
    assert_eq!(sent.len(), 2);
    // only how long ago it was written differs, and grows
    let ages: Vec<i64> = sent.iter_mut().map(|m| m["copy"].as_object_mut().unwrap().remove("age_ms").unwrap().as_i64().unwrap()).collect();
    assert!(ages[0] >= 0 && ages[1] >= ages[0], "{ages:?}");
    assert_eq!(sent[0], sent[1], "the very same request again");
    assert_eq!(h[0].sends().len(), 1, "the hub that has it is not asked again");
    assert_eq!(state(&w, row).await.2, vec![leg("h1", "accepted"), leg("h2", "accepted")]);
    assert_eq!((h[0].settled(&id).len(), h[1].settled(&id).len()), (1, 1));
    // every hub refuses the copies: the message still goes, as an ordinary one, under the same ID
    h.iter().for_each(Hub::clear);
    reach(&w, [&[1], &[2]], [false, false]);
    h.iter().for_each(|x| *x.codes.lock().unwrap() = vec![422]);
    let row = write(&w, "refused").await;
    pass(&w).await;
    assert_eq!(state(&w, row).await, ("queued".into(), None, vec![leg("h1", "refused"), leg("h2", "refused")]));
    pass(&w).await;
    let (a, b) = (h[0].sends(), h[1].sends());
    assert_eq!((a.len(), b.len()), (2, 1));
    assert!(a[1].get("copy").is_none() && a[1]["id"] == a[0]["id"]);
    assert_eq!(state(&w, row).await.0, "sent");
}

// ---------------------------------------------------------------- a hub that is down

#[nolog]
fn goes_down(w: &World, i: usize) {
    set_status(&w.engine, w.org, &w.part.hubs[i].0, false, Some("unreachable".into()));
}

/// Connected; who the hub is comes with its health answer.
#[nolog]
async fn comes_back(w: &World, i: usize) {
    let (id, addr) = &w.part.hubs[i];
    set_status(&w.engine, w.org, id, true, None);
    presence::hub_features_known(&w.engine, w.org, id, addr).await.unwrap();
    assert!(payload::capture(&w.engine, &w.part, id, addr).is_some());
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_hub_that_is_down_gets_the_copy_for_its_device_when_it_is_back() {
    let (w, h) = two().await;
    reach(&w, [&[1], &[2]], [false, false]);
    goes_down(&w, 1);
    let row = write(&w, "while it is down").await;
    pass(&w).await;
    assert_eq!((h[0].sends().len(), h[1].sends().len()), (1, 0));
    assert_eq!(state(&w, row).await, ("sent".into(), Some("h1".into()), vec![leg("h1", "accepted"), leg("h2", "queued")]), "sent, and the other still owed");
    let first = h[0].sends()[0].clone();
    assert_eq!(first["copy"]["intended_legs"], 2);
    comes_back(&w, 1).await;
    pass(&w).await;
    assert_eq!(h[1].sends().len(), 1);
    assert_eq!((&h[1].sends()[0]["id"], &h[1].sends()[0]["copy"]["content_digest"]), (&first["id"], &first["copy"]["content_digest"]));
    assert_eq!(state(&w, row).await.2, vec![leg("h1", "accepted"), leg("h2", "accepted")]);
    // just back: the hub knows nobody until each device asks it again
    h.iter().for_each(Hub::clear);
    reach(&w, [&[1], &[]], [false, false]);
    write(&w, "the moment it is back").await;
    pass(&w).await;
    assert_eq!((h[0].sends().len(), h[1].sends().len()), (1, 1));
    // POSITIVE CONTROL: a device both reach needs no second hub, down or not
    h.iter().for_each(Hub::clear);
    reach(&w, [&[1, 2], &[2]], [false, false]);
    goes_down(&w, 1);
    let row = write(&w, "reached here").await;
    pass(&w).await;
    assert_eq!((h[0].sends().len(), h[1].sends().len()), (1, 0));
    assert_eq!(state(&w, row).await, ("sent".into(), Some("h1".into()), vec![]));
    // the hub is removed while it is owed a copy: nothing waits for it any more
    comes_back(&w, 1).await;
    reach(&w, [&[1], &[2]], [false, false]);
    goes_down(&w, 1);
    let row = write(&w, "removed").await;
    pass(&w).await;
    assert_eq!(state(&w, row).await.2, vec![leg("h1", "accepted"), leg("h2", "queued")]);
    configured(&w, &w.part.hubs[..1]).await;
    pass(&w).await;
    assert_eq!(state(&w, row).await.2, vec![leg("h1", "accepted"), leg("h2", "refused")]);
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn after_an_outage_of_our_own_nothing_leaves_before_the_first_hub_is_known_again() {
    let (w, h) = two().await;
    reach(&w, [&[1], &[2]], [false, false]);
    goes_down(&w, 0);
    goes_down(&w, 1);
    let row = write(&w, "offline").await;
    pass(&w).await;
    assert_eq!(state(&w, row).await.0, "queued");
    assert!(h.iter().all(|h| h.sends().is_empty()), "nothing is tried on a hub that may be back at any moment");
    set_status(&w.engine, w.org, "h1", true, None);
    pass(&w).await;
    assert!(h[0].sends().is_empty(), "connected, but nobody knows yet which hub it is");
    comes_back(&w, 0).await;
    pass(&w).await;
    assert_eq!(state(&w, row).await, ("sent".into(), Some("h1".into()), vec![leg("h1", "accepted"), leg("h2", "queued")]));
    // the hub that is there refuses the copy: an ordinary message, which doesn't wait for the other
    h.iter().for_each(Hub::clear);
    *h[0].codes.lock().unwrap() = vec![422];
    let row = write(&w, "refused").await;
    pass(&w).await;
    pass(&w).await;
    assert_eq!(state(&w, row).await.0, "sent");
    assert!(h[0].sends()[1].get("copy").is_none());
}
