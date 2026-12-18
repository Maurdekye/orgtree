//! On-demand usage: authorized cached lanes, with one explicit refresh.
use super::Done;
use crate::accounts::AccountInfo;
use crate::engine::Engine;
use crate::runtime::Caller;
use crate::usage::{query::Selection, RefreshGate};
use anyhow::Result;
use chrono::Utc;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::Arc;

struct Lane {
    id: String,
    provider: String,
    key: String,
    account: Option<AccountInfo>,
    enabled: bool,
    local_cap: Option<i64>,
}

#[nolog]
fn lanes(engine: &Engine, org: &str) -> BTreeMap<String, Lane> {
    let mut out = BTreeMap::new();
    let view = engine.accounts.view();
    for p in ["claude", "openai", "google"] {
        let id = crate::org_accounts::primary(p);
        let key = match p {
            "claude" => crate::usage::claude_key(None),
            "openai" => crate::usage::codex_key(None),
            _ => "agy".into(),
        };
        out.insert(
            id.clone(),
            Lane {
                id,
                provider: p.into(),
                key,
                account: None,
                enabled: crate::accounts::active(engine, p, None),
                local_cap: None,
            },
        );
    }
    // Muse's own sign-in, once Muse is installed (its lane reads as Muse dated it)
    if engine.providers.state.load().muse.installed {
        let id = crate::org_accounts::primary("muse");
        out.insert(
            id.clone(),
            Lane {
                id,
                provider: "muse".into(),
                key: crate::usage::muse_key(None),
                account: None,
                enabled: crate::accounts::active(engine, "muse", None),
                local_cap: None,
            },
        );
    }
    // every OpenRouter key is a registry row below, by its id
    for a in view.all().into_iter().filter(|a| a.available_origin(org)) {
        let id = crate::org_accounts::lane_of(a);
        let key = if a.provider == "openrouter" {
            id.clone()
        } else if a.is_apikey() {
            format!("apikey:{}", a.id)
        } else {
            match a.provider.as_str() {
                "claude" => crate::usage::claude_key(a.config_dir.as_deref()),
                "openai" => crate::usage::codex_key(a.config_dir.as_deref()),
                "google" => "agy".into(),
                "muse" => crate::usage::muse_key(a.config_dir.as_deref()),
                _ => format!("unsupported:{}", a.id),
            }
        };
        out.insert(
            id.clone(),
            Lane {
                id,
                provider: a.provider.clone(),
                key,
                enabled: crate::accounts::active(engine, &a.provider, Some(a)),
                account: Some(a.clone()),
                local_cap: None,
            },
        );
    }
    for srv in crate::langserver::servers(engine) {
        let Some(id) = srv["id"].as_str() else {
            continue;
        };
        let id = format!("langserver:{id}");
        out.insert(
            id.clone(),
            Lane {
                id,
                provider: "langserver".into(),
                key: String::new(),
                account: None,
                enabled: srv["enabled"] != false,
                local_cap: Some(srv["max_agents"].as_i64().unwrap_or(1)),
            },
        );
    }
    // Match the canonical app-wide provider switch as well as each lane's
    // account/server switch. Inspection of either inactive state stays valid.
    for lane in out.values_mut() {
        lane.enabled &= engine.settings.provider_enabled(&lane.provider);
    }
    out.retain(|id, _| crate::org_accounts::allowed(Some(org), id));
    out
}

#[logged]
fn selectors(args: &Value, key: &str) -> Result<Option<Vec<String>>> {
    let Some(v) = args.get(key) else {
        return Ok(None);
    };
    let Some(values) = v.as_array().filter(|v| !v.is_empty() && v.len() <= 32) else {
        crate::refuse!(
            BadRequest,
            "{key} must contain 1 through 32 exact identifiers"
        );
    };
    let mut out = Vec::new();
    for v in values {
        let Some(s) = v.as_str().filter(|s| !s.is_empty() && s.len() <= 256) else {
            crate::refuse!(
                BadRequest,
                "{key} must contain nonempty identifier strings (at most 256 bytes)"
            );
        };
        if !out.iter().any(|v| v == s) {
            out.push(s.to_string());
        }
    }
    Ok(Some(out))
}

#[nolog]
fn auth_required(engine: &Engine, lane: &Lane) -> Option<bool> {
    if lane.local_cap.is_some() {
        return None;
    }
    if crate::usage::lane_account_signed_out(engine, &lane.provider, lane.account.as_ref()) {
        return Some(true);
    }
    crate::usage::lane_reauth_required(engine, &lane.provider, &lane.key, lane.account.as_ref())
}

