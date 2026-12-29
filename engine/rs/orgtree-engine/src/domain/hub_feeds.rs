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

use crate::domain::hub_names::{self, HubName, HubPart, MentionError, Writer};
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

/// A feed mention or `to` read as a whole string (K18, the shared `feed-mention-fixture.json` `parse`):
/// `@feed:<hub part>/<slug>` (`hub_names::HubPart`: the hub's short name, that name with digits of its id, or the
/// digits alone), or `@feed:<slug>`. Returns the hub part (None: the bare form) and the slug. Grammar only: nothing is looked up.
#[nolog]
pub fn parse_ref(s: &str) -> Result<(Option<String>, String)> {
    let Some(rest) = s.strip_prefix("@feed:") else {
        crate::refuse!(BadRequest, "a feed is named @feed:<hub>/<name> or @feed:<name>, not {}", crate::util::gist(s, 80));
    };
    let (hub, slug) = match rest.split_once('/') {
        Some((hub, slug)) if HubPart::parse(hub).is_some() => (Some(hub.to_string()), slug),
        Some(_) => crate::refuse!(BadRequest, "the hub part of a feed mention is the hub's short name, as in @feed:star-hub/shop-app, or at least 8 digits of its id, as in @feed:96f6f426/shop-app: {}", crate::util::gist(s, 80)),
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

/// Which of the reader's hubs a mention names (K18, the fixture's `resolve`), as an index: `hub_names::resolve` for a
/// written hub part. The bare form takes `via` (the hub that carried the message) when there is one, else the one hub
/// where `has_slug` is true.
#[nolog]
pub fn resolve_mention(hubs: &[HubName], part: Option<&str>, writer: Writer<'_>, via: Option<usize>, has_slug: &dyn Fn(usize) -> bool) -> Result<usize, MentionError> {
    if let Some(part) = part {
        return HubPart::parse(part).map_or(Err(MentionError::NoHub), |p| hub_names::resolve(hubs, p, writer));
    }
    if let Some(v) = via {
        return Ok(v);
    }
    let mut found: Vec<usize> = Vec::new();
    for i in (0..hubs.len()).filter(|i| has_slug(*i)) {
        if !found.iter().any(|&n| hub_key(&hubs[n].hub_id) == hub_key(&hubs[i].hub_id)) {
            found.push(i);
        }
    }
    match found[..] {
        [] => Err(MentionError::Missing),
        [i] => Ok(i),
        _ => Err(MentionError::Ambiguous),
    }
}

/// Those of the stored feeds `all` that a mention's parts name, with no hub asked. The hubs' names are the last known
/// ones, so it works while a hub is down or the org mailbox is closed. A short name that another of the org's hubs has
/// too, or may have, is refused with the exact mentions, never a guess.
#[nolog]
pub(crate) fn named_among(e: &Engine, org: i64, part: Option<&str>, slug: &str, all: Vec<FeedRef>) -> Result<Vec<FeedRef>> {
    let mut found: Vec<FeedRef> = all.into_iter().filter(|f| f.slug == slug).collect();
    let Some(raw) = part else { return Ok(found) };
    let Some(part) = HubPart::parse(raw) else { return Ok(Vec::new()) };
    let hub_of = |f: &FeedRef| crate::net::feeds::known_hub(e, org, &f.hub_id);
    if let HubPart::Name(_) = part {
        found.retain(|f| { let h = hub_of(f); h.unknown || h.fits(part) });
        let Some(first) = found.first().map(|f| hub_key(&f.hub_id)) else { return Ok(found) };
        // the org's hubs, and those of these feeds that it has no more: the exact mentions tell them all apart
        let mut mine: Vec<HubName> = crate::net::feeds::org_hubs(e, org);
        mine.extend(found.iter().map(&hub_of).filter(|h| h.unknown));
        let why = if !hub_names::unknown(&mine).is_empty() {
            MentionError::Unsure
        } else if mine.iter().any(|h| h.fits(part) && hub_key(&h.hub_id) != first) {
            MentionError::Ambiguous
        } else {
            return Ok(found);
        };
        let each: std::collections::BTreeSet<String> = found.iter().map(|f| hub_names::mention(&mine, &f.hub_id, &f.slug)).collect();
        crate::refuse!(BadRequest, "@feed:{raw}/{slug}: {}. Write {}", why.reason(), each.into_iter().collect::<Vec<_>>().join(" or "));
    }
    found.retain(|f| hub_of(f).fits(part));
    Ok(found)
}

/// The feed rights (design 6.3): the same as for outside mail, never a second copy of that logic (lead,
/// 2026-12-17 mce2de160aaa3). Holder: reads, subscribes, writes. Weak: inspects, posts and reacts, never
/// subscribes. Thread: a feed thread (`hub_feed_threads`, USER 2026-12-25 m35573fb7bd41), a right on ONE feed: reads,
/// subscribes, posts and reacts there; only `right_in`, `require_on` and `reach`, which know the feed, give it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Right {
    Holder,
    Thread,
    Weak,
}

/// The right on one feed: the mailbox holder's first, then the feed thread's, then a weak link's.
#[nolog]
pub(crate) fn over(mailbox: Option<Right>, thread: bool) -> Option<Right> {
    match mailbox {
        Some(Right::Holder) => mailbox,
        _ if thread => Some(Right::Thread),
        other => other,
    }
}

/// `over` for one need: a feed thread only ever adds, so a weak link keeps what it may do and the thread may not (the
/// feed's name and picture, another agent's post).
#[nolog]
fn over_for(mailbox: Option<Right>, thread: bool, need: Need) -> Option<Right> {
    match (mailbox, need) {
        (Some(Right::Weak), Need::Manage | Need::Remove) => mailbox,
        _ => over(mailbox, thread),
    }
}

/// What a call needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Need {
    Inspect,
    Subscribe,
    Write,
    React,
    /// the feed's own name and picture: never with a feed thread
    Manage,
    /// withdraw one of the org's posts: with a feed thread, only what the agent wrote itself
    Remove,
}

impl Need {
    #[nolog]
    fn as_str(self) -> &'static str {
        match self {
            Need::Inspect => "inspect",
            Need::Subscribe => "subscribe",
            Need::Write | Need::Manage | Need::Remove => "write",
            Need::React => "react",
        }
    }
}

/// This agent's feed right now, or None (no right, or the org's own gates are shut).
#[logged]
pub async fn right(e: &Arc<Engine>, org: i64, agent_id: i64) -> Result<Option<Right>> {
    let c = e.db.get().await?;
    right_on(e, &**c, org, agent_id).await
}

/// `right` on a connection the caller holds (the recheck at delivery runs in the digest's transaction). The
/// outside-mail right exactly as `orginbox::may_send_extern` decides it, from the same helpers: a holder of the org
/// mailbox, a weak link, or a live top-level agent (whom a send auto-grants); the engine gives only the app-wide
/// defaults, from memory.
#[logged]
pub async fn right_on<C: tokio_postgres::GenericClient + Sync>(e: &Engine, c: &C, org: i64, agent_id: i64) -> Result<Option<Right>> {
    Ok(match standing(e, c, org, agent_id).await? {
        Standing::Gated => None,
        Standing::Has(r) => r,
    })
}

/// An agent's standing for feeds: the org's own gates are shut (a closed org mailbox, the kill switch: they hold or
/// drop as for mail and end nothing, K37), or the agent's right (None: none at all).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Standing {
    Gated,
    Has(Option<Right>),
}

#[logged]
pub(crate) async fn standing<C: tokio_postgres::GenericClient + Sync>(e: &Engine, c: &C, org: i64, agent_id: i64) -> Result<Standing> {
    let Some(multi) = gates(e, c, org).await? else {
        return Ok(Standing::Gated);
    };
    Ok(Standing::Has(right_with(c, org, agent_id, multi).await?))
}

/// The right with the org's gates open and its holder mode read.
#[logged]
async fn right_with<C: tokio_postgres::GenericClient + Sync>(c: &C, org: i64, agent_id: i64, multi: bool) -> Result<Option<Right>> {
    let Some(a) = c
        .query_opt("SELECT name, ot.outside_top_level(id) FROM ot.agents WHERE id = $1 AND org_id = $2 AND state = 'live' AND kind = 'agent'", &[&agent_id, &org])
        .await?
    else {
        return Ok(None);
    };
    let (name, top): (String, bool) = (a.get(0), a.get::<_, Option<bool>>(1).unwrap_or(false));
    // which kind of right it is: a holder of the org mailbox, or a top-level agent while nobody else holds it (an
    // outside send would make it the holder); a weak link, or a top-level agent beside another holder, sends as a
    // weak link
    if orginbox::holder_agents(c, org, multi).await?.iter().any(|h| *h == name) {
        return Ok(Some(Right::Holder));
    }
    if top && orginbox::holder_rows(c, org, multi).await?.is_empty() {
        return Ok(Some(Right::Holder));
    }
    if top || orginbox::weak_agents(c, org).await?.iter().any(|h| *h == name) {
        return Ok(Some(Right::Weak));
    }
    Ok(None)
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
    Ok(Some(multi_of(e, &raw)))
}

/// The org's holder mode from its settings and the app-wide defaults.
#[nolog]
fn multi_of(e: &Engine, raw: &serde_json::Value) -> bool {
    let settings = crate::feed::groups::effective_settings(raw, &e.settings.defaults());
    settings["org_inbox_multi_holder"].as_bool().unwrap_or(false)
}

/// Whether the org mailbox is open, the kill switch left out: a feed thread's rows are written while it is, as a
/// holder's are (`right_past_switch`).
#[logged]
pub(crate) async fn mailbox_open<C: tokio_postgres::GenericClient + Sync>(c: &C, org: i64) -> Result<bool> {
    Ok(match c.query_opt("SELECT settings FROM ot.orgs WHERE id = $1", &[&org]).await? {
        Some(o) => orginbox::check(&o.get::<_, serde_json::Value>(0)).is_ok(),
        None => false,
    })
}

/// The right with the kill switch left out, while the org mailbox is open (K44, lead m61c1fcd4597c): under the
/// switch the intake still writes the rows, which wait for its release as outside mail does, and ends nothing by
/// it (K37). None while the org mailbox is closed.
#[logged]
pub(crate) async fn right_past_switch<C: tokio_postgres::GenericClient + Sync>(e: &Engine, c: &C, org: i64, agent_id: i64) -> Result<Option<Right>> {
    let Some(o) = c.query_opt("SELECT settings FROM ot.orgs WHERE id = $1", &[&org]).await? else {
        return Ok(None);
    };
    let raw: serde_json::Value = o.get(0);
    if orginbox::check(&raw).is_err() {
        return Ok(None);
    }
    right_with(c, org, agent_id, multi_of(e, &raw)).await
}

/// The org-mailbox right a call needs, or the coded refusal naming what is missing (HTTP 403, `code: "feed_right"`).
/// It knows no feed, so it never sees a feed thread: a call about one feed asks `require_on`.
#[logged]
pub async fn require(e: &Arc<Engine>, org: i64, agent_id: i64, need: Need) -> Result<Right> {
    decide(right_ending(e, org, agent_id).await?, need)
}

/// `standing_ending` as a right: the org's gates shut are none.
#[logged]
async fn right_ending(e: &Arc<Engine>, org: i64, agent_id: i64) -> Result<Option<Right>> {
    Ok(match standing_ending(e, org, agent_id).await? {
        Standing::Gated => None,
        Standing::Has(r) => r,
    })
}

/// The right a call about the feed `f` needs: the org mailbox's or the agent's feed thread with `f`, or the coded
/// refusal. Every operation on one feed goes through here.
#[logged]
pub async fn require_on(e: &Arc<Engine>, org: i64, agent_id: i64, f: &FeedRef, need: Need) -> Result<Right> {
    let has = match standing_ending(e, org, agent_id).await? {
        Standing::Gated => None,
        Standing::Has(r) => {
            let thread = r != Some(Right::Holder) && super::hub_feed_threads::bound(&**e.db.get().await?, org, agent_id, f).await?;
            over_for(r, thread, need)
        }
    };
    decide(has, need)
}

/// The right first, whatever is named (K41): checked before a feed is looked up on a hub or read from the store. With
/// the org mailbox's right for `need`: None, and the caller locates the feed as it always did. Else the feed `raw`
/// names (`parse_ref`'s parts) among the agent's own feed threads, matched in the store alone. Else the refusal, one
/// text whatever is named. A bare slug that two of its feed threads share is refused with both addresses.
#[logged]
pub async fn reach(e: &Arc<Engine>, org: i64, agent_id: i64, raw: Option<&str>, need: Need) -> Result<Option<FeedRef>> {
    let has = match standing_ending(e, org, agent_id).await? {
        Standing::Gated => return Err(decide(None, need).err().unwrap_or_else(|| anyhow::anyhow!("feeds: no right"))),
        Standing::Has(r) => r,
    };
    if has == Some(Right::Holder) {
        return Ok(None);
    }
    if let Some((hub, slug)) = raw.and_then(|r| parse_ref(r).ok()) {
        let own = named_among(e, org, hub.as_deref(), &slug, super::hub_feed_threads::feeds_of(&**e.db.get().await?, org, agent_id).await?)?;
        match own.len() {
            0 => {}
            1 => {
                decide(over_for(has, true, need), need)?;
                return Ok(own.into_iter().next());
            }
            _ => {
                let mut names = Vec::new();
                for f in &own {
                    names.push(ref_text(e, org, f).await);
                }
                crate::refuse!(BadRequest, "you have a feed thread with more than one feed called {slug}: name one of {}", names.join(", "))
            }
        }
    }
    decide(has, need).map(|_| None)
}

/// How an agent without a right gets one (coordinator m1a7e06fb1d58).
const ASK_FOR_THREAD: &str = "A feed thread gives an agent one feed: to read, post and subscribe there without the org mailbox. The user, a mailbox holder, a top-level agent or any superior of yours can open one for you: orgtree_thread action=create feed=<the feed> agent=<your name>";

#[nolog]
fn decide(has: Option<Right>, need: Need) -> Result<Right> {
    match (has, need) {
        (Some(Right::Holder), _) => Ok(Right::Holder),
        (Some(Right::Thread), Need::Manage) => Err(refusal(
            need,
            Some(Right::Thread),
            "a feed thread lets you read, post, react and subscribe in that feed; its name and picture need the org mailbox or a weak link to it",
        )),
        (Some(Right::Thread), _) => Ok(Right::Thread),
        (Some(Right::Weak), Need::Inspect | Need::Write | Need::React | Need::Manage | Need::Remove) => Ok(Right::Weak),
        (Some(Right::Weak), Need::Subscribe) => Err(refusal(
            need,
            Some(Right::Weak),
            &format!("subscribing to a feed needs the org mailbox (holder); you hold a weak link to it, so you may read the feed, post and react, and replies to your own posts reach you while the org is subscribed. {ASK_FOR_THREAD}"),
        )),
        (None, _) => Err(refusal(
            need,
            None,
            &format!("using a feed needs the same right as outside mail: the org mailbox (holder) or a weak link to it, while the org mailbox is open; you have neither. Ask your superior. {ASK_FOR_THREAD}"),
        )),
    }
}

#[nolog]
fn refusal(need: Need, has: Option<Right>, detail: &str) -> anyhow::Error {
    let has = match has {
        Some(Right::Holder) => json!("holder"),
        Some(Right::Thread) => json!("thread"),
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

// ---- The rest of the fixed interface (c1-interface-draft.md section 2).

pub use crate::profile_pictures::wire::{PictureMeta, PictureRecord};
use chrono::{DateTime, Utc};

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
    /// as last known, also while the hub is down
    pub hub_id: Option<String>,
    /// its short name and earlier ones, as last known (`hub_names`)
    pub short_name: Option<String>,
    pub former: Vec<String>,
    /// its names were never known (`HubName::unknown`)
    pub names_unknown: bool,
    /// None: the hub's features were not read yet
    pub feeds: Option<bool>,
    pub max_feed_history: Option<u32>,
    pub why: Option<String>,
}

impl HubSupport {
    /// The hub as mentions name it.
    #[nolog]
    pub fn name(&self) -> HubName {
        HubName { hub_id: self.hub_id.clone().unwrap_or_default(), slug: self.short_name.clone(), former: self.former.clone(), unknown: self.names_unknown }
    }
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
    /// this agent's own three choices (K55; None when `mode` is Off)
    pub choices: Option<Choices>,
    /// the org's value for the feed (K55 org level)
    pub org_references_only: bool,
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
    /// a new subscription: default true (K55)
    pub wake_on_reference: Option<bool>,
    /// a new subscription: default the org's value at that moment (K55)
    pub references_only: Option<bool>,
}

/// The agent's three own choices for one feed, as stored (K55; interface 8.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Choices {
    pub wake: bool,
    pub wake_on_reference: bool,
    pub references_only: bool,
}

impl Choices {
    /// The effective references_only under the org's value.
    #[nolog]
    pub fn references_only_under(&self, org_value: bool) -> bool {
        self.references_only || org_value
    }
}

#[derive(Clone, Debug)]
pub struct Subscribed {
    pub page: ReadPage,
    /// = `choices.wake`, kept
    pub wake: bool,
    pub was: Mode,
    pub org_subscribed_now: bool,
    /// stored now (the agent's own values)
    pub choices: Choices,
    /// None: it was not subscribed
    pub was_choices: Option<Choices>,
    /// the org's value now
    pub org_references_only: bool,
}

impl Subscribed {
    /// references_only in effect: the agent's own or the org's.
    #[nolog]
    pub fn effective_references_only(&self) -> bool {
        self.choices.references_only_under(self.org_references_only)
    }

    /// References only because of the org's setting: the org's value on, the agent's own off.
    #[nolog]
    pub fn clamped(&self) -> bool {
        self.org_references_only && !self.choices.references_only
    }
}

