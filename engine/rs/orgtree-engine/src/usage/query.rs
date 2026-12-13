//! Pure cached-reading projection and exact selection. This module makes no
//! account-access decisions or provider requests. The caller supplies only
//! authorized lanes; tool grants/refresh semantics are a separate boundary.

use chrono::{DateTime, Utc};
use serde_json::{json, Value};

/// Exact selectors, constructed after the tool boundary validates arguments.
/// Omitted dimensions match everything; an explicitly empty dimension matches
/// nothing. This core never widens a supplied filter or interprets email/path.
#[derive(Default)]
pub struct Selection {
    pub accounts: Option<Vec<String>>,
    pub providers: Option<Vec<String>>,
    pub windows: Option<Vec<String>>,
}

#[logged]
impl Selection {
    #[nolog]
    pub fn lane(&self, account: &str, provider: &str) -> bool {
        selected(self.accounts.as_deref(), account) && selected(self.providers.as_deref(), provider)
    }

    #[nolog]
    pub fn window(&self, window: &Value) -> bool {
        self.windows.as_ref().is_none_or(|values| {
            values.iter().any(|v| {
                window["kind"].as_str() == Some(v.as_str())
                    || window["group"].as_str() == Some(v.as_str())
            })
        })
    }
}

#[nolog]
fn selected(values: Option<&[String]>, value: &str) -> bool {
    values.is_none_or(|values| values.iter().any(|v| v == value))
}

/// Current auth evidence has a separate clock from the quota measurement.
/// Change availability/cause only; never re-date or manufacture quota bars.
#[nolog]
pub fn overlay_auth(reading: &mut Value, required: Option<bool>) {
    if required == Some(true) {
        reading["available"] = json!(false);
        reading["reason"] = json!("signed_out");
    } else if required == Some(false) && reading["reason"] == "signed_out" {
        // A newer successful physical alias clears the old sign-in cause,
        // but cannot make a missing/failed quota measurement available.
        reading["reason"] = json!("failed");
    }
}

#[nolog]
fn number(v: &Value) -> Value {
    v.as_f64()
        .filter(|v| v.is_finite())
        .map_or(Value::Null, |v| json!(v))
}

#[nolog]
fn text(v: &Value) -> Value {
    // Drop objects/arrays and bound only display strings; never stringify a
    // provider document in a field that is supposed to contain text.
    v.as_str().map_or(Value::Null, |s| {
        json!(s.chars().take(256).collect::<String>())
    })
}

/// Raw cached provider documents can contain untrusted metadata. Do not log
/// inputs here: only the allowlisted projection is safe to return/log.
#[nolog]
pub fn window(raw: &Value, now: DateTime<Utc>) -> Value {
    let reset = raw["resets_at"].as_str().and_then(crate::util::parse_ts);
    let percent = number(&raw["percent"]);
    let limited = if raw["is_active"] == true {
        Some(true)
    } else {
        percent
            .as_f64()
            .map(|p| p >= 100.0)
            .or_else(|| raw["is_active"].as_bool())
    };
    json!({
        "kind": text(&raw["kind"]), "group": text(&raw["group"]),
        "model": text(&raw["model"]), "label": text(&raw["label"]),
        "used_percent": percent, "amount": number(&raw["amount"]),
        "unit": text(&raw["unit"]), "limited": limited,
        "resets_at": reset.map(crate::util::iso),
        "reset_in_seconds": reset.map(|t| (t - now).num_seconds()),
    })
}

/// No cache, failed reading, unknown timestamp and stale measurement remain
/// distinct. Keep historical windows on stale successful readings, dated.
/// Valid provider observation time takes precedence over cache insertion:
/// reinserting old bars during cooldown must not make their observation new.
/// Raw input is intentionally not invocation-logged (secret safety).
#[nolog]
pub fn reading(raw: Option<&Value>, cached_at: Option<DateTime<Utc>>, now: DateTime<Utc>) -> Value {
    reading_selected(raw, cached_at, now, &Selection::default())
}

