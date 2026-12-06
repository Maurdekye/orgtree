//! `orgtree_thread`: hub threads, the named side conversations between the org and one hub contact
//! (docs/rust-engine/hub-threads.md section 12; USER 2026-12-03 m3bdf028e3871, plan section 4.4). It lists,
//! creates, closes and reopens threads, and it is the only way to bind one: `orgtree_audience` grants no
//! thread links. Loaded on demand, like `orgtree_block` and `orgtree_lockdown`.
//!
//! The tool decides nothing itself: the permission table and every operation are `domain::hub_thread_ops`,
//! the same code the user's tool and the desktop's route call, here with the calling agent as the actor.
use super::Done;
use crate::domain::hub_thread_ops::{self, Args};
use crate::domain::ops::Actor;
use crate::domain::UserError;
use crate::{engine::Engine, runtime::Caller};
use anyhow::Result;
use serde_json::Value;
use std::sync::Arc;

#[logged]
pub async fn run(engine: &Arc<Engine>, caller: &Caller, args: &Value) -> Result<Done> {
    let input: Args = serde_json::from_value(args.clone()).map_err(|_| {
        UserError::BadRequest(
            "expected action (list, create, grant, revoke, close, reopen, picture, request or deny) with peer (@net:<address>), thread (its name), agent or project (the node), role (primary or weak), preset, reason, picture path, crop {x,y,size} or remove"
                .into(),
        )
    })?;
    let actor = Actor::Agent { id: caller.agent_id, name: caller.name.clone() };
    let out = hub_thread_ops::run(engine, caller.org_id, &actor, &input).await?;
    Done::json(&out)
}