#[nolog]
fn row(
    engine: &Engine,
    lane: &Lane,
    own: &str,
    selection: &Selection,
    auth: Option<bool>,
) -> Value {
    let now = Utc::now();
    let mut v = if let Some(cap) = lane.local_cap {
        json!({"available":false,"reason":"unsupported","freshness":"unknown","observed_at":null,
            "age_seconds":null,"quota":"unsupported","concurrency_cap":cap,"windows":[]})
    } else {
        engine.usage.snapshot_selected(&lane.key, now, selection)
    };
    let signed_out = lane.local_cap.is_none()
        && crate::usage::lane_account_signed_out(engine, &lane.provider, lane.account.as_ref());
    let effective_auth = if signed_out { Some(true) } else { auth };
    crate::usage::query::overlay_auth(&mut v, effective_auth);
    v["account"] = json!(lane.id);
    v["provider"] = json!(lane.provider);
    v["enabled"] = json!(lane.enabled);
    v["own_account"] = json!(lane.id == own);
    if lane.provider != "openrouter" && lane.account.as_ref().is_some_and(AccountInfo::is_apikey) {
        v["quota"] = json!("unsupported");
        v["source"] = json!("local_metering");
    }
    if v.get("source").is_none() {
        v["source"] = json!(if lane.local_cap.is_some() {
            "local_configuration"
        } else {
            "provider_cache"
        });
    }
    let openai_credits = v["available"] == true
        && v["freshness"] == "fresh"
        && !signed_out
        && crate::usage::openai_has_credits(&lane.provider, &v);
    if let Some(windows) = v["windows"].as_array_mut() {
        windows.retain(|w| selection.window(w));
        for w in windows {
            let marked = lane.account.as_ref().is_some_and(|a| {
                match (lane.provider.as_str(), w["group"].as_str().unwrap_or("")) {
                    ("google", "3p-5h" | "3p-weekly") => a.limited_for("agy-sonnet", now).is_some(),
                    ("google", "gemini-5h" | "gemini-weekly") => {
                        a.limited_for("flash", now).is_some()
                    }
                    _ => a.limited(now).is_some(),
                }
            });
            let covered_by_credits =
                openai_credits && crate::usage::spends(&lane.provider, "", w);
            w["marked"] = json!(marked);
            w["state"] = json!(if w["limited"] == true && !covered_by_credits {
                "limited"
            } else if marked {
                "marked"
            } else if w["limited"] == true && covered_by_credits {
                "ok (extra credits)"
            } else if w["limited"] == false {
                "ok"
            } else {
                "unknown"
            });
        }
    }
    v
}

/// Same org lane/origin/allowlist and sanitized fields as cached usage. No
/// inspection grant is needed for the usage already in every turn envelope.
#[nolog]
pub(crate) fn watchdog_rows(engine: &Engine, org: &str) -> Vec<Value> {
    lanes(engine,org).values().map(|l| {
        let mut projected=row(engine,l,"",&Selection::default(),auth_required(engine,l));
        // Registered Google profiles have their own cache; never borrow Primary.
        if let Some(a)=l.account.as_ref().filter(|a|a.provider=="google" && !a.ambient && a.config_dir.as_deref().is_some_and(|s|!s.is_empty())) {
            let mut reading=engine.usage.snapshot_selected(&format!("agy:{}",a.id),Utc::now(),&Selection::default());
            let reg_auth = if crate::usage::account_signed_out(Some(a)) {
                Some(true)
            } else {
                engine.usage.cached_reauth_required(&format!("agy:{}",a.id))
            };
            crate::usage::query::overlay_auth(&mut reading, reg_auth);
            if let Some(o)=reading.as_object(){for (k,v) in o{projected[k]=v.clone();}}
        }
        projected
    }).collect()
}

