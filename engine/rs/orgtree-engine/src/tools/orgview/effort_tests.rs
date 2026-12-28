//! A seat's effort is readable (USER 2026-11-26 15:31:03Z m99820c62f071 "Fix for next alpha (rec.)", after
//! org primordial-engine's report mb98994481ebf: hire/rehire/retool/staff set `effort` but state_inspect and the
//! chart never showed it): state_inspect gives the effective level and its source, the chart a compact level.

use super::*;

fn names(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

#[test]
fn an_explicit_level_is_the_seats_own() {
    let v = effort_view(&json!({"effort": "medium"}), &json!({"default_effort": "max"}), Some(names(catalog::EFFORTS).as_slice()), false, None);
    assert_eq!(v, json!({"level": "medium", "source": "explicit"}));
}

#[test]
fn without_its_own_level_a_seat_takes_the_org_default_then_the_built_in_one() {
    let all = names(catalog::EFFORTS);
    assert_eq!(effort_view(&json!({}), &json!({"default_effort": "low"}), Some(all.as_slice()), false, None),
        json!({"level": "low", "source": "org default"}));
    assert_eq!(effort_view(&json!({"effort": ""}), &json!({"default_effort": ""}), Some(all.as_slice()), false, None),
        json!({"level": catalog::DEFAULT_EFFORT, "source": "built-in default"}));
    // a stored level no harness names reads as the built-in default, never the org's (catalog::effective_effort)
    assert_eq!(effort_view(&json!({"effort": "turbo"}), &json!({"default_effort": "low"}), Some(all.as_slice()), false, None),
        json!({"level": catalog::DEFAULT_EFFORT, "source": "built-in default"}));
}

#[test]
fn a_model_without_an_effort_setting_says_so() {
    assert_eq!(effort_view(&json!({"effort": "high"}), &json!({}), Some(&[][..]), false, None),
        json!({"level": null, "source": "unsupported"}));
}

#[test]
fn a_level_the_model_does_not_name_shows_what_its_turns_are_sent() {
    let v = effort_view(&json!({"effort": "max"}), &json!({}), Some(names(&["low", "medium", "high", "xhigh"]).as_slice()), false, None);
    assert_eq!(v, json!({"level": "max", "source": "explicit", "sent_as": "xhigh"}));
    // levels not known yet: nothing to map against
    assert_eq!(effort_view(&json!({"effort": "max"}), &json!({}), None, false, None), json!({"level": "max", "source": "explicit"}));
}

#[test]
fn a_change_waiting_for_the_running_turn_is_shown_as_pending() {
    let live = json!({"effort_current": "high", "pending_effort": "low"});
    let v = effort_view(&json!({"effort": "low"}), &json!({}), Some(names(catalog::EFFORTS).as_slice()), false, Some(&live));
    assert_eq!(v, json!({"level": "low", "source": "explicit", "pending": {"running": "high", "next": "low"}}));
    // an idle seat (the actor publishes neither) or one already on its level: no pending entry
    let idle = json!({"effort_current": null, "pending_effort": null});
    assert_eq!(effort_view(&json!({"effort": "low"}), &json!({}), None, false, Some(&idle)), json!({"level": "low", "source": "explicit"}));
}

fn row(tier: &str, effort: Option<&str>, project: bool) -> Row {
    Row {
        id: 1, name: "n".into(), parent: None, title: String::new(), tier: tier.into(), state: "live".into(),
        status: Value::Null, grant: 4.0, seat: 4.0, halted: false, frozen: false, busy: false, team_charter: None,
        hold: 0.0, project, waiting: 0, peer_mail: false, audiences: Vec::new(), effort: effort.map(str::to_string),
    }
}

#[test]
fn the_chart_line_shows_the_effective_effort_next_to_the_tier() {
    assert!(line(&row("opus", Some("medium"), false), false).contains(" · opus (medium) · grant 4"), "{}", line(&row("opus", Some("medium"), false), false));
    // unsupported or unknown: the tier alone, as before
    assert!(line(&row("local", None, false), false).contains(" · local · grant 4"));
    // a project runs no turns and shows none
    assert!(!line(&row("opus", Some("medium"), true), false).contains("medium"));
}

#[test]
fn the_chart_effort_is_the_effective_level_or_none_when_unsupported() {
    assert_eq!(chart_effort(&json!({"effort": "xhigh"}), &json!({}), Some(names(catalog::EFFORTS).as_slice()), false), Some("xhigh".to_string()));
    assert_eq!(chart_effort(&json!({}), &json!({"default_effort": "low"}), None, false), Some("low".to_string()));
    assert_eq!(chart_effort(&json!({"effort": "high"}), &json!({}), Some(&[][..]), false), None);
}

#[test]
fn chart_and_effort_view_handle_persistent_for_astra_versions() {
    let astra63 = names(&["low", "medium", "high", "xhigh", "max", "persistent"]);
    let astra62 = names(&["low", "medium", "high", "xhigh", "max"]);
    assert!(
        line(&row("astra", Some("persistent"), false), false).contains(" · astra (persistent) · grant 4"),
        "{}",
        line(&row("astra", Some("persistent"), false), false)
    );
    assert_eq!(
        chart_effort(&json!({"effort": "persistent"}), &json!({}), Some(astra63.as_slice()), false),
        Some("persistent".to_string())
    );
    assert_eq!(
        effort_view(&json!({"effort": "persistent"}), &json!({}), Some(astra63.as_slice()), false, None),
        json!({"level": "persistent", "source": "explicit"})
    );
    assert_eq!(
        effort_view(&json!({"effort": "persistent"}), &json!({}), Some(astra62.as_slice()), false, None),
        json!({"level": "persistent", "source": "explicit", "sent_as": "max"})
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
async fn state_inspect_uses_pinned_model_version_for_persistent_effort_mapping() {
    use crate::providers::{CliStatus, State};

    let url = std::env::var("ORGTREE_ORGINBOX_TEST_URL").expect("explicit synthetic fixture URL");
    let cfg: tokio_postgres::Config = url.parse().unwrap();
    assert_eq!(cfg.get_dbname(), Some("orginbox_queue_fixture"));
    assert_eq!(cfg.get_user(), Some("orginbox_queue_fixture"));
    let (mut c, connection) = cfg.connect(tokio_postgres::NoTls).await.unwrap();
    tokio::spawn(async move { let _ = connection.await; });
    c.batch_execute("DROP SCHEMA IF EXISTS ot CASCADE; DROP TABLE IF EXISTS public.ot_migrations").await.unwrap();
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

    let org_id: i64 = c.query_one(
        "INSERT INTO ot.orgs(uuid,slug,name,settings) VALUES(gen_random_uuid(),'persistent-inspect-org','Persistent Inspect Org','{}') RETURNING id",
        &[],
    ).await.unwrap().get(0);
    let org = Arc::new(crate::orgs::provisional(org_id, "persistent-inspect-org".into(), "persistent-inspect-org".into(), "Persistent Inspect Org".into()));
    engine.orgs.insert((*org).clone());

    let exe = Some(std::env::current_exe().unwrap());
    let mut st = State { probed: true, ..Default::default() };
    st.codex = CliStatus { installed: true, connected: true, path: exe, ..Default::default() };
    st.codex_efforts.insert("gpt-6.3-astra".into(), names(&["low", "medium", "high", "xhigh", "max", "persistent"]));
    st.codex_efforts.insert("gpt-6.2-astra".into(), names(&["low", "medium", "high", "xhigh", "max"]));
    engine.providers.state.store(Arc::new(st));

    // Hire two Astra seats: one on latest (6.3, offers persistent) and one pinned to 6.2 (no persistent).
    crate::domain::ops::run(&engine, &org, crate::domain::ops::Actor::User, &json!({
        "op": "hire", "name": "astra-latest", "tier": "astra", "grant": 40, "charter": "Latest Astra.",
        "effort": "persistent", "org_visibility": "full"
    })).await.unwrap();
    let latest_id: i64 = c.query_one("SELECT id FROM ot.agents WHERE org_id=$1 AND name='astra-latest'", &[&org_id]).await.unwrap().get(0);

    crate::domain::ops::run(&engine, &org, crate::domain::ops::Actor::User, &json!({
        "op": "hire", "name": "astra-62", "tier": "astra", "parent": "astra-latest", "grant": 0, "charter": "Pinned 6.2 Astra.",
        "model_version": "6.2", "effort": "max", "org_visibility": "full"
    })).await.unwrap();
    // Simulate a seat saved at Persistent and later pinned to 6.2 (launch clamps persistent -> max).
    c.execute(
        "UPDATE ot.agents SET scope = jsonb_set(scope, '{effort}', '\"persistent\"'::jsonb, true) WHERE org_id=$1 AND name='astra-62'",
        &[&org_id],
    ).await.unwrap();

    let caller = Caller {
        org_id,
        org_slug: "persistent-inspect-org".into(),
        agent_id: latest_id,
        name: "astra-latest".into(),
    };

    // orgtree_list_tiers exposes Persistent on Astra 6.3 and omits it on 6.2.
    let tiers_done = list_tiers(&engine, &json!({})).await.unwrap();
    let tiers_json: Value = serde_json::from_str(&tiers_done.text).unwrap();
    let astra_tier = tiers_json["tiers"].as_array().unwrap().iter().find(|t| t["tier"] == "astra").expect("astra tier");
    assert_eq!(astra_tier["efforts"], json!(["low", "medium", "high", "xhigh", "max", "persistent"]));
    assert_eq!(astra_tier["version_efforts"]["6.3"], json!(["low", "medium", "high", "xhigh", "max", "persistent"]));
    assert_eq!(astra_tier["version_efforts"]["6.2"], json!(["low", "medium", "high", "xhigh", "max"]));

    // orgtree_chart displays persistent next to the astra tier.
    let chart_done = chart(&engine, &caller, &json!({})).await.unwrap();
    assert!(chart_done.text.contains("astra-latest") && chart_done.text.contains("· astra (persistent) ·"), "{}", chart_done.text);

    // orgtree_state_inspect must check each seat's resolved model version:
    // Astra 6.3 keeps level=persistent with no sent_as; pinned Astra 6.2 must show sent_as="max".
    let inspect_done = state_inspect(&engine, &caller, &json!({})).await.unwrap();
    let inspect_json: Value = serde_json::from_str(&inspect_done.text).unwrap();
    let nodes = inspect_json["nodes"].as_array().unwrap();
    let n_latest = nodes.iter().find(|n| n["name"] == "astra-latest").expect("astra-latest");
    let n_62 = nodes.iter().find(|n| n["name"] == "astra-62").expect("astra-62");
    assert_eq!(n_latest["model_id"], "gpt-6.3-astra");
    assert_eq!(n_latest["effort"], json!({"level": "persistent", "source": "explicit"}));
    assert_eq!(n_62["model_id"], "gpt-6.2-astra");
    assert_eq!(
        n_62["effort"],
        json!({"level": "persistent", "source": "explicit", "sent_as": "max"}),
        "pinned Astra 6.2 seat saved at persistent must report sent_as=max in state_inspect"
    );
}
