//! App topics (4.11.0; docket app-topics-apps-publish-on-per-panel-mqtt-like-t; USER 2026-12-11
//! m0429175d5e85 "lets actually just have it be an extension of events entirely / replace them
//! semantically. should be fully backwards compatible right", md18142502db7 "all recs, increase
//! name limit to 2048 and app budget to 3600/min"). An app event's name is a topic. A declared
//! entry without `filter` is an exact event, matched literally as before; one with `"filter":
//! true` is an MQTT topic filter under which the app may fire any name it matches. A listener
//! hears an exact `event_name` (as before) or a `topic` (an MQTT filter, or a regex on the
//! whole name), optionally narrowed by `payload_pattern`. No payload is ever logged.
use anyhow::Result;
use serde_json::Value;

/// The longest event or topic name, and the longest filter or pattern (was 80).
pub const NAME_MAX: usize = 2048;
/// Names one panel keeps a retained value for.
pub const RETAINED_MAX: i64 = 256;

/// Whether this app may fire `name`: an exact declaration names it, or a filter
/// declaration matches it (a name holding `+` or `#` is never fired under a filter).
/// RED STAND-IN: exact declarations only, as before topics.
#[nolog]
pub fn declared(events: &Value, name: &str) -> bool {
    events.as_array().is_some_and(|a| a.iter().any(|e| e["name"] == name))
}

/// One declaration's own check: an exact name is any text (as before); a filter
/// must be a valid MQTT filter. RED STAND-IN: no filter check.
#[nolog]
pub fn check_declaration(name: &str, _filter: bool) -> Result<()> {
    super::wire::text(name, 80, "declared event name", false)
}

/// The text a payload_pattern is matched against: a JSON string's own text,
/// any other value as compact JSON.
#[nolog]
pub fn payload_text(payload: &Value) -> String {
    match payload { Value::String(s) => s.clone(), other => other.to_string() }
}

/// Whether a listener with this memo hears a fire of `name` with `payload`.
/// RED STAND-IN: exact event_name only.
#[nolog]
pub fn hears(memo: &Value, name: &str, _payload: &Value) -> bool {
    memo["event_name"].as_str() == Some(name)
}

/// Whether `pattern` compiles as a listener regex (full-name for topic, search for payload).
/// RED STAND-IN: accepts nothing.
#[nolog]
pub fn check_pattern(_pattern: &str, label: &str) -> Result<()> {
    crate::refuse!(BadRequest, "{label} is not supported yet")
}
