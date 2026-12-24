//! One message through several hubs, against two small hubs that record what
//! they are asked. Same disposable database as `receiver_tests`.
use super::cancel_recipient_tests::{configured, setup_world, World, RECIPIENT_SLUG};
use super::*;
use orgtree_mailhub_routing::wire::{sha256, Content, FileDigest};
use axum::{extract::State as Ax, http::StatusCode, response::IntoResponse, routing::any, Json, Router};
use std::sync::Mutex as StdMutex;

const PEER: &str = "alex.3f9c2a";
const OWNER: &str = "aa11aa11aa11aa11aa11aa11aa11aa11aa11aa11aa11aa11aa11aa11aa11aa11";
const UUIDS: [&str; 2] = ["95ab826a-1406-46a2-b5be-dfb138ae3d98", "2a7169e3-4577-4c22-b259-ce157f130718"];

/// For `Hub::codes`: 422, because the recipient isn't registered there.
const NOBODY: u16 = 4220;

struct Hub {
    addr: String,
    seen: Arc<StdMutex<Vec<(String, Value)>>>,
    /// what the next sends answer; 200 when empty, 0: nothing at all
    codes: Arc<StdMutex<Vec<u16>>>,
    /// the same for uploads
    uploads: Arc<StdMutex<Vec<u16>>>,
    /// the most one message may hold
    limit: Arc<StdMutex<u64>>,
    ways: Arc<StdMutex<Ways>>,
}

/// How thread messages get to a hub.
#[derive(Default)]
struct Ways {
    /// the next ones are under way this long, in ms; at once when empty
    slow: Vec<u64>,
    /// message ids in the order they left
    left: Vec<String>,
    /// message id → when it got there, in ms
    at: std::collections::HashMap<String, i64>,
}

type Codes = Arc<StdMutex<Vec<u16>>>;
type Shared = (String, Arc<StdMutex<Vec<(String, Value)>>>, Codes, Codes, Arc<StdMutex<u64>>, Arc<StdMutex<Ways>>);

#[nolog]
async fn answer(Ax((id, seen, codes, uploads, limit, ways)): Ax<Shared>, uri: axum::http::Uri, headers: axum::http::HeaderMap, body: axum::body::Bytes) -> axum::response::Response {
    if uri.path() == "/healthz" {
        // any 32 bytes: these tests verify no signature
        let key = json!({"version": "1", "public_key": "AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE"});
        return Json(json!({"ok": true, "secure": false, "hub_id": id, "version": "2.12.0", "max_message_bytes": *limit.lock().unwrap(), "route_key": key, "route_keys": [key],
            "features": ["threads", "message_copies_v1", "route_facts_v1", "device_routes_v1", "push_ids_v1"]})).into_response();
    }
    if uri.path() == "/api/attachments" {
        let mut seen = seen.lock().unwrap();
        let no = seen.iter().filter(|(p, _)| p == "/api/attachments").count();
        let name = reqwest::Url::parse(&format!("http://x{uri}")).unwrap().query_pairs().find(|(k, _)| k == "name").map(|(_, v)| v.to_string());
        let file = format!("{}-file-{no}", &id[..4]);
        seen.push((uri.path().to_string(), json!({"name": name, "bytes": body.len(), "id": file})));
        let mut left = uploads.lock().unwrap();
        let code = if left.is_empty() { 200 } else { left.remove(0) };
        return (StatusCode::from_u16(code).unwrap(), Json(json!({"id": file}))).into_response();
    }
    let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    if uri.path() == "/api/poll" {
        let who: Vec<&str> = headers["x-org-auth"].to_str().unwrap().split(' ').map(|a| a.split(':').next().unwrap()).collect();
        seen.lock().unwrap().push(("/api/poll".into(), json!({"who": who, "once": body["receiver_dedup_v1"]})));
        tokio::time::sleep(Duration::from_millis(100)).await;
        return Json(json!({})).into_response();
    }
    if uri.path() == "/api/threads/send" {
        let slow = {
            let mut w = ways.lock().unwrap();
            w.left.push(body["id"].as_str().unwrap().into());
            if w.slow.is_empty() { 0 } else { w.slow.remove(0) }
        };
        tokio::time::sleep(Duration::from_millis(slow)).await;
        ways.lock().unwrap().at.insert(body["id"].as_str().unwrap().into(), chrono::Utc::now().timestamp_millis());
    }
    seen.lock().unwrap().push((uri.path().to_string(), body.clone()));
    if uri.path() == "/api/threads" {
        // `uploads` says what it answers here too
        let mut left = uploads.lock().unwrap();
        let code = if left.is_empty() { 200 } else { left.remove(0) };
        return (StatusCode::from_u16(code).unwrap(), Json(json!({"detail": "said no", "thread": thread(&id, &body["thread"], "open", 1)}))).into_response();
    }
    let code = {
        let mut left = codes.lock().unwrap();
        if matches!(uri.path(), "/api/send" | "/api/threads/send") && !left.is_empty() { left.remove(0) } else { 200 }
    };
    if code == 0 {
        // it has the message, and says nothing
        tokio::time::sleep(Duration::from_secs(60)).await;
        return StatusCode::OK.into_response();
    }
    let (code, detail) = if code == NOBODY { (422, format!("no org registered as '{PEER}'")) } else { (code, "said no".into()) };
    let mut out = json!({"id": body["id"], "received_at": "2026-12-22T00:00:00.000Z", "detail": detail});
    if body.get("copy").is_some() {
        out["route_facts"] = json!({"generation": "1", "settled": false, "facts": [{"hub_id": id, "id": body["id"]}]});
    }
    (StatusCode::from_u16(code).unwrap(), Json(out)).into_response()
}

/// A hub's own copy of a thread.
#[nolog]
fn thread(hub: &str, name: &Value, state: &str, rev: i64) -> Value {
    json!({"id": format!("{}-{}", &hub[..4], name.as_str().unwrap_or_default()), "with": PEER, "peer_owner": OWNER, "thread": name, "state": state, "rev": rev,
        "created_by": PEER, "created_at": "2026-12-01T00:00:00.000Z", "state_by": PEER, "state_at": crate::util::iso(chrono::Utc::now())})
}

