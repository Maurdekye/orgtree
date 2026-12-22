//! Per-model speed support, separate from reasoning effort and process identity.
use serde_json::Value;
use super::{catalog, State};

/// Whether a Claude wire model ID supports fast mode according to `cat`.
#[nolog]
pub fn claude_model_in(cat: &catalog::Catalog, model: &str) -> bool {
    cat.claude_fast_mode(model)
}

#[cfg(test)]
#[nolog]
pub fn claude_model(model: &str) -> bool {
    claude_model_in(catalog::shipped(), model)
}

#[nolog]
pub fn supported(st: &State, tier: &str, version: Option<&str>) -> bool {
    let Some(t) = st.catalog.tier(tier) else { return false };
    let model = match version.map(str::trim).filter(|v| !v.is_empty() && *v != catalog::LATEST) {
        Some(v) if t.allow_version_pin => match t.versions.iter().find(|e| e.key == v) {
            Some(e) => e.model.as_str(),
            None => return false,
        },
        _ => t.model.as_str(),
    };
    match t.fast_mode {
        catalog::FastModeSource::Static => st.catalog.claude_fast_mode(model),
        catalog::FastModeSource::ProviderCatalog => st.codex_fast_modes.contains_key(model),
        catalog::FastModeSource::None => false,
    }
}

#[nolog]
pub fn validate(st: &State, tier: &str, version: Option<&str>, value: &Value) -> anyhow::Result<bool> {
    let Some(enabled) = value.as_bool() else { crate::refuse!(BadRequest, "fast_mode must be a boolean") };
    if enabled && !supported(st,tier,version) { crate::refuse!(BadRequest, "this model does not offer fast mode") }
    Ok(enabled)
}

/// Validate a saved next-turn speed choice without changing serving evidence.
#[nolog]
pub fn validate_next_turn(st: &State, tier: &str, version: Option<&str>, pending_tier: Option<&str>, value: &Value) -> anyhow::Result<bool> {
    validate(st, pending_tier.unwrap_or(tier), version, value)
}

/// Exact per-tier defaults; false remains valid when advertised support disappears.
#[nolog]
pub fn validate_defaults(st: &State, value: &Value) -> anyhow::Result<Value> {
    let Some(rows) = value.as_object().filter(|o| o.len() <= 64) else {
        crate::refuse!(BadRequest, "default_fast_mode must be an object of at most 64 tier booleans")
    };
    for (tier, enabled) in rows {
        if st.catalog.tier(tier).is_none() { crate::refuse!(BadRequest, "unknown fast-mode tier {tier}"); }
        // a default applies to FUTURE hires, which start on the tier's latest version
        validate(st,tier,None,enabled)?;
    }
    Ok(value.clone())
}

/// Explicit hire values are validated; a stale default never forces an unsupported model.
#[nolog]
pub fn hire_enabled(st: &State, tier: &str, req: &Value, settings: &Value) -> anyhow::Result<bool> {
    // a hire that names no version (or "latest") runs the tier's latest, so its speed support is that model's
    let version = req["model_version"].as_str().filter(|v| !v.is_empty() && *v != catalog::LATEST);
    match req.get("fast_mode") {
        Some(value) => validate(st,tier,version,value),
        None => Ok(settings["default_fast_mode"][tier].as_bool().unwrap_or(false) && supported(st,tier,version)),
    }
}

/// Explicit default prevents an inherited global fast tier from sticking.
#[nolog]
pub fn codex_tier(st: &State, model: &str, enabled: bool) -> Option<String> {
    st.codex_fast_modes.get(model).map(|tier| if enabled { tier.clone() } else { "default".into() })
}

