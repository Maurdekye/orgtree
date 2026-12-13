//! Real-PG tests for V1/4.x per-org headless mode (docket
//! standalone-headless-engines-tell-agents-not-to-a; USER 2026-12-13 m270a9ee89e3e +
//! m332e1514abb2; coordinator Q1-Q5 rulings maef681fe6e3e).
//!
//! Synthetic PG fixture: run one test at a time (`--test-threads=1 --ignored`)
//! against a throwaway database named and owned `headless_fixture`
//! (ORGTREE_HEADLESS_TEST_URL, ORGTREE_HEADLESS_TEST_ROOT). No CLI is launched
//! (`keep_warm: false`) and no real provider or live org data is touched.

use std::sync::Arc;
use std::time::Duration;

use arc_swap::ArcSwap;
use axum::extract::{Path, State};
use axum::Json;
use serde_json::{json, Map, Value};
use tokio::sync::{mpsc, oneshot};
use tokio_postgres::NoTls;
use tokio_util::sync::CancellationToken;

use crate::domain::{asks, audiences, docs, mail};
use crate::engine::Engine;
use crate::orgs::OrgHandle;
use crate::runtime::{self, AgentHandle, AgentMsg, Caller};

struct World {
    e: Arc<Engine>,
    org: Arc<OrgHandle>,
    top_id: i64,
    sub_id: i64,
    project_id: i64,
}

#[nolog]
async fn setup(standalone: bool, org_settings: Value) -> World {
    let url = std::env::var("ORGTREE_HEADLESS_TEST_URL").expect("explicit synthetic fixture URL");
    let cfg: tokio_postgres::Config = url.parse().unwrap();
    assert_eq!(cfg.get_dbname(), Some("headless_fixture"));
    assert_eq!(cfg.get_user(), Some("headless_fixture"));
    let (mut client, connection) = cfg.connect(NoTls).await.unwrap();
    tokio::spawn(async move { let _ = connection.await; });
    client
        .batch_execute("DROP SCHEMA IF EXISTS ot CASCADE; DROP TABLE IF EXISTS public.ot_migrations")
        .await
        .unwrap();
    crate::migrate::run(&mut client, &|_| {}).await.unwrap();
    let org_id: i64 = client
        .query_one(
            "INSERT INTO ot.orgs(uuid, slug, name, settings) VALUES(gen_random_uuid(), 'headless-fixture', 'Headless Fixture', $1) RETURNING id",
            &[&org_settings],
        )
        .await
        .unwrap()
        .get(0);
    let top_scope = json!({
        "tools": {
            "bash": true, "edit": true, "web": false, "subagents": true, "mcp": [],
            "orgtree_disabled": true
        }
    });
    let sub_scope = json!({
        "tools": {
            "bash": true, "edit": true, "web": false, "subagents": false, "mcp": [],
            "orgtree_disabled": true
        }
    });
    let top_id: i64 = client
        .query_one(
            "INSERT INTO ot.agents(org_id, name, kind, parent_id, tier, state, born, grant_credits, scope)
             VALUES($1, 'lead', 'agent', NULL, 'sol', 'live', '2026-12-13', 10, $2) RETURNING id",
            &[&org_id, &top_scope],
        )
        .await
        .unwrap()
        .get(0);
    let sub_id: i64 = client
        .query_one(
            "INSERT INTO ot.agents(org_id, name, kind, parent_id, tier, state, born, grant_credits, scope)
             VALUES($1, 'worker', 'agent', $2, 'sol', 'live', '2026-12-13', 2, $3) RETURNING id",
            &[&org_id, &top_id, &sub_scope],
        )
        .await
        .unwrap()
        .get(0);
    let project_id: i64 = client
        .query_one(
            "INSERT INTO ot.agents(org_id, name, kind, parent_id, tier, state, born)
             VALUES($1, 'alpha', 'project', $2, 'project', 'live', '2026-12-13') RETURNING id",
            &[&org_id, &top_id],
        )
        .await
        .unwrap()
        .get(0);

    let root = std::path::PathBuf::from(
        std::env::var("ORGTREE_HEADLESS_TEST_ROOT").expect("owned engine root"),
    );
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let mut engine = Engine::for_tests(root);
    {
        let eng = Arc::get_mut(&mut engine).unwrap();
        eng.cfg.standalone = standalone;
        eng.settings = crate::settings::AppSettings::new(json!({ "keep_warm": false }));
        let mgr = deadpool_postgres::Manager::from_config(
            cfg,
            NoTls,
            deadpool_postgres::ManagerConfig {
                recycling_method: deadpool_postgres::RecyclingMethod::Fast,
            },
        );
        eng.db = deadpool_postgres::Pool::builder(mgr)
            .max_size(8)
            .runtime(deadpool_postgres::Runtime::Tokio1)
            .build()
            .unwrap();
    }
    crate::orgs::load_all(&engine).await.unwrap();
    let org = engine.orgs.by_id(org_id).expect("org loaded via load_all");
    World { e: engine, org, top_id, sub_id, project_id }
}

