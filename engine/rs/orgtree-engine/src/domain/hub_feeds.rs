//! Hub feeds (Mail hub 2.11.0 `feeds`, Orgtree 4.14.0): the engine API every other module uses (docket
//! feeds-c1-orgtree-engine-hub-client-for-feeds-sto; design feeds-design.md rev 14 sections 6.1 to 6.5, decided
//! by the user; the interface fixed by the lead 2026-12-17, _teams/2029/orgtree/c1-interface-draft.md).
//!
//! A feed is one open board on one mail hub, named by its slug. The hub knows only whether the org's address is
//! subscribed. Who in the org is subscribed, wakefully or passively, from which post, what each agent has read and
//! which agent wrote each of the org's posts is Orgtree's alone (migration 0107) and never leaves the org.
//!
//! In code the thing is a "hub feed": `feed` and `live_feed` already name the desktop's pushed record and the live
//! engine feed (committee choice 37).

use std::sync::Arc;

use anyhow::Result;
use serde_json::json;

use crate::domain::orginbox;
use crate::engine::Engine;

/// The slug grammar (the thread rule, design 4.1).
pub const SLUG_RULE: &str = "a feed's name is 1 to 64 lowercase letters and digits, in groups joined by single hyphens";

/// A feed as the org names it. `hub`: the org's hub-connection id (`ot.orgs.net.hubs[].id`, the `net` group's hub
/// row `id`); `hub_id`: the hub's own id from its `/healthz` (as the hub reports it); `slug`: the feed's id there.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FeedRef {
    pub hub: String,
    pub hub_id: String,
    pub slug: String,
}

/// Whether `s` is a feed slug: `[a-z0-9]+(-[a-z0-9]+)*`, 1 to 64 characters.
#[nolog]
pub fn valid_slug(s: &str) -> bool {
    let _ = s;
    false
}

/// A feed mention or `to` read as a whole string (K18, the shared `feed-mention-fixture.json` `parse`):
/// `@feed:<hub part>/<slug>` with a hub part of 8 to 32 lowercase hex digits, or `@feed:<slug>`. Returns the hub
/// part (None: the bare form) and the slug. Grammar only: nothing is looked up.
#[nolog]
pub fn parse_ref(s: &str) -> Result<(Option<String>, String)> {
    crate::refuse!(BadRequest, "not a feed mention: {s}")
}

/// A hub id as K18 compares it: hyphens removed, lowercase.
#[nolog]
pub fn hub_key(hub_id: &str) -> String {
    hub_id.to_string()
}

/// The hub part a writer puts in a mention of a feed on `hub` (K18): the first 8 hex digits of its id, 4 more at
/// a time while another of the writer's hubs (`hubs`, the ids it is connected to) shares them, up to all 32.
/// The same hub under two saved URLs is one hub.
#[nolog]
pub fn hub_part(hubs: &[&str], hub: &str) -> String {
    let _ = (hubs, hub);
    String::new()
}

/// Why a mention names none of the reader's hubs (the fixture's `_reasons`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MentionError {
    /// "not on a hub you're connected to"
    NoHub,
    /// "matches more than one of your hubs"
    Ambiguous,
    /// "no feed with that name on your hubs"
    Missing,
}

impl MentionError {
    #[nolog]
    pub fn reason(self) -> &'static str {
        match self {
            MentionError::NoHub => "not on a hub you're connected to",
            MentionError::Ambiguous => "matches more than one of your hubs",
            MentionError::Missing => "no feed with that name on your hubs",
        }
    }
}

/// Which of the reader's hubs (`hubs`, their ids) a mention names (K18, the fixture's `resolve`). A hub part is
/// matched as a prefix of the hyphen-free ids; never a guess. The bare form takes `via` (the hub that carried the
/// message) when there is one, else the one hub where `has_slug` is true. Returns the matching id as given.
#[nolog]
pub fn resolve_mention<'a>(hubs: &[&'a str], hub: Option<&str>, via: Option<&'a str>, has_slug: &dyn Fn(&str) -> bool) -> Result<&'a str, MentionError> {
    let _ = (hubs, hub, via, has_slug);
    Err(MentionError::Missing)
}

/// The feed rights (design 6.3): the same as for outside mail, never a second copy of that logic (lead,
/// 2026-12-17 mce2de160aaa3). Holder: reads, subscribes, writes. Weak: inspects, posts and reacts, never
/// subscribes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Right {
    Holder,
    Weak,
}

/// What a call needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Need {
    Inspect,
    Subscribe,
    Write,
    React,
}

impl Need {
    #[nolog]
    fn as_str(self) -> &'static str {
        match self {
            Need::Inspect => "inspect",
            Need::Subscribe => "subscribe",
            Need::Write => "write",
            Need::React => "react",
        }
    }
}

/// This agent's feed right now, or None (no right, or the org's own gates are shut).
#[logged]
pub async fn right(e: &Arc<Engine>, org: i64, agent_id: i64) -> Result<Option<Right>> {
    let _ = (e, org, agent_id);
    Ok(None)
}

/// The right a call needs, or the coded refusal naming what is missing (HTTP 403, `code: "feed_right"`).
#[logged]
pub async fn require(e: &Arc<Engine>, org: i64, agent_id: i64, need: Need) -> Result<Right> {
    let has = right(e, org, agent_id).await?;
    match (has, need) {
        (Some(Right::Holder), _) => Ok(Right::Holder),
        (Some(Right::Weak), Need::Inspect | Need::Write | Need::React) => Ok(Right::Weak),
        (Some(Right::Weak), Need::Subscribe) => Err(refusal(
            need,
            Some(Right::Weak),
            "subscribing to a feed needs the org mailbox (holder); you hold a weak link to it, so you may read the feed, post and react, and replies to your own posts reach you while the org is subscribed",
        )),
        (None, _) => Err(refusal(
            need,
            None,
            "using a feed needs the same right as outside mail: the org mailbox (holder) or a weak link to it, while the org mailbox is open; you have neither. Ask your superior",
        )),
    }
}

#[nolog]
fn refusal(need: Need, has: Option<Right>, detail: &str) -> anyhow::Error {
    let has = match has {
        Some(Right::Holder) => json!("holder"),
        Some(Right::Weak) => json!("weak"),
        None => serde_json::Value::Null,
    };
    anyhow::Error::new(crate::domain::undo::Coded { status: 403, code: "feed_right", detail: detail.to_string(), extra: json!({ "need": need.as_str(), "has": has }) })
}

/// The live agents that may hold a subscription now (the desktop's `may_subscribe`): the feed holders.
#[logged]
pub async fn may_subscribe(e: &Arc<Engine>, org: i64) -> Result<Vec<String>> {
    let _ = (e, org, orginbox::enabled);
    Ok(Vec::new())
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod rights_tests;
