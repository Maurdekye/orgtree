use super::*;

fn synthetic_engine() -> Arc<Engine> {
    let engine = Engine::for_tests(PathBuf::from("synthetic-unused-header-measurement"));
    for key in [claude_key(None), codex_key(None), "agy".into()] {
        engine.usage.put(&key, &json!({"available":true,"email":"fixture@example.invalid","limits":[
            {"kind":"session","percent":12,"resets_at":iso(Utc::now() + chrono::Duration::hours(5))},
            {"kind":"weekly_all","percent":42,"resets_at":iso(Utc::now() + chrono::Duration::days(5))}]}));
    }
    engine
}

#[tokio::test]
async fn header_measurement_usage_baseline() {
    for (name, changing, drifting) in [("quiet",false,false),("one-window-progress",true,false),("rolling-reset-drift",false,true)] {
        let engine = synthetic_engine();
        let (mut full, mut delta, mut reference, mut total, mut first) = (0, 0, 0, 0, 0);
        let mut prior = Value::Null;
        let start = fixed_start();
        for turn in 0..40 {
            if changing {
                let pin = engine.usage.cache.pin();
                let mut reading = pin.get(&codex_key(None)).unwrap().data.clone();
                reading["limits"][0]["percent"] = json!(12 + turn);
                engine.usage.put(&codex_key(None), &reading);
            }
            if drifting {
                // a turn a minute: every rolling window's reset moves one minute on
                rolling(&engine, start + chrono::Duration::minutes(turn));
            }
            let snapshot = turn_snapshot(&engine, "openai", None, "sol", "synthetic-header-fixture", "session", &prior);
            let output = snapshot.text;
            if output.contains("unchanged since") { reference += 1; } else if output.contains("DELTA") { delta += 1; } else { full += 1; }
            prior = snapshot.record.unwrap();
            if turn == 0 { first = output.len(); }
            total += output.len();
        }
        println!("HEADER_MEASURE {}",json!({"block":"usage","fixture":name,"turns":40,"first_bytes":first,"total_bytes":total,
            "full":full,"delta":delta,"reference":reference,"inferred_tokens_bytes_div2":total as f64 / 2.0,
            "count_method":"product turn_snapshot; proposed record accepted after each fixture turn"}));
        assert_eq!(full, 1);
    }
}

#[tokio::test]
async fn header_usage_staleness_transition_is_material_but_age_ticks_are_not() {
    let engine = synthetic_engine();
    let (_, first) = turn_board(&engine,"openai",None,"sol","synthetic-header-fixture");
    let key = codex_key(None);
    let mut cached = engine.usage.cache.pin().get(&key).unwrap().clone();
    cached.at = Instant::now() - Duration::from_secs(60);
    engine.usage.cache.pin().insert(key.clone(), cached.clone());
    assert_eq!(turn_board(&engine,"openai",None,"sol","synthetic-header-fixture").1, first);
    cached.at = Instant::now() - Duration::from_secs(901);
    engine.usage.cache.pin().insert(key, cached);
    assert_ne!(turn_board(&engine,"openai",None,"sol","synthetic-header-fixture").1, first, "fresh-to-stale must be surfaced");
}

#[tokio::test]
async fn header_usage_reaching_100_percent_is_always_material() {
    let engine = synthetic_engine();
    let key = codex_key(None);
    let mut cached = engine.usage.cache.pin().get(&key).unwrap().clone();
    cached.data["limits"][0]["percent"] = json!(99);
    engine.usage.cache.pin().insert(key.clone(), cached.clone());
    let (_, before) = turn_board(&engine,"openai",None,"sol","synthetic-header-fixture");
    cached.data["limits"][0]["percent"] = json!(100);
    engine.usage.cache.pin().insert(key, cached);
    let (text, after) = turn_board(&engine,"openai",None,"sol","synthetic-header-fixture");
    assert_ne!(before, after);
    assert!(text.contains("100%") && text.contains("limited"));
}

#[tokio::test]
async fn header_usage_delta_isolated_window_retry_and_fresh_session() {
    let engine = synthetic_engine();
    let take = |sid: &str, prior: &Value| turn_snapshot(&engine,"openai",None,"sol","synthetic-header-fixture",sid,prior);
    let rejected = take("session", &Value::Null);
    let accepted = take("session", &Value::Null);
    assert!(!rejected.text.contains("DELTA") && !accepted.text.contains("DELTA"));
    let mut prior = accepted.record.unwrap();
    let quiet = take("session", &prior);
    assert_eq!(quiet.text.lines().count(), 1);
    assert!(quiet.text.contains("turn account openai/primary"));
    let key = codex_key(None);
    let mut reading = engine.usage.cache.pin().get(&key).unwrap().data.clone();
    reading["limits"][0]["percent"] = json!(100);
    engine.usage.put(&key, &reading);
    let delta = take("session", &prior);
    assert!(delta.text.contains("DELTA") && delta.text.contains("100%") && delta.text.contains("limited"));
    assert!(!delta.text.contains("claude/primary") && !delta.text.contains("| weekly |"));
    assert!(delta.text.contains("last full #1"));
    prior = delta.record.unwrap();
    assert!(take("session", &prior).text.contains("unchanged since #2"));
    let fresh = take("compacted-session", &prior);
    assert!(!fresh.text.contains("DELTA") && fresh.text.contains("claude/primary"));
    reading["limits"][0]["percent"] = Value::Null;
    engine.usage.put(&key, &reading);
    let unknown = take("session", &prior);
    assert!(unknown.text.contains("DELTA") && unknown.text.contains("unknown"), "known-to-unknown is material");
}