#[nolog]
async fn settings_group(e: &Engine, org_id: i64) -> Value {
    let client = e.db.get().await.unwrap();
    let r = client
        .query_one(
            "SELECT id, slug, name, settings, killswitch FROM ot.orgs WHERE id = $1",
            &[&org_id],
        )
        .await
        .unwrap();
    let org = json!({
        "id": r.get::<_, i64>(0),
        "slug": r.get::<_, String>(1),
        "name": r.get::<_, String>(2),
        "settings": r.get::<_, Value>(3),
        "killswitch": r.get::<_, Option<Value>>(4).unwrap_or(Value::Null),
    });
    crate::feed::groups::group(e, &client, &org, "settings").await.unwrap()
}

#[nolog]
async fn save(e: &Arc<Engine>, slug: &str, body: Value) -> Value {
    let map: Map<String, Value> = serde_json::from_value(body).unwrap();
    crate::http::settings::save_org(State(e.clone()), Path(slug.into()), Json(map))
        .await
        .unwrap()
        .0
}

#[tokio::test]
#[ignore]
async fn headless_settings_standalone_defaults_couplings_warnings_and_reconfigure() {
    // 1. Existing standalone org with no stored headless key defaults ON (USER m332e1514abb2).
    let w = setup(true, json!({})).await;
    assert_eq!(settings_group(&w.e, w.org.id).await["headless"], json!(true));

    // Imported 3.x org with explicit null also defaults ON on standalone.
    w.e.db
        .get()
        .await
        .unwrap()
        .execute("UPDATE ot.orgs SET settings = '{\"headless\": null}'::jsonb WHERE id = $1", &[&w.org.id])
        .await
        .unwrap();
    assert_eq!(settings_group(&w.e, w.org.id).await["headless"], json!(true));

    // Register a synthetic agent mailbox channel to observe AgentMsg::Reconfigured.
    let (tx, mut rx) = mpsc::unbounded_channel();
    w.e.agents.map.pin().insert(
        w.top_id,
        Arc::new(AgentHandle {
            id: w.top_id,
            org_id: w.org.id,
            tx,
            view: ArcSwap::from_pointee(Value::Null),
            helpers: ArcSwap::from_pointee(json!({"count":0,"items":[],"truncated":false})),
        }),
    );

    // Turning headless OFF persists false, emits V1 inbox-review warning, and reconfigures agents.
    let off = save(&w.e, &w.org.slug, json!({ "headless": false })).await;
    let warnings: Vec<String> = off["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v.as_str().map(str::to_owned))
        .collect();
    assert!(
        warnings.iter().any(|m| m.contains("headless off") && m.contains("user inbox")),
        "expected V1 headless-off warning, got {warnings:?}"
    );
    assert_eq!(settings_group(&w.e, w.org.id).await["headless"], json!(false));
    let env = rx.try_recv().expect("toggling headless OFF must send AgentMsg::Reconfigured");
    assert!(matches!(env.msg, AgentMsg::Reconfigured));

    // Disable auto_resume while headless is off, then turn headless ON -> auto_resume forced ON + warning + reconfigure.
    let _ = save(&w.e, &w.org.slug, json!({ "auto_resume": false })).await;
    assert!(rx.try_recv().is_err(), "auto_resume alone should not reconfigure");
    let on = save(&w.e, &w.org.slug, json!({ "headless": true })).await;
    let warnings: Vec<String> = on["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v.as_str().map(str::to_owned))
        .collect();
    assert!(
        warnings.iter().any(|m| m.contains("auto-resume forced ON")),
        "expected auto-resume forced ON warning, got {warnings:?}"
    );
    let sg = settings_group(&w.e, w.org.id).await;
    assert_eq!(sg["headless"], json!(true));
    assert_eq!(sg["auto_resume"], json!(true));
    let env = rx.try_recv().expect("toggling headless ON must send AgentMsg::Reconfigured");
    assert!(matches!(env.msg, AgentMsg::Reconfigured));

    // Creating a new org on standalone explicitly persists settings.headless = true.
    let create_req: crate::http::orgops::CreateOrg =
        serde_json::from_value(json!({ "name": "New Standalone Org" })).unwrap();
    let _ = crate::http::orgops::create(State(w.e.clone()), Json(create_req)).await.unwrap();
    let stored: Value = w
        .e
        .db
        .get()
        .await
        .unwrap()
        .query_one("SELECT settings FROM ot.orgs WHERE slug = 'new-standalone-org'", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(stored["headless"], json!(true), "standalone create_org must persist headless: true");

    // 2. Desktop engine: existing org with {} defaults OFF, create_org leaves headless absent/false.
    let wd = setup(false, json!({})).await;
    assert_eq!(settings_group(&wd.e, wd.org.id).await["headless"], json!(false));
    let create_desktop: crate::http::orgops::CreateOrg =
        serde_json::from_value(json!({ "name": "New Desktop Org" })).unwrap();
    let _ = crate::http::orgops::create(State(wd.e.clone()), Json(create_desktop)).await.unwrap();
    let stored_desktop: Value = wd
        .e
        .db
        .get()
        .await
        .unwrap()
        .query_one("SELECT settings FROM ot.orgs WHERE slug = 'new-desktop-org'", &[])
        .await
        .unwrap()
        .get(0);
    assert_ne!(stored_desktop["headless"], json!(true));
}

#[tokio::test]
#[ignore]
async fn headless_gates_user_bound_tools_and_keeps_subordinate_routing_and_project_present() {
    // Test on standalone with absent key (default ON) to exercise the live standalone default too.
    let w = setup(true, json!({})).await;
    let _ = w.project_id;
    let top_asker = asks::asker(&w.e, w.org.id, w.top_id).await.unwrap();
    let sub_asker = asks::asker(&w.e, w.org.id, w.sub_id).await.unwrap();

    // Q2: top-level user-bound asks, credit requests, and scope requests auto-deny.
    let err = asks::ask(&w.e, &w.org, &top_asker, &json!({ "question": "Proceed?" })).await.unwrap_err();
    assert!(err.to_string().contains("HEADLESS"), "unexpected ask error: {err}");

    let err = asks::request_credits(&w.e, &w.org, &top_asker, 20.0, "need seats").await.unwrap_err();
    assert!(err.to_string().contains("HEADLESS"), "unexpected credit error: {err}");

    let err = asks::request_scope(
        &w.e,
        &w.org,
        &top_asker,
        &[json!({ "kind": "tool", "tool": "web" })],
        "need web",
    )
    .await
    .unwrap_err();
    assert!(err.to_string().contains("HEADLESS"), "unexpected scope error: {err}");

    // Q2: subordinates without user audience STILL route asks and scope requests to their superior.
    let sub_ask_ok = asks::ask(&w.e, &w.org, &sub_asker, &json!({ "question": "Which branch?" }))
        .await
        .expect("subordinate ask must route to superior even in headless mode");
    assert!(sub_ask_ok.contains("superior lead"), "got: {sub_ask_ok}");

    let sub_scope_ok = asks::request_scope(
        &w.e,
        &w.org,
        &sub_asker,
        &[json!({ "kind": "tool", "tool": "web" })],
        "need web",
    )
    .await
    .expect("subordinate scope request must route to superior even in headless mode");
    assert!(sub_scope_ok.contains("superior lead"), "got: {sub_scope_ok}");

    // Q2: user audience requests auto-deny.
    let err = audiences::request(&w.e, &w.org, (w.sub_id, "worker"), None, "user", "direct contact")
        .await
        .unwrap_err();
    assert!(err.to_string().contains("HEADLESS"), "unexpected audience error: {err}");

    // Q3: user-level present auto-denies without pointing docs at send_file; project present succeeds.
    let top_pres = docs::presenter(&w.e, &w.org, w.top_id).await.unwrap();
    let err = docs::present(&w.e, &w.org, &top_pres, &json!({ "title": "Report", "body": "# Hi" }))
        .await
        .unwrap_err();
    let msg = err.to_string();
    assert!(msg.contains("HEADLESS"), "unexpected present error: {msg}");
    assert!(!msg.contains("orgtree_send_file"), "present refusal must not point docs at send_file: {msg}");

    let (proj_text, _) = docs::present(
        &w.e,
        &w.org,
        &top_pres,
        &json!({ "title": "Project Report", "body": "# Hi", "project": "alpha" }),
    )
    .await
    .expect("project presentation must stay allowed in headless mode");
    assert!(proj_text.contains("alpha") || proj_text.contains("Presented"), "got: {proj_text}");

    // Q1: agent mail to 'user' is stored (audit record) with V1 headless warning.
    let out = mail::Outgoing::new(
        mail::From::Agent { id: w.top_id, name: "lead".into(), generation: 1 },
        "user",
        "Audit note from headless org",
    );
    let sent = mail::send(&w.e, w.org.id, out).await.expect("mail to user must be stored with warning");
    assert!(
        sent.delivery.contains("HEADLESS") && sent.delivery.contains("no reply is coming"),
        "expected V1 headless delivery warning, got: {}",
        sent.delivery
    );

    // Q2: user-bound native questions & MCP elicitations decline immediately (never wait 5 min).
    let stop = CancellationToken::new();
    let top_caller = Caller {
        org_id: w.org.id,
        org_slug: w.org.slug.clone(),
        agent_id: w.top_id,
        name: "lead".into(),
    };
    let nq_params = json!({
        "questions": [{ "question": "Approve?", "options": [{ "label": "Yes" }, { "label": "No" }] }]
    });
    let nq_reply = tokio::time::timeout(
        Duration::from_millis(500),
        runtime::native_questions::request(
            &w.e,
            &top_caller,
            runtime::native_questions::Harness::Claude,
            &nq_params,
            uuid::Uuid::new_v4(),
            &stop,
        ),
    )
    .await
    .expect("headless user-bound native question must decline immediately without waiting");
    assert!(!nq_reply.approved);
    assert!(nq_reply.reason.contains("HEADLESS"), "got: {}", nq_reply.reason);

    let sub_caller = Caller {
        org_id: w.org.id,
        org_slug: w.org.slug.clone(),
        agent_id: w.sub_id,
        name: "worker".into(),
    };
    let sub_nq = tokio::time::timeout(
        Duration::from_millis(500),
        runtime::native_questions::request(
            &w.e,
            &sub_caller,
            runtime::native_questions::Harness::Claude,
            &nq_params,
            uuid::Uuid::new_v4(),
            &stop,
        ),
    )
    .await
    .expect("subordinate native question must route immediately");
    assert!(!sub_nq.approved);
    assert!(sub_nq.reason.contains("superior lead"), "got: {}", sub_nq.reason);

    let elicit_params = json!({
        "serverName": "synthetic-mcp",
        "threadId": "t1",
        "message": "Allow action?",
        "requestedSchema": { "type": "object", "properties": { "ok": { "type": "boolean" } }, "required": ["ok"] }
    });
    let elicit = tokio::time::timeout(
        Duration::from_millis(500),
        runtime::elicitation::request(&w.e, &top_caller, &elicit_params, &stop),
    )
    .await
    .expect("headless MCP elicitation must decline immediately without waiting");
    assert_eq!(elicit, json!({ "action": "decline" }));

    // Flipping headless OFF restores normal user-bound behavior.
    let _ = save(&w.e, &w.org.slug, json!({ "headless": false })).await;
    let top_asker_off = asks::asker(&w.e, w.org.id, w.top_id).await.unwrap();
    let ask_ok = asks::ask(&w.e, &w.org, &top_asker_off, &json!({ "question": "Now visible?" }))
        .await
        .expect("ask should work once headless is turned off");
    assert!(ask_ok.contains("user's desk"), "got: {ask_ok}");
    let out_off = mail::Outgoing::new(
        mail::From::Agent { id: w.top_id, name: "lead".into(), generation: 1 },
        "user",
        "Normal desktop mail",
    );
    let sent_off = mail::send(&w.e, w.org.id, out_off).await.unwrap();
    assert_eq!(sent_off.delivery, "delivered to your inbox");
}

#[tokio::test]
#[ignore]
async fn headless_agent_prompt_via_context_inspect() {
    let w = setup(true, json!({})).await;
    let actor = runtime::actor(&w.e, w.org.id, w.top_id);
    let (tx, rx) = oneshot::channel();
    assert!(actor.send(AgentMsg::Context { last_sent: false, reply: tx }));
    let full = tokio::time::timeout(Duration::from_secs(10), rx).await.unwrap().unwrap().unwrap();
    let items = full["items"].as_array().unwrap();
    let headless_seg = items.iter().find(|it| it["origin"] == "rules.headless");
    assert!(headless_seg.is_some(), "headless standalone org must emit rules.headless segment");
    let joined: String = items
        .iter()
        .filter(|it| it["part"] == "system_prompt")
        .filter_map(|it| it["text"].as_str())
        .collect();
    assert!(joined.contains("HEADLESS MODE"), "missing HEADLESS MODE banner");
    assert!(joined.contains("@net:"), "missing @net: guidance");
    assert!(joined.contains("org.md"), "missing org.md authority guidance");
    assert!(
        !joined.contains("send your actual results in an orgtree_message to 'user'"),
        "headless top-level prompt must not instruct agents to mail results to 'user'"
    );

    // Turn headless OFF and re-inspect: rules.headless disappears and desktop prompt returns.
    let _ = save(&w.e, &w.org.slug, json!({ "headless": false })).await;
    let (tx2, rx2) = oneshot::channel();
    assert!(actor.send(AgentMsg::Context { last_sent: false, reply: tx2 }));
    let full2 = tokio::time::timeout(Duration::from_secs(10), rx2).await.unwrap().unwrap().unwrap();
    let items2 = full2["items"].as_array().unwrap();
    assert!(
        items2.iter().all(|it| it["origin"] != "rules.headless"),
        "headless-off org must not emit rules.headless segment"
    );
    let joined2: String = items2
        .iter()
        .filter(|it| it["part"] == "system_prompt")
        .filter_map(|it| it["text"].as_str())
        .collect();
    assert!(
        joined2.contains("send your actual results in an orgtree_message to 'user'"),
        "desktop top-level prompt must keep exact desktop status wording"
    );

    let (stop_tx, stop_rx) = oneshot::channel();
    actor.send(AgentMsg::Stop(stop_tx));
    let _ = tokio::time::timeout(Duration::from_secs(5), stop_rx).await;
    w.e.shutdown.cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore]
async fn headless_elicitation_follows_committed_mode_across_interleaved_settings_writes() {
    let w = setup(false, json!({})).await;
    let top_caller = Caller {
        org_id: w.org.id,
        org_slug: w.org.slug.clone(),
        agent_id: w.top_id,
        name: "lead".into(),
    };
    let elicit_params = json!({
        "serverName": "synthetic-mcp",
        "threadId": "t-race",
        "message": "Allow action?",
        "requestedSchema": { "type": "object", "properties": { "ok": { "type": "boolean" } }, "required": ["ok"] }
    });
    let stop = CancellationToken::new();

    // 1. Deterministic committed-vs-stale-cache check (OFF -> ON):
    // Commit headless: true in PostgreSQL without touching the in-memory handle,
    // reproducing the exact state left when an earlier OFF save publishes after a
    // newer ON save commits (or before the ON save's post-commit publish runs).
    w.e.db
        .get()
        .await
        .unwrap()
        .execute(
            "UPDATE ot.orgs SET settings = settings || '{\"headless\": true}'::jsonb, row_version = row_version + 1 WHERE id = $1",
            &[&w.org.id],
        )
        .await
        .unwrap();
    let res = tokio::time::timeout(
        Duration::from_millis(500),
        runtime::elicitation::request(&w.e, &top_caller, &elicit_params, &stop),
    )
    .await
    .expect("MCP elicitation must follow committed headless=true in PostgreSQL, not a stale cache");
    assert_eq!(res, json!({ "action": "decline" }));
    assert!(w.e.elicitations.cards(w.org.id).is_empty(), "headless elicitation must create no user card");

    // 2. Real interleaved concurrent save_org writes on a multi-threaded Tokio runtime:
    // Save A (unrelated setting while OFF) overlaps Save B (headless: true).
    for round in 0..10 {
        let _ = save(&w.e, &w.org.slug, json!({ "headless": false, "auto_resume": true })).await;
        let e_a = w.e.clone();
        let slug_a = w.org.slug.clone();
        let e_b = w.e.clone();
        let slug_b = w.org.slug.clone();
        let t_a = tokio::spawn(async move {
            save(&e_a, &slug_a, json!({ "auto_resume": false })).await
        });
        let t_b = tokio::spawn(async move {
            save(&e_b, &slug_b, json!({ "headless": true })).await
        });
        let (r_a, r_b) = tokio::join!(t_a, t_b);
        r_a.unwrap();
        r_b.unwrap();

        let committed_raw: Value = w
            .e
            .db
            .get()
            .await
            .unwrap()
            .query_one("SELECT settings FROM ot.orgs WHERE id = $1", &[&w.org.id])
            .await
            .unwrap()
            .get(0);
        assert!(
            crate::feed::groups::org_headless(&committed_raw, false),
            "round {round}: committed headless must be true"
        );
        let asker = asks::asker(&w.e, w.org.id, w.top_id).await.unwrap();
        assert!(asker.org_headless, "round {round}: orgtree_ask must see headless=true");
        let elicit = tokio::time::timeout(
            Duration::from_millis(500),
            runtime::elicitation::request(&w.e, &top_caller, &elicit_params, &stop),
        )
        .await
        .unwrap_or_else(|_| panic!("round {round}: elicitation hung after interleaved settings writes"));
        assert_eq!(elicit, json!({ "action": "decline" }), "round {round}");
        assert!(w.e.elicitations.cards(w.org.id).is_empty(), "round {round}: no card should open");
    }

    // 3. Reverse direction (ON -> OFF committed in PostgreSQL): elicitation opens a real card and resolves.
    w.e.db
        .get()
        .await
        .unwrap()
        .execute(
            "UPDATE ot.orgs SET settings = settings || '{\"headless\": false}'::jsonb, row_version = row_version + 1 WHERE id = $1",
            &[&w.org.id],
        )
        .await
        .unwrap();
    let e_wait = w.e.clone();
    let caller_wait = top_caller.clone();
    let params_wait = elicit_params.clone();
    let stop_wait = stop.clone();
    let waiter = tokio::spawn(async move {
        runtime::elicitation::request(&e_wait, &caller_wait, &params_wait, &stop_wait).await
    });
    let card_id = tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            let cards = w.e.elicitations.cards(w.org.id);
            if let Some(id) = cards.first().and_then(|c| c["id"].as_str()).map(str::to_owned) {
                break id;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("elicitation must open a card once headless=false is committed in PostgreSQL");
    w.e.elicitations
        .resolve(w.org.id, &card_id, &json!({ "action": "accept", "content": { "ok": true } }))
        .unwrap();
    let accepted = tokio::time::timeout(Duration::from_secs(2), waiter).await.unwrap().unwrap();
    assert_eq!(accepted, json!({ "action": "accept", "content": { "ok": true } }));
    assert!(w.e.elicitations.cards(w.org.id).is_empty());
}
