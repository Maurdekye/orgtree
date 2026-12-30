//! Mail hub 2.11.0 feeds on the wire (feature `feeds`): the engine's own client of the feeds contract
//! (feeds-client-contract.md A1-A8 with contract-clarifications.md, which wins; K14: the engine implements the
//! contract itself and does not use the hub's client crate). Only `domain::hub_feeds` and its intake call this.
//!
//! Everything a hub says is parsed here into the types below, leniently: an item that does not parse is left out,
//! never guessed. Sequence numbers, sizes and revisions travel as decimal strings (A1); a number is taken too.

use chrono::{DateTime, Utc};
use serde_json::{json, Map, Value};

use super::HTTP;
use crate::domain::hub_feeds::{hub_key, HubSupport};
use crate::domain::hub_names::HubName;
use crate::engine::Engine;

/// A decimal string (or a JSON number) as an unsigned count, sequence or revision.
#[nolog]
pub(crate) fn dec(v: &Value) -> Option<u64> {
    match v {
        Value::String(s) if !s.is_empty() && s.len() <= 20 && s.bytes().all(|b| b.is_ascii_digit()) => s.parse().ok(),
        Value::Number(n) => n.as_u64(),
        _ => None,
    }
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
    /// posts of the page that could not be read (never dropped silently)
    pub unreadable: Vec<Unreadable>,
}

/// A known item of an answer that could not be read, with what of it could: the intake logs it with its feed, and
/// its range is never claimed as covered, so a later read fetches it again (lead review m384fcf8fc57f).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Unreadable {
    /// `post`, `removed`, `reactions`, or `file` (with its post's id and sequence; the post itself was read); in a
    /// list, `feed` (with its id when it has one) or `subscriber`
    pub kind: &'static str,
    pub id: Option<String>,
    pub seq: Option<u64>,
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
    /// known changes that could not be read (an unknown kind is skipped, A7)
    pub unreadable: Vec<Unreadable>,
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
    /// posts of `posts` that could not be read
    pub unreadable: Vec<Unreadable>,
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
    /// known hints whose feed could not be read: the intake drains every feed of the org on that hub
    pub unreadable: u32,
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
    let subscribed = v["mode"] == "subscribe";
    WState {
        subscribed,
        listed: v["listed"].as_bool().unwrap_or(false),
        rev: dec(&v["rev"]).unwrap_or(0),
        read_rev: dec(&v["read_rev"]).unwrap_or(0),
        start: if subscribed { dec(&v["start"]) } else { None },
        last_inspected_at: ts(&v["last_inspected_at"]),
        last_seen_post: text(&v["last_seen_post"]),
    }
}

/// A feed list's `items` (A3 List), with the rows that could not be read (lead meea0a9c08b6c).
#[nolog]
pub(crate) fn parse_list(v: &Value) -> (Vec<WFeed>, Vec<Unreadable>) {
    let (mut out, mut lost) = (Vec::new(), Vec::new());
    for f in v["items"].as_array().into_iter().flatten() {
        match parse_feed(f) {
            Some(feed) => out.push(feed),
            None => lost.push(Unreadable { kind: "feed", id: text(&f["id"]).filter(|s| !s.is_empty()), seq: None }),
        }
    }
    (out, lost)
}

/// A subscriber list's `items` as (from, author_ref), with the rows that could not be read (lead meea0a9c08b6c).
#[nolog]
pub(crate) fn parse_subscribers(v: &Value) -> (Vec<(String, Option<String>)>, Vec<Unreadable>) {
    let (mut out, mut lost) = (Vec::new(), Vec::new());
    for i in v["items"].as_array().into_iter().flatten() {
        match text(&i["from"]).filter(|s| !s.is_empty()) {
            Some(from) => out.push((from, text(&i["author_ref"]).filter(|s| !s.is_empty()))),
            None => lost.push(Unreadable { kind: "subscriber", id: None, seq: None }),
        }
    }
    (out, lost)
}

#[nolog]
pub(crate) fn parse_feed(v: &Value) -> Option<WFeed> {
    Some(WFeed {
        id: slug(&v["id"])?,
        name: text(&v["name"]),
        name_at: ts(&v["name_at"]),
        name_by: text(&v["name_by"]),
        picture_at: ts(&v["picture_at"]),
        state: parse_state(&v["state"]),
    })
}

#[nolog]
pub(crate) fn parse_file(v: &Value) -> Option<WFile> {
    Some(WFile {
        id: text(&v["id"]).filter(|s| !s.is_empty())?,
        name: text(&v["name"])?,
        bytes: dec(&v["bytes"])?,
        mime: text(&v["mime"]).unwrap_or_else(|| "application/octet-stream".to_string()),
        sha256: text(&v["sha256"])?,
    })
}

#[nolog]
pub(crate) fn parse_reactions(v: &Value) -> Vec<WReaction> {
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(|r| {
            Some(WReaction {
                emoji: text(&r["emoji"]).filter(|e| !e.is_empty() && e.len() <= 64)?,
                count: dec(&r["count"]).and_then(|n| u32::try_from(n).ok())?,
                actors: r["actors"].as_array().into_iter().flatten().filter_map(|a| text(a)).collect(),
            })
        })
        .collect()
}

/// A post, or None when it can't be read; a file of it that can't be read is added to `lost` (kind `file`, with the
/// post's id and sequence), never dropped silently (lead m9469b043260f).
#[nolog]
pub(crate) fn parse_post(v: &Value, lost: &mut Vec<Unreadable>) -> Option<WPost> {
    let mut files = Vec::new();
    let mut bad = 0usize;
    for f in v["files"].as_array().into_iter().flatten() {
        match parse_file(f) {
            Some(f) => files.push(f),
            None => bad += 1,
        }
    }
    let post = WPost {
        id: text(&v["id"]).filter(|s| !s.is_empty())?,
        seq: dec(&v["seq"])?,
        from: text(&v["from"]).filter(|s| !s.is_empty())?,
        author_ref: text(&v["author_ref"]),
        at: ts(&v["at"])?,
        body: text(&v["body"]).unwrap_or_default(),
        body_bytes: dec(&v["body_bytes"]),
        reply_to: text(&v["reply_to"]).filter(|s| !s.is_empty()),
        files,
        reactions: parse_reactions(&v["reactions"]),
        read: v["read"].as_bool(),
    };
    lost.extend((0..bad).map(|_| Unreadable { kind: "file", id: Some(post.id.clone()), seq: Some(post.seq) }));
    Some(post)
}