#[nolog]
pub fn reading_selected(
    raw: Option<&Value>,
    cached_at: Option<DateTime<Utc>>,
    now: DateTime<Utc>,
    selection: &Selection,
) -> Value {
    let Some(raw) = raw else {
        return json!({ "available": false, "reason": "no_cache", "freshness": "unknown",
            "observed_at": null, "age_seconds": null, "windows": [] });
    };
    let observed = match raw.get("observed_at") {
        // An explicitly invalid/future observation is unknown, not a reason
        // to manufacture an observation from a later cache insertion.
        Some(v) => v
            .as_str()
            .and_then(crate::util::parse_ts)
            .filter(|t| *t <= now),
        None => cached_at.filter(|t| *t <= now),
    };
    let age = observed.map(|t| now - t);
    let freshness = match age {
        Some(age) if age < chrono::Duration::seconds(900) => "fresh",
        Some(_) => "stale",
        None => "unknown",
    };
    let successful = raw["available"].as_bool() == Some(true);
    let reauth = raw["reauth_required"] == true || raw["reauth_evidence"] == "not_connected";
    let has_error = !raw["error"].is_null();
    let reason = if !successful {
        Some(if raw["reason"] == "no_recorded_spend" {
            "no_recorded_spend"
        } else if reauth {
            "signed_out"
        } else {
            "failed"
        })
    } else if reauth {
        Some("signed_out")
    } else if has_error {
        Some("failed")
    } else if freshness == "stale" {
        Some("stale")
    } else if freshness == "unknown" {
        Some("unknown_observation")
    } else {
        None
    };
    let window_count = if successful {
        raw["limits"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|w| w.is_object() && selection.window(w))
            .count()
    } else {
        0
    };
    let windows: Vec<Value> = if successful {
        raw["limits"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|w| w.is_object())
            .filter(|w| selection.window(w))
            .take(64)
            .map(|w| window(w, now))
            .collect()
    } else {
        Vec::new()
    };
    let mut out = json!({ "available": successful && !reauth && !has_error && freshness == "fresh", "reason": reason,
        "freshness": freshness, "observed_at": observed.map(crate::util::iso),
        "age_seconds": age.map(|a| a.num_seconds()), "windows": windows,
        "window_count": window_count, "windows_truncated": window_count > 64 });
    if successful {
        if let Some(c) = crate::usage::parse_credits(raw) {
            out["credits"] = json!({
                "has_credits": true,
                "unlimited": c.unlimited,
                "balance": c.balance,
                "unit": c.unit,
            });
        }
        if let Some(eu) = crate::usage::parse_extra_usage(raw) {
            out["extra_usage"] = eu.to_json();
        }
    }
    if raw["mode"] == "apikey" {
        out["quota"] = json!("unsupported");
        out["source"] = json!("local_metering");
        out["spend"] = if successful && raw["spend"].is_object() {
            json!({"usd_total":number(&raw["spend"]["usd_total"]),
                "turns":raw["spend"]["turns"].as_u64(),
                "since":raw["spend"]["since"].as_i64(),
                "updated_at":raw["spend"]["updated_at"].as_i64(),"unit":"USD"})
        } else {
            Value::Null
        };
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn now() -> DateTime<Utc> {
        DateTime::from_timestamp(1_900_000_000, 0).unwrap()
    }

    #[test]
    fn exact_filters_or_within_and_across_dimensions() {
        let s = Selection {
            accounts: Some(vec!["openai-1".into(), "openai-2".into()]),
            providers: Some(vec!["openai".into()]),
            windows: Some(vec!["weekly_all".into(), "3p-5h".into()]),
        };
        assert!(s.lane("openai-2", "openai"));
        assert!(!s.lane("openai-2", "claude"));
        assert!(!s.lane("OPENAI-2", "openai"));
        assert!(!s.lane("openai", "openai"));
        assert!(s.window(&json!({"kind":"weekly_all"})));
        assert!(s.window(&json!({"kind":"session","group":"3p-5h"})));
        assert!(!s.window(&json!({"kind":"session","label":"weekly_all"})));
        assert!(!s.window(&json!({"group":["3p-5h"]})));
        assert!(Selection::default().lane("any", "any"));
        assert!(!Selection {
            accounts: Some(vec![]),
            ..Selection::default()
        }
        .lane("any", "any"));
    }

    #[test]
    fn no_cache_and_failed_cache_never_become_zero_usage() {
        let absent = reading(None, None, now());
        assert_eq!(absent["reason"], "no_cache");
        assert_eq!(absent["age_seconds"], Value::Null);
        let failed = reading(
            Some(&json!({"available":false,"limits":[{"percent":0}],
            "error":"secret-provider-error","detail":{"access_token":"sentinel"}})),
            Some(now()),
            now(),
        );
        assert_eq!(failed["reason"], "failed");
        assert_eq!(failed["windows"], json!([]));
        assert!(!failed.to_string().contains("secret"));
        assert!(!failed.to_string().contains("sentinel"));
    }

    #[test]
    fn stale_boundary_and_old_observation_survive_reinsertion() {
        let n = now();
        let raw = json!({"available":true,"observed_at":crate::util::iso(n - chrono::Duration::seconds(900)),
            "limits":[{"kind":"session","percent":91}]});
        let stale = reading(Some(&raw), Some(n), n);
        assert_eq!(stale["freshness"], "stale");
        assert_eq!(stale["reason"], "stale");
        assert_eq!(stale["age_seconds"], 900);
        assert_eq!(stale["windows"][0]["used_percent"], 91.0);
        assert_eq!(stale["available"], false);
        let fresh = reading(
            Some(&json!({"available":true})),
            Some(n - chrono::Duration::seconds(899)),
            n,
        );
        assert_eq!(fresh["freshness"], "fresh");
        assert_eq!(fresh["windows"], json!([]));
    }

    #[test]
    fn invalid_explicit_observation_does_not_claim_freshness() {
        for at in [
            json!("bad"),
            json!(17),
            json!(crate::util::iso(now() + chrono::Duration::seconds(1))),
        ] {
            let v = reading(
                Some(&json!({"available":true,"observed_at":at})),
                Some(now()),
                now(),
            );
            assert_eq!(v["freshness"], "unknown");
            assert_eq!(v["reason"], "unknown_observation");
            assert_eq!(v["age_seconds"], Value::Null);
        }
    }

    #[test]
    fn filtering_precedes_window_cap_and_reports_remaining_matches() {
        let limits: Vec<_> = (0..80)
            .map(|n| json!({"kind":"session","group":format!("group-{n}"),"percent":n}))
            .collect();
        let raw = json!({"available":true,"limits":limits});
        let all = reading(Some(&raw), Some(now()), now());
        assert_eq!(all["windows"].as_array().unwrap().len(), 64);
        assert_eq!(all["window_count"], 80);
        assert_eq!(all["windows_truncated"], true);
        let selected = reading_selected(
            Some(&raw),
            Some(now()),
            now(),
            &Selection {
                windows: Some(vec!["group-79".into()]),
                ..Selection::default()
            },
        );
        assert_eq!(selected["windows"].as_array().unwrap().len(), 1);
        assert_eq!(selected["windows"][0]["used_percent"], 79.0);
        assert_eq!(selected["windows_truncated"], false);
        assert_eq!(selected["window_count"], 1);
    }

    #[test]
    fn auth_overlay_retains_original_fresh_and_stale_quota_measurements() {
        for age in [120, 1800] {
            let raw = json!({"available":true,
                "observed_at":crate::util::iso(now() - chrono::Duration::seconds(age)),
                "limits":[{"kind":"session","percent":37,"resets_at":crate::util::iso(now())}]});
            let original = reading(Some(&raw), Some(now()), now());
            let mut negative = original.clone();
            overlay_auth(&mut negative, Some(true));
            assert_eq!(negative["available"], false);
            assert_eq!(negative["reason"], "signed_out");
            for key in [
                "windows",
                "observed_at",
                "age_seconds",
                "freshness",
                "window_count",
                "windows_truncated",
            ] {
                assert_eq!(negative[key], original[key], "auth must not alter {key}");
            }
            for evidence in [None, Some(false)] {
                let mut unchanged = original.clone();
                overlay_auth(&mut unchanged, evidence);
                assert_eq!(unchanged, original);
            }
        }
    }

    #[test]
    fn newer_positive_auth_cannot_invent_missing_quota_measurements() {
        let raw = json!({"available":false,"reauth_required":true,
            "observed_at":crate::util::iso(now() - chrono::Duration::seconds(1800))});
        let mut value = reading(Some(&raw), Some(now()), now());
        assert_eq!(value["reason"], "signed_out");
        let original = value.clone();
        overlay_auth(&mut value, Some(false));
        assert_eq!(value["reason"], "failed");
        assert_eq!(value["available"], false);
        assert_eq!(value["windows"], json!([]));
        assert_eq!(value["observed_at"], original["observed_at"]);
        assert_eq!(value["age_seconds"], 1800);
        assert_eq!(value["freshness"], "stale");
    }

    #[test]
    fn projection_whitelists_typed_fields_and_does_not_invent_reset_or_percent() {
        let w = window(
            &json!({"kind":"usage","group":"credits","percent":null,"amount":8.5,"unit":"USD",
            "label":{"access_token":"sentinel"},"resets_at":"invalid","secret":"sentinel",
            "detail":"sentinel","config_dir":"sentinel","is_active":false}),
            now(),
        );
        assert_eq!(w["used_percent"], Value::Null);
        assert_eq!(w["amount"], 8.5);
        assert_eq!(w["limited"], false);
        assert_eq!(w["label"], Value::Null);
        assert_eq!(w["resets_at"], Value::Null);
        assert_eq!(w["reset_in_seconds"], Value::Null);
        assert!(!w.to_string().contains("sentinel"));
        let unknown = window(&json!({}), now());
        assert_eq!(unknown["limited"], Value::Null);
        let passed = window(
            &json!({"percent":100,"resets_at":crate::util::iso(now() - chrono::Duration::seconds(4))}),
            now(),
        );
        assert_eq!(passed["limited"], true);
        assert_eq!(passed["reset_in_seconds"], -4);
    }

    #[test]
    fn credits_projection_whitelists_funded_credits_and_omits_zero_or_failed() {
        let n = now();
        let funded = reading(
            Some(&json!({
                "available": true,
                "observed_at": crate::util::iso(n - chrono::Duration::seconds(30)),
                "limits": [{"kind": "weekly_all", "group": "codex", "percent": 100.0, "is_active": true}],
                "credits": {"balance": 62036.6481075, "unit": "credits", "unlimited": false, "extra_credential": "sentinel"}
            })),
            Some(n),
            n,
        );
        assert_eq!(
            funded["credits"],
            json!({"has_credits": true, "unlimited": false, "balance": 62036.6481075, "unit": "credits"})
        );
        assert!(!funded.to_string().contains("sentinel"));

        let unlim = reading(
            Some(&json!({
                "available": true,
                "limits": [],
                "credits": {"balance": null, "unit": "credits", "unlimited": true}
            })),
            Some(n),
            n,
        );
        assert_eq!(
            unlim["credits"],
            json!({"has_credits": true, "unlimited": true, "balance": null, "unit": "credits"})
        );

        let str_bal = reading(
            Some(&json!({
                "available": true,
                "limits": [],
                "credits": {"balance": "12.5", "unlimited": false}
            })),
            Some(n),
            n,
        );
        assert_eq!(
            str_bal["credits"],
            json!({"has_credits": true, "unlimited": false, "balance": 12.5, "unit": "credits"})
        );

        let zero = reading(
            Some(&json!({
                "available": true,
                "limits": [],
                "credits": {"balance": 0.0, "unit": "credits", "unlimited": false}
            })),
            Some(n),
            n,
        );
        assert!(zero.get("credits").is_none(), "zero balance must omit credits: {zero}");

        let failed = reading(
            Some(&json!({
                "available": false,
                "limits": [],
                "credits": {"balance": 50.0, "unit": "credits", "unlimited": false}
            })),
            Some(n),
            n,
        );
        assert!(failed.get("credits").is_none(), "failed reading must not project credits: {failed}");

        let stale = reading(
            Some(&json!({
                "available": true,
                "observed_at": crate::util::iso(n - chrono::Duration::seconds(900)),
                "limits": [{"kind": "weekly_all", "group": "codex", "percent": 100.0}],
                "credits": {"balance": 20.0, "unit": "credits", "unlimited": false}
            })),
            Some(n),
            n,
        );
        assert_eq!(stale["freshness"], "stale");
        assert_eq!(stale["available"], false);
        assert_eq!(stale["credits"]["has_credits"], true);

        let mut signed_out = funded.clone();
        overlay_auth(&mut signed_out, Some(true));
        assert_eq!(signed_out["credits"], funded["credits"]);
    }

    #[test]
    fn extra_usage_projection_whitelists_claude_block_and_omits_missing_or_failed() {
        let n = now();
        let reset = crate::util::iso(n + chrono::Duration::days(15));
        let enabled = reading(
            Some(&json!({
                "available": true,
                "observed_at": crate::util::iso(n - chrono::Duration::seconds(30)),
                "limits": [{"kind": "weekly_all", "group": "weekly_all", "percent": 100.0, "is_active": true}],
                "extra_usage": {
                    "enabled": true, "used": 12.4, "monthly_limit": 50.0,
                    "utilization": 24.8, "currency": "USD", "resets_at": reset,
                    "extra_credential": "sentinel"
                }
            })),
            Some(n),
            n,
        );
        assert_eq!(
            enabled["extra_usage"],
            json!({
                "enabled": true, "used": 12.4, "monthly_limit": 50.0,
                "utilization": 24.8, "currency": "USD", "resets_at": reset
            })
        );
        assert!(!enabled.to_string().contains("sentinel"));

        // Raw Anthropic cents shape is normalized identically.
        let raw_cents = reading(
            Some(&json!({
                "available": true,
                "limits": [],
                "extra_usage": {
                    "is_enabled": true, "used_credits": 1240, "monthly_limit": 5000, "utilization": 24.8
                }
            })),
            Some(n),
            n,
        );
        assert_eq!(
            raw_cents["extra_usage"],
            json!({
                "enabled": true, "used": 12.4, "monthly_limit": 50.0,
                "utilization": 24.8, "currency": "USD", "resets_at": null
            })
        );

        // Disabled block stays explicit with enabled=false and null amounts (never fabricated zero).
        let disabled = reading(
            Some(&json!({
                "available": true,
                "limits": [],
                "extra_usage": {"enabled": false, "used": null, "monthly_limit": null, "utilization": null, "currency": "USD"}
            })),
            Some(n),
            n,
        );
        assert_eq!(disabled["extra_usage"]["enabled"], false);
        assert_eq!(disabled["extra_usage"]["used"], Value::Null);
        assert_eq!(disabled["extra_usage"]["monthly_limit"], Value::Null);

        // Missing block -> omitted (unknown is never zero).
        let missing = reading(Some(&json!({"available": true, "limits": []})), Some(n), n);
        assert!(missing.get("extra_usage").is_none(), "missing extra_usage must omit field: {missing}");

        // Failed reading -> never projects extra_usage.
        let failed = reading(
            Some(&json!({
                "available": false,
                "limits": [],
                "extra_usage": {"enabled": true, "used": 12.4, "monthly_limit": 50.0, "utilization": 24.8}
            })),
            Some(n),
            n,
        );
        assert!(failed.get("extra_usage").is_none(), "failed reading must not project extra_usage: {failed}");

        // Stale successful reading keeps dated extra_usage; auth overlay preserves it.
        let stale = reading(
            Some(&json!({
                "available": true,
                "observed_at": crate::util::iso(n - chrono::Duration::seconds(900)),
                "limits": [],
                "extra_usage": {"enabled": true, "used": 12.4, "monthly_limit": 50.0, "utilization": 24.8, "currency": "USD"}
            })),
            Some(n),
            n,
        );
        assert_eq!(stale["freshness"], "stale");
        assert_eq!(stale["extra_usage"]["enabled"], true);
        let mut signed_out = enabled.clone();
        overlay_auth(&mut signed_out, Some(true));
        assert_eq!(signed_out["extra_usage"], enabled["extra_usage"]);
    }

    #[test]
    fn reauth_and_error_on_retained_reading_clear_available_while_keeping_credits() {
        let n = now();
        let obs = crate::util::iso(n - chrono::Duration::seconds(30));
        let base_limits = json!([{"kind": "weekly_all", "group": "codex", "percent": 100.0, "is_active": true}]);
        let base_credits = json!({"balance": 20.0, "unit": "credits", "unlimited": false});

        for raw in [
            json!({"available": true, "observed_at": obs, "reauth_required": true, "limits": base_limits, "credits": base_credits}),
            json!({"available": true, "observed_at": obs, "reauth_evidence": "not_connected", "limits": base_limits, "credits": base_credits}),
        ] {
            let projected = reading(Some(&raw), Some(n), n);
            assert_eq!(projected["available"], false, "reauth reading must not be available: {projected}");
            assert_eq!(projected["reason"], "signed_out");
            assert_eq!(projected["freshness"], "fresh");
            assert_eq!(projected["credits"]["has_credits"], true);
            assert_eq!(projected["credits"]["balance"], 20.0);
            assert_eq!(projected["windows"].as_array().unwrap().len(), 1);
        }

        let errored = reading(
            Some(&json!({"available": true, "observed_at": obs, "error": "transient", "limits": base_limits, "credits": base_credits})),
            Some(n),
            n,
        );
        assert_eq!(errored["available"], false, "errored reading must not be available: {errored}");
        assert_eq!(errored["reason"], "failed");
        assert_eq!(errored["credits"]["balance"], 20.0);
    }
}