#[tokio::test]
async fn header_usage_secondary_weekly_stop_and_turn_account_are_explicit() {
    let mut engine = synthetic_engine();
    Arc::get_mut(&mut engine).unwrap().accounts = crate::accounts::Accounts::for_tests(vec![crate::accounts::AccountInfo {
        id: "openai-1".into(), provider: "openai".into(), kind: "oauth".into(), label: "Synthetic secondary".into(),
        email: None, tint_ordinal: 0, auth: "ready".into(), config_dir: Some("synthetic-secondary".into()), enabled: true,
        origin_org: None, marks: Default::default(), ord: 0, ambient: false, credential: 0, harness: None,
    }]);
    let key = codex_key(Some("synthetic-secondary"));
    let mut data = json!({"available":true,"limits":[{"kind":"weekly_all","percent":79}]});
    engine.usage.put(&key,&data);
    let first = turn_snapshot(&engine,"openai",None,"sol","synthetic-header-fixture","s",&Value::Null);
    data["limits"][0]["percent"] = json!(80);
    engine.usage.put(&key,&data);
    let changed = turn_snapshot(&engine,"openai",Some("openai-1"),"sol","synthetic-header-fixture","s",first.record.as_ref().unwrap());
    assert!(changed.text.contains("openai-1 weekly >=80%: ineligible by policy"));
    assert!(changed.text.contains("turn account openai-1") && changed.text.contains("DELTA"));
    assert!(!changed.text.contains("claude/primary"));
    data["limits"][0]["resets_at"] = json!(iso(Utc::now()-chrono::Duration::minutes(1)));
    engine.usage.put(&key,&data);
    let reset = turn_snapshot(&engine,"openai",Some("openai-1"),"sol","synthetic-header-fixture","s",changed.record.as_ref().unwrap());
    assert!(reset.text.contains("reset passed, awaiting reading"));
}

#[tokio::test]
async fn header_usage_reset_jitter_and_drift_are_not_new_resets_but_a_rollover_is() {
    let engine = synthetic_engine();
    let key = codex_key(None);
    let mut data = engine.usage.cache.pin().get(&key).unwrap().data.clone();
    data["limits"][0]["resets_at"] = json!("2030-01-01T04:59:59.950Z");
    engine.usage.put(&key,&data);
    let first = turn_snapshot(&engine,"openai",None,"sol","synthetic-header-fixture","s",&Value::Null);
    let prior = first.record.as_ref().unwrap();
    for (reset, why) in [("2030-01-01T05:00:00.050Z", "subsecond deadline jitter"),
                         ("2030-01-01T06:00:00Z", "an hour of drift inside a five-hour window")] {
        data["limits"][0]["resets_at"] = json!(reset);
        engine.usage.put(&key,&data);
        let unchanged = turn_snapshot(&engine,"openai",None,"sol","synthetic-header-fixture","s",prior);
        assert_eq!(unchanged.text.lines().count(), 1, "{why} is not a new reset: {}", unchanged.text);
    }
    // the session window rolled over: its reset moved on by the window's length
    data["limits"][0]["resets_at"] = json!("2030-01-01T10:00:00Z");
    engine.usage.put(&key,&data);
    let rolled = turn_snapshot(&engine,"openai",None,"sol","synthetic-header-fixture","s",prior);
    assert!(rolled.text.contains("DELTA") && rolled.text.contains("2030-01-01T10:00:00"), "{}", rolled.text);
}

/// A fixed clock: 05:00Z is on the five-hour grid, so a five-hour reset at
/// start + 5 h sits mid-bucket and two hours of drift cannot cross into the next.
fn fixed_start() -> DateTime<Utc> {
    DateTime::parse_from_rfc3339("2030-01-01T05:00:00Z").unwrap().with_timezone(&Utc)
}

/// Rolling windows as measured 2026-10-27 (google/primary Five Hour and Weekly,
/// openai-1 5 h and 7 d): each reset is a fixed span after `now`, so it moves
/// forward every minute while the used percent stays put.
fn rolling(engine: &Engine, now: DateTime<Utc>) {
    for key in [codex_key(None), "agy".into()] {
        let mut reading = engine.usage.cache.pin().get(&key).unwrap().data.clone();
        reading["limits"][0]["resets_at"] = json!(iso(now + chrono::Duration::hours(5)));
        reading["limits"][1]["resets_at"] = json!(iso(now + chrono::Duration::days(7)));
        engine.usage.put(&key, &reading);
    }
}

#[tokio::test]
async fn header_usage_rolling_reset_drift_is_not_resent() {
    // USER 2026-10-27 m2a9b4d2d29ae: "we should update provider usage to only
    // carry changes in usage in the mail framing"
    let engine = synthetic_engine();
    let start = fixed_start();
    rolling(&engine, start);
    let mut prior = turn_snapshot(&engine,"google",None,"flash","synthetic-header-fixture","s",&Value::Null).record.unwrap();
    for minutes in [1, 2, 7, 30, 61, 119] {
        rolling(&engine, start + chrono::Duration::minutes(minutes));
        let turn = turn_snapshot(&engine,"google",None,"flash","synthetic-header-fixture","s",&prior);
        assert_eq!(turn.text.lines().count(), 1, "{minutes} min of rolling drift alone resent rows: {}", turn.text);
        assert!(turn.text.contains("unchanged since"));
        prior = turn.record.unwrap();
    }
}