/// What of an unreadable item could be read.
#[nolog]
fn unreadable(kind: &'static str, v: &Value) -> Unreadable {
    Unreadable { kind, id: text(&v["id"]).filter(|s| !s.is_empty()), seq: dec(&v["seq"]) }
}

#[nolog]
fn posts(v: &Value, lost: &mut Vec<Unreadable>) -> Vec<WPost> {
    let mut out = Vec::new();
    for p in v.as_array().into_iter().flatten() {
        match parse_post(p, lost) {
            Some(post) => out.push(post),
            None => lost.push(unreadable("post", p)),
        }
    }
    out
}

/// Log what an answer left out, with the hub and the feed (warn: a post or a withdrawal the org did not get).
#[nolog]
pub(crate) fn log_unreadable(hub: &str, feed: &str, what: &str, lost: &[Unreadable]) {
    for u in lost {
        tracing::warn!(hub = %hub, feed = %feed, kind = u.kind, id = ?u.id, seq = ?u.seq, "feeds: a {what} held a {} that could not be read; it was left out", u.kind);
    }
}

#[nolog]
pub(crate) fn parse_page(v: &Value) -> Option<WPage> {
    let mut lost = Vec::new();
    Some(WPage {
        posts: posts(&v["posts"], &mut lost),
        more: dec(&v["more"])?,
        more_unread: dec(&v["more_unread"])?,
        newer: dec(&v["newer"]),
        newer_unread: dec(&v["newer_unread"]),
        before_cursor: text(&v["before_cursor"]).filter(|s| !s.is_empty()),
        unread_cursor: text(&v["unread_cursor"]).filter(|s| !s.is_empty()),
        unreadable: lost,
    })
}

#[nolog]
pub(crate) fn parse_delivery(v: &Value) -> Option<WDelivery> {
    let mut changes = Vec::new();
    let mut lost = Vec::new();
    for c in v["changes"].as_array().into_iter().flatten() {
        match c["type"].as_str().unwrap_or("") {
            "post" => match parse_post(&c["post"], &mut lost) {
                Some(p) => changes.push(WChange::Post(p)),
                None => lost.push(unreadable("post", &c["post"])),
            },
            "removed" => match text(&c["post"]["id"]).filter(|s| !s.is_empty()) {
                Some(post_id) => changes.push(WChange::Removed { post_id, seq: dec(&c["post"]["seq"]) }),
                None => lost.push(unreadable("removed", &c["post"])),
            },
            "reactions" => match text(&c["post_id"]).filter(|s| !s.is_empty()) {
                Some(post_id) => changes.push(WChange::Reactions { post_id, reactions: c.get("reactions").filter(|r| r.is_array()).map(parse_reactions) }),
                None => lost.push(Unreadable { kind: "reactions", id: None, seq: None }),
            },
            "name" => changes.push(WChange::Name { at: ts(&c["at"]) }),
            "picture" => changes.push(WChange::Picture { revision: text(&c["revision"]), at: ts(&c["at"]) }),
            // a kind this engine doesn't know (A7)
            _ => {}
        }
    }
    let truncated = v["truncated"].as_bool().unwrap_or(false);
    Some(WDelivery {
        changes,
        cursor: text(&v["cursor"])?,
        more: v["more"].as_bool().unwrap_or(false) || truncated,
        reset: v["reset"].as_bool().unwrap_or(false),
        truncated,
        unreadable: lost,
    })
}

#[nolog]
pub(crate) fn parse_head(v: &Value) -> Option<WHead> {
    Some(WHead { feed: parse_feed(&v["feed"])?, head: dec(&v["head"])?, changes: text(&v["changes"]).unwrap_or_default(), now: ts(&v["now"]) })
}

#[nolog]
pub(crate) fn parse_sent(v: &Value) -> Option<WSent> {
    let mut lost = Vec::new();
    Some(WSent {
        feed_id: slug(&v["feed_id"])?,
        post_id: text(&v["post_id"]).filter(|s| !s.is_empty())?,
        seq: dec(&v["seq"])?,
        at: ts(&v["at"])?,
        created: v["created"].as_bool().unwrap_or(false),
        duplicate: v["duplicate"].as_bool().unwrap_or(false),
        unread: dec(&v["unread"]),
        posts: v.get("posts").filter(|p| p.is_array()).map(|p| posts(p, &mut lost)),
        more: dec(&v["more"]),
        more_unread: dec(&v["more_unread"]),
        unreadable: lost,
    })
}

#[nolog]
pub(crate) fn parse_news(v: &Value) -> Option<WNews> {
    let mut changes = Vec::new();
    let mut unreadable = 0u32;
    for c in v["changes"].as_array().into_iter().flatten() {
        let hint = match c["type"].as_str().unwrap_or("") {
            "dirty" => Hint::Dirty,
            "refresh" => Hint::Refresh,
            "state" => Hint::State,
            "gone" => Hint::Gone,
            // a kind this engine doesn't know (A7)
            _ => continue,
        };
        match slug(&c["feed_id"]) {
            Some(f) => changes.push((f, hint)),
            None => unreadable += 1,
        }
    }
    Some(WNews { cursor: text(&v["cursor"])?, changes, more: v["more"].as_bool().unwrap_or(false), reset: v["reset"].as_bool().unwrap_or(false), unreadable })
}

/// A refusal's envelope, whatever the hub put in it (an older route's `{"detail"}` included).
#[nolog]
pub(crate) fn parse_error(status: u16, v: &Value) -> WError {
    let default = match status {
        400 => "feed_malformed",
        401 => "identity_required",
        403 => "feed_forbidden",
        404 => "feed_not_found",
        405 => "method_not_allowed",
        409 => "feed_conflict",
        410 => "feed_gone",
        413 => "feed_too_large",
        416 => "feed_range",
        422 => "feed_invalid",
        503 => "feed_unavailable",
        _ => "",
    };
    WError {
        status,
        code: text(&v["code"]).filter(|c| !c.is_empty()).unwrap_or_else(|| default.to_string()),
        reason: text(&v["reason"]),
        rev: text(&v["rev"]),
        detail: text(&v["detail"]).map(|d| crate::util::gist(&d, 300)).unwrap_or_else(|| format!("HTTP {status}")),
    }
}

// ------------------------------------------------------------ requests

/// The `Idempotency-Key` header that `read` and `subscribe` require (A1, K16); other mutations carry `op`.
pub(crate) const IDEMPOTENCY_KEY: &str = "Idempotency-Key";

/// Who asks, on which hub: the common selector of every feed request (A1). `slug` is the org's identity on the hub,
/// `hub_id` the hub's own id, both in the same place as the request's other fields (query or JSON).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Sel<'a> {
    pub slug: &'a str,
    pub hub_id: &'a str,
}

