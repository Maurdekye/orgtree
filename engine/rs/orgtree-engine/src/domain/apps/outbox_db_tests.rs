//! The app event outbox keeps up with the shared budget (docket
//! app-topics-apps-publish-on-per-panel-mqtt-like-t; USER 2026-12-11 md18142502db7 "app budget
//! to 3600/min"; @coordinator-opus m45dc1cd4ee29): one app fires 3600 plain events in a minute
//! to three listeners and every fire is accepted, each listener gets each fire exactly once and
//! in fire order, and the outbox drains. Measured 2026-12-11 with one recipient a transaction:
//! 914 to 1019 of 3600 refused at the 128-fire bound.
//!
//! Synthetic PG fixture in the style of runtime/watchdogs/onbehalf_tests.rs: a throwaway
//! database and role named `outbox_fixture` (`ORGTREE_OUTBOX_TEST_URL`) and an owned engine
//! root (`ORGTREE_OUTBOX_TEST_ROOT`, where the run writes outbox-load.json). Run alone
//! (`--ignored --test-threads=1`), never against an ambient database.
use std::{sync::{Arc, Mutex}, time::{Duration, Instant}};
use serde_json::{json, Value};
use tokio_postgres::NoTls;
use crate::engine::Engine;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires the owned disposable outbox_fixture cluster; never an ambient DB"]
#[nolog]
async fn one_app_fires_3600_plain_events_a_minute_to_three_listeners_all_delivered_in_order() {
    let url = std::env::var("ORGTREE_OUTBOX_TEST_URL").expect("explicit synthetic fixture URL");
    let mut cfg: tokio_postgres::Config = url.parse().unwrap();
    assert_eq!(cfg.get_user(), Some("outbox_fixture"), "the owned fixture role only");
    let db = "outbox_load";
    let (admin, conn) = cfg.connect(NoTls).await.unwrap();
    tokio::spawn(async move { let _ = conn.await; });
    admin.batch_execute(&format!("DROP DATABASE IF EXISTS {db}")).await.unwrap();
    admin.batch_execute(&format!("CREATE DATABASE {db}")).await.unwrap();
    cfg.dbname(db);
    let (mut client, conn) = cfg.connect(NoTls).await.unwrap();
    tokio::spawn(async move { let _ = conn.await; });
    crate::migrate::run(&mut client, &|_| {}).await.unwrap();
    let org: i64 = client.query_one("INSERT INTO ot.orgs(uuid,slug,name) VALUES(gen_random_uuid(),'outbox-fixture','fixture') RETURNING id", &[]).await.unwrap().get(0);
    let mut ids = std::collections::HashMap::new();
    for name in ["w1", "w2", "w3", "loader"] {
        let id: i64 = client.query_one("INSERT INTO ot.agents(org_id,name,kind,tier,state,scope,born) VALUES($1,$2,'agent','sol','live','{}','2026-12-11') RETURNING id",
            &[&org, &name]).await.unwrap().get(0);
        ids.insert(name, id);
    }
    client.batch_execute(&format!(r#"
        INSERT INTO ot.custom_apps (org_id, name, html, created_by, declared_events, capabilities)
          VALUES ({org}, 'Sensors', '<p>x</p>', 'w1', '[{{"name":"load.tick"}}]', '["events.fire"]');
        INSERT INTO ot.custom_panels (org_id, app_id, label, is_open) VALUES ({org}, 'sensors', 'Panel 1', false);
    "#)).await.unwrap();
    let panel: String = client.query_one("SELECT id FROM ot.custom_panels WHERE org_id=$1", &[&org]).await.unwrap().get(0);
    let root = std::path::PathBuf::from(std::env::var("ORGTREE_OUTBOX_TEST_ROOT").expect("owned engine root"));
    let mut engine = Engine::for_tests(root.join(db));
    let mgr = deadpool_postgres::Manager::from_config(cfg, NoTls, deadpool_postgres::ManagerConfig { recycling_method: deadpool_postgres::RecyclingMethod::Fast });
    Arc::get_mut(&mut engine).unwrap().db = deadpool_postgres::Pool::builder(mgr).max_size(8).runtime(deadpool_postgres::Runtime::Tokio1).build().unwrap();
    let handle = crate::orgs::provisional(org, "fixture".into(), "outbox-fixture".into(), "fixture".into());
    engine.orgs.insert(handle.clone());
    let e = engine;

    // three plain event listeners of three owners
    for (owner, scope) in [("w1", json!({"all_panels": true})), ("w2", json!({"panel": panel})), ("w3", json!({"panel": panel}))] {
        let mut a = scope;
        a["kind"] = json!("app_listener");
        a["target"] = json!("sensors");
        a["event_name"] = json!("load.tick");
        a["notice"] = json!(true); // a test agent has no runtime to wake
        crate::runtime::watchdogs::create(&e, org, ids[owner], &a).await.unwrap();
    }
    super::events::start(&e);
    let caller = crate::runtime::Caller { org_id: org, org_slug: "outbox-fixture".into(), agent_id: ids["loader"], name: "loader".into() };

    let marks = Arc::new(Mutex::new((0i64, 0i64)));
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let sampler = { let (stop, marks, e) = (stop.clone(), marks.clone(), e.clone()); tokio::spawn(async move {
        while !stop.load(std::sync::atomic::Ordering::Relaxed) {
            if let Ok(c) = e.db.get().await {
                let f: i64 = c.query_one("SELECT count(*) FROM ot.app_event_fires WHERE NOT done", &[]).await.map(|r| r.get(0)).unwrap_or(0);
                let r: i64 = c.query_one("SELECT count(*) FROM ot.app_event_recipients WHERE NOT done", &[]).await.map(|r| r.get(0)).unwrap_or(0);
                let mut m = marks.lock().unwrap();
                m.0 = m.0.max(f);
                m.1 = m.1.max(r);
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    })};

    let total = 3600usize;
    let started = Instant::now();
    let (mut accepted, mut refused) = (0usize, std::collections::BTreeMap::<String, u64>::new());
    for i in 0..total {
        tokio::time::sleep_until((started + Duration::from_micros(16_667 * i as u64)).into()).await;
        let input = json!({"action": "fire_event", "panel": panel, "name": "load.tick", "payload": {"i": i}});
        match super::run(&e, &handle, Some(&caller), &input).await {
            Ok(_) => accepted += 1,
            Err(err) => {
                let k: String = err.to_string().chars().take(120).collect();
                *refused.entry(k).or_default() += 1;
            }
        }
    }
    let firing = started.elapsed();
    let drain_from = Instant::now();
    let mut drained = None;
    while drain_from.elapsed() < Duration::from_secs(300) {
        let left: i64 = e.db.get().await.unwrap().query_one("SELECT count(*) FROM ot.app_event_recipients WHERE NOT done", &[]).await.unwrap().get(0);
        if left == 0 { drained = Some(drain_from.elapsed()); break; }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    let _ = sampler.await;

    // each listener's mails: fire numbers 1..n in order, payload i strictly increasing, none twice
    let c = e.db.get().await.unwrap();
    let mut per_owner = serde_json::Map::new();
    let mut ordered = true;
    for owner in ["w1", "w2", "w3"] {
        let bodies: Vec<String> = c.query("SELECT body FROM ot.mail WHERE org_id=$1 AND recipient_agent_id=$2 AND kind='watchdog' ORDER BY id", &[&org, &ids[owner]])
            .await.unwrap().iter().map(|r| r.get(0)).collect();
        let mut last = -1i64;
        for (n, b) in bodies.iter().enumerate() {
            let fire_no = b.split("fire #").nth(1).and_then(|s| s.split(':').next()).and_then(|s| s.parse::<usize>().ok());
            let i = b.split("Payload: ").nth(1).and_then(|s| s.lines().next()).and_then(|s| serde_json::from_str::<Value>(s).ok()).and_then(|v| v["i"].as_i64());
            match i {
                Some(i) if fire_no == Some(n + 1) && i > last => last = i,
                _ => ordered = false,
            }
        }
        per_owner.insert(owner.into(), json!(bodies.len()));
    }
    let (max_fires, max_recipients) = *marks.lock().unwrap();
    let receipt = json!({
        "fires_attempted": total, "accepted": accepted, "refused": refused,
        "firing_seconds": firing.as_secs_f64(), "drain_seconds_after_firing": drained.map(|d| d.as_secs_f64()),
        "mails_per_listener": per_owner, "in_order_exactly_once": ordered,
        "outbox_high_water": {"pending_fires": max_fires, "pending_fires_cap": super::events::PENDING_MAX, "pending_deliveries": max_recipients, "pending_deliveries_cap": 8192},
    });
    std::fs::write(root.join("outbox-load.json"), serde_json::to_string_pretty(&receipt).unwrap()).unwrap();
    println!("OUTBOX RECEIPT {receipt}");
    assert!(drained.is_some(), "the outbox drained: {receipt}");
    assert!(max_fires <= super::events::PENDING_MAX && max_recipients <= 8192, "{receipt}");
    assert!(ordered, "each listener gets each fire once, in fire order: {receipt}");
    assert!(per_owner.values().all(|n| n.as_u64() == Some(accepted as u64)), "{receipt}");
    assert_eq!(accepted, total, "every fire within the 3600-a-minute budget is accepted: {receipt}");
}

#[test]
fn the_full_outbox_refusals_read_cleanly() {
    let src = include_str!("events.rs");
    assert!(src.contains("has 128 pending fires") && !src.contains("has128"), "a space between the word and the number");
    assert!(src.contains("has 8192 pending") && !src.contains("has8192"));
}
