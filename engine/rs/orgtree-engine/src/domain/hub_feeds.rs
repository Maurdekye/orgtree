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
    !s.is_empty() && s.len() <= 64 && s.split('-').all(|g| !g.is_empty() && g.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit()))
}

/// Whether `s` is a K18 hub part: 8 to 32 lowercase hex digits.
#[nolog]
fn valid_hub_part(s: &str) -> bool {
    (8..=32).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// A feed mention or `to` read as a whole string (K18, the shared `feed-mention-fixture.json` `parse`):
/// `@feed:<hub part>/<slug>` with a hub part of 8 to 32 lowercase hex digits, or `@feed:<slug>`. Returns the hub
/// part (None: the bare form) and the slug. Grammar only: nothing is looked up.
#[nolog]
pub fn parse_ref(s: &str) -> Result<(Option<String>, String)> {
    let Some(rest) = s.strip_prefix("@feed:") else {
        crate::refuse!(BadRequest, "a feed is named @feed:<hub>/<name> or @feed:<name>, not {}", crate::util::gist(s, 80));
    };
    let (hub, slug) = match rest.split_once('/') {
        Some((hub, slug)) if valid_hub_part(hub) => (Some(hub.to_string()), slug),
        Some(_) => crate::refuse!(BadRequest, "the hub part of a feed mention is 8 to 32 lowercase hex digits of the hub's id: {}", crate::util::gist(s, 80)),
        None => (None, rest),
    };
    if !valid_slug(slug) {
        crate::refuse!(BadRequest, "{SLUG_RULE}: {}", crate::util::gist(s, 80));
    }
    Ok((hub, slug.to_string()))
}

/// A hub id as K18 compares it: hyphens removed, lowercase.
#[nolog]
pub fn hub_key(hub_id: &str) -> String {
    hub_id.chars().filter(|c| *c != '-').flat_map(char::to_lowercase).collect()
}

/// The hub part a writer puts in a mention of a feed on `hub` (K18): the first 8 hex digits of its id, 4 more at
/// a time while another of the writer's hubs (`hubs`, the ids it is connected to) shares them, up to all 32.
/// The same hub under two saved URLs is one hub.
#[nolog]
pub fn hub_part(hubs: &[&str], hub: &str) -> String {
    let me = hub_key(hub);
    let others: Vec<String> = hubs.iter().map(|h| hub_key(h)).filter(|k| *k != me).collect();
    let mut len = 8;
    while len < me.len() && others.iter().any(|o| o.get(..len) == me.get(..len)) {
        len += 4;
    }
    me.get(..len.min(me.len())).unwrap_or(&me).to_string()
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
    // one hub under two saved URLs is one hub: count distinct ids, answer the first spelling
    let distinct = |pick: &dyn Fn(&str) -> bool| -> Result<&'a str, usize> {
        let mut found: Vec<(String, &'a str)> = Vec::new();
        for h in hubs {
            let k = hub_key(h);
            if pick(h) && !found.iter().any(|(f, _)| *f == k) {
                found.push((k, *h));
            }
        }
        match found.as_slice() {
            [(_, one)] => Ok(*one),
            many => Err(many.len()),
        }
    };
    match hub {
        Some(part) => distinct(&|h| hub_key(h).starts_with(part)).map_err(|n| if n == 0 { MentionError::NoHub } else { MentionError::Ambiguous }),
        None => match via {
            Some(v) => Ok(v),
            None => distinct(has_slug).map_err(|n| if n == 0 { MentionError::Missing } else { MentionError::Ambiguous }),
        },
    }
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
    let (name, multi) = {
        let c = e.db.get().await?;
        let Some(a) = c
            .query_opt("SELECT name FROM ot.agents WHERE id = $1 AND org_id = $2 AND state = 'live' AND kind = 'agent'", &[&agent_id, &org])
            .await?
        else {
            return Ok(None);
        };
        let Some(o) = gates(e, &**c, org).await? else {
            return Ok(None);
        };
        (a.get::<_, String>(0), o)
    };
    // the outside-mail right itself, as a send asks it
    if !orginbox::may_send_extern(e, org, agent_id, &name).await? {
        return Ok(None);
    }
    let c = e.db.get().await?;
    // which kind of right it is, from the same helpers: a holder of the org mailbox, or a top-level agent while
    // nobody else holds it (an outside send would make it the holder); anyone else who may send outside mail sends
    // as a weak link
    if orginbox::holder_agents(&**c, org, multi).await?.iter().any(|h| *h == name) {
        return Ok(Some(Right::Holder));
    }
    let top = c.query_opt("SELECT 1 FROM ot.agents WHERE id = $1 AND ot.outside_top_level(id)", &[&agent_id]).await?.is_some();
    if top && orginbox::holder_rows(&**c, org, multi).await?.is_empty() {
        return Ok(Some(Right::Holder));
    }
    Ok(Some(Right::Weak))
}

/// The org's own gates (design 6.3: as for outside mail): the org mailbox is open and the kill switch is off.
/// Some(multi-holder mode) when they are.
#[logged]
async fn gates<C: tokio_postgres::GenericClient + Sync>(e: &Engine, c: &C, org: i64) -> Result<Option<bool>> {
    let Some(o) = c.query_opt("SELECT settings, killswitch IS NOT NULL FROM ot.orgs WHERE id = $1", &[&org]).await? else {
        return Ok(None);
    };
    let raw: serde_json::Value = o.get(0);
    if orginbox::check(&raw).is_err() || o.get::<_, bool>(1) {
        return Ok(None);
    }
    let settings = crate::feed::groups::effective_settings(&raw, &e.settings.defaults());
    Ok(Some(settings["org_inbox_multi_holder"].as_bool().unwrap_or(false)))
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
    let c = e.db.get().await?;
    may_subscribe_with(e, &**c, org).await
}

/// `may_subscribe` on a connection the caller holds (the pushed record's group).
#[logged]
pub async fn may_subscribe_with<C: tokio_postgres::GenericClient + Sync>(e: &Engine, c: &C, org: i64) -> Result<Vec<String>> {
    let Some(multi) = gates(e, c, org).await? else {
        return Ok(Vec::new());
    };
    let mut out = orginbox::holder_agents(c, org, multi).await?;
    if orginbox::holder_rows(c, org, multi).await?.is_empty() {
        let tops = c
            .query("SELECT name FROM ot.agents WHERE org_id = $1 AND state = 'live' AND kind = 'agent' AND ot.outside_top_level(id) ORDER BY name", &[&org])
            .await?;
        out.extend(tops.iter().map(|r| r.get::<_, String>(0)));
    }
    out.sort();
    out.dedup();
    Ok(out)
}

// ---- The rest of the fixed interface (c1-interface-draft.md section 2). Until the core lands these refuse with
// `not_yet`, so the tool (C2) and the desktop (C3) build against the real names and shapes now.

pub use crate::profile_pictures::wire::{PictureMeta, PictureRecord};
use chrono::{DateTime, Utc};

/// The refusal of an operation whose core is not built yet in this engine.
#[nolog]
fn not_yet(what: &str) -> anyhow::Error {
    crate::domain::user_err(crate::domain::UserError::Unprocessable, format!("feeds: {what} is not built yet in this engine"))
}

/// This agent's subscription to a feed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Off,
    Wakeful,
    Passive,
}