/// What the org's switch for a feed did (K55 org level; interface 8.5).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OrgReferencesOnly {
    pub was: bool,
    pub now: bool,
    /// the live subscribed agents whose own references_only is off (theirs is the delivery that changes); empty when
    /// `was == now`
    pub affected: Vec<i64>,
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
    hub_names::mention(&crate::net::feeds::org_hubs(e, org), &f.hub_id, &f.slug)
}

/// What resolving a slug found on one hub (`locate` without a hub part).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Found {
    Yes,
    No,
    /// the hub could not be asked: why
    Failed(String),
}

/// `locate`'s choice of hub (interface section 2; K18; design 6.1), given what the org's hubs support (`hubs`) and,
/// without a hub part and without `create`, what resolving the slug found on each feeds hub (`found`, by hub row).
/// `label` names a hub in a refusal. Never a guess.
#[nolog]
pub(crate) fn choose(sup: &[HubSupport], label: &dyn Fn(&str) -> String, part: Option<&str>, slug: &str, create: bool, found: &[(String, Found)]) -> Result<FeedRef> {
    if sup.is_empty() {
        crate::refuse!(Unprocessable, "no mail hub is connected for this organization (its org mailbox is closed, or no hub is enabled)");
    }
    let all: Vec<HubName> = sup.iter().map(HubSupport::name).collect();
    let refer = |h: &HubSupport| hub_names::mention(&all, h.hub_id.as_deref().unwrap_or_default(), slug);
    let feed_of = |h: &HubSupport| FeedRef { hub: h.hub.clone(), hub_id: h.hub_id.clone().unwrap_or_default(), slug: slug.to_string() };
    let labels = |hs: &[&HubSupport]| hs.iter().map(|h| label(&h.hub)).collect::<Vec<_>>().join(", ");
    let picked = distinct(sup, &|h: &HubSupport| match part {
        Some(p) => HubPart::parse(p).is_some_and(|p| h.name().fits(p)),
        None => usable(h),
    });
    if let Some(part) = part {
        // a hub whose names were never known may be the one that is meant (K18 `unsure`): refused, and named
        let unknown = hub_names::unknown(&all);
        if matches!(HubPart::parse(part), Some(HubPart::Name(_))) && picked.len() < 2 && !unknown.is_empty() {
            let which: Vec<&HubSupport> = unknown.iter().map(|&i| &sup[i]).collect();
            let exact = picked.first().map(|h| format!(" For the feed on {}, write {}.", label(&h.hub), refer(h))).unwrap_or_default();
            crate::refuse!(
                Unprocessable,
                "@feed:{part}/{slug} may be on {}, whose short name isn't known because it hasn't answered yet, so nothing was done.{exact}",
                labels(&which)
            );
        }
        return match picked.as_slice() {
            [] => crate::refuse!(NotFound, "@feed:{part}/{slug} is not on a hub you're connected to"),
            [h] if usable(h) => Ok(feed_of(h)),
            [h] => crate::refuse!(Unprocessable, "@feed:{part}/{slug} cannot be used: {}", unable(h, label)),
            many => crate::refuse!(Unprocessable, "@feed:{part}/{slug} matches more than one of your hubs ({}): write {}", labels(many), many.iter().map(|h| refer(h)).collect::<Vec<_>>().join(" or ")),
        };
    }
    if picked.is_empty() {
        let mut seen = std::collections::BTreeSet::new();
        let why: Vec<String> = sup.iter().filter(|h| seen.insert(h.hub.clone())).map(|h| unable(h, label)).collect();
        crate::refuse!(Unprocessable, "none of your mail hubs has feeds: {}", why.join("; "));
    }
    if create {
        return match picked.as_slice() {
            [h] => Ok(feed_of(h)),
            many => crate::refuse!(
                Unprocessable,
                "a new feed needs its hub named, because Orgtree never picks the hub of a new feed: write {}",
                many.iter().map(|h| refer(h)).collect::<Vec<_>>().join(" or ")
            ),
        };
    }
    let mut yes: Vec<&HubSupport> = Vec::new();
    let mut failed: Vec<String> = Vec::new();
    for h in &picked {
        match found.iter().find(|(r, _)| *r == h.hub).map(|(_, f)| f) {
            Some(Found::Yes) => yes.push(h),
            Some(Found::No) => {}
            Some(Found::Failed(w)) => failed.push(format!("{} ({w})", label(&h.hub))),
            None => failed.push(format!("{} (not asked)", label(&h.hub))),
        }
    }
    match (yes.as_slice(), failed.is_empty()) {
        ([h], true) => Ok(feed_of(h)),
        ([], true) => crate::refuse!(NotFound, "no feed #{slug} on {}", labels(&picked)),
        ([], false) => crate::refuse!(Unprocessable, "no feed #{slug} found; {} could not be asked, so try again later", failed.join(", ")),
        ([h], false) => crate::refuse!(
            Unprocessable,
            "#{slug} is on {} ({}), but {} could not be asked and may have one too; write {} to use that one",
            label(&h.hub),
            refer(h),
            failed.join(", "),
            refer(h)
        ),
        (many, _) => crate::refuse!(
            Unprocessable,
            "#{slug} is on more than one of your hubs: {}; write one of them",
            many.iter().map(|h| refer(h)).collect::<Vec<_>>().join(", ")
        ),
    }
}

/// A hub that can carry feed calls now: connected (no reason given against it), `feeds` listed, its own id read.
#[nolog]
fn usable(h: &HubSupport) -> bool {
    h.why.is_none() && h.feeds == Some(true) && h.hub_id.is_some()
}

/// Why a hub can't carry feed calls, in a refusal's words.
#[nolog]
fn unable(h: &HubSupport, label: &dyn Fn(&str) -> String) -> String {
    match (&h.why, h.feeds, &h.hub_id) {
        (Some(w), _, _) => format!("{}: {w}", label(&h.hub)),
        (None, Some(false), _) => format!("{}: no feeds (feeds need Mail hub 2.11.0 or later)", label(&h.hub)),
        (None, Some(true), None) => format!("{}: it did not report its id", label(&h.hub)),
        (None, Some(true), Some(_)) => format!("{}: usable", label(&h.hub)),
        (None, None, _) => format!("{}: its features could not be read", label(&h.hub)),
    }
}

/// The hubs `pick` takes, one row per hub (one hub under two saved addresses is one hub): the first row, or the
/// first usable one.
#[nolog]
fn distinct<'a>(sup: &'a [HubSupport], pick: &dyn Fn(&HubSupport) -> bool) -> Vec<&'a HubSupport> {
    let mut out: Vec<&'a HubSupport> = Vec::new();
    for h in sup.iter().filter(|h| pick(h)) {
        let key = h.hub_id.as_deref().map(hub_key);
        match out.iter().position(|o| key.is_some() && o.hub_id.as_deref().map(hub_key) == key) {
            Some(i) if !usable(out[i]) && usable(h) => out[i] = h,
            Some(_) => {}
            None => out.push(h),
        }
    }
    out
}

/// The feeds hubs `locate` resolves a bare slug on: one row per hub.
#[nolog]
pub(crate) fn feeds_hubs(sup: &[HubSupport]) -> Vec<&HubSupport> {
    distinct(sup, &usable)
}

/// Which of the org's hubs a feed is on (section 2 of the interface): `choose`, after resolving a bare slug on each
/// feeds hub. Creates nothing anywhere.
#[logged]
pub async fn locate(e: &Arc<Engine>, org: i64, hub: Option<&str>, slug: &str, create: bool) -> Result<FeedRef> {
    if !valid_slug(slug) {
        crate::refuse!(BadRequest, "{SLUG_RULE}");
    }
    let sup = crate::net::feeds::supports_all(e, org).await;
    let mut found = Vec::new();
    if hub.is_none() && !create {
        for h in feeds_hubs(&sup) {
            let f = match crate::net::feeds::hub(e, org, &h.hub).await {
                Ok(at) => match crate::net::feeds::resolve(e, org, &at, slug).await {
                    Ok(Some(_)) => Found::Yes,
                    Ok(None) => Found::No,
                    Err(err) => Found::Failed(crate::util::gist(&err.to_string(), 200)),
                },
                Err(err) => Found::Failed(crate::util::gist(&err.to_string(), 200)),
            };
            found.push((h.hub.clone(), f));
        }
    }
    choose(&sup, &|h| crate::net::feeds::label(e, org, h), hub, slug, create, &found)
}

/// What each of the org's enabled hubs says of feeds, read from its `/healthz` when due.
#[logged]
pub async fn hubs(e: &Arc<Engine>, org: i64) -> Result<Vec<HubSupport>> {
    Ok(crate::net::feeds::supports(e, org).await)
}

#[logged]
pub async fn list(e: &Arc<Engine>, org: i64, agent_id: i64, a: ListArgs) -> Result<FeedList> {
    let has = right_ending(e, org, agent_id).await?;
    if has.is_none() {
        // an agent with feed threads and no mailbox right sees those feeds, from the store; no hub is asked
        let own = if gates(e, &**e.db.get().await?, org).await?.is_some() { super::hub_feed_threads::feeds_of(&**e.db.get().await?, org, agent_id).await? } else { Vec::new() };
        if own.is_empty() {
            decide(None, Need::Inspect)?;
        }
        if a.q.is_some() {
            return Err(refusal(Need::Inspect, Some(Right::Thread), "searching the hubs' feeds needs the org mailbox or a weak link to it; list without q shows the feeds you have a feed thread with"));
        }
        return own_list(e, org, agent_id, own).await;
    }
    let (rows, next, hubs) = list_page(e, org, a.q.as_deref(), a.mine, a.limit, a.cursor.as_deref()).await?;
    let mut items = Vec::with_capacity(rows.len());
    let c = e.db.get().await?;
    for (f, wf) in rows {
        items.push(item(&**c, org, agent_id, f, wf.name, wf.name_by, wf.name_at).await?);
    }
    Ok(FeedList { items, next, hubs })
}

/// The feeds an agent has a feed thread with, as `list` shows them, from the store alone.
#[logged]
async fn own_list(e: &Arc<Engine>, org: i64, agent_id: i64, own: Vec<FeedRef>) -> Result<FeedList> {
    let c = e.db.get().await?;
    let mut items = Vec::with_capacity(own.len());
    for f in own {
        let r = c.query_one("SELECT name, name_by, name_at FROM ot.hub_feeds WHERE org_id = $1 AND hub = $2 AND slug = $3", &[&org, &f.hub, &f.slug]).await?;
        items.push(item(&**c, org, agent_id, f, r.get(0), r.get(1), r.get(2)).await?);
    }
    Ok(FeedList { items, next: None, hubs: Vec::new() })
}

/// One feed of an agent's list: its own mode, choices and unread number.
#[logged]
async fn item<C: tokio_postgres::GenericClient + Sync>(
    c: &C,
    org: i64,
    agent_id: i64,
    f: FeedRef,
    name: Option<String>,
    name_by: Option<String>,
    name_at: Option<DateTime<Utc>>,
) -> Result<FeedItem> {
    let known = c
        .query_opt(
            "SELECT f.id, coalesce(f.head, 0), f.picture_meta, s.wake, s.wake_on_reference, s.references_only, f.org_references_only
               FROM ot.hub_feeds f
               LEFT JOIN ot.hub_feed_agent_subs s ON s.feed_id = f.id AND s.agent_id = $4 AND s.ended_at IS NULL
              WHERE f.org_id = $1 AND f.hub = $2 AND f.slug = $3",
            &[&org, &f.hub, &f.slug, &agent_id],
        )
        .await?;
    let (mode, unread, picture, choices, org_references_only) = match known {
        Some(r) => {
            let choices = r.get::<_, Option<bool>>(3).map(|wake| Choices { wake, wake_on_reference: r.get(4), references_only: r.get(5) });
            let mode = match choices.map(|c| c.wake) {
                Some(true) => Mode::Wakeful,
                Some(false) => Mode::Passive,
                None => Mode::Off,
            };
            let picture = r.get::<_, Option<serde_json::Value>>(2).and_then(|v| serde_json::from_value::<PictureMeta>(v).ok());
            (mode, pages::unread_total(c, r.get(0), agent_id, r.get(1)).await?, picture, choices, r.get(6))
        }
        None => (Mode::Off, Unread::Unavailable("not counted until the feed is read".into()), None, None, false),
    };
    Ok(FeedItem { feed: f, name, name_by, name_at, picture, mode, unread, choices, org_references_only })
}

/// One page of the hubs' `list` across the org's feeds hubs, one hub at a time in the hubs' order, with one
/// engine-made cursor (K21: `m1.<hub index>.<the hub's cursor>`). Returns the feeds with their references, the next
/// cursor and what the hubs support.
#[logged]
pub(crate) async fn list_page(
    e: &Arc<Engine>,
    org: i64,
    q: Option<&str>,
    mine: bool,
    limit: Option<u32>,
    cursor: Option<&str>,
) -> Result<(Vec<(FeedRef, crate::net::feeds::WFeed)>, Option<String>, Vec<HubSupport>)> {
    let sup = crate::net::feeds::supports(e, org).await;
    let hubs: Vec<HubSupport> = feeds_hubs(&sup).into_iter().cloned().collect();
    let (mut at, mut hub_cursor) = match cursor {
        None => (0usize, None),
        Some(c) => {
            let mut parts = c.splitn(3, '.');
            match (parts.next(), parts.next().and_then(|i| i.parse::<usize>().ok()), parts.next()) {
                (Some("m1"), Some(i), Some(rest)) => (i, Some(rest.to_string()).filter(|r| !r.is_empty())),
                _ => crate::refuse!(BadRequest, "this cursor is not one of a feed list's"),
            }
        }
    };
    while at < hubs.len() {
        let hs = &hubs[at];
        let h = crate::net::feeds::hub(e, org, &hs.hub).await?;
        let query = crate::net::feeds::list_query(h.sel(), q, mine, limit, hub_cursor.as_deref());
        let v = match crate::net::feeds::call(e, org, h.get(crate::net::feeds::http(), "/api/feeds", &query)).await? {
            crate::net::feeds::Answer::Ok(v) => v,
            crate::net::feeds::Answer::Refused(err) => return Err(crate::net::feeds::refusal(&crate::net::feeds::label(e, org, &hs.hub), &err)),
        };
        let (feeds, lost) = crate::net::feeds::parse_list(&v);
        // left out, counted and logged with the hub; the page still goes out (lead meea0a9c08b6c)
        if !lost.is_empty() {
            tracing::warn!(org, hub = %hs.hub, count = lost.len(), ids = ?lost.iter().map(|u| u.id.as_deref()).collect::<Vec<_>>(), "feeds: a feed list held {} rows that could not be read; they were left out", lost.len());
        }
        let rows: Vec<(FeedRef, crate::net::feeds::WFeed)> =
            feeds.into_iter().map(|wf| (FeedRef { hub: hs.hub.clone(), hub_id: h.hub_id.clone(), slug: wf.id.clone() }, wf)).collect();
        let next = v["next"].as_str().filter(|s| !s.is_empty()).map(str::to_string);
        let cursor_out = match &next {
            Some(n) => Some(format!("m1.{at}.{n}")),
            None if at + 1 < hubs.len() => Some(format!("m1.{}.", at + 1)),
            None => None,
        };
        if rows.is_empty() && next.is_none() {
            at += 1;
            hub_cursor = None;
            continue;
        }
        return Ok((rows, cursor_out, sup));
    }
    Ok((Vec::new(), None, sup))
}

#[logged]
pub async fn read(e: &Arc<Engine>, org: i64, agent_id: i64, f: &FeedRef, a: ReadArgs) -> Result<ReadPage> {
    require_on(e, org, agent_id, f, Need::Inspect).await?;
    let o = open(e, org, f).await?;
    let limit = limit_of(a.limit, o.cap, false)?;
    let before = match &a.cursor {
        Some(c) => Some(cursor_in(c, o.feed, agent_id, o.gen)?),
        None => None,
    };
    let ask = pages::Ask { before, unread_only: a.unread_only, limit, ours: a.ours, incoming: false };
    agent_page(e, org, agent_id, &o, f, &ask).await
}

/// A feed opened for a call: its hub, its row in the store (made or refreshed from `resolve`), its head, its view
/// generation and the hub's cap.
pub(crate) struct Opened {
    pub h: crate::net::feeds::Hub,
    pub feed: i64,
    pub head: i64,
    pub gen: i64,
    pub cap: u32,
}

/// Open a feed on its hub: the hub must be the one the reference names; resolve gives the head and the name, kept
/// on the feed's row (made on first use). Creates nothing on the hub.
#[logged]
pub(crate) async fn open(e: &Arc<Engine>, org: i64, f: &FeedRef) -> Result<Opened> {
    let h = crate::net::feeds::hub(e, org, &f.hub).await?;
    if hub_key(&h.hub_id) != hub_key(&f.hub_id) {
        crate::refuse!(Conflict, "{} now reports another hub id than this feed's mention names; look the feed up again", crate::net::feeds::label(e, org, &f.hub));
    }
    let Some(hd) = crate::net::feeds::resolve(e, org, &h, &f.slug).await? else {
        crate::refuse!(NotFound, "no feed #{} on {}", f.slug, crate::net::feeds::label(e, org, &f.hub));
    };
    let c = e.db.get().await?;
    let row = c
        .query_one(
            "INSERT INTO ot.hub_feeds (org_id, hub, hub_id, slug, name, name_by, name_at, head) VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
             ON CONFLICT (org_id, hub, slug) DO UPDATE
                SET hub_id = EXCLUDED.hub_id, name = EXCLUDED.name, name_by = EXCLUDED.name_by, name_at = EXCLUDED.name_at,
                    head = greatest(coalesce(ot.hub_feeds.head, 0), EXCLUDED.head)
             RETURNING id, scope_gen",
            &[&org, &f.hub, &h.hub_id, &f.slug, &hd.feed.name, &hd.feed.name_by, &hd.feed.name_at, &(hd.head as i64)],
        )
        .await?;
    drop(c);
    crate::util::boxed(|| picture_owed(e, org, f, &hd)).await;
    let cap = crate::net::feeds::cap(e, org, &f.hub).unwrap_or(DEFAULT_CAP);
    Ok(Opened { h, feed: row.get(0), head: hd.head as i64, gen: row.get(1), cap })
}

