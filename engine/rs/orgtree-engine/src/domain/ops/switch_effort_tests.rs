//! GitHub #11 (USER 2026-12-14 m1e9ffb5361bc): switching a seat onto a tier or
//! model version whose offered efforts do not include its stored explicit effort
//! clamps and stores the closest supported level (`catalog::launch_effort`, the
//! same clamp used for `sent_as`), reports `effort_adjusted: {from, to}`, and
//! notes the adjustment in notices to the seat and its superior/owner.
//! Inherited effort stays inherited; explicit unsupported `retool` keeps refusing.

use super::*;
use crate::providers::{CliStatus, State};
use crate::runtime::Caller;

fn names(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

async fn setup_fixture(slug: &str, org_settings: Value) -> (tokio_postgres::Client, Arc<Engine>, Arc<OrgHandle>, i64) {
    let url = std::env::var("ORGTREE_ORGINBOX_TEST_URL").expect("explicit synthetic fixture URL");
    let cfg: tokio_postgres::Config = url.parse().unwrap();
    assert_eq!(cfg.get_dbname(), Some("orginbox_queue_fixture"));
    assert_eq!(cfg.get_user(), Some("orginbox_queue_fixture"));
    let (mut c, connection) = cfg.connect(tokio_postgres::NoTls).await.unwrap();
    tokio::spawn(async move {
        let _ = connection.await;
    });
    c.batch_execute("DROP SCHEMA IF EXISTS ot CASCADE; DROP TABLE IF EXISTS public.ot_migrations")
        .await
        .unwrap();
    crate::migrate::run(&mut c, &|_| {}).await.unwrap();

    let root = std::path::PathBuf::from(std::env::var("ORGTREE_ORGINBOX_TEST_ROOT").expect("owned engine root"));
    let mut engine = Engine::for_tests(root);
    let mgr = deadpool_postgres::Manager::from_config(
        cfg,
        tokio_postgres::NoTls,
        deadpool_postgres::ManagerConfig { recycling_method: deadpool_postgres::RecyclingMethod::Fast },
    );
    Arc::get_mut(&mut engine).unwrap().db = deadpool_postgres::Pool::builder(mgr)
        .max_size(8)
        .runtime(deadpool_postgres::Runtime::Tokio1)
        .build()
        .unwrap();

    let org_id: i64 = c
        .query_one(
            "INSERT INTO ot.orgs(uuid,slug,name,settings) VALUES(gen_random_uuid(),$1,'Switch Effort Org',$2) RETURNING id",
            &[&slug, &org_settings],
        )
        .await
        .unwrap()
        .get(0);
    let org = crate::orgs::provisional(org_id, slug.into(), slug.into(), "Switch Effort Org".into());
    engine.orgs.insert(org.clone());

    let exe = Some(std::env::current_exe().unwrap());
    let mut st = State { probed: true, ..Default::default() };
    st.claude = CliStatus { installed: true, connected: true, path: exe.clone(), ..Default::default() };
    st.codex = CliStatus { installed: true, connected: true, path: exe.clone(), ..Default::default() };
    st.agy = CliStatus { installed: true, connected: true, path: exe, ..Default::default() };
    st.agy_signed_out = Some(false);
    st.codex_efforts.insert("gpt-6.3-astra".into(), names(&["low", "medium", "high", "xhigh", "max", "persistent"]));
    st.codex_efforts.insert("gpt-6.2-astra".into(), names(&["low", "medium", "high", "xhigh", "max"]));
    st.codex_efforts.insert("gpt-6.2-sol".into(), names(&["minimal", "low", "medium", "high", "xhigh"]));
    st.codex_efforts.insert("gpt-6.1-sol".into(), names(&["minimal", "low", "medium", "high", "xhigh"]));
    engine.providers.state.store(Arc::new(st));
    crate::providers::seed_agy_models_for_tests(&engine, vec!["gemini-4-neon".into(), "gemini-4-neon-high".into()]);
    assert!(crate::providers::agy_offered(&engine, "neon"), "fixture must offer neon");

    (c, engine, org, org_id)
}

async fn agent_id(c: &tokio_postgres::Client, org_id: i64, name: &str) -> i64 {
    c.query_one("SELECT id FROM ot.agents WHERE org_id = $1 AND name = $2", &[&org_id, &name])
        .await
        .unwrap()
        .get(0)
}

async fn stored_scope(c: &tokio_postgres::Client, org_id: i64, name: &str) -> Value {
    c.query_one("SELECT scope FROM ot.agents WHERE org_id = $1 AND name = $2", &[&org_id, &name])
        .await
        .unwrap()
        .get(0)
}

async fn stored_tier(c: &tokio_postgres::Client, org_id: i64, name: &str) -> String {
    c.query_one("SELECT tier FROM ot.agents WHERE org_id = $1 AND name = $2", &[&org_id, &name])
        .await
        .unwrap()
        .get(0)
}

async fn inspect_node(engine: &Arc<Engine>, caller: &Caller, name: &str) -> Value {
    let (ok, text) = crate::tools::call_tool(engine, caller, "orgtree_state_inspect", &json!({}), None).await;
    assert!(ok, "orgtree_state_inspect failed: {text}");
    let body: Value = serde_json::from_str(&text).unwrap();
    body["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["name"] == name)
        .cloned()
        .unwrap_or_else(|| panic!("node {name} missing from state_inspect: {body}"))
}

async fn rendered_notices(c: &tokio_postgres::Client, org_id: i64, recipient_id: i64) -> Vec<String> {
    let rows = c
        .query(
            "SELECT to_jsonb(m) FROM ot.mail m WHERE org_id = $1 AND recipient_agent_id = $2 ORDER BY id",
            &[&org_id, &recipient_id],
        )
        .await
        .unwrap();
    let mails: Vec<crate::runtime::prompt::Mail> = rows
        .iter()
        .map(|r| crate::runtime::actor::mail_of(&r.get::<_, Value>(0)))
        .collect();
    crate::runtime::envelope::split_notices(&mails, None)
        .0
        .into_iter()
        .map(|(_, text)| text)
        .collect()
}

fn mentions_adjustment(notices: &[String], from: &str, to: &str) -> bool {
    notices
        .iter()
        .any(|t| t.to_lowercase().contains("effort") && t.contains(from) && t.contains(to))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
async fn switch_model_astra_persistent_and_max_to_neon_clamps_stored_effort_and_reports_it() {
    let (c, engine, org, org_id) = setup_fixture("sw-eff-neon", json!({})).await;

    run(&engine, &org, Actor::User, &json!({
        "op": "hire", "name": "boss", "tier": "astra", "grant": 64, "charter": "Lead.", "org_visibility": "full"
    })).await.unwrap();
    let boss_id = agent_id(&c, org_id, "boss").await;
    let caller = Caller { org_id, org_slug: "sw-eff-neon".into(), agent_id: boss_id, name: "boss".into() };

    run(&engine, &org, Actor::User, &json!({
        "op": "hire", "name": "astra-pers", "tier": "astra", "parent": "boss", "grant": 0,
        "charter": "Deep work.", "effort": "persistent"
    })).await.unwrap();
    run(&engine, &org, Actor::User, &json!({
        "op": "hire", "name": "astra-max", "tier": "astra", "parent": "boss", "grant": 0,
        "charter": "Max work.", "effort": "max"
    })).await.unwrap();
    let pers_id = agent_id(&c, org_id, "astra-pers").await;
    let max_id = agent_id(&c, org_id, "astra-max").await;

    // 1. Astra `persistent` -> Neon via superior agent (`orgtree_switch_model` path).
    let r_pers = run(&engine, &org, Actor::Agent { id: boss_id, name: "boss".into() }, &json!({
        "op": "switch_model", "node": "astra-pers", "tier": "neon"
    })).await.unwrap();
    assert_eq!(
        r_pers["effort_adjusted"],
        json!({ "from": "persistent", "to": "xhigh" }),
        "switch_model result must report effort_adjusted for persistent -> xhigh: {r_pers}"
    );
    assert_eq!(stored_scope(&c, org_id, "astra-pers").await["effort"], json!("xhigh"));
    assert_eq!(
        inspect_node(&engine, &caller, "astra-pers").await["effort"],
        json!({ "level": "xhigh", "source": "explicit" }),
        "state_inspect must show stored == sent (no sent_as)"
    );
    let pers_notices = rendered_notices(&c, org_id, pers_id).await;
    assert!(
        mentions_adjustment(&pers_notices, "persistent", "xhigh"),
        "seat notices must report persistent -> xhigh: {pers_notices:?}"
    );

    // 2. Astra `max` -> Neon via user so BOTH seat and its superior (`boss`) get switch notices.
    let r_max = run(&engine, &org, Actor::User, &json!({
        "op": "switch_model", "node": "astra-max", "tier": "neon"
    })).await.unwrap();
    assert_eq!(
        r_max["effort_adjusted"],
        json!({ "from": "max", "to": "xhigh" }),
        "switch_model result must report effort_adjusted for max -> xhigh: {r_max}"
    );
    assert_eq!(stored_scope(&c, org_id, "astra-max").await["effort"], json!("xhigh"));
    assert_eq!(
        inspect_node(&engine, &caller, "astra-max").await["effort"],
        json!({ "level": "xhigh", "source": "explicit" }),
        "state_inspect must show stored == sent (no sent_as)"
    );
    let max_notices = rendered_notices(&c, org_id, max_id).await;
    assert!(
        mentions_adjustment(&max_notices, "max", "xhigh"),
        "seat notices must report max -> xhigh: {max_notices:?}"
    );
    let boss_notices = rendered_notices(&c, org_id, boss_id).await;
    assert!(
        mentions_adjustment(&boss_notices, "max", "xhigh"),
        "owner/superior notice must report max -> xhigh: {boss_notices:?}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
async fn switch_model_same_provider_astra_persistent_to_sol_clamps_and_notifies_seat_and_parent() {
    let (c, engine, org, org_id) = setup_fixture("sw-eff-sol", json!({})).await;

    run(&engine, &org, Actor::User, &json!({
        "op": "hire", "name": "boss", "tier": "astra", "grant": 64, "charter": "Lead.", "org_visibility": "full"
    })).await.unwrap();
    let boss_id = agent_id(&c, org_id, "boss").await;
    let caller = Caller { org_id, org_slug: "sw-eff-sol".into(), agent_id: boss_id, name: "boss".into() };

    run(&engine, &org, Actor::User, &json!({
        "op": "hire", "name": "astra-sol", "tier": "astra", "parent": "boss", "grant": 0,
        "charter": "Worker.", "effort": "persistent"
    })).await.unwrap();
    let worker_id = agent_id(&c, org_id, "astra-sol").await;

    let r = run(&engine, &org, Actor::User, &json!({
        "op": "switch_model", "node": "astra-sol", "tier": "sol"
    })).await.unwrap();
    assert_eq!(r["effort_adjusted"], json!({ "from": "persistent", "to": "xhigh" }), "{r}");
    assert_eq!(stored_scope(&c, org_id, "astra-sol").await["effort"], json!("xhigh"));
    assert_eq!(
        inspect_node(&engine, &caller, "astra-sol").await["effort"],
        json!({ "level": "xhigh", "source": "explicit" })
    );
    let seat_notices = rendered_notices(&c, org_id, worker_id).await;
    assert!(
        mentions_adjustment(&seat_notices, "persistent", "xhigh"),
        "same-provider seat notices must report persistent -> xhigh: {seat_notices:?}"
    );
    let boss_notices = rendered_notices(&c, org_id, boss_id).await;
    assert!(
        mentions_adjustment(&boss_notices, "persistent", "xhigh"),
        "same-provider owner/superior notices must report persistent -> xhigh: {boss_notices:?}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
async fn model_version_pin_clamps_explicit_effort_across_switch_retool_and_desktop_scope() {
    let (c, engine, org, org_id) = setup_fixture("sw-eff-ver", json!({})).await;

    run(&engine, &org, Actor::User, &json!({
        "op": "hire", "name": "boss", "tier": "astra", "grant": 64, "charter": "Lead.", "org_visibility": "full"
    })).await.unwrap();
    let boss_id = agent_id(&c, org_id, "boss").await;
    let caller = Caller { org_id, org_slug: "sw-eff-ver".into(), agent_id: boss_id, name: "boss".into() };

    for name in ["pin-switch", "pin-retool", "pin-desktop"] {
        run(&engine, &org, Actor::User, &json!({
            "op": "hire", "name": name, "tier": "astra", "parent": "boss", "grant": 0,
            "charter": "Pinned.", "effort": "persistent"
        })).await.unwrap();
    }
    let sw_id = agent_id(&c, org_id, "pin-switch").await;
    let desk_id = agent_id(&c, org_id, "pin-desktop").await;

    // 1. switch_model same-tier model_version pin (Astra 6.3 -> 6.2).
    let r_sw = run(&engine, &org, Actor::User, &json!({
        "op": "switch_model", "node": "pin-switch", "tier": "astra", "model_version": "6.2"
    })).await.unwrap();
    assert_eq!(r_sw["effort_adjusted"], json!({ "from": "persistent", "to": "max" }), "{r_sw}");
    assert_eq!(stored_scope(&c, org_id, "pin-switch").await["effort"], json!("max"));
    assert_eq!(
        inspect_node(&engine, &caller, "pin-switch").await["effort"],
        json!({ "level": "max", "source": "explicit" })
    );
    let sw_notices = rendered_notices(&c, org_id, sw_id).await;
    assert!(
        mentions_adjustment(&sw_notices, "persistent", "max"),
        "version switch notice must report persistent -> max: {sw_notices:?}"
    );

    // 2. retool model_version pin (delegates to switch_model).
    let r_rt = run(&engine, &org, Actor::User, &json!({
        "op": "retool", "node": "pin-retool", "model_version": "6.2"
    })).await.unwrap();
    assert_eq!(r_rt["effort_adjusted"], json!({ "from": "persistent", "to": "max" }), "{r_rt}");
    assert_eq!(stored_scope(&c, org_id, "pin-retool").await["effort"], json!("max"));

    // 3. Desktop settings scope save pinning model_version without effort.
    let mut client = engine.db.get().await.unwrap();
    let tx = client.transaction().await.unwrap();
    let sfx = crate::http::nodes::apply_user_scope_in_tx(
        &engine, &org, &tx, "pin-desktop", &json!({ "model_version": "6.2" }), None,
    ).await.unwrap();
    tx.commit().await.unwrap();
    drop(client);
    let r_desk = crate::http::nodes::apply_scope_effects(&engine, &org, sfx).await;
    assert_eq!(r_desk["effort_adjusted"], json!({ "from": "persistent", "to": "max" }), "{r_desk}");
    assert_eq!(stored_scope(&c, org_id, "pin-desktop").await["effort"], json!("max"));
    let desk_notices = rendered_notices(&c, org_id, desk_id).await;
    assert!(
        mentions_adjustment(&desk_notices, "persistent", "max"),
        "desktop version pin notice must report persistent -> max: {desk_notices:?}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
async fn rehire_with_new_tier_or_version_clamps_stored_explicit_effort_unless_explicitly_supplied() {
    let (c, engine, org, org_id) = setup_fixture("sw-eff-rehire", json!({})).await;

    run(&engine, &org, Actor::User, &json!({
        "op": "hire", "name": "boss", "tier": "astra", "grant": 64, "charter": "Lead.", "org_visibility": "full"
    })).await.unwrap();
    let boss_id = agent_id(&c, org_id, "boss").await;
    let caller = Caller { org_id, org_slug: "sw-eff-rehire".into(), agent_id: boss_id, name: "boss".into() };

    for name in ["rh-neon", "rh-v62", "rh-explicit"] {
        run(&engine, &org, Actor::User, &json!({
            "op": "hire", "name": name, "tier": "astra", "parent": "boss", "grant": 0,
            "charter": "Archived.", "effort": "persistent"
        })).await.unwrap();
        run(&engine, &org, Actor::User, &json!({ "op": "retire", "node": name })).await.unwrap();
    }
    let neon_id = agent_id(&c, org_id, "rh-neon").await;

    // 1. Rehire onto Neon without specifying effort -> clamps persistent -> xhigh.
    let r_neon = run(&engine, &org, Actor::User, &json!({
        "op": "rehire", "node": "rh-neon", "tier": "neon"
    })).await.unwrap();
    assert_eq!(r_neon["effort_adjusted"], json!({ "from": "persistent", "to": "xhigh" }), "{r_neon}");
    assert_eq!(stored_scope(&c, org_id, "rh-neon").await["effort"], json!("xhigh"));
    assert_eq!(
        inspect_node(&engine, &caller, "rh-neon").await["effort"],
        json!({ "level": "xhigh", "source": "explicit" })
    );
    let neon_notices = rendered_notices(&c, org_id, neon_id).await;
    assert!(
        mentions_adjustment(&neon_notices, "persistent", "xhigh"),
        "rehire seat notice must report persistent -> xhigh: {neon_notices:?}"
    );

    // 2. Rehire onto Astra pinned 6.2 without specifying effort -> clamps persistent -> max.
    let r_v62 = run(&engine, &org, Actor::User, &json!({
        "op": "rehire", "node": "rh-v62", "model_version": "6.2"
    })).await.unwrap();
    assert_eq!(r_v62["effort_adjusted"], json!({ "from": "persistent", "to": "max" }), "{r_v62}");
    assert_eq!(stored_scope(&c, org_id, "rh-v62").await["effort"], json!("max"));
    assert_eq!(
        inspect_node(&engine, &caller, "rh-v62").await["effort"],
        json!({ "level": "max", "source": "explicit" })
    );

    // 3. Control: rehire onto Neon WITH an explicit supported effort sets it with no effort_adjusted.
    let r_exp = run(&engine, &org, Actor::User, &json!({
        "op": "rehire", "node": "rh-explicit", "tier": "neon", "effort": "medium"
    })).await.unwrap();
    assert!(r_exp.get("effort_adjusted").is_none(), "explicit rehire effort must not claim adjustment: {r_exp}");
    assert_eq!(stored_scope(&c, org_id, "rh-explicit").await["effort"], json!("medium"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
async fn queued_switch_model_clamps_when_applied_at_turn_boundary() {
    let (c, engine, org, org_id) = setup_fixture("sw-eff-queued", json!({})).await;

    run(&engine, &org, Actor::User, &json!({
        "op": "hire", "name": "boss", "tier": "astra", "grant": 64, "charter": "Lead.", "org_visibility": "full"
    })).await.unwrap();
    let boss_id = agent_id(&c, org_id, "boss").await;
    let caller = Caller { org_id, org_slug: "sw-eff-queued".into(), agent_id: boss_id, name: "boss".into() };

    run(&engine, &org, Actor::User, &json!({
        "op": "hire", "name": "busy-astra", "tier": "astra", "parent": "boss", "grant": 0,
        "charter": "Running.", "effort": "persistent"
    })).await.unwrap();
    let busy_id = agent_id(&c, org_id, "busy-astra").await;
    c.execute("UPDATE ot.agents SET inflight_at = now() WHERE id = $1", &[&busy_id]).await.unwrap();

    // While running: queued without mutating stored effort yet.
    let r_q = run(&engine, &org, Actor::User, &json!({
        "op": "switch_model", "node": "busy-astra", "tier": "neon"
    })).await.unwrap();
    assert_eq!(r_q["queued"], json!(true));
    assert!(r_q.get("effort_adjusted").is_none(), "queued switch has not landed yet: {r_q}");
    assert_eq!(stored_scope(&c, org_id, "busy-astra").await["effort"], json!("persistent"));

    // Turn ends: apply_pending lands the switch, clamps effort, and notifies seat & owner.
    c.execute("UPDATE ot.agents SET inflight_at = NULL WHERE id = $1", &[&busy_id]).await.unwrap();
    assert_eq!(apply_pending(&engine, &org, busy_id).await.unwrap(), Boundary::Applied);
    assert_eq!(stored_scope(&c, org_id, "busy-astra").await["effort"], json!("xhigh"));
    assert_eq!(
        inspect_node(&engine, &caller, "busy-astra").await["effort"],
        json!({ "level": "xhigh", "source": "explicit" })
    );
    let seat_notices = rendered_notices(&c, org_id, busy_id).await;
    assert!(mentions_adjustment(&seat_notices, "persistent", "xhigh"), "{seat_notices:?}");
    let boss_notices = rendered_notices(&c, org_id, boss_id).await;
    assert!(mentions_adjustment(&boss_notices, "persistent", "xhigh"), "{boss_notices:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
async fn desktop_gesture_switch_model_and_effort_edit_preserves_expect_without_false_conflict() {
    let (c, engine, org, org_id) = setup_fixture("sw-eff-gesture", json!({})).await;

    run(&engine, &org, Actor::User, &json!({
        "op": "hire", "name": "boss", "tier": "astra", "grant": 64, "charter": "Lead.", "org_visibility": "full"
    })).await.unwrap();
    for name in ["gest-ok", "gest-xhigh", "gest-race"] {
        run(&engine, &org, Actor::User, &json!({
            "op": "hire", "name": name, "tier": "astra", "parent": "boss", "grant": 0,
            "charter": "Settings.", "effort": "persistent"
        })).await.unwrap();
    }

    // 1. Switching Astra(persistent) -> Neon AND choosing effort="medium" in one desktop Settings save
    // sends expect.effort = "persistent"; the gesture succeeds without false 409 or spurious clamp warning.
    let res = crate::domain::undo::gesture(
        &engine,
        &org,
        &[
            json!({ "op": "switch_model", "node": "gest-ok", "tier": "neon" }),
            json!({ "op": "scope", "node": "gest-ok", "effort": "medium", "model_version": "", "expect": { "effort": "persistent" } }),
        ],
        Some("Settings: gest-ok".into()),
        None,
    ).await.expect("combined model + effort gesture must not false-conflict");
    assert!(res["results"].is_array());
    assert!(res["results"][0].get("effort_adjusted").is_none(), "explicit effort in same gesture must not emit spurious clamp: {res}");
    assert_eq!(stored_tier(&c, org_id, "gest-ok").await, "neon");
    assert_eq!(stored_scope(&c, org_id, "gest-ok").await["effort"], json!("medium"));

    // 2. Switching Astra(persistent) -> Neon AND explicitly choosing effort="xhigh" (equals clamp target)
    // succeeds cleanly without spurious effort_adjusted and records effort in scope changed.
    let res_xh = crate::domain::undo::gesture(
        &engine,
        &org,
        &[
            json!({ "op": "switch_model", "node": "gest-xhigh", "tier": "neon" }),
            json!({ "op": "scope", "node": "gest-xhigh", "effort": "xhigh", "model_version": "", "expect": { "effort": "persistent" } }),
        ],
        Some("Settings: gest-xhigh".into()),
        None,
    ).await.expect("combined model + explicit xhigh gesture must succeed");
    assert!(res_xh["results"][0].get("effort_adjusted").is_none(), "explicit xhigh in same gesture must not emit spurious clamp: {res_xh}");
    assert_eq!(stored_tier(&c, org_id, "gest-xhigh").await, "neon");
    assert_eq!(stored_scope(&c, org_id, "gest-xhigh").await["effort"], json!("xhigh"));

    // 3. Control: a genuine concurrent effort edit before the gesture triggers a 409 save conflict
    // and rolls back the tier switch.
    c.execute(
        "UPDATE ot.agents SET scope = jsonb_set(scope, '{effort}', '\"high\"'::jsonb, true) WHERE org_id = $1 AND name = 'gest-race'",
        &[&org_id],
    ).await.unwrap();
    let conflict = crate::domain::undo::gesture(
        &engine,
        &org,
        &[
            json!({ "op": "switch_model", "node": "gest-race", "tier": "neon" }),
            json!({ "op": "scope", "node": "gest-race", "effort": "medium", "model_version": "", "expect": { "effort": "persistent" } }),
        ],
        Some("Settings: gest-race".into()),
        None,
    ).await.expect_err("stale expect after a real concurrent edit must still refuse");
    let coded = conflict.downcast_ref::<crate::domain::undo::Coded>()
        .expect("conflict must be a Coded 409 error");
    assert_eq!((coded.status, coded.code), (409, crate::domain::expect::CODE));
    assert_eq!(coded.extra["conflict"]["fields"][0]["field"], json!("effort"));
    assert_eq!(coded.extra["conflict"]["fields"][0]["stored"], json!("high"));
    assert_eq!(stored_tier(&c, org_id, "gest-race").await, "astra", "409 must roll back tier switch");
    assert_eq!(stored_scope(&c, org_id, "gest-race").await["effort"], json!("high"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
async fn desktop_gesture_stale_expect_colliding_with_clamp_target_returns_409_and_rolls_back_switch() {
    let (c, engine, org, org_id) = setup_fixture("sw-eff-collide", json!({})).await;

    run(&engine, &org, Actor::User, &json!({
        "op": "hire", "name": "boss", "tier": "astra", "grant": 64, "charter": "Lead.", "org_visibility": "full"
    })).await.unwrap();
    let boss_id = agent_id(&c, org_id, "boss").await;
    let caller = Caller { org_id, org_slug: "sw-eff-collide".into(), agent_id: boss_id, name: "boss".into() };

    run(&engine, &org, Actor::User, &json!({
        "op": "hire", "name": "gest-collide", "tier": "astra", "parent": "boss", "grant": 0,
        "charter": "Settings.", "effort": "xhigh"
    })).await.unwrap();
    run(&engine, &org, Actor::User, &json!({
        "op": "hire", "name": "gest-v62", "tier": "astra", "parent": "boss", "grant": 0,
        "charter": "Pinned.", "effort": "max"
    })).await.unwrap();
    run(&engine, &org, Actor::User, &json!({
        "op": "hire", "name": "gest-only-model", "tier": "astra", "parent": "boss", "grant": 0,
        "charter": "Model only.", "effort": "persistent"
    })).await.unwrap();

    // Concurrent edit moves gest-collide from xhigh -> persistent (whose Neon clamp target IS xhigh!).
    run(&engine, &org, Actor::Agent { id: boss_id, name: "boss".into() }, &json!({
        "op": "retool", "node": "gest-collide", "effort": "persistent"
    })).await.unwrap();

    // 1. Stale draft opened on Astra xhigh selects Neon + medium -> MUST 409 (stored: "persistent", actor: "boss")
    // and roll back the tier switch so Astra + persistent are retained.
    let err = crate::domain::undo::gesture(
        &engine,
        &org,
        &[
            json!({ "op": "switch_model", "node": "gest-collide", "tier": "neon" }),
            json!({ "op": "scope", "node": "gest-collide", "effort": "medium", "model_version": "", "expect": { "effort": "xhigh" } }),
        ],
        Some("Settings: gest-collide".into()),
        None,
    ).await.expect_err("stale expect matching Neon clamp target xhigh must refuse 409");
    let coded = err.downcast_ref::<crate::domain::undo::Coded>()
        .expect("collision conflict must be a Coded 409 error");
    assert_eq!((coded.status, coded.code), (409, crate::domain::expect::CODE));
    assert_eq!(coded.extra["conflict"]["fields"][0]["field"], json!("effort"));
    assert_eq!(coded.extra["conflict"]["fields"][0]["stored"], json!("persistent"));
    assert_eq!(coded.extra["conflict"]["fields"][0]["actor"], json!("boss"));
    assert_eq!(stored_tier(&c, org_id, "gest-collide").await, "astra", "tier switch must roll back on 409");
    assert_eq!(stored_scope(&c, org_id, "gest-collide").await["effort"], json!("persistent"));
    assert_eq!(
        inspect_node(&engine, &caller, "gest-collide").await["effort"],
        json!({ "level": "persistent", "source": "explicit" })
    );

    // 2. Same collision when the scope step carries expect.effort WITHOUT editing effort (step 0 clamps
    // persistent -> xhigh, so pre-switch effort must still be checked and rolled back on 409).
    let err_no_edit = crate::domain::undo::gesture(
        &engine,
        &org,
        &[
            json!({ "op": "switch_model", "node": "gest-collide", "tier": "neon" }),
            json!({ "op": "scope", "node": "gest-collide", "charter": "Changed.", "expect": { "effort": "xhigh" } }),
        ],
        Some("Settings: gest-collide charter".into()),
        None,
    ).await.expect_err("stale expect.effort without effort edit must still refuse 409");
    let coded_no_edit = err_no_edit.downcast_ref::<crate::domain::undo::Coded>()
        .expect("non-effort-edit collision must be a Coded 409 error");
    assert_eq!((coded_no_edit.status, coded_no_edit.code), (409, crate::domain::expect::CODE));
    assert_eq!(coded_no_edit.extra["conflict"]["fields"][0]["stored"], json!("persistent"));
    assert_eq!(coded_no_edit.extra["conflict"]["fields"][0]["actor"], json!("boss"));
    assert_eq!(stored_tier(&c, org_id, "gest-collide").await, "astra");
    assert_eq!(stored_scope(&c, org_id, "gest-collide").await["effort"], json!("persistent"));

    // 3. Same-tier model_version switch collision: Astra 6.3 max draft, concurrent edit sets persistent
    // (whose Astra 6.2 clamp target IS max!), gesture pins 6.2 + medium -> MUST 409 and roll back.
    run(&engine, &org, Actor::Agent { id: boss_id, name: "boss".into() }, &json!({
        "op": "retool", "node": "gest-v62", "effort": "persistent"
    })).await.unwrap();
    let err_v62 = crate::domain::undo::gesture(
        &engine,
        &org,
        &[
            json!({ "op": "switch_model", "node": "gest-v62", "tier": "astra", "model_version": "6.2" }),
            json!({ "op": "scope", "node": "gest-v62", "effort": "medium", "expect": { "effort": "max" } }),
        ],
        Some("Settings: gest-v62".into()),
        None,
    ).await.expect_err("stale expect matching 6.2 clamp target max must refuse 409");
    let coded_v62 = err_v62.downcast_ref::<crate::domain::undo::Coded>()
        .expect("v62 collision must be a Coded 409 error");
    assert_eq!((coded_v62.status, coded_v62.code), (409, crate::domain::expect::CODE));
    assert_eq!(coded_v62.extra["conflict"]["fields"][0]["stored"], json!("persistent"));
    assert_eq!(coded_v62.extra["conflict"]["fields"][0]["actor"], json!("boss"));
    let v62_scope = stored_scope(&c, org_id, "gest-v62").await;
    assert_eq!(v62_scope["effort"], json!("persistent"));
    assert!(v62_scope.get("model_version").is_none(), "version pin must roll back on 409");

    // 4. Control: model-only Settings gesture (no effort edit in scope step) still clamps persistent -> xhigh
    // and reports effort_adjusted on step 0.
    let res_only = crate::domain::undo::gesture(
        &engine,
        &org,
        &[
            json!({ "op": "switch_model", "node": "gest-only-model", "tier": "neon" }),
            json!({ "op": "scope", "node": "gest-only-model", "model_version": "" }),
        ],
        Some("Settings: gest-only-model".into()),
        None,
    ).await.expect("model-only gesture must clamp and succeed");
    assert_eq!(res_only["results"][0]["effort_adjusted"], json!({ "from": "persistent", "to": "xhigh" }));
    assert_eq!(stored_tier(&c, org_id, "gest-only-model").await, "neon");
    assert_eq!(stored_scope(&c, org_id, "gest-only-model").await["effort"], json!("xhigh"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
async fn controls_supported_explicit_inherited_org_default_and_retool_unsupported_refusal() {
    let (c, engine, org, org_id) = setup_fixture("sw-eff-ctrl", json!({ "default_effort": "max" })).await;

    run(&engine, &org, Actor::User, &json!({
        "op": "hire", "name": "boss", "tier": "astra", "grant": 64, "charter": "Lead.", "org_visibility": "full"
    })).await.unwrap();
    let boss_id = agent_id(&c, org_id, "boss").await;
    let caller = Caller { org_id, org_slug: "sw-eff-ctrl".into(), agent_id: boss_id, name: "boss".into() };

    run(&engine, &org, Actor::User, &json!({
        "op": "hire", "name": "exp-high", "tier": "astra", "parent": "boss", "grant": 0,
        "charter": "Supported.", "effort": "high"
    })).await.unwrap();
    run(&engine, &org, Actor::User, &json!({
        "op": "hire", "name": "inherited", "tier": "astra", "parent": "boss", "grant": 0,
        "charter": "Inherited."
    })).await.unwrap();

    // 1. Supported explicit effort is unchanged with no effort_adjusted.
    let r_high = run(&engine, &org, Actor::User, &json!({
        "op": "switch_model", "node": "exp-high", "tier": "neon"
    })).await.unwrap();
    assert!(r_high.get("effort_adjusted").is_none(), "supported effort must not adjust: {r_high}");
    assert_eq!(stored_scope(&c, org_id, "exp-high").await["effort"], json!("high"));
    assert_eq!(
        inspect_node(&engine, &caller, "exp-high").await["effort"],
        json!({ "level": "high", "source": "explicit" })
    );

    // 2. Inherited (non-explicit) effort stays inherited and is never converted to explicit.
    let r_inh = run(&engine, &org, Actor::User, &json!({
        "op": "switch_model", "node": "inherited", "tier": "neon"
    })).await.unwrap();
    assert!(r_inh.get("effort_adjusted").is_none(), "inherited effort must not adjust: {r_inh}");
    assert!(stored_scope(&c, org_id, "inherited").await.get("effort").is_none(), "inherited effort stays absent from scope");
    assert_eq!(
        inspect_node(&engine, &caller, "inherited").await["effort"],
        json!({ "level": "max", "source": "org default", "sent_as": "xhigh" })
    );

    // 3. Retool with an unsupported effort keeps its refusal behavior.
    for bad in ["persistent", "max"] {
        let err = run(&engine, &org, Actor::User, &json!({
            "op": "retool", "node": "exp-high", "effort": bad
        })).await;
        assert!(err.is_err(), "retool with unsupported effort {bad} on neon must refuse");
    }
    assert_eq!(stored_scope(&c, org_id, "exp-high").await["effort"], json!("high"));
}
