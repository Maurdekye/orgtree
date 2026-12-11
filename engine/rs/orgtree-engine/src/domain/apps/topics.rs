//! App topics (4.11.0; docket app-topics-apps-publish-on-per-panel-mqtt-like-t; USER 2026-12-11
//! m0429175d5e85 "lets actually just have it be an extension of events entirely / replace them
//! semantically. should be fully backwards compatible right", md18142502db7 "all recs, increase
//! name limit to 2048 and app budget to 3600/min"). An app event's name is a topic. A declared
//! entry without `filter` is an exact event, matched literally as before; one with `"filter":
//! true` is an MQTT topic filter under which the app may fire any name it matches. A listener
//! hears an exact `event_name` (as before) or a `topic` (an MQTT filter, or a regex on the
//! whole name), optionally narrowed by `payload_pattern`. No payload is ever logged.
use std::{collections::HashMap, sync::{Arc, Mutex, OnceLock}};
use anyhow::Result;
use fancy_regex::Regex;
use serde_json::Value;

/// The longest event or topic name, and the longest filter or pattern (was 80).
pub const NAME_MAX: usize = 2048;
/// Names one panel keeps a retained value for.
pub const RETAINED_MAX: i64 = 256;
/// Why a fire's name is refused: no declaration admits it.
pub const UNDECLARED: &str = "no declared event or topic filter matches this name";

/// Whether this app may fire `name`: an exact declaration names it, or a filter
/// declaration matches it (a name holding `+` or `#` is never fired under a filter).
#[nolog]
pub fn declared(events: &Value, name: &str) -> bool {
    let wild = name.contains('+') || name.contains('#');
    events.as_array().is_some_and(|a| a.iter().any(|e| {
        let Some(entry) = e["name"].as_str() else { return false };
        if e["filter"] == true { !wild && crate::mqtt::topic::matches(entry, name) } else { entry == name }
    }))
}

/// One declaration's own check: an exact name is any text (as before, now up to
/// NAME_MAX); a filter must also be a valid MQTT filter.
#[nolog]
pub fn check_declaration(name: &str, filter: bool) -> Result<()> {
    super::wire::text(name, NAME_MAX, "declared event name", false)?;
    if name.trim() != name { crate::refuse!(BadRequest, "declared event names have no surrounding whitespace"); }
    if filter {
        if let Some(why) = crate::mqtt::topic::invalid_filter(name) { crate::refuse!(BadRequest, "declared topic filter {name:?} is invalid: {why}"); }
    }
    Ok(())
}

/// The text a payload_pattern is matched against: a JSON string's own text,
/// any other value as compact JSON.
#[nolog]
pub fn payload_text(payload: &Value) -> String {
    match payload { Value::String(s) => s.clone(), other => other.to_string() }
}

/// Compiled listener patterns, shared across fires; bounded, cleared when full.
#[nolog]
fn compiled(pattern: &str, whole: bool) -> Option<Arc<Regex>> {
    static CACHE: OnceLock<Mutex<HashMap<(String, bool), Option<Arc<Regex>>>>> = OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    let key = (pattern.to_owned(), whole);
    if let Some(hit) = cache.lock().ok()?.get(&key) { return hit.clone(); }
    let source = if whole { format!("^(?:{pattern})$") } else { pattern.to_owned() };
    let re = Regex::new(&source).ok().map(Arc::new);
    let mut c = cache.lock().ok()?;
    if c.len() >= 1024 { c.clear(); }
    c.insert(key, re.clone());
    re
}

/// Whether `pattern` compiles as a listener regex.
#[nolog]
pub fn check_pattern(pattern: &str, label: &str) -> Result<()> {
    super::wire::text(pattern, NAME_MAX, label, false)?;
    if let Err(e) = Regex::new(pattern) { crate::refuse!(BadRequest, "{label} does not compile: {e}"); }
    Ok(())
}

/// Whether a regex matches, giving up (no match) rather than backtracking forever.
#[nolog]
fn is_match(re: &Regex, text: &str) -> bool { re.is_match(text).unwrap_or(false) }

/// Whether a listener with this memo hears a fire of `name` with `payload`: its
/// exact event_name, or its topic (an MQTT filter by default, or with match
/// "regex" a regex on the whole name), then its payload_pattern if it has one.
/// A memo with neither, or a pattern that does not compile, hears nothing.
#[nolog]
pub fn hears(memo: &Value, name: &str, payload: &Value) -> bool {
    let named = if let Some(exact) = memo["event_name"].as_str() {
        exact == name
    } else if let Some(topic) = memo["topic"].as_str() {
        if memo["match"] == "regex" { compiled(topic, true).is_some_and(|re| is_match(&re, name)) }
        else { crate::mqtt::topic::matches(topic, name) }
    } else {
        false
    };
    if !named { return false; }
    match memo["payload_pattern"].as_str() {
        None => true,
        Some(p) => compiled(p, false).is_some_and(|re| is_match(&re, &payload_text(payload))),
    }
}
