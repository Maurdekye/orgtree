//! Exercise the admission, balancing and fallback readers with conflicting
//! synthetic native/profile caches. No files, credentials or CLIs are used.
use super::*;
use crate::accounts::AccountInfo;
use crate::providers::catalog::GOOGLE;

pub(crate) fn profile(id: &str) -> AccountInfo {
    AccountInfo {
        id: id.into(), provider: GOOGLE.into(), kind: "managed".into(),
        label: String::new(), email: None, tint_ordinal: 0,
        auth: "authenticated".into(), config_dir: Some(format!("synthetic/{id}")),
        enabled: true, origin_org: None, marks: Default::default(), ord: 0,
        ambient: false, credential: 0, harness: None,
    }
}

fn reading(percent: u32, hours: i64) -> Value {
    json!({"available":true,"limits":[{
        "group":"gemini-5h", "percent":percent,
        "resets_at":iso(Utc::now() + chrono::Duration::hours(hours)),
    }]})
}

pub(crate) fn placement_engine(native: u32, own: u32) -> Arc<Engine> {
    let mut engine = Engine::for_tests(PathBuf::from("synthetic-unused-agy-placement"));
    let mut alias = profile("google-native-alias");
    alias.ambient = true;
    Arc::get_mut(&mut engine).unwrap().accounts = crate::accounts::Accounts::for_tests(vec![profile("google-2"), alias]);
    let mut state = crate::providers::State::default();
    state.agy.installed = true;
    state.agy.connected = true;
    state.probed = true;
    engine.providers.state.store(Arc::new(state));
    engine.usage.put("agy", &reading(native, 24));
    engine.usage.put("agy:google-2", &reading(own, 5));
    engine
}

/// The usage board gives each registered Antigravity profile its own row from its own cache, like Claude, Codex
/// and Muse profiles; a profile with no reading of its own is "not read yet", never google/primary's windows
/// (report 2026-12-18 m14e209f8eca2).
#[tokio::test]
async fn the_board_shows_a_google_profile_from_its_own_reading() {
    let engine = placement_engine(100, 0);
    let (text, _) = turn_board(&engine, "google", Some("google-2"), "hydrogen", "synthetic-org");
    let rows = |lane: &str| text.lines().filter(|l| l.starts_with(&format!("{lane} |")) || l.starts_with(&format!("{lane}* |")))
        .map(str::to_string).collect::<Vec<_>>();
    assert!(rows("google/primary").iter().any(|l| l.contains("| 100% |")), "control: the primary's row\n{text}");
    let own = rows("google-2");
    assert!(!own.is_empty() && own.iter().all(|l| l.starts_with("google-2* |")), "its own starred row\n{text}");
    assert!(own.iter().any(|l| l.contains("| 0% |")) && !own.iter().any(|l| l.contains("100%")), "its own 0 %, not the primary's\n{text}");

    let mut engine = placement_engine(100, 0);
    Arc::get_mut(&mut engine).unwrap().accounts = crate::accounts::Accounts::for_tests(vec![profile("google-3")]);
    let (text, _) = turn_board(&engine, "google", Some("google-3"), "hydrogen", "synthetic-org");
    let new = text.lines().filter(|l| l.starts_with("google-3")).collect::<Vec<_>>();
    assert_eq!(new, ["google-3* | usage | - | - | - | - | not read yet"], "unknown until its own reading\n{text}");
}

#[tokio::test]
// the Gemini-pool model staffing lists is Hydrogen: Flash is legacy since 2026-11-13
async fn staffing_offers_profile_capacity_when_native_is_exhausted() {
    // a user's own model list that keeps Hydrogen current (shipped as legacy since USER 2026-12-22 m6d3676ab0671):
    // a tier that waits on no login's list, so only the readings decide
    let current = |native, own| {
        let mut engine = placement_engine(native, own);
        let file = json!({ "schema_version": 1, "tiers": [{ "tier": "hydrogen", "legacy": "none" }] }).to_string();
        Arc::get_mut(&mut engine).unwrap().catalog = Arc::new(crate::providers::catalog::Catalog::from_overlay_json(&file, None).expect("valid list"));
        engine
    };
    let engine = current(100, 12);
    let options = crate::domain::staffing::options(&engine, "synthetic-agy-placement");
    let tier = options["tiers"].as_array().unwrap().iter().find(|t| t["tier"] == "hydrogen")
        .expect("profile capacity must keep the model available for placement");
    assert_eq!(tier["default_ok"], true, "signed-in native stays hirable with warning");
    assert_eq!(tier["native_ok"], false, "native exhaustion stays reflected in native_ok");
    assert_eq!(tier["native_limit_warning"]["account"], "google/primary");
    assert_eq!(tier["by_room"], json!(["google-2", "google/primary"]), "profile with room ranks ahead of exhausted native");
    assert_eq!(tier["accounts"].as_array().unwrap().iter().map(|a| a["id"].as_str().unwrap()).collect::<Vec<_>>(), vec!["google-2"]);

    let engine = current(4, 100);
    let options = crate::domain::staffing::options(&engine, "synthetic-agy-placement");
    let tier = options["tiers"].as_array().unwrap().iter().find(|t| t["tier"] == "hydrogen").unwrap();
    assert_eq!(tier["default_ok"], true);
    assert_eq!(tier["native_ok"], true);
    assert_eq!(tier["by_room"], json!(["google/primary", "google-2"]), "native with room ranks ahead of exhausted profile");
    let g2 = tier["accounts"].as_array().unwrap().iter().find(|a| a["id"] == "google-2")
        .expect("exhausted signed-in profile remains selectable with limit_warning");
    assert_eq!(g2["limit_warning"]["account"], "google-2");
}