/// Never infer priority access from a name or from another model's capabilities.
#[nolog]
pub fn advertised_tier(row: &Value) -> Option<String> {
    let tiers: Vec<&str> = match row.get("serviceTiers").and_then(Value::as_array) {
        Some(rows) => rows.iter().filter_map(|r| r["id"].as_str()).collect(),
        None => row["additionalSpeedTiers"].as_array().map(|rows| rows.iter().filter_map(Value::as_str).collect()).unwrap_or_default(),
    };
    tiers.into_iter().find(|id| matches!(*id, "fast" | "priority")).map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    /// Fable 5.2 offers fast mode (Claude Code 2.1.321 metadata); 5.1 does not. A hire that names no version gets 5.2.
    #[test]
    fn fable_5_2_offers_fast_mode_and_5_1_does_not() {
        let st = State::default();
        assert!(supported(&st, "fable", Some("5.2")));
        assert!(!supported(&st, "fable", Some("5.1")));
        assert!(!supported(&st, "fable", Some("5")));
        assert!(claude_model("claude-fable-5-2") && !claude_model("claude-fable-5-1"));
        assert!(hire_enabled(&st, "fable", &json!({"fast_mode": true}), &json!({})).unwrap(), "an unversioned new hire is 5.2");
        assert!(hire_enabled(&st, "fable", &json!({"model_version": "5.1", "fast_mode": true}), &json!({})).is_err());
        assert!(hire_enabled(&st, "fable", &json!({}), &json!({"default_fast_mode": {"fable": true}})).unwrap());
    }

    /// The default is for FUTURE hires, so it is validated against the new-hire model: Fable's default can be turned on.
    #[test]
    fn a_fable_fast_default_is_valid_because_future_fable_hires_are_5_2() {
        let st = State::default();
        assert!(validate_defaults(&st, &json!({"fable": true})).is_ok());
        assert!(validate_defaults(&st, &json!({"fable": false})).is_ok());
        assert!(validate_defaults(&st, &json!({"opus": true})).is_ok());
        assert!(validate_defaults(&st, &json!({"haiku": true})).is_err(), "a tier without fast mode is still refused");
        // an explicit old version stays unsupported
        assert!(validate(&st, "fable", Some("5.1"), &json!(true)).is_err());
    }

    #[test]
    fn draft_hire_speed_uses_the_selected_version() {
        let mut st = State::default();
        st.codex_fast_modes.insert("gpt-6.1-sol".into(), "priority".into());
        let settings = serde_json::json!({"default_fast_mode":{"sol":true}});
        assert!(hire_enabled(&st,"sol",&serde_json::json!({"model_version":"6.1","fast_mode":true}),&settings).unwrap());
        assert!(hire_enabled(&st,"sol",&serde_json::json!({"model_version":"6","fast_mode":true}),&settings).is_err());
        assert!(!hire_enabled(&st,"sol",&serde_json::json!({"model_version":"6"}),&settings).unwrap());
        assert!(!hire_enabled(&st,"sol",&serde_json::json!({"model_version":"6","fast_mode":false}),&settings).unwrap());
    }

    /// A Sol hire that names no version is 6.2, so its speed is 6.2's; a seat that exists with no version is 6.1.
    #[test]
    fn an_unversioned_sol_hire_takes_6_2_speed_support_and_an_existing_seat_keeps_6_1() {
        let mut st = State::default();
        st.codex_fast_modes.insert("gpt-6.1-sol".into(), "priority".into());
        assert!(!supported(&st, "sol", None), "a seat without a pin runs the latest, 6.2 (USER 2026-11-18 mcdb197b3d169)");
        assert!(supported(&st, "sol", Some("6.1")), "a 6.1 pin keeps 6.1's speed");
        assert!(hire_enabled(&st, "sol", &json!({"fast_mode": true}), &json!({})).is_err(), "a new hire is 6.2");
        assert!(validate_defaults(&st, &json!({"sol": true})).is_err());
        st.codex_fast_modes.insert("gpt-6.2-sol".into(), "priority".into());
        assert!(hire_enabled(&st, "sol", &json!({"fast_mode": true}), &json!({})).unwrap());
        assert!(validate_defaults(&st, &json!({"sol": true})).is_ok());
    }

    #[test]
    fn fast_tools_hire_validation_and_stale_defaults() {
        let mut st=State::default();
        st.codex_fast_modes.insert("gpt-6.1-sol".into(),"priority".into());
        st.codex_fast_modes.insert("gpt-6.2-sol".into(),"priority".into());
        let settings=json!({"default_fast_mode":{"sol":true,"haiku":true}});
        assert!(hire_enabled(&st,"sol",&json!({}),&settings).unwrap());
        assert!(!hire_enabled(&st,"sol",&json!({"fast_mode":false}),&settings).unwrap());
        assert!(!hire_enabled(&st,"haiku",&json!({}),&settings).unwrap());
        assert!(hire_enabled(&st,"haiku",&json!({"fast_mode":true}),&settings).is_err());
        for v in [json!(null),json!("false"),json!(0)] {
            assert!(hire_enabled(&st,"sol",&json!({"fast_mode":v}),&settings).is_err());
        }
        assert!(validate_defaults(&st,&json!({"sol":true,"luna":false})).is_ok());
        for v in [json!({"haiku":true}),json!({"typo":false}),json!({"sol":null}),json!([])] {
            assert!(validate_defaults(&st,&v).is_err(),"{v}");
        }
    }
    #[test]
    fn fast_mode_uses_only_advertised_speed_tiers() {
        assert_eq!(advertised_tier(&json!({"serviceTiers":[{"id":"default"},{"id":"priority"}]})).as_deref(),Some("priority"));
        assert_eq!(advertised_tier(&json!({"additionalSpeedTiers":["fast"]})).as_deref(),Some("fast"));
        assert_eq!(advertised_tier(&json!({"serviceTiers":[],"additionalSpeedTiers":["fast"]})),None);
        assert_eq!(advertised_tier(&json!({"serviceTiers":[{"id":"flex","name":"Fast"}]})),None);
    }
    #[test]
    fn fast_mode_is_model_specific_and_off_is_explicit() {
        let mut st=State::default();
        st.codex_fast_modes.insert("gpt-6.2-sol".into(),"priority".into());
        assert!(supported(&st,"sol",None));
        assert!(!supported(&st,"sol",Some("6")));
        assert!(supported(&st,"opus",None));
        for tier in ["sonnet","haiku","agy-opus","or-opus","ls-opus","wonder"] { assert!(!supported(&st,tier,None)); }
        assert_eq!(codex_tier(&st,"gpt-6.2-sol",false).as_deref(),Some("default"));
        assert_eq!(codex_tier(&st,"gpt-6.2-sol",true).as_deref(),Some("priority"));
        assert_eq!(codex_tier(&st,"unknown",true),None);
    }
    #[test]
    fn fast_mode_validates_boolean_and_is_not_inherited() {
        let st=State::default();
        assert!(validate(&st,"opus",None,&json!(true)).unwrap());
        assert!(!validate(&st,"haiku",None,&json!(false)).unwrap());
        assert!(validate(&st,"haiku",None,&json!(true)).is_err());
        for value in [json!("true"),json!(null),json!(1)] { assert!(validate(&st,"opus",None,&value).is_err()); }
        let child=crate::domain::scope::clamp(&json!({}),&json!({"fast_mode":true}));
        assert_eq!(child["fast_mode"],Value::Null);
        let child=crate::domain::scope::clamp(&json!({"fast_mode":false}),&json!({"fast_mode":true}));
        assert_eq!(child["fast_mode"],json!(false));
    }

    #[test]
    fn queued_fast_mode_accepts_the_supported_target_not_the_serving_model() {
        let st = State::default();
        assert!(validate_next_turn(&st, "sonnet", None, Some("opus"), &json!(true)).is_ok());
        assert!(validate_next_turn(&st, "sonnet", None, None, &json!(true)).is_err());
    }

    #[test]
    fn queued_fast_mode_rejects_an_unsupported_target_even_when_serving_fast() {
        let st = State::default();
        assert!(validate_next_turn(&st, "opus", None, Some("sonnet"), &json!(true)).is_err());
        assert!(!validate_next_turn(&st, "opus", None, Some("sonnet"), &json!(false)).unwrap());
    }

    #[test]
    fn queued_fast_mode_keeps_exact_target_version_and_boolean_checks() {
        let mut st = State::default();
        st.codex_fast_modes.insert("gpt-6.1-sol".into(), "priority".into());
        assert!(validate_next_turn(&st, "sonnet", Some("6.1"), Some("sol"), &json!(true)).is_ok());
        assert!(validate_next_turn(&st, "opus", Some("6"), Some("sol"), &json!(true)).is_err());
        for value in [json!("true"), json!(null), json!(1)] {
            assert!(validate_next_turn(&st, "sonnet", None, Some("opus"), &value).is_err());
        }
    }
}