#[tokio::test]
async fn header_usage_change_in_use_or_a_rollover_is_still_resent() {
    let engine = synthetic_engine();
    let start = fixed_start();
    rolling(&engine, start);
    let prior = turn_snapshot(&engine,"google",None,"flash","synthetic-header-fixture","s",&Value::Null).record.unwrap();
    let mut reading = engine.usage.cache.pin().get("agy").unwrap().data.clone();
    reading["limits"][0]["percent"] = json!(17);
    engine.usage.put("agy", &reading);
    let used = turn_snapshot(&engine,"google",None,"flash","synthetic-header-fixture","s",&prior);
    assert!(used.text.contains("DELTA") && used.text.contains("17%"), "a used-percent step is material: {}", used.text);
    assert!(!used.text.contains("openai/primary"), "only the changed row: {}", used.text);
    reading["limits"][0]["percent"] = json!(12);
    reading["limits"][1]["resets_at"] = json!(iso(start + chrono::Duration::days(14)));
    engine.usage.put("agy", &reading);
    let rolled = turn_snapshot(&engine,"google",None,"flash","synthetic-header-fixture","s",&prior);
    assert!(rolled.text.contains("DELTA") && rolled.text.contains("| weekly |"), "a weekly rollover is material: {}", rolled.text);
}

#[tokio::test]
async fn header_usage_openai_credits_row_and_state_on_board() {
    let mut engine = synthetic_engine();
    let future = iso(Utc::now() + chrono::Duration::days(5));
    let mut marked_acc = crate::accounts::AccountInfo {
        id: "openai-1".into(), provider: "openai".into(), kind: "subscription".into(),
        label: "Synthetic marked".into(), email: None, tint_ordinal: 0,
        auth: "authenticated".into(), config_dir: Some("synthetic-marked-openai".into()),
        enabled: true, origin_org: None, marks: Default::default(), ord: 0, ambient: false,
        credential: 0, harness: None,
    };
    marked_acc.marks.insert("default".into(), (Utc::now() + chrono::Duration::hours(2), "synthetic".into()));
    Arc::get_mut(&mut engine).unwrap().accounts = crate::accounts::Accounts::for_tests(vec![marked_acc.clone()]);

    let key = codex_key(None);
    let base_limits = json!([
        {"kind": "session", "group": "codex", "label": "5 h", "percent": 15.0, "is_active": false, "resets_at": future},
        {"kind": "weekly_all", "group": "codex", "label": "7 d", "percent": 100.0, "is_active": true, "resets_at": future},
        {"kind": "weekly_scoped", "group": "codex_spark", "model": "GPT-5 Codex Spark", "label": "GPT-5 Codex Spark · 7 d", "percent": 100.0, "is_active": true, "resets_at": future},
    ]);

    // Control 1: 100% with no credits stays "limited" and prints no credits row.
    engine.usage.put(&key, &json!({"available": true, "limits": base_limits}));
    let (plain, _) = turn_board(&engine, "openai", None, "sol", "synthetic-header-fixture");
    let plain_weekly = plain.lines().find(|l| l.starts_with("openai/primary* | 7 d |")).unwrap_or("");
    assert!(plain_weekly.ends_with("| limited"), "control without credits must be limited: {plain}");
    assert!(!plain.lines().any(|l| l.starts_with("openai/primary* | credits |")), "no credits row without credits: {plain}");

    // Control 2: zero balance leaves behaviour unchanged.
    engine.usage.put(&key, &json!({
        "available": true, "limits": base_limits,
        "credits": {"balance": 0.0, "unit": "credits", "unlimited": false}
    }));
    let (zero, _) = turn_board(&engine, "openai", None, "sol", "synthetic-header-fixture");
    let zero_weekly = zero.lines().find(|l| l.starts_with("openai/primary* | 7 d |")).unwrap_or("");
    assert!(zero_weekly.ends_with("| limited"), "zero balance must stay limited: {zero}");
    assert!(!zero.lines().any(|l| l.starts_with("openai/primary* | credits |")), "zero balance must not add credits row: {zero}");

    // Positive balance: adds credits row with truncated balance and marks spent plan window ok (extra credits).
    engine.usage.put(&key, &json!({
        "available": true, "limits": base_limits,
        "credits": {"balance": 62036.6481075, "unit": "credits", "unlimited": false}
    }));
    let (funded, _) = turn_board(&engine, "openai", None, "sol", "synthetic-header-fixture");
    let funded_session = funded.lines().find(|l| l.starts_with("openai/primary* | 5 h |")).unwrap_or("");
    let funded_weekly = funded.lines().find(|l| l.starts_with("openai/primary* | 7 d |")).unwrap_or("");
    let funded_scoped = funded.lines().find(|l| l.starts_with("openai/primary* | GPT-5 Codex Spark · 7 d |")).unwrap_or("");
    let funded_credits = funded.lines().find(|l| l.starts_with("openai/primary* | credits |")).unwrap_or("");
    assert!(funded_session.ends_with("| ok"), "non-spent plan window stays ok: {funded_session}");
    assert!(funded_weekly.ends_with("| ok (extra credits)"), "spent OpenAI plan window with credits must say ok (extra credits): {funded}");
    assert!(funded_scoped.ends_with("| limited"), "model-scoped Codex window must not claim extra credits cover it: {funded_scoped}");
    assert!(funded_credits.contains("| credits | - | 62,036 | - |") && funded_credits.ends_with("| ok"), "credits row must show truncated balance: {funded}");

    // Sub-1 positive balance must show fractional digits, never 0.
    engine.usage.put(&key, &json!({
        "available": true, "limits": base_limits,
        "credits": {"balance": 0.4, "unit": "credits", "unlimited": false}
    }));
    let (sub_one, _) = turn_board(&engine, "openai", None, "sol", "synthetic-header-fixture");
    let sub_one_credits = sub_one.lines().find(|l| l.starts_with("openai/primary* | credits |")).unwrap_or("");
    assert!(sub_one_credits.contains("| credits | - | 0.4 | - |"), "sub-1 balance must not truncate to 0: {sub_one}");

    // Unlimited credits: shows "unlimited" in amount column and ok (extra credits) on spent plan window.
    engine.usage.put(&key, &json!({
        "available": true, "limits": base_limits,
        "credits": {"balance": null, "unit": "credits", "unlimited": true}
    }));
    let (unlim, _) = turn_board(&engine, "openai", None, "sol", "synthetic-header-fixture");
    let unlim_weekly = unlim.lines().find(|l| l.starts_with("openai/primary* | 7 d |")).unwrap_or("");
    let unlim_credits = unlim.lines().find(|l| l.starts_with("openai/primary* | credits |")).unwrap_or("");
    assert!(unlim_weekly.ends_with("| ok (extra credits)"), "unlimited credits must cover spent plan window: {unlim}");
    assert!(unlim_credits.contains("| credits | - | unlimited | - |") && unlim_credits.ends_with("| ok"), "unlimited credits row: {unlim}");

    // Marked OpenAI account with credits still surfaces the recorded capacity mark.
    let marked_key = codex_key(marked_acc.config_dir.as_deref());
    engine.usage.put(&marked_key, &json!({
        "available": true,
        "limits": [{"kind": "weekly_all", "group": "codex", "label": "7 d", "percent": 100.0, "is_active": true, "resets_at": future}],
        "credits": {"balance": 50.0, "unit": "credits", "unlimited": false}
    }));
    let (marked_board, _) = turn_board(&engine, "openai", None, "sol", "synthetic-header-fixture");
    let marked_row = marked_board.lines().find(|l| l.starts_with("openai-1 | 7 d |")).unwrap_or("");
    assert!(marked_row.contains("| limited (marked)"), "recorded capacity mark must not be hidden as ok (extra credits): {marked_row}");

    // Non-OpenAI reading (Claude) with USD credits displays its credits row but keeps 100% window "limited".
    let claude_k = claude_key(None);
    engine.usage.put(&claude_k, &json!({
        "available": true,
        "limits": [{"kind": "weekly_all", "group": "weekly_all", "percent": 100.0, "is_active": true, "resets_at": future}],
        "credits": {"balance": 12.5, "unit": "USD", "unlimited": false}
    }));
    let (claude_board, _) = turn_board(&engine, "openai", None, "sol", "synthetic-header-fixture");
    let claude_weekly = claude_board.lines().find(|l| l.starts_with("claude/primary | weekly |")).unwrap_or("");
    let claude_credits = claude_board.lines().find(|l| l.starts_with("claude/primary | credits |")).unwrap_or("");
    assert!(claude_weekly.ends_with("| limited"), "Claude 100% must stay limited (openai_has_credits is OpenAI-only): {claude_weekly}");
    assert!(claude_credits.contains("| credits | - | $12.50 | - |"), "Claude credits row formats currency: {claude_board}");
}

