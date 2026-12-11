//! App topics against a database (docket app-topics-apps-publish-on-per-panel-mqtt-like-t):
//! stored event listeners keep working, topic listeners hear what they match, declarations
//! gate every name, retained values replay once, and one app firing at the 3600-a-minute
//! budget (USER 2026-12-11 md18142502db7) stays inside the outbox bounds without stalling the
//! engine or logging a payload. The receipt records how many fires the outbox refused: with
//! three dogs, delivery of one recipient a transaction refused 1019 of 3600 on 2026-12-11;
//! batched delivery (outbox_db_tests.rs) is what makes every fire fit.
//!
//! Synthetic PG fixture in the style of runtime/watchdogs/onbehalf_tests.rs: a throwaway
//! database and role named `topics_fixture` (`ORGTREE_TOPICS_TEST_URL`) and an owned engine
//! root (`ORGTREE_TOPICS_TEST_ROOT`, where the load run writes load.json). Run one at a time
//! (`--test-threads=1 --ignored`), never against an ambient database.
use std::{sync::{Arc, Mutex}, time::{Duration, Instant}};
use serde_json::{json, Value};
use tokio_postgres::NoTls;
use crate::engine::Engine;
use crate::orgs::OrgHandle;

struct W { e: Arc<Engine>, org: Arc<OrgHandle>, ids: std::collections::HashMap<&'static str, i64> }

#[nolog]
async fn world(db: &str) -> W {
    let url = std::env::var("ORGTREE_TOPICS_TEST_URL").expect("explicit synthetic fixture URL");
    let mut cfg: tokio_postgres::Config = url.parse().unwrap();
    assert_eq!(cfg.get_user(), Some("topics_fixture"), "the owned fixture role only");
    // each test gets its own fresh database in the owned cluster
    let (admin, conn) = cfg.connect(NoTls).await.unwrap();
    tokio::spawn(async move { let _ = conn.await; });
    admin.batch_execute(&format!("DROP DATABASE IF EXISTS {db}")).await.unwrap();
    admin.batch_execute(&format!("CREATE DATABASE {db}")).await.unwrap();
    cfg.dbname(db);
    let (mut client, conn) = cfg.connect(NoTls).await.unwrap();
    tokio::spawn(async move { let _ = conn.await; });
    crate::migrate::run(&mut client, &|_| {}).await.unwrap();
    let org: i64 = client.query_one("INSERT INTO ot.orgs(uuid,slug,name) VALUES(gen_random_uuid(),'topics-fixture','fixture') RETURNING id", &[]).await.unwrap().get(0);
    let mut ids = std::collections::HashMap::new();
    for name in ["w1", "w2", "w3", "loader"] {
        let id: i64 = client.query_one("INSERT INTO ot.agents(org_id,name,kind,tier,state,scope,born) VALUES($1,$2,'agent','sol','live','{}','2026-12-11') RETURNING id",
            &[&org, &name]).await.unwrap().get(0);
        ids.insert(name, id);
    }
    client.batch_execute(&format!(r#"
        INSERT INTO ot.custom_apps (org_id, name, html, created_by, declared_events, capabilities)
          VALUES ({org}, 'Sensors', '<p>x</p>', 'w1', '[{{"name":"run.ended"}},{{"name":"C#"}},{{"name":"sensors/#","filter":true}},{{"name":"load/#","filter":true}}]', '["events.fire"]');
        INSERT INTO ot.custom_panels (org_id, app_id, label, is_open) VALUES ({org}, 'sensors', 'Panel 1', false), ({org}, 'sensors', 'Panel 2', false);
    "#)).await.unwrap();
    let root = std::path::PathBuf::from(std::env::var("ORGTREE_TOPICS_TEST_ROOT").expect("owned engine root"));
    let mut engine = Engine::for_tests(root.join(db));
    let mgr = deadpool_postgres::Manager::from_config(cfg, NoTls, deadpool_postgres::ManagerConfig { recycling_method: deadpool_postgres::RecyclingMethod::Fast });
    Arc::get_mut(&mut engine).unwrap().db = deadpool_postgres::Pool::builder(mgr).max_size(8).runtime(deadpool_postgres::Runtime::Tokio1).build().unwrap();
    let handle = crate::orgs::provisional(org, "fixture".into(), "topics-fixture".into(), "fixture".into());
    engine.orgs.insert(handle.clone());
    W { e: engine, org: handle, ids }
}

impl W {
    #[nolog]
    async fn dog(&self, owner: &str, args: Value) -> anyhow::Result<Value> {
        let mut a = args;
        a["kind"] = json!("app_listener");
        a["target"] = json!("sensors");
        a["notice"] = json!(true); // a test agent has no runtime to wake
        crate::runtime::watchdogs::create(&self.e, self.org.id, self.ids[owner], &a).await
    }
    #[nolog]
    async fn fire(&self, panel: &str, name: &str, payload: Value, retain: bool) -> anyhow::Result<Value> {
        let mut c = self.e.db.get().await?;
        let tx = c.transaction().await?;
        let out = super::events::publish(&tx, self.org.id, panel, name, &payload, json!({"kind":"user"}), retain).await?;
        tx.commit().await?;
        Ok(out)
    }
    #[nolog]
    async fn i64(&self, sql: &str, params: &[&(dyn tokio_postgres::types::ToSql + Sync)]) -> i64 {
        self.e.db.get().await.unwrap().query_one(sql, params).await.unwrap().get(0)
    }
    #[nolog]
    async fn mails(&self, owner: &str) -> Vec<String> {
        self.e.db.get().await.unwrap().query("SELECT body FROM ot.mail WHERE org_id=$1 AND recipient_agent_id=$2 AND kind='watchdog' ORDER BY id", &[&self.org.id, &self.ids[owner]])
            .await.unwrap().iter().map(|r| r.get(0)).collect()
    }
    #[nolog]
    async fn state(&self, owner: &str, uid: &str) -> String {
        // an id is unique within one owner's dogs only (migration 0016)
        self.e.db.get().await.unwrap().query_one("SELECT state FROM ot.watchdogs WHERE owner_agent_id=$1 AND uid=$2", &[&self.ids[owner], &uid]).await.unwrap().get(0)
    }
}

const P1: &str = "sensors-panel-1";
const P2: &str = "sensors-panel-2";

#[tokio::test]
#[ignore = "requires the owned disposable topics_fixture cluster; never an ambient DB"]
#[nolog]
async fn stored_event_listeners_keep_working_beside_topic_listeners() {
    let w = world("topics_compat").await;
    let org = w.org.id;
    // a dog stored before topics, exactly as 4.10 wrote it
    w.e.db.get().await.unwrap().execute(r#"INSERT INTO ot.watchdogs (uid, org_id, owner_agent_id, name, kind, target, interval_s, state, memo)
        VALUES ('dog-runs', $1, $2, 'runs', 'app_listener', 'sensors', 0, 'armed', '{"event_name":"run.ended","panel":"sensors-panel-1","all_panels":false,"notice":true}')"#,
        &[&org, &w.ids["w1"]]).await.unwrap();
    let temp = w.dog("w1", json!({"topic":"sensors/+/temp","all_panels":true})).await.unwrap();
    w.dog("w1", json!({"topic":"sensors/#","panel":P1})).await.expect("another filter of the same owner is not a duplicate");
    let dup = w.dog("w1", json!({"topic":"sensors/+/temp","panel":P1})).await.unwrap_err().to_string();
    assert!(dup.contains("overlapping"), "the identical filter over an overlapping scope is refused: {dup}");
    w.dog("w2", json!({"topic":"sensors/(kitchen|hall)/.*","match":"regex","panel":P1,"payload_pattern":"\"hot\""})).await.unwrap();
    let sharp = w.dog("w3", json!({"event_name":"C#","panel":P1})).await.unwrap();
    let attic = w.dog("w2", json!({"event_name":"sensors/attic","panel":P1})).await.expect("an event name a filter declares is listened to exactly");
    let undeclared = w.dog("w3", json!({"event_name":"rooms/x","panel":P1})).await.unwrap_err().to_string();
    assert!(undeclared.contains("declare"), "{undeclared}");

    assert_eq!(w.fire(P1, "run.ended", json!({"ok":true}), false).await.unwrap()["subscribers"], 1, "the stored dog hears its event");
    assert_eq!(w.fire(P1, "sensors/kitchen/temp", json!({"v":"hot"}), false).await.unwrap()["subscribers"], 3);
    assert_eq!(w.fire(P1, "sensors/kitchen/temp", json!({"v":"cold"}), false).await.unwrap()["subscribers"], 2, "payload_pattern narrows the regex dog");
    assert_eq!(w.fire(P2, "sensors/kitchen/temp", json!({"v":"hot"}), false).await.unwrap()["subscribers"], 1, "only the all-panels dog hears panel 2");
    assert_eq!(w.fire(P1, "C#", json!(1), false).await.unwrap()["subscribers"], 1);
    assert_eq!(w.fire(P1, "sensors/attic", json!(1), false).await.unwrap()["subscribers"], 2, "the exact dog and the sensors/# dog");
    for bad in ["other/x", "sensors/+", "sensors/#", "Run.ended"] {
        let e = w.fire(P1, bad, json!({}), false).await.unwrap_err().to_string();
        assert!(e.contains("no declared event or topic filter matches"), "{bad}: {e}");
    }
    while super::events::drain(&w.e, org, "sensors").await.unwrap() > 0 {}
    let w1 = w.mails("w1").await;
    assert_eq!(w1.len(), 1 + 2 + 2 + 1 + 1, "{w1:#?}");
    assert!(w1.iter().all(|m| m.contains("fired APP EVENT")));
    assert!(w1.iter().any(|m| m.contains("Topic filter: sensors/+/temp")), "{w1:#?}");
    assert!(!w1[0].contains("Topic filter"), "an event listener's mail is as before: {}", w1[0]);
    assert!(w.mails("w2").await.iter().any(|m| m.contains("Topic filter: sensors/(kitchen|hall)/.* (regex)")));
    assert_eq!(w.mails("w3").await.len(), 1);
    // History rows are today's rows
    let rows: Vec<Value> = w.e.db.get().await.unwrap().query("SELECT payload FROM ot.custom_panel_events WHERE org_id=$1 AND panel_id=$2 AND name='event.fired' ORDER BY seq", &[&org, &P1])
        .await.unwrap().iter().map(|r| r.get(0)).collect();
    assert_eq!(rows.len(), 5);
    for r in &rows {
        let mut keys: Vec<&String> = r.as_object().unwrap().keys().collect();
        keys.sort();
        assert_eq!(keys, ["event", "id", "subscribers"], "{r}");
    }

    // an app update: C# and the sensors filter go, a new filter comes
    {
        let mut c = w.e.db.get().await.unwrap();
        let tx = c.transaction().await.unwrap();
        super::events::invalidate(&tx, org, "sensors", None, Some(&json!([{"name":"run.ended"},{"name":"rooms/#","filter":true}]))).await.unwrap();
        tx.commit().await.unwrap();
    }
    assert_eq!(w.state("w1", "dog-runs").await, "armed", "a still-declared event keeps its dog");
    assert_eq!(w.state("w3", sharp["id"].as_str().unwrap()).await, "paused", "a removed event pauses its dog, as before");
    assert_eq!(w.state("w2", attic["id"].as_str().unwrap()).await, "paused", "an event no declaration matches any more pauses");
    assert_eq!(w.state("w1", temp["id"].as_str().unwrap()).await, "armed", "a topic dog pauses only with its app or panel");
}

#[tokio::test]
#[ignore = "requires the owned disposable topics_fixture cluster; never an ambient DB"]
#[nolog]
async fn retained_values_are_kept_cleared_bounded_and_replayed_once() {
    let w = world("topics_retained").await;
    let org = w.org.id;
    let kept = w.fire(P2, "sensors/hall/temp", json!({"v":1}), true).await.unwrap();
    assert_eq!(kept["subscribers"], 0, "a retained fire needs no listener");
    w.fire(P2, "sensors/hall/temp", json!({"v":2}), true).await.unwrap();
    w.fire(P2, "sensors/hall/hum", json!({"v":3}), true).await.unwrap();
    w.fire(P2, "sensors/attic/temp", json!({"v":4}), true).await.unwrap();
    w.fire(P2, "sensors/attic/temp", Value::Null, true).await.unwrap();
    w.fire(P1, "sensors/hall/temp", json!({"v":9}), true).await.unwrap();
    assert_eq!(w.i64("SELECT count(*) FROM ot.app_retained WHERE org_id=$1 AND panel_id=$2", &[&org, &P2]).await, 2, "null with retain clears");
    let history: Value = w.e.db.get().await.unwrap().query_one("SELECT payload FROM ot.custom_panel_events WHERE org_id=$1 AND payload->>'id'=$2", &[&org, &kept["event"].as_str().unwrap()])
        .await.unwrap().get(0);
    assert_eq!(history["retain"], true, "{history}");

    let hall = w.dog("w3", json!({"topic":"sensors/hall/#","panel":P2,"retained":true})).await.unwrap();
    w.dog("w2", json!({"topic":"sensors/hall/#","panel":P2})).await.unwrap();
    while super::events::drain(&w.e, org, "sensors").await.unwrap() > 0 {}
    let got = w.mails("w3").await;
    assert_eq!(got.len(), 2, "each matching kept value once, the newest only: {got:#?}");
    assert!(got.iter().all(|m| m.contains("retained value")), "{got:#?}");
    assert!(got.iter().any(|m| m.contains("\"v\":2")) && got.iter().any(|m| m.contains("\"v\":3")), "{got:#?}");
    assert!(!got.iter().any(|m| m.contains("\"v\":9")), "another panel's value is not this dog's");
    assert!(w.mails("w2").await.is_empty(), "a dog without retained gets none");
    // paused and resumed: replayed again
    let id = hall["id"].as_str().unwrap();
    crate::runtime::watchdogs::act(&w.e, org, Some(w.ids["w3"]), id, "pause", None).await.unwrap();
    crate::runtime::watchdogs::act(&w.e, org, Some(w.ids["w3"]), id, "resume", None).await.unwrap();
    while super::events::drain(&w.e, org, "sensors").await.unwrap() > 0 {}
    assert_eq!(w.mails("w3").await.len(), 4);

    // at most 256 names per panel; a kept name may still change, and clearing makes room
    for i in 2..256 { w.fire(P2, &format!("sensors/n/{i}"), json!(i), true).await.unwrap(); }
    let full = w.fire(P2, "sensors/n/x", json!(1), true).await.unwrap_err().to_string();
    assert!(full.contains("256"), "{full}");
    w.fire(P2, "sensors/n/2", json!("changed"), true).await.unwrap();
    w.fire(P2, "sensors/n/2", Value::Null, true).await.unwrap();
    w.fire(P2, "sensors/n/x", json!(1), true).await.unwrap();
    assert_eq!(w.fire(P2, "sensors/n/y", json!(1), false).await.unwrap()["subscribers"], 0, "a fire without retain is never bounded by it");
    // deleting the panel deletes its kept values
    w.e.db.get().await.unwrap().execute("DELETE FROM ot.custom_panels WHERE org_id=$1 AND id=$2", &[&org, &P2]).await.unwrap();
    assert_eq!(w.i64("SELECT count(*) FROM ot.app_retained WHERE org_id=$1 AND panel_id=$2", &[&org, &P2]).await, 0);
}

/// Every tracing event the engine emits during the load run, as text.
#[derive(Clone, Default)]
struct Captured(Arc<Mutex<Vec<u8>>>);
impl std::io::Write for Captured {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> { self.0.lock().unwrap().extend_from_slice(b); Ok(b.len()) }
    fn flush(&mut self) -> std::io::Result<()> { Ok(()) }
}

/// The 3600-a-minute budget, measured (coordinator mdb0dd9abc1a6): one app fires about
/// 60 a second for a minute through the agent's own fire_event path, three topic dogs
/// listen, the delivery dispatcher runs. Records publish latency, refusals, the outbox
/// high-water marks, the drain time, the async runtime's worst lateness and whether a
/// payload ever reached a log, into load.json.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires the owned disposable topics_fixture cluster; never an ambient DB"]
#[nolog]
async fn one_app_firing_3600_a_minute_to_three_topic_dogs_stays_bounded() {
    let captured = Captured::default();
    let sink = captured.clone();
    let subscriber = tracing_subscriber::fmt().with_max_level(tracing::Level::TRACE).with_ansi(false).with_writer(move || sink.clone()).finish();
    let global = tracing::subscriber::set_global_default(subscriber).is_ok();
    let w = world("topics_load").await;
    let org = w.org.id;
    const MARKER: &str = "PAYLOAD-MARKER-7f3c9a";
    w.dog("w1", json!({"topic":"load/+/x","all_panels":true})).await.unwrap();
    w.dog("w2", json!({"topic":"load/.*","match":"regex","panel":P1})).await.unwrap();
    w.dog("w3", json!({"topic":"load/#","panel":P1,"payload_pattern":"7f3c"})).await.unwrap();
    super::events::start(&w.e);
    let caller = crate::runtime::Caller { org_id: org, org_slug: "topics-fixture".into(), agent_id: w.ids["loader"], name: "loader".into() };

    // the runtime's lateness: a 10 ms ticker, its worst delay
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let late = Arc::new(Mutex::new((Duration::ZERO, 0u64)));
    let ticker = { let (stop, late) = (stop.clone(), late.clone()); tokio::spawn(async move {
        let mut next = Instant::now();
        while !stop.load(std::sync::atomic::Ordering::Relaxed) {
            next += Duration::from_millis(10);
            tokio::time::sleep_until(next.into()).await;
            let lag = Instant::now().saturating_duration_since(next);
            let mut l = late.lock().unwrap();
            if lag > l.0 { l.0 = lag; }
            if lag > Duration::from_millis(100) { l.1 += 1; }
        }
    })};
    // the outbox's high-water marks, sampled every 250 ms
    let marks = Arc::new(Mutex::new((0i64, 0i64)));
    let sampler = { let (stop, marks, e) = (stop.clone(), marks.clone(), w.e.clone()); tokio::spawn(async move {
        while !stop.load(std::sync::atomic::Ordering::Relaxed) {
            if let Ok(c) = e.db.get().await {
                let f: i64 = c.query_one("SELECT count(*) FROM ot.app_event_fires WHERE NOT done", &[]).await.map(|r| r.get(0)).unwrap_or(0);
                let r: i64 = c.query_one("SELECT count(*) FROM ot.app_event_recipients WHERE NOT done", &[]).await.map(|r| r.get(0)).unwrap_or(0);
                let mut m = marks.lock().unwrap();
                m.0 = m.0.max(f); m.1 = m.1.max(r);
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    })};

    let total = 3600usize;
    let started = Instant::now();
    let (mut lat, mut refused) = (Vec::with_capacity(total), std::collections::BTreeMap::<String, u64>::new());
    for i in 0..total {
        tokio::time::sleep_until((started + Duration::from_micros(16_667 * i as u64)).into()).await;
        let t = Instant::now();
        let input = json!({"action":"fire_event","panel":P1,"name":format!("load/{}/x", i % 50),"payload":{"i":i,"marker":MARKER}});
        match super::run(&w.e, &w.org, Some(&caller), &input).await {
            Ok(_) => lat.push(t.elapsed()),
            Err(e) => { let k = e.to_string(); let k = k.chars().take(120).collect::<String>(); *refused.entry(k).or_default() += 1; }
        }
    }
    let firing = started.elapsed();
    let drain_from = Instant::now();
    let mut drained = None;
    while drain_from.elapsed() < Duration::from_secs(300) {
        if w.i64("SELECT count(*) FROM ot.app_event_recipients WHERE NOT done", &[]).await == 0 { drained = Some(drain_from.elapsed()); break; }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    let _ = ticker.await; let _ = sampler.await;
    lat.sort();
    let pct = |p: f64| lat.get(((lat.len() as f64 * p) as usize).min(lat.len().saturating_sub(1))).map(|d| d.as_secs_f64() * 1000.0).unwrap_or(-1.0);
    let accepted = lat.len();
    let mails = w.i64("SELECT count(*) FROM ot.mail WHERE org_id=$1 AND kind='watchdog'", &[&org]).await;
    let logs = String::from_utf8_lossy(&captured.0.lock().unwrap()).to_string();
    let (worst, over100) = *late.lock().unwrap();
    let (max_fires, max_recipients) = *marks.lock().unwrap();
    let receipt = json!({
        "fires_attempted": total, "accepted": accepted, "refused": refused,
        "firing_seconds": firing.as_secs_f64(), "drain_seconds_after_firing": drained.map(|d| d.as_secs_f64()),
        "publish_ms": {"p50": pct(0.5), "p95": pct(0.95), "p99": pct(0.99), "max": pct(1.0)},
        "outbox_high_water": {"pending_fires": max_fires, "pending_fires_cap": super::events::PENDING_MAX, "pending_deliveries": max_recipients, "pending_deliveries_cap": 8192},
        "mails": mails, "mails_expected": accepted as i64 * 3,
        "runtime_worst_lateness_ms": worst.as_secs_f64() * 1000.0, "ticks_over_100ms_late": over100,
        "logs_captured": global, "log_bytes": logs.len(), "payload_marker_in_logs": logs.contains(MARKER),
    });
    std::fs::write(std::path::PathBuf::from(std::env::var("ORGTREE_TOPICS_TEST_ROOT").unwrap()).join("load.json"), serde_json::to_string_pretty(&receipt).unwrap()).unwrap();
    println!("LOAD RECEIPT {receipt}");
    assert!(global, "the load run must capture the engine's tracing to check payloads");
    assert!(!logs.contains(MARKER), "a payload reached a log");
    assert!(max_fires <= super::events::PENDING_MAX && max_recipients <= 8192, "{receipt}");
    assert!(drained.is_some(), "the outbox drained: {receipt}");
    assert_eq!(mails, accepted as i64 * 3, "one mail per matching dog per accepted fire: {receipt}");
}
