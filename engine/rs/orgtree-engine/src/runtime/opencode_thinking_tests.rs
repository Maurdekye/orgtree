//! What a thinking level sends through OpenCode (docs/rust-engine/opencode-thinking.md).
use serde_json::{json, Value};

use super::opencode::{refused_text, thinking, Target};
use crate::providers::{clear_effort_for_own_server, own_effort_only, own_server_efforts, seat_effort};

#[nolog]
fn sent(to: &Target, level: &str) -> Value {
    Value::Object(thinking(to, level))
}

#[test]
fn a_level_becomes_the_servers_field_and_none_sends_nothing() {
    let vllm = Target::Server("vllm".into());
    assert_eq!(sent(&vllm, ""), json!({}));
    assert_eq!(sent(&vllm, "high"), json!({ "reasoning_effort": "high" }));
    for level in ["minimal", "low", "medium", "high", "xhigh", "max"] {
        assert_eq!(sent(&vllm, level), json!({ "reasoning_effort": level }), "sent under its own name");
    }
    // Codex's own mode is not one of them
    assert_eq!(sent(&vllm, "persistent"), json!({ "reasoning_effort": "max" }));
    let off = json!({ "reasoning_effort": "none", "chat_template_kwargs": { "enable_thinking": false, "thinking": false } });
    for preset in ["vllm", "llamacpp", "custom", ""] {
        assert_eq!(sent(&Target::Server(preset.into()), "none"), off, "{preset}");
    }
    for preset in ["ollama", "lmstudio", "opencodego"] {
        assert_eq!(sent(&Target::Server(preset.into()), "none"), json!({ "reasoning_effort": "none" }), "{preset}");
    }
}

#[test]
fn openrouter_takes_its_own_field_and_every_level_it_offers() {
    let or = Target::OpenRouter { reasoning: true };
    assert_eq!(sent(&or, ""), json!({}));
    for level in &crate::providers::openrouter_efforts(Some("opencode")) {
        assert_eq!(sent(&or, level), json!({ "reasoning": { "effort": level } }));
        // the values OpenRouter documents (2026-12-28)
        assert!(["max", "xhigh", "high", "medium", "low", "minimal", "none"].contains(level), "{level}");
    }
    assert_eq!(sent(&Target::OpenRouter { reasoning: false }, "high"), json!({}), "a model without reasoning");
}

#[test]
fn only_a_picked_level_counts_for_these_seats() {
    let org = json!({ "default_effort": "low" });
    for (tier, harness) in [("ls-mine-qwen", "opencode"), ("ls-mine-qwen", "claude-code"), ("or-some-model", "opencode")] {
        assert_eq!(seat_effort(tier, Some(harness), &json!({}), &org), "", "{tier} on {harness}");
        assert_eq!(seat_effort(tier, Some(harness), &json!({ "effort": "high" }), &org), "high", "{tier} on {harness}");
        assert!(own_effort_only(tier, Some(harness)));
    }
    // the other seats follow the organization's default as before
    for (tier, harness) in [("or-some-model", Some("claude-code")), ("or-some-model", Some("codex-cli")), ("opus", None)] {
        assert_eq!(seat_effort(tier, harness, &json!({}), &org), "low", "{tier}");
    }
    // Off exists for OpenRouter agents on OpenCode only, and counts as not picked on another harness
    let off = json!({ "effort": "none" });
    assert_eq!(seat_effort("or-some-model", Some("opencode"), &off, &org), "none");
    assert_eq!(seat_effort("or-some-model", Some("claude-code"), &off, &org), "low");
    assert_eq!(seat_effort("or-some-model", Some("codex-cli"), &off, &org), "low");
    let names = |h: &str| crate::providers::openrouter_efforts(Some(h));
    assert_eq!(names("opencode"), ["none", "low", "medium", "high", "xhigh", "max"]);
    assert_eq!(names("claude-code"), crate::providers::catalog::EFFORTS);
    assert_eq!(names("codex-cli"), crate::providers::catalog::EFFORTS);
    assert_eq!(own_server_efforts(Some("opencode")), ["none", "minimal", "low", "medium", "high", "xhigh", "max"]);
    assert!(own_server_efforts(Some("claude-code")).is_empty() && own_server_efforts(Some("codex-cli")).is_empty());
}

#[test]
fn a_move_to_an_own_server_model_clears_the_level() {
    let cleared = |from: &str, to: &str| {
        let mut scope = json!({ "effort": "high", "tools": {} });
        let said = clear_effort_for_own_server(from, to, &mut scope);
        (said, scope.get("effort").is_some())
    };
    assert_eq!(cleared("opus", "ls-mine-qwen"), (Some(("high".into(), String::new())), false));
    assert_eq!(cleared("ls-mine-qwen", "ls-mine-llama"), (Some(("high".into(), String::new())), false));
    assert_eq!(cleared("ls-mine-qwen", "ls-mine-qwen"), (None, true), "a rehire on its own model keeps it");
    assert_eq!(cleared("ls-mine-qwen", "opus"), (None, true));
    assert_eq!(clear_effort_for_own_server("opus", "ls-mine-qwen", &mut json!({})), None);
}

#[test]
fn the_refusal_names_the_level_as_the_screens_do() {
    assert_eq!(refused_text(""), None, "nothing was sent, so the level is not to blame");
    assert!(refused_text("max").unwrap().contains("thinking level \"max\"."));
    assert!(refused_text("none").unwrap().contains("thinking level \"off\"."));
}