/// The hub's cap on posts per read when it reports none (A8: initially 256).
pub const DEFAULT_CAP: u32 = 256;

/// A page size: 1 to the hub's cap (0 too where `zero`: a subscription with no posts), 32 or the cap when lower
/// if not given (A8).
#[nolog]
pub(crate) fn limit_of(limit: Option<u32>, cap: u32, zero: bool) -> Result<i64> {
    match limit {
        None => Ok(i64::from(32.min(cap))),
        Some(0) if zero => Ok(0),
        Some(n) if n >= 1 && n <= cap => Ok(i64::from(n)),
        Some(n) => crate::refuse!(BadRequest, "limit {n} is outside 1 to {cap}, this hub's most posts per read"),
    }
}

/// Orgtree's own read cursor: opaque to the agent, bound to the feed, the agent and the org's view of the feed.
#[nolog]
pub(crate) fn cursor_out(feed: i64, agent: i64, gen: i64, before: i64) -> String {
    format!("c1.{feed}.{agent}.{gen}.{before}")
}

/// The boundary a cursor holds, if it is one of this agent's on this feed and the view it was made in still holds.
#[nolog]
pub(crate) fn cursor_in(c: &str, feed: i64, agent: i64, gen: i64) -> Result<i64> {
    let parts: Vec<&str> = c.split('.').collect();
    let num = |i: usize| parts.get(i).and_then(|p| p.parse::<i64>().ok());
    match (parts.first(), num(1), num(2), num(3), num(4)) {
        (Some(&"c1"), Some(fd), Some(ag), Some(g), Some(b)) if parts.len() == 5 && fd == feed && ag == agent => {
            if g != gen {
                crate::refuse!(Conflict, "the feed's view changed since this cursor was made; read again without a cursor");
            }
            Ok(b)
        }
        _ => crate::refuse!(BadRequest, "this cursor is not one of your reads of this feed"),
    }
}

/// One agent's page: the store filled (fresh from the hub's newest page when reading from the newest while the org
/// is not subscribed), selected from the agent's own marks; exactly the returned posts marked read for that agent,
/// and the feed inspected (P-6).
#[logged]
pub(crate) async fn agent_page(e: &Arc<Engine>, org: i64, agent_id: i64, o: &Opened, f: &FeedRef, ask: &pages::Ask) -> Result<ReadPage> {
    let org_on = e
        .db
        .get()
        .await?
        .query_opt("SELECT 1 FROM ot.hub_feed_org_subs WHERE feed_id = $1 AND state = 'on'", &[&o.feed])
        .await?
        .is_some();
    let cover = if ask.limit == 0 {
        pages::Cover { lo: o.head + 1, bottom: false, more: None }
    } else {
        pages::fill(e, org, &o.h, o.feed, &f.slug, o.head, 1, o.cap, !org_on && ask.before.is_none()).await?
    };
    let sel = if ask.limit == 0 {
        pages::Selected { posts: Vec::new(), more: 0, more_unread: Unread::Exact(0), newer: None, newer_unread: None, before: None, unread_at: None }
    } else {
        pages::select(&**e.db.get().await?, o.feed, agent_id, ask, &cover).await?
    };
    {
        let mut c = e.db.get().await?;
        let tx = c.transaction().await?;
        let seqs: Vec<i64> = sel.posts.iter().map(|p| p.seq as i64).collect();
        // the feed's row before the marks' lock, as `send` and `rehome` take them
        tx.execute("UPDATE ot.hub_feeds SET inspected_at = now() WHERE id = $1", &[&o.feed]).await?;
        mark_seqs(&tx, o.feed, agent_id, &seqs).await?;
        tx.commit().await?;
    }
    changed(e, org);
    let (unread_cursor, unread_cursor_why) = match (&sel.more_unread, ask.unread_only) {
        (_, true) => (None, None),
        (Unread::Unavailable(why), false) => (None, Some(why.clone())),
        (Unread::Exact(n), false) if *n > 0 => (sel.unread_at.map(|b| cursor_out(o.feed, agent_id, o.gen, b)), None),
        _ => (None, None),
    };
    Ok(ReadPage {
        before_cursor: sel.before.map(|b| cursor_out(o.feed, agent_id, o.gen, b)),
        posts: sel.posts,
        more: sel.more,
        more_unread: sel.more_unread,
        newer: sel.newer,
        newer_unread: sel.newer_unread,
        unread_cursor,
        unread_cursor_why,
        max_feed_history: o.cap,
    })
}

#[logged]
pub async fn cursor_before(e: &Arc<Engine>, org: i64, agent_id: i64, f: &FeedRef, seq: u64) -> Result<String> {
    require_on(e, org, agent_id, f, Need::Inspect).await?;
    let Some(feed) = known(e, org, f).await? else {
        crate::refuse!(NotFound, "the org has not read #{} yet; read it without a cursor", f.slug);
    };
    let gen: i64 = e.db.get().await?.query_one("SELECT scope_gen FROM ot.hub_feeds WHERE id = $1", &[&feed]).await?.get(0);
    Ok(cursor_out(feed, agent_id, gen, seq as i64))
}

/// The desktop's (and the user tools') look at a feed: marks nothing for any agent, never moves inspected_at, and
/// stores nothing for a feed the org doesn't use (read straight from the hub then; cursor `h.<the hub's>`).
#[logged]
pub async fn view(e: &Arc<Engine>, org: i64, f: &FeedRef, cursor: Option<String>, limit: Option<u32>) -> Result<ViewPage> {
    let h = hub_for(e, org, f).await?;
    let Some(hd) = crate::net::feeds::resolve(e, org, &h, &f.slug).await? else {
        crate::refuse!(NotFound, "no feed #{} on {}", f.slug, crate::net::feeds::label(e, org, &f.hub));
    };
    let cap = crate::net::feeds::cap(e, org, &f.hub).unwrap_or(DEFAULT_CAP);
    let limit = limit_of(limit, cap, false)?;
    let Some(feed) = known(e, org, f).await? else {
        let hub_cursor = match cursor.as_deref() {
            None => None,
            Some(c) => match c.strip_prefix("h.") {
                Some(rest) => Some(rest.to_string()),
                None => crate::refuse!(BadRequest, "this cursor is not one of this view's"),
            },
        };
        let ask = crate::net::feeds::read_body(h.sel(), &f.slug, hub_cursor.as_deref(), false, Some(limit as u32));
        let key = format!("ot-{}", uuid::Uuid::new_v4().simple());
        let v = answered(e, org, f, crate::net::feeds::call(e, org, h.post(crate::net::feeds::http(), "/api/feeds/read", &ask, Some(&key))).await?)?;
        let page = crate::net::feeds::parse_page(&v).ok_or_else(|| anyhow::anyhow!("feeds: a read page of {} could not be read", f.slug))?;
        if !page.unreadable.is_empty() {
            crate::net::feeds::log_unreadable(&f.hub, &f.slug, "view page", &page.unreadable);
        }
        return Ok(ViewPage {
            posts: page.posts.iter().map(|p| post_from(p, p.from == h.address())).collect(),
            more: page.more,
            newer: page.newer,
            before_cursor: page.before_cursor.map(|c| format!("h.{c}")),
        });
    };
    crate::util::boxed(|| picture_owed(e, org, f, &hd)).await;
    let c = e.db.get().await?;
    let gen: i64 = c.query_one("SELECT scope_gen FROM ot.hub_feeds WHERE id = $1", &[&feed]).await?.get(0);
    let before = match &cursor {
        Some(cur) => Some(cursor_in(cur, feed, 0, gen)?),
        None => None,
    };
    let org_on = c.query_opt("SELECT 1 FROM ot.hub_feed_org_subs WHERE feed_id = $1 AND state = 'on'", &[&feed]).await?.is_some();
    drop(c);
    let cover = pages::fill(e, org, &h, feed, &f.slug, hd.head as i64, 1, cap, !org_on && before.is_none()).await?;
    // no agent's marks: agent id 0 matches none
    let ask = pages::Ask { before, unread_only: false, limit, ours: false, incoming: false };
    let sel = pages::select(&**e.db.get().await?, feed, 0, &ask, &cover).await?;
    Ok(ViewPage {
        posts: sel.posts.into_iter().map(|p| Post { read: false, ..p }).collect(),
        more: sel.more,
        newer: sel.newer,
        before_cursor: sel.before.map(|b| cursor_out(feed, 0, gen, b)),
    })
}

/// A post as the hub gave it, before the store: `ours` from the org's address, no writer recorded, unread.
#[nolog]
pub(crate) fn post_from(p: &crate::net::feeds::WPost, ours: bool) -> Post {
    Post {
        id: p.id.clone(),
        seq: p.seq,
        from: p.from.clone(),
        author_ref: p.author_ref.clone(),
        at: p.at,
        body: p.body.clone(),
        body_bytes: p.body_bytes,
        reply_to: p.reply_to.clone(),
        files: p.files.iter().map(|f| FeedFile { id: f.id.clone(), name: f.name.clone(), bytes: f.bytes, mime: f.mime.clone(), sha256: f.sha256.clone() }).collect(),
        reactions: p.reactions.iter().map(|r| Reaction { emoji: r.emoji.clone(), count: r.count, actors: r.actors.clone() }).collect(),
        read: false,
        ours,
        agent: None,
        removed: false,
    }
}

/// For an agent already subscribed it changes only the choices given (`Subscribed::was`, `was_choices`); nothing
/// changed tells nobody. A new subscription stores `wake` (default on), `wake_on_reference` (default on) and
/// `references_only` (default the org's value at that moment); under a references-only org an agent that asks for
/// all is stored off and `clamped()`, never refused (K55, interface 8.2). `limit: Some(0)` returns no posts (the
/// desktop and the user tools, which show none and so mark none read).
#[logged]
pub async fn subscribe(e: &Arc<Engine>, org: i64, by: &crate::domain::ops::Actor, agent_id: i64, f: &FeedRef, a: SubscribeArgs) -> Result<Subscribed> {
    // the desktop and the user tools act for the named agent, with that agent's own right (K31)
    let _ = by;
    require_on(e, org, agent_id, f, Need::Subscribe).await?;
    crate::util::boxed(|| subscribe_with(e, org, agent_id, f, a, None)).await
}

/// `subscribe` once the right is known. `bind`: opening a feed thread (`hub_feed_threads::open`), whose link is
/// written in the subscription's own transaction, after its authority is checked again there under the org's row lock.
/// The link's row comes after the org subscription's row lock: its foreign key takes the feed's row, which a page's
/// transaction takes after that lock too.
#[logged]
pub(crate) async fn subscribe_with(e: &Arc<Engine>, org: i64, agent_id: i64, f: &FeedRef, a: SubscribeArgs, bind: Option<super::hub_feed_threads::Bind<'_>>) -> Result<Subscribed> {
    let o = open(e, org, f).await?;
    let limit = limit_of(a.limit, o.cap, true)?;
    let (was, choices, org_ro, joined) = {
        let mut c = e.db.get().await?;
        let tx = c.transaction().await?;
        if let Some(b) = &bind {
            b.admit(&tx, org).await?;
        }
        let cur = tx
            .query_opt(
                "SELECT id, wake, wake_on_reference, references_only FROM ot.hub_feed_agent_subs WHERE feed_id = $1 AND agent_id = $2 AND ended_at IS NULL FOR UPDATE",
                &[&o.feed, &agent_id],
            )
            .await?;
        let org_ro: bool = tx.query_one("SELECT org_references_only FROM ot.hub_feeds WHERE id = $1", &[&o.feed]).await?.get(0);
        if let Some(r) = cur {
            let id: i64 = r.get(0);
            let old = Choices { wake: r.get(1), wake_on_reference: r.get(2), references_only: r.get(3) };
            let now = Choices {
                wake: a.wake.unwrap_or(old.wake),
                wake_on_reference: a.wake_on_reference.unwrap_or(old.wake_on_reference),
                references_only: a.references_only.unwrap_or(old.references_only),
            };
            if now != old {
                tx.execute(
                    "UPDATE ot.hub_feed_agent_subs SET wake = $2, wake_on_reference = $3, references_only = $4 WHERE id = $1",
                    &[&id, &now.wake, &now.wake_on_reference, &now.references_only],
                )
                .await?;
            }
            if let Some(b) = &bind {
                b.link(&tx, org, o.feed).await?;
            }
            tx.commit().await?;
            if now != old {
                changed(e, org);
                crate::domain::hub_feed_events::choices_changed(e, org, agent_id, f, &now, org_ro).await;
            }
            let was = if old.wake { Mode::Wakeful } else { Mode::Passive };
            let wake = now.wake;
            let page = ReadPage {
                posts: Vec::new(),
                more: 0,
                more_unread: Unread::Exact(0),
                newer: None,
                newer_unread: None,
                before_cursor: None,
                unread_cursor: None,
                unread_cursor_why: None,
                max_feed_history: o.cap,
            };
            return Ok(Subscribed { page, wake, was, org_subscribed_now: false, choices: now, was_choices: Some(old), org_references_only: org_ro });
        }
        let choices = Choices {
            wake: a.wake.unwrap_or(true),
            wake_on_reference: a.wake_on_reference.unwrap_or(true),
            references_only: a.references_only.unwrap_or(org_ro),
        };
        // the starting point: a fresh H from resolve, even while the org already is subscribed (A4 "Orgtree"), or
        // the store's head when a delivery page committed above it meanwhile: under the org subscription's row lock
        // (the one a page's transaction holds), so no page can be between them (design 6.2, lead m3e995b728e92)
        tx.execute("SELECT 1 FROM ot.hub_feed_org_subs WHERE feed_id = $1 FOR UPDATE", &[&o.feed]).await?;
        let stored: i64 = tx.query_one("SELECT coalesce(head, 0) FROM ot.hub_feeds WHERE id = $1", &[&o.feed]).await?.get(0);
        let start = o.head.max(stored);
        if let Some(b) = &bind {
            b.link(&tx, org, o.feed).await?;
        }
        tx.execute(
            "INSERT INTO ot.hub_feed_agent_subs (org_id, feed_id, agent_id, wake, start, wake_on_reference, references_only) VALUES ($1, $2, $3, $4, $5, $6, $7)",
            &[&org, &o.feed, &agent_id, &choices.wake, &start, &choices.wake_on_reference, &choices.references_only],
        )
        .await?;
        // the org's one hub subscription: joined now, or kept on while it was about to leave
        let joined = tx
            .execute("INSERT INTO ot.hub_feed_org_subs (feed_id, org_id, state) VALUES ($1, $2, 'joining') ON CONFLICT (feed_id) DO NOTHING", &[&o.feed, &org])
            .await?
            == 1;
        if !joined {
            tx.execute("UPDATE ot.hub_feed_org_subs SET state = 'on', key = NULL, changed_at = now() WHERE feed_id = $1 AND state = 'leaving'", &[&o.feed]).await?;
        }
        tx.commit().await?;
        (Mode::Off, choices, org_ro, joined)
    };
    let wake = choices.wake;
    changed(e, org);
    crate::domain::hub_feed_events::subscribed(e, org, agent_id, f, &choices, org_ro).await;
    if joined {
        if let Err(err) = crate::util::boxed(|| crate::domain::hub_feed_intake::settle(e, org)).await {
            tracing::warn!(org, feed = %f.slug, error = %format!("{err:#}"), "feeds: the org's subscription waits for the next pass");
        }
    }
    // the subscribing page: the agent's own history up to its start as it is now (the org's subscription may have
    // raised it to the hub's boundary), as `read` selects it; never newer nor the shortcut
    let start: i64 = e
        .db
        .get()
        .await?
        .query_opt("SELECT start FROM ot.hub_feed_agent_subs WHERE feed_id = $1 AND agent_id = $2 AND ended_at IS NULL", &[&o.feed, &agent_id])
        .await?
        .map(|r| r.get(0))
        .unwrap_or(o.head);
    let o = Opened { head: start.max(o.head), ..o };
    // the org's copy read down to the oldest post (ticket feeds-an-agent-s-unread-count-of-a-subscribed-fe, lead
    // m1d7ceb168a73), so the agent's unread number is known at once and the delivery's claims keep it so. A page
    // (`limit` above 0) already reads that far (`agent_page`'s fill); without one it is done here, best-effort: a
    // failed read leaves the number unknown until a read, and the subscription stands. Covered already: no request.
    if limit == 0 {
        if let Err(err) = crate::util::boxed(|| pages::fill(e, org, &o.h, o.feed, &f.slug, o.head, 1, o.cap, false)).await {
            tracing::warn!(org, feed = %f.slug, error = %format!("{err:#}"), "feeds: the feed's history was not read at subscribe; its unread number waits for a read");
        }
    }
    let ask = pages::Ask { before: Some(o.head + 1), unread_only: a.unread_only.unwrap_or(true), limit, ours: false, incoming: false };
    let mut page = crate::util::boxed(|| agent_page(e, org, agent_id, &o, f, &ask)).await?;
    page.newer = None;
    page.newer_unread = None;
    page.unread_cursor = None;
    page.unread_cursor_why = None;
    Ok(Subscribed { page, wake, was, org_subscribed_now: joined, choices, was_choices: None, org_references_only: org_ro })
}

