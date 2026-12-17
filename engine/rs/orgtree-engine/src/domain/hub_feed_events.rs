//! Feed events (design 6.1: subscribed, unsubscribed, post waiting): OWNED BY C2 (@feeds-ot-tools-opus). C1 lands
//! these stubs with the signatures agreed with C2 (2026-12-17 m1119fcea66d3) and calls them after commit from
//! `hub_feeds::subscribe`, `unsubscribe` and `nodes_gone`; C2 replaces the bodies.

use std::sync::Arc;

use crate::domain::hub_feeds::FeedRef;
use crate::engine::Engine;

/// The agent subscribed to the feed (wakeful or not).
#[logged]
pub async fn subscribed(engine: &Arc<Engine>, org: i64, agent_id: i64, f: &FeedRef, wake: bool) {
    let _ = (engine, org, agent_id, f, wake);
}

/// The agent, already subscribed, changed only its wake choice.
#[logged]
pub async fn wake_changed(engine: &Arc<Engine>, org: i64, agent_id: i64, f: &FeedRef, wake: bool) {
    let _ = (engine, org, agent_id, f, wake);
}

/// The agent's subscription ended. `why`: "agent" (it unsubscribed itself), "user" (the desktop or the user
/// tool), "retired" (`nodes_gone`) or "right lost".
#[logged]
pub async fn unsubscribed(engine: &Arc<Engine>, org: i64, agent_id: i64, f: &FeedRef, why: &str) {
    let _ = (engine, org, agent_id, f, why);
}
