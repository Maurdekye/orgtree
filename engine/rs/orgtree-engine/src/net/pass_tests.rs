//! What a network pass waits for before the mail goes out: nothing a hub answers slowly.
//! Same disposable database as `receiver_tests`.
use super::cancel_recipient_tests::{configured, setup_world, World};
use super::*;
use axum::{extract::State as Ax, http::StatusCode, response::IntoResponse, routing::any, Json, Router};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

const PEER: &str = "alex.3f9c2a";
/// How long a presence report takes to be answered (the engine waits 10 s at most).
const REPORT: Duration = Duration::from_secs(9);
/// A pass that waited for one, or for a silent hub, takes longer than this. The first pass takes some seconds
/// on a busy PC.
const WAITED: Duration = Duration::from_secs(7);

#[derive(Default)]
struct Seen {
    sends: AtomicUsize,
    registers: AtomicUsize,
    presence: AtomicUsize,
    /// presence reports being answered now, and the most there ever were
    now: AtomicUsize,
    most: AtomicUsize,
    answered: AtomicUsize,
    /// how many reports were answered when the first message came
    first: std::sync::OnceLock<usize>,
    /// answers nothing at all
    silent: AtomicBool,
}

#[nolog]
async fn answer(Ax(seen): Ax<Arc<Seen>>, uri: axum::http::Uri) -> axum::response::Response {
    if seen.silent.load(Ordering::SeqCst) {
        tokio::time::sleep(Duration::from_secs(60)).await;
    }
    match uri.path() {
        "/healthz" => Json(json!({"ok": true, "secure": false, "version": "2.12.0", "features": ["last_active", "threads", "client_kinds"]})).into_response(),
        "/api/presence" => {
            seen.presence.fetch_add(1, Ordering::SeqCst);
            let now = seen.now.fetch_add(1, Ordering::SeqCst) + 1;
            seen.most.fetch_max(now, Ordering::SeqCst);
            tokio::time::sleep(REPORT).await;
            seen.now.fetch_sub(1, Ordering::SeqCst);
            seen.answered.fetch_add(1, Ordering::SeqCst);
            Json(json!({})).into_response()
        }
        "/api/register" => {
            seen.registers.fetch_add(1, Ordering::SeqCst);
            Json(json!({"name": "late", "version": "2.12.0", "roster": []})).into_response()
        }
        "/api/send" => {
            seen.sends.fetch_add(1, Ordering::SeqCst);
            let _ = seen.first.set(seen.answered.load(Ordering::SeqCst));
            Json(json!({"id": "m", "received_at": "2026-12-22T00:00:00.000Z"})).into_response()
        }
        "/api/poll" => {
            tokio::time::sleep(Duration::from_secs(20)).await;
            Json(json!({"messages": []})).into_response()
        }
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}

#[nolog]
async fn hub() -> (String, Arc<Seen>) {
    let seen = Arc::new(Seen::default());
    let app = Router::new().fallback(any(answer)).with_state(seen.clone());
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = format!("http://{}", l.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    (addr, seen)
}

/// The organization, registered on `addr` (its hub h1) and connected; the contact is listed there.
#[nolog]
async fn world(addr: &str) -> World {
    let w = setup_world(addr).await;
    w.c.execute(
        "UPDATE ot.orgs SET net = net || $2 WHERE id = $1",
        &[&w.org, &json!({"state": {"h1": {"registered_at": now_iso(), "address": addr}}})],
    )
    .await
    .unwrap();
    w.engine.net.rosters.pin().insert(addr.to_string(), Arc::new(vec![json!({"slug": PEER})]));
    set_status(&w.engine, w.org, "h1", true, None);
    w
}

#[nolog]
async fn write(w: &World) {
    w.c.execute(
        "INSERT INTO ot.org_inbox (uid,org_id,dir,peer,body,state,kind) VALUES ($1,$2,'out',$3,'hello','queued','message')",
        &[&crate::util::uid("o"), &w.org, &format!("@net:{PEER}")],
    )
    .await
    .unwrap();
}

/// One pass, and how long it took.
#[nolog]
async fn timed(w: &World) -> Duration {
    let t = Instant::now();
    super::pass(&w.engine).await.unwrap();
    t.elapsed()
}

#[nolog]
fn end(w: &World) {
    w.engine.shutdown.cancel();
    for (_, (_, t)) in w.engine.net.pollers.pin().iter() {
        t.cancel();
    }
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_slow_presence_report_holds_up_no_mail_and_runs_once_at_a_time() {
    let (addr, seen) = hub().await;
    let w = world(&addr).await;
    write(&w).await;
    let took = timed(&w).await;
    assert_eq!(seen.sends.load(Ordering::SeqCst), 1);
    assert!(took < WAITED && seen.first.get() == Some(&0), "the message waited for the presence report: {took:?}");
    // more passes while the report is still out: mail goes on, and no second report starts beside it
    for n in 2..5 {
        write(&w).await;
        let more = timed(&w).await;
        eprintln!("the first pass took {took:?}, pass {n} {more:?}");
        assert!(more < WAITED);
        assert_eq!(seen.sends.load(Ordering::SeqCst), n);
    }
    // a change made meanwhile is still said
    for _ in 0..50 {
        if seen.presence.load(Ordering::SeqCst) > 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let before = seen.presence.load(Ordering::SeqCst);
    assert!(before > 0, "POSITIVE CONTROL: a report went out");
    w.c.execute("UPDATE ot.agents SET halt = $2 WHERE org_id = $1", &[&w.org, &json!({"by": "fixture"})]).await.unwrap();
    super::pass(&w.engine).await.unwrap();
    for _ in 0..300 {
        if seen.presence.load(Ordering::SeqCst) > before {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(seen.presence.load(Ordering::SeqCst) > before, "the change was never said");
    assert_eq!(seen.most.load(Ordering::SeqCst), 1, "two reports at once");
    end(&w);
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_silent_hub_the_organization_is_not_on_yet_holds_up_no_mail() {
    let (addr, seen) = hub().await;
    let (other, late) = hub().await;
    late.silent.store(true, Ordering::SeqCst);
    let w = world(&addr).await;
    configured(&w, &[("h1".into(), addr.clone()), ("h2".into(), other.clone())]).await;
    write(&w).await;
    let took = timed(&w).await;
    assert_eq!(seen.sends.load(Ordering::SeqCst), 1);
    assert!(took < WAITED, "the message waited for a hub it doesn't use: {took:?}");
    // once it answers, the organization registers there
    late.silent.store(false, Ordering::SeqCst);
    for _ in 0..160 {
        super::pass(&w.engine).await.unwrap();
        if connected(&w.engine, w.org, "h2") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    assert!(connected(&w.engine, w.org, "h2") && late.registers.load(Ordering::SeqCst) > 0);
    end(&w);
}