#[logged]
pub async fn unsubscribe(e: &Arc<Engine>, org: i64, by: &crate::domain::ops::Actor, agent_id: i64, f: &FeedRef) -> Result<Unsubscribed> {
    // leaving needs no right: an agent may always stop receiving. Who left it is the event's `why` (lead
    // mf5a25ff78796): `agent` for the agent's own tool, `user` for the user tools and the desktop route
    let why = match by {
        crate::domain::ops::Actor::User => "user",
        _ => "agent",
    };
    let (was, leaving, x) = {
        let mut c = e.db.get().await?;
        let tx = c.transaction().await?;
        let Some(feed) = tx.query_opt("SELECT id FROM ot.hub_feeds WHERE org_id = $1 AND hub = $2 AND slug = $3", &[&org, &f.hub, &f.slug]).await?.map(|r| r.get::<_, i64>(0)) else {
            return Ok(Unsubscribed { was: Mode::Off, org_unsubscribed_now: false });
        };
        let ended = tx
            .query_opt(
                "UPDATE ot.hub_feed_agent_subs SET ended_at = now(), ended_why = 'unsubscribed' WHERE feed_id = $1 AND agent_id = $2 AND ended_at IS NULL RETURNING wake",
                &[&feed, &agent_id],
            )
            .await?;
        let Some(r) = ended else {
            return Ok(Unsubscribed { was: Mode::Off, org_unsubscribed_now: false });
        };
        let was = if r.get::<_, bool>(0) { Mode::Wakeful } else { Mode::Passive };
        // the last departure ends the org's subscription (a joining one with nobody left is forgotten by settle)
        let leaving = tx
            .execute(
                "UPDATE ot.hub_feed_org_subs o SET state = 'leaving', changed_at = now() WHERE o.feed_id = $1 AND o.state = 'on'
                   AND NOT EXISTS (SELECT 1 FROM ot.hub_feed_agent_subs s WHERE s.feed_id = o.feed_id AND s.ended_at IS NULL)",
                &[&feed],
            )
            .await?
            == 1;
        // K54: what still waits goes with the subscription: this agent's, or the whole feed's when the org leaves
        let mut targets = vec![crate::domain::hub_feed_digests::Target { feed: Some(feed), agent: if leaving { None } else { Some(agent_id) } }];
        if !leaving {
            targets.extend(mailbox_left(&*tx, org, &[feed]).await?);
        }
        let told = crate::domain::hub_feed_digests::forget(&*tx, org, &targets).await?;
        tx.commit().await?;
        (was, leaving, Ending { ended: vec![(agent_id, f.clone())], forgot: targets, told, leaving })
    };
    // the change, the mailboxes, the event, the second sweep and the org's hub unsubscribe (`after_ending`)
    after_ending(e, org, x, Some(why)).await;
    Ok(Unsubscribed { was, org_unsubscribed_now: leaving })
}

/// `agent_id` None: the desktop or the user tools (K31), reading for the org as `picture` and `body` do.
#[logged]
pub async fn subscribers(e: &Arc<Engine>, org: i64, agent_id: Option<i64>, f: &FeedRef, cursor: Option<String>, limit: Option<u32>) -> Result<SubscribersPage> {
    if let Some(a) = agent_id {
        require_on(e, org, a, f, Need::Inspect).await?;
    }
    let h = hub_for(e, org, f).await?;
    let q = crate::net::feeds::subscribers_query(h.sel(), &f.slug, limit, cursor.as_deref());
    let v = answered(e, org, f, crate::net::feeds::call(e, org, h.get(crate::net::feeds::http(), "/api/feeds/subscribers", &q)).await?)?;
    let text = |x: &serde_json::Value| x.as_str().filter(|s| !s.is_empty()).map(str::to_string);
    let (read, lost) = crate::net::feeds::parse_subscribers(&v);
    if !lost.is_empty() {
        tracing::warn!(org, hub = %f.hub, feed = %f.slug, count = lost.len(), "feeds: a subscriber list held {} rows without a sender; they were left out", lost.len());
    }
    let items: Vec<Subscriber> = read.into_iter().map(|(from, author_ref)| Subscriber { from, author_ref }).collect();
    let count = crate::net::feeds::dec(&v["count"]).unwrap_or(items.len() as u64);
    Ok(SubscribersPage { items, count, next: text(&v["next"]) })
}

/// The first 200 characters of each visible stored post among `ids` (a reply's quote in the Feeds tab).
#[logged]
pub async fn quotes(e: &Arc<Engine>, org: i64, f: &FeedRef, ids: &[String]) -> Result<std::collections::HashMap<String, String>> {
    let Some(feed) = known(e, org, f).await? else {
        return Ok(Default::default());
    };
    if ids.is_empty() {
        return Ok(Default::default());
    }
    Ok(e.db
        .get()
        .await?
        .query("SELECT post_id, left(body, 200) FROM ot.hub_feed_posts WHERE feed_id = $1 AND post_id = ANY($2) AND NOT hidden AND removed_at IS NULL", &[&feed, &ids])
        .await?
        .iter()
        .map(|r| (r.get(0), r.get(1)))
        .collect())
}

/// This agent's subscription to the feed now.
#[logged]
pub async fn mode_of(e: &Arc<Engine>, org: i64, agent_id: i64, f: &FeedRef) -> Result<Mode> {
    let Some(feed) = known(e, org, f).await? else {
        return Ok(Mode::Off);
    };
    let w: Option<bool> = e
        .db
        .get()
        .await?
        .query_opt("SELECT wake FROM ot.hub_feed_agent_subs WHERE feed_id = $1 AND agent_id = $2 AND ended_at IS NULL", &[&feed, &agent_id])
        .await?
        .map(|r| r.get(0));
    Ok(match w {
        Some(true) => Mode::Wakeful,
        Some(false) => Mode::Passive,
        None => Mode::Off,
    })
}

/// Whether the org holds (or is taking) its hub subscription to the feed.
#[logged]
pub async fn org_subscribed(e: &Arc<Engine>, org: i64, f: &FeedRef) -> Result<bool> {
    let Some(feed) = known(e, org, f).await? else {
        return Ok(false);
    };
    Ok(e.db
        .get()
        .await?
        .query_opt("SELECT 1 FROM ot.hub_feed_org_subs WHERE feed_id = $1 AND state IN ('joining', 'on')", &[&feed])
        .await?
        .is_some())
}

/// The org's feed rows changed (`org_inbox.feeds`, interface 5.1): the desktop's group is sent again.
#[nolog]
pub(crate) fn changed(e: &Engine, org: i64) {
    crate::changes::notify_id(e, org, vec![crate::changes::Change::OrgInbox]);
}

/// The hub for a call on a feed the org names: connected, with feeds, and the hub the reference names.
#[logged]
pub(crate) async fn hub_for(e: &Arc<Engine>, org: i64, f: &FeedRef) -> Result<crate::net::feeds::Hub> {
    let h = crate::net::feeds::hub(e, org, &f.hub).await?;
    if hub_key(&h.hub_id) != hub_key(&f.hub_id) {
        crate::refuse!(Conflict, "{} now reports another hub id than this feed's mention names; look the feed up again", crate::net::feeds::label(e, org, &f.hub));
    }
    Ok(h)
}

/// A hub's answer, or its refusal in the words the tool shows.
#[nolog]
fn answered(e: &Engine, org: i64, f: &FeedRef, a: crate::net::feeds::Answer) -> Result<serde_json::Value> {
    match a {
        crate::net::feeds::Answer::Ok(v) => Ok(v),
        crate::net::feeds::Answer::Refused(err) => Err(crate::net::feeds::refusal(&crate::net::feeds::label(e, org, &f.hub), &err)),
    }
}

/// The feed's row id in this org, if the org knows the feed.
#[logged]
async fn known(e: &Engine, org: i64, f: &FeedRef) -> Result<Option<i64>> {
    Ok(e.db.get().await?.query_opt("SELECT id FROM ot.hub_feeds WHERE org_id = $1 AND hub = $2 AND slug = $3", &[&org, &f.hub, &f.slug]).await?.map(|r| r.get(0)))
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
    let (rows, next, _) = list_page(e, org, Some(q).filter(|q| !q.is_empty()), false, None, cursor.as_deref()).await?;
    let hubs = crate::net::feeds::org_hubs(e, org);
    let c = e.db.get().await?;
    let mut items = Vec::with_capacity(rows.len());
    for (f, wf) in rows {
        let picture = c
            .query_opt("SELECT picture_meta FROM ot.hub_feeds WHERE org_id = $1 AND hub = $2 AND slug = $3", &[&org, &f.hub, &f.slug])
            .await?
            .and_then(|r| r.get::<_, Option<serde_json::Value>>(0))
            .and_then(|v| serde_json::from_value::<PictureMeta>(v).ok());
        let ref_text = hub_names::mention(&hubs, &f.hub_id, &f.slug);
        items.push(SearchItem { feed: f, ref_text, name: wf.name, picture });
    }
    Ok(SearchPage { items, next })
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

/// The mentions' states for chips (at most 50, K18 forms and bare `@feed:<slug>`); in the asked order, each read as the
/// org's own text: the desktop judges the writer of someone else's before it asks. Creates,
/// subscribes and marks nothing.
#[logged]
pub async fn lookup(e: &Arc<Engine>, org: i64, refs: &[String]) -> Result<Vec<LookupItem>> {
    if refs.len() > 50 {
        crate::refuse!(BadRequest, "at most 50 mentions are looked up at once");
    }
    let sup = crate::net::feeds::supports_all(e, org).await;
    let mut out = Vec::with_capacity(refs.len());
    for r in refs {
        out.push(look(e, org, &sup, r).await?);
    }
    Ok(out)
}

/// One mention's state for its chip. Creates, subscribes and marks nothing.
#[logged]
async fn look(e: &Arc<Engine>, org: i64, sup: &[HubSupport], r: &str) -> Result<LookupItem> {
    let unavailable = |slug: &str, why: &str| LookupItem { ref_text: r.to_string(), outcome: Outcome::Unavailable(why.to_string()), feed: None, slug: slug.to_string(), name: None, picture: None };
    let (part, slug) = match parse_ref(r) {
        Ok(p) => p,
        Err(err) => return Ok(unavailable("", &err.to_string())),
    };
    let names: Vec<HubName> = sup.iter().map(HubSupport::name).collect();
    // the hub row the mention names
    let hub_row: Option<String> = match &part {
        Some(p) => match resolve_mention(&names, Some(p), Writer::Me, None, &|_| false) {
            Ok(i) => {
                let key = hub_key(&names[i].hub_id);
                sup.iter().find(|s| usable(s) && s.hub_id.as_deref().map(hub_key).as_ref() == Some(&key)).or(sup.get(i)).map(|s| s.hub.clone())
            }
            Err(m) => return Ok(unavailable(&slug, m.reason())),
        },
        None => {
            let stored: Vec<String> = e
                .db
                .get()
                .await?
                .query("SELECT hub FROM ot.hub_feeds WHERE org_id = $1 AND slug = $2 AND gone_at IS NULL", &[&org, &slug])
                .await?
                .iter()
                .map(|r| r.get(0))
                .collect();
            if stored.len() == 1 {
                Some(stored[0].clone())
            } else {
                None
            }
        }
    };
    let candidates: Vec<String> = match hub_row {
        Some(h) => vec![h],
        None => feeds_hubs(sup).into_iter().map(|s| s.hub.clone()).collect(),
    };
    let mut found: Vec<LookupItem> = Vec::new();
    let mut failed: Option<String> = None;
    for hub in &candidates {
        let hub_id = sup.iter().find(|s| s.hub == *hub).and_then(|s| s.hub_id.clone()).unwrap_or_default();
        let f = FeedRef { hub: hub.clone(), hub_id, slug: slug.clone() };
        // known to the store: answered from it
        let row = e
            .db
            .get()
            .await?
            .query_opt("SELECT name, picture_meta, gone_at IS NOT NULL FROM ot.hub_feeds WHERE org_id = $1 AND hub = $2 AND slug = $3", &[&org, hub, &slug])
            .await?;
        if let Some(row) = row {
            if row.get::<_, bool>(2) {
                return Ok(unavailable(&slug, "That feed was removed."));
            }
            let picture = row.get::<_, Option<serde_json::Value>>(1).and_then(|v| serde_json::from_value::<PictureMeta>(v).ok());
            found.push(LookupItem { ref_text: r.to_string(), outcome: Outcome::Ready, feed: Some(f), slug: slug.clone(), name: row.get(0), picture });
            continue;
        }
        let h = match crate::net::feeds::hub(e, org, hub).await {
            Ok(h) => h,
            Err(err) => {
                failed = Some(err.to_string());
                continue;
            }
        };
        let ask = crate::net::feeds::feed_query(h.sel(), &slug);
        match crate::net::feeds::call(e, org, h.get(crate::net::feeds::http(), "/api/feeds/resolve", &ask)).await {
            Ok(crate::net::feeds::Answer::Ok(v)) => {
                let name = crate::net::feeds::parse_head(&v).and_then(|hd| hd.feed.name);
                found.push(LookupItem { ref_text: r.to_string(), outcome: Outcome::Ready, feed: Some(f), slug: slug.clone(), name, picture: None });
            }
            Ok(crate::net::feeds::Answer::Refused(err)) if err.status == 404 => {}
            Ok(crate::net::feeds::Answer::Refused(err)) if err.status == 410 => return Ok(unavailable(&slug, "That feed was removed.")),
            Ok(crate::net::feeds::Answer::Refused(err)) => failed = Some(err.detail),
            Err(err) => failed = Some(err.to_string()),
        }
    }
    Ok(match (found.len(), failed) {
        (1, None) => found.remove(0),
        (1, Some(why)) if part.is_some() => {
            let _ = why;
            found.remove(0)
        }
        (0, None) => LookupItem { ref_text: r.to_string(), outcome: Outcome::Absent, feed: None, slug, name: None, picture: None },
        (0, Some(why)) => unavailable(&slug, &why),
        (1, Some(why)) => unavailable(&slug, &format!("a hub could not be asked, so the feed may be on more than one ({why})")),
        _ => unavailable(&slug, MentionError::Ambiguous.reason()),
    })
}

/// `desktop_rows` on a connection of its own (the user tools' `list` without `q`, K31).
#[logged]
pub async fn desktop_rows_of(e: &Arc<Engine>, org: i64) -> Result<serde_json::Value> {
    let hubs = crate::net::feeds::org_hubs(e, org);
    let c = e.db.get().await?;
    desktop_rows(&**c, org, &hubs).await
}

#[logged]
pub async fn send(e: &Arc<Engine>, org: i64, agent_id: i64, f: &FeedRef, mut a: SendArgs) -> Result<SendResult> {
    let by_thread = require_on(e, org, agent_id, f, Need::Write).await? == Right::Thread;
    // a feed thread is with a feed that exists: it never makes one
    a.create = a.create && !by_thread;
    if a.body.trim().is_empty() && a.files.is_empty() {
        crate::refuse!(BadRequest, "a post needs text or at least one file");
    }
    if a.files.len() > 10 {
        crate::refuse!(BadRequest, "a post carries at most 10 files");
    }
    if a.body.contains('\0') {
        crate::refuse!(BadRequest, "a post's text cannot hold a NUL character");
    }
    // a caller without its own retry key: the engine's (K43 finds an unanswered post by its content anyway)
    let op = if a.op.trim().is_empty() { format!("auto-{}", uuid::Uuid::new_v4().simple()) } else { a.op.clone() };
    let h = crate::net::feeds::hub(e, org, &f.hub).await?;
    if hub_key(&h.hub_id) != hub_key(&f.hub_id) {
        crate::refuse!(Conflict, "{} now reports another hub id than this feed's mention names; look the feed up again", crate::net::feeds::label(e, org, &f.hub));
    }
    let name: String = e.db.get().await?.query_one("SELECT name FROM ot.agents WHERE id = $1", &[&agent_id]).await?.get(0);
    let digest = content_digest(f, &a);
    // K43: the same agent's unanswered post with this content (7 days at most) is sent again under its hub key;
    // else the op, once per org: a retry of a sent one replays it, a pending one is sent again with the same hub op
    let row = {
        let c = e.db.get().await?;
        let pending = c
            .query_opt(
                "SELECT id FROM ot.hub_feed_sent WHERE org_id = $1 AND agent_id = $2 AND digest = $3 AND state = 'pending' AND hub = $4 AND slug = $5
                   AND created_at > now() - interval '7 days' ORDER BY id DESC LIMIT 1",
                &[&org, &agent_id, &digest, &f.hub, &f.slug],
            )
            .await?
            .map(|r| r.get::<_, i64>(0));
        let made = match pending {
            Some(id) => Some(id),
            None => c
                .query_opt(
                    "INSERT INTO ot.hub_feed_sent (org_id, hub, slug, agent_id, agent_name, op, state, digest, request, by_thread) VALUES ($1, $2, $3, $4, $5, $6, 'pending', $7, $8, $9)
                     ON CONFLICT (org_id, op) DO NOTHING RETURNING id",
                    &[&org, &f.hub, &f.slug, &agent_id, &name, &op, &digest, &json!({ "create": a.create, "name": a.name, "return_unread": a.return_unread }), &by_thread],
                )
                .await?
                .map(|r| r.get::<_, i64>(0)),
        };
        match made {
            Some(id) => id,
            None => {
                let r = c
                    .query_one("SELECT id, agent_id, hub, slug, state, error, digest FROM ot.hub_feed_sent WHERE org_id = $1 AND op = $2", &[&org, &op])
                    .await?;
                let (id, by, hub, slug, state, error, was): (i64, Option<i64>, String, String, String, Option<String>, Option<String>) =
                    (r.get(0), r.get(1), r.get(2), r.get(3), r.get(4), r.get(5), r.get(6));
                // another agent, feed or content under a known op, in every state: refused, nothing changed (lead
                // m3e995b728e92)
                if by != Some(agent_id) || hub != f.hub || slug != f.slug || was.as_deref() != Some(digest.as_str()) {
                    crate::refuse!(Conflict, "the op {op} was already used for another post; give this post its own op");
                }
                match state.as_str() {
                    "sent" => return replay(e, org, agent_id, id).await,
                    "failed" => crate::refuse!(Conflict, "this op failed before ({}); give a new post a new op", error.unwrap_or_default()),
                    _ => id,
                }
            }
        }
    };
    // a post sent again goes as the first call asked it: its create, name and return_unread (K43)
    let first: Option<serde_json::Value> = e.db.get().await?.query_one("SELECT request FROM ot.hub_feed_sent WHERE id = $1", &[&row]).await?.get(0);
    let a = match first {
        Some(r) => SendArgs {
            create: r["create"].as_bool().unwrap_or(a.create),
            name: r["name"].as_str().map(str::to_string),
            return_unread: r["return_unread"].as_bool().unwrap_or(a.return_unread),
            ..a
        },
        None => a,
    };
    let hub_op = format!("ot-s{row}");
    // files and a long text are staged first, each under a key of this post's own, so a retry stages nothing twice
    let label = crate::net::feeds::label(e, org, &f.hub);
    let staged = |r: anyhow::Result<Result<String, crate::net::feeds::WError>>| -> Result<Result<String, anyhow::Error>> {
        match r {
            Ok(Ok(id)) => Ok(Ok(id)),
            Ok(Err(err)) if err.status >= 500 => Err(unanswered()),
            Ok(Err(err)) => Ok(Err(crate::net::feeds::refusal(&label, &err))),
            Err(err) => {
                tracing::warn!(org, feed = %f.slug, error = %format!("{err:#}"), "feeds: staging a post's file got no answer; the post stays pending");
                Err(unanswered())
            }
        }
    };
    let mut file_ids: Vec<String> = Vec::with_capacity(a.files.len());
    for (i, p) in a.files.iter().enumerate() {
        let (size, sha) = crate::net::feeds::digest_file(p).await?;
        let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "file".into());
        let mime = mime_guess::from_path(p).first_or_octet_stream().essence_str().to_string();
        let r = crate::net::feeds::upload(e, org, &h, &f.slug, &format!("{hub_op}-f{i}"), &name, crate::net::feeds::Source::File(p.clone()), size, &sha, &mime, a.create).await;
        match staged(r)? {
            Ok(id) => file_ids.push(id),
            Err(refused) => {
                e.db.get().await?.execute("UPDATE ot.hub_feed_sent SET state = 'failed', error = $2 WHERE id = $1", &[&row, &refused.to_string()]).await?;
                return Err(refused);
            }
        }
    }
    let part = if a.body.len() > INLINE_BODY {
        use sha2::Digest as _;
        let bytes = a.body.as_bytes().to_vec();
        let sha = hex::encode(sha2::Sha256::digest(&bytes));
        let size = bytes.len() as u64;
        let r = crate::net::feeds::upload(e, org, &h, &f.slug, &format!("{hub_op}-b"), "message.txt", crate::net::feeds::Source::Bytes(bytes), size, &sha, "text/plain; charset=utf-8", a.create).await;
        match staged(r)? {
            Ok(id) => Some(id),
            Err(refused) => {
                e.db.get().await?.execute("UPDATE ot.hub_feed_sent SET state = 'failed', error = $2 WHERE id = $1", &[&row, &refused.to_string()]).await?;
                return Err(refused);
            }
        }
    } else {
        None
    };
    let text = match (&part, a.body.is_empty()) {
        (Some(id), _) => Some(crate::net::feeds::Text::Part(id)),
        (None, true) => None,
        (None, false) => Some(crate::net::feeds::Text::Body(&a.body)),
    };
    let req = crate::net::feeds::SendReq {
        feed: &f.slug,
        op: &hub_op,
        text,
        reply_to: a.reply_to.as_deref(),
        files: &file_ids,
        create: a.create.then_some(a.name.as_deref()),
    };
    let ask = crate::net::feeds::send_body(h.sel(), req);
    // no answer, or a 5xx: the post may or may not be there; it stays pending under its hub key (K43)
    let answer = match crate::net::feeds::call(e, org, h.post(crate::net::feeds::http(), "/api/feeds/send", &ask, None)).await {
        Ok(a) => a,
        Err(err) => {
            tracing::warn!(org, feed = %f.slug, error = %format!("{err:#}"), "feeds: a post's answer was lost; it stays pending");
            return Err(unanswered());
        }
    };
    let sent = match answer {
        crate::net::feeds::Answer::Ok(v) => crate::net::feeds::parse_sent(&v).ok_or_else(|| anyhow::anyhow!("feeds: the send receipt of {} could not be read", f.slug))?,
        crate::net::feeds::Answer::Refused(err) if err.status >= 500 => return Err(unanswered()),
        crate::net::feeds::Answer::Refused(err) => {
            // a refusal finishes the post (a retry would be refused again)
            let refused = crate::net::feeds::refusal(&crate::net::feeds::label(e, org, &f.hub), &err);
            e.db.get().await?.execute("UPDATE ot.hub_feed_sent SET state = 'failed', error = $2 WHERE id = $1", &[&row, &refused.to_string()]).await?;
            return Err(refused);
        }
    };
    // the post is the org's own: stored with its writer, read for the writer, the feed inspected (P-6)
    let (feed, nameless) = {
        let mut c = e.db.get().await?;
        let tx = c.transaction().await?;
        let r = tx
            .query_one(
                "INSERT INTO ot.hub_feeds (org_id, hub, hub_id, slug, inspected_at) VALUES ($1, $2, $3, $4, now())
                 ON CONFLICT (org_id, hub, slug) DO UPDATE SET hub_id = EXCLUDED.hub_id, inspected_at = now() RETURNING id, name IS NULL",
                &[&org, &f.hub, &h.hub_id, &f.slug],
            )
            .await?;
        let feed: i64 = r.get(0);
        let post = crate::net::feeds::WPost {
            id: sent.post_id.clone(),
            seq: sent.seq,
            from: h.address().to_string(),
            author_ref: None,
            at: sent.at,
            body: a.body.clone(),
            body_bytes: None,
            reply_to: a.reply_to.clone(),
            files: Vec::new(),
            reactions: Vec::new(),
            read: None,
        };
        crate::domain::hub_feed_intake::store_sent(&tx, feed, &post).await?;
        tx.execute(
            "UPDATE ot.hub_feed_sent SET state = 'sent', feed_id = $2, post_id = $3, seq = $4, at = $5 WHERE id = $1",
            &[&row, &feed, &sent.post_id, &(sent.seq as i64), &sent.at],
        )
        .await?;
        mark_seqs(&tx, feed, agent_id, &[sent.seq as i64]).await?;
        tx.commit().await?;
        (feed, r.get::<_, bool>(1))
    };
    changed(e, org);
    if nameless {
        // the receipt doesn't say the feed's name, and a feed that is only posted to is never read: asked beside the
        // answer, which never waits for it or fails with it
        let (e, f) = (e.clone(), f.clone());
        tokio::spawn(async move {
            match open(&e, org, &f).await {
                Ok(_) => changed(&e, org),
                Err(err) => tracing::warn!(org, feed = %f.slug, error = %format!("{err:#}"), "feeds: the name of a feed that was posted to could not be read; the next post or read asks again"),
            }
        });
    }
    let mut out = SendResult {
        post_id: sent.post_id.clone(),
        seq: sent.seq,
        at: sent.at,
        created: sent.created,
        duplicate: sent.duplicate,
        subscribed: false,
        unread: None,
        posts: None,
        more: None,
        more_unread: None,
    };
    unread_result(e, org, agent_id, &h, feed, &f.slug, row, sent.seq as i64, sent.created, a.return_unread, &mut out).await?;
    Ok(out)
}