/// The text of a post: inline, or a staged upload of long text (A3 `body_part`).
#[derive(Clone, Copy, Debug)]
pub(crate) enum Text<'a> {
    Body(&'a str),
    Part(&'a str),
}

/// A post to send (A3). `create` is Some on a first post (`create_if_missing`), with the initial name if any.
/// Orgtree never forwards `return_unread` under the org's identity (A4 "Orgtree send result"), so it has none.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SendReq<'a> {
    pub feed: &'a str,
    pub op: &'a str,
    pub text: Option<Text<'a>>,
    pub reply_to: Option<&'a str>,
    pub files: &'a [String],
    pub create: Option<Option<&'a str>>,
}

/// The query of `GET /api/feeds` (A3; booleans only when true, K8).
#[nolog]
pub(crate) fn list_query(s: Sel<'_>, q: Option<&str>, mine: bool, limit: Option<u32>, cursor: Option<&str>) -> Vec<(&'static str, String)> {
    let mut out = selector_query(s);
    if let Some(q) = q {
        out.push(("q", q.to_string()));
    }
    if mine {
        out.push(("mine", "true".into()));
    }
    page_query(&mut out, limit, cursor);
    out
}

#[nolog]
fn selector_query(s: Sel<'_>) -> Vec<(&'static str, String)> {
    vec![("slug", s.slug.to_string()), ("hub_id", s.hub_id.to_string())]
}