#[tokio::test]
async fn header_usage_openai_credits_delta_material_without_percent_noise() {
    let engine = synthetic_engine();
    let key = codex_key(None);
    let future = iso(Utc::now() + chrono::Duration::days(5));
    let put = |credits: Value| {
        let mut doc = json!({
            "available": true,
            "limits": [{"kind": "weekly_all", "group": "codex", "label": "7 d", "percent": 100.0, "is_active": true, "resets_at": future}],
        });
        if !credits.is_null() {
            doc["credits"] = credits;
        }
        engine.usage.put(&key, &doc);
    };
    let take = |prior: &Value| turn_snapshot(&engine, "openai", None, "sol", "synthetic-header-fixture", "s", prior);

    // #1: 100%, no credits.
    put(Value::Null);
    let s1 = take(&Value::Null);
    assert!(s1.text.contains("| limited") && !s1.text.contains("| credits |"), "{}", s1.text);
    let mut prior = s1.record.unwrap();

    // Unfunded -> funded: material DELTA adding credits row and changing 7 d to ok (extra credits).
    put(json!({"balance": 62036.64, "unit": "credits", "unlimited": false}));
    let s2 = take(&prior);
    assert!(s2.text.contains("DELTA") && s2.text.contains("| ok (extra credits)") && s2.text.contains("| credits | - | 62,036 |"),
        "unfunded -> funded must emit DELTA: {}", s2.text);
    prior = s2.record.unwrap();

    // Small spend within the same credit band: no per-cent / micro-tick noise.
    put(json!({"balance": 62020.10, "unit": "credits", "unlimited": false}));
    let quiet = take(&prior);
    assert_eq!(quiet.text.lines().count(), 1, "small balance tick within band must not emit DELTA: {}", quiet.text);
    assert!(quiet.text.contains("unchanged since"), "{}", quiet.text);
    prior = quiet.record.unwrap();

    // Smaller-scale per-cent tick (12.50 -> 12.49): crossing into 12.50 is material, 12.50 -> 12.49 is quiet.
    put(json!({"balance": 12.50, "unit": "credits", "unlimited": false}));
    let drop = take(&prior);
    assert!(drop.text.contains("DELTA") && drop.text.contains("| credits | - | 12 |"), "major drop must emit DELTA: {}", drop.text);
    prior = drop.record.unwrap();

    put(json!({"balance": 12.49, "unit": "credits", "unlimited": false}));
    let cent = take(&prior);
    assert_eq!(cent.text.lines().count(), 1, "per-cent balance change must not emit DELTA: {}", cent.text);
    prior = cent.record.unwrap();

    // Finite -> unlimited: material DELTA.
    put(json!({"balance": null, "unit": "credits", "unlimited": true}));
    let unlim = take(&prior);
    assert!(unlim.text.contains("DELTA") && unlim.text.contains("| credits | - | unlimited |"), "finite -> unlimited must emit DELTA: {}", unlim.text);
    prior = unlim.record.unwrap();

    // Fresh -> stale on funded reading: material DELTA, historical credits stay visible with stale provenance,
    // and the spent plan window reverts from ok (extra credits) to limited.
    let mut cached = engine.usage.cache.pin().get(&key).unwrap().clone();
    cached.at = Instant::now() - Duration::from_secs(901);
    engine.usage.cache.pin().insert(key.clone(), cached);
    let stale = take(&prior);
    let stale_weekly = stale.text.lines().find(|l| l.starts_with("openai/primary* | 7 d |")).unwrap_or("");
    let stale_credits = stale.text.lines().find(|l| l.starts_with("openai/primary* | credits |")).unwrap_or("");
    assert!(stale.text.contains("DELTA") && stale.text.contains("stale"), "fresh -> stale on credits must emit DELTA: {}", stale.text);
    assert!(stale_weekly.ends_with("| limited"), "stale funded OpenAI window must revert to limited: {}", stale.text);
    assert!(stale_credits.contains("| credits | - | unlimited | - |") && stale_credits.ends_with("| stale"),
        "stale funded OpenAI reading must keep historical credits visible with stale state: {}", stale.text);
    prior = stale.record.unwrap();

    // Funded -> zero balance: material DELTA restoring "limited" and removing the credits row.
    put(json!({"balance": 0.0, "unit": "credits", "unlimited": false}));
    let gone = take(&prior);
    assert!(gone.text.contains("DELTA") && gone.text.contains("| limited") && gone.text.contains("Removed: openai/primary|credits"),
        "funded -> zero must restore limited and remove credits row: {}", gone.text);
}