/// K43's refusal for a post whose answer was lost, told apart by its code (C2 m8713f14fe029, mec19aad69b69).
#[nolog]
fn unanswered() -> anyhow::Error {
    anyhow::Error::new(crate::domain::undo::Coded {
        status: 504,
        code: "feed_unanswered",
        detail: "The hub didn't answer, so the post may or may not be there. Send the same post again to finish it safely: it won't be posted twice. A changed text would be a second post.".into(),
        extra: json!({}),
    })
}

/// What makes a post the same post (K43, corrected mdf68b31d8b99): its feed, text, reply and files.
#[nolog]
fn content_digest(f: &FeedRef, a: &SendArgs) -> String {
    use sha2::Digest as _;
    let files: Vec<String> = a.files.iter().map(|p| p.to_string_lossy().into_owned()).collect();
    let v = json!({ "hub": f.hub, "slug": f.slug, "body": a.body, "reply_to": a.reply_to, "files": files });
    hex::encode(sha2::Sha256::digest(v.to_string().as_bytes()))
}

/// The longest text sent inline as `body` (P1: up to 64 KiB comes whole); a longer one goes as a `body_part`.
pub const INLINE_BODY: usize = 64 * 1024;

/// The sender's own result beside the receipt (A4 "Orgtree send result"): nothing for a subscribed sender; else its
/// own unread count of incoming posts before the post, or with `return_unread` those posts (the newest up to the cap,
/// oldest first, marked read for it alone, the selection kept on the send for a retry). Unavailable, never guessed,
/// while the store doesn't cover them.
#[logged]
#[allow(clippy::too_many_arguments)]
async fn unread_result(e: &Arc<Engine>, org: i64, agent_id: i64, h: &crate::net::feeds::Hub, feed: i64, slug: &str, row: i64, seq: i64, created: bool, want_posts: bool, out: &mut SendResult) -> Result<()> {
    let subscribed = e
        .db
        .get()
        .await?
        .query_opt("SELECT 1 FROM ot.hub_feed_agent_subs WHERE feed_id = $1 AND agent_id = $2 AND ended_at IS NULL", &[&feed, &agent_id])
        .await?
        .is_some();
    if subscribed {
        out.subscribed = true;
        return Ok(());
    }
    if created {
        // a first post on a new feed
        if want_posts {
            out.posts = Some(Vec::new());
            out.more = Some(0);
            out.more_unread = Some(Unread::Exact(0));
        } else {
            out.unread = Some(Unread::Exact(0));
        }
        return Ok(());
    }
    let cap = crate::net::feeds::cap(e, org, &h.hub).unwrap_or(DEFAULT_CAP);
    let cover = pages::fill(e, org, h, feed, slug, seq - 1, 1, cap, false).await?;
    let ask = pages::Ask { before: Some(seq), unread_only: true, limit: if want_posts { i64::from(cap) } else { 1 }, ours: false, incoming: true };
    let sel = pages::select(&**e.db.get().await?, feed, agent_id, &ask, &cover).await?;
    if !want_posts {
        // the count alone changes no marks
        out.unread = Some(match sel.more_unread {
            Unread::Exact(n) => Unread::Exact(n + sel.posts.len() as u64),
            u => u,
        });
        return Ok(());
    }
    let seqs: Vec<i64> = sel.posts.iter().map(|p| p.seq as i64).collect();
    let ids: Vec<String> = sel.posts.iter().map(|p| p.id.clone()).collect();
    {
        let mut c = e.db.get().await?;
        let tx = c.transaction().await?;
        mark_seqs(&tx, feed, agent_id, &seqs).await?;
        tx.execute("UPDATE ot.hub_feed_sent SET selection = $2 WHERE id = $1", &[&row, &json!(ids)]).await?;
        tx.commit().await?;
    }
    out.more = Some(sel.more);
    out.more_unread = Some(sel.more_unread);
    out.posts = Some(sel.posts);
    Ok(())
}

/// A retry of a send that went through: the same receipt, marked duplicate, with the original selection where it is
/// still visible and nothing marked again.
#[logged]
async fn replay(e: &Arc<Engine>, org: i64, agent_id: i64, row: i64) -> Result<SendResult> {
    let c = e.db.get().await?;
    let r = c
        .query_one("SELECT feed_id, post_id, seq, at, selection FROM ot.hub_feed_sent WHERE id = $1 AND org_id = $2", &[&row, &org])
        .await?;
    let (feed, post_id, seq, at, selection): (Option<i64>, Option<String>, Option<i64>, Option<DateTime<Utc>>, Option<serde_json::Value>) =
        (r.get(0), r.get(1), r.get(2), r.get(3), r.get(4));
    let (Some(feed), Some(post_id), Some(seq), Some(at)) = (feed, post_id, seq, at) else {
        anyhow::bail!("feeds: the send record {row} is sent but incomplete");
    };
    let subscribed = c
        .query_opt("SELECT 1 FROM ot.hub_feed_agent_subs WHERE feed_id = $1 AND agent_id = $2 AND ended_at IS NULL", &[&feed, &agent_id])
        .await?
        .is_some();
    let mut out = SendResult { post_id, seq: seq.max(0) as u64, at, created: false, duplicate: true, subscribed, unread: None, posts: None, more: None, more_unread: None };
    if let Some(ids) = selection.as_ref().and_then(|s| s.as_array()).filter(|_| !subscribed) {
        let ids: Vec<String> = ids.iter().filter_map(|v| v.as_str().map(str::to_string)).collect();
        let rows = c
            .query(
                &format!("SELECT {POST_COLS} FROM ot.hub_feed_posts p WHERE p.feed_id = $1 AND p.post_id = ANY($2) AND NOT p.hidden AND p.removed_at IS NULL ORDER BY p.seq"),
                &[&feed, &ids],
            )
            .await?;
        out.posts = Some(rows.iter().map(|r| post_of(r, 0, false)).collect());
    }
    Ok(out)
}

/// Withdraw one of the org's own posts (the hub refuses a post that isn't the org's). Its line stays in the store.
#[logged]
pub async fn remove(e: &Arc<Engine>, org: i64, agent_id: i64, f: &FeedRef, post_id: &str, op: &str) -> Result<()> {
    if require_on(e, org, agent_id, f, Need::Remove).await? == Right::Thread {
        // with a feed thread, only what the agent wrote itself; the same words whether or not the post exists
        let own = e
            .db
            .get()
            .await?
            .query_opt("SELECT 1 FROM ot.hub_feed_sent WHERE org_id = $1 AND hub = $2 AND slug = $3 AND post_id = $4 AND agent_id = $5 LIMIT 1", &[&org, &f.hub, &f.slug, &post_id, &agent_id])
            .await?
            .is_some();
        if !own {
            return Err(refusal(Need::Write, Some(Right::Thread), "with a feed thread you can remove only posts you wrote yourself"));
        }
    }
    let h = hub_for(e, org, f).await?;
    let ask = crate::net::feeds::remove_body(h.sel(), &f.slug, post_id, op);
    answered(e, org, f, crate::net::feeds::call(e, org, h.post(crate::net::feeds::http(), "/api/feeds/remove", &ask, None)).await?)?;
    if let Some(feed) = known(e, org, f).await? {
        e.db.get()
            .await?
            .execute("UPDATE ot.hub_feed_posts SET removed_at = coalesce(removed_at, now()) WHERE feed_id = $1 AND post_id = $2", &[&feed, &post_id])
            .await?;
    }
    Ok(())
}

#[logged]
#[allow(clippy::too_many_arguments)]
pub async fn react(e: &Arc<Engine>, org: i64, agent_id: i64, f: &FeedRef, post_id: &str, add: bool, emoji: &str, op: &str) -> Result<Vec<Reaction>> {
    require_on(e, org, agent_id, f, Need::React).await?;
    let h = hub_for(e, org, f).await?;
    let ask = crate::net::feeds::react_body(h.sel(), &f.slug, post_id, add, emoji, op);
    let v = answered(e, org, f, crate::net::feeds::call(e, org, h.post(crate::net::feeds::http(), "/api/feeds/reactions", &ask, None)).await?)?;
    let feed = known(e, org, f).await?;
    // a replay may leave the reactions out (K10): the store's stand
    let Some(list) = v.get("reactions").filter(|r| r.is_array()).map(crate::net::feeds::parse_reactions) else {
        let Some(feed) = feed else { return Ok(Vec::new()) };
        let stored: Option<serde_json::Value> = e
            .db
            .get()
            .await?
            .query_opt("SELECT reactions FROM ot.hub_feed_posts WHERE feed_id = $1 AND post_id = $2", &[&feed, &post_id])
            .await?
            .map(|r| r.get(0));
        let as_text = |x: &serde_json::Value| x.as_str().unwrap_or_default().to_string();
        return Ok(stored
            .and_then(|s| s.as_array().cloned())
            .unwrap_or_default()
            .iter()
            .map(|x| Reaction {
                emoji: as_text(&x["emoji"]),
                count: x["count"].as_u64().unwrap_or(0).min(u32::MAX as u64) as u32,
                actors: x["actors"].as_array().map(|a| a.iter().filter_map(|s| s.as_str().map(str::to_string)).collect()).unwrap_or_default(),
            })
            .collect());
    };
    if let Some(feed) = feed {
        e.db.get()
            .await?
            .execute(
                "UPDATE ot.hub_feed_posts SET reactions = $3 WHERE feed_id = $1 AND post_id = $2",
                &[&feed, &post_id, &crate::domain::hub_feed_intake::reactions_json(&list)],
            )
            .await?;
    }
    Ok(list.into_iter().map(|r| Reaction { emoji: r.emoji, count: r.count, actors: r.actors }).collect())
}

