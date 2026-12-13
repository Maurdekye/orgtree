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

    // Fresh -> stale on funded reading: material DELTA.
    let mut cached = engine.usage.cache.pin().get(&key).unwrap().clone();
    cached.at = Instant::now() - Duration::from_secs(901);
    engine.usage.cache.pin().insert(key.clone(), cached);
    let stale = take(&prior);
    assert!(stale.text.contains("DELTA") && stale.text.contains("stale"), "fresh -> stale on credits must emit DELTA: {}", stale.text);
    prior = stale.record.unwrap();

    // Funded -> zero balance: material DELTA restoring "limited" and removing the credits row.
    put(json!({"balance": 0.0, "unit": "credits", "unlimited": false}));
    let gone = take(&prior);
    assert!(gone.text.contains("DELTA") && gone.text.contains("| limited") && gone.text.contains("Removed: openai/primary|credits"),
        "funded -> zero must restore limited and remove credits row: {}", gone.text);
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