#[tokio::test]
async fn profile_capacity_does_not_inherit_native_exhaustion() {
    let engine = Engine::for_tests(PathBuf::from("synthetic-unused-agy-reading"));
    let account = profile("google-2");
    engine.usage.put("agy", &reading(100, 24));
    let own = reading(12, 5);
    engine.usage.put("agy:google-2", &own);

    assert!(at_limit(&engine, Some(&account), "flash").is_none());
    let balance = balance_reading(&engine, Some(&account), "flash").unwrap();
    assert_eq!(balance.used, Some(12.0));
    assert_eq!(balance.reset, own["limits"][0]["resets_at"].as_str().and_then(crate::util::parse_ts));
    assert!(has_room(&engine, Some(&account), "flash"));
    assert!(at_limit(&engine, None, "flash").is_some());
    assert!(!has_room(&engine, None, "flash"));
}

#[tokio::test]
async fn exhausted_profile_does_not_borrow_native_or_other_profile_capacity() {
    let engine = Engine::for_tests(PathBuf::from("synthetic-unused-agy-reading"));
    engine.usage.put("agy", &reading(4, 24));
    engine.usage.put("agy:google-2", &reading(100, 5));
    engine.usage.put("agy:google-3", &reading(26, 3));
    let exhausted = profile("google-2");
    let other = profile("google-3");

    assert!(at_limit(&engine, Some(&exhausted), "flash").is_some());
    assert_eq!(balance_reading(&engine, Some(&exhausted), "flash").unwrap().used, Some(100.0));
    assert!(!has_room(&engine, Some(&exhausted), "flash"));
    assert_eq!(balance_reading(&engine, Some(&other), "flash").unwrap().used, Some(26.0));
    assert!(has_room(&engine, Some(&other), "flash"));
    assert!(has_room(&engine, None, "flash"));
    assert_eq!(balance_reading(&engine, None, "flash").unwrap().used, Some(4.0));
}

#[tokio::test]
async fn missing_stale_or_failed_profile_reading_stays_unknown() {
    let engine = Engine::for_tests(PathBuf::from("synthetic-unused-agy-reading"));
    let account = profile("google-2");
    engine.usage.put("agy", &reading(8, 24));
    let unknown = || {
        assert!(reading_of(&engine, GOOGLE, Some(&account)).is_none());
        assert!(at_limit(&engine, Some(&account), "flash").is_none());
        assert!(balance_reading(&engine, Some(&account), "flash").is_none());
        assert!(!has_room(&engine, Some(&account), "flash"));
    };
    unknown();
    engine.usage.cache.pin().insert("agy:google-2".into(), Cached {
        at: Instant::now() - PEEK_MAX, data: reading(100, 5),
    });
    unknown();
    engine.usage.put("agy:google-2", &json!({"available":false,"error":"synthetic refusal"}));
    unknown();
}

#[tokio::test]
async fn native_aliases_keep_native_reading_and_api_keys_have_none() {
    let engine = Engine::for_tests(PathBuf::from("synthetic-unused-agy-reading"));
    engine.usage.put("agy", &reading(17, 24));
    engine.usage.put("agy:google-2", &reading(100, 5));
    let mut alias = profile("google-2");
    alias.ambient = true;
    assert_eq!(balance_reading(&engine, Some(&alias), "flash").unwrap().used, Some(17.0));
    alias.ambient = false;
    for folder in [None, Some(String::new()), Some("  ".into())] {
        alias.config_dir = folder;
        assert_eq!(balance_reading(&engine, Some(&alias), "flash").unwrap().used, Some(17.0));
    }
    alias.kind = "apikey".into();
    assert!(reading_of(&engine, GOOGLE, Some(&alias)).is_none());
    assert!(!has_room(&engine, Some(&alias), "flash"));
}