#[logged]
pub async fn set_name(e: &Arc<Engine>, org: i64, agent_id: i64, f: &FeedRef, name: Option<&str>, op: &str) -> Result<Named> {
    require_on(e, org, agent_id, f, Need::Manage).await?;
    let h = hub_for(e, org, f).await?;
    let ask = crate::net::feeds::name_body(h.sel(), &f.slug, name, op);
    let v = answered(e, org, f, crate::net::feeds::call(e, org, h.post(crate::net::feeds::http(), "/api/feeds/name", &ask, None)).await?)?;
    let at = v["at"].as_str().and_then(crate::util::parse_ts).ok_or_else(|| anyhow::anyhow!("feeds: the name receipt of {} has no time", f.slug))?;
    let out = Named {
        name: v["name"].as_str().map(str::to_string),
        by: v["by"].as_str().unwrap_or_default().to_string(),
        at,
        duplicate: v["duplicate"].as_bool().unwrap_or(false),
    };
    if let Some(feed) = known(e, org, f).await? {
        e.db.get()
            .await?
            .execute("UPDATE ot.hub_feeds SET name = $2, name_by = $3, name_at = $4 WHERE id = $1 AND (name_at IS NULL OR name_at <= $4)", &[&feed, &out.name, &out.by, &out.at])
            .await?;
        changed(e, org);
    }
    Ok(out)
}

/// `png` None clears the picture.
#[nolog]
pub async fn set_picture(e: &Arc<Engine>, org: i64, agent_id: i64, f: &FeedRef, png: Option<Vec<u8>>, op: &str) -> Result<PictureMeta> {
    use base64::Engine as _;
    use sha2::Digest as _;
    require_on(e, org, agent_id, f, Need::Manage).await?;
    // checked here before the hub sees it: a square PNG of at most 512 pixels, only IHDR, IDAT and IEND
    let checked = match &png {
        Some(bytes) => {
            let size = png_size(bytes).unwrap_or(0);
            if crate::profile_pictures::wire::validate_png(bytes, size).is_err() {
                crate::refuse!(BadRequest, "a feed's picture is a square 8-bit RGB or RGBA PNG of at most 512 by 512 pixels with no extra chunks");
            }
            Some((base64::engine::general_purpose::STANDARD.encode(bytes), size, hex::encode(sha2::Sha256::digest(bytes)), bytes.len() as u32))
        }
        None => None,
    };
    let h = hub_for(e, org, f).await?;
    let ask = crate::net::feeds::picture_body(h.sel(), &f.slug, op, checked.as_ref().map(|c| c.0.as_str()));
    let v = answered(e, org, f, crate::net::feeds::call(e, org, h.post(crate::net::feeds::http(), "/api/feeds/picture", &ask, None)).await?)?;
    let Some(revision) = v["revision"].as_str().map(str::to_string) else {
        anyhow::bail!("feeds: the picture receipt of {} has no revision", f.slug);
    };
    let meta = match checked {
        Some((_, size, sha, bytes)) => PictureMeta { revision, sha256: Some(sha), width: size, height: size, bytes },
        None => PictureMeta { revision, sha256: None, width: 0, height: 0, bytes: 0 },
    };
    keep_picture(e, org, f, &meta).await?;
    Ok(meta)
}

/// A PNG's width from its IHDR chunk.
#[nolog]
fn png_size(bytes: &[u8]) -> Option<u32> {
    (bytes.len() >= 24 && bytes.starts_with(b"\x89PNG\r\n\x1a\n") && &bytes[12..16] == b"IHDR").then(|| u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]))
}

/// The picture's meta kept on the feed's row (the desktop's chips read it), when the org knows the feed.
#[logged]
async fn keep_picture(e: &Arc<Engine>, org: i64, f: &FeedRef, meta: &PictureMeta) -> Result<()> {
    if let Some(feed) = known(e, org, f).await? {
        e.db.get().await?.execute("UPDATE ot.hub_feeds SET picture_meta = $2 WHERE id = $1", &[&feed, &serde_json::to_value(meta)?]).await?;
        changed(e, org);
    }
    Ok(())
}

/// `agent_id` None: the desktop.
#[nolog]
pub async fn picture(e: &Arc<Engine>, org: i64, agent_id: Option<i64>, f: &FeedRef) -> Result<Option<PictureRecord>> {
    if let Some(a) = agent_id {
        require_on(e, org, a, f, Need::Inspect).await?;
    }
    let h = hub_for(e, org, f).await?;
    let q = crate::net::feeds::feed_query(h.sel(), &f.slug);
    let v = answered(e, org, f, crate::net::feeds::call(e, org, h.get(crate::net::feeds::http(), "/api/feeds/picture", &q)).await?)?;
    // never set: no revision at all
    let Some(revision) = v["revision"].as_str().map(str::to_string) else {
        return Ok(None);
    };
    let num = |x: &serde_json::Value| crate::net::feeds::dec(x).and_then(|n| u32::try_from(n).ok()).unwrap_or(0);
    let record = PictureRecord {
        meta: PictureMeta { revision, sha256: v["sha256"].as_str().map(str::to_string), width: num(&v["width"]), height: num(&v["height"]), bytes: num(&v["bytes"]) },
        data: v["data"].as_str().map(str::to_string),
    };
    // shown only when its bytes match its hash and are a valid PNG; a clear keeps its revision
    let shown = record.decoded().map_err(|_| anyhow::anyhow!("feeds: the picture of {} on {} did not verify", f.slug, f.hub))?;
    keep_picture(e, org, f, &record.meta).await?;
    Ok(shown.map(|_| record))
}

/// The picture of a feed the org keeps, fetched when the head just heard says the feed has one (`picture_at`) and the
/// row keeps none (lead m3053fa255bb7): after a delivered picture change (`hub_feed_intake::refresh`), at `open` and at
/// `view`. Nothing else starts it. `picture` verifies, keeps and pushes it. Never fails its caller: a failure is
/// logged and the row stays owed until a head is heard again.
#[logged]
pub(crate) async fn picture_owed(e: &Arc<Engine>, org: i64, f: &FeedRef, hd: &crate::net::feeds::WHead) {
    if hd.feed.picture_at.is_none() {
        return;
    }
    let owed = async {
        let Some(feed) = known(e, org, f).await? else { return anyhow::Ok(false) };
        let none: bool = e.db.get().await?.query_one("SELECT picture_meta IS NULL FROM ot.hub_feeds WHERE id = $1", &[&feed]).await?.get(0);
        anyhow::Ok(none)
    };
    let got = match owed.await {
        Ok(false) => return,
        Ok(true) => picture(e, org, None, f).await.map(|_| ()),
        Err(err) => Err(err),
    };
    if let Err(err) = got {
        tracing::warn!(org, hub = %f.hub, feed = %f.slug, error = %format!("{err:#}"), "feeds: the feed's picture could not be fetched; it is asked again when its head is heard next");
    }
}

/// Fetched once for the org into `uploads/<org>/@feeds/<feed>/<post>/<file>/<its name>`, checked against the post's
/// size and digest, kept (`ot.hub_feed_files`) and opened from the copy afterwards; untrusted like any outside file.
/// The right is checked on every call, the copy's too.
#[logged]
pub async fn fetch_file(e: &Arc<Engine>, org: i64, agent_id: i64, f: &FeedRef, post_id: &str, file_id: &str) -> Result<std::path::PathBuf> {
    require_on(e, org, agent_id, f, Need::Inspect).await?;
    kept_file(e, org, f, post_id, file_id).await
}

/// `fetch_file` without an agent: the desktop's download, for the org (the user as the actor). Returns the kept
/// copy's path.
#[logged]
pub async fn kept_file(e: &Arc<Engine>, org: i64, f: &FeedRef, post_id: &str, file_id: &str) -> Result<std::path::PathBuf> {
    let Some(feed) = known(e, org, f).await? else {
        crate::refuse!(NotFound, "read #{} first: its posts and files are not known here yet", f.slug);
    };
    let files: Option<serde_json::Value> = e
        .db
        .get()
        .await?
        .query_opt("SELECT files FROM ot.hub_feed_posts WHERE feed_id = $1 AND post_id = $2 AND NOT hidden AND removed_at IS NULL", &[&feed, &post_id])
        .await?
        .map(|r| r.get(0));
    let Some(files) = files else {
        crate::refuse!(NotFound, "no post {post_id} you can see in #{}", f.slug);
    };
    let Some(meta) = files.as_array().and_then(|a| a.iter().find(|x| x["id"] == file_id)).cloned() else {
        crate::refuse!(NotFound, "post {post_id} has no file {file_id}");
    };
    let (bytes, sha) = (meta["bytes"].as_u64().unwrap_or(0), meta["sha256"].as_str().unwrap_or_default().to_string());
    // the post's own name, as shown; the copy on disk has its kept name
    let name = meta["name"].as_str().unwrap_or("file").to_string();
    // the kept copy, when it is still the post's
    let kept = e
        .db
        .get()
        .await?
        .query_opt("SELECT path, bytes, sha256 FROM ot.hub_feed_files WHERE feed_id = $1 AND post_id = $2 AND file_id = $3", &[&feed, &post_id, &file_id])
        .await?;
    if let Some(r) = kept {
        let (path, kb, ks): (String, i64, String) = (r.get(0), r.get(1), r.get(2));
        let path = std::path::PathBuf::from(path);
        if ks == sha && kb as u64 == bytes && tokio::fs::metadata(&path).await.is_ok_and(|m| m.len() == bytes) {
            return Ok(path);
        }
    }
    let Some(org_slug) = e.orgs.by_id(org).map(|o| o.slug.clone()) else {
        crate::refuse!(NotFound, "no such organization");
    };
    let safe = |s: &str| s.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect::<String>();
    let dir = e.cfg.path("uploads").join(&org_slug).join("@feeds").join(feed.to_string()).join(safe(post_id)).join(safe(file_id));
    tokio::fs::create_dir_all(&dir).await?;
    let tmp = dir.join(format!(".part-{}", uuid::Uuid::new_v4().simple()));
    let to = dir.join(kept_name(&name));
    let h = hub_for(e, org, f).await?;
    let got = crate::net::feeds::download(e, org, &h, &f.slug, post_id, file_id, &tmp, bytes).await;
    let fail = |tmp: std::path::PathBuf| async move {
        let _ = tokio::fs::remove_file(&tmp).await;
    };
    match got {
        Ok(Ok((n, digest))) if n == bytes && digest == sha => {}
        Ok(Ok(_)) => {
            fail(tmp).await;
            crate::refuse!(Unprocessable, "the file {name} from {} did not match its post's size and digest; it was not kept", crate::net::feeds::label(e, org, &f.hub));
        }
        Ok(Err(err)) => {
            fail(tmp).await;
            return Err(crate::net::feeds::refusal(&crate::net::feeds::label(e, org, &f.hub), &err));
        }
        Err(err) => {
            fail(tmp).await;
            return Err(err);
        }
    }
    tokio::fs::rename(&tmp, &to).await?;
    e.db.get()
        .await?
        .execute(
            "INSERT INTO ot.hub_feed_files (feed_id, post_id, file_id, path, bytes, sha256) VALUES ($1, $2, $3, $4, $5, $6)
             ON CONFLICT (feed_id, post_id, file_id) DO UPDATE SET path = EXCLUDED.path, bytes = EXCLUDED.bytes, sha256 = EXCLUDED.sha256, fetched_at = now()",
            &[&feed, &post_id, &file_id, &to.to_string_lossy().as_ref(), &(bytes as i64), &sha],
        )
        .await?;
    Ok(to)
}

/// A kept file's name on disk (lead m4f039f462332): the last part of the post's file name by the upload route's rule
/// (`forward::clean_name`); one Windows would still change or reserve (`scratch_files::upload_name`) becomes `file`
/// with its extension when that is clean, else `file`. The name shown stays the post's own.
#[nolog]
fn kept_name(name: &str) -> String {
    let last = std::path::Path::new(name).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let clean = bounded(&crate::domain::forward::clean_name(&last), KEPT_NAME_UNITS);
    if crate::http::scratch_files::upload_name(&clean) {
        return clean;
    }
    let with = clean.rsplit_once('.').map(|(_, ext)| format!("file.{ext}")).filter(|w| w != "file." && crate::http::scratch_files::upload_name(w));
    with.unwrap_or_else(|| "file".into())
}

/// A kept name's bound in UTF-16 units (lead mc20d0540969b): the agent's copy adds its feed, post and file before it,
/// and one path component holds 255.
const KEPT_NAME_UNITS: usize = 100;

/// `name` cut to at most `max` UTF-16 units, counted by character (never inside one): the stem is cut and an extension
/// of up to 16 units kept; a longer extension is cut with the rest.
#[nolog]
fn bounded(name: &str, max: usize) -> String {
    if name.encode_utf16().count() <= max {
        return name.to_string();
    }
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() && e.encode_utf16().count() <= 16 => (s, Some(e)),
        _ => (name, None),
    };
    let room = max - ext.map_or(0, |e| e.encode_utf16().count() + 1);
    let (mut out, mut n) = (String::new(), 0);
    for c in stem.chars() {
        if n + c.len_utf16() > room {
            break;
        }
        n += c.len_utf16();
        out.push(c);
    }
    if let Some(e) = ext {
        out.push('.');
        out.push_str(e);
    }
    out
}

/// The whole text of a long post (P1). Marks nothing. `agent_id` None: the desktop.
#[nolog]
pub async fn body(e: &Arc<Engine>, org: i64, agent_id: Option<i64>, f: &FeedRef, post_id: &str) -> Result<String> {
    if let Some(a) = agent_id {
        require_on(e, org, a, f, Need::Inspect).await?;
    }
    let h = hub_for(e, org, f).await?;
    let mut q = crate::net::feeds::feed_query(h.sel(), &f.slug);
    q.push(("post_id", post_id.to_string()));
    match crate::net::feeds::call_text(e, org, h.get(crate::net::feeds::http(), "/api/feeds/body", &q)).await? {
        Ok(text) => Ok(text),
        Err(err) => Err(crate::net::feeds::refusal(&crate::net::feeds::label(e, org, &f.hub), &err)),
    }
}

// ---- The delivery outbox (interface section 3): intake writes it, the digests (C2) take from it.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    Post,
    Reply,
}

/// Why a delivered post references the org (K55; interface 8.3): it mentions the org's address, or it replies to the
/// org's post (that post's hub id), or both; at least one holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reference {
    pub mention: bool,
    pub reply_to: Option<String>,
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
    /// why the post references the org (K55, interface 8.3): `Why::Post` rows only
    pub reference: Option<Reference>,
    /// the row waited for a reference under `references_only` (K55 point 1); it never wakes
    pub held: bool,
}

#[derive(Clone, Debug)]
pub struct PendingFeed {
    pub feed: FeedRef,
    pub feed_name: Option<String>,
    pub count: u64,
    pub through_row: i64,
    pub wakes: bool,
    /// the agent's effective references_only now (own OR the org's): the digest's form (K55 point 3)
    pub references_only: bool,
}

/// The post store's columns `post_of` reads, for `p` (ot.hub_feed_posts): the writing agent from the org's send
/// record (indexed by feed and post).
const POST_COLS: &str = "p.post_id, p.seq, p.from_addr, p.author_ref, p.at, p.body, p.body_bytes, p.reply_to, p.files, p.reactions, p.ours,
     p.removed_at IS NOT NULL,
     (SELECT s.agent_name FROM ot.hub_feed_sent s WHERE s.feed_id = p.feed_id AND s.post_id = p.post_id ORDER BY s.id LIMIT 1)";

/// A stored post from `POST_COLS` read from column `at`. `read`: the caller's.
#[nolog]
fn post_of(r: &tokio_postgres::Row, at: usize, read: bool) -> Post {
    let files: serde_json::Value = r.get(at + 8);
    let reactions: serde_json::Value = r.get(at + 9);
    let text = |v: &serde_json::Value| v.as_str().unwrap_or_default().to_string();
    Post {
        id: r.get(at),
        seq: r.get::<_, i64>(at + 1).max(0) as u64,
        from: r.get(at + 2),
        author_ref: r.get(at + 3),
        at: r.get(at + 4),
        body: r.get(at + 5),
        body_bytes: r.get::<_, Option<i64>>(at + 6).map(|b| b.max(0) as u64),
        reply_to: r.get(at + 7),
        files: files
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|f| FeedFile { id: text(&f["id"]), name: text(&f["name"]), bytes: f["bytes"].as_u64().unwrap_or(0), mime: text(&f["mime"]), sha256: text(&f["sha256"]) })
                    .collect()
            })
            .unwrap_or_default(),
        reactions: reactions
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|x| Reaction {
                        emoji: text(&x["emoji"]),
                        count: x["count"].as_u64().unwrap_or(0).min(u32::MAX as u64) as u32,
                        actors: x["actors"].as_array().map(|v| v.iter().filter_map(|s| s.as_str().map(str::to_string)).collect()).unwrap_or_default(),
                    })
                    .collect()
            })
            .unwrap_or_default(),
        read,
        ours: r.get(at + 10),
        agent: r.get(at + 12),
        removed: r.get(at + 11),
    }
}

/// The feed's row id in this org, if the org knows it.
#[logged]
async fn feed_row<C: tokio_postgres::GenericClient + Sync>(c: &C, org: i64, f: &FeedRef) -> Result<Option<i64>> {
    Ok(c.query_opt("SELECT id FROM ot.hub_feeds WHERE org_id = $1 AND hub = $2 AND slug = $3", &[&org, &f.hub, &f.slug]).await?.map(|r| r.get(0)))
}