#[nolog]
async fn hub(id: &str) -> Hub {
    let (seen, codes) = (Arc::new(StdMutex::new(Vec::new())), Arc::new(StdMutex::new(Vec::new())));
    let (uploads, limit) = (Codes::default(), Arc::new(StdMutex::new(100_000_000)));
    let ways = Arc::new(StdMutex::new(Ways::default()));
    let app = Router::new()
        .fallback(any(answer))
        .layer(axum::extract::DefaultBodyLimit::disable())
        .with_state((id.to_string(), seen.clone(), codes.clone(), uploads.clone(), limit.clone(), ways.clone()));
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = format!("http://{}", l.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    Hub { addr, seen, codes, uploads, limit, ways }
}

#[nolog]
impl Hub {
    fn sends(&self) -> Vec<Value> {
        self.seen.lock().unwrap().iter().filter(|(p, _)| p == "/api/send").map(|(_, b)| b.clone()).collect()
    }
    fn uploaded(&self) -> Vec<Value> {
        self.seen.lock().unwrap().iter().filter(|(p, _)| p == "/api/attachments").map(|(_, b)| b.clone()).collect()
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
    two_with(100_000_000).await
}

/// `limit`: the most the first hub takes in one message.
#[nolog]
async fn two_with(limit: u64) -> (World, [Hub; 2]) {
    let hubs = [hub(UUIDS[0]).await, hub(UUIDS[1]).await];
    *hubs[0].limit.lock().unwrap() = limit;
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
    reach_closed(w, devices, [&[], &[]], old);
}

/// As `reach`; `closed`: the contact's devices each hub knows that aren't open.
#[nolog]
fn reach_closed(w: &World, devices: [&[u8]; 2], closed: [&[u8]; 2], old: [bool; 2]) {
    for (i, (id, addr)) in w.part.hubs.iter().enumerate() {
        let members = [(w.part.clone(), id.clone())];
        let sessions = [payload::capture(&w.engine, &w.part, id, addr)];
        let mut ask = None;
        let asked = payload::routes::attach_poll(&w.engine, &members, &sessions, &mut ask);
        let ask = ask.unwrap();
        let mine = &ask["routes"][RECIPIENT_SLUG];
        assert!(mine["advertise"].as_str().is_some_and(|n| n.len() == 22) && mine["generation"].is_string(), "{ask}");
        let day = mine["epoch"].clone();
        let row = |owner: &str, on: &[u8], shut: &[u8], old: bool| {
            json!({"address": "x", "owner": owner, "ttl_ms": 60_000, "legacy_present": old, "all_duplicate_safe": !old,
                "closed": shut.iter().map(|n| alias(*n)).collect::<Vec<_>>(),
                "devices": on.iter().map(|n| json!({"alias": alias(*n), "ttl_ms": 60_000})).collect::<Vec<_>>()})
        };
        let me = receiver::owner(&w.part);
        let rev = format!("r{}", uuid::Uuid::new_v4().simple());
        let page = |peers: Value| json!({ (RECIPIENT_SLUG): {"epoch": day, "rev": rev, "reset": true, "next": null, "peers": peers} });
        let data = json!({
            "routes": page(json!([row(OWNER, devices[i], closed[i], old[i]), row(&me, &[200], &[], false)])),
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
    // the first hub could take over for one of the devices, so the plan has room for it
    assert_eq!(h[1].sends()[0]["copy"]["intended_legs"], 2);
    assert_eq!(state(&w, row).await, ("sent".into(), Some("h2".into()), vec![leg("h2", "accepted")]));
    let told = h[1].settled(h[1].sends()[0]["id"].as_str().unwrap());
    assert_eq!((told.len(), told[0]["facts"].as_array().unwrap().len()), (1, 1), "settled with the one that has it");
    // no other hub reaches them: an ordinary message
    h.iter().for_each(Hub::clear);
    reach(&w, [&[], &[1, 2]], [false, false]);
    let row = write(&w, "only one").await;
    pass(&w).await;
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
    assert_eq!(state(&w, row).await, ("sent".into(), Some("h1".into()), vec![leg("h1", "accepted")]));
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

// ---------------------------------------------------------------- a hub that goes silent

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_text_whose_only_hub_goes_silent_also_goes_through_another() {
    let (w, h) = two().await;
    reach(&w, [&[1], &[1]], [false, false]);
    // the hub takes it and never answers
    *h[0].codes.lock().unwrap() = vec![0];
    let row = write(&w, "silent").await;
    let at = std::time::Instant::now();
    pass(&w).await;
    assert!((9..20).contains(&at.elapsed().as_secs()), "it was given 10 seconds: {:?}", at.elapsed());
    assert_eq!(state(&w, row).await, ("queued".into(), None, vec![leg("h1", "queued"), leg("h2", "queued")]));
    pass(&w).await;
    assert_eq!(state(&w, row).await, ("sent".into(), Some("h2".into()), vec![leg("h1", "queued"), leg("h2", "accepted")]));
    let (a, b) = (h[0].sends(), h[1].sends());
    assert_eq!((a.len(), b.len()), (1, 1));
    assert_eq!((&a[0]["id"], &a[0]["copy"]["content_digest"], &a[0]["copy"]["generation"]), (&b[0]["id"], &b[0]["copy"]["content_digest"], &b[0]["copy"]["generation"]));
    assert_eq!((&a[0]["copy"]["intended_legs"], &b[0]["copy"]["intended_legs"]), (&json!(2), &json!(2)));
    // the browser both know stays with the first
    assert_eq!((&a[0]["copy"]["push_selectors"]["to"], &b[0]["copy"]["push_selectors"]["to"]), (&json!([alias(110)]), &json!([])));
    let id = a[0]["id"].as_str().unwrap();
    assert!(h[1].settled(id).is_empty(), "nothing is closed while the silent hub is open");
    // the silent hub is asked again with the same request, and then both know the whole list
    w.c.execute("UPDATE ot.net_sent_legs SET next_at=now()", &[]).await.unwrap();
    w.engine.net.backoff.pin().clear();
    pass(&w).await;
    let mut again = h[0].sends();
    assert_eq!(again.len(), 2);
    for m in &mut again {
        m["copy"].as_object_mut().unwrap().remove("age_ms");
    }
    assert_eq!(again[0], again[1]);
    assert_eq!(state(&w, row).await.2, vec![leg("h1", "accepted"), leg("h2", "accepted")]);
    for hub in &h {
        assert_eq!(hub.settled(id).iter().map(|s| s["facts"].as_array().unwrap().len()).collect::<Vec<_>>(), [2]);
    }
    // settled: no hub is added any more
    pass(&w).await;
    assert_eq!((h[0].sends().len(), h[1].sends().len()), (2, 1));
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_text_moves_on_when_its_hub_is_gone_and_waits_where_somebody_could_see_it_twice() {
    let (mut w, h) = two().await;
    reach(&w, [&[1], &[1]], [false, false]);
    let parts = vec![w.part.clone()];
    // planned through the first hub, which is gone before it is asked
    let row = write(&w, "gone").await;
    drain(&w.engine, &parts).await.unwrap();
    assert_eq!(state(&w, row).await.2, vec![leg("h1", "queued")]);
    goes_down(&w, 0);
    pass(&w).await;
    pass(&w).await;
    assert_eq!(state(&w, row).await, ("sent".into(), Some("h2".into()), vec![leg("h1", "queued"), leg("h2", "accepted")]));
    assert!(h[0].sends().is_empty());
    comes_back(&w, 0).await;
    pass(&w).await;
    assert_eq!(state(&w, row).await.2, vec![leg("h1", "accepted"), leg("h2", "accepted")]);
    // an error is no answer either
    h.iter().for_each(Hub::clear);
    reach(&w, [&[1], &[1]], [false, false]);
    *h[0].codes.lock().unwrap() = vec![503];
    let row = write(&w, "error").await;
    pass(&w).await;
    pass(&w).await;
    assert_eq!(state(&w, row).await.1.as_deref(), Some("h2"));
    // a message with a file waits for its hub
    h.iter().for_each(Hub::clear);
    reach(&w, [&[1], &[1]], [false, false]);
    let row = write_files(&mut w, "file", &[("a.txt", 3)]).await;
    pass(&w).await;
    assert_eq!(state(&w, row).await.2, vec![], "one hub, as an ordinary message");
    // old apps on both hubs: it was never a copy, and waits for its hub
    w.c.execute("DELETE FROM ot.org_inbox", &[]).await.unwrap();
    reach(&w, [&[1], &[1]], [true, true]);
    *h[0].codes.lock().unwrap() = vec![503, 503];
    let row = write(&w, "old apps").await;
    pass(&w).await;
    pass(&w).await;
    assert_eq!((state(&w, row).await.0.as_str(), h[1].sends().len()), ("queued", 0));
    assert!(h[0].sends().iter().all(|m| m.get("copy").is_none()));
}

// ---------------------------------------------------------------- a thread that a hub is still to get

/// The first hub says this of the thread.
#[nolog]
async fn told(w: &World, name: &str, state: &str, rev: i64) {
    told_by(w, "h1", UUIDS[0], name, state, rev).await;
}

#[nolog]
async fn told_by(w: &World, hub: &str, id: &str, name: &str, state: &str, rev: i64) {
    use crate::domain::hub_threads::{hear_news, News};
    let t = threads::parse(&thread(id, &json!(name), state, rev)).unwrap();
    hear_news(&w.engine, w.org, hub, RECIPIENT_SLUG, &[News::Is(t)], None).await.unwrap();
}

/// A message in the thread, queued as `queue_row` does.
#[nolog]
async fn write_in(w: &mut World, name: &str) -> i64 {
    let row = write(w, &format!("in {name}")).await;
    let at = format!("@net:{PEER}");
    let tx = w.c.transaction().await.unwrap();
    tx.execute(
        "UPDATE ot.org_inbox SET hub_thread=$2, thread_refs=(SELECT jsonb_object_agg(hub,hub_ref) FROM ot.hub_threads WHERE name=$2),
            thread_of=(SELECT min(thread_of) FROM ot.hub_threads WHERE name=$2) WHERE id=$1",
        &[&row, &name],
    )
    .await
    .unwrap();
    thread_owed::written(&tx, &w.engine, w.org, &at, name).await.unwrap();
    tx.commit().await.unwrap();
    row
}

#[nolog]
async fn thread_pass(w: &World) {
    w.c.execute("UPDATE ot.hub_thread_owed SET next_at=now() WHERE NOT refused", &[]).await.unwrap();
    thread_owed::drain(&w.engine, std::slice::from_ref(&w.part)).await;
    pass(w).await;
}

#[nolog]
fn in_threads(h: &Hub) -> Vec<Value> {
    h.seen.lock().unwrap().iter().filter(|(p, _)| p == "/api/threads/send").map(|(_, b)| b.clone()).collect()
}

/// When a hub takes the message to be written: it counts the age back from the message's arrival.
#[nolog]
fn dated(h: &Hub, m: &Value) -> i64 {
    h.ways.lock().unwrap().at[m["id"].as_str().unwrap()] - m["copy"]["age_ms"].as_i64().unwrap()
}

/// Both hubs have the open thread, and the second hub is down.
#[nolog]
async fn second_is_down() -> (World, [Hub; 2]) {
    let (w, h) = two().await;
    reach(&w, [&[1], &[2]], [false, false]);
    told(&w, "plan", "open", 1).await;
    told_by(&w, "h2", UUIDS[1], "plan", "open", 1).await;
    goes_down(&w, 1);
    (w, h)
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_late_copy_is_never_dated_after_the_threads_close_however_slow_its_request() {
    let (mut w, h) = second_is_down().await;
    let row = write_in(&mut w, "plan").await;
    pass(&w).await;
    assert_eq!(state(&w, row).await.2, vec![leg("h1", "accepted"), leg("h2", "queued")]);
    tokio::time::sleep(Duration::from_millis(500)).await;
    let closed = chrono::Utc::now().timestamp_millis();
    told(&w, "plan", "closed", 2).await;
    comes_back(&w, 1).await;
    h[1].ways.lock().unwrap().slow = vec![3_000];
    pass(&w).await;
    assert_eq!(state(&w, row).await.2, vec![leg("h1", "accepted"), leg("h2", "accepted")]);
    let late = in_threads(&h[1]).remove(0);
    assert!(dated(&h[1], &late) < closed, "{} ms after the close: the hub reopens the thread", dated(&h[1], &late) - closed);
    // the time people see is the message's own, the same on both hubs
    assert_eq!(late["sent_at"], in_threads(&h[0])[0]["sent_at"]);
    // POSITIVE CONTROL: one written after the close is newer than it, however slow its request
    h.iter().for_each(Hub::clear);
    h[1].ways.lock().unwrap().slow = vec![3_000];
    let row = write_in(&mut w, "plan").await;
    pass(&w).await;
    assert_eq!(state(&w, row).await.2, vec![leg("h1", "accepted"), leg("h2", "accepted")]);
    assert!(dated(&h[1], &in_threads(&h[1])[0]) > closed);
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_copy_that_waits_behind_others_says_how_old_it_is_when_it_leaves() {
    let (mut w, h) = second_is_down().await;
    for _ in 0..9 {
        write_in(&mut w, "plan").await;
        pass(&w).await;
    }
    comes_back(&w, 1).await;
    // eight go at a time, each under way for 3 seconds; the ninth leaves after them and is quick
    h[1].ways.lock().unwrap().slow = vec![3_000; 8];
    pass(&w).await;
    let left = h[1].ways.lock().unwrap().left.clone();
    assert_eq!(left.len(), 9);
    let last = in_threads(&h[1]).into_iter().find(|m| m["id"] == left[8]).unwrap();
    let written: i64 = w
        .c
        .query_one("SELECT (extract(epoch FROM at)*1000)::bigint FROM ot.org_inbox WHERE net_id=$1", &[&last["id"].as_str().unwrap()])
        .await
        .unwrap()
        .get(0);
    let off = dated(&h[1], &last) - written;
    assert!(off.abs() < 1_000, "dated {off} ms after it was written");
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_device_only_on_a_hub_that_gets_the_thread_later_still_gets_the_message() {
    let (mut w, h) = two().await;
    reach(&w, [&[1], &[2]], [false, false]);
    // the other hub is quick: both at once, each under its own id of the thread
    told(&w, "quick", "open", 1).await;
    let row = write_in(&mut w, "quick").await;
    thread_pass(&w).await;
    assert_eq!(state(&w, row).await.2, vec![leg("h1", "accepted"), leg("h2", "accepted")]);
    assert_eq!((&in_threads(&h[0])[0]["thread_ref"], &in_threads(&h[1])[0]["thread_ref"]), (&json!("95ab-quick"), &json!("2a71-quick")));
    // it fails for now: the message goes out through the hub that has the thread, and is owed to the other
    h.iter().for_each(Hub::clear);
    told(&w, "slow", "open", 1).await;
    *h[1].uploads.lock().unwrap() = vec![503];
    let row = write_in(&mut w, "slow").await;
    thread_pass(&w).await;
    assert_eq!(state(&w, row).await, ("sent".into(), Some("h1".into()), vec![leg("h1", "accepted"), leg("h2", "queued")]));
    assert_eq!((in_threads(&h[0])[0]["copy"]["intended_legs"].clone(), in_threads(&h[1]).len()), (json!(2), 0));
    thread_pass(&w).await;
    assert_eq!(state(&w, row).await.2, vec![leg("h1", "accepted"), leg("h2", "accepted")]);
    let late = in_threads(&h[1]);
    assert_eq!((late.len(), &late[0]["thread_ref"], &late[0]["id"]), (1, &json!("2a71-slow"), &in_threads(&h[0])[0]["id"]));
    // a closed thread: the message reopens it, and only then it is copied
    h.iter().for_each(Hub::clear);
    told(&w, "closed", "closed", 1).await;
    let row = write_in(&mut w, "closed").await;
    thread_pass(&w).await;
    assert_eq!(state(&w, row).await.2, vec![leg("h1", "accepted"), leg("h2", "queued")]);
    assert!(!h[1].seen.lock().unwrap().iter().any(|(p, _)| p == "/api/threads"));
    told(&w, "closed", "open", 2).await;
    thread_pass(&w).await;
    assert_eq!(state(&w, row).await.2, vec![leg("h1", "accepted"), leg("h2", "accepted")]);
    // the hub will never have it: the copy is dropped, and the message is settled with the one that has it
    h.iter().for_each(Hub::clear);
    told(&w, "never", "open", 1).await;
    *h[1].uploads.lock().unwrap() = vec![503, 422];
    let row = write_in(&mut w, "never").await;
    thread_pass(&w).await;
    assert_eq!(state(&w, row).await.2, vec![leg("h1", "accepted"), leg("h2", "queued")]);
    thread_pass(&w).await;
    pass(&w).await;
    assert_eq!(state(&w, row).await.2, vec![leg("h1", "accepted"), leg("h2", "refused")]);
    let id = in_threads(&h[0])[0]["id"].as_str().unwrap().to_string();
    assert_eq!(h[0].settled(&id).len(), 1);
    // POSITIVE CONTROL: nobody is only on the other hub, so nothing is owed there
    reach(&w, [&[1], &[]], [false, false]);
    told(&w, "alone", "open", 1).await;
    *h[1].uploads.lock().unwrap() = vec![503];
    let row = write_in(&mut w, "alone").await;
    thread_pass(&w).await;
    assert_eq!(state(&w, row).await, ("sent".into(), Some("h1".into()), vec![]));
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_closed_device_on_another_hub_gets_the_message_and_its_files() {
    let (mut w, h) = two().await;
    // the contact's PC is open on the first hub, the phone is closed and only on the second
    reach_closed(&w, [&[1], &[]], [&[], &[2]], [false, false]);
    let row = write(&w, "hello").await;
    pass(&w).await;
    assert_eq!(state(&w, row).await, ("sent".into(), Some("h1".into()), vec![leg("h1", "accepted"), leg("h2", "accepted")]));
    assert_eq!(h[0].sends()[0]["id"], h[1].sends()[0]["id"], "one message");
    // a large file goes to the hub where somebody is there first, however many are closed elsewhere
    h.iter().for_each(Hub::clear);
    reach_closed(&w, [&[1], &[]], [&[], &[2, 3, 4]], [false, false]);
    let row = write_files(&mut w, "large", &[("big.bin", BIG)]).await;
    planned(&w, row).await;
    assert_eq!(transfers::upload_one(&w.engine).await.unwrap().as_deref(), Some("h1"));
    pass(&w).await;
    assert_eq!(state(&w, row).await.0, "sent");
    assert_eq!(transfers::upload_one(&w.engine).await.unwrap().as_deref(), Some("h2"));
    pass(&w).await;
    assert_eq!(state(&w, row).await.2, vec![leg("h1", "accepted"), leg("h2", "accepted")]);
    // POSITIVE CONTROL: the phone signed out there, so one hub is enough
    h.iter().for_each(Hub::clear);
    reach(&w, [&[1], &[]], [false, false]);
    write(&w, "alone").await;
    pass(&w).await;
    assert_eq!((h[0].sends().len(), h[1].sends().len()), (1, 0));
}

// ---------------------------------------------------------------- files

/// Queue a message with files of these sizes, as `queue_row` does.
#[nolog]
async fn write_files(w: &mut World, body: &str, files: &[(&str, u64)]) -> i64 {
    let mut list = Vec::new();
    for (name, bytes) in files {
        let path = w.engine.cfg.path(&crate::util::uid("file"));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::File::create(&path).unwrap().set_len(*bytes).unwrap();
        list.push(json!({"path": path.to_string_lossy(), "name": name, "bytes": bytes}));
    }
    let row = write(w, body).await;
    let tx = w.c.transaction().await.unwrap();
    tx.execute("UPDATE ot.org_inbox SET attachments=$2 WHERE id=$1", &[&row, &json!(list)]).await.unwrap();
    transfers::plan(&tx, w.org, row, "", "", &list).await.unwrap();
    tx.commit().await.unwrap();
    row
}

/// Pass until the message's legs are written: its files are read for their hashes first.
#[nolog]
async fn planned(w: &World, row: i64) {
    for _ in 0..200 {
        pass(w).await;
        if !state(w, row).await.2.is_empty() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("no legs");
}

#[nolog]
async fn shown(w: &World, row: i64) -> Vec<(String, i64)> {
    let page = control::page(&w.engine, w.org, None, None, None).await.unwrap();
    let uid: String = w.c.query_one("SELECT uid FROM ot.org_inbox WHERE id=$1", &[&row]).await.unwrap().get(0);
    let mut all: Vec<_> = page["transfers"].as_array().unwrap().iter().filter(|t| t["message_id"] == uid).map(|t| (t["state"].as_str().unwrap().into(), t["confirmed"].as_i64().unwrap())).collect();
    all.sort();
    all
}

const BIG: u64 = 9 * 1024 * 1024;

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn small_files_go_to_every_chosen_hub_and_the_message_names_each_hubs_own() {
    let (mut w, h) = two().await;
    reach(&w, [&[1], &[2]], [false, false]);
    let row = write_files(&mut w, "two files", &[("a\\b.txt", 5), ("c.bin", 7)]).await;
    planned(&w, row).await;
    assert_eq!(shown(&w, row).await, vec![("queued".into(), 0); 2], "one entry per file, not per hub");
    assert!(h.iter().all(|h| h.sends().is_empty()), "no message before its files");
    let mut to = Vec::new();
    while let Some(hub) = transfers::upload_one(&w.engine).await.unwrap() {
        to.push(hub);
    }
    to.sort();
    assert_eq!(to, ["h1", "h1", "h2", "h2"], "both hubs before the message is sent");
    pass(&w).await;
    for hub in &h {
        let up = hub.uploaded();
        assert_eq!(up.iter().map(|u| (u["name"].as_str().unwrap(), u["bytes"].as_u64().unwrap())).collect::<Vec<_>>(), [("b.txt", 5), ("c.bin", 7)]);
        assert_eq!(hub.sends().len(), 1);
        assert_eq!(hub.sends()[0]["attachments"], json!([up[0]["id"], up[1]["id"]]));
    }
    let (a, b) = (&h[0].sends()[0], &h[1].sends()[0]);
    assert_ne!(a["attachments"], b["attachments"]);
    assert_eq!(a["copy"]["content_digest"], b["copy"]["content_digest"]);
    // the digest is of the files too
    let zeros = |n: usize| sha256(&vec![0; n]);
    let (one, two) = (zeros(5), zeros(7));
    let files = [FileDigest { name: "b.txt", bytes: 5, sha256: &one }, FileDigest { name: "c.bin", bytes: 7, sha256: &two }];
    let want = Content {
        id: a["id"].as_str().unwrap(),
        from_owner: a["copy"]["from_owner"].as_str().unwrap(),
        to_owner: OWNER,
        conversation: "main",
        sent_at: a["sent_at"].as_str().unwrap(),
        kind: a["kind"].as_str(),
        thread_id: None,
        reply_to: None,
        meta: &a["meta"],
        body_sha256: &sha256(a["body"].as_str().unwrap().as_bytes()),
        files: &files,
    };
    assert_eq!(a["copy"]["content_digest"], json!(want.digest().unwrap()));
    let (sent, _, legs) = state(&w, row).await;
    assert_eq!((sent.as_str(), legs), ("sent", vec![leg("h1", "accepted"), leg("h2", "accepted")]));
    assert_eq!(shown(&w, row).await, vec![("complete".into(), 5), ("complete".into(), 7)]);
    pass(&w).await;
    assert_eq!(w.c.query_one("SELECT count(*) FROM ot.net_leg_files", &[]).await.unwrap().get::<_, i64>(0), 0);
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_large_file_goes_to_the_hub_with_the_most_devices_first_and_to_the_next_one_when_that_is_full() {
    let (mut w, h) = two().await;
    reach(&w, [&[1], &[2, 3]], [false, false]);
    let row = write_files(&mut w, "large", &[("big.bin", BIG)]).await;
    planned(&w, row).await;
    assert_eq!(transfers::upload_one(&w.engine).await.unwrap().as_deref(), Some("h2"));
    assert_eq!(transfers::upload_one(&w.engine).await.unwrap(), None, "the other hub waits until the message is sent");
    pass(&w).await;
    assert_eq!((h[0].sends().len(), h[1].sends().len()), (0, 1));
    assert_eq!(state(&w, row).await, ("sent".into(), Some("h2".into()), vec![leg("h1", "queued"), leg("h2", "accepted")]));
    assert_eq!(shown(&w, row).await, vec![("complete".into(), BIG as i64)]);
    assert_eq!(transfers::upload_one(&w.engine).await.unwrap().as_deref(), Some("h1"));
    pass(&w).await;
    assert_eq!(h[0].sends().len(), 1);
    assert_eq!(state(&w, row).await.2, vec![leg("h1", "accepted"), leg("h2", "accepted")]);
    // the first hub's disk is full: the message goes through the other one, and nobody is told of a failure
    h.iter().for_each(Hub::clear);
    reach(&w, [&[1], &[2, 3]], [false, false]);
    *h[1].uploads.lock().unwrap() = vec![507];
    let row = write_files(&mut w, "full", &[("big.bin", BIG)]).await;
    planned(&w, row).await;
    assert_eq!(transfers::upload_one(&w.engine).await.unwrap().as_deref(), Some("h2"));
    assert_eq!(state(&w, row).await.2, vec![leg("h1", "queued"), leg("h2", "refused")]);
    assert_eq!(transfers::upload_one(&w.engine).await.unwrap().as_deref(), Some("h1"));
    pass(&w).await;
    assert_eq!((h[0].sends().len(), h[1].sends().len()), (1, 0));
    assert_eq!(state(&w, row).await, ("sent".into(), Some("h1".into()), vec![leg("h1", "accepted"), leg("h2", "refused")]));
    assert_eq!(w.c.query_one("SELECT count(*) FROM ot.net_transfer_failures", &[]).await.unwrap().get::<_, i64>(0), 0);
    // both are full: it goes on as an ordinary message, whose own upload says what is wrong
    reach(&w, [&[1], &[2, 3]], [false, false]);
    h.iter().for_each(|h| *h.uploads.lock().unwrap() = vec![507]);
    let row = write_files(&mut w, "all full", &[("s.bin", 3)]).await;
    planned(&w, row).await;
    while transfers::upload_one(&w.engine).await.unwrap().is_some() {}
    assert_eq!(state(&w, row).await.2, vec![leg("h1", "refused"), leg("h2", "refused")]);
    pass(&w).await;
    assert!(transfers::upload_one(&w.engine).await.unwrap().is_some());
    pass(&w).await;
    assert_eq!(state(&w, row).await.0, "sent");
    assert!(h.iter().flat_map(|h| h.sends()).any(|m| m["body"] == "all full" && m.get("copy").is_none()));
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_hub_too_small_for_the_files_is_left_out() {
    let (mut w, h) = two_with(1_000_000).await;
    reach(&w, [&[1, 3], &[2]], [false, false]);
    let row = write_files(&mut w, "too big for one", &[("b.bin", 2_000_000)]).await;
    pass(&w).await;
    assert_eq!(transfers::upload_one(&w.engine).await.unwrap().as_deref(), Some("h2"));
    pass(&w).await;
    assert_eq!((h[0].uploaded().len(), h[0].sends().len(), h[1].sends().len()), (0, 0, 1));
    assert_eq!(state(&w, row).await, ("sent".into(), Some("h2".into()), vec![]));
    // POSITIVE CONTROL: a file that fits goes to both
    reach(&w, [&[1, 3], &[2]], [false, false]);
    let row = write_files(&mut w, "fits", &[("b.bin", 2_000)]).await;
    planned(&w, row).await;
    assert_eq!(state(&w, row).await.2.len(), 2);
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_file_can_be_held_until_a_hub_is_asked_to_take_the_message() {
    let (mut w, h) = two().await;
    reach(&w, [&[1], &[2]], [false, false]);
    let row = write_files(&mut w, "held", &[("a.txt", 3)]).await;
    planned(&w, row).await;
    let id: String = w.c.query_one("SELECT id FROM ot.net_transfers WHERE inbox_id=$1", &[&row]).await.unwrap().get(0);
    transfers::upload_one(&w.engine).await.unwrap().unwrap();
    control::change(&w.engine, w.org, None, &id, "cancel").await.unwrap();
    assert_eq!(shown(&w, row).await, vec![("cancelled".into(), 0)]);
    assert_eq!(transfers::upload_one(&w.engine).await.unwrap(), None);
    pass(&w).await;
    assert_eq!(state(&w, row).await, ("queued".into(), None, vec![]), "held, and no copy of it is left");
    // taken up again: planned again, and sent once through each
    control::change(&w.engine, w.org, None, &id, "retry").await.unwrap();
    planned(&w, row).await;
    while transfers::upload_one(&w.engine).await.unwrap().is_some() {}
    h.iter().for_each(|h| *h.codes.lock().unwrap() = vec![503]);
    pass(&w).await;
    assert_eq!(state(&w, row).await.0, "queued");
    // a hub may have it now, although its answer was an error
    let err = control::change(&w.engine, w.org, None, &id, "cancel").await.unwrap_err();
    assert!(err.to_string().contains("already taking"), "{err}");
    w.c.execute("UPDATE ot.net_sent_legs SET next_at=now()", &[]).await.unwrap();
    pass(&w).await;
    let (sent, _, legs) = state(&w, row).await;
    assert_eq!((sent.as_str(), legs), ("sent", vec![leg("h1", "accepted"), leg("h2", "accepted")]));
}

// ---------------------------------------------------------------- one hub never holds up another

/// `n` more sent messages like `row`, each with a copy that still waits for the second hub.
#[nolog]
async fn owed_like(w: &World, row: i64, n: i32) {
    let at = w.c.query(
        "INSERT INTO ot.org_inbox (uid,org_id,dir,peer,body,state,kind,hub)
         SELECT 'waits-'||n, org_id, 'out', peer, body, 'sent', kind, 'h1' FROM ot.org_inbox, generate_series(1,$2) n WHERE id=$1 RETURNING id",
        &[&row, &n],
    )
    .await
    .unwrap();
    for r in at {
        w.c.execute(
            "INSERT INTO ot.net_sent_legs (inbox_id,org_id,hub,instance,rank,payload,owed)
             SELECT $2, org_id, hub, instance, rank, payload, owed FROM ot.net_sent_legs WHERE inbox_id=$1 AND hub='h2'",
            &[&row, &r.get::<_, i64>(0)],
        )
        .await
        .unwrap();
    }
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn copies_that_wait_for_a_hub_that_is_away_hide_no_other() {
    let (w, h) = two().await;
    reach(&w, [&[1], &[2]], [false, false]);
    goes_down(&w, 1);
    let row = write(&w, "before").await;
    pass(&w).await;
    assert_eq!(state(&w, row).await.2, vec![leg("h1", "accepted"), leg("h2", "queued")]);
    owed_like(&w, row, 120).await;
    let row = write(&w, "after").await;
    pass(&w).await;
    assert_eq!(h[0].sends().len(), 2, "the hub that is there gets the next message at once");
    assert_eq!(state(&w, row).await, ("sent".into(), Some("h1".into()), vec![leg("h1", "accepted"), leg("h2", "queued")]));
    // what the other hub is owed goes when it is back, also when it is much
    comes_back(&w, 1).await;
    pass(&w).await;
    pass(&w).await;
    assert_eq!(h[1].sends().len(), 122);
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_silent_hub_is_asked_a_few_times_and_never_holds_up_the_others() {
    let (w, h) = two().await;
    reach(&w, [&[1], &[2]], [false, false]);
    goes_down(&w, 1);
    let row = write(&w, "before").await;
    pass(&w).await;
    owed_like(&w, row, 20).await;
    comes_back(&w, 1).await;
    *h[1].codes.lock().unwrap() = vec![0; 60];
    let row = write(&w, "after").await;
    let at = std::time::Instant::now();
    pass(&w).await;
    assert!(at.elapsed().as_secs() < 15, "one short try, not one after the other: {:?}", at.elapsed());
    assert!((1..=8).contains(&h[1].sends().len()), "{}", h[1].sends().len());
    assert_eq!(state(&w, row).await.0, "sent", "the hub that answers has it");
    // the others were not tried, so they lose no time of their own
    let tried: i64 = w.c.query_one("SELECT count(*) FROM ot.net_sent_legs WHERE hub='h2' AND (tries>0 OR asked)", &[]).await.unwrap().get(0);
    assert!(tried <= 8, "{tried}");
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_message_a_hub_has_taken_is_sent_also_when_orgtree_stopped_before_saying_so() {
    let (w, h) = two().await;
    reach(&w, [&[1], &[2]], [false, false]);
    let row = write(&w, "taken").await;
    pass(&w).await;
    // stopped between the copy's "accepted" and the message's "sent"
    w.c.execute("UPDATE ot.org_inbox SET state='queued', hub=NULL WHERE id=$1", &[&row]).await.unwrap();
    let next = write(&w, "next").await;
    pass(&w).await;
    assert_eq!((state(&w, row).await.0, state(&w, row).await.1), ("sent".into(), Some("h1".into())));
    pass(&w).await;
    assert_eq!(state(&w, next).await.0, "sent", "and the conversation goes on");
    assert_eq!((h[0].sends().len(), h[1].sends().len()), (2, 2), "no hub was asked twice");
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_passing_error_while_a_session_is_opened_costs_no_device_its_copy() {
    let (w, h) = two().await;
    reach(&w, [&[1], &[2]], [false, false]);
    let health: Value = HTTP.get(format!("{}/healthz", h[1].addr)).send().await.unwrap().json().await.unwrap();
    let broken = |on: bool| {
        let (from, to) = if on { ("net_hub_keys", "net_hub_keys_away") } else { ("net_hub_keys_away", "net_hub_keys") };
        format!("ALTER TABLE ot.{from} RENAME TO {to}")
    };
    // the second hub's features are read again while the database doesn't answer
    w.c.batch_execute(&broken(true)).await.unwrap();
    payload::live::observe(&w.engine, w.org, "h2", &h[1].addr, &health, None).await;
    w.c.batch_execute(&broken(false)).await.unwrap();
    let row = write(&w, "both").await;
    pass(&w).await;
    assert_eq!(state(&w, row).await.2, vec![leg("h1", "accepted"), leg("h2", "accepted")], "its device still gets the message");
    // the first connection of all: the next poll tries again
    w.engine.net.payload.close_for_test(w.org, "h2");
    w.c.batch_execute(&broken(true)).await.unwrap();
    payload::live::observe(&w.engine, w.org, "h2", &h[1].addr, &health, None).await;
    w.c.batch_execute(&broken(false)).await.unwrap();
    assert!(payload::capture(&w.engine, &w.part, "h2", &h[1].addr).is_none());
    payload::live::open(&w.engine, &w.part, "h2", &h[1].addr).await;
    assert!(payload::capture(&w.engine, &w.part, "h2", &h[1].addr).is_some());
    // POSITIVE CONTROL: a key the remembered one doesn't vouch for ends the session, and is not tried again
    let mut other = health.clone();
    other["route_key"]["public_key"] = json!("AgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgI");
    other["route_keys"] = json!([other["route_key"]]);
    payload::live::observe(&w.engine, w.org, "h2", &h[1].addr, &other, None).await;
    assert!(payload::capture(&w.engine, &w.part, "h2", &h[1].addr).is_none());
    payload::live::open(&w.engine, &w.part, "h2", &h[1].addr).await;
    assert!(payload::capture(&w.engine, &w.part, "h2", &h[1].addr).is_none());
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_hub_without_a_session_for_long_is_owed_the_copy_for_its_device() {
    let (w, h) = two().await;
    reach(&w, [&[1], &[2]], [false, false]);
    // connected, and it doesn't say which hub it is
    w.engine.net.presence.forget(w.org, "h2");
    assert!(payload::capture(&w.engine, &w.part, "h2", &h[1].addr).is_none());
    payload::routes::long_unready(&w.engine, w.org, "h2");
    let row = write(&w, "both").await;
    pass(&w).await;
    assert_eq!(state(&w, row).await, ("sent".into(), Some("h1".into()), vec![leg("h1", "accepted"), leg("h2", "queued")]));
    comes_back(&w, 1).await;
    pass(&w).await;
    assert_eq!((h[1].sends().len(), state(&w, row).await.2), (1, vec![leg("h1", "accepted"), leg("h2", "accepted")]));
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_refusal_by_the_hub_that_is_there_keeps_what_the_other_is_owed() {
    let (w, h) = two().await;
    reach(&w, [&[1], &[2]], [false, false]);
    goes_down(&w, 1);
    *h[0].codes.lock().unwrap() = vec![422];
    let row = write(&w, "refused as a copy").await;
    pass(&w).await;
    pass(&w).await;
    assert_eq!(state(&w, row).await.0, "sent", "it doesn't wait for the hub that is down");
    let there = h[0].sends();
    assert!(there.len() == 2 && there[1].get("copy").is_none(), "{there:?}");
    comes_back(&w, 1).await;
    pass(&w).await;
    let late = h[1].sends();
    assert_eq!((late.len(), &late[0]["id"]), (1, &there[1]["id"]));
    assert_eq!(state(&w, row).await.2, vec![leg("h1", "refused"), leg("h2", "accepted")]);
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn the_next_message_of_a_conversation_starts_the_next_pass_at_once() {
    let (w, _h) = two().await;
    write(&w, "one").await;
    write(&w, "two").await;
    let started = || async { tokio::time::timeout(Duration::from_millis(50), w.engine.net.kick.notified()).await.is_ok() };
    started().await;
    pass(&w).await;
    assert!(started().await, "one more is waiting");
    pass(&w).await;
    assert!(!started().await, "nothing more is waiting");
}

// ---------------------------------------------------------------- a restart while a hub is down

/// The poller's step after each answer.
#[nolog]
async fn stored(w: &World) -> Vec<(String, String, bool)> {
    let members: Vec<_> = w.part.hubs.iter().map(|(h, _)| (w.part.clone(), h.clone())).collect();
    let sessions: Vec<_> = w.part.hubs.iter().map(|(h, a)| payload::capture(&w.engine, &w.part, h, a)).collect();
    payload::routes::save(&w.engine, &members, &sessions).await.unwrap();
    w.c.query("SELECT hub, owner, old_app FROM ot.net_contact_hubs ORDER BY hub, owner", &[]).await.unwrap().iter().map(|r| (r.get(0), r.get(1), r.get(2))).collect()
}

/// Orgtree starts again: nothing in memory, the first hub answers, the second is down.
#[nolog]
async fn restart(w: &World) {
    payload::routes::restarted(&w.engine);
    for (id, addr) in &w.part.hubs {
        w.engine.net.payload.close_for_test(w.org, id);
        w.engine.net.presence.forget(w.org, id);
        w.engine.net.status.pin().remove(&(w.org, id.clone()));
    }
    w.engine.net.rosters.pin().remove(&w.part.hubs[1].1);
    payload::routes::recall(&w.engine).await.unwrap();
    comes_back(w, 0).await;
    goes_down(w, 1);
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn after_a_restart_a_hub_that_is_down_is_still_owed_the_copy_for_its_device() {
    let (w, h) = two().await;
    payload::routes::recall(&w.engine).await.unwrap();
    reach(&w, [&[1], &[2]], [false, false]);
    let me = receiver::owner(&w.part);
    let rows = stored(&w).await;
    assert!(rows.contains(&("h2".into(), OWNER.into(), false)) && rows.contains(&("h2".into(), me, false)), "{rows:?}");
    restart(&w).await;
    // sent before the first hub has said who is there
    let first = write(&w, "queued at the restart").await;
    pass(&w).await;
    assert_eq!(state(&w, first).await, ("sent".into(), Some("h1".into()), vec![leg("h1", "accepted"), leg("h2", "queued")]));
    // the hub is back: its device gets the message, once
    let roster = w.engine.net.rosters.pin().get(&h[0].addr).cloned().unwrap();
    w.engine.net.rosters.pin().insert(h[1].addr.clone(), roster);
    comes_back(&w, 1).await;
    pass(&w).await;
    assert_eq!((h[0].sends().len(), h[1].sends().len()), (1, 1));
    assert_eq!(h[0].sends()[0]["id"], h[1].sends()[0]["id"]);
    // POSITIVE CONTROL: with nothing stored, nobody is known there
    w.c.execute("DELETE FROM ot.net_contact_hubs", &[]).await.unwrap();
    restart(&w).await;
    let row = write(&w, "nobody known").await;
    pass(&w).await;
    assert_eq!(state(&w, row).await, ("sent".into(), Some("h1".into()), vec![]));
}

/// Orgtree starts again, and no hub has said anything yet.
#[nolog]
async fn blind_restart(w: &World) {
    for (id, addr) in &w.part.hubs {
        w.engine.net.payload.close_for_test(w.org, id);
        w.engine.net.presence.forget(w.org, id);
        w.engine.net.status.pin().remove(&(w.org, id.clone()));
        w.engine.net.rosters.pin().remove(addr);
    }
    payload::routes::restarted(&w.engine);
    payload::routes::recall(&w.engine).await.unwrap();
}

/// This hub's first answer: who is registered there. `peer`: the contact is among them. The poll also asked who has
/// a device there; what the answer says of that is still to be taken, as in the poller.
#[nolog]
async fn first_answer(w: &World, i: usize, peer: bool) {
    let mut roster = vec![json!({"slug": RECIPIENT_SLUG, "picture_owner": receiver::owner(&w.part)})];
    if peer {
        roster.push(json!({"slug": PEER, "picture_owner": OWNER}));
    }
    w.engine.net.rosters.pin().insert(w.part.hubs[i].1.clone(), Arc::new(roster));
    comes_back(w, i).await;
    let (id, addr) = &w.part.hubs[i];
    let session = payload::capture(&w.engine, &w.part, id, addr);
    payload::routes::attach_poll(&w.engine, &[(w.part.clone(), id.clone())], &[session], &mut None);
}

/// The contact's desk is on the first hub, the phone on the second, and that is stored.
#[nolog]
async fn stored_on_two() -> (World, [Hub; 2]) {
    let (w, h) = two().await;
    payload::routes::recall(&w.engine).await.unwrap();
    reach(&w, [&[1], &[2]], [false, false]);
    stored(&w).await;
    (w, h)
}

const THIRD: &str = "0b0e7c1e-9a53-4d0f-8f5e-2f7f3f9f1a11";

/// A third hub of the organization.
#[nolog]
async fn third(w: &mut World) -> Hub {
    let h = hub(THIRD).await;
    w.part.hubs.push(("h3".into(), h.addr.clone()));
    w.part.registered.insert("h3".into());
    configured(w, &w.part.hubs).await;
    w.engine.net.parts.store(Arc::new(vec![w.part.clone()]));
    h
}

#[nolog]
async fn unbound(w: &World, h: &[&Hub]) {
    assert!(h.iter().all(|h| h.sends().is_empty() && in_threads(h).is_empty() && h.uploaded().is_empty()), "nothing is sent blindly");
    let n: i64 = w.c.query_one("SELECT (SELECT count(*) FROM ot.net_sent_legs)+(SELECT count(*) FROM ot.net_transfers WHERE hub<>'')", &[]).await.unwrap().get(0);
    assert_eq!(n, 0, "and nothing is bound to a hub");
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_message_right_after_a_start_waits_for_a_hub_of_its_contact_and_misses_no_device() {
    let (w, h) = stored_on_two().await;
    let address: String = w.c.query_one("SELECT address FROM ot.net_contact_hubs WHERE hub='h2' AND owner=$1", &[&OWNER]).await.unwrap().get(0);
    assert_eq!(address, PEER);
    blind_restart(&w).await;
    let row = write(&w, "at once").await;
    pass(&w).await;
    unbound(&w, &[&h[0], &h[1]]).await;
    let why: Option<String> = w.c.query_one("SELECT last_err FROM ot.org_inbox WHERE id=$1", &[&row]).await.unwrap().get(0);
    assert_eq!(why.as_deref(), Some("no mail hub can be reached now; retrying"));
    goes_down(&w, 1);
    first_answer(&w, 0, true).await;
    pass(&w).await;
    assert_eq!(state(&w, row).await, ("sent".into(), Some("h1".into()), vec![leg("h1", "accepted"), leg("h2", "queued")]));
    // the session is open and the hub's list still to come
    blind_restart(&w).await;
    goes_down(&w, 1);
    comes_back(&w, 0).await;
    let row = write(&w, "before the list").await;
    pass(&w).await;
    assert_eq!(state(&w, row).await, ("sent".into(), Some("h1".into()), vec![leg("h1", "accepted"), leg("h2", "queued")]));
    // POSITIVE CONTROL: a contact nothing is stored of is sent to as before
    w.c.batch_execute("DELETE FROM ot.net_sent_legs; DELETE FROM ot.org_inbox; DELETE FROM ot.net_contact_hubs").await.unwrap();
    h.iter().for_each(Hub::clear);
    blind_restart(&w).await;
    write(&w, "to a stranger").await;
    pass(&w).await;
    assert_eq!(h[0].sends().len() + h[1].sends().len(), 1);
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn threads_and_files_right_after_a_start_wait_as_well() {
    let (mut w, h) = stored_on_two().await;
    told(&w, "early", "open", 1).await;
    let thread = write_in(&mut w, "early").await;
    let file = write_files(&mut w, "with a file", &[("a.txt", 3)]).await;
    blind_restart(&w).await;
    thread_pass(&w).await;
    unbound(&w, &[&h[0], &h[1]]).await;
    goes_down(&w, 1);
    first_answer(&w, 0, true).await;
    thread_pass(&w).await;
    assert_eq!(state(&w, thread).await, ("sent".into(), Some("h1".into()), vec![leg("h1", "accepted"), leg("h2", "queued")]));
    planned(&w, file).await;
    assert_eq!(state(&w, file).await.2, vec![leg("h1", "queued"), leg("h2", "queued")]);
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_hub_that_answers_first_and_does_not_know_the_contact_takes_no_message_for_them() {
    let (mut w, h) = stored_on_two().await;
    let c = third(&mut w).await;
    let text = write(&w, "text").await;
    blind_restart(&w).await;
    goes_down(&w, 1);
    first_answer(&w, 2, false).await;
    pass(&w).await;
    unbound(&w, &[&h[0], &h[1], &c]).await;
    w.c.execute("UPDATE ot.org_inbox SET state='sent' WHERE id=$1", &[&text]).await.unwrap();
    let file = write_files(&mut w, "file", &[("a.txt", 3)]).await;
    pass(&w).await;
    unbound(&w, &[&h[0], &h[1], &c]).await;
    w.c.execute("UPDATE ot.org_inbox SET state='queued' WHERE id=$1", &[&text]).await.unwrap();
    first_answer(&w, 0, true).await;
    pass(&w).await;
    assert_eq!(state(&w, text).await, ("sent".into(), Some("h1".into()), vec![leg("h1", "accepted"), leg("h2", "queued")]));
    planned(&w, file).await;
    assert_eq!(state(&w, file).await.2, vec![leg("h1", "queued"), leg("h2", "queued")]);
    // the contact joined that hub meanwhile: it takes the message, and the stored ones are owed theirs
    blind_restart(&w).await;
    goes_down(&w, 0);
    goes_down(&w, 1);
    first_answer(&w, 2, true).await;
    w.c.execute("UPDATE ot.org_inbox SET state='sent' WHERE id=$1", &[&file]).await.unwrap();
    let row = write(&w, "joined").await;
    pass(&w).await;
    assert_eq!(state(&w, row).await, ("sent".into(), Some("h3".into()), vec![leg("h1", "queued"), leg("h2", "queued"), leg("h3", "accepted")]));
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_message_a_hub_refuses_because_it_does_not_know_the_contact_is_not_tied_to_it() {
    // nothing is stored of anybody
    let (mut w, h) = two().await;
    let c = third(&mut w).await;
    let hub_of = |row: i64| {
        let c = &w.c;
        async move { c.query_one("SELECT hub FROM ot.org_inbox WHERE id=$1", &[&row]).await.unwrap().get::<_, Option<String>>(0) }
    };
    blind_restart(&w).await;
    goes_down(&w, 0);
    goes_down(&w, 1);
    first_answer(&w, 2, false).await;
    *c.codes.lock().unwrap() = vec![NOBODY; 100];
    let (one, two) = (write(&w, "one").await, write(&w, "two").await);
    for _ in 0..4 {
        pass(&w).await;
    }
    assert_eq!((c.sends().len(), hub_of(one).await), (1, None), "asked once, and not tied to it");
    first_answer(&w, 0, true).await;
    pass(&w).await;
    pass(&w).await;
    for row in [one, two] {
        let (state, hub, _) = state(&w, row).await;
        assert_eq!((state.as_str(), hub.as_deref()), ("sent", Some("h1")));
    }
    assert_eq!((h[0].sends().len(), c.sends().len()), (2, 1));
    // tied already, as an earlier version leaves it
    let tied = write(&w, "tied").await;
    w.c.execute("UPDATE ot.org_inbox SET hub='h3', last_err='no org registered as x' WHERE id=$1", &[&tied]).await.unwrap();
    let next = write(&w, "behind it").await;
    for _ in 0..3 {
        pass(&w).await;
    }
    for row in [tied, next] {
        assert_eq!((state(&w, row).await.0.as_str(), hub_of(row).await.as_deref()), ("sent", Some("h1")));
    }
    assert_eq!(c.sends().len(), 2);
    // POSITIVE CONTROL: any other answer keeps the tie, because the hub may have the message
    for code in [422, 503] {
        *c.codes.lock().unwrap() = vec![code];
        let row = write(&w, "maybe there").await;
        w.c.execute("UPDATE ot.org_inbox SET hub='h3' WHERE id=$1", &[&row]).await.unwrap();
        pass(&w).await;
        assert_eq!((state(&w, row).await.0.as_str(), hub_of(row).await.as_deref()), ("queued", Some("h3")), "{code}");
        w.c.execute("DELETE FROM ot.org_inbox WHERE id=$1", &[&row]).await.unwrap();
    }
}

/// Tied to the third hub, its files uploaded there, as an earlier version leaves it.
#[nolog]
async fn tie(w: &World, row: i64) {
    w.c.execute("UPDATE ot.org_inbox SET hub='h3', last_err='no org registered as x' WHERE id=$1", &[&row]).await.unwrap();
    w.c.execute(
        "UPDATE ot.net_transfers SET hub='h3', address=$2, state='complete', result_id='old', processed=total, confirmed=total WHERE inbox_id=$1",
        &[&row, &w.part.hubs[2].1],
    )
    .await
    .unwrap();
}

/// Pass and upload until the message is sent.
#[nolog]
async fn arrives(w: &World, row: i64) {
    for _ in 0..200 {
        thread_pass(w).await;
        while transfers::upload_one(&w.engine).await.unwrap().is_some() {}
        if state(w, row).await.0 == "sent" {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let r = w.c.query_one("SELECT state, hub, last_err FROM ot.org_inbox WHERE id=$1", &[&row]).await.unwrap();
    panic!("not sent: {:?} {:?} {:?}", r.get::<_, String>(0), r.get::<_, Option<String>>(1), r.get::<_, Option<String>>(2));
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_message_with_a_file_is_not_tied_to_a_hub_that_does_not_know_the_contact() {
    // nothing is stored of anybody
    let (mut w, h) = two().await;
    let c = third(&mut w).await;
    blind_restart(&w).await;
    goes_down(&w, 0);
    goes_down(&w, 1);
    first_answer(&w, 2, false).await;
    *c.codes.lock().unwrap() = vec![NOBODY; 100];
    let row = write_files(&mut w, "with a file", &[("a.txt", 3)]).await;
    let next = write(&w, "behind it").await;
    pass(&w).await;
    assert_eq!(transfers::upload_one(&w.engine).await.unwrap().as_deref(), Some("h3"));
    for _ in 0..4 {
        pass(&w).await;
    }
    assert_eq!((c.sends().len(), c.uploaded().len(), state(&w, row).await.1), (1, 1, None), "asked once, and not tied to it");
    first_answer(&w, 0, true).await;
    arrives(&w, row).await;
    arrives(&w, next).await;
    let sent = h[0].sends();
    assert_eq!(sent.iter().map(|m| m["body"].as_str().unwrap()).collect::<Vec<_>>(), ["with a file", "behind it"]);
    assert_eq!((h[0].uploaded().len(), &sent[0]["attachments"]), (1, &json!([h[0].uploaded()[0]["id"]])), "the hub that takes it has the file");
    assert_eq!((c.sends().len(), c.uploaded().len()), (1, 1));
    // tied already, as an earlier version leaves it
    let tied = write_files(&mut w, "tied", &[("b.txt", 4)]).await;
    tie(&w, tied).await;
    let next = write(&w, "behind that").await;
    arrives(&w, tied).await;
    arrives(&w, next).await;
    assert_eq!(h[0].sends()[2]["attachments"], json!([h[0].uploaded()[1]["id"]]));
    assert_eq!((c.sends().len(), h[0].sends().len()), (2, 4));
    // the contact registers there after all: the file it has is used
    goes_down(&w, 0);
    let row = write_files(&mut w, "there after all", &[("c.txt", 5)]).await;
    tie(&w, row).await;
    pass(&w).await;
    first_answer(&w, 2, true).await;
    c.codes.lock().unwrap().clear();
    arrives(&w, row).await;
    assert_eq!((c.sends().last().unwrap()["attachments"].clone(), c.uploaded().len()), (json!(["old"]), 1));
    // POSITIVE CONTROL: any other answer keeps the tie and the file, because the hub may have the message
    first_answer(&w, 0, true).await;
    for code in [422, 503] {
        *c.codes.lock().unwrap() = vec![code];
        let row = write_files(&mut w, "maybe there", &[("d.txt", 6)]).await;
        tie(&w, row).await;
        pass(&w).await;
        let kept: String = w.c.query_one("SELECT hub||' '||state FROM ot.net_transfers WHERE inbox_id=$1", &[&row]).await.unwrap().get(0);
        assert_eq!((state(&w, row).await.1.as_deref(), kept.as_str()), (Some("h3"), "h3 complete"), "{code}");
        w.c.execute("DELETE FROM ot.org_inbox WHERE id=$1", &[&row]).await.unwrap();
    }
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_file_freed_from_the_wrong_hub_goes_to_every_hub_its_message_takes() {
    let (mut w, h) = stored_on_two().await;
    let c = third(&mut w).await;
    first_answer(&w, 2, false).await;
    *c.codes.lock().unwrap() = vec![NOBODY];
    goes_down(&w, 1);
    let row = write_files(&mut w, "for both", &[("a.txt", 3)]).await;
    tie(&w, row).await;
    planned(&w, row).await;
    arrives(&w, row).await;
    assert_eq!(state(&w, row).await, ("sent".into(), Some("h1".into()), vec![leg("h1", "accepted"), leg("h2", "queued")]));
    comes_back(&w, 1).await;
    for _ in 0..3 {
        while transfers::upload_one(&w.engine).await.unwrap().is_some() {}
        pass(&w).await;
    }
    assert_eq!(state(&w, row).await.2, vec![leg("h1", "accepted"), leg("h2", "accepted")]);
    for hub in &h {
        assert_eq!((hub.sends().len(), &hub.sends()[0]["attachments"]), (1, &json!([hub.uploaded()[0]["id"]])));
    }
    assert_eq!(h[0].sends()[0]["id"], h[1].sends()[0]["id"]);
    assert_eq!((c.sends().len(), c.uploaded().len()), (1, 0));
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_thread_message_is_not_tied_to_a_hub_that_does_not_know_the_contact() {
    let (mut w, h) = two().await;
    let c = third(&mut w).await;
    blind_restart(&w).await;
    goes_down(&w, 0);
    goes_down(&w, 1);
    first_answer(&w, 2, false).await;
    *c.codes.lock().unwrap() = vec![NOBODY; 100];
    // the hub that is away has the thread too
    told(&w, "both", "open", 1).await;
    told_by(&w, "h3", THIRD, "both", "open", 1).await;
    let (one, two) = (write_in(&mut w, "both").await, write_in(&mut w, "both").await);
    for _ in 0..4 {
        thread_pass(&w).await;
    }
    assert_eq!((in_threads(&c).len(), state(&w, one).await.1), (1, None), "asked once, and not tied to it");
    first_answer(&w, 0, true).await;
    arrives(&w, one).await;
    arrives(&w, two).await;
    let ids = |rows: Vec<tokio_postgres::Row>| rows.iter().map(|r| json!(r.get::<_, String>(0))).collect::<Vec<_>>();
    let want = ids(w.c.query("SELECT net_id FROM ot.org_inbox WHERE id=ANY($1) ORDER BY id", &[&vec![one, two]]).await.unwrap());
    let sent = in_threads(&h[0]);
    assert_eq!(sent.iter().map(|m| m["id"].clone()).collect::<Vec<_>>(), want, "once each, in order");
    assert!(sent.iter().all(|m| m["thread_ref"] == "95ab-both" && m["thread_id"] == "both"), "{sent:?}");
    // only that hub has the thread, as an earlier version leaves it: the contact's hub gets the thread first
    h[0].clear();
    c.clear();
    told_by(&w, "h3", THIRD, "there", "open", 1).await;
    let row = write_in(&mut w, "there").await;
    let list = {
        let path = w.engine.cfg.path(&crate::util::uid("file"));
        std::fs::write(&path, b"abc").unwrap();
        vec![json!({"path": path.to_string_lossy(), "name": "a.txt", "bytes": 3})]
    };
    let tx = w.c.transaction().await.unwrap();
    tx.execute("UPDATE ot.org_inbox SET attachments=$2 WHERE id=$1", &[&row, &json!(list)]).await.unwrap();
    transfers::plan(&tx, w.org, row, "", "", &list).await.unwrap();
    tx.execute("DELETE FROM ot.hub_thread_owed", &[]).await.unwrap();
    tx.commit().await.unwrap();
    tie(&w, row).await;
    arrives(&w, row).await;
    let sent = in_threads(&h[0]);
    assert_eq!((sent.len(), &sent[0]["thread_ref"], &sent[0]["attachments"]), (1, &json!("95ab-there"), &json!([h[0].uploaded()[0]["id"]])));
    assert_eq!(in_threads(&c).len(), 1);
    // the contact's hub takes no copy of the thread: the message waits, and never goes outside its thread
    h[0].clear();
    c.clear();
    told_by(&w, "h3", THIRD, "refused", "open", 1).await;
    *h[0].uploads.lock().unwrap() = vec![422; 100];
    let row = write_in(&mut w, "refused").await;
    tie(&w, row).await;
    for _ in 0..4 {
        thread_pass(&w).await;
    }
    assert_eq!((state(&w, row).await.0.as_str(), in_threads(&c).len(), in_threads(&h[0]).len(), h[0].sends().len()), ("queued", 1, 0, 0));
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn who_is_on_a_hub_is_stored_until_the_hub_says_otherwise_or_a_month_passes() {
    let (w, _h) = two().await;
    payload::routes::recall(&w.engine).await.unwrap();
    reach(&w, [&[1], &[2]], [false, true]);
    let of = |rows: Vec<(String, String, bool)>, hub: &str| rows.into_iter().filter(|(h, o, _)| h == hub && o == OWNER).map(|r| r.2).collect::<Vec<_>>();
    assert_eq!(of(stored(&w).await, "h2"), [true], "with an old app among them");
    // nothing new: nothing is written
    w.c.execute("UPDATE ot.net_contact_hubs SET seen_at=now()-interval '20 days'", &[]).await.unwrap();
    stored(&w).await;
    let old: i64 = w.c.query_one("SELECT count(*) FROM ot.net_contact_hubs WHERE seen_at<now()-interval '19 days'", &[]).await.unwrap().get(0);
    assert!(old > 0);
    // a month without being seen
    w.c.execute("UPDATE ot.net_contact_hubs SET seen_at=now()-interval '31 days' WHERE hub='h2'", &[]).await.unwrap();
    payload::routes::restarted(&w.engine);
    payload::routes::recall(&w.engine).await.unwrap();
    let left: Vec<String> = w.c.query("SELECT DISTINCT hub FROM ot.net_contact_hubs", &[]).await.unwrap().iter().map(|r| r.get(0)).collect();
    assert_eq!(left, ["h1"]);
    // a hub that is removed from the organization, or no longer says who is there
    reach(&w, [&[1], &[2]], [false, false]);
    assert_eq!(of(stored(&w).await, "h2"), [false]);
    configured(&w, &w.part.hubs[1..]).await;
    forget_removed_hub_keys(&w.c, w.org).await.unwrap();
    payload::live::observe(&w.engine, w.org, "h2", &w.part.hubs[1].1, &json!({"ok": true, "hub_id": UUIDS[1], "features": ["threads"]}), None).await;
    assert_eq!(w.c.query_one("SELECT count(*) FROM ot.net_contact_hubs", &[]).await.unwrap().get::<_, i64>(0), 0);
}

// ---------------------------------------------------------------- several organizations on one hub

const SECOND: &str = "second.fake";

/// A second organization on the first hub, and that hub's poller. Nobody has read anything of the hub yet.
#[nolog]
async fn two_orgs() -> (World, [Hub; 2], i64, CancellationToken) {
    let (w, h) = two().await;
    let org: i64 = w
        .c
        .query_one("INSERT INTO ot.orgs(uuid,slug,name,settings,net) SELECT gen_random_uuid(),'second','Second','{}',net FROM ot.orgs WHERE id=$1 RETURNING id", &[&w.org])
        .await
        .unwrap()
        .get(0);
    w.engine.orgs.insert(crate::orgs::provisional(org, "second".into(), "second".into(), "Second".into()));
    let second = Part { org_id: org, slug: "second".into(), name: "Second".into(), net_slug: SECOND.into(), secret: "second-sec".into(), ..w.part.clone() };
    w.engine.net.parts.store(Arc::new(vec![w.part.clone(), second]));
    w.engine.net.payload.close_for_test(w.org, "h1");
    w.engine.net.presence.forget(w.org, "h1");
    h[0].clear();
    (w, h, org, CancellationToken::new())
}

/// Every poll since the last look: who it was for, and who of them shows a message once.
#[nolog]
fn polls(h: &Hub) -> Vec<(Vec<String>, Vec<String>)> {
    let mut seen = h.seen.lock().unwrap();
    let polls = seen.iter().filter(|(p, _)| p == "/api/poll").map(|(_, b)| {
        let mut who: Vec<String> = b["who"].as_array().unwrap().iter().map(|v| v.as_str().unwrap().into()).collect();
        who.sort();
        (who, b["once"].as_object().map(|o| o.keys().cloned().collect()).unwrap_or_default())
    }).collect();
    seen.clear();
    polls
}

#[nolog]
fn both() -> (Vec<String>, Vec<String>) {
    let all = vec![RECIPIENT_SLUG.to_string(), SECOND.to_string()];
    (all.clone(), all)
}

#[nolog]
async fn while_it_polls(w: &World, h: &Hub, stop: &CancellationToken, secs: u64) -> Vec<(Vec<String>, Vec<String>)> {
    let task = tokio::spawn(super::poller(w.engine.clone(), h.addr.clone(), stop.clone()));
    tokio::time::sleep(Duration::from_secs(secs)).await;
    let seen = polls(h);
    assert!(!task.is_finished());
    // the caller goes on with the same poller
    drop(task);
    seen
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn every_organization_shows_a_message_once_from_its_first_poll_on() {
    let (w, h, org, stop) = two_orgs().await;
    let first = while_it_polls(&w, &h[0], &stop, 3).await;
    assert!(!first.is_empty() && first.iter().all(|p| p.0 == p.1), "after the start: {:?}", &first[..first.len().min(3)]);
    assert_eq!(first.last(), Some(&both()));
    // the connection is lost and comes back
    for o in [w.org, org] {
        set_status(&w.engine, o, "h1", false, Some("unreachable".into()));
    }
    tokio::time::sleep(Duration::from_secs(3)).await;
    let again = polls(&h[0]);
    assert!(again.len() > 3 && again.iter().all(|p| p.0 == p.1), "after it came back: {again:?}");
    assert_eq!(again.last(), Some(&both()));
    stop.cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn an_organization_whose_session_cannot_open_yet_is_left_out_and_the_others_go_on() {
    let (w, h, org, stop) = two_orgs().await;
    w.c.batch_execute(&format!(
        "CREATE FUNCTION ot.not_now() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN RAISE EXCEPTION 'not now'; END $$;
         CREATE TRIGGER not_now BEFORE INSERT ON ot.net_hub_keys FOR EACH ROW WHEN (NEW.org_id={org}) EXECUTE FUNCTION ot.not_now();"
    ))
    .await
    .unwrap();
    let one = (vec![RECIPIENT_SLUG.to_string()], vec![RECIPIENT_SLUG.to_string()]);
    let seen = while_it_polls(&w, &h[0], &stop, 4).await;
    assert!(seen.len() >= 2 && seen.iter().all(|p| *p == one), "{seen:?}");
    // an error that stays: its mail must arrive all the same
    payload::live::IMPATIENT.store(true, std::sync::atomic::Ordering::SeqCst);
    tokio::time::sleep(Duration::from_secs(3)).await;
    let seen = polls(&h[0]);
    payload::live::IMPATIENT.store(false, std::sync::atomic::Ordering::SeqCst);
    assert_eq!(seen.last(), Some(&(both().0, one.1.clone())));
    // and when it passes, both are there with their sessions
    w.c.batch_execute("DROP TRIGGER not_now ON ot.net_hub_keys").await.unwrap();
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!(polls(&h[0]).last(), Some(&both()));
    stop.cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn an_organization_whose_hub_key_is_refused_is_polled_as_before_at_once() {
    let (w, h, org, stop) = two_orgs().await;
    let id: uuid::Uuid = UUIDS[0].parse().unwrap();
    let other = json!({"1": "AgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgI"});
    w.c.execute("INSERT INTO ot.net_hub_keys (org_id,hub,instance,keys,accepted) VALUES ($1,'h1',$2,$3,'first_use')", &[&org, &id, &other]).await.unwrap();
    let seen = while_it_polls(&w, &h[0], &stop, 3).await;
    assert!(!seen.is_empty() && seen.iter().all(|p| *p == (both().0, vec![RECIPIENT_SLUG.to_string()])), "{seen:?}");
    stop.cancel();
}

/// A hub with sending through several hubs turned off: it no longer says which devices are there.
#[nolog]
fn names_none(w: &World, hub: &str) {
    w.engine.net.payload.close_for_test(w.org, hub);
    payload::routes::lost(&w.engine, w.org, hub);
}

/// What each hub's list of addresses says of the contact, a person.
#[nolog]
fn listed(w: &World, online: [bool; 2]) {
    for ((_, addr), on) in w.part.hubs.iter().zip(online) {
        let roster = json!([{"slug": PEER, "picture_owner": OWNER, "kind": "person", "online": on}, {"slug": RECIPIENT_SLUG, "picture_owner": receiver::owner(&w.part)}]);
        w.engine.net.rosters.pin().insert(addr.clone(), Arc::new(roster.as_array().unwrap().clone()));
    }
}

/// The contact writes through this hub, `ago` seconds ago.
#[nolog]
async fn hears(w: &World, hub: &str, thread: Option<&str>, ago: f64) {
    w.c.execute(
        "INSERT INTO ot.org_inbox (uid,org_id,dir,peer,body,kind,net_id,hub,hub_thread,at) VALUES ($1,$2,'in',$3,'hi','message',$1,$4,$5,now()-make_interval(secs=>$6))",
        &[&crate::util::uid("m"), &w.org, &format!("@net:{PEER}"), &hub, &thread, &ago],
    )
    .await
    .unwrap();
}

/// Sends one message: how many each hub got, and whether they were ordinary ones.
#[nolog]
async fn sent(w: &World, h: &[Hub; 2]) -> ([usize; 2], bool) {
    h.iter().for_each(Hub::clear);
    write(w, "an answer").await;
    pass(w).await;
    let plain = h.iter().flat_map(Hub::sends).all(|m| m.get("copy").is_none());
    ([h[0].sends().len(), h[1].sends().len()], plain)
}

/// The person's app chose that hub for their devices, which it can't name.
#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn an_answer_goes_back_through_the_hub_that_names_no_devices_when_they_wrote_there() {
    let (w, h) = two().await;
    reach(&w, [&[1], &[]], [false, false]);
    names_none(&w, "h2");
    listed(&w, [true, true]);
    hears(&w, "h1", None, 20.0).await;
    assert_eq!(sent(&w, &h).await.0, [1, 0], "they wrote through the hub that names their device");
    hears(&w, "h2", None, 10.0).await;
    assert_eq!(sent(&w, &h).await, ([0, 1], true));
    // our own message there says nothing of their devices
    assert_eq!(sent(&w, &h).await, ([0, 1], true), "still their latest");
    listed(&w, [true, false]);
    assert_eq!(sent(&w, &h).await.0, [1, 0], "they aren't online there");
    listed(&w, [true, true]);
    hears(&w, "h2", Some("elsewhere"), 5.0).await;
    hears(&w, "h1", None, 6.0).await;
    let row = write(&w, "ours").await;
    w.c.execute("UPDATE ot.org_inbox SET state='sent', hub='h2' WHERE id=$1", &[&row]).await.unwrap();
    assert_eq!(sent(&w, &h).await.0, [1, 0], "only their own messages count, and only this conversation's");
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn in_a_thread_only_what_they_wrote_there_brings_the_answer_back_through_that_hub() {
    let (mut w, h) = two().await;
    for name in ["there", "here"] {
        told(&w, name, "open", 1).await;
        told_by(&w, "h2", UUIDS[1], name, "open", 1).await;
    }
    reach(&w, [&[1], &[]], [false, false]);
    names_none(&w, "h2");
    listed(&w, [true, true]);
    hears(&w, "h2", Some("there"), 20.0).await;
    hears(&w, "h1", Some("here"), 20.0).await;
    // the main conversation says the opposite for each
    for (name, main, want) in [("there", "h1", [0, 1]), ("here", "h2", [1, 0])] {
        hears(&w, main, None, 1.0).await;
        h.iter().for_each(Hub::clear);
        write_in(&mut w, name).await;
        thread_pass(&w).await;
        assert_eq!([in_threads(&h[0]).len(), in_threads(&h[1]).len()], want, "{name}");
    }
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_new_thread_is_made_where_a_message_would_go() {
    let (w, _h) = two().await;
    reach(&w, [&[1], &[]], [false, false]);
    names_none(&w, "h2");
    listed(&w, [true, true]);
    let at = format!("@net:{PEER}");
    assert_eq!(threads::create_hub(&w.engine, w.org, &at).await.unwrap(), "h1");
    hears(&w, "h2", None, 1.0).await;
    assert_eq!(threads::create_hub(&w.engine, w.org, &at).await.unwrap(), "h2");
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn the_hub_that_reaches_all_their_devices_takes_the_answer_alone_wherever_they_wrote() {
    let (w, h) = two().await;
    reach(&w, [&[1], &[1, 2]], [false, false]);
    listed(&w, [true, true]);
    hears(&w, "h1", None, 1.0).await;
    assert_eq!(sent(&w, &h).await.0, [0, 1]);
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn typing_shows_on_the_hubs_a_message_would_take() {
    let (w, h) = two().await;
    for name in ["there", "here"] {
        told(&w, name, "open", 1).await;
        told_by(&w, "h2", UUIDS[1], name, "open", 1).await;
    }
    let peers = [PEER.to_string()];
    let on = async |thread: Option<&str>| -> [bool; 2] {
        let refs = json!({"h1": "95ab", "h2": "2a71"});
        let got = typing::hubs_for(&w.engine, w.org, &peers, thread.zip(refs.as_object())).await.unwrap();
        assert!(got.values().all(|to| *to == peers));
        [got.contains_key(&h[0].addr), got.contains_key(&h[1].addr)]
    };
    // CONTROL: the hub it always took before
    assert_eq!(pick_hub(&w.engine, &w.part, PEER).unwrap().0, "h1");
    // both are needed, then the second is enough
    listed(&w, [true, true]);
    reach(&w, [&[1], &[2]], [false, false]);
    assert_eq!((on(None).await, on(Some("there")).await), ([true, true], [true, true]));
    reach(&w, [&[1], &[1, 2]], [false, false]);
    assert_eq!((on(None).await, on(Some("there")).await), ([false, true], [false, true]));
    // the second names no devices: where they wrote last, for each conversation
    reach(&w, [&[1], &[]], [false, false]);
    names_none(&w, "h2");
    assert_eq!(on(None).await, [true, false]);
    hears(&w, "h2", Some("there"), 3.0).await;
    hears(&w, "h1", Some("here"), 2.0).await;
    assert_eq!((on(None).await, on(Some("there")).await, on(Some("here")).await), ([true, false], [false, true], [true, false]));
    hears(&w, "h2", None, 1.0).await;
    assert_eq!((on(None).await, on(Some("here")).await), ([false, true], [true, false]));
    // one that is down is told nothing
    goes_down(&w, 1);
    assert_eq!(on(None).await, [true, false]);
}