#[nolog]
fn page_query(out: &mut Vec<(&'static str, String)>, limit: Option<u32>, cursor: Option<&str>) {
    if let Some(n) = limit {
        out.push(("limit", n.to_string()));
    }
    if let Some(c) = cursor {
        out.push(("cursor", c.to_string()));
    }
}

/// The selector and the feed of a JSON request.
#[nolog]
fn base(s: Sel<'_>, feed: &str) -> Map<String, Value> {
    let mut m = Map::new();
    m.insert("slug".into(), json!(s.slug));
    m.insert("hub_id".into(), json!(s.hub_id));
    m.insert("feed_id".into(), json!(feed));
    m
}

/// The query of `GET /api/feeds/resolve` and `GET /api/feeds/picture`.
#[nolog]
pub(crate) fn feed_query(s: Sel<'_>, feed: &str) -> Vec<(&'static str, String)> {
    let mut out = selector_query(s);
    out.push(("feed_id", feed.to_string()));
    out
}

/// The query of `GET /api/feeds/subscribers`.
#[nolog]
pub(crate) fn subscribers_query(s: Sel<'_>, feed: &str, limit: Option<u32>, cursor: Option<&str>) -> Vec<(&'static str, String)> {
    let mut out = feed_query(s, feed);
    page_query(&mut out, limit, cursor);
    out
}

/// `POST /api/feeds/name`; None clears with an explicit null (K10).
#[nolog]
pub(crate) fn name_body(s: Sel<'_>, feed: &str, name: Option<&str>, op: &str) -> Value {
    let mut m = base(s, feed);
    m.insert("name".into(), json!(name));
    m.insert("op".into(), json!(op));
    Value::Object(m)
}

/// `POST /api/feeds/send`.
#[nolog]
pub(crate) fn send_body(s: Sel<'_>, r: SendReq<'_>) -> Value {
    let mut m = base(s, r.feed);
    m.insert("op".into(), json!(r.op));
    match r.text {
        Some(Text::Body(b)) => {
            m.insert("body".into(), json!(b));
        }
        Some(Text::Part(id)) => {
            m.insert("body_part".into(), json!(id));
        }
        None => {}
    }
    if let Some(p) = r.reply_to {
        m.insert("reply_to".into(), json!(p));
    }
    if !r.files.is_empty() {
        m.insert("files".into(), json!(r.files));
    }
    if let Some(name) = r.create {
        m.insert("create_if_missing".into(), json!(true));
        if let Some(n) = name {
            m.insert("name".into(), json!(n));
        }
    }
    Value::Object(m)
}

/// `POST /api/feeds/remove` (A3): the org's own post, with the caller's op.
#[nolog]
pub(crate) fn remove_body(s: Sel<'_>, feed: &str, post_id: &str, op: &str) -> Value {
    let mut m = base(s, feed);
    m.insert("post_id".into(), json!(post_id));
    m.insert("op".into(), json!(op));
    Value::Object(m)
}

/// `POST /api/feeds/reactions` (A3): `add` or `remove` one emoji, with the caller's op.
#[nolog]
pub(crate) fn react_body(s: Sel<'_>, feed: &str, post_id: &str, add: bool, emoji: &str, op: &str) -> Value {
    let mut m = base(s, feed);
    m.insert("post_id".into(), json!(post_id));
    m.insert("action".into(), json!(if add { "add" } else { "remove" }));
    m.insert("emoji".into(), json!(emoji));
    m.insert("op".into(), json!(op));
    Value::Object(m)
}

/// `POST /api/feeds/picture` (A3, K10): standard base64 PNG data, or an explicit null to clear.
#[nolog]
pub(crate) fn picture_body(s: Sel<'_>, feed: &str, op: &str, data: Option<&str>) -> Value {
    let mut m = base(s, feed);
    m.insert("op".into(), json!(op));
    m.insert("data".into(), data.map(|d| json!(d)).unwrap_or(Value::Null));
    Value::Object(m)
}

/// `POST /api/feeds/read` (the retry key goes in the header).
#[nolog]
pub(crate) fn read_body(s: Sel<'_>, feed: &str, cursor: Option<&str>, unread_only: bool, limit: Option<u32>) -> Value {
    let mut m = base(s, feed);
    if let Some(c) = cursor {
        m.insert("cursor".into(), json!(c));
    }
    m.insert("unread_only".into(), json!(unread_only));
    if let Some(n) = limit {
        m.insert("limit".into(), json!(n));
    }
    Value::Object(m)
}

/// `POST /api/feeds/subscribe` (the retry key goes in the header). The org's own subscription is `limit: Some(0)`
/// (A4: one hub subscription with limit 0 while any agent subscribes).
#[nolog]
pub(crate) fn subscribe_body(s: Sel<'_>, feed: &str, unread_only: Option<bool>, limit: Option<u32>) -> Value {
    let mut m = base(s, feed);
    if let Some(u) = unread_only {
        m.insert("unread_only".into(), json!(u));
    }
    if let Some(n) = limit {
        m.insert("limit".into(), json!(n));
    }
    Value::Object(m)
}

/// `POST /api/feeds/state` (A4 with K28): `if_rev` always, as a decimal string (0 with no state yet); `off`
/// unsubscribes; `listed` changes the row. The hub alone knows whether `listed: false` ends off (K28), so it is not
/// refused here.
#[nolog]
pub(crate) fn state_body(s: Sel<'_>, feed: &str, op: &str, if_rev: u64, off: bool, listed: Option<bool>) -> Value {
    let mut m = base(s, feed);
    m.insert("op".into(), json!(op));
    m.insert("if_rev".into(), json!(if_rev.to_string()));
    if off {
        m.insert("mode".into(), json!("off"));
    }
    if let Some(l) = listed {
        m.insert("listed".into(), json!(l));
    }
    Value::Object(m)
}

/// `POST /api/feeds/delivery` (A4 with K5): `rev` and `cursor` always, an empty cursor at the subscription's start.
#[nolog]
pub(crate) fn delivery_body(s: Sel<'_>, feed: &str, rev: u64, cursor: &str, limit: Option<u32>) -> Value {
    let mut m = base(s, feed);
    m.insert("rev".into(), json!(rev.to_string()));
    m.insert("cursor".into(), json!(cursor));
    if let Some(n) = limit {
        m.insert("limit".into(), json!(n));
    }
    Value::Object(m)
}

/// `POST /api/feeds/mark_read` (A4 with K9): exact ids (1 to 100) and/or `through`, and/or `inspected`.
#[nolog]
pub(crate) fn mark_read_body(s: Sel<'_>, feed: &str, op: &str, ids: &[String], through: Option<u64>, inspected: bool) -> Value {
    let mut m = base(s, feed);
    m.insert("op".into(), json!(op));
    if !ids.is_empty() {
        m.insert("ids".into(), json!(ids));
    }
    if let Some(t) = through {
        m.insert("through".into(), json!(t.to_string()));
    }
    if inspected {
        m.insert("inspected".into(), json!(true));
    }
    Value::Object(m)
}

// ------------------------------------------------------------ calls

/// ALL the org's hubs as feed mentions name them (K18), by hub row: also those that are down or turned off, with their
/// last known names, and those never known (`HubName::unknown`). A mention must not change with a connection, nor pass
/// over a second hub with the same name. The computer's own hub counts once the org was on it: until then the desktop
/// hides it, and no mention can mean it. Read from memory alone.
#[nolog]
pub(crate) fn org_hub_rows(engine: &Engine, org_id: i64) -> Vec<(String, HubName)> {
    let mut rows: std::collections::BTreeMap<String, HubName> =
        engine.net.hub_names.pin().iter().filter(|((o, _), _)| *o == org_id).map(|((_, id), n)| (id.clone(), n.clone())).collect();
    let parts = engine.net.parts.load_full();
    if let Some(p) = parts.iter().find(|p| p.org_id == org_id) {
        for (id, _) in p.hubs.iter().filter(|(id, _)| id != super::LOCAL_HUB_ID || p.registered.contains(id) || rows.contains_key(id)).cloned().collect::<Vec<_>>() {
            let name = hub_name(engine, org_id, &id);
            rows.insert(id, name);
        }
    }
    rows.into_iter().collect()
}

/// `org_hub_rows` without the rows.
#[nolog]
pub(crate) fn org_hubs(engine: &Engine, org_id: i64) -> Vec<HubName> {
    org_hub_rows(engine, org_id).into_iter().map(|(_, n)| n).collect()
}

/// The org's hub row `hub` as mentions name it, as last known.
#[nolog]
pub(crate) fn hub_name(engine: &Engine, org_id: i64, hub: &str) -> HubName {
    let kept = engine.net.hub_names.pin().get(&(org_id, hub.to_string())).cloned().unwrap_or_else(|| HubName::unknown(""));
    match engine.net.presence.hub_id_read(org_id, hub) {
        // another hub at this row's address now: what was kept is not its name
        Some(id) if kept.hub_id != id => HubName::unknown(&id),
        _ => kept,
    }
}

/// The hub with this id as last known on any of the org's hub rows, else its id alone, its names unknown.
#[nolog]
pub(crate) fn known_hub(engine: &Engine, org_id: i64, hub_id: &str) -> HubName {
    let key = hub_key(hub_id);
    let names = engine.net.hub_names.pin();
    let found = names.iter().find(|((o, _), n)| *o == org_id && !n.unknown && hub_key(&n.hub_id) == key).map(|(_, n)| n.clone());
    found.unwrap_or_else(|| HubName::unknown(hub_id))
}

/// Keep what a hub's `/healthz` says of its names (`net.hub_names`, and `ot.orgs.net -> 'hub_names'` for the time after
/// a restart while the hub is down). True when it changed.
#[logged]
pub(crate) async fn keep_hub_name(engine: &Engine, org_id: i64, hub: &str, health: &Value) -> bool {
    let key = (org_id, hub.to_string());
    let before = engine.net.hub_names.pin().get(&key).cloned();
    let now = HubName::of_health(health, before.as_ref());
    if before.as_ref() == Some(&now) {
        return false;
    }
    engine.net.hub_names.pin().insert(key, now.clone());
    let saved = async {
        engine.db.get().await?.execute(
            "UPDATE ot.orgs SET net = jsonb_set(
                CASE WHEN jsonb_typeof(net->'hub_names') = 'object' THEN net ELSE coalesce(net, '{}'::jsonb) || '{\"hub_names\":{}}' END,
                ARRAY['hub_names', $2], $3, true)
              WHERE id = $1",
            &[&org_id, &hub, &now.to_json()],
        ).await?;
        anyhow::Ok(())
    };
    if let Err(e) = saved.await {
        tracing::warn!(org = org_id, hub, error = %format!("{e:#}"), "a mail hub's short name could not be saved; it is read again at the next connection");
    }
    true
}