/// Agents with pending deliveries that are due, paged by agent id: a held row (K55) makes nobody due until a row that
/// isn't held arrives (the partial index `hub_feed_deliveries_due` holds exactly those rows). Pending rows live until
/// a digest takes them, so the scan is bounded by what is waiting, not by history.
#[logged]
pub async fn pending_agents<C: tokio_postgres::GenericClient + Sync>(c: &C, org: i64, after: Option<i64>, limit: i64) -> Result<Vec<i64>> {
    let rows = c
        .query(
            "SELECT DISTINCT agent_id FROM ot.hub_feed_deliveries
              WHERE org_id = $1 AND state = 'pending' AND NOT held AND agent_id > coalesce($2::bigint, 0)
              ORDER BY agent_id LIMIT $3",
            &[&org, &after, &limit.max(0)],
        )
        .await?;
    Ok(rows.iter().map(|r| r.get(0)).collect())
}

/// One agent's due feeds (K55, interface 8.4): a feed with only held rows is not due. Each with `through_row`, its
/// newest pending row that is not held; `count`, every pending row at or below it, held ones included (for the log;
/// `counts` decides what is shown); `wakes` over the rows not held (a held row never wakes); `references_only`, the
/// agent's effective value now (its live subscription's own OR the org's, false without a subscription). The feed
/// with the oldest `through_row` first.
#[logged]
pub async fn pending_feeds(tx: &tokio_postgres::Transaction<'_>, org: i64, agent_id: i64) -> Result<Vec<PendingFeed>> {
    Ok(due_feeds(tx, org, agent_id).await?.into_iter().map(|(_, p)| p).collect())
}

/// `pending_feeds` with each feed's row id.
#[logged]
async fn due_feeds(tx: &tokio_postgres::Transaction<'_>, org: i64, agent_id: i64) -> Result<Vec<(i64, PendingFeed)>> {
    let rows = tx
        .query(
            "SELECT f.hub, coalesce(f.hub_id, ''), f.slug, f.name,
                    (SELECT count(*) FROM ot.hub_feed_deliveries x
                      WHERE x.org_id = $1 AND x.agent_id = $2 AND x.feed_id = d.feed_id AND x.state = 'pending' AND x.id <= d.through),
                    d.through, d.wakes,
                    EXISTS (SELECT 1 FROM ot.hub_feed_agent_subs s
                             WHERE s.feed_id = f.id AND s.agent_id = $2 AND s.ended_at IS NULL AND (s.references_only OR f.org_references_only)),
                    f.id
               FROM (SELECT feed_id, max(id) AS through, bool_or(wake) AS wakes
                       FROM ot.hub_feed_deliveries
                      WHERE org_id = $1 AND agent_id = $2 AND state = 'pending' AND NOT held
                      GROUP BY feed_id) d
               JOIN ot.hub_feeds f ON f.id = d.feed_id
              ORDER BY d.through",
            &[&org, &agent_id],
        )
        .await?;
    Ok(rows
        .iter()
        .map(|r| {
            (
                r.get(8),
                PendingFeed {
                    feed: FeedRef { hub: r.get(0), hub_id: r.get(1), slug: r.get(2) },
                    feed_name: r.get(3),
                    count: r.get::<_, i64>(4).max(0) as u64,
                    through_row: r.get(5),
                    wakes: r.get(6),
                    references_only: r.get(7),
                },
            )
        })
        .collect())
}

/// Locks, by ascending id, the agent's pending rows the digest pass will take: every row at or below each due feed's
/// `through_row`, held ones included, and nothing else (K55 point 12: never all pending rows, which would grow with
/// held rows). Returns the due feeds with the `through_row` locked up to; the pass works on exactly that set and
/// does not ask `pending_feeds` again, so a reference arriving after the lock waits for the next pass and
/// `take_feed` never locks a row this didn't (lead mad9982a32199 point 1). Rows before mail, as everywhere.
#[logged]
pub async fn lock_due(tx: &tokio_postgres::Transaction<'_>, org: i64, agent_id: i64) -> Result<Vec<PendingFeed>> {
    let due = due_feeds(tx, org, agent_id).await?;
    if due.is_empty() {
        return Ok(Vec::new());
    }
    let feeds: Vec<i64> = due.iter().map(|(f, _)| *f).collect();
    let through: Vec<i64> = due.iter().map(|(_, p)| p.through_row).collect();
    tx.execute(
        "SELECT d.id FROM ot.hub_feed_deliveries d
           JOIN unnest($3::bigint[], $4::bigint[]) AS u(feed_id, through) ON u.feed_id = d.feed_id
          WHERE d.org_id = $1 AND d.agent_id = $2 AND d.state = 'pending' AND d.id <= u.through
          ORDER BY d.id FOR UPDATE OF d",
        &[&org, &agent_id, &feeds, &through],
    )
    .await?;
    Ok(due.into_iter().map(|(_, p)| p).collect())
}

/// The agent's unread count in the feed OLDER than `below_seq`, exactly as `read` gives `more_unread` for a page
/// whose oldest post is `below_seq` (interface 8.4), with read's own words while the store doesn't cover it. On the
/// caller's client; nothing is fetched.
#[logged]
pub async fn unread_behind<C: tokio_postgres::GenericClient + Sync>(c: &C, org: i64, agent_id: i64, f: &FeedRef, below_seq: i64) -> Result<Unread> {
    let Some(r) = c.query_opt("SELECT id, coalesce(head, 0) FROM ot.hub_feeds WHERE org_id = $1 AND hub = $2 AND slug = $3", &[&org, &f.hub, &f.slug]).await? else {
        return Ok(Unread::Unavailable("not counted until the feed is read".into()));
    };
    pages::unread_below(c, r.get(0), agent_id, r.get(1), below_seq).await
}

/// The newest `limit` pending rows of one agent and feed, NEWEST FIRST, up to `through_row`, held ones included (the
/// posts nearest the reference, K55 point 6), each with its reference and held flag and `post.read` from the agent's
/// marks now (a post read after its row was written is refused by `may_receive`, point 5).
#[logged]
pub async fn pending_for_feed(tx: &tokio_postgres::Transaction<'_>, org: i64, agent_id: i64, f: &FeedRef, through_row: i64, limit: i64) -> Result<Vec<Delivery>> {
    let Some(feed) = feed_row(tx, org, f).await? else {
        return Ok(Vec::new());
    };
    let sql = format!(
        "SELECT d.id, d.why, d.wake, f.hub, coalesce(f.hub_id, ''), f.slug, f.name, {POST_COLS},
                d.ref_mention, d.ref_reply_to, d.held,
                EXISTS (SELECT 1 FROM ot.hub_feed_marks m WHERE m.feed_id = p.feed_id AND m.agent_id = d.agent_id AND m.lo <= p.seq AND m.hi >= p.seq)
           FROM ot.hub_feed_deliveries d
           JOIN ot.hub_feed_posts p ON p.id = d.post_row
           JOIN ot.hub_feeds f ON f.id = d.feed_id
          WHERE d.org_id = $1 AND d.agent_id = $2 AND d.feed_id = $3 AND d.state = 'pending' AND d.id <= $4
          ORDER BY d.id DESC
          LIMIT $5"
    );
    let rows = tx.query(&sql, &[&org, &agent_id, &feed, &through_row, &limit.max(0)]).await?;
    Ok(rows
        .iter()
        .map(|r| Delivery {
            id: r.get(0),
            agent_id,
            why: if r.get::<_, &str>(1) == "reply" { Why::Reply } else { Why::Post },
            wake: r.get(2),
            feed: FeedRef { hub: r.get(3), hub_id: r.get(4), slug: r.get(5) },
            feed_name: r.get(6),
            post: post_of(r, 7, r.get(23)),
            reference: {
                let (mention, reply_to): (bool, Option<String>) = (r.get(20), r.get(21));
                (mention || reply_to.is_some()).then_some(Reference { mention, reply_to })
            },
            held: r.get(22),
        })
        .collect())
}

/// A row `take_feed` really took: its id, whether it wakes, and whether the agent has read its post (its marks).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Taken {
    pub id: i64,
    pub wake: bool,
    pub read: bool,
}

/// Marks every pending row of that agent and feed up to `through_row` taken, without loading bodies, and returns
/// the rows it really took: a row an ending deleted or another pass took meanwhile is not among them, and the digest
/// counts only these (K54 completion, lead m56fe91f19cc8). The rows are locked by ascending id, the order of
/// `hub_feed_digests::forget`.
#[logged]
pub async fn take_feed(tx: &tokio_postgres::Transaction<'_>, org: i64, agent_id: i64, f: &FeedRef, through_row: i64) -> Result<Vec<Taken>> {
    let Some(feed) = feed_row(tx, org, f).await? else {
        return Ok(Vec::new());
    };
    Ok(tx
        .query(
            "UPDATE ot.hub_feed_deliveries d SET state = 'taken'
               FROM ot.hub_feed_posts p
              WHERE p.id = d.post_row AND d.state = 'pending'
                AND d.id IN (SELECT id FROM ot.hub_feed_deliveries
                              WHERE org_id = $1 AND agent_id = $2 AND feed_id = $3 AND state = 'pending' AND id <= $4
                              ORDER BY id FOR UPDATE)
             RETURNING d.id, d.wake,
                       EXISTS (SELECT 1 FROM ot.hub_feed_marks m
                                WHERE m.feed_id = p.feed_id AND m.agent_id = d.agent_id AND m.lo <= p.seq AND m.hi >= p.seq)",
            &[&org, &agent_id, &feed, &through_row],
        )
        .await?
        .iter()
        // read: on the taking statement's own snapshot (the tools seat's m7937ffd984b6)
        .map(|r| Taken { id: r.get(0), wake: r.get(1), read: r.get(2) })
        .collect())
}

/// The org's value for a feed (K55 org level; interface 8.5): the user only (the desktop, the user tools). It
/// rewrites no agent's own value; `affected` names the live subscribers whose own `references_only` is off, empty
/// when nothing changed. A feed the org doesn't know yet gets its row through subscribe's resolve (`open`); the
/// switch moves the feed's `last_at` as a use does (lead m75560a369818: a feed whose value the user set is in the
/// pushed record and the Feeds tab, so it can always be seen and undone). Takes only the feed's own row lock. After
/// commit: the desktop's change, then each affected agent's one quiet line (`hub_feed_events::org_references_only`).
#[logged]
pub async fn set_org_references_only(e: &Arc<Engine>, org: i64, by: &crate::domain::ops::Actor, f: &FeedRef, on: bool) -> Result<OrgReferencesOnly> {
    if !matches!(by, crate::domain::ops::Actor::User) {
        crate::refuse!(Forbidden, "only the user limits a feed to references for the whole organization; your own choice is subscribe's references_only");
    }
    let o = open(e, org, f).await?;
    let out = {
        let mut c = e.db.get().await?;
        let tx = c.transaction().await?;
        let was: bool = tx.query_one("SELECT org_references_only FROM ot.hub_feeds WHERE id = $1 FOR UPDATE", &[&o.feed]).await?.get(0);
        tx.execute("UPDATE ot.hub_feeds SET org_references_only = $2, inspected_at = now() WHERE id = $1", &[&o.feed, &on]).await?;
        let affected: Vec<i64> = if was == on {
            Vec::new()
        } else {
            tx.query(
                "SELECT agent_id FROM ot.hub_feed_agent_subs WHERE feed_id = $1 AND ended_at IS NULL AND NOT references_only ORDER BY agent_id",
                &[&o.feed],
            )
            .await?
            .iter()
            .map(|r| r.get(0))
            .collect()
        };
        tx.commit().await?;
        OrgReferencesOnly { was, now: on, affected }
    };
    changed(e, org);
    if out.was != out.now {
        crate::domain::hub_feed_events::org_references_only(e, org, f, out.now, &out.affected).await;
    }
    Ok(out)
}

/// The recheck at delivery, per row, with the agent's right as the digest pass read it once for the whole pass
/// (K54 completion, lead m56fe91f19cc8; the pass ends a lost right's subscriptions after its commit, never here).
/// Post: the holder's right or a feed thread (`right` is the agent's on this feed, `over`) and the agent's subscription
/// stand (a weak link cannot hold a subscription, design 6.3, so one whose right weakened receives nothing through it).
/// Reply: a right and the org still subscribed by its mailbox, not only by feed threads. On the caller's client (C2's
/// transaction).
#[logged]
pub async fn may_receive<C: tokio_postgres::GenericClient + Sync>(c: &C, org: i64, agent_id: i64, right: Option<Right>, d: &Delivery) -> Result<bool> {
    // a post the agent has read meanwhile is neither shown nor counted, held or not (K55 point 5)
    if d.post.read {
        return Ok(false);
    }
    let Some(has) = right else {
        return Ok(false);
    };
    let Some(feed) = feed_row(c, org, &d.feed).await? else {
        return Ok(false);
    };
    Ok(match d.why {
        Why::Post => {
            matches!(has, Right::Holder | Right::Thread)
                && c.query_opt("SELECT 1 FROM ot.hub_feed_agent_subs WHERE feed_id = $1 AND agent_id = $2 AND ended_at IS NULL", &[&feed, &agent_id])
                    .await?
                    .is_some()
        }
        Why::Reply => {
            c.query_opt("SELECT 1 FROM ot.hub_feed_org_subs WHERE feed_id = $1 AND state = 'on'", &[&feed]).await?.is_some() && !only_threads(c, org, feed).await?
        }
    })
}

/// Adds these sequences to the agent's exact read runs of a feed: maximal, non-overlapping, inclusive; a run grows
/// only by a neighbouring sequence, so no hole is bridged. Serialized per feed and agent (a per-target transaction
/// lock, as `reactions` does).
#[logged]
pub(crate) async fn mark_seqs(tx: &tokio_postgres::Transaction<'_>, feed: i64, agent_id: i64, seqs: &[i64]) -> Result<()> {
    if seqs.is_empty() {
        return Ok(());
    }
    tx.execute("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))", &[&format!("ot.feedmarks:{feed}:{agent_id}")]).await?;
    let mut seqs = seqs.to_vec();
    seqs.sort_unstable();
    seqs.dedup();
    for s in seqs {
        // the runs this sequence touches: the one holding it, or those ending just below and starting just above
        let near = tx
            .query(
                "SELECT lo, hi FROM ot.hub_feed_marks WHERE feed_id = $1 AND agent_id = $2 AND lo <= $3::bigint + 1 AND hi >= $3::bigint - 1",
                &[&feed, &agent_id, &s],
            )
            .await?;
        let runs: Vec<(i64, i64)> = near.iter().map(|r| (r.get(0), r.get(1))).collect();
        if runs.iter().any(|(lo, hi)| *lo <= s && s <= *hi) {
            continue;
        }
        let lo = runs.iter().map(|r| r.0).chain([s]).min().unwrap_or(s);
        let hi = runs.iter().map(|r| r.1).chain([s]).max().unwrap_or(s);
        let los: Vec<i64> = runs.iter().map(|r| r.0).collect();
        tx.execute("DELETE FROM ot.hub_feed_marks WHERE feed_id = $1 AND agent_id = $2 AND lo = ANY($3)", &[&feed, &agent_id, &los]).await?;
        tx.execute("INSERT INTO ot.hub_feed_marks (feed_id, agent_id, lo, hi) VALUES ($1, $2, $3, $4)", &[&feed, &agent_id, &lo, &hi]).await?;
    }
    Ok(())
}

/// The posts a digest showed count as read for that agent (lead Q3). Exact ids; no hole is bridged; an id the
/// store does not hold marks nothing.
#[logged]
pub async fn mark_delivered(tx: &tokio_postgres::Transaction<'_>, org: i64, agent_id: i64, f: &FeedRef, post_ids: &[String]) -> Result<()> {
    let Some(feed) = feed_row(tx, org, f).await? else {
        return Ok(());
    };
    let ids: Vec<&str> = post_ids.iter().map(String::as_str).collect();
    let seqs: Vec<i64> = tx
        .query("SELECT seq FROM ot.hub_feed_posts WHERE feed_id = $1 AND post_id = ANY($2)", &[&feed, &ids])
        .await?
        .iter()
        .map(|r| r.get(0))
        .collect();
    mark_seqs(tx, feed, agent_id, &seqs).await
}

/// What an ending did in its transaction, for `after_ending` once it committed (K54 completion, lead
/// m56fe91f19cc8): the subscriptions that ended (agent, feed), what `forget` was asked to take (taken again after
/// commit), the mailboxes that lost a waiting digest, and whether an org subscription now leaves.
#[derive(Debug, Default)]
pub struct Ending {
    pub ended: Vec<(i64, FeedRef)>,
    pub forgot: Vec<crate::domain::hub_feed_digests::Target>,
    pub told: Vec<i64>,
    pub leaving: bool,
}

impl Ending {
    #[nolog]
    pub fn is_empty(&self) -> bool {
        self.ended.is_empty() && self.forgot.is_empty() && self.told.is_empty() && !self.leaving
    }
    #[nolog]
    pub fn absorb(&mut self, o: Ending) {
        self.ended.extend(o.ended);
        self.forgot.extend(o.forgot);
        self.told.extend(o.told);
        self.leaving |= o.leaving;
    }
}

/// After an ending committed: the desktop's change, the mailboxes told, the `unsubscribed` events with `why` (None:
/// none, the start-up repair for nodes long gone), the second sweep (`hub_feed_digests::sweep`), and the org's
/// hub unsubscribe for a feed it leaves (`settle`).
#[logged]
pub async fn after_ending(e: &Arc<Engine>, org: i64, x: Ending, why: Option<&str>) {
    if x.is_empty() {
        return;
    }
    if !x.ended.is_empty() || x.leaving {
        changed(e, org);
    }
    crate::domain::hub_feed_digests::told(e, org, &x.told);
    if let Some(why) = why {
        let mut seen = std::collections::HashSet::new();
        for (agent, f) in &x.ended {
            if seen.insert((*agent, f.clone())) {
                crate::domain::hub_feed_events::unsubscribed(e, org, *agent, f, why).await;
            }
        }
    }
    crate::domain::hub_feed_digests::sweep(e, org, &x.forgot).await;
    if x.leaving {
        // boxed: settle -> join -> drain -> standing_ending -> after_ending is a cycle of async calls
        if let Err(err) = crate::util::boxed(|| crate::domain::hub_feed_intake::settle(e, org)).await {
            tracing::warn!(org, error = %format!("{err:#}"), "feeds: the org's unsubscribe waits for the next pass");
        }
    }
}