#[tokio::test]
async fn header_usage_openai_credits_require_fresh_signed_in_evidence() {
    let mut engine = synthetic_engine();
    let future = iso(Utc::now() + chrono::Duration::days(5));
    let ambient_alias = crate::accounts::AccountInfo {
        id: "openai-ambient".into(), provider: "openai".into(), kind: "subscription".into(),
        label: "Ambient alias".into(), email: None, tint_ordinal: 0,
        auth: "authenticated".into(), config_dir: Some("synthetic-ambient-codex".into()),
        enabled: true, origin_org: None, marks: Default::default(), ord: 0, ambient: true,
        credential: 0, harness: None,
    };
    let signed_out_reg = crate::accounts::AccountInfo {
        id: "openai-2".into(), provider: "openai".into(), kind: "subscription".into(),
        label: "Signed out secondary".into(), email: None, tint_ordinal: 0,
        auth: "signed_out".into(), config_dir: Some("synthetic-signed-out-openai".into()),
        enabled: true, origin_org: None, marks: Default::default(), ord: 1, ambient: false,
        credential: 0, harness: None,
    };
    Arc::get_mut(&mut engine).unwrap().accounts = crate::accounts::Accounts::for_tests(vec![
        ambient_alias.clone(),
        signed_out_reg.clone(),
    ]);

    let key = codex_key(None);
    let limits = json!([
        {"kind": "session", "group": "codex", "label": "5 h", "percent": 15.0, "is_active": false, "resets_at": future},
        {"kind": "weekly_all", "group": "codex", "label": "7 d", "percent": 100.0, "is_active": true, "resets_at": future},
    ]);
    let funded_doc = json!({
        "available": true,
        "limits": limits,
        "credits": {"balance": 12345.67, "unit": "credits", "unlimited": false},
    });
    let take = |prior: &Value| turn_snapshot(&engine, "openai", None, "sol", "synthetic-header-fixture", "s", prior);

    // 1. Fresh, signed-in control: 7 d reads ok (extra credits), credits row reads ok.
    engine.usage.put(&key, &funded_doc);
    let s1 = take(&Value::Null);
    let w1 = s1.text.lines().find(|l| l.starts_with("openai/primary* | 7 d |")).unwrap_or("");
    let c1 = s1.text.lines().find(|l| l.starts_with("openai/primary* | credits |")).unwrap_or("");
    assert!(w1.ends_with("| ok (extra credits)"), "fresh funded control must say ok (extra credits): {}", s1.text);
    assert!(c1.contains("| credits | - | 12,345 | - |") && c1.ends_with("| ok"), "fresh credits row: {}", s1.text);
    let mut prior = s1.record.unwrap();

    // 2. Stale at exact 900s boundary (cache age): historical credits stay visible with stale provenance,
    //    spent 7 d window must NOT say ok (extra credits).
    engine.usage.put_for_tests(&key, &funded_doc, Duration::from_secs(900));
    let s2 = take(&prior);
    let w2 = s2.text.lines().find(|l| l.starts_with("openai/primary* | 7 d |")).unwrap_or("");
    let c2 = s2.text.lines().find(|l| l.starts_with("openai/primary* | credits |")).unwrap_or("");
    assert!(s2.text.contains("DELTA"), "fresh -> stale must emit DELTA: {}", s2.text);
    assert!(w2.ends_with("| limited") && !w2.contains("ok (extra credits)"), "stale 900s window must be limited: {}", s2.text);
    assert!(c2.contains("| credits | - | 12,345 | - |") && c2.contains("stale") && c2.ends_with("| stale"),
        "stale credits row must keep amount with stale provenance: {}", s2.text);
    prior = s2.record.unwrap();

    // 3a. Just-inserted reading with explicit 900s-old provider observed_at must display
    //     that measurement timestamp and stale freshness in Observed, matching State.
    let stale_ts = iso(Utc::now() - chrono::Duration::seconds(900));
    let mut stale_obs_doc = funded_doc.clone();
    stale_obs_doc["observed_at"] = json!(stale_ts);
    engine.usage.put(&key, &stale_obs_doc);
    let (stale_obs_board, _) = turn_board(&engine, "openai", None, "sol", "synthetic-header-fixture");
    let wb_stale: Vec<&str> = stale_obs_board
        .lines()
        .find(|l| l.starts_with("openai/primary* | 7 d |"))
        .unwrap_or("")
        .split(" | ")
        .collect();
    let cb_stale: Vec<&str> = stale_obs_board
        .lines()
        .find(|l| l.starts_with("openai/primary* | credits |"))
        .unwrap_or("")
        .split(" | ")
        .collect();
    assert_eq!(wb_stale.len(), 7, "7 d board row columns: {stale_obs_board}");
    assert_eq!(cb_stale.len(), 7, "credits board row columns: {stale_obs_board}");
    assert!(
        wb_stale[5].starts_with(&stale_ts) && wb_stale[5].contains("(15m, stale)") && !wb_stale[5].contains("fresh"),
        "7 d Observed column must use explicit 900s-old measurement time and stale freshness: {stale_obs_board}"
    );
    assert_eq!(wb_stale[6], "limited", "7 d must stay limited on stale observed_at: {stale_obs_board}");
    assert_eq!(cb_stale[3], "12,345", "credits amount kept on stale observed_at: {stale_obs_board}");
    assert!(
        cb_stale[5].starts_with(&stale_ts) && cb_stale[5].contains("(15m, stale)") && !cb_stale[5].contains("fresh"),
        "credits Observed column must use explicit 900s-old measurement time and stale freshness: {stale_obs_board}"
    );
    assert_eq!(cb_stale[6], "stale", "credits State must be stale on 900s-old observed_at: {stale_obs_board}");

    // 3b. Just-inserted reading with explicit fresh provider observed_at (120s ago) must display
    //     that measurement timestamp (not cache insertion time) and fresh/ok state.
    let fresh_ts = iso(Utc::now() - chrono::Duration::seconds(120));
    let mut fresh_obs_doc = funded_doc.clone();
    fresh_obs_doc["observed_at"] = json!(fresh_ts);
    engine.usage.put(&key, &fresh_obs_doc);
    let (fresh_obs_board, _) = turn_board(&engine, "openai", None, "sol", "synthetic-header-fixture");
    let wb_fresh: Vec<&str> = fresh_obs_board
        .lines()
        .find(|l| l.starts_with("openai/primary* | 7 d |"))
        .unwrap_or("")
        .split(" | ")
        .collect();
    let cb_fresh: Vec<&str> = fresh_obs_board
        .lines()
        .find(|l| l.starts_with("openai/primary* | credits |"))
        .unwrap_or("")
        .split(" | ")
        .collect();
    assert!(
        cb_fresh.len() == 7 && cb_fresh[5].starts_with(&fresh_ts) && cb_fresh[5].contains("(2m, fresh)"),
        "credits Observed column must use explicit fresh measurement time: {fresh_obs_board}"
    );
    assert_eq!(cb_fresh[6], "ok", "fresh explicit observed_at credits row must be ok: {fresh_obs_board}");
    assert_eq!(wb_fresh.get(6).copied(), Some("ok (extra credits)"), "fresh explicit observed_at 7 d must be ok (extra credits): {fresh_obs_board}");

    // 3c. Just-inserted reading with explicitly invalid or future observed_at must stay unknown
    //     in both Observed and credits State (never manufacturing fresh insertion time or stale).
    for bad_obs in [
        json!("not-a-timestamp"),
        Value::Null,
        json!(iso(Utc::now() + chrono::Duration::seconds(60))),
    ] {
        let mut bad_obs_doc = funded_doc.clone();
        bad_obs_doc["observed_at"] = bad_obs.clone();
        engine.usage.put(&key, &bad_obs_doc);
        let (board, _) = turn_board(&engine, "openai", None, "sol", "synthetic-header-fixture");
        let wb: Vec<&str> = board
            .lines()
            .find(|l| l.starts_with("openai/primary* | 7 d |"))
            .unwrap_or("")
            .split(" | ")
            .collect();
        let cb: Vec<&str> = board
            .lines()
            .find(|l| l.starts_with("openai/primary* | credits |"))
            .unwrap_or("")
            .split(" | ")
            .collect();
        assert_eq!(wb.len(), 7, "7 d columns for bad/future observed_at {bad_obs}: {board}");
        assert_eq!(cb.len(), 7, "credits columns for bad/future observed_at {bad_obs}: {board}");
        assert_eq!(
            wb[5], "- (unknown)",
            "7 d Observed column must be unknown for invalid/future observed_at {bad_obs}: {board}"
        );
        assert_eq!(
            wb[6], "limited",
            "invalid/future observed_at {bad_obs} must not override 7 d to ok (extra credits): {board}"
        );
        assert_eq!(cb[3], "12,345", "credits amount kept for invalid/future observed_at {bad_obs}: {board}");
        assert_eq!(
            cb[5], "- (unknown)",
            "credits Observed column must be unknown for invalid/future observed_at {bad_obs}: {board}"
        );
        assert_eq!(
            cb[6], "unknown",
            "credits State must be unknown for invalid/future observed_at {bad_obs}: {board}"
        );
    }

    // 4. Refresh back to fresh -> restores ok (extra credits) and ok credits state.
    engine.usage.put(&key, &funded_doc);
    let s4 = take(&prior);
    let w4 = s4.text.lines().find(|l| l.starts_with("openai/primary* | 7 d |")).unwrap_or("");
    let c4 = s4.text.lines().find(|l| l.starts_with("openai/primary* | credits |")).unwrap_or("");
    assert!(w4.ends_with("| ok (extra credits)"), "refreshed reading must restore ok (extra credits): {}", s4.text);
    assert!(c4.ends_with("| ok"), "refreshed credits row must restore ok: {}", s4.text);
    prior = s4.record.unwrap();

    // 5. Signed-out via recent negative auth evidence on physical ambient alias while primary cache stays fresh.
    let alias_key = codex_key(ambient_alias.config_dir.as_deref());
    engine.usage.auth.pin().insert(alias_key.clone(), AuthEvidence { at: Instant::now(), required: Some(true) });
    let s5 = take(&prior);
    let w5 = s5.text.lines().find(|l| l.starts_with("openai/primary* | 7 d |")).unwrap_or("");
    let c5 = s5.text.lines().find(|l| l.starts_with("openai/primary* | credits |")).unwrap_or("");
    assert!(s5.text.contains("DELTA"), "sign-out on alias must emit DELTA: {}", s5.text);
    assert!(w5.ends_with("| limited") && !w5.contains("ok (extra credits)"),
        "signed-out alias must prevent ok (extra credits) on primary: {}", s5.text);
    assert!(c5.contains("| credits | - | 12,345 | - |") && c5.ends_with("| signed out"),
        "signed-out primary must keep historical credits visible as signed out: {}", s5.text);
    engine.usage.auth.pin().remove(&alias_key);

    // 6. Signed-out via reauth_required directly on the cached reading.
    let mut reauth_doc = funded_doc.clone();
    reauth_doc["reauth_required"] = json!(true);
    engine.usage.put(&key, &reauth_doc);
    let (reauth_board, _) = turn_board(&engine, "openai", None, "sol", "synthetic-header-fixture");
    let wr = reauth_board.lines().find(|l| l.starts_with("openai/primary* | 7 d |")).unwrap_or("");
    let cr = reauth_board.lines().find(|l| l.starts_with("openai/primary* | credits |")).unwrap_or("");
    assert!(wr.ends_with("| limited") && !wr.contains("ok (extra credits)"),
        "reauth_required reading must not override to ok (extra credits): {reauth_board}");
    assert!(cr.contains("| credits | - | 12,345 | - |") && cr.ends_with("| signed out"),
        "reauth_required reading must keep historical credits visible as signed out: {reauth_board}");

    // 7. Registered secondary account with auth="signed_out" and fresh funded cache must not override 7 d.
    let reg_key = codex_key(signed_out_reg.config_dir.as_deref());
    engine.usage.put(&reg_key, &funded_doc);
    let (reg_board, _) = turn_board(&engine, "openai", None, "sol", "synthetic-header-fixture");
    let wreg = reg_board.lines().find(|l| l.starts_with("openai-2 | 7 d |")).unwrap_or("");
    let creg = reg_board.lines().find(|l| l.starts_with("openai-2 | credits |")).unwrap_or("");
    assert!(wreg.ends_with("| limited") && !wreg.contains("ok (extra credits)"),
        "signed_out registered account must not say ok (extra credits): {reg_board}");
    assert!(creg.contains("| credits | - | 12,345 | - |") && creg.ends_with("| signed out"),
        "signed_out registered account must keep historical credits visible as signed out: {reg_board}");

    // 8. Claude extra usage keeps historical amount visible with stale / unknown / signed out provenance.
    let claude_k = claude_key(None);
    let claude_doc = json!({
        "available": true,
        "limits": [{"kind": "weekly_all", "group": "weekly_all", "percent": 100.0, "is_active": true, "resets_at": future}],
        "extra_usage": {"enabled": true, "used": 12.40, "monthly_limit": 50.00, "utilization": 24.8, "currency": "USD"},
    });
    engine.usage.put_for_tests(&claude_k, &claude_doc, Duration::from_secs(900));
    let (claude_stale, _) = turn_board(&engine, "claude", None, "opus", "synthetic-header-fixture");
    let ce_stale = claude_stale.lines().find(|l| l.starts_with("claude/primary* | extra usage |")).unwrap_or("");
    assert!(ce_stale.contains("$12.40 of $50.00") && ce_stale.ends_with("| stale"),
        "stale Claude extra usage must keep amount with stale state: {claude_stale}");

    let claude_stale_ts = iso(Utc::now() - chrono::Duration::seconds(900));
    let mut claude_stale_obs = claude_doc.clone();
    claude_stale_obs["observed_at"] = json!(claude_stale_ts);
    engine.usage.put(&claude_k, &claude_stale_obs);
    let (claude_obs_stale, _) = turn_board(&engine, "claude", None, "opus", "synthetic-header-fixture");
    let ce_obs_stale: Vec<&str> = claude_obs_stale
        .lines()
        .find(|l| l.starts_with("claude/primary* | extra usage |"))
        .unwrap_or("")
        .split(" | ")
        .collect();
    assert!(
        ce_obs_stale.len() == 7 && ce_obs_stale[5].starts_with(&claude_stale_ts) && ce_obs_stale[5].contains(", stale)"),
        "Claude extra usage Observed column must use explicit 900s-old timestamp and stale freshness: {claude_obs_stale}"
    );
    assert_eq!(ce_obs_stale[6], "stale", "Claude extra usage State must be stale: {claude_obs_stale}");

    let mut claude_bad_obs = claude_doc.clone();
    claude_bad_obs["observed_at"] = json!("invalid-ts");
    engine.usage.put(&claude_k, &claude_bad_obs);
    let (claude_obs_unk, _) = turn_board(&engine, "claude", None, "opus", "synthetic-header-fixture");
    let ce_obs_unk: Vec<&str> = claude_obs_unk
        .lines()
        .find(|l| l.starts_with("claude/primary* | extra usage |"))
        .unwrap_or("")
        .split(" | ")
        .collect();
    assert!(
        ce_obs_unk.len() == 7 && ce_obs_unk[5] == "- (unknown)" && ce_obs_unk[6] == "unknown",
        "Claude extra usage with invalid observed_at must report unknown provenance: {claude_obs_unk}"
    );

    engine.usage.put(&claude_k, &claude_doc);
    engine.usage.auth.pin().insert(claude_k.clone(), AuthEvidence { at: Instant::now(), required: Some(true) });
    let (claude_out, _) = turn_board(&engine, "claude", None, "opus", "synthetic-header-fixture");
    let ce_out = claude_out.lines().find(|l| l.starts_with("claude/primary* | extra usage |")).unwrap_or("");
    assert!(ce_out.contains("$12.40 of $50.00") && ce_out.ends_with("| signed out"),
        "signed-out Claude extra usage must keep amount with signed out state: {claude_out}");
}

