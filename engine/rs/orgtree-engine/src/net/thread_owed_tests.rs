//! One thread on several hubs, against small hubs that keep threads as a mail
//! hub does. Same disposable database as `receiver_tests`.
use super::cancel_recipient_tests::{configured, setup_world, World, RECIPIENT_SLUG};
use super::*;
use axum::{extract::State as Ax, http::StatusCode, response::IntoResponse, routing::any, Json, Router};
use std::collections::HashMap;
use std::sync::Mutex as StdMutex;

const PEER: &str = "alex.3f9c2a";
const AT: &str = "@net:alex.3f9c2a";
const OWNER: &str = "aa11aa11aa11aa11aa11aa11aa11aa11aa11aa11aa11aa11aa11aa11aa11aa11";
const OTHER: &str = "bb11aa11aa11aa11aa11aa11aa11aa11aa11aa11aa11aa11aa11aa11aa11aa11";

struct Kept {
    id: &'static str,
    features: Vec<&'static str>,
    /// name → the thread object as the organization is shown it
    threads: HashMap<String, Value>,
    /// (path, op or state) of every call
    asked: Vec<(String, String)>,
    /// answer the next calls with this instead
    codes: Vec<u16>,
}
type Hub = Arc<StdMutex<Kept>>;

#[nolog]
fn stamp_now() -> String {
    chrono::Utc::now().format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()
}