/// The org's hub rows as saved (`net`): the names kept before a restart for those nothing was read of yet, and
/// `HubName::unknown` where none were. A row the org no longer has is left out. The desktop's feed rows carry mentions
/// made from these names, so a name that came, went or changed (true) tells it to read again; the same list says nothing.
#[nolog]
pub(crate) fn load_hub_names(engine: &Engine, org_id: i64, net: &Value) -> bool {
    let mut news = false;
    let rows = |id: &str| net["hubs"].as_array().is_some_and(|a| a.iter().any(|h| h["id"] == id));
    let names = engine.net.hub_names.pin();
    let addresses = engine.net.hub_addresses.pin();
    for (id, address) in net["hubs"].as_array().into_iter().flatten().filter_map(|h| Some((h["id"].as_str()?, h["address"].as_str().unwrap_or("").trim()))) {
        let key = (org_id, id.to_string());
        if !address.is_empty() && addresses.get(&key).is_none_or(|a| a != address) {
            addresses.insert(key.clone(), address.to_string());
        }
        if names.get(&key).is_some_and(|n| !n.unknown) {
            continue;
        }
        let now = match net["hub_names"].get(id) {
            Some(v) => HubName::of_health(v, None),
            None if id == super::LOCAL_HUB_ID && !net["state"][id]["registered_at"].is_string() => continue,
            None => HubName::unknown(""),
        };
        if names.get(&key) != Some(&now) {
            names.insert(key, now);
            news = true;
        }
    }
    let gone: Vec<(i64, String)> = names.iter().filter(|((o, id), _)| *o == org_id && !rows(id)).map(|(k, _)| k.clone()).collect();
    for k in gone {
        news |= names.remove(&k).is_some();
        addresses.remove(&k);
    }
    if news {
        mentions_changed(engine, org_id);
    }
    news
}

/// The org's hubs as mentions name them changed: the hub rows and the feed rows are sent again.
#[nolog]
pub(super) fn mentions_changed(engine: &Engine, org_id: i64) {
    crate::changes::notify_id(engine, org_id, vec![crate::changes::Change::Net, crate::changes::Change::OrgInbox]);
}

/// The hubs, by `hub_key` (empty: its id isn't known), where the org knows an outside writer to be: a contact (`@net:<address>`, or the address
/// alone as a post names it) by its hubs' lists of people, another org on this computer (`@org:<slug>`) by the hubs
/// that org is on.
#[nolog]
pub(crate) fn writer_hubs(engine: &Engine, org_id: i64, from: &str) -> Vec<String> {
    let parts = engine.net.parts.load_full();
    if let Some(slug) = from.strip_prefix("@org:") {
        let Some(p) = parts.iter().find(|p| p.slug == slug) else { return Vec::new() };
        return org_hubs(engine, p.org_id).iter().map(|h| hub_key(&h.hub_id)).collect();
    }
    let peer = from.strip_prefix("@net:").unwrap_or(from);
    let Some(p) = parts.iter().find(|p| p.org_id == org_id) else { return Vec::new() };
    p.hubs
        .iter()
        .filter(|(id, addr)| super::payload::routes::reaches(engine, p, id, addr, peer))
        .map(|(id, _)| hub_key(&hub_name(engine, org_id, id).hub_id))
        .collect()
}

/// A hub's name in a refusal: the name it gave, else its address.
#[nolog]
pub(crate) fn label(engine: &Engine, org_id: i64, hub: &str) -> String {
    let parts = engine.net.parts.load_full();
    let addr = parts.iter().find(|p| p.org_id == org_id).and_then(|p| p.hubs.iter().find(|(h, _)| h == hub).map(|(_, a)| a.clone()))
        // turned off, or not taking part for another reason: never by the row's own id, which nobody knows
        .or_else(|| engine.net.hub_addresses.pin().get(&(org_id, hub.to_string())).cloned());
    match addr {
        Some(a) => format!("mail hub {}", engine.net.names.pin().get(&a).cloned().unwrap_or(a)),
        None => format!("mail hub {hub}"),
    }
}

/// Whether the org is connected to its hub row `hub` now.
#[nolog]
pub(crate) fn is_connected(engine: &Engine, org_id: i64, hub: &str) -> bool {
    let parts = engine.net.parts.load_full();
    parts.iter().any(|p| p.org_id == org_id && p.registered.contains(hub) && p.hubs.iter().any(|(h, _)| h == hub)) && super::connected(engine, org_id, hub)
}

/// What each of the org's enabled hubs says of feeds (`hub_feeds::hubs`): a connected hub's features are read from
/// its `/healthz` when due; one that is not connected says so, with what was last read of it.
#[logged]
pub(crate) async fn supports(engine: &Engine, org_id: i64) -> Vec<HubSupport> {
    let parts = engine.net.parts.load_full();
    let Some(p) = parts.iter().find(|p| p.org_id == org_id) else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(p.hubs.len());
    for (hid, addr) in &p.hubs {
        let up = p.registered.contains(hid) && super::connected(engine, org_id, hid);
        let f = if up { super::presence::hub_features_known(engine, org_id, hid, addr).await } else { engine.net.presence.features_read(org_id, hid) };
        let why = if !up {
            Some("not connected".to_string())
        } else if f.is_none() {
            Some("its features could not be read".to_string())
        } else {
            None
        };
        let name = hub_name(engine, org_id, hid);
        out.push(HubSupport {
            hub: hid.clone(),
            hub_id: Some(name.hub_id).filter(|s| !s.is_empty()),
            short_name: name.slug,
            former: name.former,
            names_unknown: name.unknown && !(hid == super::LOCAL_HUB_ID && !p.registered.contains(hid)),
            feeds: f.as_ref().map(|f| f.feeds),
            max_feed_history: f.as_ref().and_then(|f| f.max_feed_history),
            why,
        });
    }
    out
}

/// `supports`, and the org's hubs that take no part now: a mention that means one of them says so, and no other hub with
/// its short name is used instead (K18). The hub list is read as saved now: a hub added a moment ago counts before the
/// network pass has seen it. Nothing for an org that takes no part at all.
#[logged]
pub(crate) async fn supports_all(engine: &Engine, org_id: i64) -> Vec<HubSupport> {
    let saved = async { anyhow::Ok(engine.db.get().await?.query_opt("SELECT net FROM ot.orgs WHERE id = $1", &[&org_id]).await?.map(|r| r.get::<_, Value>(0))) };
    match saved.await {
        Ok(Some(net)) => {
            load_hub_names(engine, org_id, &net);
        }
        Ok(None) => {}
        Err(e) => tracing::warn!(org = org_id, error = %format!("{e:#}"), "feeds: the saved hub list could not be read; the last pass's is used"),
    }
    let mut out = supports(engine, org_id).await;
    if !out.is_empty() {
        for (hub, name) in org_hub_rows(engine, org_id) {
            if !out.iter().any(|h| h.hub == hub) {
                out.push(HubSupport {
                    hub,
                    hub_id: Some(name.hub_id).filter(|s| !s.is_empty()),
                    short_name: name.slug,
                    former: name.former,
                    names_unknown: name.unknown,
                    feeds: None,
                    max_feed_history: None,
                    why: Some("turned off for this organization now".to_string()),
                });
            }
        }
    }
    out
}