#[tokio::test]
async fn header_usage_claude_extra_usage_row_display_only_and_deltas() {
    let engine = synthetic_engine();
    let key = claude_key(None);
    let future = iso(Utc::now() + chrono::Duration::days(5));
    let monthly_reset = iso(Utc::now() + chrono::Duration::days(18));
    let put = |extra: Value| {
        let mut doc = json!({
            "available": true,
            "limits": [
                {"kind": "session", "group": "session", "percent": 30.0, "is_active": false, "resets_at": future},
                {"kind": "weekly_all", "group": "weekly_all", "percent": 100.0, "is_active": true, "resets_at": future},
            ],
        });
        if !extra.is_null() {
            doc["extra_usage"] = extra;
        }
        engine.usage.put(&key, &doc);
    };
    let take = |prior: &Value| turn_snapshot(&engine, "claude", None, "opus", "synthetic-header-fixture", "s", prior);

    // Control 1: missing extra_usage block -> no "extra usage" row (unknown is never zero).
    put(Value::Null);
    let s1 = take(&Value::Null);
    assert!(!s1.text.contains("| extra usage |"), "missing extra_usage must show nothing: {}", s1.text);
    let mut prior = s1.record.unwrap();

    // Control 2: disabled extra_usage -> still no "extra usage" row on board.
    put(json!({"enabled": false, "used": null, "monthly_limit": null, "utilization": null, "currency": "USD", "resets_at": null}));
    let disabled = take(&prior);
    assert!(!disabled.text.contains("| extra usage |"), "disabled extra_usage must not show board row: {}", disabled.text);
    prior = disabled.record.unwrap();

    // Enabled extra_usage: emits DELTA adding "extra usage" row with "$12.40 of $50.00" and "25%",
    // while Claude's 100% weekly plan window STAYS "limited" (display only; at_limit/has_room unchanged).
    put(json!({
        "enabled": true, "used": 12.40, "monthly_limit": 50.00,
        "utilization": 24.8, "currency": "USD", "resets_at": monthly_reset
    }));
    let s2 = take(&prior);
    let eu_line = s2.text.lines().find(|l| l.starts_with("claude/primary* | extra usage |")).unwrap_or("");
    assert!(s2.text.contains("DELTA"), "enabling extra_usage must emit DELTA: {}", s2.text);
    assert!(eu_line.contains("| extra usage | 25% | $12.40 of $50.00 |") && eu_line.ends_with("| ok"),
        "Claude extra usage row must show percent and used of limit: {}", s2.text);
    let (full_enabled, _) = turn_board(&engine, "claude", None, "opus", "synthetic-header-fixture");
    let claude_weekly = full_enabled.lines().find(|l| l.starts_with("claude/primary* | weekly |")).unwrap_or("");
    assert!(claude_weekly.ends_with("| limited"), "Claude 100% weekly must remain limited when extra usage is enabled: {full_enabled}");
    assert!(at_limit(&engine, None, "opus").is_some(), "Claude at_limit must remain unchanged when extra usage is enabled");
    assert!(!has_room(&engine, None, "opus"), "Claude has_room must remain unchanged when extra usage is enabled");
    prior = s2.record.unwrap();

    // Per-cent spend tick within same 5% band ($12.40 -> $12.45): no DELTA noise.
    put(json!({
        "enabled": true, "used": 12.45, "monthly_limit": 50.00,
        "utilization": 24.9, "currency": "USD", "resets_at": monthly_reset
    }));
    let quiet = take(&prior);
    assert_eq!(quiet.text.lines().count(), 1, "per-cent extra usage tick must not emit DELTA: {}", quiet.text);
    prior = quiet.record.unwrap();

    // Crossing a 5% band ($15.50 of $50.00 = 31%): emits DELTA.
    put(json!({
        "enabled": true, "used": 15.50, "monthly_limit": 50.00,
        "utilization": 31.0, "currency": "USD", "resets_at": monthly_reset
    }));
    let step = take(&prior);
    assert!(step.text.contains("DELTA") && step.text.contains("| extra usage | 31% | $15.50 of $50.00 |"),
        "5% extra usage step must emit DELTA: {}", step.text);
    prior = step.record.unwrap();

    // Reaching 100% of monthly extra usage limit: row state flips to "limited".
    put(json!({
        "enabled": true, "used": 50.00, "monthly_limit": 50.00,
        "utilization": 100.0, "currency": "USD", "resets_at": monthly_reset
    }));
    let capped = take(&prior);
    let cap_line = capped.text.lines().find(|l| l.starts_with("claude/primary* | extra usage |")).unwrap_or("");
    assert!(capped.text.contains("DELTA") && cap_line.contains("| 100% | $50.00 of $50.00 |") && cap_line.ends_with("| limited"),
        "spent monthly extra usage limit must say limited: {}", capped.text);
    prior = capped.record.unwrap();

    // Disabling extra_usage: removes the row in DELTA.
    put(json!({"enabled": false, "used": null, "monthly_limit": null, "utilization": null, "currency": "USD", "resets_at": null}));
    let off = take(&prior);
    assert!(off.text.contains("DELTA") && off.text.contains("Removed: claude/primary|extra_usage"),
        "disabling extra_usage must remove board row: {}", off.text);
}
