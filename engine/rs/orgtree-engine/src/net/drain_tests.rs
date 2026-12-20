//! Outgoing plain-send drain tests (hub `received_at` + clock offset on weak-link retries).
//! Uses the isolated `orginbox_queue_fixture` database; run one at a time:
//! `cargo test -p orgtree-engine -- --ignored --test-threads=1 net::drain_tests`.
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_postgres::NoTls;

#[nolog]
fn ts(s: &str) -> chrono::DateTime<chrono::Utc> {
    chrono::DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&chrono::Utc)
}

#[nolog]
async fn spawn_send_stub(
) -> (
    String,
    Arc<Mutex<VecDeque<(u16, String)>>>,
    Arc<Mutex<Vec<(String, Value)>>>,
    tokio::task::JoinHandle<()>,
) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let scripted: Arc<Mutex<VecDeque<(u16, String)>>> = Arc::new(Mutex::new(VecDeque::new()));
    let recorded: Arc<Mutex<Vec<(String, Value)>>> = Arc::new(Mutex::new(Vec::new()));
    let (sc, rc) = (scripted.clone(), recorded.clone());
    let task = tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let (sc, rc) = (sc.clone(), rc.clone());
            tokio::spawn(async move {
                let (mut buf, mut chunk) = (Vec::new(), [0u8; 8192]);
                let (head_end, len, req_line) = loop {
                    let n = stream.read(&mut chunk).await.unwrap_or(0);
                    if n == 0 {
                        return;
                    }
                    buf.extend_from_slice(&chunk[..n]);
                    let Some(at) = buf.windows(4).position(|w| w == b"\r\n\r\n") else { continue };
                    let head = String::from_utf8_lossy(&buf[..at]);
                    let req_line = head.lines().next().unwrap_or("").to_string();
                    let len = head
                        .lines()
                        .find_map(|l| {
                            l.to_ascii_lowercase()
                                .strip_prefix("content-length:")
                                .map(|v| v.trim().parse::<usize>().unwrap_or(0))
                        })
                        .unwrap_or(0);
                    while buf.len() < at + 4 + len {
                        let m = stream.read(&mut chunk).await.unwrap_or(0);
                        if m == 0 {
                            return;
                        }
                        buf.extend_from_slice(&chunk[..m]);
                    }
                    break (at + 4, len, req_line);
                };
                let body: Value = serde_json::from_slice(&buf[head_end..head_end + len]).unwrap_or(Value::Null);
                rc.lock().unwrap().push((req_line, body));
                let (code, resp_body) = sc
                    .lock()
                    .unwrap()
                    .pop_front()
                    .unwrap_or((500, r#"{"detail":"unexpected request"}"#.into()));
                let resp = format!(
                    "HTTP/1.1 {code} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{resp_body}",
                    resp_body.len()
                );
                let _ = stream.write_all(resp.as_bytes()).await;
                let _ = stream.shutdown().await;
            });
        }
    });
    (url, scripted, recorded, task)
}

#[nolog]
async fn queue_plain(c: &tokio_postgres::Client, org: i64, uid: &str, net_id: &str, via_weak: bool) {
    c.execute(
        "INSERT INTO ot.org_inbox (uid, org_id, dir, peer, body, by_name, state, state_at, net_id, attachments, kind, via_weak)
         VALUES ($1, $2, 'out', '@net:alex.3f9c2a', 'hello', 'scout', 'queued', now(), $3, '[]'::jsonb, 'message', $4)",
        &[&uid, &org, &net_id, &via_weak],
    )
    .await
    .unwrap();
}

#[nolog]
async fn mark(c: &tokio_postgres::Client, org: i64) -> Option<chrono::DateTime<chrono::Utc>> {
    c.query_one("SELECT (net->>'last_active_at')::timestamptz FROM ot.orgs WHERE id = $1", &[&org])
        .await
        .unwrap()
        .get(0)
}

#[nolog]
async fn row_state(c: &tokio_postgres::Client, uid: &str) -> String {
    c.query_one("SELECT state FROM ot.org_inbox WHERE uid = $1", &[&uid])
        .await
        .unwrap()
        .get(0)
}