/// The hub for feed calls on the org's hub row `hub`, or the refusal that says why it can't be used now (an older
/// hub is refused here, before any feed route is asked: contract A7).
#[logged]
pub(crate) async fn hub(engine: &Engine, org_id: i64, hub: &str) -> anyhow::Result<Hub> {
    let parts = engine.net.parts.load_full();
    let Some(p) = parts.iter().find(|p| p.org_id == org_id) else {
        crate::refuse!(Unprocessable, "no mail hub is connected for this organization (its org mailbox is closed, or no hub is enabled)");
    };
    let name = label(engine, org_id, hub);
    let Some((_, addr)) = p.hubs.iter().find(|(h, _)| h == hub) else {
        crate::refuse!(NotFound, "{name} is not one of this organization's mail hubs");
    };
    if !(p.registered.contains(hub) && super::connected(engine, org_id, hub)) {
        crate::refuse!(Unprocessable, "{name} is not connected now; try again when it is");
    }
    match super::presence::hub_features_known(engine, org_id, hub, addr).await {
        Some(f) if f.feeds => {}
        Some(_) => crate::refuse!(Unprocessable, "{name} has no feeds: feeds need Mail hub 2.11.0 or later"),
        None => crate::refuse!(Unprocessable, "{name} could not be asked what it supports; try again"),
    }
    let Some(id) = engine.net.presence.hub_id_read(org_id, hub) else {
        crate::refuse!(Unprocessable, "{name} did not report its id, which feeds need");
    };
    Ok(Hub::new(hub, &id, addr, &p.net_slug, &p.auth()))
}

/// One feed call through the engine's transport (the org's isolation gate, hub tokens), and its answer.
#[nolog]
pub(crate) async fn call(engine: &Engine, org_id: i64, req: reqwest::RequestBuilder) -> anyhow::Result<Answer> {
    let resp = super::request(engine, &[org_id], req).await?;
    answer(resp).await
}

/// A hub's refusal in the words the tool shows, by its status (A7): the hub's own detail with its name.
#[nolog]
pub(crate) fn refusal(name: &str, e: &WError) -> anyhow::Error {
    use crate::domain::UserError;
    let text = format!("{name} refused: {} ({})", e.detail, e.code);
    anyhow::Error::new(match e.status {
        400 | 413 | 416 | 422 => UserError::BadRequest(text),
        401 | 403 => UserError::Forbidden(text),
        404 | 410 => UserError::NotFound(text),
        409 => UserError::Conflict(text),
        _ => UserError::Unprocessable(text),
    })
}

/// `GET /api/feeds/resolve` (A3): the feed and its head, or None when the hub has no such feed (404). Creates,
/// subscribes and marks nothing.
#[logged]
pub(crate) async fn resolve(engine: &Engine, org_id: i64, h: &Hub, slug: &str) -> anyhow::Result<Option<WHead>> {
    match call(engine, org_id, h.get(&HTTP, "/api/feeds/resolve", &feed_query(h.sel(), slug))).await? {
        Answer::Ok(v) => Ok(Some(parse_head(&v).ok_or_else(|| anyhow::anyhow!("feeds: the resolve answer of {} could not be read", h.hub))?)),
        Answer::Refused(e) if e.status == 404 => Ok(None),
        Answer::Refused(e) => Err(refusal(&label(engine, org_id, &h.hub), &e)),
    }
}

/// Feed news on the poll (A6), opt-in: a member org is asked about when its hub here lists `feeds` and it holds a
/// subscription on that hub row (joining, on or leaving), as `feeds: {address: cursor}` (`""` at the start). The
/// poll of a hub without feeds, or of members without subscriptions, is today's poll, byte for byte. Returns the
/// members asked, as (org, hub row, address), for `heard`.
#[logged]
pub(crate) async fn attach_poll(engine: &Engine, members: &[(super::Part, String)], addr: &str, ask: &mut Option<Value>) -> Vec<(i64, String, String)> {
    let Some((first, first_hid)) = members.first() else {
        return Vec::new();
    };
    if !super::presence::hub_features_known(engine, first.org_id, first_hid, addr).await.is_some_and(|f| f.feeds) {
        return Vec::new();
    }
    let orgs: Vec<i64> = members.iter().map(|(p, _)| p.org_id).collect();
    let Ok(c) = engine.db.get().await else {
        return Vec::new();
    };
    let Ok(rows) = c
        .query(
            "SELECT DISTINCT f.org_id, f.hub, coalesce(n.cursor, '')
               FROM ot.hub_feed_org_subs o JOIN ot.hub_feeds f ON f.id = o.feed_id
               LEFT JOIN ot.hub_feed_news n ON n.org_id = f.org_id AND n.hub = f.hub
              WHERE f.org_id = ANY($1)",
            &[&orgs],
        )
        .await
    else {
        return Vec::new();
    };
    let mut map = Map::new();
    let mut asked = Vec::new();
    for (p, hid) in members {
        if let Some(r) = rows.iter().find(|r| r.get::<_, i64>(0) == p.org_id && r.get::<_, String>(1) == *hid) {
            map.insert(p.net_slug.clone(), json!(r.get::<_, String>(2)));
            asked.push((p.org_id, hid.clone(), p.net_slug.clone()));
        }
    }
    if asked.is_empty() {
        return asked;
    }
    let body = ask.get_or_insert_with(|| json!({}));
    if let Some(o) = body.as_object_mut() {
        o.insert("feeds".into(), Value::Object(map));
    }
    asked
}

/// The feed news a poll answered for the members asked (`attach_poll`): noted for each before its cursor moves
/// (`hub_feed_intake::note_news`), and the net pass kicked to drain what became due. True when a member's news
/// said there is more at once.
#[logged]
pub(crate) async fn heard(engine: &Engine, data: &Value, asked: &[(i64, String, String)]) -> bool {
    let mut more = false;
    let mut due = false;
    for (org, hub, address) in asked {
        let v = &data["feeds"][address.as_str()];
        if v.is_null() {
            continue;
        }
        let Some(news) = parse_news(v) else {
            tracing::warn!(org, hub = %hub, "feeds: a poll's feed news could not be read; its cursor stays");
            continue;
        };
        more |= news.more;
        let noted = async {
            let mut c = engine.db.get().await?;
            let tx = c.transaction().await?;
            crate::domain::hub_feed_intake::note_news(&tx, *org, hub, &news).await?;
            tx.commit().await?;
            anyhow::Ok(())
        }
        .await;
        match noted {
            Ok(()) => due |= news.reset || news.unreadable > 0 || !news.changes.is_empty(),
            Err(err) => tracing::warn!(org, hub = %hub, error = %format!("{err:#}"), "feeds: feed news could not be noted; its cursor stays"),
        }
    }
    if due {
        super::kick(engine);
    }
    more
}