/// An unread count: exact, or reported unavailable, never guessed (lead Q1, 2026-12-17 mce2de160aaa3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unread {
    Exact(u64),
    Unavailable(String),
}

/// What the org knows of one hub's feeds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HubSupport {
    pub hub: String,
    pub hub_id: Option<String>,
    /// None: the hub's features were not read yet
    pub feeds: Option<bool>,
    pub max_feed_history: Option<u32>,
    pub why: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct ListArgs {
    pub q: Option<String>,
    pub mine: bool,
    pub cursor: Option<String>,
    pub limit: Option<u32>,
}

#[derive(Clone, Debug)]
pub struct FeedItem {
    pub feed: FeedRef,
    pub name: Option<String>,
    pub name_by: Option<String>,
    pub name_at: Option<DateTime<Utc>>,
    pub picture: Option<PictureMeta>,
    /// this agent's
    pub mode: Mode,
    /// this agent's own unread count
    pub unread: Unread,
}

#[derive(Clone, Debug)]
pub struct FeedList {
    pub items: Vec<FeedItem>,
    pub next: Option<String>,
    pub hubs: Vec<HubSupport>,
}

#[derive(Clone, Debug, Default)]
pub struct ReadArgs {
    pub cursor: Option<String>,
    pub unread_only: bool,
    pub limit: Option<u32>,
    pub ours: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FeedFile {
    pub id: String,
    pub name: String,
    pub bytes: u64,
    pub mime: String,
    pub sha256: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reaction {
    pub emoji: String,
    pub count: u32,
    pub actors: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct Post {
    pub id: String,
    pub seq: u64,
    /// the sender's hub address
    pub from: String,
    pub author_ref: Option<String>,
    pub at: DateTime<Utc>,
    pub body: String,
    /// Some: `body` is the 20,000-character preview of a longer text (P1); `body()` fetches it all
    pub body_bytes: Option<u64>,
    pub reply_to: Option<String>,
    pub files: Vec<FeedFile>,
    pub reactions: Vec<Reaction>,
    /// this agent's state before this call (in a delivery: at intake); false in a `view`
    pub read: bool,
    /// sent by the org's own address on that hub
    pub ours: bool,
    /// the writing agent when ours and recorded; ours with None: "agent not recorded"
    pub agent: Option<String>,
    /// withdrawn (only the org's own removed posts keep their line, design 6.5)
    pub removed: bool,
}

#[derive(Clone, Debug)]
pub struct ReadPage {
    /// oldest first
    pub posts: Vec<Post>,
    /// the hub's shared count
    pub more: u64,
    /// this agent's own
    pub more_unread: Unread,
    /// exactly when a cursor was given
    pub newer: Option<u64>,
    pub newer_unread: Option<Unread>,
    pub before_cursor: Option<String>,
    /// left out, with `unread_cursor_why`, while the unread count is unavailable
    pub unread_cursor: Option<String>,
    pub unread_cursor_why: Option<String>,
    /// the cap used
    pub max_feed_history: u32,
}

#[derive(Clone, Debug, Default)]
pub struct SubscribeArgs {
    /// default true (A8)
    pub unread_only: Option<bool>,
    /// 0 allowed: no posts
    pub limit: Option<u32>,
    /// default true: wakeful
    pub wake: Option<bool>,
}

#[derive(Clone, Debug)]
pub struct Subscribed {
    pub page: ReadPage,
    pub wake: bool,
    pub was: Mode,
    pub org_subscribed_now: bool,
}

#[derive(Clone, Debug)]
pub struct Unsubscribed {
    pub was: Mode,
    pub org_unsubscribed_now: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Subscriber {
    pub from: String,
    pub author_ref: Option<String>,
}

#[derive(Clone, Debug)]
pub struct SubscribersPage {
    pub items: Vec<Subscriber>,
    pub count: u64,
    pub next: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct SendArgs {
    /// the caller's retry key: the same op again replays
    pub op: String,
    pub body: String,
    pub reply_to: Option<String>,
    /// agent-readable local paths, already checked against the agent's folders by the caller
    pub files: Vec<std::path::PathBuf>,
    /// create_if_missing
    pub create: bool,
    /// the initial display name, on actual creation only
    pub name: Option<String>,
    pub return_unread: bool,
}

#[derive(Clone, Debug)]
pub struct SendResult {
    pub post_id: String,
    pub seq: u64,
    pub at: DateTime<Utc>,
    pub created: bool,
    pub duplicate: bool,
    /// the AGENT's subscription; true: the four fields below are None
    pub subscribed: bool,
    pub unread: Option<Unread>,
    pub posts: Option<Vec<Post>>,
    pub more: Option<u64>,
    pub more_unread: Option<Unread>,
}

#[derive(Clone, Debug)]
pub struct Named {
    pub name: Option<String>,
    pub by: String,
    pub at: DateTime<Utc>,
    pub duplicate: bool,
}

#[derive(Clone, Debug)]
pub struct ViewPage {
    pub posts: Vec<Post>,
    pub more: u64,
    pub newer: Option<u64>,
    pub before_cursor: Option<String>,
}

/// The mention and `to` form of a feed (K18), with the hub part sized against the org's connected hubs.
#[logged]
pub async fn ref_text(e: &Arc<Engine>, org: i64, f: &FeedRef) -> String {
    let hubs = crate::net::feeds::org_hub_ids(e, org);
    let ids: Vec<&str> = hubs.iter().map(String::as_str).collect();
    format!("@feed:{}/{}", hub_part(&ids, &f.hub_id), f.slug)
}

/// Which of the org's hubs a feed is on (section 2 of the interface).
#[logged]
pub async fn locate(e: &Arc<Engine>, org: i64, hub: Option<&str>, slug: &str, create: bool) -> Result<FeedRef> {
    let _ = (e, org, hub, slug, create);
    Err(not_yet("finding a feed"))
}

#[logged]
pub async fn hubs(e: &Arc<Engine>, org: i64) -> Result<Vec<HubSupport>> {
    let _ = (e, org);
    Err(not_yet("the hubs' feed support"))
}

#[logged]
pub async fn list(e: &Arc<Engine>, org: i64, agent_id: i64, a: ListArgs) -> Result<FeedList> {
    let _ = (e, org, agent_id, a);
    Err(not_yet("list"))
}

#[logged]
pub async fn read(e: &Arc<Engine>, org: i64, agent_id: i64, f: &FeedRef, a: ReadArgs) -> Result<ReadPage> {
    let _ = (e, org, agent_id, f, a);
    Err(not_yet("read"))
}

#[logged]
pub async fn cursor_before(e: &Arc<Engine>, org: i64, agent_id: i64, f: &FeedRef, seq: u64) -> Result<String> {
    let _ = (e, org, agent_id, f, seq);
    Err(not_yet("a cursor from a post"))
}

#[logged]
pub async fn view(e: &Arc<Engine>, org: i64, f: &FeedRef, cursor: Option<String>, limit: Option<u32>) -> Result<ViewPage> {
    let _ = (e, org, f, cursor, limit);
    Err(not_yet("view"))
}

/// For an agent already subscribed it changes only the wake choice (`Subscribed::was`); `limit: Some(0)` returns no
/// posts (the desktop and the user tools, which show none and so mark none read).
#[logged]
pub async fn subscribe(e: &Arc<Engine>, org: i64, by: &crate::domain::ops::Actor, agent_id: i64, f: &FeedRef, a: SubscribeArgs) -> Result<Subscribed> {
    let _ = (e, org, by, agent_id, f, a);
    Err(not_yet("subscribe"))
}

#[logged]
pub async fn unsubscribe(e: &Arc<Engine>, org: i64, by: &crate::domain::ops::Actor, agent_id: i64, f: &FeedRef) -> Result<Unsubscribed> {
    let _ = (e, org, by, agent_id, f);
    Err(not_yet("unsubscribe"))
}

/// `agent_id` None: the desktop or the user tools (K31), reading for the org as `picture` and `body` do.
#[logged]
pub async fn subscribers(e: &Arc<Engine>, org: i64, agent_id: Option<i64>, f: &FeedRef, cursor: Option<String>, limit: Option<u32>) -> Result<SubscribersPage> {
    let _ = (e, org, agent_id, f, cursor, limit);
    Err(not_yet("subscribers"))
}

/// One feed found by `search`.
#[derive(Clone, Debug)]
pub struct SearchItem {
    pub feed: FeedRef,
    /// the K18 mention, sized against the org's hubs
    pub ref_text: String,
    pub name: Option<String>,
    pub picture: Option<PictureMeta>,
}

#[derive(Clone, Debug)]
pub struct SearchPage {
    pub items: Vec<SearchItem>,
    /// engine-made, over all the org's feeds-capable hubs
    pub next: Option<String>,
}

/// The desktop's search (interface 5.2) and the user tools' `list` with `q` (K31): a case-insensitive prefix of the
/// slug or the display name (K12) across the org's feeds-capable hubs. Creates, subscribes and marks nothing.
#[logged]
pub async fn search(e: &Arc<Engine>, org: i64, q: &str, cursor: Option<String>) -> Result<SearchPage> {
    let _ = (e, org, q, cursor);
    Err(not_yet("search"))
}

/// What a mention points at (interface 5.2, `lookup`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Ready,
    Absent,
    Unavailable(String),
}

#[derive(Clone, Debug)]
pub struct LookupItem {
    /// the mention as asked
    pub ref_text: String,
    pub outcome: Outcome,
    /// Some when the hub is known
    pub feed: Option<FeedRef>,
    pub slug: String,
    pub name: Option<String>,
    pub picture: Option<PictureMeta>,
}

/// The mentions' states for chips (at most 50, K18 forms and bare `@feed:<slug>`); in the asked order. Creates,
/// subscribes and marks nothing.
#[logged]
pub async fn lookup(e: &Arc<Engine>, org: i64, refs: &[String]) -> Result<Vec<LookupItem>> {
    let _ = (e, org, refs);
    Err(not_yet("lookup"))
}

/// `desktop_rows` on a connection of its own (the user tools' `list` without `q`, K31).
#[logged]
pub async fn desktop_rows_of(e: &Arc<Engine>, org: i64) -> Result<serde_json::Value> {
    let hubs = crate::net::feeds::org_hub_ids(e, org);
    let c = e.db.get().await?;
    desktop_rows(&**c, org, &hubs).await
}

#[logged]
pub async fn send(e: &Arc<Engine>, org: i64, agent_id: i64, f: &FeedRef, a: SendArgs) -> Result<SendResult> {
    let _ = (e, org, agent_id, f, a);
    Err(not_yet("posting"))
}

#[logged]
pub async fn remove(e: &Arc<Engine>, org: i64, agent_id: i64, f: &FeedRef, post_id: &str, op: &str) -> Result<()> {
    let _ = (e, org, agent_id, f, post_id, op);
    Err(not_yet("remove"))
}

#[logged]
#[allow(clippy::too_many_arguments)]
pub async fn react(e: &Arc<Engine>, org: i64, agent_id: i64, f: &FeedRef, post_id: &str, add: bool, emoji: &str, op: &str) -> Result<Vec<Reaction>> {
    let _ = (e, org, agent_id, f, post_id, add, emoji, op);
    Err(not_yet("reactions"))
}

#[logged]
pub async fn set_name(e: &Arc<Engine>, org: i64, agent_id: i64, f: &FeedRef, name: Option<&str>, op: &str) -> Result<Named> {
    let _ = (e, org, agent_id, f, name, op);
    Err(not_yet("the display name"))
}

/// `png` None clears the picture.
#[nolog]
pub async fn set_picture(e: &Arc<Engine>, org: i64, agent_id: i64, f: &FeedRef, png: Option<Vec<u8>>, op: &str) -> Result<PictureMeta> {
    let _ = (e, org, agent_id, f, png, op);
    Err(not_yet("the picture"))
}

/// `agent_id` None: the desktop.
#[nolog]
pub async fn picture(e: &Arc<Engine>, org: i64, agent_id: Option<i64>, f: &FeedRef) -> Result<Option<PictureRecord>> {
    let _ = (e, org, agent_id, f);
    Err(not_yet("the picture"))
}

#[logged]
pub async fn fetch_file(e: &Arc<Engine>, org: i64, agent_id: i64, f: &FeedRef, post_id: &str, file_id: &str) -> Result<std::path::PathBuf> {
    let _ = (e, org, agent_id, f, post_id, file_id);
    Err(not_yet("fetching a file"))
}

/// The whole text of a long post (P1). Marks nothing. `agent_id` None: the desktop.
#[nolog]
pub async fn body(e: &Arc<Engine>, org: i64, agent_id: Option<i64>, f: &FeedRef, post_id: &str) -> Result<String> {
    let _ = (e, org, agent_id, f, post_id);
    Err(not_yet("a long post's text"))
}

// ---- The delivery outbox (interface section 3): intake writes it, the digests (C2) take from it.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    Post,
    Reply,
}

#[derive(Clone, Debug)]
pub struct Delivery {
    pub id: i64,
    pub agent_id: i64,
    pub feed: FeedRef,
    pub feed_name: Option<String>,
    pub why: Why,
    pub wake: bool,
    pub post: Post,
}

#[derive(Clone, Debug)]
pub struct PendingFeed {
    pub feed: FeedRef,
    pub feed_name: Option<String>,
    pub count: u64,
    pub through_row: i64,
    pub wakes: bool,
}

/// Agents with pending deliveries, paged by agent id.
#[logged]
pub async fn pending_agents<C: tokio_postgres::GenericClient + Sync>(c: &C, org: i64, after: Option<i64>, limit: i64) -> Result<Vec<i64>> {
    let _ = (c, org, after, limit);
    Ok(Vec::new())
}

/// One agent's feeds with pending rows.
#[logged]
pub async fn pending_feeds(tx: &tokio_postgres::Transaction<'_>, org: i64, agent_id: i64) -> Result<Vec<PendingFeed>> {
    let _ = (tx, org, agent_id);
    Ok(Vec::new())
}

/// The newest `limit` pending rows of one agent and feed, NEWEST FIRST, up to `through_row`.
#[logged]
pub async fn pending_for_feed(tx: &tokio_postgres::Transaction<'_>, org: i64, agent_id: i64, f: &FeedRef, through_row: i64, limit: i64) -> Result<Vec<Delivery>> {
    let _ = (tx, org, agent_id, f, through_row, limit);
    Ok(Vec::new())
}

/// Marks every pending row of that agent and feed up to `through_row` taken.
#[logged]
pub async fn take_feed(tx: &tokio_postgres::Transaction<'_>, org: i64, agent_id: i64, f: &FeedRef, through_row: i64) -> Result<u64> {
    let _ = (tx, org, agent_id, f, through_row);
    Ok(0)
}

/// The recheck at delivery. Post: the right and the agent's subscription stand. Reply: the right stands and the
/// org is still subscribed. On the caller's client (C2's transaction); the engine gives the app-wide defaults the
/// right is read with, from memory (lead ma42e6919583d).
#[logged]
pub async fn may_receive<C: tokio_postgres::GenericClient + Sync>(e: &Engine, c: &C, org: i64, agent_id: i64, d: &Delivery) -> Result<bool> {
    let _ = (e, c, org, agent_id, d);
    Ok(false)
}

/// The posts a digest showed count as read for that agent (lead Q3). Exact ids; no hole is bridged.
#[logged]
pub async fn mark_delivered(tx: &tokio_postgres::Transaction<'_>, org: i64, agent_id: i64, f: &FeedRef, post_ids: &[String]) -> Result<()> {
    let _ = (tx, org, agent_id, f, post_ids);
    Err(not_yet("marking a digest read"))
}

/// Retired or deleted nodes: their subscriptions end (called beside `hub_thread_ops::nodes_gone`). Returns what
/// ended, for the events after commit.
#[logged]
pub async fn nodes_gone(tx: &tokio_postgres::Transaction<'_>, org: i64, ids: &[i64]) -> Result<Vec<(i64, FeedRef)>> {
    let _ = (tx, org, ids);
    Ok(Vec::new())
}

// ---- What the desktop reads (interface section 5).

/// The org's feed rows for the pushed record (`org_inbox.feeds`, interface 5.1): every feed the org uses, newest
/// activity first, at most 500.
#[logged]
pub async fn desktop_rows<C: tokio_postgres::GenericClient + Sync>(c: &C, org: i64, hubs: &[String]) -> Result<serde_json::Value> {
    let rows = c
        .query(
            "SELECT f.hub, f.hub_id, f.slug, f.name, f.picture_meta, f.newest_at, f.inspected_at, f.first_used_at,
                    f.gone_at IS NOT NULL,
                    EXISTS (SELECT 1 FROM ot.hub_feed_org_subs o WHERE o.feed_id = f.id AND o.state = 'on'),
                    coalesce((SELECT jsonb_agg(jsonb_build_object('name', a.name, 'wake', s.wake) ORDER BY a.name)
                                FROM ot.hub_feed_agent_subs s JOIN ot.agents a ON a.id = s.agent_id
                               WHERE s.feed_id = f.id AND s.ended_at IS NULL), '[]'::jsonb)
               FROM ot.hub_feeds f
              WHERE f.org_id = $1
              ORDER BY f.last_at DESC, f.id
              LIMIT 500",
            &[&org],
        )
        .await?;
    // the mention's hub part is sized against the org's hubs (K18), given by the caller (`net::feeds::org_hub_ids`)
    let ids: Vec<&str> = hubs.iter().map(String::as_str).collect();
    let out: Vec<serde_json::Value> = rows
        .iter()
        .map(|r| {
            let hub_id: Option<String> = r.get(1);
            let slug: String = r.get(2);
            let agents: serde_json::Value = r.get(10);
            let list = agents.as_array().cloned().unwrap_or_default();
            let wakeful = list.iter().filter(|a| a["wake"] == json!(true)).count();
            json!({
                "hub": r.get::<_, String>(0),
                "hub_id": hub_id,
                "slug": slug,
                "ref": match &hub_id { Some(h) => format!("@feed:{}/{slug}", hub_part(&ids, h)), None => format!("@feed:{slug}") },
                "name": r.get::<_, Option<String>>(3),
                "picture": r.get::<_, Option<serde_json::Value>>(4),
                "subscribed": list.len(),
                "wakeful": wakeful,
                "agents": agents,
                "org_subscribed": r.get::<_, bool>(9),
                "newest_at": crate::util::iso_opt(r.get(5)),
                "inspected_at": crate::util::iso_opt(r.get(6)),
                "first_used_at": crate::util::iso_opt(Some(r.get(7))),
                "gone": r.get::<_, bool>(8),
            })
        })
        .collect();
    Ok(serde_json::Value::Array(out))
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod rights_tests;
#[cfg(test)]
mod desktop_tests;
#[cfg(test)]
mod outbox_tests;
