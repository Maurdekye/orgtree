//! Message reactions for internal mail, local `@org:` mail, and hub `@net:` mail
//! (USER 2026-12-06 rulings `m62b53813625d`, `ma0f35a53d38d`, `mbe788b12d853`,
//! `m7e1199ae5380`, `md912a2480367`, `ma51b02ef0fa9`).

use std::collections::HashMap;
use std::sync::Arc;

use anyhow::Result;
use serde_json::{Map, Value};

use crate::engine::Engine;

pub mod emoji;

#[cfg(test)]
#[path = "reactions_tests.rs"]
mod tests;

pub const MAX_REACTIONS_PER_ACTOR: i64 = 10;
pub const MAX_DISTINCT_EMOJIS_PER_MESSAGE: i64 = 20;
pub const MAX_NOTICE_MESSAGES_PER_TURN: usize = 15;
pub const MAX_NOTICE_ACTORS_PER_MESSAGE: usize = 6;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    Add,
    Remove,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct Outcome {
    pub ok: bool,
    pub message_id: String,
    pub target_kind: String,
    pub target_uid: String,
    pub emoji: String,
    pub active: bool,
    pub changed: bool,
    pub reactions: Vec<Value>,
    pub hub_delivery: String,
    pub woke_author: bool,
}

#[nolog]
pub fn wake_mode(_org_settings: &Value, _app_defaults: &Map<String, Value>) -> &'static str {
    "unimplemented"
}

#[logged]
pub async fn agent_react(
    _engine: &Arc<Engine>,
    _org_id: i64,
    _agent_id: i64,
    _agent_name: &str,
    _message_id: &str,
    _emoji: &str,
    _op: Op,
) -> Result<Outcome> {
    crate::refuse!(Unprocessable, "reactions not implemented yet")
}

#[logged]
pub async fn user_react(
    _engine: &Arc<Engine>,
    _org_id: i64,
    _message_id: &str,
    _emoji: &str,
    _op: Op,
) -> Result<Outcome> {
    crate::refuse!(Unprocessable, "reactions not implemented yet")
}

#[nolog]
pub async fn list_for_target<C: tokio_postgres::GenericClient + Sync>(
    _client: &C,
    _org_id: i64,
    _target_kind: &str,
    _target_uid: &str,
) -> Result<Vec<Value>> {
    Ok(Vec::new())
}

#[nolog]
pub async fn load_for_targets<C: tokio_postgres::GenericClient + Sync>(
    _client: &C,
    _org_id: i64,
    _targets: &[(&str, &str)],
) -> Result<HashMap<(String, String), Vec<Value>>> {
    Ok(HashMap::new())
}

#[nolog]
pub async fn attach_to_mail_entries<C: tokio_postgres::GenericClient + Sync>(
    _client: &C,
    _org_id: i64,
    _entries: &mut [Value],
) -> Result<()> {
    Ok(())
}

#[nolog]
pub async fn attach_to_org_inbox_entries<C: tokio_postgres::GenericClient + Sync>(
    _client: &C,
    _org_id: i64,
    _entries: &mut [Value],
) -> Result<()> {
    Ok(())
}

#[nolog]
pub async fn claim_notices(
    _tx: &tokio_postgres::Transaction<'_>,
    _org_id: i64,
    _agent_id: i64,
    _turn_id: i64,
) -> Result<Vec<(String, String)>> {
    Ok(Vec::new())
}

#[nolog]
pub async fn preview_notices<C: tokio_postgres::GenericClient + Sync>(
    _client: &C,
    _org_id: i64,
    _agent_id: i64,
) -> Result<Vec<(String, String)>> {
    Ok(Vec::new())
}

#[nolog]
pub async fn acknowledge_notices<C: tokio_postgres::GenericClient + Sync>(
    _client: &C,
    _turn_id: i64,
) -> Result<u64> {
    Ok(0)
}

#[nolog]
pub async fn release_claimed_notices(_engine: &Engine, _turn_id: i64) -> Result<()> {
    Ok(())
}
