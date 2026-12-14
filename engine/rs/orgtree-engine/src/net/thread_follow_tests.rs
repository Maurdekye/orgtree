//! Orgtree automatic thread-follow tests when a contact switches pinned hubs
//! (docket threads-switching-a-thread-s-pinned-hub-moves-th, user 2026-12-08):
//!  1. Outage follow + queued reply rescue (`thread_refs` expansion) + attachment transfer re-target
//!     + recent-inbound hub preference surviving Hub A reconnect;
//!  2. `thread_of` conversation identity preserving replies to pre-cutover Hub A messages after Hub A
//!     removes the thread while Hub B holds it, and blocking dissolved-thread revival;
//!  3. Multi-hub Close convergence by clock-offset-normalized `state_at`.
//!
//! Uses the isolated `orginbox_queue_fixture` database; run one at a time:
//! `cargo test -p orgtree-engine -- --ignored --test-threads=1 net::threads::follow_tests`.
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex};

use chrono::{DateTime, Utc};
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_postgres::NoTls;

use crate::domain::{hub_threads, mail, orginbox};
use crate::net::{self, transfers, Part};
use super::HubThread;

const WITH: &str = "alex.3f9c2a";
const PEER: &str = "@net:alex.3f9c2a";
const OURS: &str = "acme.user.111111";

#[nolog]
fn ts(s: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
}

#[nolog]
fn make_thread(id: &str, name: &str, open: bool, rev: i64, state_at: &str) -> HubThread {
    HubThread {
        id: id.into(),
        with: WITH.into(),
        thread: name.into(),
        open,
        rev,
        created_by: Some(WITH.into()),
        created_at: Some(ts("2026-12-08T18:00:00.000Z")),
        state_by: Some(WITH.into()),
        state_at: Some(ts(state_at)),
        active_at: None,
        peer_owner: Some("0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef".into()),
        picture: None,
    }
}