/// Retired, dissolved or deleted nodes (design 6.2: "A retired agent's subscriptions end"; called beside
/// `hub_thread_ops::nodes_gone` in the three ops, and by the start-up repair): their subscriptions end ("retired"),
/// a feed left with no subscribed agent queues the org's unsubscribe, and what waits for them goes for EVERY feed,
/// not only the subscribed ones (a weak link has reply rows and digests without a subscription). The op hands the
/// result to `after_ending` through its effects.
#[logged]
pub async fn nodes_gone(tx: &tokio_postgres::Transaction<'_>, org: i64, ids: &[i64]) -> Result<Ending> {
    let every_feed: Vec<crate::domain::hub_feed_digests::Target> =
        ids.iter().map(|id| crate::domain::hub_feed_digests::Target { feed: None, agent: Some(*id) }).collect();
    tx.execute("UPDATE ot.hub_feed_links SET ended_at = now(), ended_why = 'retired' WHERE agent_id = ANY($1) AND ended_at IS NULL", &[&ids]).await?;
    end_subs(tx, org, ids, "retired", Which::All, &every_feed).await
}

/// The start-up repair for installs that ran 4.14.0-alpha.1 or alpha.2, whose retire, dissolve and delete ended no
/// feed subscription (lead m04e854a00402): `nodes_gone` for every node of the org that is not live and still has a
/// live subscription, a pending row or a waiting feed digest. No `unsubscribed` events (nothing listens for nodes
/// long gone); the mailboxes are told, the desktop's change raised and `settle` run. Then every org subscription
/// left `on` with no subscribed agent leaves (`hub_feed_intake::leave_if_unheld`, lead me31306fc9d89). Idempotent: a
/// second run finds nothing. It also catches what a crash left between an ending's commit and its second sweep.
#[logged]
pub async fn repair_gone(e: &Arc<Engine>, org: i64) -> Result<()> {
    repair_nodes(e, org).await?;
    let unheld: Vec<i64> = e
        .db
        .get()
        .await?
        .query(
            "SELECT o.feed_id FROM ot.hub_feed_org_subs o
              WHERE o.org_id = $1 AND o.state = 'on'
                AND NOT EXISTS (SELECT 1 FROM ot.hub_feed_agent_subs s WHERE s.feed_id = o.feed_id AND s.ended_at IS NULL)
              ORDER BY o.feed_id",
            &[&org],
        )
        .await?
        .iter()
        .map(|r| r.get(0))
        .collect();
    for feed in unheld {
        crate::domain::hub_feed_intake::leave_if_unheld(e, org, feed).await?;
    }
    Ok(())
}

/// `repair_gone`'s first half: the gone nodes.
#[logged]
async fn repair_nodes(e: &Arc<Engine>, org: i64) -> Result<()> {
    let x = {
        let mut c = e.db.get().await?;
        let tx = c.transaction().await?;
        let ids: Vec<i64> = tx
            .query(
                "SELECT a.id FROM ot.agents a
                  WHERE a.org_id = $1 AND a.state <> 'live'
                    AND (EXISTS (SELECT 1 FROM ot.hub_feed_agent_subs s WHERE s.agent_id = a.id AND s.ended_at IS NULL)
                      OR EXISTS (SELECT 1 FROM ot.hub_feed_links l WHERE l.agent_id = a.id AND l.ended_at IS NULL)
                      OR EXISTS (SELECT 1 FROM ot.hub_feed_deliveries d WHERE d.agent_id = a.id AND d.state = 'pending')
                      OR EXISTS (SELECT 1 FROM ot.mail m WHERE m.recipient_agent_id = a.id AND m.org_id = a.org_id AND m.kind = 'feed' AND m.state = 'pending'))
                  ORDER BY a.id",
                &[&org],
            )
            .await?
            .iter()
            .map(|r| r.get(0))
            .collect();
        if ids.is_empty() {
            return Ok(());
        }
        tracing::info!(org, nodes = ids.len(), "feeds: ending what the alphas left for gone nodes");
        let x = nodes_gone(&tx, org, &ids).await?;
        tx.commit().await?;
        x
    };
    after_ending(e, org, x, None).await;
    Ok(())
}

/// `ended_why` (and the event's `why`) of a subscription whose agent lost the holder's right (K37).
pub const RIGHT_LOST: &str = "right lost";

/// K37 (lead mdc938adaad71): an agent that no longer has the holder's right is unsubscribed from every feed, as a
/// retired one is, except those it has a feed thread with; the org's subscription leaves with its last agent. A right
/// that comes back restores nothing.
#[logged]
pub(crate) async fn end_lost<C: tokio_postgres::GenericClient + Sync>(c: &C, org: i64, agent_id: i64) -> Result<Ending> {
    end_subs(c, org, &[agent_id], RIGHT_LOST, Which::NotThreads, &[]).await
}

/// Which of the agents' subscriptions an ending takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Which {
    All,
    /// those on feeds the agent has no feed thread with
    NotThreads,
    /// the one on this feed (its row id)
    On(i64),
}

/// SQL: whether the live subscription `s` of the agent `a` is the org mailbox's and not only a feed thread's: the
/// holder's right as `right_with` reads it, a live grant that isn't paused (`orginbox::holder_rows`), or a top-level
/// agent while nobody holds the mailbox.
const BY_MAILBOX: &str = "(NOT EXISTS (SELECT 1 FROM ot.hub_feed_links l WHERE l.feed_id = s.feed_id AND l.agent_id = s.agent_id AND l.ended_at IS NULL)
    OR EXISTS (SELECT 1 FROM ot.audiences au WHERE au.org_id = s.org_id AND au.grantee = a.name AND au.grantor = '@extern' AND au.revoked_at IS NULL AND NOT au.paused)
    OR (coalesce(ot.outside_top_level(a.id), false)
        AND NOT EXISTS (SELECT 1 FROM ot.audiences au JOIN ot.agents h ON h.org_id = au.org_id AND h.name = au.grantee
                         WHERE au.org_id = s.org_id AND au.grantor = '@extern' AND au.revoked_at IS NULL AND NOT au.paused AND h.state = 'live')))";

/// Whether a feed's live subscriptions are feed threads' alone: then a weak link's replies don't come, as when the org
/// is not subscribed. False with no subscription at all (what then follows is the org subscription's own state).
#[logged]
async fn only_threads<C: tokio_postgres::GenericClient + Sync>(c: &C, org: i64, feed: i64) -> Result<bool> {
    let r = c
        .query_one(
            &format!("SELECT count(*) > 0 AND NOT coalesce(bool_or({BY_MAILBOX}), false) FROM ot.hub_feed_agent_subs s JOIN ot.agents a ON a.id = s.agent_id WHERE s.org_id = $1 AND s.feed_id = $2 AND s.ended_at IS NULL"),
            &[&org, &feed],
        )
        .await?;
    Ok(r.get(0))
}

/// What an ending also takes on feeds the mailbox has just left while a feed thread keeps the org subscribed: what
/// waits there for agents that aren't subscribed themselves (a weak link's replies), exactly as when the org leaves.
#[logged]
async fn mailbox_left<C: tokio_postgres::GenericClient + Sync>(c: &C, org: i64, feeds: &[i64]) -> Result<Vec<crate::domain::hub_feed_digests::Target>> {
    let mut out = Vec::new();
    for feed in feeds {
        if !only_threads(c, org, *feed).await? {
            continue;
        }
        let rows = c
            .query(
                "SELECT x.agent FROM (
                   SELECT d.agent_id AS agent FROM ot.hub_feed_deliveries d WHERE d.org_id = $1 AND d.feed_id = $2 AND d.state = 'pending'
                   UNION
                   SELECT m.recipient_agent_id FROM ot.mail m JOIN ot.hub_feeds f ON f.id = $2
                    WHERE m.org_id = $1 AND m.kind = 'feed' AND m.state = 'pending'
                      AND m.extra->'feed_digest'->>'hub' = f.hub AND m.extra->'feed_digest'->>'slug' = f.slug) x
                  WHERE x.agent IS NOT NULL
                    AND NOT EXISTS (SELECT 1 FROM ot.hub_feed_agent_subs s WHERE s.feed_id = $2 AND s.agent_id = x.agent AND s.ended_at IS NULL)
                  ORDER BY x.agent",
                &[&org, feed],
            )
            .await?;
        out.extend(rows.iter().map(|r| crate::domain::hub_feed_digests::Target { feed: Some(*feed), agent: Some(r.get(0)) }));
    }
    Ok(out)
}

/// The agent's right on one feed with the org's gates left out: what remains of it when its feed thread ends.
#[logged]
pub(crate) async fn mailbox_right<C: tokio_postgres::GenericClient + Sync>(e: &Engine, c: &C, org: i64, agent_id: i64) -> Result<Option<Right>> {
    let raw: serde_json::Value = c.query_one("SELECT settings FROM ot.orgs WHERE id = $1", &[&org]).await?.get(0);
    right_with(c, org, agent_id, multi_of(e, &raw)).await
}

/// The agent's standing, read in a transaction of its own; found without the holder's right (the org's gates open),
/// its subscriptions end there (K37) and `after_ending` runs after commit. `require` uses it, and the digest pass
/// and the intake call it after their own commit for an agent they found without the right, so that no
/// subscription ends inside another writer's transaction (lead m83bb2763986a: subscription rows after delivery rows
/// would cross every ending's order).
#[logged]
pub(crate) async fn standing_ending(e: &Arc<Engine>, org: i64, agent_id: i64) -> Result<Standing> {
    let (s, x) = {
        let mut c = e.db.get().await?;
        let tx = c.transaction().await?;
        let s = standing(e, &*tx, org, agent_id).await?;
        let x = match s {
            Standing::Has(r) if r != Some(Right::Holder) => end_lost(&*tx, org, agent_id).await?,
            _ => Ending::default(),
        };
        tx.commit().await?;
        (s, x)
    };
    after_ending(e, org, x, Some(RIGHT_LOST)).await;
    Ok(s)
}

/// Ends these agents' live subscriptions with `why`, and queues the org's leaving for a feed left with none. What
/// still waits goes with them (K54), in ONE `forget`: each ended agent's waiting digest and pending rows of the feed,
/// every one of the feed's when the org leaves, and the `extra` targets (`nodes_gone`: every feed of a gone node).
/// One call keeps the order rows by id, then mail by id, for the whole transaction (see `forget`). The subscription
/// rows are locked by ascending id first, so two endings of one agent never cross.
#[logged]
pub(crate) async fn end_subs<C: tokio_postgres::GenericClient + Sync>(
    tx: &C,
    org: i64,
    ids: &[i64],
    why: &str,
    which: Which,
    extra: &[crate::domain::hub_feed_digests::Target],
) -> Result<Ending> {
    use crate::domain::hub_feed_digests::Target;
    if ids.is_empty() && extra.is_empty() {
        return Ok(Ending::default());
    }
    let (spare, on) = match which {
        Which::All => (false, None),
        Which::NotThreads => (true, None),
        Which::On(f) => (false, Some(f)),
    };
    let ended = tx
        .query(
            "UPDATE ot.hub_feed_agent_subs s SET ended_at = now(), ended_why = $3
               FROM ot.hub_feeds f
              WHERE s.ended_at IS NULL AND f.id = s.feed_id
                AND s.id IN (SELECT id FROM ot.hub_feed_agent_subs WHERE org_id = $1 AND agent_id = ANY($2) AND ended_at IS NULL
                             AND ($5::bigint IS NULL OR feed_id = $5)
                             AND NOT ($4 AND EXISTS (SELECT 1 FROM ot.hub_feed_links l WHERE l.feed_id = hub_feed_agent_subs.feed_id AND l.agent_id = hub_feed_agent_subs.agent_id AND l.ended_at IS NULL))
                           ORDER BY id FOR UPDATE)
             RETURNING s.agent_id, f.id, f.hub, coalesce(f.hub_id, ''), f.slug",
            &[&org, &ids, &why, &spare, &on],
        )
        .await?;
    let mut feeds: Vec<i64> = ended.iter().map(|r| r.get(1)).collect();
    feeds.sort_unstable();
    feeds.dedup();
    let mut left: Vec<i64> = Vec::new();
    if !feeds.is_empty() {
        left = tx
            .query(
                "UPDATE ot.hub_feed_org_subs o SET state = 'leaving', changed_at = now()
                  WHERE o.feed_id = ANY($1) AND o.state IN ('joining', 'on')
                    AND NOT EXISTS (SELECT 1 FROM ot.hub_feed_agent_subs s WHERE s.feed_id = o.feed_id AND s.ended_at IS NULL)
                 RETURNING o.feed_id",
                &[&feeds],
            )
            .await?
            .iter()
            .map(|r| r.get(0))
            .collect();
    }
    let mut targets: Vec<Target> = Vec::new();
    for r in &ended {
        let feed: i64 = r.get(1);
        if !left.contains(&feed) {
            targets.push(Target { feed: Some(feed), agent: Some(r.get(0)) });
        }
    }
    targets.extend(left.iter().map(|f| Target { feed: Some(*f), agent: None }));
    feeds.retain(|f| !left.contains(f));
    targets.extend(mailbox_left(tx, org, &feeds).await?);
    targets.extend_from_slice(extra);
    let told = crate::domain::hub_feed_digests::forget(tx, org, &targets).await?;
    let mut out: Vec<(i64, FeedRef)> = ended.iter().map(|r| (r.get(0), FeedRef { hub: r.get(2), hub_id: r.get(3), slug: r.get(4) })).collect();
    out.sort_by(|a, b| (a.0, &a.1.hub, &a.1.slug).cmp(&(b.0, &b.1.hub, &b.1.slug)));
    Ok(Ending { ended: out, forgot: targets, told, leaving: !left.is_empty() })
}

// ---- What the desktop reads (interface section 5).

/// The org's feed rows for the pushed record (`org_inbox.feeds`, interface 5.1): every feed the org uses, newest
/// activity first, at most 500.
#[logged]
pub async fn desktop_rows<C: tokio_postgres::GenericClient + Sync>(c: &C, org: i64, hubs: &[HubName]) -> Result<serde_json::Value> {
    desktop_rows_upto(c, org, hubs, 500).await
}

/// `desktop_rows` with another bound (the Feeds tab's own read: 2000).
#[logged]
pub async fn desktop_rows_upto<C: tokio_postgres::GenericClient + Sync>(c: &C, org: i64, hubs: &[HubName], limit: i64) -> Result<serde_json::Value> {
    let rows = c
        .query(
            "SELECT f.hub, f.hub_id, f.slug, f.name, f.picture_meta, f.newest_at, f.inspected_at, f.first_used_at,
                    f.gone_at IS NOT NULL,
                    EXISTS (SELECT 1 FROM ot.hub_feed_org_subs o WHERE o.feed_id = f.id AND o.state = 'on'),
                    coalesce((SELECT jsonb_agg(jsonb_build_object('name', a.name, 'wake', s.wake, 'wake_on_reference', s.wake_on_reference,
                                                          'references_only', s.references_only,
                                                          'thread', EXISTS (SELECT 1 FROM ot.hub_feed_links l WHERE l.feed_id = f.id AND l.agent_id = s.agent_id AND l.ended_at IS NULL))
                                                 ORDER BY a.name)
                                FROM ot.hub_feed_agent_subs s JOIN ot.agents a ON a.id = s.agent_id
                               WHERE s.feed_id = f.id AND s.ended_at IS NULL), '[]'::jsonb),
                    f.org_references_only
               FROM ot.hub_feeds f
              WHERE f.org_id = $1
              ORDER BY f.last_at DESC, f.id
              LIMIT $2",
            &[&org, &limit],
        )
        .await?;
    // the mention's hub part is sized against the org's hubs (K18), given by the caller (`net::feeds::org_hubs`)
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
                "ref": match &hub_id { Some(h) => hub_names::mention(hubs, h, &slug), None => format!("@feed:{slug}") },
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
                // K55 (interface 8.6): the org's value; each agent entry carries its own two values, and the desktop
                // derives the effective one
                "org_references_only": r.get::<_, bool>(11),
            })
        })
        .collect();
    Ok(serde_json::Value::Array(out))
}

#[cfg(test)]
mod tests;
pub(crate) mod pages;
pub(crate) mod rehome;

#[cfg(test)]
pub(crate) mod rights_tests;
#[cfg(test)]
mod desktop_tests;
#[cfg(test)]
mod rehome_tests;
#[cfg(test)]
mod outbox_tests;
#[cfg(test)]
mod flags_outbox_tests;
#[cfg(test)]
mod flags_subscribe_tests;
#[cfg(test)]
mod flags_org_tests;
#[cfg(test)]
mod k54_tests;
#[cfg(test)]
mod locate_tests;
#[cfg(test)]
mod read_tests;
#[cfg(test)]
mod subscribe_tests;
#[cfg(test)]
mod kept_tests;
#[cfg(test)]
mod send_tests;
#[cfg(test)]
mod ops_tests;
#[cfg(test)]
mod browse_tests;
#[cfg(test)]
mod picture_tests;
#[cfg(test)]
mod file_tests;
#[cfg(test)]
mod resend_tests;
#[cfg(test)]
mod upload_tests;
