//! Forwarding a message to another chat (USER 2026-11-29 14:39:28Z
//! mb59e62f8fe56; rulings 14:57:14Z m350d24bf7543). NOT BUILT YET: this is
//! the surface the tests in forward_tests.rs are written against.

use std::path::PathBuf;
use std::sync::Arc;

use anyhow::Result;
use serde_json::{json, Value};

use crate::engine::Engine;
use crate::orgs::OrgHandle;
use crate::refuse;

pub const MAX_MESSAGES: usize = 20;
pub const MAX_FILES: usize = 20;
pub const MAX_TEXT: usize = 256 * 1024;

#[derive(Debug, Clone, PartialEq)]
pub struct Source {
    pub item: Value,
    pub files: Vec<Value>,
}

#[nolog]
pub fn quote(text: &str) -> String { text.to_string() }

#[nolog]
pub fn compose_body(_items: &[Value], note: &str) -> String { note.to_string() }

#[nolog]
pub fn gist_source(body: &str, _extra: &Value) -> String { body.to_string() }

#[nolog]
pub fn refs_of(_ev: &Value, _text: &str, _org: &str) -> Vec<String> { Vec::new() }

#[nolog]
pub fn sources_of_mail(_row: &Value, _org: &str) -> Vec<Source> { Vec::new() }

#[nolog]
pub fn ask_text(_body: &Value) -> String { String::new() }

#[nolog]
pub fn source_of_ask(_row: &Value, _org: &str) -> Option<Source> { None }

#[nolog]
pub fn check_limits(_sources: &[Source]) -> Result<()> { Ok(()) }

#[logged]
pub async fn resolve(_engine: &Engine, _org: &OrgHandle, _targets: &[Value]) -> Result<Vec<Source>> {
    refuse!(BadRequest, "forwarding is not built yet");
}

#[logged]
pub fn preview(_engine: &Engine, _sources: &[Source]) -> Value { json!({}) }

#[derive(Debug, Default)]
pub struct Staged {
    pub items: Vec<Value>,
    pub attachments: Vec<Value>,
    pub missing: Vec<Value>,
    #[allow(dead_code)]
    created: Vec<(String, PathBuf)>,
}

#[logged]
pub async fn stage(_engine: &Arc<Engine>, _org: &OrgHandle, _dest_id: i64, _dest: &str, _sources: Vec<Source>) -> Result<Staged> {
    Ok(Staged::default())
}

#[logged]
pub async fn discard(_engine: &Engine, _staged: &Staged) {}

pub const HUB_FALLBACK: &str = "Forwarded message:\n";

#[nolog]
pub fn who_of(_salt: &str, _address: &str) -> String { String::new() }

#[nolog]
pub fn inbound(_meta: Option<&Value>, _body: &str, _sender: &str, _known: &[String]) -> Option<String> { None }

#[cfg(test)]
#[path = "forward_tests.rs"]
mod tests;
