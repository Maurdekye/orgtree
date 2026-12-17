//! Mail hub 2.11.0 feeds on the wire (feature `feeds`): the engine's own client of the feeds contract
//! (feeds-client-contract.md A1-A8 with contract-clarifications.md, which wins; K14: the engine implements the
//! contract itself and does not use the hub's client crate). Only `domain::hub_feeds` and its intake call this.
//!
//! Everything a hub says is parsed here into the types below, leniently: an item that does not parse is left out,
//! never guessed. Sequence numbers, sizes and revisions travel as decimal strings (A1); a number is taken too.

use chrono::{DateTime, Utc};
use serde_json::Value;

/// A decimal string (or a JSON number) as an unsigned count, sequence or revision.
#[nolog]
pub(crate) fn dec(v: &Value) -> Option<u64> {
    let _ = v;
    None
}

#[nolog]
fn ts(v: &Value) -> Option<DateTime<Utc>> {
    v.as_str().and_then(crate::util::parse_ts)
}

#[nolog]
fn text(v: &Value) -> Option<String> {
    v.as_str().map(str::to_string)
}

/// A1: a feed id is `[a-z0-9]+(-[a-z0-9]+)*`, 1 to 64 characters.
#[nolog]
fn slug(v: &Value) -> Option<String> {
    v.as_str().filter(|s| crate::domain::hub_feeds::valid_slug(s)).map(str::to_string)
}

/// `Feed.state`, the caller's own (A2).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct WState {
    /// `mode` is `subscribe`
    pub subscribed: bool,
    pub listed: bool,
    pub rev: u64,
    pub read_rev: u64,
    /// H of the subscription, while subscribed
    pub start: Option<u64>,
    pub last_inspected_at: Option<DateTime<Utc>>,
    pub last_seen_post: Option<String>,
}

/// `Feed` (A2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct WFeed {
    pub id: String,
    pub name: Option<String>,
    pub name_at: Option<DateTime<Utc>>,
    pub name_by: Option<String>,
    pub picture_at: Option<DateTime<Utc>>,
    pub state: WState,
}

/// `FeedFile` (A2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct WFile {
    pub id: String,
    pub name: String,
    pub bytes: u64,
    pub mime: String,
    pub sha256: String,
}

/// One entry of `reactions` (A2, P4/P5: with the visible actors when the hub gives them).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct WReaction {
    pub emoji: String,
    pub count: u32,
    pub actors: Vec<String>,
}

/// `FeedPost` (A2, P1 long bodies, P5 `read`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct WPost {
    pub id: String,
    pub seq: u64,
    pub from: String,
    pub author_ref: Option<String>,
    pub at: DateTime<Utc>,
    pub body: String,
    /// the whole text's size when `body` is its 20,000-character preview (P1)
    pub body_bytes: Option<u64>,
    pub reply_to: Option<String>,
    pub files: Vec<WFile>,
    pub reactions: Vec<WReaction>,
    /// the caller's state before this answer marked it (P5); optional
    pub read: Option<bool>,
}

/// The page of `read`, subscribe and a send with `return_unread` (A3, A4).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct WPage {
    pub posts: Vec<WPost>,
    pub more: u64,
    pub more_unread: u64,
    pub newer: Option<u64>,
    pub newer_unread: Option<u64>,
    pub before_cursor: Option<String>,
    pub unread_cursor: Option<String>,
}

/// One change of `delivery` (A4, P4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum WChange {
    Post(WPost),
    Removed { post_id: String, seq: Option<u64> },
    Reactions { post_id: String, reactions: Option<Vec<WReaction>> },
    Name { at: Option<DateTime<Utc>> },
    Picture { revision: Option<String>, at: Option<DateTime<Utc>> },
}

/// A `delivery` page (A4, K5).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct WDelivery {
    pub changes: Vec<WChange>,
    pub cursor: String,
    pub more: bool,
    pub reset: bool,
    pub truncated: bool,
}

/// The answer of `resolve` (A3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct WHead {
    pub feed: WFeed,
    pub head: u64,
    pub changes: String,
    pub now: Option<DateTime<Utc>>,
}

/// The receipt of `send` (A3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct WSent {
    pub feed_id: String,
    pub post_id: String,
    pub seq: u64,
    pub at: DateTime<Utc>,
    pub created: bool,
    pub duplicate: bool,
    pub unread: Option<u64>,
    pub posts: Option<Vec<WPost>>,
    pub more: Option<u64>,
    pub more_unread: Option<u64>,
}

/// A feed news hint on the poll (A6): `dirty`, `refresh`, `state` or `gone`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Hint {
    Dirty,
    Refresh,
    State,
    Gone,
}

/// One org's feed news in a poll answer (A6).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct WNews {
    pub cursor: String,
    pub changes: Vec<(String, Hint)>,
    pub more: bool,
    pub reset: bool,
}

/// A refusal in the feeds envelope (A7, K7): `{"code", "detail"}`, with `reason` and `rev` on a conflict.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct WError {
    pub status: u16,
    pub code: String,
    pub reason: Option<String>,
    pub rev: Option<String>,
    pub detail: String,
}

#[nolog]
pub(crate) fn parse_state(v: &Value) -> WState {
    let _ = v;
    WState::default()
}

#[nolog]
pub(crate) fn parse_feed(v: &Value) -> Option<WFeed> {
    let _ = v;
    None
}

#[nolog]
pub(crate) fn parse_file(v: &Value) -> Option<WFile> {
    let _ = v;
    None
}

#[nolog]
pub(crate) fn parse_reactions(v: &Value) -> Vec<WReaction> {
    let _ = v;
    Vec::new()
}

#[nolog]
pub(crate) fn parse_post(v: &Value) -> Option<WPost> {
    let _ = v;
    None
}

#[nolog]
pub(crate) fn parse_page(v: &Value) -> Option<WPage> {
    let _ = v;
    None
}

#[nolog]
pub(crate) fn parse_delivery(v: &Value) -> Option<WDelivery> {
    let _ = v;
    None
}

#[nolog]
pub(crate) fn parse_head(v: &Value) -> Option<WHead> {
    let _ = v;
    None
}

#[nolog]
pub(crate) fn parse_sent(v: &Value) -> Option<WSent> {
    let _ = v;
    None
}

#[nolog]
pub(crate) fn parse_news(v: &Value) -> Option<WNews> {
    let _ = v;
    None
}

/// A refusal's envelope, whatever the hub put in it (an older route's `{"detail"}` included).
#[nolog]
pub(crate) fn parse_error(status: u16, v: &Value) -> WError {
    let _ = v;
    WError { status, code: String::new(), reason: None, rev: None, detail: String::new() }
}

#[cfg(test)]
mod wire_tests;