#[nolog]
async fn spawn_hub_stub(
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
                    .unwrap_or((200, r#"{"id":"ok","received_at":"2026-12-08T21:10:00.000Z"}"#.into()));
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
async fn setup_fixture() -> (tokio_postgres::Client, Arc<crate::engine::Engine>, i64, i64) {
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
    let scout: i64 = c
        .query_one(
            "INSERT INTO ot.agents(org_id,name,parent_id,tier,kind,state,generation,born) VALUES($1,'scout',NULL,'sol','agent','live',1,'2026-12-08') RETURNING id",
            &[&org],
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
    (c, engine, org, scout)
}

#[nolog]
async fn bind_primary(c: &tokio_postgres::Client, org: i64, name: &str, scout: i64) {
    c.execute(
        "INSERT INTO ot.hub_thread_links (org_id, peer, name, node_id, role, granted_by, pending)
         VALUES ($1, $2, $3, $4, 'primary', 'user', false)",
        &[&org, &PEER, &name, &scout],
    )
    .await
    .unwrap();
}

/// Outage cutover + queued reply rescue + attachment transfer re-target + recent-inbound hub preference
/// surviving Hub A's later reconnect.
#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn thread_follow_rescues_queued_replies_retargets_transfers_and_follows_recent_inbound_hub() {
    let (c, engine, org, scout) = setup_fixture().await;
    let (hub_a_url, _sc_a, rec_a, task_a) = spawn_hub_stub().await;
    let (hub_b_url, _sc_b, rec_b, task_b) = spawn_hub_stub().await;

    // Hub A precedes Hub B in the org's hub list; both rosters list WITH.
    net::set_roster(&engine, &hub_a_url, Some("Primordial"), Some("2.9.0"), vec![json!({"slug": WITH, "online": true})]);
    net::set_roster(&engine, &hub_b_url, Some("Pendragon"), Some("2.9.0"), vec![json!({"slug": WITH, "online": true})]);
    net::set_status(&engine, org, "hub_a", true, None);
    net::set_status(&engine, org, "hub_b", true, None);

    // Thread "world-creation" starts ONLY on Hub A, bound to `scout`.
    hub_threads::hear_news(
        &engine,
        org,
        "hub_a",
        OURS,
        &[hub_threads::News::Is(make_thread("ta-1", "world-creation", true, 1, "2026-12-08T19:00:00.000Z"))],
        None,
    )
    .await
    .unwrap();
    bind_primary(&c, org, "world-creation", scout).await;

    // Queue 1st reply WITH a staged attachment + 2nd plain reply while thread lives ONLY on Hub A.
    let staged = engine.cfg.path("spec-retarget.txt");
    tokio::fs::create_dir_all(staged.parent().unwrap()).await.unwrap();
    tokio::fs::write(&staged, b"hello").await.unwrap();
    let atts = vec![json!({"path": staged.to_string_lossy(), "name": "spec.txt", "bytes": 5})];

    let mut out1 = mail::Outgoing::new(mail::From::Agent { id: scout, name: "scout".into(), generation: 1 }, PEER, "reply with attachment");
    out1.thread = Some("world-creation".into());
    let in1 = hub_threads::thread_of_send(&engine, org, &out1, &format!("net:{WITH}")).await.unwrap().unwrap();
    let plan1 = hub_threads::plan_send(&engine, org, (scout, "scout"), &in1, None, false).await.unwrap();
    let (uid1, _, _) = net::queue_row(&engine, org, WITH, "reply with attachment", "scout", Some((scout, 1)), "message", &atts, None, &[], &[], None, false, Some(&plan1))
        .await
        .unwrap();
    let inbox1: i64 = c.query_one("SELECT id FROM ot.org_inbox WHERE uid = $1", &[&uid1]).await.unwrap().get(0);

    // Bind the attachment transfer to Hub A (simulating a transfer started just before Hub A went down).
    let ready_a = transfers::ready(&engine, org, inbox1, "hub_a", &hub_a_url, &atts).await.unwrap();
    assert!(ready_a.is_none(), "initial transfer on Hub A should still be queued");
    let bound_hub: Option<String> = c.query_one("SELECT hub FROM ot.org_inbox WHERE id = $1", &[&inbox1]).await.unwrap().get(0);
    assert_eq!(bound_hub.as_deref(), Some("hub_a"));

    let (uid2, _, _) = net::queue_row(&engine, org, WITH, "second queued reply", "scout", Some((scout, 1)), "message", &[], None, &[], &[], None, false, Some(&plan1))
        .await
        .unwrap();

    // Hub A goes DOWN (stale roster still holds WITH!); Hub B stays UP.
    net::set_status(&engine, org, "hub_a", false, Some("connection refused".into()));
    let mut part = Part {
        org_id: org,
        slug: "acme".into(),
        name: "Acme".into(),
        net_slug: OURS.into(),
        secret: "sec".into(),
        hubs: vec![("hub_a".into(), hub_a_url.clone()), ("hub_b".into(), hub_b_url.clone())],
        registered: HashSet::from(["hub_b".into()]),
    };

    // Hubchat switches pin to Hub B -> Hub B announces the thread.
    hub_threads::hear_news(
        &engine,
        org,
        "hub_b",
        OURS,
        &[hub_threads::News::Is(make_thread("tb-1", "world-creation", true, 1, "2026-12-08T19:05:00.000Z"))],
        None,
    )
    .await
    .unwrap();

    // 1. Existing binder link must remain untouched.
    let link_count: i64 = c
        .query_one("SELECT count(*) FROM ot.hub_thread_links WHERE org_id=$1 AND peer=$2 AND name='world-creation' AND node_id=$3 AND ended_at IS NULL", &[&org, &PEER, &scout])
        .await
        .unwrap()
        .get(0);
    assert_eq!(link_count, 1, "joining Hub B must preserve existing binder link");

    // 2. Both queued replies must have their thread_refs expanded to include hub_b -> tb-1.
    let refs1: Value = c.query_one("SELECT thread_refs FROM ot.org_inbox WHERE uid = $1", &[&uid1]).await.unwrap().get(0);
    let refs2: Value = c.query_one("SELECT thread_refs FROM ot.org_inbox WHERE uid = $1", &[&uid2]).await.unwrap().get(0);
    assert_eq!(refs1["hub_b"], json!("tb-1"), "queued attachment reply must gain hub_b thread_ref: {refs1}");
    assert_eq!(refs2["hub_b"], json!("tb-1"), "queued plain reply must gain hub_b thread_ref: {refs2}");

    // 3. First drain must select Hub B and cleanly re-target the Hub A transfer to Hub B (NO permanent error).
    net::drain(&engine, std::slice::from_ref(&part)).await.unwrap();
    let err1: Option<String> = c.query_one("SELECT last_err FROM ot.org_inbox WHERE id = $1", &[&inbox1]).await.unwrap().get(0);
    assert!(err1.is_none(), "re-targeted transfer must not stamp permanent hub-address-changed error: {err1:?}");
    let tr_row = c
        .query_one("SELECT hub, address, state, result_id FROM ot.net_transfers WHERE inbox_id = $1", &[&inbox1])
        .await
        .unwrap();
    assert_eq!(tr_row.get::<_, String>(0), "hub_b", "transfer must re-target to hub_b");
    assert_eq!(tr_row.get::<_, String>(1), hub_b_url, "transfer address must re-target to hub_b_url");
    assert_eq!(tr_row.get::<_, String>(2), "queued");
    assert!(tr_row.get::<_, Option<String>>(3).is_none());

    // Simulate transfer worker completing the upload on Hub B, then drain both FIFO rows.
    c.execute(
        "UPDATE ot.net_transfers SET state='complete', result_id='att-b-9', confirmed=total, processed=total WHERE inbox_id=$1 AND hub='hub_b'",
        &[&inbox1],
    )
    .await
    .unwrap();
    net::drain(&engine, std::slice::from_ref(&part)).await.unwrap();
    net::drain(&engine, std::slice::from_ref(&part)).await.unwrap();

    assert!(rec_a.lock().unwrap().is_empty(), "down Hub A must receive zero sends: {:?}", rec_a.lock().unwrap());
    let b_reqs = rec_b.lock().unwrap().clone();
    assert_eq!(b_reqs.len(), 2, "Hub B must receive both queued thread replies: {b_reqs:?}");
    assert!(b_reqs[0].0.starts_with("POST /api/threads/send "));
    assert_eq!(b_reqs[0].1["thread_ref"], json!("tb-1"));
    assert_eq!(b_reqs[0].1["attachments"], json!(["att-b-9"]));
    assert_eq!(b_reqs[1].1["thread_ref"], json!("tb-1"));
    let st1: String = c.query_one("SELECT state FROM ot.org_inbox WHERE uid=$1", &[&uid1]).await.unwrap().get(0);
    let st2: String = c.query_one("SELECT state FROM ot.org_inbox WHERE uid=$1", &[&uid2]).await.unwrap().get(0);
    assert_eq!((st1.as_str(), st2.as_str()), ("sent", "sent"));

    // 4. Recent-inbound hub preference: inbound message arrives on Hub B, THEN Hub A comes back online
    //    ahead of Hub B in part.hubs -> next Orgtree reply MUST still go over Hub B!
    rec_a.lock().unwrap().clear();
    rec_b.lock().unwrap().clear();
    orginbox::deliver_inbound_in(&engine, org, PEER, "switched to pendragon", vec![], "in-b-1", "hub_b", &[], Some("world-creation"))
        .await
        .unwrap();
    net::set_status(&engine, org, "hub_a", true, None);
    part.registered.insert("hub_a".into());

    let (uid3, _, _) = net::queue_row(&engine, org, WITH, "follow on hub_b", "scout", Some((scout, 1)), "message", &[], None, &[], &[], None, false, Some(&plan1))
        .await
        .unwrap();
    net::drain(&engine, std::slice::from_ref(&part)).await.unwrap();
    let hub3: Option<String> = c.query_one("SELECT hub FROM ot.org_inbox WHERE uid=$1", &[&uid3]).await.unwrap().get(0);
    assert_eq!(hub3.as_deref(), Some("hub_b"), "Orgtree must keep replying on recent-inbound hub_b even after hub_a reconnects ahead of it");
    assert!(rec_a.lock().unwrap().is_empty(), "hub_a must not steal reply after peer moved to hub_b");
    assert_eq!(rec_b.lock().unwrap().len(), 1);

    task_a.abort();
    task_b.abort();
}

/// `thread_of` preserves quoting pre-cutover Hub A messages after Hub A removes the thread while Hub B holds it,
/// while still blocking revival of a thread dissolved from ALL hubs.
#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn thread_of_preserves_old_message_replies_across_hub_turnover_and_blocks_dissolved_revival() {
    let (c, engine, org, scout) = setup_fixture().await;

    // Start thread "design" on Hub A and bind to scout.
    hub_threads::hear_news(
        &engine,
        org,
        "hub_a",
        OURS,
        &[hub_threads::News::Is(make_thread("ta-1", "design", true, 1, "2026-12-08T19:00:00.000Z"))],
        None,
    )
    .await
    .unwrap();
    bind_primary(&c, org, "design", scout).await;

    // Inbound message arrives on Hub A.
    orginbox::deliver_inbound_in(&engine, org, PEER, "pre-cutover message on A", vec![], "in-a-1", "hub_a", &[], Some("design"))
        .await
        .unwrap();
    let in_a_uid: String = c.query_one("SELECT uid FROM ot.org_inbox WHERE org_id=$1 AND net_id='in-a-1'", &[&org]).await.unwrap().get(0);

    // Hub B joins the live thread, then Hub A later drops/sweeps it.
    hub_threads::hear_news(
        &engine,
        org,
        "hub_b",
        OURS,
        &[hub_threads::News::Is(make_thread("tb-1", "design", true, 1, "2026-12-08T19:05:00.000Z"))],
        None,
    )
    .await
    .unwrap();
    hub_threads::hear_news(
        &engine,
        org,
        "hub_a",
        OURS,
        &[hub_threads::News::Gone { id: "ta-1".into(), with: WITH.into(), thread: "design".into() }],
        None,
    )
    .await
    .unwrap();

    // 1. Old Hub A message still belongs to today's thread (via shared `thread_of` on Hub B).
    let in_a_row: Value = c.query_one("SELECT to_jsonb(i) FROM ot.org_inbox i WHERE uid=$1", &[&in_a_uid]).await.unwrap().get(0);
    assert!(
        hub_threads::row_in_todays_thread(&c, org, &in_a_row).await.unwrap(),
        "pre-cutover Hub A message must still match live thread on Hub B after Hub A drops it"
    );
    let sql_match: bool = c
        .query_one(&format!("SELECT {} FROM ot.org_inbox i WHERE i.uid=$1", hub_threads::ROW_IN_TODAYS_THREAD), &[&in_a_uid])
        .await
        .unwrap()
        .get(0);
    assert!(sql_match, "ROW_IN_TODAYS_THREAD SQL must also match via shared thread_of");

    // 2. Agent replying quoting the old Hub A message succeeds and queues onto Hub B.
    let mut reply_out = mail::Outgoing::new(mail::From::Agent { id: scout, name: "scout".into(), generation: 1 }, PEER, "reply to old A message");
    reply_out.reply_to = Some(json!({ "id": in_a_uid, "box": "org", "from": PEER }));
    let in_t = hub_threads::thread_of_send(&engine, org, &reply_out, &format!("net:{WITH}")).await.unwrap().unwrap();
    let plan = hub_threads::plan_send(&engine, org, (scout, "scout"), &in_t, None, false)
        .await
        .expect("plan_send must allow replying to pre-cutover Hub A message while Hub B holds the thread");
    let (reply_uid, _, _) = net::queue_row(&engine, org, WITH, "reply to old A message", "scout", Some((scout, 1)), "message", &[], reply_out.reply_to.as_ref(), &[], &[], None, false, Some(&plan))
        .await
        .expect("queue_row must succeed for reply quoting old Hub A message");
    let reply_refs: Value = c.query_one("SELECT thread_refs FROM ot.org_inbox WHERE uid=$1", &[&reply_uid]).await.unwrap().get(0);
    assert_eq!(reply_refs, json!({"hub_b": "tb-1"}));

    // 3. Negative control: remove thread from ALL hubs (Hub B goes too) -> queued row pruned to '{}' and
    //    never revived when a brand-new thread with the same name is created on Hub B; old A message no longer matches.
    hub_threads::hear_news(
        &engine,
        org,
        "hub_b",
        OURS,
        &[hub_threads::News::Gone { id: "tb-1".into(), with: WITH.into(), thread: "design".into() }],
        None,
    )
    .await
    .unwrap();
    // Re-create a brand-new thread under the same name on Hub B.
    hub_threads::hear_news(
        &engine,
        org,
        "hub_b",
        OURS,
        &[hub_threads::News::Is(make_thread("tb-2", "design", true, 1, "2026-12-08T19:15:00.000Z"))],
        None,
    )
    .await
    .unwrap();
    bind_primary(&c, org, "design", scout).await;

    let pruned_refs: Value = c.query_one("SELECT thread_refs FROM ot.org_inbox WHERE uid=$1", &[&reply_uid]).await.unwrap().get(0);
    assert_eq!(pruned_refs, json!({}), "dissolved queued reply must NEVER be revived onto replacement thread tb-2");
    assert!(
        !hub_threads::row_in_todays_thread(&c, org, &in_a_row).await.unwrap(),
        "old Hub A message must NOT match a replacement thread created after full dissolution"
    );
    let sql_match_after: bool = c
        .query_one(&format!("SELECT {} FROM ot.org_inbox i WHERE i.uid=$1", hub_threads::ROW_IN_TODAYS_THREAD), &[&in_a_uid])
        .await
        .unwrap()
        .get(0);
    assert!(!sql_match_after, "ROW_IN_TODAYS_THREAD must be false after dissolution + replacement");
    assert!(
        hub_threads::plan_send(&engine, org, (scout, "scout"), &in_t, None, false).await.is_err(),
        "replying to old dissolved thread message into replacement thread must be refused"
    );
}

/// Multi-hub Close convergence in Orgtree: latest clock-offset-normalized `state_at` decides `open`
/// so closing on Hub B while Hub A is offline/untouched converges to closed.
#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn multi_hub_close_converges_by_latest_normalized_state_at() {
    let (c, engine, org, _scout) = setup_fixture().await;

    // Persist Hub A clock offset (+60s fast) and Hub B offset (0).
    c.execute(
        "UPDATE ot.orgs SET net = jsonb_set(coalesce(net, '{}'::jsonb), '{hub_clock_offsets}', '{\"hub_a\": 60000, \"hub_b\": 0}'::jsonb, true) WHERE id = $1",
        &[&org],
    )
    .await
    .unwrap();

    // Hub A open at 10:00:00Z (+60s skew -> normalized 09:59:00Z); Hub B open at 09:59:10Z.
    hub_threads::hear_news(
        &engine,
        org,
        "hub_a",
        OURS,
        &[hub_threads::News::Is(make_thread("ta-1", "release", true, 1, "2026-12-08T10:00:00.000Z"))],
        None,
    )
    .await
    .unwrap();
    hub_threads::hear_news(
        &engine,
        org,
        "hub_b",
        OURS,
        &[hub_threads::News::Is(make_thread("tb-1", "release", true, 1, "2026-12-08T09:59:10.000Z"))],
        None,
    )
    .await
    .unwrap();

    // Hub B closes at 09:59:30Z (normalized 09:59:30Z > Hub A's normalized 09:59:00Z), Hub A stays untouched/open!
    hub_threads::hear_news(
        &engine,
        org,
        "hub_b",
        OURS,
        &[hub_threads::News::Is(make_thread("tb-1", "release", false, 2, "2026-12-08T09:59:30.000Z"))],
        None,
    )
    .await
    .unwrap();

    let mut ctx = hub_threads::ViewContext::default();
    ctx.clock_offsets_ms = HashMap::from([("hub_a".into(), 60_000), ("hub_b".into(), 0)]);
    let list = hub_threads::list_with(&c, org, Some(PEER), &ctx).await.unwrap();
    let rel = list.iter().find(|t| t.name == "release").unwrap();
    assert!(!rel.open, "Hub B's newer normalized closed state_at must close merged thread even while Hub A stays open");

    // Hub B later reopens at 10:02:00Z -> merged thread becomes open again.
    hub_threads::hear_news(
        &engine,
        org,
        "hub_b",
        OURS,
        &[hub_threads::News::Is(make_thread("tb-1", "release", true, 3, "2026-12-08T10:02:00.000Z"))],
        None,
    )
    .await
    .unwrap();
    let list2 = hub_threads::list_with(&c, org, Some(PEER), &ctx).await.unwrap();
    assert!(list2.iter().find(|t| t.name == "release").unwrap().open);
}
