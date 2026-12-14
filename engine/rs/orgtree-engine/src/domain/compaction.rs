//! One normal-compaction capability rule for runtime admission and the picker.
use std::sync::Arc;
use anyhow::Result;
use serde_json::Value;
use crate::engine::Engine;

/// Resolve the saved effective route without creating an actor or process.
#[logged]
pub async fn node_capability(engine: &Arc<Engine>, id: i64) -> Result<Value> {
    let client = engine.db.get().await?;
    let row = client.query_one("SELECT tier,account,extra FROM ot.agents WHERE id=$1", &[&id]).await?;
    drop(client);
    let tier: String = row.get(0);
    let account: Option<String> = row.get(1);
    let extra: Value = row.get(2);
    let provider = crate::providers::catalog::provider_of(&tier);
    let harness = if provider == "google"
        && crate::runtime::agy_acp::compaction_eligible(engine, &tier, &extra).await
    {
        Some("antigravity-acp".to_string())
    } else {
        node_harness(engine, &tier, account.as_deref(), &extra)
    };
    Ok(normal_compact_capability(provider, harness.as_deref()))
}

/// Shared route metadata for native-tool coverage and normal compaction. No probes.
#[nolog]
pub(crate) fn node_harness(engine:&Engine,tier:&str,account:Option<&str>,extra:&Value)->Option<String> {
    if crate::providers::catalog::is_openrouter(tier) {
        let stamp = extra["harness"].as_str();
        stamp.map(str::to_string).or_else(|| Some(crate::openrouter::seat_harness(
            engine, account, crate::harnesses::seat_pin(extra).as_deref())))
    } else if crate::providers::catalog::is_langserver(tier) {
        // what its session runs on, else (never stamped) what it would run on
        extra["harness"].as_str().map(str::to_string).or_else(|| crate::langserver::route_of(engine, tier)
            .map(|(server, _)| crate::langserver::seat_harness(&server, crate::harnesses::seat_pin(extra).as_deref())))
    } else { Some(match crate::providers::catalog::provider_of(tier) {
        "claude"=>"claude-code", "openai"=>"codex-cli", "google"=>"antigravity", "muse"=>"muse", _=>return None,
    }.to_string()) }
}

/// Only desk commands establish user contact; tools retain the agent's origin.
#[derive(Clone, Copy)]
pub enum CommandOrigin { User, Agent }

impl CommandOrigin {
    #[nolog]
    pub fn establishes_user_contact(self) -> bool { matches!(self, Self::User) }
}

/// The native admission read is later than the capability preflight. A route
/// changed in between must keep its native unsupported result, not the old hint.
#[nolog]
pub fn normal_compact_admission(capability: &Value, mut result: Value) -> Value {
    if result.get("supported").is_none() {
        result["supported"] = capability["supported"].clone();
    }
    result
}
#[nolog]
pub fn normal_compact_supported(provider: &str, harness: Option<&str>) -> bool {
    matches!(provider, "claude" | "muse")
        || (provider == "google" && harness == Some("antigravity-acp"))
        || (matches!(provider, "openrouter" | "langserver") && harness == Some("claude-code"))
}

/// A refusal is an admission result, not a successful compaction.
#[nolog]
pub fn normal_compact_capability(provider: &str, harness: Option<&str>) -> serde_json::Value {
    let supported = normal_compact_supported(provider, harness);
    let reason = if supported {
        None
    } else {
        Some(match (provider, harness) {
            ("openai", _) | (_, Some("codex-cli")) => {
                "Normal compaction is not available for Codex in Orgtree."
            }
            ("google", _) => "Normal compaction is not available for Antigravity in Orgtree.",
            (_, Some("opencode")) => "Normal compaction is not available for OpenCode in Orgtree.",
            _ => "Normal compaction support is unknown for this harness.",
        })
    };
    serde_json::json!({"supported":supported,"reason":reason})
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn normal_compact_native_refusal_overrides_preflight_capability() {
        use serde_json::json;
        let cap = json!({"supported":true,"reason":null});
        let changed = normal_compact_admission(&cap,
            json!({"supported":false,"started":false,"reason":"Codex"}));
        assert_eq!(changed["supported"], false);
        assert_eq!(changed["reason"], "Codex");
        let busy = normal_compact_admission(&cap, json!({"started":false,"reason":"busy"}));
        assert_eq!(busy["supported"], true);
        assert_eq!(busy["started"], false);
        let admitted = normal_compact_admission(&cap, json!({"started":true}));
        assert_eq!(admitted["supported"], true);
        assert_eq!(admitted["started"], true);
    }
    #[test]
    fn normal_compact_agent_origin_never_establishes_user_contact() {
        assert!(!CommandOrigin::Agent.establishes_user_contact());
        assert!(CommandOrigin::User.establishes_user_contact());
    }
    #[test]
    fn normal_compact_native_supported_controls() {
        assert!(normal_compact_supported("claude", None));
        assert!(normal_compact_supported("muse", None));
    }
    #[test]
    fn normal_compact_unsupported_controls() {
        assert!(!normal_compact_supported("openai", None));
        assert!(!normal_compact_supported("google", None));
        assert!(!normal_compact_supported("openrouter", Some("codex-cli")));
    }
    #[test]
    fn normal_compact_routes_only_implemented_harnesses() {
        assert!(normal_compact_supported("openrouter", Some("claude-code")));
        assert!(normal_compact_supported("langserver", Some("claude-code")));
        assert!(!normal_compact_supported("openrouter", Some("opencode")));
        assert!(!normal_compact_supported("langserver", Some("opencode")));
    }
    #[test]
    fn normal_compact_unknown_harness_must_not_promise_support() {
        assert!(!normal_compact_supported("openrouter", None));
        assert!(!normal_compact_supported("langserver", Some("future")));
    }
    #[test]
    fn normal_compact_disabled_reasons_and_supported_projection() {
        for (provider, harness, name) in [
            ("openai", None, "Codex"),
            ("google", None, "Antigravity"),
            ("openrouter", Some("opencode"), "OpenCode"),
            ("langserver", None, "unknown"),
        ] {
            let cap = normal_compact_capability(provider, harness);
            assert_eq!(cap["supported"], false);
            assert!(cap["reason"].as_str().unwrap().contains(name));
        }
        let cap = normal_compact_capability("muse", None);
        assert_eq!(cap["supported"], true);
        assert!(cap["reason"].is_null());
    }
    #[test]
    fn normal_compact_supported_for_antigravity_acp_only() {
        assert!(!normal_compact_supported("google", None));
        assert!(!normal_compact_supported("google", Some("antigravity")));
        assert!(normal_compact_supported("google", Some("antigravity-acp")));
        let cap_acp = normal_compact_capability("google", Some("antigravity-acp"));
        assert_eq!(cap_acp["supported"], true);
        assert!(cap_acp["reason"].is_null());
        let cap_stream = normal_compact_capability("google", Some("antigravity"));
        assert_eq!(cap_stream["supported"], false);
        assert!(cap_stream["reason"].as_str().unwrap().contains("Antigravity"));
    }
}