/// Retrying an already-accepted plain weak-link send (`POST /api/send`, `duplicate: true`) must stamp
/// `ot.orgs.net.last_active_at` with the hub's original `received_at` adjusted by the hub's clock offset
/// (in-memory or persisted), never the later local retry time; ambiguous/truncated 2xx receipts and
/// duplicate retries omitting `received_at` must leave `last_active_at` untouched.
#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn plain_weak_send_retry_uses_hub_received_at_adjusted_for_clock_offset() {
    let (engine, c, org) = isolated().await;
    let (hub_url, scripted, recorded, stub_task) = spawn_send_stub().await;
    let part = super::Part {
        org_id: org,
        slug: "acme".into(),
        name: "Acme".into(),
        net_slug: "acme.user.111111".into(),
        secret: "sec".into(),
        hubs: vec![("h1".into(), hub_url.clone())],
        registered: ["h1".to_string()].into_iter().collect(),
    };

    // 1. In-memory clock offset (+10m fast hub): hub reports received_at 12:10Z -> real 12:00Z.
    engine.net.clock_offsets.pin().insert(hub_url.clone(), 600_000);
    scripted.lock().unwrap().push_back((
        200,
        r#"{"id":"dup-plain-1","received_at":"2026-06-01T12:10:00.000Z","duplicate":true}"#.into(),
    ));
    queue_plain(&c, org, "m-weak-1", "dup-plain-1", true).await;
    super::drain(&engine, std::slice::from_ref(&part)).await.unwrap();

    {
        let reqs = recorded.lock().unwrap();
        assert_eq!(reqs.len(), 1, "stub must receive POST /api/send through the real DB/isolation gate");
        assert!(reqs[0].0.starts_with("POST /api/send "), "expected plain send route, got: {}", reqs[0].0);
        assert_eq!(reqs[0].1["id"], "dup-plain-1", "request body must carry the queued net_id");
    }
    assert_eq!(row_state(&c, "m-weak-1").await, "sent", "queued row must transition to sent");
    assert_eq!(
        mark(&c, org).await,
        Some(ts("2026-06-01T12:00:00.000Z")),
        "plain weak-send duplicate retry must stamp hub received_at adjusted by clock offset, not retry time"
    );

    // 2. Persisted clock-offset fallback (-5m slow hub) when in-memory cache is empty after restart:
    // hub reports received_at 12:25Z -> real 12:30Z (newer than 12:00Z).
    engine.net.clock_offsets.pin().remove(&hub_url);
    super::persist_clock_offset(&c, org, "h1", -300_000).await.unwrap();
    scripted.lock().unwrap().push_back((
        200,
        r#"{"id":"dup-plain-2","received_at":"2026-06-01T12:25:00.000Z","duplicate":true}"#.into(),
    ));
    queue_plain(&c, org, "m-weak-2", "dup-plain-2", true).await;
    super::drain(&engine, std::slice::from_ref(&part)).await.unwrap();
    assert_eq!(row_state(&c, "m-weak-2").await, "sent");
    assert_eq!(
        mark(&c, org).await,
        Some(ts("2026-06-01T12:30:00.000Z")),
        "persisted hub clock offset must adjust plain weak-send received_at when in-memory cache is empty"
    );

    // 3. Older duplicate retry (real 11:05Z < 12:30Z) must leave last_active_at at 12:30Z (never bump to now or lower).
    scripted.lock().unwrap().push_back((
        200,
        r#"{"id":"dup-plain-3","received_at":"2026-06-01T11:00:00.000Z","duplicate":true}"#.into(),
    ));
    queue_plain(&c, org, "m-weak-3", "dup-plain-3", true).await;
    super::drain(&engine, std::slice::from_ref(&part)).await.unwrap();
    assert_eq!(row_state(&c, "m-weak-3").await, "sent");
    assert_eq!(
        mark(&c, org).await,
        Some(ts("2026-06-01T12:30:00.000Z")),
        "older duplicate retry must leave last_active_at unchanged"
    );

    // 4. Duplicate retry without received_at, ambiguous receipt without duplicate:false, and truncated empty 200 body
    // must all leave last_active_at untouched.
    for (uid, net_id, body) in [
        ("m-weak-4", "dup-plain-no-ts", r#"{"id":"dup-plain-no-ts","duplicate":true}"#),
        ("m-weak-5", "ambig-plain", r#"{"id":"ambig-plain"}"#),
        ("m-weak-6", "trunc-plain", ""),
    ] {
        scripted.lock().unwrap().push_back((200, body.into()));
        queue_plain(&c, org, uid, net_id, true).await;
        super::drain(&engine, std::slice::from_ref(&part)).await.unwrap();
        assert_eq!(row_state(&c, uid).await, "sent");
        assert_eq!(
            mark(&c, org).await,
            Some(ts("2026-06-01T12:30:00.000Z")),
            "unusable receipt ({uid}) must leave last_active_at untouched"
        );
    }

    // 5. Non-weak plain send still leaves last_active_at untouched.
    scripted.lock().unwrap().push_back((200, r#"{"id":"primary-plain","duplicate":false}"#.into()));
    queue_plain(&c, org, "m-primary-1", "primary-plain", false).await;
    super::drain(&engine, std::slice::from_ref(&part)).await.unwrap();
    assert_eq!(row_state(&c, "m-primary-1").await, "sent");
    assert_eq!(
        mark(&c, org).await,
        Some(ts("2026-06-01T12:30:00.000Z")),
        "non-weak plain send must not stamp last_active_at"
    );

    // 6. Explicit fresh weak send without received_at falls back to local now; future-skewed received_at clamps to now.
    let before = chrono::Utc::now() - chrono::Duration::seconds(1);
    scripted.lock().unwrap().push_back((200, r#"{"id":"fresh-plain","duplicate":false}"#.into()));
    queue_plain(&c, org, "m-weak-7", "fresh-plain", true).await;
    super::drain(&engine, std::slice::from_ref(&part)).await.unwrap();
    let after = chrono::Utc::now() + chrono::Duration::seconds(1);
    let fresh_mark = mark(&c, org).await;
    assert!(
        fresh_mark.is_some_and(|m| m >= before && m <= after),
        "explicit fresh weak send without received_at must raise last_active_at to local now: {fresh_mark:?}"
    );

    scripted.lock().unwrap().push_back((
        200,
        r#"{"id":"future-plain","received_at":"2099-01-01T00:00:00.000Z","duplicate":false}"#.into(),
    ));
    queue_plain(&c, org, "m-weak-8", "future-plain", true).await;
    super::drain(&engine, std::slice::from_ref(&part)).await.unwrap();
    let after_future = chrono::Utc::now() + chrono::Duration::seconds(1);
    let clamped_mark = mark(&c, org).await;
    assert!(
        clamped_mark.is_some_and(|m| m >= fresh_mark.unwrap() && m <= after_future),
        "future-skewed received_at must clamp to local now: {clamped_mark:?}"
    );

    assert_eq!(recorded.lock().unwrap().len(), 9, "all 9 plain sends must hit /api/send");
    stub_task.abort();
}

#[nolog]
async fn isolated() -> (Arc<crate::engine::Engine>, tokio_postgres::Client, i64) {
    let url = std::env::var("ORGTREE_ORGINBOX_TEST_URL").expect("explicit synthetic fixture URL");
    let cfg: tokio_postgres::Config = url.parse().unwrap();
    assert_eq!(cfg.get_dbname(), Some("orginbox_queue_fixture"));
    assert_eq!(cfg.get_user(), Some("orginbox_queue_fixture"));
    let (mut c, connection) = cfg.connect(NoTls).await.unwrap();
    tokio::spawn(async move {
        let _ = connection.await;
    });
    c.batch_execute("DROP SCHEMA IF EXISTS ot CASCADE; DROP TABLE IF EXISTS public.ot_migrations")
        .await
        .unwrap();
    crate::migrate::run(&mut c, &|_| {}).await.unwrap();

    let org: i64 = c
        .query_one(
            "INSERT INTO ot.orgs(uuid,slug,name,settings) VALUES(gen_random_uuid(),'acme','Acme','{}') RETURNING id",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    let mut engine = crate::engine::Engine::for_tests(std::path::PathBuf::from(
        std::env::var("ORGTREE_ORGINBOX_TEST_ROOT").expect("owned engine root"),
    ));
    let mgr = deadpool_postgres::Manager::from_config(
        cfg,
        NoTls,
        deadpool_postgres::ManagerConfig { recycling_method: deadpool_postgres::RecyclingMethod::Fast },
    );
    Arc::get_mut(&mut engine).unwrap().db = deadpool_postgres::Pool::builder(mgr)
        .max_size(4)
        .runtime(deadpool_postgres::Runtime::Tokio1)
        .build()
        .unwrap();
    engine
        .orgs
        .insert(crate::orgs::provisional(org, "acme".into(), "acme".into(), "Acme".into()));

    (engine, c, org)
}

/// The org is connected to both hubs. The recipient can use only the second
/// on this device. A different device could still acknowledge the first.
#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn replies_take_the_incoming_hub_when_both_rosters_list_the_contact() {
    let (engine, c, org) = isolated().await;
    let (private, a, a_log, a_task) = spawn_send_stub().await;
    let (public, b, b_log, b_task) = spawn_send_stub().await;
    for stub in [&a, &b] {
        for _ in 0..12 {
            stub.lock().unwrap().push_back((200, "{}".into()));
        }
    }
    let roster = &["alex.3f9c2a"][..];
    super::fixture_hubs(&engine, org, "acme.user.111111", &[
        ("first",&private,Some("2.11.0"),roster),
        ("second",&public,Some("2.11.0"),roster),
    ]);
    let parts = engine.net.parts.load_full();
    let incoming = async |mid: &str, hub: &str, thread: Option<&str>| {
        c.execute("INSERT INTO ot.org_inbox(uid,org_id,dir,peer,body,net_id,hub,hub_thread)
                   VALUES($1,$2,'in','@net:alex.3f9c2a','question',$1,$3,$4)",
            &[&mid,&org,&hub,&thread]).await.unwrap();
    };
    let send = async |id: &str, reply: Option<&str>, refs: Option<Value>, pin: Option<&str>| {
        queue_plain(&c,org,id,id,false).await;
        let quote = reply.map(|net| serde_json::json!({"net_id":net,"gist":"question"}));
        let name = refs.as_ref().map(|_| "test-thread");
        c.execute("UPDATE ot.org_inbox SET reply_to=$2,hub_thread=$3,thread_refs=$4,hub=$5 WHERE uid=$1",
            &[&id,&quote,&name,&refs,&pin]).await.unwrap();
        super::drain(&engine, &parts).await.unwrap();
        assert_eq!(row_state(&c,id).await,"sent","{id}");
    };
    let both = serde_json::json!({"first":"11","second":"22"});
    incoming("mobile","second",None).await;
    send("reply",Some("mobile"),None,None).await;
    send("named",None,Some(both.clone()),None).await;
    send("private-only",None,Some(serde_json::json!({"first":"11"})),None).await;
    incoming("desktop","first",None).await;
    send("older-reply",Some("mobile"),None,None).await;
    send("no-quote",None,None,None).await;
    send("unknown-quote",Some("unknown"),None,None).await;
    send("pinned",Some("mobile"),None,Some("first")).await;
    incoming("thread-mobile","second",Some("test-thread")).await;
    send("thread-reply",Some("thread-mobile"),Some(both),None).await;
    engine.net.status.pin().remove(&(org,"second".into()));
    send("disconnected",Some("mobile"),None,None).await;
    // A device checking only the public hub cannot see the private-only
    // post. A different device reporting that exact id still advances the
    // account receipt, without advancing a different, public reply.
    assert_eq!(row_state(&c,"private-only").await,"sent");
    super::apply_receipts(&engine,&[org],&[
        serde_json::json!({"id":"private-only","state":"delivered"}),
        serde_json::json!({"id":"reply","state":"fetched"}),
    ]).await.unwrap();
    assert_eq!(row_state(&c,"private-only").await,"delivered");
    assert_eq!(row_state(&c,"reply").await,"sent");
    a_task.abort();
    b_task.abort();
    let ids = |rows: &[(String,Value)]| rows.iter().map(|(_,v)| v["id"].as_str().unwrap().to_owned()).collect::<Vec<_>>();
    let local = a_log.lock().unwrap();
    let remote = b_log.lock().unwrap();
    assert_eq!((ids(&local),ids(&remote)),(
        ["private-only","no-quote","unknown-quote","pinned","disconnected"].map(String::from).to_vec(),
        ["reply","named","older-reply","thread-reply"].map(String::from).to_vec()));
    assert!(remote[0].0.starts_with("POST /api/send "));
    assert_eq!(remote[0].1["reply_to"],"mobile");
    assert!(remote[1].0.starts_with("POST /api/threads/send "));
    assert_eq!(remote[1].1["thread_ref"],"22");
    assert_eq!(local[0].1["thread_ref"],"11");
}