/// The hub's own id for the org's hub row, as its `/healthz` last said. Read from memory alone.
#[nolog]
pub(crate) fn hub_id(engine: &Engine, org_id: i64, hub: &str) -> Option<String> {
    engine.net.presence.hub_id_read(org_id, hub)
}

/// How long a whole-file transfer may go without a byte before it is given up (no fixed total limit: a file may be
/// up to the hub's largest).
pub(crate) const IDLE: std::time::Duration = std::time::Duration::from_secs(60);

/// `GET /api/feeds/files/{id}` (A3 Download): the bytes into `to`, at most `max`, each chunk within `IDLE` of the
/// last. Returns the count and the SHA-256 of what came, or the hub's refusal.
#[logged]
#[allow(clippy::too_many_arguments)]
pub(crate) async fn download(
    engine: &Engine,
    org_id: i64,
    h: &Hub,
    feed: &str,
    post_id: &str,
    file_id: &str,
    to: &std::path::Path,
    max: u64,
) -> anyhow::Result<Result<(u64, String), WError>> {
    use futures::StreamExt;
    use sha2::Digest;
    use tokio::io::AsyncWriteExt;
    anyhow::ensure!(
        !file_id.is_empty() && file_id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'.'),
        "feeds: a file id that can't go in a path: {}",
        crate::util::gist(file_id, 40)
    );
    let mut q = feed_query(h.sel(), feed);
    q.push(("post_id", post_id.to_string()));
    let resp = super::request(engine, &[org_id], h.get_open(&HTTP, &format!("/api/feeds/files/{file_id}"), &q)).await?;
    let status = resp.status().as_u16();
    if status != 200 {
        // through the bounded reader of every answer (lead meea0a9c08b6c); a silent hub leaves the status's default
        return match tokio::time::timeout(IDLE, answer(resp)).await {
            Ok(Ok(Answer::Refused(err))) => Ok(Err(err)),
            Ok(Ok(Answer::Ok(_))) | Err(_) => Ok(Err(parse_error(status, &Value::Null))),
            Ok(Err(err)) => Err(err),
        };
    }
    anyhow::ensure!(resp.content_length().is_none_or(|n| n <= max), "feeds: the file is larger than its post says");
    let mut file = tokio::fs::File::create(to).await?;
    let mut hasher = sha2::Sha256::new();
    let mut n = 0u64;
    let mut stream = resp.bytes_stream();
    loop {
        let next = tokio::time::timeout(IDLE, stream.next()).await.map_err(|_| anyhow::anyhow!("feeds: the hub sent nothing of the file for {} s", IDLE.as_secs()))?;
        let Some(chunk) = next else { break };
        let chunk = chunk?;
        n += chunk.len() as u64;
        anyhow::ensure!(n <= max, "feeds: the file is larger than its post says");
        hasher.update(&chunk);
        file.write_all(&chunk).await?;
    }
    file.flush().await?;
    file.sync_all().await?;
    Ok(Ok((n, hex::encode(hasher.finalize()))))
}

/// What an upload sends: a file streamed from disk, or bytes in memory (a long text's `body_part`).
pub(crate) enum Source {
    File(std::path::PathBuf),
    Bytes(Vec<u8>),
}

/// `POST /api/feeds/files` (A3 Upload): stage one file for this feed under the post's key `op`, with its name, size,
/// digest and type (and `create_if_missing` for a first post). No total time limit: the transfer is given up after
/// `IDLE` without progress. Returns the staged file's id, or the hub's refusal.
#[logged]
#[allow(clippy::too_many_arguments)]
pub(crate) async fn upload(
    engine: &Engine,
    org_id: i64,
    h: &Hub,
    feed: &str,
    op: &str,
    name: &str,
    source: Source,
    size: u64,
    sha256: &str,
    mime: &str,
    create: bool,
) -> anyhow::Result<Result<String, WError>> {
    use futures::StreamExt;
    use std::sync::atomic::{AtomicU64, Ordering};
    let mut q = feed_query(h.sel(), feed);
    q.extend([("op", op.to_string()), ("name", name.to_string()), ("bytes", size.to_string()), ("sha256", sha256.to_string()), ("mime", mime.to_string())]);
    if create {
        q.push(("create_if_missing", "true".into()));
    }
    let started = std::time::Instant::now();
    let progress = std::sync::Arc::new(AtomicU64::new(0));
    let body = match source {
        Source::Bytes(b) => reqwest::Body::from(b),
        Source::File(p) => {
            let file = tokio::fs::File::open(&p).await?;
            let seen = progress.clone();
            reqwest::Body::wrap_stream(tokio_util::io::ReaderStream::new(file).map(move |chunk| {
                seen.store(started.elapsed().as_millis() as u64, Ordering::Relaxed);
                chunk
            }))
        }
    };
    let req = HTTP
        .post(format!("{}/api/feeds/files", h.addr))
        .query(&q)
        .header("X-Org-Auth", &h.auth)
        .header(reqwest::header::CONTENT_TYPE, "application/octet-stream")
        .header(reqwest::header::CONTENT_LENGTH, size)
        .body(body);
    let orgs = [org_id];
    let sending = super::request(engine, &orgs, req);
    tokio::pin!(sending);
    let resp = loop {
        tokio::select! {
            r = &mut sending => break r?,
            _ = tokio::time::sleep(std::time::Duration::from_secs(5)) => {
                let last = std::time::Duration::from_millis(progress.load(Ordering::Relaxed));
                anyhow::ensure!(started.elapsed().saturating_sub(last) < IDLE, "feeds: the hub took nothing of {name} for {} s", IDLE.as_secs());
            }
        }
    };
    match answer(resp).await? {
        Answer::Ok(v) => Ok(Ok(v["file"]["id"].as_str().filter(|s| !s.is_empty()).map(str::to_string).ok_or_else(|| anyhow::anyhow!("feeds: the hub staged {name} without an id"))?)),
        Answer::Refused(err) => Ok(Err(err)),
    }
}

/// A file's size and SHA-256, read through once.
#[logged]
pub(crate) async fn digest_file(p: &std::path::Path) -> anyhow::Result<(u64, String)> {
    use sha2::Digest;
    use tokio::io::AsyncReadExt;
    let mut f = tokio::fs::File::open(p).await?;
    let mut hasher = sha2::Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    let mut n = 0u64;
    loop {
        let k = f.read(&mut buf).await?;
        if k == 0 {
            break;
        }
        hasher.update(&buf[..k]);
        n += k as u64;
    }
    Ok((n, hex::encode(hasher.finalize())))
}