#[nolog]
async fn answer(Ax(hub): Ax<Hub>, uri: axum::http::Uri, body: axum::body::Bytes) -> axum::response::Response {
    let mut h = hub.lock().unwrap();
    if uri.path() == "/healthz" {
        return Json(json!({"ok": true, "secure": false, "hub_id": h.id, "version": "2.12.0", "features": h.features})).into_response();
    }
    let v: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    let word = v["op"].as_str().or(v["state"].as_str()).unwrap_or_default().to_string();
    h.asked.push((uri.path().to_string(), word));
    if !h.codes.is_empty() {
        let code = h.codes.remove(0);
        return (StatusCode::from_u16(code).unwrap(), Json(json!({"detail": "said no"}))).into_response();
    }
    let name = v["thread"].as_str().unwrap_or_default().to_string();
    match uri.path() {
        "/api/threads" => match h.threads.get(&name) {
            Some(t) if t["op"] == v["op"] => Json(json!({"thread": t, "created": true, "duplicate": true})).into_response(),
            Some(t) => (StatusCode::CONFLICT, Json(json!({"detail": "exists", "thread": t}))).into_response(),
            None => {
                let now = stamp_now();
                let t = json!({"id": format!("{}-{name}", h.id), "with": PEER, "peer_owner": OWNER, "thread": name, "state": "open", "rev": 1, "op": v["op"],
                    "created_by": RECIPIENT_SLUG, "created_at": now, "state_by": RECIPIENT_SLUG, "state_at": now});
                h.threads.insert(name, t.clone());
                Json(json!({"thread": t, "created": true})).into_response()
            }
        },
        "/api/threads/state" => {
            let Some(t) = h.threads.get_mut(&name).filter(|t| t["id"] == v["thread_ref"]) else {
                return (StatusCode::UNPROCESSABLE_ENTITY, Json(json!({"detail": "none", "unknown_thread": name}))).into_response();
            };
            if t["state"] != v["state"] {
                if v["if_rev"].as_i64().is_some_and(|r| Some(r) != t["rev"].as_i64()) {
                    return (StatusCode::CONFLICT, Json(json!({"detail": "stale", "thread": t}))).into_response();
                }
                turn(t, v["state"].as_str().unwrap(), RECIPIENT_SLUG);
            }
            Json(json!({"thread": t})).into_response()
        }
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}

#[nolog]
fn turn(t: &mut Value, state: &str, by: &str) {
    t["state"] = json!(state);
    t["rev"] = json!(t["rev"].as_i64().unwrap() + 1);
    t["state_by"] = json!(by);
    t["state_at"] = json!(stamp_now());
}

struct Net {
    w: World,
    hubs: Vec<Hub>,
}

#[nolog]
async fn net(n: usize) -> Net {
    const IDS: [&str; 4] = ["95ab826a-1406-46a2-b5be-dfb138ae3d98", "2a7169e3-4577-4c22-b259-ce157f130718", "3a7169e3-4577-4c22-b259-ce157f130718", "4a7169e3-4577-4c22-b259-ce157f130718"];
    let (mut hubs, mut addrs) = (Vec::new(), Vec::new());
    for id in &IDS[..n] {
        let hub: Hub = Arc::new(StdMutex::new(Kept { id, features: vec!["threads", "message_copies_v1"], threads: HashMap::new(), asked: Vec::new(), codes: Vec::new() }));
        let app = Router::new().fallback(any(answer)).with_state(hub.clone());
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        addrs.push(format!("http://{}", l.local_addr().unwrap()));
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        hubs.push(hub);
    }
    let mut w = setup_world(&addrs[0]).await;
    for (i, a) in addrs.iter().enumerate() {
        let id = format!("h{}", i + 1);
        if i > 0 {
            w.part.hubs.push((id.clone(), a.clone()));
            w.part.registered.insert(id.clone());
        }
        w.engine.net.rosters.pin().insert(a.clone(), Arc::new(vec![json!({"slug": PEER, "picture_owner": OWNER})]));
        set_status(&w.engine, w.org, &id, true, None);
    }
    configured(&w, &w.part.hubs).await;
    w.engine.net.parts.store(Arc::new(vec![w.part.clone()]));
    Net { w, hubs }
}

#[nolog]
impl Net {
    fn up(&self, hub: usize, on: bool) {
        set_status(&self.w.engine, self.w.org, &format!("h{}", hub + 1), on, None);
    }
    /// Make the thread on the first hub, as the thread tool does.
    async fn thread(&self, name: &str) {
        let made = threads::create(&self.w.engine, self.w.org, AT, name, "h1", "first", false, None).await.unwrap();
        assert!(matches!(made, threads::Created::Made(_)));
        thread_owed::made(&self.w.engine, self.w.org, AT, name, "h1").await;
    }
    /// One pass, with every retry due.
    async fn pass(&self) {
        self.w.c.execute("UPDATE ot.hub_thread_owed SET next_at = now()", &[]).await.unwrap();
        thread_owed::drain(&self.w.engine, std::slice::from_ref(&self.w.part)).await;
    }
    fn state(&self, hub: usize, name: &str) -> Option<String> {
        self.hubs[hub].lock().unwrap().threads.get(name).map(|t| t["state"].as_str().unwrap().to_string())
    }
    fn calls(&self, hub: usize) -> usize {
        self.hubs[hub].lock().unwrap().asked.len()
    }
    /// What is still owed: hub and kind.
    async fn owed(&self) -> Vec<(String, String)> {
        self.w.c.query("SELECT hub, kind FROM ot.hub_thread_owed ORDER BY hub, kind", &[]).await.unwrap().iter().map(|r| (r.get(0), r.get(1))).collect()
    }
    /// The hub's news reaches the organization.
    async fn hears(&self, hub: usize, name: &str) {
        let t = threads::parse(&self.hubs[hub].lock().unwrap().threads[name]).unwrap();
        hub_threads_news(&self.w, &format!("h{}", hub + 1), t).await;
    }
    async fn close(&self, name: &str) -> Result<Vec<String>> {
        threads::set_state(&self.w.engine, self.w.org, AT, name, false).await
    }
}

#[nolog]
async fn hub_threads_news(w: &World, hub: &str, t: threads::HubThread) {
    use crate::domain::hub_threads::{hear_news, News};
    hear_news(&w.engine, w.org, hub, RECIPIENT_SLUG, &[News::Is(t)], None).await.unwrap();
}

#[nolog]
fn owes(hub: &str, kind: &str) -> (String, String) {
    (hub.into(), kind.into())
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_new_thread_goes_on_every_multi_hub_hub_that_lists_the_same_contact() {
    let n = net(4).await;
    // the third hub has no multi-hub delivery, and on the fourth the address is somebody else's
    n.hubs[2].lock().unwrap().features = vec!["threads"];
    n.w.engine.net.rosters.pin().insert(n.w.part.hubs[3].1.clone(), Arc::new(vec![json!({"slug": PEER, "picture_owner": OTHER})]));
    n.thread("plans").await;
    n.pass().await;
    assert_eq!(n.state(1, "plans").as_deref(), Some("open"));
    assert_eq!((n.calls(2), n.calls(3)), (0, 0), "no thread is offered there");
    assert!(n.owed().await.is_empty());
    // one thread, held by two hubs: mail written now can take both
    let r = n.w.c.query("SELECT hub, thread_of FROM ot.hub_threads ORDER BY hub", &[]).await.unwrap();
    assert_eq!(r.iter().map(|r| r.get::<_, String>(0)).collect::<Vec<_>>(), ["h1", "h2"]);
    assert_eq!(r[0].get::<_, String>(1), r[1].get::<_, String>(1));
    // nothing is asked again, and a copy its hub removed is not made again
    let gone = {
        let mut h = n.hubs[1].lock().unwrap();
        crate::domain::hub_threads::News::Gone { id: h.threads.remove("plans").unwrap()["id"].as_str().unwrap().into(), with: PEER.into(), thread: "plans".into() }
    };
    crate::domain::hub_threads::hear_news(&n.w.engine, n.w.org, "h2", RECIPIENT_SLUG, &[gone], None).await.unwrap();
    let before = n.calls(1);
    n.pass().await;
    assert_eq!((n.calls(1), n.state(1, "plans")), (before, None));
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_hub_that_was_down_gets_the_thread_later_under_one_operation() {
    let n = net(2).await;
    n.up(1, false);
    n.thread("late").await;
    n.pass().await;
    assert_eq!((n.calls(1), n.owed().await), (0, vec![owes("h2", "make")]));
    // back, but failing once: the same operation again
    n.up(1, true);
    n.hubs[1].lock().unwrap().codes = vec![503];
    n.pass().await;
    assert_eq!(n.owed().await, vec![owes("h2", "make")]);
    n.pass().await;
    assert_eq!(n.state(1, "late").as_deref(), Some("open"));
    let ops: Vec<String> = n.hubs[1].lock().unwrap().asked.iter().map(|a| a.1.clone()).collect();
    assert!(ops.len() == 2 && ops[0] == ops[1], "{ops:?}");
    assert!(n.owed().await.is_empty());
    // a hub that says no is asked again after a day, and no message waits for it
    n.up(1, false);
    n.thread("full").await;
    n.up(1, true);
    n.hubs[1].lock().unwrap().codes = vec![422];
    n.pass().await;
    assert_eq!((n.state(1, "full"), n.owed().await), (None, vec![owes("h2", "make")]));
    assert!(thread_owed::coming(&n.w.engine, n.w.org, AT, "full").await.unwrap().is_empty());
    let day: bool = n.w.c.query_one("SELECT refused AND next_at > now() + interval '23 hours' FROM ot.hub_thread_owed WHERE name = 'full'", &[]).await.unwrap().get(0);
    assert!(day);
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_closed_thread_is_copied_only_once_it_is_open_again() {
    let n = net(2).await;
    n.up(1, false);
    n.thread("quiet").await;
    assert_eq!(n.close("quiet").await.unwrap(), Vec::<String>::new());
    n.up(1, true);
    n.pass().await;
    assert_eq!((n.calls(1), n.owed().await), (0, vec![owes("h2", "make")]));
    turn(n.hubs[0].lock().unwrap().threads.get_mut("quiet").unwrap(), "open", PEER);
    n.hears(0, "quiet").await;
    n.pass().await;
    assert_eq!(n.state(1, "quiet").as_deref(), Some("open"));
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_close_reaches_a_hub_that_was_down_unless_the_thread_was_reopened() {
    let n = net(2).await;
    for name in ["done", "again"] {
        n.thread(name).await;
    }
    n.pass().await;
    // the second hub answers nothing useful while both are closed
    n.hubs[1].lock().unwrap().codes = vec![503, 503];
    for name in ["done", "again"] {
        assert_eq!(n.close(name).await.unwrap().len(), 1, "the hub that follows later is named");
        assert_eq!((n.state(0, name).as_deref(), n.state(1, name).as_deref()), (Some("closed"), Some("open")));
    }
    assert_eq!(n.owed().await, vec![owes("h2", "state"), owes("h2", "state")]);
    // the contact writes in one of them: open again, and the old close is dropped
    turn(n.hubs[0].lock().unwrap().threads.get_mut("again").unwrap(), "open", PEER);
    n.hears(0, "again").await;
    n.pass().await;
    assert_eq!((n.state(1, "done").as_deref(), n.state(1, "again").as_deref()), (Some("closed"), Some("open")));
    assert!(n.owed().await.is_empty());
    let open: Vec<(String, bool)> = {
        let c = n.w.engine.db.get().await.unwrap();
        crate::domain::hub_threads::list(&**c, n.w.org, None).await.unwrap().into_iter().map(|v| (v.name, v.open)).collect()
    };
    assert!(open.contains(&("done".into(), false)) && open.contains(&("again".into(), true)), "{open:?}");
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_close_no_hub_took_is_refused_and_nothing_is_kept() {
    let n = net(2).await;
    n.thread("busy").await;
    n.pass().await;
    for h in &n.hubs {
        h.lock().unwrap().codes = vec![503];
    }
    assert!(n.close("busy").await.unwrap_err().to_string().contains("was not closed"));
    assert!(n.owed().await.is_empty());
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_hub_removed_from_the_organization_is_owed_nothing() {
    let mut n = net(3).await;
    for name in ["was-closed", "is-closed"] {
        n.thread(name).await;
    }
    n.pass().await;
    n.hubs[1].lock().unwrap().codes = vec![503];
    assert_eq!(n.close("was-closed").await.unwrap().len(), 1);
    n.hubs[2].lock().unwrap().codes = vec![503; 9];
    n.thread("new").await;
    n.pass().await;
    assert_eq!(n.owed().await, vec![owes("h3", "make")], "the close arrived; the new thread is still to be made on the third");
    n.up(1, false);
    n.up(2, false);
    n.w.part.registered = ["h1".to_string()].into();
    n.w.engine.net.parts.store(Arc::new(vec![n.w.part.clone()]));
    // POSITIVE CONTROL: only switched off or not connected, a hub is still owed
    assert_eq!(n.close("new").await.unwrap().len(), 1);
    assert_eq!(n.owed().await, vec![owes("h2", "state"), owes("h3", "make")]);
    // both are removed
    n.w.part.hubs.truncate(1);
    configured(&n.w, &n.w.part.hubs).await;
    n.w.engine.net.parts.store(Arc::new(vec![n.w.part.clone()]));
    n.pass().await;
    assert!(n.owed().await.is_empty());
    assert!(n.close("is-closed").await.unwrap().is_empty(), "nobody is told that a removed hub follows later");
    assert!(n.owed().await.is_empty());
}

// ---------------------------------------------------------------- a thread from before, on one hub

#[nolog]
impl Net {
    /// The contact's thread on hub `i` alone, made long ago.
    async fn old(&self, i: usize, name: &str) {
        let id = self.hubs[i].lock().unwrap().id;
        let t = json!({"id": format!("{id}-{name}"), "with": PEER, "peer_owner": OWNER, "thread": name, "state": "open", "rev": 1, "op": "theirs",
            "created_by": PEER, "created_at": "2026-12-01T00:00:00.000Z", "state_by": PEER, "state_at": "2026-12-01T00:00:00.000Z"});
        self.hubs[i].lock().unwrap().threads.insert(name.into(), t);
        self.hears(i, name).await;
        // the mailbox's agent holds it
        self.w.c.execute(
            "INSERT INTO ot.hub_thread_links (org_id, peer, name, node_id, role, granted_by, pending) VALUES ($1, $2, $3, $4, 'primary', 'user', false)",
            &[&self.w.org, &AT, &name, &self.w.front],
        )
        .await
        .unwrap();
    }
    /// The mailbox's agent writes in the thread, as its message tool does. Returns the row.
    async fn writes(&self, name: &str) -> i64 {
        use crate::domain::{hub_threads, mail};
        let e = &self.w.engine;
        let mut out = mail::Outgoing::new(mail::From::Agent { id: self.w.front, name: "front".into(), generation: 1 }, AT, "hello");
        out.thread = Some(name.into());
        let at = hub_threads::thread_of_send(e, self.w.org, &out, &format!("net:{PEER}")).await.unwrap().unwrap();
        let plan = hub_threads::plan_send(e, self.w.org, (self.w.front, "front"), &at, None, false).await.unwrap();
        let (uid, _, _) = queue_row(e, self.w.org, PEER, "hello", "front", Some((self.w.front, 1)), "message", &[], None, &[], &[], None, false, Some(&plan)).await.unwrap();
        self.w.c.query_one("SELECT id FROM ot.org_inbox WHERE uid = $1", &[&uid]).await.unwrap().get(0)
    }
    async fn refs(&self, row: i64) -> Value {
        self.w.c.query_one("SELECT thread_refs FROM ot.org_inbox WHERE id = $1", &[&row]).await.unwrap().get(0)
    }
    async fn gone(&self, hub: usize, name: &str) {
        use crate::domain::hub_threads::{hear_news, News};
        let t = self.hubs[hub].lock().unwrap().threads.remove(name).unwrap();
        let news = News::Gone { id: t["id"].as_str().unwrap().into(), with: PEER.into(), thread: name.into() };
        hear_news(&self.w.engine, self.w.org, &format!("h{}", hub + 1), RECIPIENT_SLUG, &[news], None).await.unwrap();
    }
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_thread_from_before_goes_on_the_other_hubs_when_somebody_writes_in_it() {
    let n = net(3).await;
    n.hubs[2].lock().unwrap().features = vec!["threads"];
    n.old(0, "plans").await;
    n.pass().await;
    assert_eq!((n.calls(1), n.calls(2)), (0, 0), "nobody wrote in it");
    let row = n.writes("plans").await;
    assert_eq!(n.owed().await, vec![owes("h2", "make"), owes("h3", "make")]);
    n.pass().await;
    assert_eq!(n.state(1, "plans").as_deref(), Some("open"));
    assert_eq!((n.calls(2), n.owed().await), (0, vec![]), "not on a hub without multi-hub");
    // the waiting message can take the new hub at once
    let refs = n.refs(row).await;
    assert_eq!(refs.as_object().unwrap().keys().collect::<Vec<_>>(), ["h1", "h2"]);
    // one thread, made by who made it
    let c = n.w.engine.db.get().await.unwrap();
    let seen = crate::domain::hub_threads::list(&**c, n.w.org, None).await.unwrap();
    assert_eq!((seen.len(), seen[0].created_by.as_deref(), &seen[0].hubs), (1, Some(PEER), &vec!["h1".to_string(), "h2".into()]));
    let of: i64 = c.query_one("SELECT count(DISTINCT thread_of) FROM ot.hub_threads WHERE name = 'plans'", &[]).await.unwrap().get(0);
    assert_eq!(of, 1);
    let asked = n.calls(1);
    n.writes("plans").await;
    n.pass().await;
    assert_eq!(n.calls(1), asked, "it is there: nothing is asked again");
    // the hub drops its copy, as its cleanup does with a closed one: the next message brings it back
    n.gone(1, "plans").await;
    n.pass().await;
    assert!(n.state(1, "plans").is_none());
    n.writes("plans").await;
    n.pass().await;
    assert_eq!(n.state(1, "plans").as_deref(), Some("open"));
    // the contact's app put it there first: still one thread
    n.old(0, "both").await;
    n.writes("both").await;
    let theirs = json!({"id": "x-both", "with": PEER, "peer_owner": OWNER, "thread": "both", "state": "open", "rev": 1, "op": "other", "created_by": PEER, "created_at": stamp_now(), "state_by": PEER, "state_at": stamp_now()});
    n.hubs[1].lock().unwrap().threads.insert("both".into(), theirs);
    n.pass().await;
    assert!(n.owed().await.is_empty());
    let r = c.query_one("SELECT count(*), count(DISTINCT thread_of) FROM ot.hub_threads WHERE name = 'both'", &[]).await.unwrap();
    assert_eq!((r.get::<_, i64>(0), r.get::<_, i64>(1)), (2, 1));
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_hub_that_cannot_have_an_older_thread_is_left_alone() {
    let n = net(2).await;
    // a final no is not asked for with every message
    n.old(0, "full").await;
    n.hubs[1].lock().unwrap().codes = vec![422, 422];
    for _ in 0..3 {
        n.writes("full").await;
        thread_owed::drain(&n.w.engine, std::slice::from_ref(&n.w.part)).await;
    }
    assert_eq!(n.calls(1), 1);
    assert!(thread_owed::coming(&n.w.engine, n.w.org, AT, "full").await.unwrap().is_empty(), "and no message waits for it");
    // too many at once: later
    n.hubs[1].lock().unwrap().codes = vec![429];
    n.old(0, "busy").await;
    n.writes("busy").await;
    thread_owed::drain(&n.w.engine, std::slice::from_ref(&n.w.part)).await;
    assert_eq!(thread_owed::coming(&n.w.engine, n.w.org, AT, "busy").await.unwrap(), ["h2"]);
    n.w.c.execute("UPDATE ot.hub_thread_owed SET next_at = now() WHERE name = 'busy'", &[]).await.unwrap();
    thread_owed::drain(&n.w.engine, std::slice::from_ref(&n.w.part)).await;
    assert_eq!(n.state(1, "busy").as_deref(), Some("open"));
    // the address belongs to somebody else there
    n.old(0, "stranger").await;
    let addr = n.w.part.hubs[1].1.clone();
    n.w.engine.net.rosters.pin().insert(addr, Arc::new(vec![json!({"slug": PEER, "picture_owner": OTHER})]));
    n.writes("stranger").await;
    n.pass().await;
    assert!(n.state(1, "stranger").is_none());
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn threads_that_wait_for_a_hub_that_is_away_hide_no_other() {
    let n = net(3).await;
    n.up(1, false);
    n.w.c.execute(
        "INSERT INTO ot.hub_thread_owed (org_id, hub, peer, name, kind, thread_of, decided_at)
         SELECT $1, 'h2', $2, 'waits-'||i, 'make', 'x', now() - interval '1 day' FROM generate_series(1,120) i",
        &[&n.w.org, &AT],
    )
    .await
    .unwrap();
    n.thread("now").await;
    n.pass().await;
    assert_eq!(n.state(2, "now").as_deref(), Some("open"), "the hub that is there gets the thread at once");
    assert!(n.state(1, "now").is_none());
}