#[tokio::test]
async fn profile_reading_keeps_model_pool_selection() {
    let engine = Engine::for_tests(PathBuf::from("synthetic-unused-agy-reading"));
    let account = profile("google-2");
    engine.usage.put("agy", &reading(100, 24));
    let mut own = reading(11, 5);
    own["limits"].as_array_mut().unwrap().push(json!({
        "group":"3p-weekly", "percent":100,
        "resets_at":iso(Utc::now() + chrono::Duration::days(5)),
    }));
    engine.usage.put("agy:google-2", &own);
    assert!(at_limit(&engine, Some(&account), "flash").is_none());
    assert!(has_room(&engine, Some(&account), "flash"));
    assert_eq!(balance_reading(&engine, Some(&account), "flash").unwrap().used, Some(11.0));
    assert!(at_limit(&engine, Some(&account), "agy-opus").is_some());
    assert!(!has_room(&engine, Some(&account), "agy-opus"));
}

#[tokio::test]
async fn agy_model_argon_spends_gemini_windows_only() {
    let engine = Engine::for_tests(PathBuf::from("synthetic-unused-argon-quota"));
    let reset = iso(Utc::now() + chrono::Duration::days(1));
    let mut value = json!({"available":true,"limits":[
        {"group":"gemini-5h","percent":0,"resets_at":reset},
        {"group":"gemini-weekly","percent":80,"resets_at":reset},
        {"group":"3p-weekly","percent":100,"resets_at":reset}
    ]});
    engine.usage.put("agy", &value);
    assert!(at_limit(&engine, None, "argon").is_none());
    assert!(at_limit(&engine, None, "agy-opus").is_some());
    assert!(has_room(&engine, None, "argon"));
    value["limits"][1]["percent"] = json!(100);
    engine.usage.put("agy", &value);
    assert!(at_limit(&engine, None, "argon").is_some(), "Gemini exhaustion remains enforced");
    assert!(!has_room(&engine, None, "argon"));
}

#[tokio::test]
async fn argon_own_weekly_bucket_limits_argon_only() {
    // Measured 2026-10-27: /usage reports "Gemini 4 Argon Weekly Limit" as
    // group gemini-argon-wtu-weekly, full until 2026-11-01 while Gemini's
    // pool windows had room. Only Argon spends it (coordinator m878126ccd5ef).
    let engine = Engine::for_tests(PathBuf::from("synthetic-unused-argon-bucket"));
    let reset = iso(Utc::now() + chrono::Duration::days(5));
    engine.usage.put("agy", &json!({"available":true,"limits":[
        {"group":"gemini-5h","kind":"session","percent":1,"resets_at":reset},
        {"group":"gemini-weekly","kind":"weekly_scoped","percent":7,"resets_at":reset},
        {"group":"gemini-argon-wtu-weekly","kind":"weekly_scoped","model":"Gemini 4 Argon","percent":100,
         "resets_at":reset,"label":"Gemini 4 Argon - Gemini 4 Argon Weekly Limit"}
    ]}));
    assert!(at_limit(&engine, None, "argon").is_some_and(|why| why.contains("Gemini 4 Argon Weekly Limit")),
        "{:?}", at_limit(&engine, None, "argon"));
    assert!(antigravity_limit(&engine, "argon").is_some_and(|why| why.contains("gemini-argon-wtu-weekly")
        && why.contains("its own argon windows")), "{:?}", antigravity_limit(&engine, "argon"));
    assert!(!has_room(&engine, None, "argon"));
    assert_eq!(balance_reading(&engine, None, "argon").unwrap().used, Some(100.0));
    assert!(at_limit(&engine, None, "flash").is_none(), "Argon's bucket is not the Gemini pool");
    assert!(antigravity_limit(&engine, "flash").is_none());
    assert!(has_room(&engine, None, "flash"));
    assert!(at_limit(&engine, None, "krypton").is_none(), "nor another conditional tier's bucket");
    assert!(at_limit(&engine, None, "neon").is_none(), "nor speculative Neon's bucket");
    assert!(at_limit(&engine, None, "agy-opus").is_none(), "nor the third-party pool");
}

#[test]
fn fresh_agy_healthy_rejects_retained_error_bars_and_quota_window_recovered_detects_reset() {
    let ok = json!({"available":true,"limits":[{"group":"gemini-5h","percent":12}]});
    let retained_err = json!({"available":true,"error":"Antigravity authentication could not be checked","limits":[{"group":"gemini-5h","percent":12}]});
    let signed_out = json!({"available":false,"reauth_required":true,"error":"signed out"});
    assert!(fresh_agy_healthy(&ok));
    assert!(!fresh_agy_healthy(&retained_err), "retained last-good bars with an active refresh error must not trigger recovery wake");
    assert!(!fresh_agy_healthy(&signed_out));

    let full = json!({"available":true,"limits":[{"group":"gemini-5h","percent":100}]});
    assert!(quota_window_recovered(&full, &ok));
    assert!(!quota_window_recovered(&ok, &ok));
}