/// The engine's HTTP client for hub calls (`net::HTTP`).
#[nolog]
pub(crate) fn http() -> &'static reqwest::Client {
    &HTTP
}

/// The hub's cap on posts per read (`max_feed_history`), as its `/healthz` last said. Read from memory alone.
#[nolog]
pub(crate) fn cap(engine: &Engine, org_id: i64, hub: &str) -> Option<u32> {
    engine.net.presence.features_read(org_id, hub).and_then(|f| f.max_feed_history)
}

/// The largest answer the engine reads from a feed route: a read page holds at most `max_feed_history` posts (256 by
/// default, A8), each with a preview of at most 20,000 characters (P1) and its files and reactions.
pub(crate) const MAX_ANSWER_BYTES: usize = 32 << 20;
const TIMEOUT: std::time::Duration = std::time::Duration::from_secs(20);

/// One hub the org reaches for feeds: the org's hub row, the hub's own id, its address and the org's identity there.
#[derive(Clone)]
pub(crate) struct Hub {
    /// the org's row id of the hub (`FeedRef::hub`)
    pub hub: String,
    /// the hub's own id from its `/healthz` (`FeedRef::hub_id`)
    pub hub_id: String,
    addr: String,
    auth: String,
    slug: String,
}

impl std::fmt::Debug for Hub {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Hub").field("hub", &self.hub).field("hub_id", &self.hub_id).field("addr", &self.addr).field("slug", &self.slug).field("auth", &"*****").finish()
    }
}

impl Hub {
    #[nolog]
    pub(crate) fn new(hub: &str, hub_id: &str, addr: &str, slug: &str, auth: &str) -> Hub {
        Hub { hub: hub.into(), hub_id: hub_id.into(), addr: addr.trim_end_matches('/').into(), auth: auth.into(), slug: slug.into() }
    }

    /// The org's own address on this hub: a post from it is the org's own.
    #[nolog]
    pub(crate) fn address(&self) -> &str {
        &self.slug
    }

    #[nolog]
    pub(crate) fn sel(&self) -> Sel<'_> {
        Sel { slug: &self.slug, hub_id: &self.hub_id }
    }

    /// A GET of a feed route with its query.
    #[nolog]
    pub(crate) fn get(&self, client: &reqwest::Client, path: &str, query: &[(&'static str, String)]) -> reqwest::RequestBuilder {
        client.get(format!("{}{path}", self.addr)).query(query).timeout(TIMEOUT).header("X-Org-Auth", &self.auth)
    }

    /// A GET of a whole-file route (a download): no total time limit, the reader bounds it by size and idle time.
    #[nolog]
    pub(crate) fn get_open(&self, client: &reqwest::Client, path: &str, query: &[(&'static str, String)]) -> reqwest::RequestBuilder {
        client.get(format!("{}{path}", self.addr)).query(query).header("X-Org-Auth", &self.auth)
    }

    /// A JSON POST of a feed route, with the retry key in `Idempotency-Key` for read and subscribe.
    #[nolog]
    pub(crate) fn post(&self, client: &reqwest::Client, path: &str, body: &Value, key: Option<&str>) -> reqwest::RequestBuilder {
        let req = client.post(format!("{}{path}", self.addr)).timeout(TIMEOUT).header("X-Org-Auth", &self.auth).json(body);
        match key {
            Some(k) => req.header(IDEMPOTENCY_KEY, k),
            None => req,
        }
    }
}

/// What a hub answered: the JSON of a 200, or its refusal.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Answer {
    Ok(Value),
    Refused(WError),
}

/// A feed call whose 200 is text (`GET /api/feeds/body`, P1): the whole text, at most `MAX_ANSWER_BYTES`, checked as
/// UTF-8 once assembled; any other status is the A7 refusal.
#[nolog]
pub(crate) async fn call_text(engine: &Engine, org_id: i64, req: reqwest::RequestBuilder) -> anyhow::Result<Result<String, WError>> {
    use futures::StreamExt;
    let resp = super::request(engine, &[org_id], req).await?;
    let status = resp.status().as_u16();
    anyhow::ensure!(resp.content_length().is_none_or(|n| n <= MAX_ANSWER_BYTES as u64), "feeds: the hub's answer exceeds {MAX_ANSWER_BYTES} bytes");
    let mut bytes = Vec::new();
    let mut stream = resp.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk?;
        anyhow::ensure!(bytes.len() + chunk.len() <= MAX_ANSWER_BYTES, "feeds: the hub's answer exceeds {MAX_ANSWER_BYTES} bytes");
        bytes.extend_from_slice(&chunk);
    }
    if status == 200 {
        return Ok(Ok(String::from_utf8(bytes).map_err(|_| anyhow::anyhow!("feeds: a post's text from the hub is not UTF-8"))?));
    }
    Ok(Err(parse_error(status, &serde_json::from_slice::<Value>(&bytes).unwrap_or(Value::Null))))
}

/// Read a feed route's answer, at most `MAX_ANSWER_BYTES`. A refusal is any status but 200, parsed as A7 says
/// (a body that isn't JSON leaves the status's default code).
#[nolog]
pub(crate) async fn answer(resp: reqwest::Response) -> anyhow::Result<Answer> {
    use futures::StreamExt;
    let status = resp.status().as_u16();
    anyhow::ensure!(resp.content_length().is_none_or(|n| n <= MAX_ANSWER_BYTES as u64), "feeds: the hub's answer exceeds {MAX_ANSWER_BYTES} bytes");
    let mut bytes = Vec::new();
    let mut stream = resp.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk?;
        anyhow::ensure!(bytes.len() + chunk.len() <= MAX_ANSWER_BYTES, "feeds: the hub's answer exceeds {MAX_ANSWER_BYTES} bytes");
        bytes.extend_from_slice(&chunk);
    }
    if status == 200 {
        let v = serde_json::from_slice::<Value>(&bytes).map_err(|e| anyhow::anyhow!("feeds: the hub's answer is not JSON ({e})"))?;
        return Ok(Answer::Ok(v));
    }
    Ok(Answer::Refused(parse_error(status, &serde_json::from_slice::<Value>(&bytes).unwrap_or(Value::Null))))
}

#[cfg(test)]
mod wire_tests;
#[cfg(test)]
mod request_tests;
#[cfg(test)]
mod call_tests;
#[cfg(test)]
mod unreadable_tests;
#[cfg(test)]
pub(crate) mod fake_hub;
#[cfg(test)]
mod news_tests;
#[cfg(test)]
mod real_hub_tests;