#[logged]
pub async fn usage(engine: &Arc<Engine>, caller: &Caller, args: &Value) -> Result<Done> {
    let Some(object) = args.as_object() else {
        crate::refuse!(BadRequest, "usage arguments must be an object");
    };
    if object.keys().any(|k| {
        ![
            "accounts",
            "providers",
            "windows",
            "refresh",
            "limit",
            "cursor",
        ]
        .contains(&k.as_str())
    }) {
        crate::refuse!(BadRequest, "unknown usage query argument");
    }
    let selection = Selection {
        accounts: selectors(args, "accounts")?,
        providers: selectors(args, "providers")?,
        windows: selectors(args, "windows")?,
    };
    if selection.providers.as_ref().is_some_and(|v| {
        v.iter().any(|p| {
            !["claude", "openai", "google", "muse", "openrouter", "langserver"].contains(&p.as_str())
        })
    }) {
        crate::refuse!(BadRequest, "unknown usage provider identifier");
    }
    let refresh = match args.get("refresh") {
        None => false,
        Some(Value::Bool(b)) => *b,
        _ => crate::refuse!(BadRequest, "refresh must be true or false"),
    };
    let limit = match args.get("limit") {
        None => 20,
        Some(v) => v
            .as_u64()
            .filter(|n| (1..=100).contains(n))
            .ok_or_else(|| {
                crate::domain::UserError::BadRequest(
                    "limit must be an integer from 1 through 100".into(),
                )
            })? as usize,
    };
    let cursor = match args.get("cursor") {
        None => None,
        Some(v) => Some(v.as_str().filter(|s| s.len() <= 256).ok_or_else(|| {
            crate::domain::UserError::BadRequest("cursor must be an account identifier".into())
        })?),
    };
    if refresh && (selection.accounts.as_ref().map(Vec::len) != Some(1) || cursor.is_some()) {
        crate::refuse!(
            BadRequest,
            "refresh requires exactly one explicit account and no cursor"
        );
    }
    if refresh
        && !crate::domain::tool_groups::enabled(
            &super::caller_tools(engine, caller).await?,
            "runtime",
        )
    {
        crate::refuse!(Forbidden, "fresh usage needs inherited runtime permission");
    }
    let available = lanes(engine, &caller.org_slug);
    if selection
        .accounts
        .as_ref()
        .is_some_and(|ids| ids.iter().any(|id| !available.contains_key(id)))
    {
        crate::refuse!(
            Forbidden,
            "requested usage account is unavailable to this organization"
        );
    }
    if cursor.is_some_and(|c| !available.contains_key(c)) {
        crate::refuse!(BadRequest, "usage cursor is unavailable in this scope");
    }
    let mut candidates: Vec<_> = available
        .values()
        .filter(|l| selection.lane(&l.id, &l.provider) && cursor.is_none_or(|c| l.id.as_str() > c))
        .collect();
    let next = (candidates.len() > limit).then(|| candidates[limit - 1].id.clone());
    candidates.truncate(limit);
    if refresh && candidates.len() != 1 {
        crate::refuse!(
            BadRequest,
            "refresh filters must select the explicit account"
        );
    }
    // Turn admission captures account in ot.turns. A queued next account is
    // never substituted for it; an idle rig call uses the current agent row.
    let client = engine.db.get().await?;
    let a = client
        .query_one(
            "SELECT provider,tier,account FROM ot.agents WHERE id=$1 AND org_id=$2",
            &[&caller.agent_id, &caller.org_id],
        )
        .await?;
    let turn = client.query_opt("SELECT account FROM ot.turns WHERE agent_id=$1 AND ended_at IS NULL ORDER BY started_at DESC LIMIT 1", &[&caller.agent_id]).await?;
    let bound: Option<String> = turn.map(|r| r.get(0)).unwrap_or_else(|| a.get(2));
    let provider: String = a.get(0);
    let tier: String = a.get(1);
    drop(client);
    let own = bound
        .as_deref()
        .and_then(|id| {
            engine
                .accounts
                .view()
                .get(id)
                .map(crate::org_accounts::lane_of)
        })
        .or_else(|| crate::org_accounts::tier_lane(engine, &tier))
        .unwrap_or_else(|| crate::org_accounts::primary(&provider));
    let mut refreshed = None;
    if refresh {
        // Re-read inherited permission after the admission-account DB reads,
        // then take the latest lane snapshot before any external work.
        let tools = super::caller_tools(engine, caller).await?;
        if !crate::domain::tool_groups::enabled(&tools, "inspection")
            || !crate::domain::tool_groups::enabled(&tools, "runtime")
        {
            crate::refuse!(Forbidden, "usage refresh permission changed");
        }
        let current = lanes(engine, &caller.org_slug);
        let Some(lane) = current.get(&candidates[0].id) else {
            crate::refuse!(Forbidden, "usage account became unavailable before refresh");
        };
        if !lane.enabled {
            crate::refuse!(
                Forbidden,
                "inactive accounts can be inspected but cannot be refreshed"
            );
        }
        refreshed = Some(if lane.local_cap.is_some() {
            json!({"status":"unsupported"})
        } else {
            match engine.usage.refresh_gate(&lane.key, &lane.provider) {
                RefreshGate::Skip(status, retry) => {
                    json!({"status":status,"retry_after_seconds":retry})
                }
                RefreshGate::Ready(_permit) => {
                    let succeeded = crate::usage::refresh_permitted(
                        engine,
                        &lane.provider,
                        lane.account
                            .as_ref()
                            .map_or(lane.id.as_str(), |a| a.id.as_str()),
                        lane.account.as_ref().and_then(|a| a.config_dir.as_deref()),
                        lane.provider != "openrouter"
                            && lane.account.as_ref().is_some_and(AccountInfo::is_apikey),
                    )
                    .await;
                    json!({"status":if succeeded { "attempted" } else { "failed" }})
                }
            }
        });
        // Permissions and account allowlists can change while a provider is
        // slow. No saved request retains a removed grant or account scope.
        let tools = super::caller_tools(engine, caller).await?;
        if !crate::domain::tool_groups::enabled(&tools, "inspection")
            || !crate::domain::tool_groups::enabled(&tools, "runtime")
        {
            crate::refuse!(Forbidden, "usage permissions changed during refresh");
        }
        let current = lanes(engine, &caller.org_slug);
        if !current.get(&lane.id).is_some_and(|l| l.enabled) {
            crate::refuse!(
                Forbidden,
                "usage account changed or became unavailable during refresh"
            );
        }
    }
    let tools = super::caller_tools(engine, caller).await?;
    if !crate::domain::tool_groups::enabled(&tools, "inspection") {
        crate::refuse!(Forbidden, "usage inspection permission changed");
    }
    let current = lanes(engine, &caller.org_slug);
    let mut rows = Vec::new();
    for lane in candidates {
        let Some(lane) = current.get(&lane.id) else {
            crate::refuse!(Forbidden, "usage account scope changed");
        };
        let auth = auth_required(engine, lane);
        // Classify with the same final auth observation used by the response,
        // after permission/scope awaits. Keep busy/floor states intact.
        if auth == Some(true) {
            if let Some(result) = refreshed
                .as_mut()
                .filter(|v| matches!(v["status"].as_str(), Some("attempted" | "reused")))
            {
                result["status"] = json!("failed");
            }
        }
        rows.push(row(engine, lane, &own, &selection, auth));
    }
    Done::json(
        &json!({"as_of":crate::util::iso(Utc::now()),"cache_only":!refresh,
        "accounts":rows,"next_cursor":next,"refresh":refreshed}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn temp_engine() -> Arc<Engine> {
        let dir = std::env::temp_dir().join(format!("orgtree-tools-usage-test-{}", uuid::Uuid::new_v4()));
        Engine::for_tests(PathBuf::from(dir))
    }

    /// A registered Antigravity profile reads its own cache (`agy:<id>`), never google/primary's (`agy`): with
    /// the primary at 100 % the profile shows its own 0 %, and a profile with no reading of its own is unknown
    /// (report 2026-12-18 m14e209f8eca2: google-1 showed the primary's Gemini weekly 100 %).
    #[tokio::test]
    async fn a_google_profile_row_shows_its_own_reading_never_the_primarys() {
        let used = |v: &Value| v["windows"].as_array().unwrap().iter().map(|w| w["used_percent"].as_f64().unwrap()).collect::<Vec<_>>();
        let engine = crate::usage::agy_reading_tests::placement_engine(100, 0);
        let all = lanes(&engine, "synthetic-org");
        let primary = row(&engine, &all["google/primary"], "google-2", &Selection::default(), None);
        assert_eq!(used(&primary), [100.0], "control: the primary's own reading");
        let own = row(&engine, &all["google-2"], "google-2", &Selection::default(), None);
        assert_eq!(used(&own), [0.0], "its own cache, not the primary's: {own}");
        assert_eq!(watchdog_rows(&engine, "synthetic-org").iter().find(|r| r["account"] == "google-2").map(used), Some(vec![0.0]));

        let mut fresh = crate::usage::agy_reading_tests::profile("google-3");
        fresh.ord = 1;
        let mut engine = crate::usage::agy_reading_tests::placement_engine(100, 0);
        Arc::get_mut(&mut engine).unwrap().accounts = crate::accounts::Accounts::for_tests(vec![fresh]);
        let all = lanes(&engine, "synthetic-org");
        let new = row(&engine, &all["google-3"], "google-3", &Selection::default(), None);
        assert_eq!((new["available"].as_bool(), new["windows"].clone()), (Some(false), json!([])), "unknown until its own reading: {new}");
    }

    fn openai_lane(id: &str, config_dir: Option<&str>, account: Option<AccountInfo>) -> Lane {
        Lane {
            id: id.into(),
            provider: "openai".into(),
            key: crate::usage::codex_key(config_dir),
            account,
            enabled: true,
            local_cap: None,
        }
    }

    #[test]
    fn openai_credits_appear_on_usage_tool_row_and_override_spent_plan_state() {
        let engine = temp_engine();
        let lane = openai_lane("openai/primary", None, None);
        let reset = crate::util::iso(Utc::now() + chrono::Duration::days(4));
        let limits = json!([
            {"kind": "session", "group": "codex", "label": "5 h", "percent": 40.0, "is_active": false, "resets_at": reset},
            {"kind": "weekly_all", "group": "codex", "label": "7 d", "percent": 100.0, "is_active": true, "resets_at": reset},
            {"kind": "weekly_scoped", "group": "codex_spark", "model": "GPT-5 Codex Spark", "label": "GPT-5 Codex Spark · 7 d", "percent": 100.0, "is_active": true, "resets_at": reset},
        ]);

        // Control: no credits -> spent plan window is "limited" and credits field absent.
        engine.usage.retain_last_good(&lane.key, json!({"available": true, "limits": limits}));
        let plain = row(&engine, &lane, "openai/primary", &Selection::default(), None);
        assert!(plain.get("credits").is_none(), "no credits when absent: {plain}");
        assert_eq!(plain["windows"][0]["state"], "ok");
        assert_eq!(plain["windows"][1]["limited"], true);
        assert_eq!(plain["windows"][1]["state"], "limited");
        assert_eq!(plain["windows"][2]["state"], "limited");

        // Control: zero balance -> unchanged.
        engine.usage.retain_last_good(&lane.key, json!({
            "available": true, "limits": limits,
            "credits": {"balance": 0.0, "unit": "credits", "unlimited": false}
        }));
        let zero = row(&engine, &lane, "openai/primary", &Selection::default(), None);
        assert!(zero.get("credits").is_none(), "zero balance omits credits: {zero}");
        assert_eq!(zero["windows"][1]["state"], "limited");

        // Positive OpenAI balance -> credits object present, spent plan window reads "ok (extra credits)",
        // non-spent plan window stays "ok", model-scoped window stays "limited".
        engine.usage.retain_last_good(&lane.key, json!({
            "available": true, "limits": limits,
            "credits": {"balance": 12.5, "unit": "credits", "unlimited": false}
        }));
        let funded = row(&engine, &lane, "openai/primary", &Selection::default(), None);
        assert_eq!(
            funded["credits"],
            json!({"has_credits": true, "unlimited": false, "balance": 12.5, "unit": "credits"})
        );
        assert_eq!(funded["window_count"], 3);
        assert_eq!(funded["windows"][0]["state"], "ok");
        assert_eq!(funded["windows"][1]["limited"], true);
        assert_eq!(funded["windows"][1]["state"], "ok (extra credits)");
        assert_eq!(funded["windows"][2]["state"], "limited");

        // Window selector still returns account credits without injecting a synthetic window.
        let filtered = row(
            &engine,
            &lane,
            "openai/primary",
            &Selection { windows: Some(vec!["weekly_all".into()]), ..Selection::default() },
            None,
        );
        assert_eq!(filtered["window_count"], 1);
        assert_eq!(filtered["windows"].as_array().unwrap().len(), 1);
        assert_eq!(filtered["windows"][0]["state"], "ok (extra credits)");
        assert_eq!(filtered["credits"]["has_credits"], true);

        // Unlimited OpenAI credits -> credits object has unlimited=true, spent plan window reads "ok (extra credits)".
        engine.usage.retain_last_good(&lane.key, json!({
            "available": true, "limits": limits,
            "credits": {"balance": null, "unit": "credits", "unlimited": true}
        }));
        let unlim = row(&engine, &lane, "openai/primary", &Selection::default(), None);
        assert_eq!(
            unlim["credits"],
            json!({"has_credits": true, "unlimited": true, "balance": null, "unit": "credits"})
        );
        assert_eq!(unlim["windows"][1]["state"], "ok (extra credits)");

        // Active capacity mark overrides "ok (extra credits)" to "marked".
        let mut marked_acc = AccountInfo {
            id: "openai-1".into(), provider: "openai".into(), kind: "subscription".into(),
            label: "openai-1".into(), email: None, tint_ordinal: 0,
            auth: "authenticated".into(), config_dir: Some("synthetic-marked".into()),
            enabled: true, origin_org: None, marks: Default::default(), ord: 0, ambient: false,
            credential: 0, harness: None,
        };
        marked_acc.marks.insert("default".into(), (Utc::now() + chrono::Duration::hours(1), "synthetic".into()));
        let marked_lane = openai_lane("openai-1", Some("synthetic-marked"), Some(marked_acc));
        engine.usage.retain_last_good(&marked_lane.key, json!({
            "available": true, "limits": limits,
            "credits": {"balance": 100.0, "unit": "credits", "unlimited": false}
        }));
        let marked = row(&engine, &marked_lane, "openai/primary", &Selection::default(), None);
        assert_eq!(marked["windows"][1]["marked"], true);
        assert_eq!(marked["windows"][1]["state"], "marked");

        // Claude account with USD credits exposes credits object but keeps 100% weekly_all "limited".
        let claude_lane = Lane {
            id: "claude/primary".into(),
            provider: "claude".into(),
            key: crate::usage::claude_key(None),
            account: None,
            enabled: true,
            local_cap: None,
        };
        engine.usage.retain_last_good(&claude_lane.key, json!({
            "available": true,
            "limits": [{"kind": "weekly_all", "group": "weekly_all", "percent": 100.0, "is_active": true, "resets_at": reset}],
            "credits": {"balance": 12.5, "unit": "USD", "unlimited": false}
        }));
        let claude = row(&engine, &claude_lane, "openai/primary", &Selection::default(), None);
        assert_eq!(
            claude["credits"],
            json!({"has_credits": true, "unlimited": false, "balance": 12.5, "unit": "USD"})
        );
        assert_eq!(claude["windows"][0]["state"], "limited");
    }

    #[test]
    fn claude_extra_usage_appears_on_usage_tool_row_without_clearing_limited_state() {
        let engine = temp_engine();
        let reset = crate::util::iso(Utc::now() + chrono::Duration::days(4));
        let monthly_reset = crate::util::iso(Utc::now() + chrono::Duration::days(20));
        let claude_lane = Lane {
            id: "claude/primary".into(),
            provider: "claude".into(),
            key: crate::usage::claude_key(None),
            account: None,
            enabled: true,
            local_cap: None,
        };
        let limits = json!([
            {"kind": "session", "group": "session", "percent": 20.0, "is_active": false, "resets_at": reset},
            {"kind": "weekly_all", "group": "weekly_all", "percent": 100.0, "is_active": true, "resets_at": reset},
        ]);

        // Missing block -> no extra_usage field.
        engine.usage.retain_last_good(&claude_lane.key, json!({"available": true, "limits": limits}));
        let plain = row(&engine, &claude_lane, "claude/primary", &Selection::default(), None);
        assert!(plain.get("extra_usage").is_none(), "missing extra_usage must be omitted: {plain}");
        assert_eq!(plain["windows"][1]["state"], "limited");

        // Enabled extra_usage -> returned on account row, window_count unchanged, 100% weekly STAYS "limited".
        engine.usage.retain_last_good(&claude_lane.key, json!({
            "available": true,
            "limits": limits,
            "extra_usage": {
                "enabled": true, "used": 12.4, "monthly_limit": 50.0,
                "utilization": 24.8, "currency": "USD", "resets_at": monthly_reset
            }
        }));
        let with_extra = row(&engine, &claude_lane, "claude/primary", &Selection::default(), None);
        assert_eq!(
            with_extra["extra_usage"],
            json!({
                "enabled": true, "used": 12.4, "monthly_limit": 50.0,
                "utilization": 24.8, "currency": "USD", "resets_at": monthly_reset
            })
        );
        assert_eq!(with_extra["window_count"], 2);
        assert_eq!(with_extra["windows"][0]["state"], "ok");
        assert_eq!(with_extra["windows"][1]["limited"], true);
        assert_eq!(with_extra["windows"][1]["state"], "limited");
    }

    #[test]
    fn openai_credits_override_requires_fresh_available_signed_in_evidence() {
        let mut engine = temp_engine();
        let ambient_alias = AccountInfo {
            id: "openai-ambient".into(), provider: "openai".into(), kind: "subscription".into(),
            label: "Ambient alias".into(), email: None, tint_ordinal: 0,
            auth: "authenticated".into(), config_dir: Some("synthetic-ambient-codex".into()),
            enabled: true, origin_org: None, marks: Default::default(), ord: 0, ambient: true,
            credential: 0, harness: None,
        };
        let signed_out_reg = AccountInfo {
            id: "openai-1".into(), provider: "openai".into(), kind: "subscription".into(),
            label: "Signed out secondary".into(), email: None, tint_ordinal: 0,
            auth: "signed_out".into(), config_dir: Some("synthetic-signed-out-openai".into()),
            enabled: true, origin_org: None, marks: Default::default(), ord: 1, ambient: false,
            credential: 0, harness: None,
        };
        Arc::get_mut(&mut engine).unwrap().accounts = crate::accounts::Accounts::for_tests(vec![
            ambient_alias.clone(),
            signed_out_reg.clone(),
        ]);

        let lane = openai_lane("openai/primary", None, None);
        let reset = crate::util::iso(Utc::now() + chrono::Duration::days(4));
        let limits = json!([
            {"kind": "session", "group": "codex", "label": "5 h", "percent": 20.0, "is_active": false, "resets_at": reset},
            {"kind": "weekly_all", "group": "codex", "label": "7 d", "percent": 100.0, "is_active": true, "resets_at": reset},
        ]);
        let funded_doc = json!({
            "available": true,
            "limits": limits,
            "credits": {"balance": 42.5, "unit": "credits", "unlimited": false}
        });
        let unlim_doc = json!({
            "available": true,
            "limits": limits,
            "credits": {"balance": null, "unit": "credits", "unlimited": true}
        });

        // 1. Fresh signed-in control (auth None and Some(false)): available=true, state="ok (extra credits)".
        engine.usage.put_for_tests(&lane.key, &funded_doc, std::time::Duration::from_secs(30));
        for auth in [None, Some(false)] {
            let fresh = row(&engine, &lane, "openai/primary", &Selection::default(), auth);
            assert_eq!(fresh["available"], true);
            assert_eq!(fresh["freshness"], "fresh");
            assert_eq!(fresh["credits"], json!({"has_credits": true, "unlimited": false, "balance": 42.5, "unit": "credits"}));
            assert_eq!(fresh["windows"][1]["state"], "ok (extra credits)");
        }

        // 2. Stale at exact 900s cache age: historical credits preserved with provenance, 7 d stays "limited".
        engine.usage.put_for_tests(&lane.key, &funded_doc, std::time::Duration::from_secs(900));
        let stale_age = row(&engine, &lane, "openai/primary", &Selection::default(), None);
        assert_eq!(stale_age["available"], false);
        assert_eq!(stale_age["freshness"], "stale");
        assert_eq!(stale_age["reason"], "stale");
        assert_eq!(stale_age["credits"], json!({"has_credits": true, "unlimited": false, "balance": 42.5, "unit": "credits"}));
        assert_eq!(stale_age["windows"][1]["limited"], true);
        assert_eq!(stale_age["windows"][1]["state"], "limited");

        // Unlimited credits stale: historical unlimited preserved, 7 d stays "limited".
        engine.usage.put_for_tests(&lane.key, &unlim_doc, std::time::Duration::from_secs(900));
        let stale_unlim = row(&engine, &lane, "openai/primary", &Selection::default(), None);
        assert_eq!(stale_unlim["available"], false);
        assert_eq!(stale_unlim["credits"], json!({"has_credits": true, "unlimited": true, "balance": null, "unit": "credits"}));
        assert_eq!(stale_unlim["windows"][1]["state"], "limited");

        // 3. Stale explicit observed_at (900s ago) and unknown observation (bad/future): historical credits preserved, 7 d stays "limited".
        for (obs, expected_freshness, expected_reason) in [
            (json!(crate::util::iso(Utc::now() - chrono::Duration::seconds(900))), "stale", "stale"),
            (json!("bad-ts"), "unknown", "unknown_observation"),
            (json!(crate::util::iso(Utc::now() + chrono::Duration::seconds(60))), "unknown", "unknown_observation"),
        ] {
            let mut doc = funded_doc.clone();
            doc["observed_at"] = obs;
            engine.usage.retain_last_good(&lane.key, doc);
            let out = row(&engine, &lane, "openai/primary", &Selection::default(), None);
            assert_eq!(out["available"], false);
            assert_eq!(out["freshness"], expected_freshness);
            assert_eq!(out["reason"], expected_reason);
            assert_eq!(out["credits"]["has_credits"], true);
            assert_eq!(out["credits"]["balance"], 42.5);
            assert_eq!(out["windows"][1]["state"], "limited");
        }

        // 4. Signed-out overlay on fresh funded reading: available=false, reason="signed_out",
        //    historical credits preserved, 7 d stays "limited".
        engine.usage.retain_last_good(&lane.key, funded_doc.clone());
        let signed_out = row(&engine, &lane, "openai/primary", &Selection::default(), Some(true));
        assert_eq!(signed_out["available"], false);
        assert_eq!(signed_out["reason"], "signed_out");
        assert_eq!(signed_out["freshness"], "fresh");
        assert_eq!(signed_out["credits"], json!({"has_credits": true, "unlimited": false, "balance": 42.5, "unit": "credits"}));
        assert_eq!(signed_out["windows"][1]["limited"], true);
        assert_eq!(signed_out["windows"][1]["state"], "limited");

        // 5. Real auth_required() seam via ambient physical-login alias sign-out while primary cache stays fresh.
        let alias_key = crate::usage::codex_key(ambient_alias.config_dir.as_deref());
        engine.usage.retain_last_good(&alias_key, json!({"available": false, "reauth_required": true, "error": "signed out"}));
        let computed_auth = auth_required(&engine, &lane);
        assert_eq!(computed_auth, Some(true), "ambient alias sign-out must surface via auth_required");
        let via_auth = row(&engine, &lane, "openai/primary", &Selection::default(), computed_auth);
        assert_eq!(via_auth["available"], false);
        assert_eq!(via_auth["reason"], "signed_out");
        assert_eq!(via_auth["credits"]["balance"], 42.5);
        assert_eq!(via_auth["windows"][1]["state"], "limited");

        // 6. Raw reading carrying available=true + reauth_required=true (even with auth=None).
        let mut raw_reauth = funded_doc.clone();
        raw_reauth["reauth_required"] = json!(true);
        engine.usage.retain_last_good(&lane.key, raw_reauth);
        let raw_out = row(&engine, &lane, "openai/primary", &Selection::default(), None);
        assert_eq!(raw_out["available"], false);
        assert_eq!(raw_out["reason"], "signed_out");
        assert_eq!(raw_out["credits"]["balance"], 42.5);
        assert_eq!(raw_out["windows"][1]["state"], "limited");

        // 7. Registered OpenAI account with auth="signed_out" (or "unauthenticated") and fresh funded cache
        //    must report available=false, reason="signed_out" while preserving cached credits, freshness,
        //    observation timestamp, and spent plan state (usage-query contract).
        for bad_auth in ["signed_out", "unauthenticated"] {
            let mut acc = signed_out_reg.clone();
            acc.auth = bad_auth.into();
            let reg_lane = openai_lane("openai-1", signed_out_reg.config_dir.as_deref(), Some(acc));
            engine.usage.retain_last_good(&reg_lane.key, funded_doc.clone());
            let computed = auth_required(&engine, &reg_lane);
            assert_eq!(
                computed,
                Some(true),
                "registered {bad_auth} lane must report auth_required=Some(true)"
            );
            for passed_auth in [None, computed] {
                let reg_out = row(&engine, &reg_lane, "openai/primary", &Selection::default(), passed_auth);
                assert_eq!(
                    reg_out["available"], false,
                    "registered {bad_auth} row must be unavailable (passed_auth={passed_auth:?}): {reg_out}"
                );
                assert_eq!(
                    reg_out["reason"], "signed_out",
                    "registered {bad_auth} row must report reason=signed_out (passed_auth={passed_auth:?}): {reg_out}"
                );
                assert_eq!(
                    reg_out["freshness"], "fresh",
                    "registered {bad_auth} row must keep measurement freshness: {reg_out}"
                );
                assert!(
                    reg_out["observed_at"].is_string(),
                    "registered {bad_auth} row must keep observed_at: {reg_out}"
                );
                assert_eq!(
                    reg_out["credits"],
                    json!({"has_credits": true, "unlimited": false, "balance": 42.5, "unit": "credits"}),
                    "historical credits kept for {bad_auth}"
                );
                assert_eq!(
                    reg_out["windows"][1]["limited"], true,
                    "spent plan limited flag kept for {bad_auth}"
                );
                assert_eq!(
                    reg_out["windows"][1]["state"], "limited",
                    "registered {bad_auth} must not override to ok (extra credits): {reg_out}"
                );
            }
        }

        // 8. Native primary lane when its ambient registry alias is marked signed_out / unauthenticated.
        let mut signed_out_ambient = ambient_alias.clone();
        signed_out_ambient.auth = "signed_out".into();
        engine.accounts.replace_for_tests(vec![signed_out_ambient, signed_out_reg]);
        engine.usage.retain_last_good(&lane.key, funded_doc);
        assert_eq!(
            auth_required(&engine, &lane),
            Some(true),
            "signed_out ambient alias must mark primary auth_required=Some(true)"
        );
        let amb_out = row(&engine, &lane, "openai/primary", &Selection::default(), None);
        assert_eq!(amb_out["available"], false, "signed_out ambient alias must mark primary unavailable: {amb_out}");
        assert_eq!(amb_out["reason"], "signed_out", "signed_out ambient alias must set reason=signed_out: {amb_out}");
        assert_eq!(amb_out["freshness"], "fresh");
        assert_eq!(amb_out["credits"]["balance"], 42.5);
        assert_eq!(amb_out["windows"][1]["state"], "limited");
    }
}
