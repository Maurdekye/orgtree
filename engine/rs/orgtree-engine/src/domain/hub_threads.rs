//! Hub threads (Orgtree 4.9.0, Mail hub 2.7.0 feature `threads`; USER 2026-12-03 15:57Z, plan approved 19:41Z
//! m3bdf028e3871 with Amendments 1 and 2; docket implement-threads-mail-hub-2-7-0-hubchat-1-6-0-o; the contract is
//! docs/rust-engine/hub-threads.md). A thread is a named side conversation between this org and one hub contact;
//! mail that names none is the main conversation, as all mail was before. In code the thing is a HUB thread:
//! "thread" already means reply ownership in the org mailbox (`orginbox_jobs::threaded`, D13/D14).
//!
//! This module is the catalog and the mail path:
//! - what each hub says of the org's threads (`hear_news`, `hear_active`; `net/threads.rs` carries the wire);
//! - the read API other modules use (`list`, `get`, `binder`, `weak_links`, `links_of`, `view_json`);
//! - routing in (`route_in`: the decision; `orginbox_jobs::publish` carries it out, and alone writes jobs), and the
//!   rows held while a create-and-bind is pending (`release_held`);
//! - the send plan (`thread_of_send`, `plan_send`, `recheck_send`, `copy_to_binder`);
//! - who is listening (`our_side`, `status_report`; `net/presence.rs` sends it).
//!
//! ⚠ AUTHORITY: a thread's name is text the other side may have chosen. It grants nothing and binds nobody, even
//! when it equals an agent's name: only a row of `ot.hub_thread_links`, written by `hub_thread_ops`, links a node
//! to a thread. Thread mail keeps its exact envelope sender and the unchanged outside-party tag (plan section 4.3).
//! Which node handles a thread never leaves the org (USER 2026-10-30 mc1739129bbfa): a hub is told the thread's
//! name and nothing else.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use anyhow::Result;
use chrono::{DateTime, Utc};
use serde_json::{json, Value};
use tokio_postgres::GenericClient;

use crate::changes::{self, Change};
use crate::domain::mail::Outgoing;
use crate::domain::UserError;
use crate::engine::Engine;
use crate::net::threads::HubThread;
use crate::util::uid;

// ------------------------------------------------------------ names

/// The name rule, in the hub's words.
pub const NAME_RULE: &str = "a thread's name is 1 to 64 characters: lowercase letters and digits in groups joined by single hyphens";

/// A thread's name: `^[a-z0-9]+(-[a-z0-9]+)*$`, 1 to 64 characters (the hub's grammar). Anything else names no
/// thread: such mail is the main conversation.
#[nolog]
pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name.split('-').all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit()))
}

/// A hub address: `[a-z0-9][a-z0-9._-]{0,127}`.
#[nolog]
pub(crate) fn valid_address(address: &str) -> bool {
    let first = address.bytes().next();
    first.is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        && address.len() <= 128
        && address.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'.' || b == b'_' || b == b'-')
}

/// `@net:<address>` from `@net:x`, `net:x` or a bare address; refuses `@org:` (threads are hub mail only).
#[nolog]
pub fn peer_of(to: &str) -> Result<String> {
    let t = to.trim();
    let bare = t.strip_prefix('@').unwrap_or(t);
    if bare.starts_with("org:") {
        crate::refuse!(BadRequest, "threads are for mail over a mail hub (@net:<address>); mail between organizations on this computer (@org:) has none");
    }
    let address = bare.strip_prefix("net:").unwrap_or(bare).trim();
    if !valid_address(address) {
        crate::refuse!(BadRequest, "a thread's contact is a mail hub address: @net:<address>");
    }
    Ok(format!("@net:{address}"))
}

// ------------------------------------------------------------ who handles a thread

/// One live row of `ot.hub_thread_links`, with its node.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub id: i64,
    pub node_id: i64,
    pub node: String,
    /// `agent` or `project`
    pub kind: String,
    /// `primary` (the binder) or `weak`
    pub role: String,
    pub granted_by: String,
    /// create-and-bind is noted and the hub has not made the thread yet
    pub pending: bool,
}

/// One thread with one contact, merged over the hubs that hold it, with its links.
#[derive(Clone, Debug, PartialEq)]
pub struct ThreadView {
    /// `@net:<address>`
    pub peer: String,
    pub name: String,
    /// open on any hub that holds it
    pub open: bool,
    /// the ids of the hubs that list it
    pub hubs: Vec<String>,
    /// some hub lists it now
    pub known: bool,
    /// the binder, a pending one included (`Link::pending`); with several, the first granted
    pub binder: Option<Link>,
    /// every binder, the first granted first (several only while the org allows several org-mailbox holders)
    pub binders: Vec<Link>,
    pub weak: Vec<Link>,
    /// our side, as section 5 computes it (local canvas dimming + turn activity)
    pub listening: bool,
    pub active_now: bool,
    /// the other side's per-thread activity (Mail hub 2.8.0 `client_kinds`: active now / last seen)
    pub peer_active_now: bool,
    pub peer_active_at: Option<DateTime<Utc>>,
    pub created_by: Option<String>,
    pub state_by: Option<String>,
    pub state_at: Option<DateTime<Utc>>,
    /// when its newest message came or went, as the org mailbox holds it (None: no message yet). The mention list
    /// orders threads by it (docket threads-a-link-to-the-thread-on-threaded-message: "most recent first")
    pub last_at: Option<DateTime<Utc>>,
    /// Mail hub 2.8.0+ (`thread_pictures`): active square PNG picture metadata (None when unset or removed)
    pub picture: Option<crate::profile_pictures::wire::PictureMeta>,
}

/// The desktop's and the tool's form of a thread (contract section 11).
#[nolog]
pub fn view_json(t: &ThreadView) -> Value {
    json!({
        "peer": t.peer, "name": t.name, "open": t.open, "hubs": t.hubs, "known": t.known,
        "binder": t.binder.as_ref().map(|b| json!({ "name": b.node, "kind": b.kind, "pending": b.pending })),
        // every binder, the first granted first (several while the org allows several org-mailbox holders);
        // `binder` stays the first, for older readers
        "binders": t.binders.iter().map(|b| json!({ "name": b.node, "kind": b.kind, "pending": b.pending })).collect::<Vec<_>>(),
        "weak": t.weak.iter().map(|w| json!({ "name": w.node })).collect::<Vec<_>>(),
        "listening": t.listening, "active_now": t.active_now,
        "peer_active_now": t.peer_active_now, "peer_active_at": t.peer_active_at.map(crate::util::iso),
        "state_by": t.state_by,
        "last_at": t.last_at.map(crate::util::iso),
        "picture": t.picture,
    })
}

// ------------------------------------------------------------ reads

const LINK_COLS: &str = "l.id, l.node_id, a.name, a.kind, l.role, l.granted_by, l.pending, l.peer, l.name";

#[nolog]
fn link_of(r: &tokio_postgres::Row) -> (String, String, Link) {
    (r.get(7), r.get(8), Link { id: r.get(0), node_id: r.get(1), node: r.get(2), kind: r.get(3), role: r.get(4), granted_by: r.get(5), pending: r.get(6) })
}

/// The live links of one thread, of one contact's threads or of the whole org, as `(peer, name, link)`, pending
/// ones included. A link whose node is no longer live counts as absent: `hub_thread_ops::node_gone` ends it.
#[logged]
async fn links(c: &impl GenericClient, org: i64, peer: Option<&str>, name: Option<&str>) -> Result<Vec<(String, String, Link)>> {
    let rows = c
        .query(
            &format!(
                "SELECT {LINK_COLS} FROM ot.hub_thread_links l JOIN ot.agents a ON a.id = l.node_id AND a.state = 'live'
                  WHERE l.org_id = $1 AND l.ended_at IS NULL AND ($2::text IS NULL OR l.peer = $2) AND ($3::text IS NULL OR l.name = $3)
                  ORDER BY l.peer, l.name, l.id"
            ),
            &[&org, &peer, &name],
        )
        .await?;
    Ok(rows.iter().map(link_of).collect())
}

/// The thread's binder: its one live `primary` link that is settled (not pending).
#[logged]
pub async fn binder(c: &impl GenericClient, org: i64, peer: &str, name: &str) -> Result<Option<Link>> {
    Ok(links(c, org, Some(peer), Some(name)).await?.into_iter().map(|l| l.2).find(|l| l.role == "primary" && !l.pending))
}

/// The thread's settled weak links.
#[logged]
pub async fn weak_links(c: &impl GenericClient, org: i64, peer: &str, name: &str) -> Result<Vec<Link>> {
    Ok(links(c, org, Some(peer), Some(name)).await?.into_iter().map(|l| l.2).filter(|l| l.role == "weak" && !l.pending).collect())
}

/// Every settled live link of a node, as `(peer, name, role)` (its audiences list, the desk header, ORG STATE).
#[logged]
pub async fn links_of(c: &impl GenericClient, org: i64, node_id: i64) -> Result<Vec<(String, String, String)>> {
    let rows = c
        .query(
            "SELECT l.peer, l.name, l.role FROM ot.hub_thread_links l
              WHERE l.org_id = $1 AND l.node_id = $2 AND l.ended_at IS NULL AND NOT l.pending ORDER BY l.peer, l.name, l.id",
            &[&org, &node_id],
        )
        .await?;
    Ok(rows.iter().map(|r| (r.get(0), r.get(1), r.get(2))).collect())
}

/// Every thread of the org (or of one contact), merged over the hubs, with its links: also a thread that has live
/// links and no hub row (`known` false: its create is pending, or its news has not come yet).
/// Our side's status is read from the database alone: "in a turn" is `ot.agents.inflight_at`, and several
/// mailbox holders count unless the org's own settings say one (the report to the hubs, `status_report`, reads the
/// live runtime and the effective settings).
/// Per-org live view context applied when merging hub thread rows:
/// - `locked_closed`: `(hub_id, bare_peer_slug)` where that hub's current lockdown view is `"closed"` to this org;
///   peer activity (`peer_active_now`, `peer_active_at`) from those hub rows is masked even when cached in DB.
/// - `clock_offsets_ms`: `hub_id -> (hub_now_ms - local_now_ms)` so `peer_active_at` is normalized to this
///   machine's clock before comparing across hubs and before emitting to callers.
#[derive(Clone, Debug, Default)]
pub struct ViewContext {
    pub locked_closed: HashSet<(String, String)>,
    /// Hub IDs for which this run already has a live lockdown poll answer (`engine.net.locked`);
    /// hubs NOT in this set fall back to persisted `ot.orgs.net -> 'locked_closed'` so an engine
    /// restart before first poll (or while a hub is offline) cannot reveal previously masked activity.
    pub live_locked_hubs: HashSet<String>,
    pub clock_offsets_ms: HashMap<String, i64>,
}

/// Fold one hub row's peer activity into the merged `(peer_active_now, peer_active_at)` under `ctx`.
#[nolog]
pub(crate) fn merge_peer_activity(
    hub: &str,
    peer: &str,
    active: Option<bool>,
    active_at: Option<DateTime<Utc>>,
    ctx: &ViewContext,
    best_now: &mut bool,
    best_at: &mut Option<DateTime<Utc>>,
) {
    let bare = peer.trim_start_matches("@net:");
    if ctx.locked_closed.contains(&(hub.to_string(), bare.to_string())) {
        return;
    }
    *best_now |= active == Some(true);
    if let Some(raw_at) = active_at {
        let offset_ms = ctx.clock_offsets_ms.get(hub).copied().unwrap_or(0);
        let normalized = raw_at - chrono::Duration::milliseconds(offset_ms);
        if best_at.is_none_or(|cur| normalized > cur) {
            *best_at = Some(normalized);
        }
    }
}

/// Normalize a hub's `state_at` timestamp to this machine's clock using its offset (`hub_now - local_now`).
#[nolog]
pub(crate) fn normalized_state_at(
    hub: &str,
    state_at: Option<DateTime<Utc>>,
    offsets_ms: &HashMap<String, i64>,
) -> Option<DateTime<Utc>> {
    state_at.map(|raw| raw - chrono::Duration::milliseconds(offsets_ms.get(hub).copied().unwrap_or(0)))
}

/// Merge `open` across every hub row holding a thread (USER 2026-12-08 ruling #3):
/// the row with the latest clock-offset-normalized `state_at` decides (`open` wins exact ties, and
/// any timestamped row wins over one without `state_at`; when no row has `state_at`, `open` while any says so).
#[nolog]
pub(crate) fn merged_open<'a, I>(rows: I, offsets_ms: &HashMap<String, i64>) -> bool
where
    I: IntoIterator<Item = (&'a str, bool, Option<DateTime<Utc>>)>,
{
    let mut best_at: Option<DateTime<Utc>> = None;
    let mut best_open = false;
    let mut any = false;
    for (hub, open, state_at) in rows {
        let norm = normalized_state_at(hub, state_at, offsets_ms);
        if !any {
            any = true;
            best_at = norm;
            best_open = open;
            continue;
        }
        match (norm, best_at) {
            (Some(n), Some(b)) if n > b => {
                best_at = Some(n);
                best_open = open;
            }
            (Some(n), Some(b)) if n == b => {
                best_open |= open;
            }
            (Some(n), None) => {
                best_at = Some(n);
                best_open = open;
            }
            (None, None) => {
                best_open |= open;
            }
            _ => {}
        }
    }
    best_open
}

/// Every thread the org knows, with its links and both sides' status.
#[logged]
pub async fn list(c: &(impl GenericClient + Sync), org: i64, peer: Option<&str>) -> Result<Vec<ThreadView>> {
    views(c, org, peer, None, &ViewContext::default()).await
}

/// Like [`list`], applying live per-hub lockdown masking and hub clock-offset normalization.
#[logged]
pub async fn list_with(c: &(impl GenericClient + Sync), org: i64, peer: Option<&str>, ctx: &ViewContext) -> Result<Vec<ThreadView>> {
    views(c, org, peer, None, ctx).await
}

/// One thread, as `list` shows it.
#[logged]
pub async fn get(c: &(impl GenericClient + Sync), org: i64, peer: &str, name: &str) -> Result<Option<ThreadView>> {
    Ok(views(c, org, Some(peer), Some(name), &ViewContext::default()).await?.into_iter().next())
}

#[nolog]
fn blank(peer: &str, name: &str, known: bool) -> ThreadView {
    ThreadView {
        peer: peer.to_string(), name: name.to_string(), open: false, hubs: Vec::new(), known, binder: None, binders: Vec::new(), weak: Vec::new(),
        listening: false, active_now: false, peer_active_now: false, peer_active_at: None, created_by: None, state_by: None, state_at: None, last_at: None,
        picture: None,
    }
}

/// The newest message of each thread of `$2`/`$3` (peers and names, side by side) in org `$1`: per thread the first
/// row of the index `(org_id, peer, hub_thread, at DESC)` that belongs to today's thread.
#[nolog]
pub(crate) fn last_at_sql() -> String {
    format!(
        "SELECT k.peer, k.name,
                (SELECT i.at FROM ot.org_inbox i
                  WHERE i.org_id = $1 AND i.peer = k.peer AND i.hub_thread = k.name AND {ROW_IN_TODAYS_THREAD}
                  ORDER BY i.at DESC LIMIT 1)
           FROM unnest($2::text[], $3::text[]) AS k(peer, name)"
    )
}

#[logged]
async fn views(c: &(impl GenericClient + Sync), org: i64, peer: Option<&str>, name: Option<&str>, ctx: &ViewContext) -> Result<Vec<ThreadView>> {
    let persisted_net: Option<Value> = c
        .query_opt("SELECT net FROM ot.orgs WHERE id = $1", &[&org])
        .await?
        .map(|r| r.get(0));
    let mut effective_ctx = ctx.clone();
    if let Some(net) = &persisted_net {
        if let Some(map) = net.get("locked_closed").and_then(Value::as_object) {
            for (hub_id, peers) in map {
                if effective_ctx.live_locked_hubs.contains(hub_id) {
                    continue;
                }
                if let Some(arr) = peers.as_array() {
                    for peer_slug in arr.iter().filter_map(Value::as_str) {
                        effective_ctx.locked_closed.insert((hub_id.clone(), peer_slug.to_string()));
                    }
                }
            }
        }
        if let Some(map) = net.get("hub_clock_offsets").and_then(Value::as_object) {
            for (hub_id, v) in map {
                if let Some(off) = v.as_i64() {
                    effective_ctx.clock_offsets_ms.entry(hub_id.clone()).or_insert(off);
                }
            }
        }
    }
    let rows = c
        .query(
            "SELECT peer, name, hub, open, created_by, state_by, state_at, peer_active_now, peer_active_at, picture_meta, created_at
               FROM ot.hub_threads WHERE org_id = $1 AND ($2::text IS NULL OR peer = $2) AND ($3::text IS NULL OR name = $3)
              ORDER BY peer, name, hub",
            &[&org, &peer, &name],
        )
        .await?;
    let mut out: BTreeMap<(String, String), ThreadView> = BTreeMap::new();
    let mut best_pics: BTreeMap<(String, String), crate::profile_pictures::wire::PictureMeta> = BTreeMap::new();
    let mut best_created: BTreeMap<(String, String), Option<DateTime<Utc>>> = BTreeMap::new();
    let mut best_open_at: BTreeMap<(String, String), Option<DateTime<Utc>>> = BTreeMap::new();
    let mut best_state_at: BTreeMap<(String, String), Option<DateTime<Utc>>> = BTreeMap::new();
    for r in &rows {
        let key: (String, String) = (r.get(0), r.get(1));
        let first_row = !out.contains_key(&key);
        let v = out.entry(key.clone()).or_insert_with(|| blank(&key.0, &key.1, true));
        let (hub, open): (String, bool) = (r.get(2), r.get(3));
        let (created_by, state_by): (Option<String>, Option<String>) = (r.get(4), r.get(5));
        let state_at: Option<DateTime<Utc>> = r.get(6);
        let active: Option<bool> = r.get(7);
        let active_at: Option<DateTime<Utc>> = r.get(8);
        if let Some(meta) = r
            .get::<_, Option<Value>>(9)
            .and_then(|raw| serde_json::from_value::<crate::profile_pictures::wire::PictureMeta>(raw).ok())
            .filter(crate::profile_pictures::wire::PictureMeta::valid)
        {
            if best_pics.get(&key).is_none_or(|cur| meta.revision > cur.revision) {
                best_pics.insert(key.clone(), meta);
            }
        }
        let norm_state_at = normalized_state_at(&hub, state_at, &effective_ctx.clock_offsets_ms);
        if first_row {
            v.open = open;
            best_open_at.insert(key.clone(), norm_state_at);
            v.state_by = state_by;
            v.state_at = norm_state_at;
            best_state_at.insert(key.clone(), norm_state_at);
        } else {
            let cur_open_at = best_open_at.get(&key).copied().flatten();
            match (norm_state_at, cur_open_at) {
                (Some(n), Some(b)) if n > b => {
                    v.open = open;
                    best_open_at.insert(key.clone(), Some(n));
                }
                (Some(n), Some(b)) if n == b => {
                    v.open |= open;
                }
                (Some(n), None) => {
                    v.open = open;
                    best_open_at.insert(key.clone(), Some(n));
                }
                (None, None) => {
                    v.open |= open;
                }
                _ => {}
            }
            // who changed it last, as the hub with the latest clock-offset-normalized state_at says
            let cur_state_at = best_state_at.get(&key).copied().flatten();
            let newer = match (norm_state_at, cur_state_at) {
                (Some(n), Some(b)) => n > b,
                (Some(_), None) => true,
                _ => false,
            };
            if v.state_by.is_none() || newer {
                v.state_by = state_by;
                v.state_at = norm_state_at;
                best_state_at.insert(key.clone(), norm_state_at);
            }
        }
        merge_peer_activity(&hub, &key.0, active, active_at, &effective_ctx, &mut v.peer_active_now, &mut v.peer_active_at);
        v.hubs.push(hub);
        // a copy on another hub says who copied it: the first hub that had the thread says who made it
        let created_at = normalized_state_at(v.hubs.last().map_or("", String::as_str), r.get(10), &effective_ctx.clock_offsets_ms);
        let earlier = match (created_at, best_created.get(&key).copied().flatten()) {
            (Some(n), Some(b)) => n < b,
            (Some(_), None) => true,
            _ => false,
        };
        if v.created_by.is_none() || (earlier && created_by.is_some()) {
            v.created_by = created_by;
            best_created.insert(key.clone(), created_at);
        }
    }
    for (key, meta) in best_pics {
        if let Some(v) = out.get_mut(&key) {
            // A winning removal tombstone (sha256: None) suppresses older hubs' pictures and surfaces as None.
            v.picture = meta.sha256.is_some().then_some(meta);
        }
    }
    for (p, n, link) in links(c, org, peer, name).await? {
        let v = out.entry((p.clone(), n.clone())).or_insert_with(|| blank(&p, &n, false));
        if link.role == "primary" {
            if v.binder.is_none() {
                v.binder = Some(link.clone());
            }
            v.binders.push(link);
        } else {
            v.weak.push(link);
        }
    }
    if out.is_empty() {
        return Ok(Vec::new());
    }
    // the newest message of each LISTED thread: one index lookup a thread (org_inbox_hub_thread_at, migration 0119),
    // never a pass over the mailbox's history, and only mail of the thread that has the name today
    // (`ROW_IN_TODAYS_THREAD`: a thread made again under an old name starts with no message)
    let (peers, names): (Vec<String>, Vec<String>) = out.keys().cloned().unzip();
    for r in c.query(&last_at_sql(), &[&org, &peers, &names]).await? {
        if let Some(v) = out.get_mut(&(r.get(0), r.get(1))) {
            v.last_at = r.get(2);
        }
    }
    let raw: Value = c.query_one("SELECT settings FROM ot.orgs WHERE id = $1", &[&org]).await?.get(0);
    // (unset is OFF, the product's default, as the two other readers below take it; review 2026-12-04, OT-8.
    // This reader has no engine at hand, so an app-wide default that was changed is not read here yet)
    let multi = raw["org_inbox_multi_holder"].as_bool().unwrap_or(false);
    let busy: BTreeSet<i64> = c
        .query("SELECT id FROM ot.agents WHERE org_id = $1 AND state = 'live' AND kind = 'agent' AND inflight_at IS NOT NULL", &[&org])
        .await?
        .iter()
        .map(|r| r.get(0))
        .collect();
    let ours = our_side(c, org, multi, &busy).await?;
    for (key, v) in out.iter_mut() {
        let (listening, active_now) = ours.bound.get(key).copied().unwrap_or(ours.default);
        v.listening = listening;
        v.active_now = active_now;
    }
    Ok(out.into_values().collect())
}

// ------------------------------------------------------------ what the hubs say

/// One entry of a hub's thread news.
#[derive(Clone, Debug, PartialEq)]
pub enum News {
    /// the thread as it is now
    Is(HubThread),
    /// a hub's direct answer to a close or reopen of the thread with THIS id: it says something only while the
    /// catalog still holds that id for the hub. One that comes after the poll has stored another thread under
    /// the name is about a thread that is gone: it restores nothing and ends no link (review 2026-12-04)
    Was(HubThread),
    /// the hub removed it (`id`: the hub's id of the thread that went)
    Gone { id: String, with: String, thread: String },
}

/// A poll answer's place in a hub's thread news: the cursor is kept once the news is stored.
#[derive(Clone, Copy, Debug)]
pub struct Heard<'a> {
    /// the cursor to ask from next time
    pub cursor: &'a str,
    /// the hub has more to give at once
    pub more: bool,
    /// the news starts over (asked from the beginning, or the hub said `reset`): every row of this hub is stale
    /// until it is named again
    pub start: bool,
}

/// One hub's row of a thread, as the merge reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Known {
    pub hub: String,
    pub peer: String,
    pub name: String,
    pub hub_ref: String,
    pub open: bool,
    pub rev: i64,
    pub state_at: Option<DateTime<Utc>>,
}

/// One write of the merge, in the news' own order.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Op {
    /// insert or replace this hub's row
    Put(HubThread),
    /// delete this hub's row of `(peer, name)`
    Drop(String, String),
}

/// What a batch of thread news comes to.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Merge {
    pub ops: Vec<Op>,
    /// `(peer, name)` of the threads whose last hub row went: their links end (`hub_thread_ops::thread_gone`)
    pub gone: Vec<(String, String)>,
    /// `(event, peer, name, by)`: created, closed and reopened say who (`us` or `them`); removed says nothing
    pub events: Vec<(&'static str, String, String, Option<&'static str>)>,
}

/// Thread news of one hub against what the catalog holds (every hub's rows of the threads the news names).
/// A thread is one row per hub, with `open` converged by latest clock-offset-normalized `state_at` (open wins
/// exact ties; rows without `state_at` stay open while any says so). The same name under another id is another
/// thread: the one that was known is gone, and its links with it. News older than what a direct answer already
/// told (`rev`) changes nothing. `fresh`: the catalog is being read from the beginning, so a thread it did not
/// hold is no news (no `thread.created`); a removal and a change of state still are.
#[nolog]
pub(crate) fn merge(known: &[Known], hub: &str, ours: &str, news: &[News], fresh: bool) -> Merge {
    merge_with_offsets(known, hub, ours, news, fresh, &HashMap::new())
}

#[nolog]
pub(crate) fn merge_with_offsets(
    known: &[Known],
    hub: &str,
    ours: &str,
    news: &[News],
    fresh: bool,
    offsets_ms: &HashMap<String, i64>,
) -> Merge {
    let mut state: Vec<Known> = known.to_vec();
    let mut out = Merge::default();
    let by = |who: Option<&str>| if who == Some(ours) { Some("us") } else { Some("them") };
    let is_open = |state: &[Known], peer: &str, name: &str| {
        merged_open(
            state
                .iter()
                .filter(|k| k.peer == peer && k.name == name)
                .map(|k| (k.hub.as_str(), k.open, k.state_at)),
            offsets_ms,
        )
    };
    for n in news {
        match n {
            News::Is(t) | News::Was(t) => {
                let peer = format!("@net:{}", t.with);
                if matches!(n, News::Was(_)) && !state.iter().any(|k| k.hub == hub && k.peer == peer && k.name == t.thread && k.hub_ref == t.id) {
                    continue;
                }
                let any_before = state.iter().any(|k| k.peer == peer && k.name == t.thread);
                let open_before = is_open(&state, &peer, &t.thread);
                let mine = state.iter().position(|k| k.hub == hub && k.peer == peer && k.name == t.thread);
                let mut another = false;
                if let Some(i) = mine {
                    if state[i].hub_ref != t.id {
                        state.remove(i);
                        another = true;
                        if !state.iter().any(|k| k.peer == peer && k.name == t.thread) {
                            out.gone.push((peer.clone(), t.thread.clone()));
                            out.events.push(("thread.removed", peer.clone(), t.thread.clone(), None));
                        }
                    } else if t.rev < state[i].rev {
                        continue;
                    } else {
                        state.remove(i);
                    }
                }
                state.push(Known {
                    hub: hub.to_string(),
                    peer: peer.clone(),
                    name: t.thread.clone(),
                    hub_ref: t.id.clone(),
                    open: t.open,
                    rev: t.rev,
                    state_at: t.state_at,
                });
                out.ops.push(Op::Put(t.clone()));
                let open_after = is_open(&state, &peer, &t.thread);
                if another || !any_before {
                    if !fresh {
                        out.events.push(("thread.created", peer, t.thread.clone(), by(t.created_by.as_deref())));
                    }
                } else if open_before && !open_after {
                    out.events.push(("thread.closed", peer, t.thread.clone(), by(t.state_by.as_deref())));
                } else if !open_before && open_after {
                    out.events.push(("thread.reopened", peer, t.thread.clone(), by(t.state_by.as_deref())));
                }
            }
            News::Gone { id, with, thread } => {
                let peer = format!("@net:{with}");
                // a removal of an earlier thread of that name says nothing of the one held now
                let Some(i) = state.iter().position(|k| k.hub == hub && k.peer == peer && k.name == *thread && k.hub_ref == *id) else { continue };
                let open_before = is_open(&state, &peer, thread);
                state.remove(i);
                out.ops.push(Op::Drop(peer.clone(), thread.clone()));
                if !state.iter().any(|k| k.peer == peer && k.name == *thread) {
                    out.gone.push((peer.clone(), thread.clone()));
                    out.events.push(("thread.removed", peer, thread.clone(), None));
                } else {
                    let open_after = is_open(&state, &peer, thread);
                    if open_before && !open_after {
                        out.events.push(("thread.closed", peer, thread.clone(), None));
                    } else if !open_before && open_after {
                        out.events.push(("thread.reopened", peer, thread.clone(), None));
                    }
                }
            }
        }
    }
    out
}

/// Store what one hub says of the org's threads: a poll answer's news (`heard`: its cursor is kept in the same
/// transaction, so news is never skipped), or one thread a direct call answered with (`heard` None). `ours` is
/// the org's hub address. The lifecycle events go out once it is committed.
#[logged]
pub async fn hear_news(engine: &std::sync::Arc<Engine>, org_id: i64, hub: &str, ours: &str, news: &[News], heard: Option<Heard<'_>>) -> Result<()> {
    let start = heard.is_some_and(|h| h.start);
    let mut c = engine.db.get().await?;
    let tx = c.transaction().await?;
    // the org row first, as every writer of the org mailbox takes it: the cursor is written under it, and
    // `thread_gone` ends links and queues notices inside this transaction
    tx.execute("SELECT 1 FROM ot.orgs WHERE id = $1 FOR NO KEY UPDATE", &[&org_id]).await?;
    let mut touched = false;
    if start {
        touched |= tx.execute("UPDATE ot.hub_threads SET stale = true WHERE org_id = $1 AND hub = $2", &[&org_id, &hub]).await? > 0;
    }
    let (peers, names): (Vec<String>, Vec<String>) = news
        .iter()
        .map(|n| match n {
            News::Is(t) | News::Was(t) => (format!("@net:{}", t.with), t.thread.clone()),
            News::Gone { with, thread, .. } => (format!("@net:{with}"), thread.clone()),
        })
        .unzip();
    let known: Vec<Known> = if peers.is_empty() {
        Vec::new()
    } else {
        tx.query(
            "SELECT DISTINCT h.hub, h.peer, h.name, h.hub_ref, h.open, h.rev, h.state_at FROM ot.hub_threads h
               JOIN unnest($2::text[], $3::text[]) AS n(peer, name) ON n.peer = h.peer AND n.name = h.name
              WHERE h.org_id = $1",
            &[&org_id, &peers, &names],
        )
        .await?
        .iter()
        .map(|r| Known { hub: r.get(0), peer: r.get(1), name: r.get(2), hub_ref: r.get(3), open: r.get(4), rev: r.get(5), state_at: r.get(6) })
        .collect()
    };
    let mut offsets_ms: HashMap<String, i64> = HashMap::new();
    let net_json: Value = tx.query_one("SELECT net FROM ot.orgs WHERE id = $1", &[&org_id]).await?.get(0);
    if let Some(map) = net_json.get("hub_clock_offsets").and_then(Value::as_object) {
        for (hid, v) in map {
            if let Some(off) = v.as_i64() {
                offsets_ms.insert(hid.clone(), off);
            }
        }
    }
    for (hid, off) in crate::net::clock_offsets_for_org(engine, org_id) {
        offsets_ms.insert(hid, off);
    }
    // A LATER PAGE OF NEWS THAT STARTED OVER is part of the same first reading: its threads are no news either (no
    // `thread.created`), though nothing is marked stale again. That a first reading is under way is kept with the
    // cursor (`net -> 'thread_reading'`), so it holds across an engine restart between pages (review 2026-12-04,
    // OT-10 and its follow-up).
    let rest = match heard {
        Some(h) if !h.start => net_json.get("thread_reading").and_then(Value::as_object).is_some_and(|m| m.contains_key(hub)),
        _ => false,
    };
    let plan = merge_with_offsets(&known, hub, ours, news, start || rest, &offsets_ms);
    let mut expanded_queued = false;
    for op in &plan.ops {
        touched = true;
        match op {
            // what the other side reported belongs to the thread it reported it for: another id starts with none
            Op::Put(t) => {
                let peer = format!("@net:{}", t.with);
                let prev_same: Option<(String, String)> = tx
                    .query_opt(
                        "SELECT hub_ref, thread_of FROM ot.hub_threads WHERE org_id = $1 AND hub = $2 AND peer = $3 AND name = $4",
                        &[&org_id, &hub, &peer, &t.thread],
                    )
                    .await?
                    .map(|r| (r.get(0), r.get(1)));
                let sibling_of: Option<String> = tx
                    .query_opt(
                        "SELECT thread_of FROM ot.hub_threads WHERE org_id = $1 AND peer = $2 AND name = $3 AND hub <> $4 AND hub_ref <> '' AND thread_of <> '' LIMIT 1",
                        &[&org_id, &peer, &t.thread, &hub],
                    )
                    .await?
                    .map(|r| r.get(0));
                let same_incarnation = prev_same.as_ref().is_some_and(|(r, _)| r == &t.id);
                let thread_of: String = if same_incarnation {
                    prev_same
                        .as_ref()
                        .map(|(_, of)| of.clone())
                        .filter(|s| !s.is_empty())
                        .or_else(|| sibling_of.clone())
                        .unwrap_or_else(|| uuid::Uuid::new_v4().simple().to_string())
                } else if let Some(sib) = sibling_of.clone() {
                    sib
                } else {
                    uuid::Uuid::new_v4().simple().to_string()
                };
                let pic_json: Option<Value> = t.picture.as_ref().and_then(|p| serde_json::to_value(p).ok());
                tx.execute(
                    "INSERT INTO ot.hub_threads AS t (org_id, hub, peer, name, hub_ref, open, rev, created_by, created_at, state_by, state_at, peer_active_at, peer_owner, picture_meta, thread_of, stale)
                     VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, false)
                     ON CONFLICT (org_id, hub, peer, name) DO UPDATE SET
                       peer_listening = NULL,
                       peer_active_now = CASE WHEN t.hub_ref = EXCLUDED.hub_ref THEN t.peer_active_now END,
                       peer_active_at = CASE
                         WHEN t.hub_ref <> EXCLUDED.hub_ref THEN EXCLUDED.peer_active_at
                         WHEN EXCLUDED.peer_active_at IS NULL THEN t.peer_active_at
                         WHEN t.peer_active_at IS NULL OR EXCLUDED.peer_active_at > t.peer_active_at THEN EXCLUDED.peer_active_at
                         ELSE t.peer_active_at
                       END,
                       our_active_at = CASE WHEN t.hub_ref = EXCLUDED.hub_ref THEN t.our_active_at END,
                       peer_owner = CASE
                         WHEN t.hub_ref <> EXCLUDED.hub_ref THEN EXCLUDED.peer_owner
                         ELSE coalesce(EXCLUDED.peer_owner, t.peer_owner)
                       END,
                       picture_meta = CASE
                         WHEN t.hub_ref <> EXCLUDED.hub_ref THEN EXCLUDED.picture_meta
                         WHEN t.peer_owner IS NOT NULL AND EXCLUDED.peer_owner IS NOT NULL AND t.peer_owner <> EXCLUDED.peer_owner THEN EXCLUDED.picture_meta
                         WHEN EXCLUDED.picture_meta IS NULL THEN t.picture_meta
                         WHEN t.picture_meta IS NULL OR (EXCLUDED.picture_meta->>'revision') COLLATE \"C\" > (t.picture_meta->>'revision') COLLATE \"C\" THEN EXCLUDED.picture_meta
                         ELSE t.picture_meta
                       END,
                       hub_ref = EXCLUDED.hub_ref, open = EXCLUDED.open, rev = EXCLUDED.rev, created_by = EXCLUDED.created_by,
                       created_at = EXCLUDED.created_at, state_by = EXCLUDED.state_by, state_at = EXCLUDED.state_at,
                       thread_of = EXCLUDED.thread_of, stale = false",
                    &[&org_id, &hub, &peer, &t.thread, &t.id, &t.open, &t.rev, &t.created_by, &t.created_at, &t.state_by, &t.state_at, &t.active_at, &t.peer_owner, &pic_json, &thread_of],
                )
                .await?;
                // When another hub joins an existing live thread (not a post-dissolution replacement),
                // expand `thread_refs` on queued outgoing rows that still reference a live sibling hub
                // so drain can rescue them onto this hub immediately (USER 2026-12-08 ruling #4).
                if sibling_of.is_some() {
                    let expanded = tx
                        .execute(
                            "UPDATE ot.org_inbox i
                                SET thread_refs = i.thread_refs || jsonb_build_object($4::text, $5::text),
                                    thread_of = COALESCE(NULLIF(i.thread_of, ''), $6::text)
                              WHERE i.org_id = $1 AND i.dir = 'out' AND i.state = 'queued'
                                AND i.peer = $2 AND i.hub_thread = $3
                                AND i.thread_refs IS NOT NULL AND i.thread_refs <> '{}'::jsonb
                                AND coalesce(i.thread_refs->>$4, '') <> $5
                                AND EXISTS (
                                  SELECT 1 FROM jsonb_each(i.thread_refs) e
                                    JOIN ot.hub_threads ht
                                      ON ht.org_id = i.org_id AND ht.peer = i.peer AND ht.name = i.hub_thread
                                     AND ht.hub = e.key AND to_jsonb(ht.hub_ref) = e.value
                                     AND ht.hub <> $4 AND ht.hub_ref <> ''
                                )",
                            &[&org_id, &peer, &t.thread, &hub, &t.id, &thread_of],
                        )
                        .await?;
                    if expanded > 0 {
                        expanded_queued = true;
                    }
                }
            }
            Op::Drop(peer, name) => {
                tx.execute("DELETE FROM ot.hub_threads WHERE org_id = $1 AND hub = $2 AND peer = $3 AND name = $4", &[&org_id, &hub, peer, name]).await?;
            }
        }
    }
    let mut gone = plan.gone;
    let mut events = plan.events;
    if let Some(h) = heard {
        if !h.more {
            // the end of the news: what this hub did not name again since it started over is not there any more
            let dropped = tx.query("DELETE FROM ot.hub_threads WHERE org_id = $1 AND hub = $2 AND stale RETURNING peer, name", &[&org_id, &hub]).await?;
            for r in &dropped {
                touched = true;
                let (peer, name): (String, String) = (r.get(0), r.get(1));
                if tx.query_opt("SELECT 1 FROM ot.hub_threads WHERE org_id = $1 AND peer = $2 AND name = $3 LIMIT 1", &[&org_id, &peer, &name]).await?.is_none() {
                    events.push(("thread.removed", peer.clone(), name.clone(), None));
                    gone.push((peer, name));
                }
            }
        }
        tx.execute(
            "UPDATE ot.orgs SET net = jsonb_set(CASE WHEN jsonb_typeof(net->'thread_cursors') = 'object' THEN net ELSE net || '{\"thread_cursors\":{}}' END,
                                                ARRAY['thread_cursors', $2], to_jsonb($3::text), true)
              WHERE id = $1",
            &[&org_id, &hub, &h.cursor],
        )
        .await?;
        // the first reading goes on while the hub has more pages of it, and ends with its last page
        if (h.start || rest) && h.more {
            tx.execute(
                "UPDATE ot.orgs SET net = jsonb_set(CASE WHEN jsonb_typeof(net->'thread_reading') = 'object' THEN net ELSE net || '{\"thread_reading\":{}}' END,
                                                    ARRAY['thread_reading', $2], 'true'::jsonb, true)
                  WHERE id = $1",
                &[&org_id, &hub],
            )
            .await?;
        } else {
            tx.execute("UPDATE ot.orgs SET net = net #- ARRAY['thread_reading', $2::text] WHERE id = $1 AND net->'thread_reading' ? $2::text", &[&org_id, &hub]).await?;
        }
    }
    // Queued mail is for the thread it was queued for: a hub's id of the thread that is no longer what this
    // organization holds for that hub (removed there, or another thread has the name) leaves the row's
    // `thread_refs`, in this transaction, under the org row every send is admitted under. A row left with none
    // ends once this is committed (`net::threads::orphaned`); one queued afterwards has the ids of the thread
    // that is there then (review 2026-12-04, second batch, finding 2).
    if touched {
        tx.execute(
            "UPDATE ot.org_inbox i
                SET thread_refs = coalesce(
                      (SELECT jsonb_object_agg(e.key, e.value) FROM jsonb_each(i.thread_refs) e
                         JOIN ot.hub_threads t ON t.org_id = i.org_id AND t.peer = i.peer AND t.name = i.hub_thread AND t.hub = e.key AND to_jsonb(t.hub_ref) = e.value),
                      '{}'::jsonb),
                    thread_of = CASE
                      WHEN EXISTS (
                        SELECT 1 FROM jsonb_each(i.thread_refs) e
                          JOIN ot.hub_threads t ON t.org_id = i.org_id AND t.peer = i.peer AND t.name = i.hub_thread AND t.hub = e.key AND to_jsonb(t.hub_ref) = e.value
                      ) THEN i.thread_of
                      ELSE NULL
                    END
              WHERE i.org_id = $1 AND i.dir = 'out' AND i.state = 'queued' AND i.hub_thread IS NOT NULL AND i.thread_refs IS NOT NULL
                AND EXISTS (SELECT 1 FROM jsonb_each(i.thread_refs) e WHERE NOT EXISTS (
                        SELECT 1 FROM ot.hub_threads t WHERE t.org_id = i.org_id AND t.peer = i.peer AND t.name = i.hub_thread AND t.hub = e.key AND to_jsonb(t.hub_ref) = e.value))",
            &[&org_id],
        )
        .await?;
        // Cached thread picture bytes stay strictly scoped to live rows with matching hub_ref, peer_owner, revision and sha256.
        tx.execute(
            "DELETE FROM ot.hub_thread_pictures p
              WHERE p.org_id = $1
                AND NOT EXISTS (
                  SELECT 1 FROM ot.hub_threads t
                   WHERE t.org_id = p.org_id AND t.hub = p.hub AND t.peer = p.peer AND t.name = p.name
                     AND t.hub_ref = p.hub_ref
                     AND coalesce(t.peer_owner, '') = p.peer_owner
                     AND t.picture_meta->>'revision' = p.revision
                     AND t.picture_meta->>'sha256' = p.sha256
                )",
            &[&org_id],
        )
        .await?;
    }
    // a thread the hub removed: its links end and the holders are told; one made later under the same name does
    // not get them back (plan section 4.2)
    let mut told: Vec<i64> = Vec::new();
    // (each kind of change once, however many threads went)
    let (mut links_ended, mut user_told) = (false, false);
    for (peer, name) in &gone {
        let g = crate::domain::hub_thread_ops::thread_gone(&tx, org_id, peer, name).await?;
        told.extend(g.notify);
        for ch in g.changes {
            match ch {
                Change::UserMail => user_told = true,
                _ => links_ended = true,
            }
        }
    }
    tx.commit().await?;
    drop(c);
    if touched || !told.is_empty() || links_ended || user_told {
        let mut ch = vec![Change::OrgInbox];
        if links_ended {
            ch.push(Change::Audiences);
        }
        if user_told {
            ch.push(Change::UserMail);
        }
        ch.extend(told.iter().map(|id| Change::Mailbox(*id)));
        changes::notify_id(engine, org_id, ch);
        for id in told {
            // a running agent reads a notice at its next tool boundary; nobody is woken for one
            if let Some(h) = engine.agents.get(id) {
                h.send(crate::runtime::AgentMsg::Wake);
            }
        }
    }
    // what was still queued for a thread that is on no hub any more ends with it
    if touched {
        if let Err(e) = crate::net::threads::orphaned(engine, org_id).await {
            tracing::warn!(org_id, error = %format!("{e:#}"), "mail queued for a removed thread was not ended now; the drain ends it");
        }
    }
    if expanded_queued {
        crate::net::kick(engine);
    }
    for (event, peer, name, by) in events {
        let extra = match by {
            Some(b) => json!({ "by": b }),
            None => json!({}),
        };
        crate::domain::hub_thread_events::emit(engine, org_id, event, &peer, &name, extra, None);
    }
    Ok(())
}

/// Which threads the other side is active in now on one hub (`thread_active`, Mail hub 2.8.0 `client_kinds`):
/// written only where it differs. `peer_active_at` is kept on the row from thread news and never cleared here.
#[logged]
pub async fn hear_active(engine: &Engine, org_id: i64, hub: &str, active: &BTreeSet<(String, String)>) -> Result<()> {
    let mut c = engine.db.get().await?;
    let had = c
        .query(
            "SELECT peer, name FROM ot.hub_threads
              WHERE org_id = $1 AND hub = $2 AND peer_active_now = true",
            &[&org_id, &hub],
        )
        .await?;
    let mut set: Vec<(String, String, bool)> = Vec::new();
    let mut seen: BTreeSet<(String, String)> = BTreeSet::new();
    for r in &had {
        let key: (String, String) = (r.get(0), r.get(1));
        if !active.contains(&key) {
            set.push((key.0.clone(), key.1.clone(), false));
        }
        seen.insert(key);
    }
    for key in active {
        if !seen.contains(key) {
            set.push((key.0.clone(), key.1.clone(), true));
        }
    }
    if set.is_empty() {
        return Ok(());
    }
    let tx = c.transaction().await?;
    let mut written = 0;
    for (peer, name, on) in &set {
        written += tx
            .execute(
                "UPDATE ot.hub_threads SET peer_active_now = $5 WHERE org_id = $1 AND hub = $2 AND peer = $3 AND name = $4",
                &[&org_id, &hub, peer, name, on],
            )
            .await?;
    }
    tx.commit().await?;
    drop(c);
    if written > 0 {
        changes::notify_id(engine, org_id, vec![Change::OrgInbox]);
    }
    Ok(())
}

/// A hub's connection went down: live per-thread active flags from that hub are no longer known (stored
/// `peer_active_at` last-seen timestamps stay).
#[logged]
pub async fn forget_status(engine: &Engine, org_id: i64, hub: &str) -> Result<()> {
    let n = engine
        .db
        .get()
        .await?
        .execute(
            "UPDATE ot.hub_threads SET peer_listening = NULL, peer_active_now = false
              WHERE org_id = $1 AND hub = $2 AND (peer_listening IS NOT NULL OR peer_active_now = true)",
            &[&org_id, &hub],
        )
        .await?;
    if n > 0 {
        changes::notify_id(engine, org_id, vec![Change::OrgInbox]);
    }
    Ok(())
}

/// At the engine's start: live active flags from a former run are cleared (each hub sends `thread_active` again
/// with its first poll answer).
#[logged]
pub async fn clear_statuses(engine: &Engine) -> Result<()> {
    engine
        .db
        .get()
        .await?
        .execute(
            "UPDATE ot.hub_threads SET peer_listening = NULL, peer_active_now = false WHERE peer_listening IS NOT NULL OR peer_active_now = true",
            &[],
        )
        .await?;
    Ok(())
}

/// Derive the local-clock activity timestamp from a hub's `POST /api/send` or `POST /api/threads/send`
/// 2xx JSON body (`{received_at, duplicate}`), adjusting `received_at` by `hub_offset_ms` (`hub_now - local_now`) and
/// clamping at `now`. Leaves last seen alone (`None`) on unreadable (`Value::Null` / non-object), ambiguous
/// (missing both `received_at` and explicit `duplicate: false`), or duplicate receipts without `received_at`
/// so a delayed or truncated retry never fabricates fresh activity at retry time.
#[nolog]
pub(crate) fn send_activity_at(body: &Value, hub_offset_ms: i64, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
    let obj = body.as_object()?;
    if let Some(raw) = obj.get("received_at").and_then(Value::as_str).and_then(crate::util::parse_ts) {
        let local = raw - chrono::Duration::milliseconds(hub_offset_ms);
        return Some(local.min(now));
    }
    if obj.get("duplicate").and_then(Value::as_bool) == Some(false) {
        Some(now)
    } else {
        None
    }
}

/// An outbound thread message was accepted by a hub at `at`: raise this thread's monotonic `our_active_at`
/// high-water mark across all hub rows for `(org_id, peer, name)`. Returns `true` if any row moved forward.
#[logged]
pub async fn thread_sent<C: GenericClient + Sync>(client: &C, org_id: i64, peer: &str, name: &str, at: DateTime<Utc>) -> Result<bool> {
    let moved = client
        .execute(
            "UPDATE ot.hub_threads SET our_active_at = $4
              WHERE org_id = $1 AND peer = $2 AND name = $3
                AND (our_active_at IS NULL OR our_active_at < $4)",
            &[&org_id, &peer, &name, &at],
        )
        .await?;
    Ok(moved > 0)
}

// ------------------------------------------------------------ routing in

/// Where a received row of a thread goes (contract section 4, "In"), when its thread has a binder or weak links.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum In {
    /// its thread's create-and-bind is pending: held, and handed on once when that is settled or dropped
    Held,
    /// a reply to a weak thread link's message: those agents; each agent binder gets one passive copy, a project
    /// binder no job
    Weak { agents: Vec<(i64, String)>, binders: Vec<(i64, String)> },
    /// bound to an agent: that agent alone, waiting for it when it is halted or frozen
    Agent { id: i64, name: String },
    /// bound to a project: its queue's own rules, within this thread (`link`: the binding)
    Project { id: i64, name: String, link: i64 },
    /// several binders (only while the org allows several org-mailbox holders; USER 2026-12-05 m626fc33b89af,
    /// "symmetrical with how multiple primary inbox holders function"): as the mailbox's holders, the agents as
    /// copies (those that can run; every one, waiting, when none can), each project as its own queue, and a reply
    /// goes back to the binders that wrote or got what it quotes. `(node id, name)`; a project with its link
    Binders { agents: Vec<(i64, String)>, projects: Vec<(i64, String, i64)> },
}

/// Whether a received row lies in the thread that has its name TODAY. The row records which thread it came in
/// (`thread_refs`, `{hub: id}`, written when it arrived). When that thread was removed and another was made under
/// the same name, mail of the old one that is only handled now (it was held, or waited) is not the new thread's:
/// it neither binds it nor is delivered into it (review 2026-12-04, @threads-astra: binding and routing went by
/// peer and name alone). A row with NO recorded thread (the catalog had no id for it when it arrived) proves
/// nothing either: a name alone never makes it today's thread's mail. It stays the mailbox's, as history
/// (@coordinator-opus 2026-12-04 m26e6b5da7917). `ROW_IN_TODAYS_THREAD` is the same rule in SQL.
#[logged]
pub(crate) async fn row_in_todays_thread(c: &impl GenericClient, org: i64, row: &Value) -> Result<bool> {
    let (Some(peer), Some(name)) = (row["peer"].as_str(), row["hub_thread"].as_str()) else { return Ok(false) };
    let came_in = ref_pairs(row.get("thread_refs").filter(|v| !v.is_null()).cloned());
    let came_of = row.get("thread_of").and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_string);
    if came_in.is_empty() && came_of.is_none() {
        return Ok(false);
    }
    let today = c
        .query_one(
            "SELECT jsonb_object_agg(hub, hub_ref),
                    array_agg(DISTINCT thread_of) FILTER (WHERE thread_of <> '')
               FROM ot.hub_threads WHERE org_id = $1 AND peer = $2 AND name = $3 AND hub_ref <> ''",
            &[&org, &peer, &name],
        )
        .await?;
    let refs: Option<Value> = today.get(0);
    let ofs: Option<Vec<String>> = today.get(1);
    Ok(still_that_thread_with_of(&[came_in], &[came_of], refs.as_ref(), ofs.as_deref().unwrap_or(&[])))
}

/// `row_in_todays_thread` as a condition on `ot.org_inbox i`, for the queries that choose rows by who owns them
/// (the Do not disturb list and pull, `tools/org_inbox.rs`): a hub that still holds the thread under the id the
/// row recorded for it, or under the same logical `thread_of` token across hub turnover. Keep the two alike.
pub(crate) const ROW_IN_TODAYS_THREAD: &str = "(i.hub_thread IS NOT NULL AND EXISTS (SELECT 1 FROM ot.hub_threads ht \
     WHERE ht.org_id = i.org_id AND ht.peer = i.peer AND ht.name = i.hub_thread AND ht.hub_ref <> '' \
       AND ((i.thread_refs IS NOT NULL AND i.thread_refs->>ht.hub = ht.hub_ref) \
            OR (i.thread_of IS NOT NULL AND i.thread_of <> '' AND ht.thread_of <> '' AND ht.thread_of = i.thread_of))))";

/// Decide where a received `org_inbox` row goes because of its thread; None: it is routed as mail always was
/// (no thread, or a thread with neither a binder nor a weak link that the row answers). Decides only: the
/// caller (`orginbox_jobs::publish`, and the Do not disturb pull) acts on it.
#[logged]
pub(crate) async fn route_in(c: &impl GenericClient, org: i64, row: &Value) -> Result<Option<In>> {
    let (Some(peer), Some(name)) = (row["peer"].as_str(), row["hub_thread"].as_str()) else { return Ok(None) };
    if !peer.starts_with("@net:") || !valid_name(name) {
        return Ok(None);
    }
    // mail of a thread that was removed, handled only now: the thread that has the name today is another one
    if !row_in_todays_thread(c, org, row).await? {
        return Ok(None);
    }
    // a create-and-bind is on its way, or mail held for one still waits ahead of this row
    let held: bool = c
        .query_one(
            "SELECT EXISTS (SELECT 1 FROM ot.hub_thread_links WHERE org_id = $1 AND peer = $2 AND name = $3 AND ended_at IS NULL AND pending)
                 OR EXISTS (SELECT 1 FROM ot.org_inbox WHERE org_id = $1 AND thread_held AND peer = $2 AND hub_thread = $3 AND id < $4)",
            &[&org, &peer, &name, &row["id"].as_i64().unwrap_or(0)],
        )
        .await?
        .get(0);
    if held {
        return Ok(Some(In::Held));
    }
    let all: Vec<Link> = links(c, org, Some(peer), Some(name)).await?.into_iter().map(|l| l.2).filter(|l| !l.pending).collect();
    if all.is_empty() {
        return Ok(None);
    }
    let primaries: Vec<&Link> = all.iter().filter(|l| l.role == "primary").collect();
    let binder = primaries.first().copied();
    // 1. a reply to a weak thread link's message: the row quotes one of this org's sent rows of the same contact
    //    and thread that went out over a link that still stands
    let weak: Vec<&Link> = all.iter().filter(|l| l.role == "weak" && l.kind == "agent").collect();
    if !weak.is_empty() {
        let refs: Vec<String> = crate::domain::replies::snapshots(row.get("reply_to"), row.get("replies"))
            .iter()
            .filter(|q| q["box"] == "org")
            .filter_map(|q| q["id"].as_str().map(str::to_string))
            .collect();
        if !refs.is_empty() {
            let sent = c
                .query(
                    "SELECT uid, via_thread_weak FROM ot.org_inbox
                      WHERE org_id = $1 AND uid = ANY($2) AND dir = 'out' AND peer = $3 AND hub_thread = $4 AND via_thread_weak IS NOT NULL",
                    &[&org, &refs, &peer, &name],
                )
                .await?;
            let mut agents: Vec<(i64, String)> = Vec::new();
            for id in &refs {
                let Some(via) = sent.iter().find(|r| r.get::<_, String>(0) == *id).map(|r| r.get::<_, i64>(1)) else { continue };
                if let Some(l) = weak.iter().find(|l| l.id == via) {
                    if !agents.iter().any(|a| a.0 == l.node_id) {
                        agents.push((l.node_id, l.node.clone()));
                    }
                }
            }
            if !agents.is_empty() {
                let binders = primaries.iter().filter(|b| b.kind == "agent").map(|b| (b.node_id, b.node.clone())).collect();
                return Ok(Some(In::Weak { agents, binders }));
            }
        }
    }
    // several binders: as the mailbox's several holders
    if primaries.len() > 1 {
        let agents = primaries.iter().filter(|b| b.kind == "agent").map(|b| (b.node_id, b.node.clone())).collect();
        let projects = primaries.iter().filter(|b| b.kind == "project").map(|b| (b.node_id, b.node.clone(), b.id)).collect();
        return Ok(Some(In::Binders { agents, projects }));
    }
    // 2. bound to an agent; 3. bound to a project. Neither: as mail always went
    Ok(binder.map(|b| {
        if b.kind == "project" {
            In::Project { id: b.node_id, name: b.node.clone(), link: b.id }
        } else {
            In::Agent { id: b.node_id, name: b.node.clone() }
        }
    }))
}

/// What `hold_stranded` did: how many rows it held back for the thread's next binder, and the agents whose
/// unread copies it took back (their mailboxes change).
#[derive(Debug, Default)]
pub(crate) struct Stranded {
    pub held: usize,
    pub agents: Vec<i64>,
}

/// Thread mail that waits for a node that is no longer the thread's binder (USER 2026-12-20 08:40Z, docket
/// `threads-mail-left-undelivered-for-an-agent-that-c`: "those undelivered messages are stranged and undelivered,
/// and readable by nobody"). A frozen or halted binder's copy waits in its own mailbox (`In::Agent`); when the
/// thread is re-bound (a grant moves it, a revoke, the binder retired, archived, dissolved or deleted, or a link
/// that ended before this rule) that copy would wait for an agent the thread no longer goes to.
///
/// Called right after the binding changed, in the same transaction. Every UNREAD (`pending`) direct copy of a row
/// of TODAY's thread held by an agent that was once its binder and is not one now is taken back (`retracted`, with
/// `extra.thread_moved`), and its name leaves the row's delivery record (`orginbox::undelivered`). A row nobody else
/// got is then kept back (`thread_held`), so the existing held path hands it on in arrival order to whoever the thread goes to now
/// (`release_held`, the network pass's `sweep_held`), binding it first when it has no binder, and later mail of
/// the thread waits behind it (`route_in`). Read or delivered copies stay where they are, as history; passive
/// copies (`thread_copy`) and rows pulled, read, set aside or held for Do not disturb are left alone. A copy taken
/// back is never delivered, so a binder that thaws later gets nothing twice. A project's queued jobs are not
/// moved (a project's queue is handed out by its own rules).
#[logged]
pub(crate) async fn hold_stranded(c: &impl GenericClient, org: i64, peer: &str, name: &str, why: &str) -> Result<Stranded> {
    let taken = c
        .query(
            &format!(
                "WITH taken AS (
                   UPDATE ot.mail m SET state = 'retracted',
                          extra = m.extra || jsonb_build_object('thread_moved', jsonb_build_object('at', now(), 'why', $4::text))
                     FROM ot.org_inbox i
                    WHERE m.org_id = $1 AND m.recipient_kind = 'agent' AND m.state = 'pending'
                      AND NOT (m.extra ? 'thread_copy') AND m.extra->>'org_inbox_source' = i.uid
                      AND i.org_id = $1 AND i.dir = 'in' AND i.peer = $2 AND i.hub_thread = $3
                      AND NOT i.read AND i.pulled_by IS NULL AND i.set_aside_at IS NULL AND NOT i.dnd_held AND NOT i.thread_held
                      AND {ROW_IN_TODAYS_THREAD}
                      AND EXISTS (SELECT 1 FROM ot.hub_thread_links l
                                   WHERE l.org_id = $1 AND l.peer = $2 AND l.name = $3 AND l.role = 'primary' AND l.node_id = m.recipient_agent_id)
                      AND NOT EXISTS (SELECT 1 FROM ot.hub_thread_links l JOIN ot.agents a ON a.id = l.node_id AND a.state = 'live'
                                       WHERE l.org_id = $1 AND l.peer = $2 AND l.name = $3 AND l.role = 'primary' AND l.node_id = m.recipient_agent_id
                                         AND l.ended_at IS NULL AND NOT l.pending)
                   RETURNING i.id, i.uid, m.recipient_name, m.recipient_agent_id)
                 SELECT uid, array_agg(recipient_name), array_agg(DISTINCT recipient_agent_id) FROM taken GROUP BY id, uid ORDER BY id"
            ),
            &[&org, &peer, &name, &why],
        )
        .await?;
    let mut out = Stranded::default();
    for r in &taken {
        let (uid, names, agents): (String, Vec<String>, Vec<i64>) = (r.get(0), r.get(1), r.get(2));
        let held = crate::domain::orginbox::undelivered(c, &uid, &names).await?;
        if held {
            out.held += 1;
        }
        for a in agents {
            if !out.agents.contains(&a) {
                out.agents.push(a);
            }
        }
    }
    Ok(out)
}

/// Whether this agent is the binder of any thread (the Do not disturb pull admits it for its own threads' mail).
#[logged]
pub(crate) async fn binds_any(c: &impl GenericClient, org: i64, node_id: i64) -> Result<bool> {
    Ok(c
        .query_opt(
            "SELECT 1 FROM ot.hub_thread_links WHERE org_id = $1 AND node_id = $2 AND role = 'primary' AND ended_at IS NULL AND NOT pending LIMIT 1",
            &[&org, &node_id],
        )
        .await?
        .is_some())
}

/// Where a mail spark of this conversation starts (mail that arrived) or ends (mail that goes out) on the canvas:
/// the thread's own node for mail in a thread, the org mailbox otherwise (USER 2026-12-04 m63e1c725651a: "the
/// spark for threads start from the position of the org mailbox instead of the position of the thread node").
/// The thread's end is `thread:<address>/<name>`, the id the desktop gives the thread's chip (`threadChipId`); the
/// desktop falls back to the mailbox when the thread has no node.
#[nolog]
pub(crate) fn spark_end(peer: &str, thread: Option<&str>) -> String {
    match (peer.strip_prefix("@net:"), thread.filter(|t| valid_name(t))) {
        (Some(address), Some(name)) if !address.is_empty() => format!("thread:{address}/{name}"),
        _ => "org_inbox".into(),
    }
}

/// The same for a stored `org_inbox` row.
#[nolog]
pub(crate) fn spark_end_of(row: &Value) -> String {
    spark_end(row["peer"].as_str().unwrap_or(""), row["hub_thread"].as_str())
}

/// The recipients of one thread row, for `thread.mail.waiting` once its delivery is committed (contract section
/// 7): the event is seen only by an agent that got that mail.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ThreadMail {
    pub peer: String,
    pub thread: String,
    /// `binder`, `project`, `weak` or `mailbox`
    pub route: &'static str,
    pub only: Vec<i64>,
}

/// Say `thread.mail.waiting` for these deliveries (never for outgoing mail, never while Org Do not disturb holds
/// the row: a held row is not delivered, so it is not here).
#[logged]
pub(crate) fn mail_waiting(engine: &Engine, org_id: i64, mails: Vec<ThreadMail>) {
    for m in mails {
        if m.only.is_empty() {
            continue;
        }
        crate::domain::hub_thread_events::emit(engine, org_id, "thread.mail.waiting", &m.peer, &m.thread, json!({ "route": m.route }), Some(m.only));
    }
}

/// The rows held while this thread's create-and-bind was pending are published now, in arrival order, by the
/// ordinary path, to whoever is entitled now; each once. Called when the pending link is settled or dropped
/// (`hub_thread_ops`), and by the network pass for rows nobody released (`sweep_held`). How many it handled.
#[logged]
pub async fn release_held(engine: &Arc<Engine>, org_id: i64, peer: &str, name: &str) -> Result<usize> {
    crate::domain::orginbox::release_thread_held(engine, org_id, peer, name).await
}

/// Each network pass: held rows whose thread has no pending link any more are released (a create-and-bind that
/// ended while the engine stopped, or whose caller never got to release them). One probe of a partial index
/// that is empty unless a create-and-bind is under way.
#[logged]
pub async fn sweep_held(engine: &Arc<Engine>) -> Result<()> {
    let rows = {
        let c = engine.db.get().await?;
        c.query(
            "SELECT DISTINCT i.org_id, i.peer, i.hub_thread FROM ot.org_inbox i
              WHERE i.thread_held AND i.hub_thread IS NOT NULL
                AND NOT EXISTS (SELECT 1 FROM ot.hub_thread_links l WHERE l.org_id = i.org_id AND l.peer = i.peer AND l.name = i.hub_thread
                                   AND l.ended_at IS NULL AND l.pending)
              LIMIT 50",
            &[],
        )
        .await?
    };
    for r in rows {
        let (org, peer, name): (i64, String, String) = (r.get(0), r.get(1), r.get(2));
        release_held(engine, org, &peer, &name).await?;
    }
    Ok(())
}

/// The wrapper line of a passive copy of thread mail (`ot.mail.extra.thread_copy`), or None for any other mail:
/// what someone else wrote in a thread bound to the reader, or a reply that went to a weak link's agent.
#[nolog]
pub(crate) fn copy_note(extra: &Value) -> Option<String> {
    // several org-mailbox holders: what another holder sent outside (USER 2026-12-05 m8d0e03a58e71)
    if let Some(copy) = extra.get("holder_copy") {
        let peer = copy["peer"].as_str()?;
        let by = copy["by"].as_str().filter(|b| *b != "user")?;
        return Some(format!("Passive copy: {by} wrote this to {peer} from the org mailbox, which you hold with it. No reply is expected."));
    }
    let copy = extra.get("thread_copy")?;
    let thread = extra["hub_thread"].as_str().filter(|t| valid_name(t))?;
    match copy["dir"].as_str()? {
        "out" => {
            let peer = copy["peer"].as_str()?;
            let by = match copy["by"].as_str() {
                Some("user") | None => "the user",
                Some(agent) => agent,
            };
            Some(format!("Passive copy: {by} wrote this to {peer} in thread {thread}, which is bound to you. No reply is expected."))
        }
        "in" => {
            let to = copy["to"].as_str()?;
            Some(format!("Passive copy: this reply in thread {thread}, which is bound to you, answers a message {to} sent over a weak link to the thread; {to} received it."))
        }
        _ => None,
    }
}

// ------------------------------------------------------------ the send plan

/// The thread an outside send is in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct InThread {
    /// `@net:<address>`
    pub peer: String,
    pub name: String,
    /// the message named it (else it is the thread of the mail it answers)
    pub named: bool,
    /// WHICH thread the answered mail was in: `(hub, that hub's id of the thread)` as the mail's own row
    /// recorded it (`ot.org_inbox.thread_refs`). Empty: nothing was answered, or the answered mail is from
    /// before rows recorded it. A reply goes only into a thread that is still one of these (review 2026-12-04:
    /// the quoted row gave only the name, so a reply to mail of a removed thread took the next of that name).
    /// One entry for each answered message that lies in a thread: every one of them must still be in the thread
    /// that is there, so mail of a removed thread quoted together with mail of its replacement is refused too
    /// (OT-26). An entry with no pair is an answered thread message whose thread is not recorded any more (its
    /// row's references were pruned when the thread went): nothing says it was in today's thread, and a reply
    /// to it is refused (review 2026-12-04: it was dropped and the reply passed). Empty: nothing answered.
    pub origin: Vec<Vec<(String, String)>>,
    /// Parallel to `origin`: each answered thread message's logical `ot.org_inbox.thread_of` token, so a reply
    /// to a pre-cutover message still succeeds after the old hub drops the thread while another hub holds the
    /// same logical `thread_of`, without reviving a dissolved+replaced thread.
    pub origin_of: Vec<Option<String>>,
}

/// `(hub, id)` pairs of a row's `thread_refs`.
#[nolog]
fn ref_pairs(refs: Option<Value>) -> Vec<(String, String)> {
    refs.as_ref()
        .and_then(|v| v.as_object())
        .map(|m| m.iter().filter_map(|(k, v)| v.as_str().map(|id| (k.clone(), id.to_string()))).collect())
        .unwrap_or_default()
}

/// Whether the thread every answered message was in is still what the catalog holds: `refs` is today's
/// `{hub: id}`. Each answered message needs one hub that still holds its thread under the id it had; one whose
/// thread is not recorded (no pair) has none.
#[nolog]
pub(crate) fn still_that_thread(origin: &[Vec<(String, String)>], refs: Option<&Value>) -> bool {
    still_that_thread_with_of(origin, &[], refs, &[])
}

/// Like [`still_that_thread`], also accepting a match on the thread's logical `thread_of` token across hub turnover.
#[nolog]
pub(crate) fn still_that_thread_with_of(
    origin: &[Vec<(String, String)>],
    origin_of: &[Option<String>],
    refs: Option<&Value>,
    today_ofs: &[String],
) -> bool {
    origin.iter().enumerate().all(|(idx, one)| {
        let by_ref = one.iter().any(|(hub, id)| refs.and_then(|r| r.get(hub)).and_then(|v| v.as_str()) == Some(id.as_str()));
        let by_of = origin_of
            .get(idx)
            .and_then(|o| o.as_deref())
            .filter(|o| !o.is_empty())
            .is_some_and(|o| today_ofs.iter().any(|t| t == o));
        by_ref || by_of
    })
}

/// The right an outside send in a thread rests on (contract section 4, "Out"), rechecked in the queueing
/// transaction.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Right {
    /// the user, a primary mailbox holder or a top-level agent: any thread
    Any,
    /// the thread's agent binder (its link)
    Binder(i64),
    /// a weak thread link (its link)
    Weak(i64),
    /// a worker through its job (D10): the binding the job came through
    Job(i64),
}

/// One outside send in a thread, as `plan_send` decided it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SendPlan {
    /// `@net:<address>`
    pub peer: String,
    /// the thread it goes out in
    pub thread: String,
    /// the weak thread link it goes out over (`ot.org_inbox.via_thread_weak`): a reply quoting it comes back to
    /// that agent while the link stands
    pub via_weak: Option<i64>,
    /// the sender is a primary mailbox holder or a top-level agent: its standing in the org mailbox is taken as
    /// for any outside send (`orginbox::ensure_holders`)
    pub mailbox: bool,
    /// `InThread::origin`: the queueing transaction takes the message only into one of these threads
    pub(crate) origin: Vec<Vec<(String, String)>>,
    /// Parallel to `origin`: `InThread::origin_of`
    pub(crate) origin_of: Vec<Option<String>>,
    right: Right,
}

impl SendPlan {
    /// The send rests on the sender's job (D10): the sent row records the job, as any job reply does.
    #[nolog]
    pub(crate) fn by_job(&self) -> bool {
        matches!(self.right, Right::Job(_))
    }
}

/// The hub thread a queued outside message went out in, as its org mailbox row keeps it (`ot.org_inbox.hub_thread`).
/// None for the main conversation.
#[logged]
pub(crate) async fn thread_of_sent(engine: &Engine, org_id: i64, uid: &str) -> Result<Option<String>> {
    let client = engine.db.get().await?;
    let row = client.query_opt("SELECT hub_thread FROM ot.org_inbox WHERE org_id = $1 AND uid = $2 AND dir = 'out'", &[&org_id, &uid]).await?;
    Ok(row.and_then(|r| r.get::<_, Option<String>>(0)).filter(|t| valid_name(t)))
}

/// The thread an outside send is in (contract section 4, "Out"): the one the message names, or the one of the
/// mail it answers. A reply stays in its thread: naming another one than the answered mail's is refused. None:
/// the main conversation. `to` is the bare recipient (`net:<address>` or `org:<slug>`).
#[logged]
pub(crate) async fn thread_of_send(engine: &Engine, org_id: i64, out: &Outgoing, to: &str) -> Result<Option<InThread>> {
    let named = out.thread.as_deref().map(str::trim).filter(|t| !t.is_empty());
    let Some(address) = to.strip_prefix("net:") else {
        if named.is_some() {
            crate::refuse!(BadRequest, "a thread is for mail to one mail hub contact (@net:<address>); mail between organizations on this computer has no threads; nothing was sent");
        }
        return Ok(None);
    };
    if let Some(n) = named {
        if !valid_name(n) {
            crate::refuse!(BadRequest, "{NAME_RULE}; nothing was sent");
        }
    }
    let peer = format!("@net:{}", address.trim());
    let agent: Option<i64> = match &out.from {
        crate::domain::mail::From::Agent { id, .. } => Some(*id),
        _ => None,
    };
    let quotes: Vec<Quoted> = crate::domain::replies::snapshots(out.reply_to.as_ref(), Some(&json!(out.replies)))
        .iter()
        .filter_map(|q| q["id"].as_str().map(|id| Quoted { id: id.to_string(), org_box: Some(q["box"] == "org") }))
        .collect();
    conversation_of(engine, org_id, peer, agent, named, &quotes).await
}

/// One answered mail, by its id. `org_box`: whether it is one of the org mailbox's own rows (the send knows, from
/// the quote it resolved) or the sender's own copy; None when only the id is known (typing reads a call's
/// arguments before anything is resolved): the mailbox's row of that id with this contact is looked for first,
/// then the sender's copy.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Quoted {
    pub id: String,
    pub org_box: Option<bool>,
}

/// The conversation a message to `peer` (`@net:<address>`) is in, from the thread it names and EVERY mail it
/// answers: `thread_of_send`'s rule, apart from the `Outgoing` it is usually read from, so that what follows the
/// send without being one decides alike (typing, `net/typing.rs`; review 2026-12-04, @threads-astra: it read the
/// first reply target only and did not tell a known main-conversation quote from one that was not found).
/// None: the main conversation. A refusal is the send's refusal.
#[logged]
pub(crate) async fn conversation_of(engine: &Engine, org_id: i64, peer: String, agent: Option<i64>, named: Option<&str>, quotes: &[Quoted]) -> Result<Option<InThread>> {
    let mut answered: Vec<String> = Vec::new();
    let mut origin: Vec<Vec<(String, String)>> = Vec::new();
    let mut origin_of: Vec<Option<String>> = Vec::new();
    // an answered message that is KNOWN to lie in the main conversation with this contact (its row or copy was
    // found, and names no thread). An answered message that was not found here says nothing either way.
    let mut main = false;
    if !quotes.is_empty() {
        let c = engine.db.get().await?;
        for q in quotes {
            let id = q.id.as_str();
            // the thread's name, and which thread it was: the org mailbox row's own record (a copy names its row)
            let mut found: Option<(Option<String>, Option<Value>, Option<String>)> = None;
            if q.org_box != Some(false) {
                // one of the org mailbox's own rows of this contact
                found = c
                    .query_opt("SELECT hub_thread, thread_refs, thread_of FROM ot.org_inbox WHERE org_id = $1 AND uid = $2 AND peer = $3", &[&org_id, &id, &peer])
                    .await?
                    .map(|r| (r.get(0), r.get(1), r.get(2)));
            }
            if found.is_none() && q.org_box != Some(true) {
                // the sender's own copy of thread mail from this contact (or its passive copy of mail to it)
                found = c.query_opt(
                    // The org mailbox row a copy is of, wherever that kind of copy keeps it (OT-26: only the first
                    // was read, so the others had no origin and passed): a direct, pulled or passive inbound copy
                    // names it (`org_inbox_source`); the binder's passive copy of a sent message too
                    // (`thread_copy.org_row`); a worker's copy of a project job, or of a follow-up bundled with
                    // it, names its job mail, which names the row (`extra.org_inbox.uid`).
                    "SELECT m.extra->>'hub_thread', i.thread_refs, i.thread_of
                       FROM ot.mail m
                       LEFT JOIN ot.org_inbox i
                         ON i.org_id = m.org_id
                        AND i.uid = COALESCE(m.extra->>'org_inbox_source', m.extra->'thread_copy'->>'org_row',
                                             (SELECT j.extra->'org_inbox'->>'uid' FROM ot.mail j
                                               WHERE j.org_id = m.org_id AND j.uid = COALESCE(m.extra->'via_project'->>'mail', m.extra->>'outside_job')))
                      WHERE m.org_id = $1 AND m.uid = $2 AND (m.sender = $3 OR m.extra->'thread_copy'->>'peer' = $3)
                        AND ($4::bigint IS NULL OR m.recipient_agent_id = $4 OR m.sender_agent_id = $4)",
                    &[&org_id, &id, &peer, &agent],
                )
                .await?
                .map(|r| (r.get(0), r.get(1), r.get(2)));
            }
            let Some((found, refs, of)) = found else { continue };
            match found.filter(|t| valid_name(t)) {
                Some(t) => {
                    // (kept when empty too: an answered thread message with no recorded thread is not "no quote")
                    origin.push(ref_pairs(refs));
                    origin_of.push(of.filter(|s| !s.is_empty()));
                    if !answered.contains(&t) {
                        answered.push(t);
                    }
                }
                None => main = true,
            }
        }
    }
    if answered.len() > 1 {
        crate::refuse!(BadRequest, "the messages you answer are in different threads ({}); a reply stays in one thread; nothing was sent", answered.join(", "));
    }
    // The main conversation is a conversation too: a reply to mail of it stays there. Answering it together with
    // mail of a thread, or naming a thread for it, is refused before anything is queued (review 2026-12-04: a
    // known main-conversation quote was passed over like one that was not found).
    if main {
        if let Some(a) = answered.first() {
            crate::refuse!(BadRequest, "the messages you answer are in the main conversation with {peer} and in thread {a}; a reply stays in one conversation; nothing was sent");
        }
        if let Some(n) = named {
            crate::refuse!(
                BadRequest,
                "the message you answer is in the main conversation with {peer}, not in thread {n}: a reply stays in its conversation; nothing was sent (leave out reply_to to write in thread {n}, or leave out thread to answer in the main conversation)"
            );
        }
    }
    let name = match (named, answered.into_iter().next()) {
        (Some(n), Some(a)) if n != a => {
            crate::refuse!(BadRequest, "the message you answer is in thread {a} with {peer}: a reply stays in its thread (you named {n}); nothing was sent")
        }
        (Some(n), _) => (n.to_string(), true),
        (None, Some(a)) => (a, false),
        (None, None) => return Ok(None),
    };
    Ok(Some(InThread { peer, name: name.0, named: name.1, origin, origin_of }))
}

#[nolog]
pub(crate) fn threads_line(mine: &[(String, String, String)]) -> String {
    mine.iter()
        .map(|(peer, name, role)| format!("{name} with {peer} ({})", if role == "primary" { "binder" } else { "weak link" }))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Nobody writes in a thread that has no binder (USER 2026-12-04 m3f1af8bc29a9: "you should not have been able
/// to reply to this thread without a binder; all active threads that are ready to message need a binder to
/// exist (and thus a node on the canvas)"). This replaces plan section 4.1's "mailbox holders and top-level
/// agents may write in any thread" and "a weak link may write in threads nobody is bound to" for a thread
/// without a binder. The refusal says how the thread gets one.
#[nolog]
fn unbound_refusal(t: &InThread) -> anyhow::Error {
    crate::domain::user_err(
        crate::domain::UserError::Conflict,
        format!(
            "thread {0} with {1} has no binder, and nobody writes in a thread without one; nothing was sent. Bind it first: orgtree_thread action=grant peer={1} thread={0} agent=<name> (or project=<name>). Mail that {1} writes in it also binds it: to the org mailbox's holder, else to an agent with a weak link to the mailbox, else to the first top-level agent; with none of them it waits.",
            t.name, t.peer
        ),
    )
}

/// A message goes into a thread a hub of the org holds NOW, whoever names it and however: a name typed in the
/// call, or the thread of the mail it answers. A typing mistake never starts a conversation, and an answer to
/// mail of a thread that was removed is not kept for whatever is made under that name later (review 2026-12-04,
/// OT-20: such a row waited without a destination and was then taken by the next thread of the name). `_linked`
/// no longer excuses the check: a link is to a name, the destination is a hub's thread.
#[logged]
async fn must_exist(c: &impl GenericClient, org_id: i64, t: &InThread, _linked: bool) -> Result<()> {
    let row = c
        .query_one(
            "SELECT jsonb_object_agg(hub, hub_ref),
                    array_agg(DISTINCT thread_of) FILTER (WHERE thread_of <> '')
               FROM ot.hub_threads WHERE org_id = $1 AND peer = $2 AND name = $3 AND hub_ref <> ''",
            &[&org_id, &t.peer, &t.name],
        )
        .await?;
    let refs: Option<Value> = row.get(0);
    let ofs: Option<Vec<String>> = row.get(1);
    if !refs.as_ref().and_then(|v| v.as_object()).is_some_and(|m| !m.is_empty()) {
        crate::refuse!(
            NotFound,
            "no thread named {} with {} on this organization's mail hubs now; nothing was sent (orgtree_thread action=list shows the threads, action=create makes one; a thread that was just created shows once its hub has named it)",
            t.name,
            t.peer
        );
    }
    // the mail being answered was in ANOTHER thread of this name, which is gone: the one there now is not its
    // conversation, and an answer is never moved into it
    if !still_that_thread_with_of(&t.origin, &t.origin_of, refs.as_ref(), ofs.as_deref().unwrap_or(&[])) {
        crate::refuse!(
            NotFound,
            "the thread {} with {} that this mail was in has been removed; the thread that has that name now is another one, and a reply is not moved into it. Nothing was sent: write to the thread that is there without reply_to (thread={}) if that is what you mean",
            t.name,
            t.peer,
            t.name
        );
    }
    Ok(())
}

/// Whether this agent may write to the contact in this thread, and how (contract section 4, "Out"; plan section
/// 4.1), in this order: a worker through its job, while the binding the job came through stands; a primary
/// mailbox holder or a top-level agent, in any thread; the thread's agent binder; a weak thread link; an
/// org-mailbox weak link, in a thread nobody is bound to. Anyone else is refused, and the refusal lists the
/// sender's own threads. `job`: the job right `orginbox_jobs::reply_right` found for this very send;
/// `job_named`: it names a job copy whose right is gone.
#[logged]
pub(crate) async fn plan_send(engine: &Engine, org_id: i64, sender: (i64, &str), t: &InThread, job: Option<&str>, job_named: bool) -> Result<SendPlan> {
    let c = engine.db.get().await?;
    let all: Vec<Link> = links(&**c, org_id, Some(t.peer.as_str()), Some(t.name.as_str())).await?.into_iter().map(|l| l.2).filter(|l| !l.pending).collect();
    must_exist(&**c, org_id, t, !all.is_empty()).await?;
    // no binder: nobody writes there, whatever right the sender has elsewhere
    if !all.iter().any(|l| l.role == "primary") {
        return Err(unbound_refusal(t));
    }
    // every binder (several while the org allows several org-mailbox holders)
    let binders: Vec<&Link> = all.iter().filter(|l| l.role == "primary").collect();
    let weak = all.iter().find(|l| l.role == "weak" && l.node_id == sender.0).map(|l| l.id);
    let plan = |right: Right, via_weak: Option<i64>| SendPlan { peer: t.peer.clone(), thread: t.name.clone(), via_weak, mailbox: right == Right::Any, origin: t.origin.clone(), origin_of: t.origin_of.clone(), right };
    // 1. a worker through its job: the answer goes out in the job's thread and nowhere else
    let mut job_ended = job_named;
    if let Some(job) = job {
        let j = c
            .query_opt("SELECT extra->'org_inbox'->>'hub_thread', (extra->'org_inbox'->>'thread_link')::bigint FROM ot.mail WHERE org_id = $1 AND uid = $2", &[&org_id, &job])
            .await?;
        let (of, through): (Option<String>, Option<i64>) = match &j {
            Some(r) => (r.get(0), r.get(1)),
            None => (None, None),
        };
        if of.as_deref() == Some(t.name.as_str()) {
            // A6: the right ends at once when the thread is unbound or moved. A job made while nobody was bound
            // (before 2026-12-04 a thread could carry mail without a binder) ended when somebody was bound.
            if let Some(l) = through.filter(|l| binders.iter().any(|b| b.id == *l && b.kind == "project")) {
                return Ok(plan(Right::Job(l), None));
            }
        }
        job_ended = true;
    }
    // 2. a primary mailbox holder or a top-level agent: any thread
    let raw: Value = c.query_one("SELECT settings FROM ot.orgs WHERE id = $1", &[&org_id]).await?.get(0);
    let multi = crate::feed::groups::effective_settings(&raw, &engine.settings.defaults())["org_inbox_multi_holder"].as_bool().unwrap_or(false);
    let holder = crate::domain::orginbox::holder_agents(&**c, org_id, multi).await?.iter().any(|h| h == sender.1);
    let top = !holder
        && c.query_opt(
            "SELECT 1 FROM ot.agents WHERE id = $1 AND org_id = $2 AND state = 'live' AND kind = 'agent' AND ot.outside_top_level(id)",
            &[&sender.0, &org_id],
        )
        .await?
        .is_some();
    if holder || top {
        return Ok(plan(Right::Any, weak));
    }
    // 3. the thread's agent binder (one of them)
    if let Some(b) = binders.iter().find(|b| b.node_id == sender.0 && b.kind == "agent") {
        return Ok(plan(Right::Binder(b.id), None));
    }
    // 4. a weak thread link
    if let Some(l) = weak {
        return Ok(plan(Right::Weak(l), Some(l)));
    }
    // (an org-mailbox weak link wrote in threads nobody was bound to; no thread is written in without a binder now)
    let mine = links_of(&**c, org_id, sender.0).await?;
    let own = if mine.is_empty() { String::new() } else { format!(" Your threads: {}.", threads_line(&mine)) };
    if job_ended {
        crate::refuse!(
            Forbidden,
            "your job no longer lets you answer {} in thread {}: the thread was unbound or moved, or the job is acked or no longer yours; nothing was sent.{own}",
            t.peer,
            t.name
        );
    }
    crate::refuse!(
        Forbidden,
        "thread {} with {} is bound: its binder, an agent with a weak link to it, a primary org-mailbox holder or a top-level agent may write in it; nothing was sent (orgtree_thread action=request asks for a link).{own}",
        t.name,
        t.peer
    );
}

/// The engine's own send in a thread (a user-origin outside send is refused in `orginbox::send_extern`): no right
/// to check; the thread a message names must exist and have a binder.
#[logged]
pub(crate) async fn plan_free(engine: &Engine, org_id: i64, t: &InThread) -> Result<SendPlan> {
    let c = engine.db.get().await?;
    must_exist(&**c, org_id, t, false).await?;
    // a thread without a binder has no node on the canvas to write from
    if binder(&**c, org_id, &t.peer, &t.name).await?.is_none() {
        return Err(unbound_refusal(t));
    }
    Ok(SendPlan { peer: t.peer.clone(), thread: t.name.clone(), via_weak: None, mailbox: false, origin: t.origin.clone(), origin_of: t.origin_of.clone(), right: Right::Any })
}

/// Inside the queueing transaction: the right the plan rests on must still hold, its link row locked `FOR
/// SHARE`, so an unbind or a move that commits first refuses the send and one that comes after finds the send
/// accepted (A6: "a send already accepted finishes").
#[logged]
pub(crate) async fn recheck_send(tx: &impl GenericClient, org_id: i64, plan: &SendPlan, sender: Option<i64>) -> Result<()> {
    // the binder must still stand for every right (its row locked like the right's own: an unbind that commits
    // first refuses the send, one that comes after finds the send accepted)
    let bound_now = "SELECT 1 FROM ot.hub_thread_links l JOIN ot.agents a ON a.id = l.node_id AND a.state = 'live'
          WHERE l.org_id = $1 AND l.peer = $2 AND l.name = $3 AND l.role = 'primary' AND l.ended_at IS NULL AND NOT l.pending LIMIT 1 FOR SHARE OF l";
    let stands = tx.query_opt(bound_now, &[&org_id, &plan.peer, &plan.thread]).await?.is_some() && match &plan.right {
        Right::Any => true,
        Right::Binder(l) | Right::Weak(l) => {
            let role = if matches!(plan.right, Right::Binder(_)) { "primary" } else { "weak" };
            tx.query_opt(
                "SELECT 1 FROM ot.hub_thread_links l JOIN ot.agents a ON a.id = l.node_id AND a.state = 'live'
                  WHERE l.id = $1 AND l.org_id = $2 AND l.node_id = $3 AND l.role = $4 AND l.ended_at IS NULL AND NOT l.pending
                    FOR SHARE OF l",
                &[l, &org_id, &sender.unwrap_or(0), &role],
            )
            .await?
            .is_some()
        }
        Right::Job(l) => tx
            .query_opt(
                "SELECT 1 FROM ot.hub_thread_links l JOIN ot.agents a ON a.id = l.node_id AND a.state = 'live' AND a.kind = 'project'
                  WHERE l.id = $1 AND l.org_id = $2 AND l.role = 'primary' AND l.ended_at IS NULL FOR SHARE OF l",
                &[l, &org_id],
            )
            .await?
            .is_some(),
    };
    if !stands {
        crate::refuse!(
            Forbidden,
            "thread {} with {} was unbound, moved or bound while this message was being sent, and with that your right to write in it ended; nothing was sent",
            plan.thread,
            plan.peer
        );
    }
    Ok(())
}

/// Inside the queueing transaction, once the sent row is stored: when someone other than the thread's agent
/// binder writes in a bound thread, the binder gets one passive copy (a notice from the engine: it wakes nobody),
/// so it sees everything written in its thread while it is bound (plan section 4.1). A project binder gets no
/// job for it. Returns the binder, for the notification after the commit.
#[logged]
#[allow(clippy::too_many_arguments)]
pub(crate) async fn copy_to_binder(tx: &impl GenericClient, org_id: i64, plan: &SendPlan, by: &str, sender: Option<i64>, org_row: &str, body: &str, attachments: &[Value]) -> Result<Vec<i64>> {
    // every agent binder but the writer: with several binders each hears what the others write (USER 2026-12-05
    // m8d0e03a58e71: "do send bound agents copies of each other's outbound mail")
    let rows = tx
        .query(
            "SELECT a.id, a.name FROM ot.hub_thread_links l JOIN ot.agents a ON a.id = l.node_id AND a.state = 'live' AND a.kind = 'agent'
              WHERE l.org_id = $1 AND l.peer = $2 AND l.name = $3 AND l.role = 'primary' AND l.ended_at IS NULL AND NOT l.pending ORDER BY l.id",
            &[&org_id, &plan.peer, &plan.thread],
        )
        .await?;
    let mut told = Vec::new();
    for b in &rows {
        let (id, name): (i64, String) = (b.get(0), b.get(1));
        if sender == Some(id) {
            continue;
        }
        // from the engine, never from the writer: the writer's Sent box holds its one message, the org mailbox's row
        tx.execute(
            "INSERT INTO ot.mail (uid, org_id, sender, recipient_kind, recipient_agent_id, recipient_name, kind, notice, body, attachments, state, extra)
             VALUES ($1, $2, '@system', 'agent', $3, $4, 'system', true, $5, $6, 'pending', $7)",
            &[
                &uid("m"), &org_id, &id, &name, &crate::util::pg_text(body).as_ref(),
                &crate::util::pg_json(&Value::Array(attachments.to_vec())).as_ref(),
                &json!({ "hub_thread": plan.thread, "thread_copy": { "dir": "out", "peer": plan.peer, "by": by, "org_row": org_row } }),
            ],
        )
        .await?;
        told.push(id);
    }
    Ok(told)
}
/// The threads that have more than one binder, as "<name> with <peer> (<n> binders)": several-holder mode is not
/// turned off while any is left (`orginbox::may_leave_multi_holder`).
#[logged]
pub(crate) async fn several_binders(c: &impl GenericClient, org: i64) -> Result<Vec<String>> {
    let rows = c
        .query(
            "SELECT l.name, l.peer, count(*) FROM ot.hub_thread_links l JOIN ot.agents a ON a.id = l.node_id AND a.state = 'live'
              WHERE l.org_id = $1 AND l.role = 'primary' AND l.ended_at IS NULL
              GROUP BY l.peer, l.name HAVING count(*) > 1 ORDER BY l.peer, l.name",
            &[&org],
        )
        .await?;
    Ok(rows.iter().map(|r| format!("{} with {} ({} binders)", r.get::<_, String>(0), r.get::<_, String>(1), r.get::<_, i64>(2))).collect())
}


/// The refusal for an agent whose only outside right is a thread link and that names no thread and answers no
/// thread mail: it lists its threads (contract section 4, "Out"). An agent with no link, or a refusal that is no
/// matter of rights, gets the refusal as it was.
#[logged]
pub(crate) async fn only_threads(engine: &Engine, org_id: i64, agent: i64, refusal: anyhow::Error) -> anyhow::Error {
    if !matches!(refusal.downcast_ref::<UserError>(), Some(UserError::Forbidden(_))) {
        return refusal;
    }
    let mine = match engine.db.get().await {
        Ok(c) => links_of(&**c, org_id, agent).await.unwrap_or_default(),
        Err(_) => Vec::new(),
    };
    if mine.is_empty() {
        return refusal;
    }
    anyhow::Error::new(UserError::Forbidden(format!(
        "you hold a thread audience, not the org mailbox: name the thread (thread=<name>) or reply to mail from it (reply_to); nothing was sent. Your threads: {}.",
        threads_line(&mine)
    )))
}

/// What the sender is told beside "Queued": the thread, and that a closed one is reopened by the message.
#[logged]
pub(crate) async fn sent_note(engine: &Engine, org_id: i64, plan: &SendPlan) -> String {
    let mut note = format!(" It goes out in thread {}.", plan.thread);
    let Ok(c) = engine.db.get().await else { return note };
    if let Ok(Some(view)) = get(&**c, org_id, &plan.peer, &plan.thread).await {
        if view.known && !view.open {
            note.push_str(" The thread is closed: this message reopens it.");
        }
    }
    note
}

// ------------------------------------------------------------ who is listening

/// The org's gate over every thread (contract section 5, the table's last row).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Gate {
    /// outside mail is delivered
    Open,
    /// Org Do not disturb: nothing listens; a turn already running finishes
    Dnd,
    /// a closed mailbox or the kill switch: nothing listens, nothing counts as active
    Shut,
}

#[nolog]
pub(crate) fn gate(settings: &Value, killed: bool) -> Gate {
    if killed || !crate::domain::orginbox::enabled(settings) {
        Gate::Shut
    } else if crate::domain::orginbox::mode(settings) == "dnd" {
        Gate::Dnd
    } else {
        Gate::Open
    }
}

/// Contract section 5 for one thread: `(listening, active_now)` from whether whoever handles it can take a new
/// message (`can_take`) and is in a turn (`in_turn`). Under Org Do not disturb nothing listens, but a turn that
/// is already running finishes ("Inactive · active now"); a closed mailbox or the kill switch says neither.
#[nolog]
pub(crate) fn status_rule(gate: Gate, can_take: bool, in_turn: bool) -> (bool, bool) {
    match gate {
        Gate::Open => (can_take, in_turn),
        Gate::Dnd => (false, in_turn),
        Gate::Shut => (false, false),
    }
}

/// SQL: `reach(id)`, the projects `$2` and every live project that relays one of them, at any depth (`$1` the
/// org). A relay "Q on P" is a `fair_queue` dog owned by project Q that takes P's jobs (`projects/relay.rs`).
const RELAYED: &str = "reach(id) AS (
        SELECT unnest($2::bigint[])
        UNION
        SELECT w.owner_agent_id FROM ot.watchdogs w
          JOIN reach r ON CASE WHEN w.kind = 'fair_queue' THEN (w.memo->>'target_id')::bigint END = r.id
          JOIN ot.agents q ON q.id = w.owner_agent_id AND q.kind = 'project' AND q.state = 'live'
         WHERE w.org_id = $1 AND w.kind = 'fair_queue' AND w.owner_kind = 'project' AND w.state = 'armed')";

/// Whether an agent that can run has an armed `fair_queue` listener on one of these projects, or on a project
/// reached from one of them through relays (plan section 4.5, A8). A relay into a project nobody listens on
/// does not count.
#[logged]
pub(crate) async fn listened(c: &impl GenericClient, org: i64, projects: &[i64]) -> Result<bool> {
    if projects.is_empty() {
        return Ok(false);
    }
    Ok(c
        .query_one(
            &format!(
                "WITH RECURSIVE {RELAYED}
                 SELECT EXISTS (SELECT 1 FROM ot.watchdogs w
                                  JOIN reach r ON CASE WHEN w.kind = 'fair_queue' THEN (w.memo->>'target_id')::bigint END = r.id
                                  JOIN ot.agents a ON a.id = w.owner_agent_id AND a.state = 'live' AND a.kind = 'agent' AND a.halt IS NULL AND a.frozen IS NULL
                                 WHERE w.org_id = $1 AND w.kind = 'fair_queue' AND w.state = 'armed')"
            ),
            &[&org, &projects],
        )
        .await?
        .get(0))
}

/// The agents listening on these projects or on the projects relaying them (armed or paused): the ones a job of
/// a thread bound there goes to, so their turns move its "active now".
#[logged]
async fn listeners(c: &impl GenericClient, org: i64, projects: &[i64]) -> Result<Vec<i64>> {
    let rows = c
        .query(
            &format!(
                "WITH RECURSIVE {RELAYED}
                 SELECT DISTINCT a.id FROM ot.watchdogs w
                   JOIN reach r ON CASE WHEN w.kind = 'fair_queue' THEN (w.memo->>'target_id')::bigint END = r.id
                   JOIN ot.agents a ON a.id = w.owner_agent_id AND a.state = 'live' AND a.kind = 'agent'
                  WHERE w.org_id = $1 AND w.kind = 'fair_queue' AND w.state IN ('armed', 'paused') ORDER BY 1"
            ),
            &[&org, &projects],
        )
        .await?;
    Ok(rows.iter().map(|r| r.get(0)).collect())
}

/// Of these agents (the ones in a turn), who holds a job of a project-bound thread, as `(worker, binding)`: in
/// ACK mode a job that is open, in round-robin one whose copy was delivered in the turn that is still running
/// (plan section 4.9).
///
/// An open ACK job is read from the claim itself, through the index of open claims by claimer
/// (`mail_checkup_page`, migration 0057), so it counts however much mail the worker got since: it used to be
/// looked for among the worker's newest 200 mails and dropped out after enough of them (review 2026-12-04,
/// finding 8). A round-robin job counts only for the turn its copy came in, which is still running: that copy
/// is read by its turn, through the index of outside job copies by recipient and turn (migration 0096), so it
/// counts however much mail came in the same turn (it was looked for among the newest 200 too). Neither read
/// grows with a queue's history.
#[logged]
async fn thread_workers(c: &impl GenericClient, org: i64, turning: &[i64]) -> Result<Vec<(i64, i64)>> {
    let rows = c
        .query(
            "SELECT (j.extra->'claimed'->>'by_id')::bigint, (j.extra->'org_inbox'->>'thread_link')::bigint
               FROM ot.mail j
              WHERE (j.extra->'claimed'->>'by_id')::bigint = ANY($2)
                AND j.state = 'read' AND coalesce((j.extra->'claimed'->>'ack')::boolean, false)
                AND j.extra->'claimed'->>'acked_at' IS NULL
                AND j.org_id = $1 AND j.extra->'org_inbox' ? 'thread_link'
                AND NOT (j.extra ? 'dead_letter') AND coalesce(j.extra->>'revoked', '') <> 'true'
             UNION
             SELECT w.id, (j.extra->'org_inbox'->>'thread_link')::bigint
               FROM unnest($2::bigint[]) AS w(id)
               JOIN ot.turns t ON t.agent_id = w.id AND t.ended_at IS NULL
               JOIN ot.mail c ON c.recipient_agent_id = w.id AND c.turn_id = t.id AND c.extra ? 'hub_thread' AND c.extra ? 'outside_job'
               JOIN ot.mail j ON j.uid = c.extra->>'outside_job' AND j.org_id = $1
              WHERE j.state = 'read' AND (j.extra->'claimed'->>'by_id')::bigint = w.id
                AND j.extra->'org_inbox' ? 'thread_link'
                AND NOT (j.extra ? 'dead_letter') AND coalesce(j.extra->>'revoked', '') <> 'true'
                AND coalesce(j.extra->'claimed'->>'ack', 'false') <> 'true'",
            &[&org, &turning],
        )
        .await?;
    Ok(rows.iter().filter_map(|r| match (r.get::<_, Option<i64>>(0), r.get::<_, Option<i64>>(1)) {
        (Some(worker), Some(link)) => Some((worker, link)),
        _ => None,
    }).collect())
}

/// Of these agents (the ones in a turn), who holds a job made of the org mailbox's own mail: mail of the main
/// conversation or of a thread nobody is bound to, handed to a project that holds the mailbox and, through
/// relays, to the projects behind it (a job keeps where it came from, `extra.org_inbox`, through every relay).
/// The same two custody rules as `thread_workers`: an open ACK job, or a round-robin job whose copy came in the
/// turn that is still running. Jobs of a bound thread are that thread's own and do not count here.
#[logged]
async fn mailbox_workers(c: &impl GenericClient, org: i64, turning: &[i64]) -> Result<Vec<i64>> {
    let rows = c
        .query(
            "SELECT (j.extra->'claimed'->>'by_id')::bigint
               FROM ot.mail j
              WHERE (j.extra->'claimed'->>'by_id')::bigint = ANY($2)
                AND j.state = 'read' AND coalesce((j.extra->'claimed'->>'ack')::boolean, false)
                AND j.extra->'claimed'->>'acked_at' IS NULL
                AND j.org_id = $1 AND j.extra ? 'org_inbox' AND NOT (j.extra->'org_inbox' ? 'thread_link')
                AND NOT (j.extra ? 'dead_letter') AND coalesce(j.extra->>'revoked', '') <> 'true'
             UNION
             SELECT w.id
               FROM unnest($2::bigint[]) AS w(id)
               JOIN ot.turns t ON t.agent_id = w.id AND t.ended_at IS NULL
               JOIN ot.mail c ON c.recipient_agent_id = w.id AND c.turn_id = t.id AND c.extra ? 'outside_job'
               JOIN ot.mail j ON j.uid = c.extra->>'outside_job' AND j.org_id = $1
              WHERE j.state = 'read' AND (j.extra->'claimed'->>'by_id')::bigint = w.id
                AND j.extra ? 'org_inbox' AND NOT (j.extra->'org_inbox' ? 'thread_link')
                AND NOT (j.extra ? 'dead_letter') AND coalesce(j.extra->>'revoked', '') <> 'true'
                AND coalesce(j.extra->'claimed'->>'ack', 'false') <> 'true'",
            &[&org, &turning],
        )
        .await?;
    Ok(rows.iter().filter_map(|r| r.get::<_, Option<i64>>(0)).collect())
}

/// Our side of the org's threads (contract section 5).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct OurSide {
    /// a thread nobody is bound to: it follows the org mailbox
    pub default: (bool, bool),
    /// `(peer, name)` of each thread with a settled binder: its own `(listening, active_now)`
    pub bound: BTreeMap<(String, String), (bool, bool)>,
    /// `(peer, name)` of each thread bound to one or more live agents: `Vec<(agent_id, granted_at)>`
    /// (turn ends at or after each binding's `granted_at` raise that thread's `our_active_at`)
    pub bound_agents: BTreeMap<(String, String), Vec<(i64, DateTime<Utc>)>>,
    /// the agents whose turns move any of it: those in charge of the mailbox, bound agents, and the workers of
    /// bound projects
    pub agents: Vec<i64>,
}

/// Compute our side. `busy`: the agents in a turn now, as the caller knows it (the live runtime for the report to
/// the hubs; `inflight_at` for a read from the database alone). Weak links never count, and a bound agent's own
/// Do not disturb does not either.
#[logged]
pub(crate) async fn our_side(c: &(impl GenericClient + Sync), org: i64, multi: bool, busy: &BTreeSet<i64>) -> Result<OurSide> {
    let o = c.query_one("SELECT settings, killswitch IS NOT NULL FROM ot.orgs WHERE id = $1", &[&org]).await?;
    let g = gate(&o.get::<_, Value>(0), o.get(1));
    // not bound: today's routing would hand a new outside message to an agent that can run; active now while
    // whoever holds the mailbox's mail is in a turn
    let in_charge = crate::domain::orginbox::in_charge(c, org, multi).await?;
    let reach = g == Gate::Open && crate::domain::orginbox::would_reach(c, org, multi).await?;
    // WHO ACTUALLY HOLDS THE MAILBOX'S MAIL (plan section 4.9, "Not bound"): an agent that holds the mailbox, or
    // acts for its holders, in a turn; or a worker in a turn that holds a job made of the mailbox's mail, also
    // one that reached it through a relay. A listener on a holding project that is in a turn over something
    // else does not make the threads "active now", and a relayed worker does (review 2026-12-04: the org's
    // "in charge" set was used, which counts the first and leaves out the second).
    let holders = crate::domain::orginbox::holder_rows(c, org, multi).await?;
    let mut names: Vec<String> = holders.iter().filter(|h| h.1 == "agent").map(|h| h.0.clone()).collect();
    names.extend(crate::domain::orginbox::acting_weak(c, org, multi).await?);
    let held_by_projects: Vec<String> = holders.iter().filter(|h| h.1 == "project").map(|h| h.0.clone()).collect();
    let named = c
        .query("SELECT id, kind FROM ot.agents WHERE org_id = $1 AND state = 'live' AND ((kind = 'agent' AND name = ANY($2)) OR (kind = 'project' AND name = ANY($3)))", &[&org, &names, &held_by_projects])
        .await?;
    let holding_agents: Vec<i64> = named.iter().filter(|r| r.get::<_, String>(1) == "agent").map(|r| r.get(0)).collect();
    let holding_projects: Vec<i64> = named.iter().filter(|r| r.get::<_, String>(1) == "project").map(|r| r.get(0)).collect();
    let turning: Vec<i64> = busy.iter().copied().collect();
    let mut at_work = holding_agents.iter().any(|id| busy.contains(id));
    let mut agents: BTreeSet<i64> = in_charge.into_iter().collect();
    if !holding_projects.is_empty() {
        // the workers behind the holding projects, relays included: their turns move the default
        agents.extend(listeners(c, org, &holding_projects).await?);
    }
    if !turning.is_empty() {
        // (a job stays with its worker after the project stopped holding the mailbox: asked whoever holds it now)
        let workers = mailbox_workers(c, org, &turning).await?;
        at_work |= !workers.is_empty();
        agents.extend(workers);
    }
    let default = status_rule(g, reach, at_work);
    const BINDERS_PAGE: i64 = 2000;
    let mut binders = Vec::new();
    let mut after_id: i64 = 0;
    loop {
        let chunk = c
            .query(
                "SELECT l.id, l.peer, l.name, a.id, a.kind, a.halt IS NULL AND a.frozen IS NULL, l.granted_at
                   FROM ot.hub_thread_links l JOIN ot.agents a ON a.id = l.node_id AND a.state = 'live'
                  WHERE l.org_id = $1 AND l.role = 'primary' AND l.ended_at IS NULL AND NOT l.pending AND l.id > $2
                  ORDER BY l.id LIMIT $3",
                &[&org, &after_id, &BINDERS_PAGE],
            )
            .await?;
        let n = chunk.len();
        if let Some(last) = chunk.last() {
            after_id = last.get::<_, i64>(0);
        }
        binders.extend(chunk);
        if (n as i64) < BINDERS_PAGE {
            break;
        }
    }
    let mut projects: Vec<i64> = binders.iter().filter(|r| r.get::<_, String>(4) == "project").map(|r| r.get::<_, i64>(3)).collect();
    projects.sort_unstable();
    projects.dedup();
    let mut holding: Vec<(i64, i64)> = Vec::new();
    if !projects.is_empty() {
        agents.extend(listeners(c, org, &projects).await?);
        if !turning.is_empty() {
            holding = thread_workers(c, org, &turning).await?;
        }
    }
    let mut heard: BTreeMap<i64, bool> = BTreeMap::new();
    let mut bound = BTreeMap::new();
    let mut seen: BTreeMap<(String, String), (bool, bool)> = BTreeMap::new();
    let mut bound_agents: BTreeMap<(String, String), Vec<(i64, DateTime<Utc>)>> = BTreeMap::new();
    for r in &binders {
        let (link, peer, name): (i64, String, String) = (r.get(0), r.get(1), r.get(2));
        let (node, kind, able, granted_at): (i64, String, bool, DateTime<Utc>) = (r.get(3), r.get(4), r.get(5), r.get(6));
        let (takes, in_turn) = if kind == "project" {
            // listening while an agent that can run listens on it, or on a project its relays reach
            let cached = heard.get(&node).copied();
            let takes = match cached {
                Some(yes) => yes,
                None => {
                    let yes = g == Gate::Open && listened(c, org, &[node]).await?;
                    heard.insert(node, yes);
                    yes
                }
            };
            (takes, holding.iter().any(|h| h.1 == link))
        } else {
            // live, not halted, not frozen; an available mailbox holder does not stand in for it
            agents.insert(node);
            bound_agents.entry((peer.clone(), name.clone())).or_default().push((node, granted_at));
            (able, busy.contains(&node))
        };
        // several binders: listening while ANY can take the mail, active now while ANY is in a turn (as the
        // mailbox's several holders)
        let (was_takes, was_turn) = seen.get(&(peer.clone(), name.clone())).copied().unwrap_or((false, false));
        let (takes, in_turn) = (takes || was_takes, in_turn || was_turn);
        seen.insert((peer.clone(), name.clone()), (takes, in_turn));
        bound.insert((peer, name), status_rule(g, takes, in_turn));
    }
    agents.extend(holding.iter().map(|h| h.0));
    Ok(OurSide { default, bound, bound_agents, agents: agents.into_iter().collect() })
}

/// The most thread entries one `thread_active` report carries (the hub's own cap).
pub(crate) const MAX_OVERRIDES: usize = 2000;

/// Key for per-thread presence tracking on a single hub: `(with, thread, hub_ref)`.
/// Carrying `hub_ref` ensures a thread deleted and recreated under the same name is treated as a fresh generation.
pub type ThreadKey = (String, String, Option<String>);

/// One open thread's activity entry for a single `client_kinds` hub.
#[derive(Clone, Debug, PartialEq)]
pub struct ActiveThread {
    pub hub: String,
    pub with: String,
    pub thread: String,
    pub hub_ref: Option<String>,
    pub active: bool,
    pub active_at: Option<DateTime<Utc>>,
}

/// What an org tracks locally and reports to `client_kinds` hubs (`POST /api/presence {thread_active}`).
#[derive(Clone, Debug, PartialEq)]
pub struct Report {
    /// Open threads on each hub that are active now or have a recorded last-seen time (`our_active_at`),
    /// carrying that hub's originating `hub_ref` for `thread_ref` on the wire.
    pub active_threads: Vec<ActiveThread>,
    /// `(peer, name)` of every open thread: the local listening flag (canvas dimming + local `thread.listening.changed`)
    pub listening: BTreeMap<(String, String), bool>,
    /// `(peer, name)` of every open thread that is active right now (used on the next pass to notice turn ends)
    pub active_now: BTreeSet<(String, String)>,
    /// the agents whose turns move it: they kick the network pass, as the agents in charge of the mailbox do
    pub agents: Vec<i64>,
}

/// One entry carried in a `ThreadActivePage`, kept structured so HTTP 422 isolation can
/// bisect a refused batch without mutating `thread_acked` or dropping live threads.
#[derive(Clone, Debug, PartialEq)]
pub struct PageEntry {
    pub with: String,
    pub thread: String,
    pub hub_ref: Option<String>,
    pub active: bool,
    pub active_at: Option<DateTime<Utc>>,
}

impl PageEntry {
    #[nolog]
    pub fn key(&self) -> ThreadKey {
        (self.with.clone(), self.thread.clone(), self.hub_ref.clone())
    }
}

/// Serialize a slice of [`PageEntry`] into the wire `thread_active` object.
#[nolog]
pub fn thread_active_payload(entries: &[PageEntry]) -> Value {
    let mut by_peer = serde_json::Map::new();
    for e in entries {
        let mut obj = json!({ "active": e.active });
        if let Some(r) = e.hub_ref.as_deref().filter(|r| !r.is_empty()) {
            obj["thread_ref"] = json!(r);
        }
        if let Some(at) = e.active_at {
            obj["active_at"] = json!(crate::util::iso(at));
        }
        let of_peer = by_peer.entry(e.with.clone()).or_insert_with(|| json!({}));
        of_peer[&e.thread] = obj;
    }
    Value::Object(by_peer)
}

/// One bounded `POST /api/presence {thread_active}` page for a `client_kinds` hub (at most `MAX_OVERRIDES`
/// entries). Every live (`active: true`) thread is emitted first so the hub's replacement semantics for live
/// activity never drop an active thread; remaining slots carry unacknowledged `our_active_at` timestamps
/// newest-first so durable hub timestamps drain in bounded pages without ever losing live state.
#[derive(Clone, Debug, PartialEq)]
pub struct ThreadActivePage {
    pub payload: Value,
    /// Structured entries in this page (live entries first, then inactive timestamps).
    pub entries: Vec<PageEntry>,
    /// `(with, thread, hub_ref)` entries currently `active: true` in this page.
    pub live: BTreeSet<ThreadKey>,
    /// `(with, thread, hub_ref) -> active_at` timestamps carried in this page, recorded as acknowledged on 2xx.
    pub sent_times: Vec<(ThreadKey, DateTime<Utc>)>,
    /// Number of entries in this page carrying a timestamp strictly newer than `acked`.
    pub unacked_count: usize,
    /// True when more unacknowledged `our_active_at` timestamps remain for a subsequent page.
    pub has_more: bool,
}

impl Report {
    /// Build one `thread_active` page for `hub`, keeping every live (`active: true`) thread first and filling
    /// remaining slots (up to `MAX_OVERRIDES`) with inactive threads whose `our_active_at` is strictly newer
    /// than `acked`, ordered newest first. Emits `thread_ref` whenever `hub_ref` is known.
    #[nolog]
    pub fn active_page_for_hub(&self, hub: &str, acked: &BTreeMap<ThreadKey, DateTime<Utc>>) -> ThreadActivePage {
        self.active_page_for_hub_excluding(hub, acked, &BTreeSet::new())
    }

    /// Like [`active_page_for_hub`], skipping individual entries currently quarantined in `refused`.
    #[nolog]
    pub fn active_page_for_hub_excluding(
        &self,
        hub: &str,
        acked: &BTreeMap<ThreadKey, DateTime<Utc>>,
        refused: &BTreeSet<ThreadKey>,
    ) -> ThreadActivePage {
        let mut live_entries: Vec<(&str, &str, Option<&str>, Option<DateTime<Utc>>)> = Vec::new();
        let mut unacked_inactive: Vec<(&str, &str, Option<&str>, DateTime<Utc>)> = Vec::new();
        for item in &self.active_threads {
            if item.hub != hub {
                continue;
            }
            let href = item.hub_ref.as_deref().filter(|r| !r.is_empty());
            let key = (item.with.clone(), item.thread.clone(), href.map(str::to_string));
            if refused.contains(&key) {
                continue;
            }
            if item.active {
                live_entries.push((item.with.as_str(), item.thread.as_str(), href, item.active_at));
            } else if let Some(at) = item.active_at {
                if acked.get(&key).is_none_or(|prev| at > *prev) {
                    unacked_inactive.push((item.with.as_str(), item.thread.as_str(), href, at));
                }
            }
        }
        live_entries.sort_unstable_by(|a, b| (a.0, a.1, a.2).cmp(&(b.0, b.1, b.2)));
        unacked_inactive.sort_unstable_by(|a, b| b.3.cmp(&a.3).then_with(|| (a.0, a.1, a.2).cmp(&(b.0, b.1, b.2))));

        let mut entries = Vec::new();
        let mut live = BTreeSet::new();
        let mut sent_times = Vec::new();
        let mut unacked_count = 0usize;

        for (with, name, href, active_at) in live_entries.iter().take(MAX_OVERRIDES) {
            let key: ThreadKey = ((*with).to_string(), (*name).to_string(), href.map(str::to_string));
            live.insert(key.clone());
            if let Some(at) = *active_at {
                if acked.get(&key).is_none_or(|prev| at > *prev) {
                    unacked_count += 1;
                }
                sent_times.push((key, at));
            }
            entries.push(PageEntry {
                with: (*with).to_string(),
                thread: (*name).to_string(),
                hub_ref: href.map(str::to_string),
                active: true,
                active_at: *active_at,
            });
        }

        let cap_for_inactive = MAX_OVERRIDES.saturating_sub(live.len());
        for (with, name, href, at) in unacked_inactive.iter().take(cap_for_inactive) {
            let key: ThreadKey = ((*with).to_string(), (*name).to_string(), href.map(str::to_string));
            entries.push(PageEntry {
                with: (*with).to_string(),
                thread: (*name).to_string(),
                hub_ref: href.map(str::to_string),
                active: false,
                active_at: Some(*at),
            });
            sent_times.push((key, *at));
            unacked_count += 1;
        }
        let has_more = cap_for_inactive > 0 && unacked_inactive.len() > cap_for_inactive;
        let payload = thread_active_payload(&entries);
        ThreadActivePage { payload, entries, live, sent_times, unacked_count, has_more }
    }

    /// The `thread_active` object of the presence post to one `client_kinds` hub:
    /// `{ "<with>": { "<thread>": { "active": bool, "active_at"?: RFC3339, "thread_ref"?: "<id>" } } }`.
    #[nolog]
    pub fn active_for_hub(&self, hub: &str) -> Value {
        self.active_page_for_hub(hub, &BTreeMap::new()).payload
    }
}

/// Persist the real turn completion time (`ended_at`) into `ot.hub_threads.our_active_at` for every open thread
/// that `agent_id` was qualified to handle during `turn_id`:
/// 1. Direct agent binders (`role = 'primary'`, settled, `granted_at <= ended_at`).
/// 2. Bound-project workers (ACK job still open or acked during this turn, or round-robin job copy delivered in `turn_id`).
/// 3. Unbound open threads when `agent_id` is a live mailbox holder/acting weak link or worked a mailbox-project job in `turn_id`.
/// Returns `true` if any `ot.hub_threads.our_active_at` moved forward.
#[logged]
pub async fn record_turn_end(
    c: &(impl GenericClient + Sync),
    org_id: i64,
    agent_id: i64,
    turn_id: i64,
    started_at: DateTime<Utc>,
    ended_at: DateTime<Utc>,
    multi: bool,
) -> Result<bool> {
    let Some(o) = c.query_opt("SELECT settings, killswitch IS NOT NULL FROM ot.orgs WHERE id = $1", &[&org_id]).await? else {
        return Ok(false);
    };
    if matches!(gate(&o.get::<_, Value>(0), o.get(1)), Gate::Shut) {
        return Ok(false);
    }
    let mut moved = 0u64;
    // 1. Direct agent binders
    moved += c
        .execute(
            "UPDATE ot.hub_threads t
                SET our_active_at = $3
               FROM ot.hub_thread_links l
              WHERE t.org_id = $1 AND t.open
                AND l.org_id = $1 AND l.peer = t.peer AND l.name = t.name
                AND l.node_id = $2 AND l.role = 'primary' AND l.ended_at IS NULL AND NOT l.pending
                AND l.granted_at <= $3
                AND (t.our_active_at IS NULL OR t.our_active_at < $3)",
            &[&org_id, &agent_id, &ended_at],
        )
        .await?;
    // 2. Bound-project workers (open ACK, ACKed during this turn, or round-robin delivered in this turn)
    moved += c
        .execute(
            "UPDATE ot.hub_threads t
                SET our_active_at = $5
               FROM ot.hub_thread_links l
              WHERE t.org_id = $1 AND t.open
                AND l.org_id = $1 AND l.peer = t.peer AND l.name = t.name
                AND l.role = 'primary' AND l.ended_at IS NULL AND NOT l.pending
                AND l.id IN (
                  SELECT (j.extra->'org_inbox'->>'thread_link')::bigint
                    FROM ot.mail j
                   WHERE j.org_id = $1
                     AND (j.extra->'claimed'->>'by_id')::bigint = $2
                     AND j.state = 'read'
                     AND coalesce((j.extra->'claimed'->>'ack')::boolean, false)
                     AND (j.extra->'claimed'->>'acked_at' IS NULL
                          OR (j.extra->'claimed'->>'acked_at')::timestamptz >= $4)
                     AND j.extra->'org_inbox' ? 'thread_link'
                     AND NOT (j.extra ? 'dead_letter') AND coalesce(j.extra->>'revoked', '') <> 'true'
                  UNION
                  SELECT (j.extra->'org_inbox'->>'thread_link')::bigint
                    FROM ot.mail c
                    JOIN ot.mail j ON j.uid = c.extra->>'outside_job' AND j.org_id = $1
                   WHERE c.recipient_agent_id = $2 AND c.turn_id = $3
                     AND c.extra ? 'hub_thread' AND c.extra ? 'outside_job'
                     AND j.state = 'read' AND (j.extra->'claimed'->>'by_id')::bigint = $2
                     AND j.extra->'org_inbox' ? 'thread_link'
                     AND NOT (j.extra ? 'dead_letter') AND coalesce(j.extra->>'revoked', '') <> 'true'
                     AND coalesce(j.extra->'claimed'->>'ack', 'false') <> 'true'
                )
                AND (t.our_active_at IS NULL OR t.our_active_at < $5)",
            &[&org_id, &agent_id, &turn_id, &started_at, &ended_at],
        )
        .await?;
    // 3. Unbound open threads: mailbox holding agent/acting weak link, or mailbox-project worker in this turn
    let holders = crate::domain::orginbox::holder_rows(c, org_id, multi).await?;
    let mut holder_names: Vec<String> = holders.iter().filter(|h| h.1 == "agent").map(|h| h.0.clone()).collect();
    holder_names.extend(crate::domain::orginbox::acting_weak(c, org_id, multi).await?);
    let is_mailbox_holder = !holder_names.is_empty()
        && c.query_opt(
            "SELECT 1 FROM ot.agents WHERE id = $1 AND org_id = $2 AND state = 'live' AND kind = 'agent' AND name = ANY($3)",
            &[&agent_id, &org_id, &holder_names],
        )
        .await?
        .is_some();
    let is_mailbox_worker = !is_mailbox_holder
        && c.query_opt(
            "SELECT 1 FROM ot.mail j
              WHERE j.org_id = $1
                AND (j.extra->'claimed'->>'by_id')::bigint = $2
                AND j.state = 'read'
                AND coalesce((j.extra->'claimed'->>'ack')::boolean, false)
                AND (j.extra->'claimed'->>'acked_at' IS NULL
                     OR (j.extra->'claimed'->>'acked_at')::timestamptz >= $4)
                AND j.extra ? 'org_inbox' AND NOT (j.extra->'org_inbox' ? 'thread_link')
                AND NOT (j.extra ? 'dead_letter') AND coalesce(j.extra->>'revoked', '') <> 'true'
             UNION ALL
             SELECT 1 FROM ot.mail c
               JOIN ot.mail j ON j.uid = c.extra->>'outside_job' AND j.org_id = $1
              WHERE c.recipient_agent_id = $2 AND c.turn_id = $3
                AND c.extra ? 'outside_job'
                AND j.state = 'read' AND (j.extra->'claimed'->>'by_id')::bigint = $2
                AND j.extra ? 'org_inbox' AND NOT (j.extra->'org_inbox' ? 'thread_link')
                AND NOT (j.extra ? 'dead_letter') AND coalesce(j.extra->>'revoked', '') <> 'true'
                AND coalesce(j.extra->'claimed'->>'ack', 'false') <> 'true'
             LIMIT 1",
            &[&org_id, &agent_id, &turn_id, &started_at],
        )
        .await?
        .is_some();
    if is_mailbox_holder || is_mailbox_worker {
        moved += c
            .execute(
                "UPDATE ot.hub_threads t
                    SET our_active_at = $2
                  WHERE t.org_id = $1 AND t.open
                    AND NOT EXISTS (
                      SELECT 1 FROM ot.hub_thread_links l
                       WHERE l.org_id = t.org_id AND l.peer = t.peer AND l.name = t.name
                         AND l.role = 'primary' AND l.ended_at IS NULL AND NOT l.pending
                    )
                    AND (t.our_active_at IS NULL OR t.our_active_at < $2)",
                &[&org_id, &ended_at],
            )
            .await?;
    }
    Ok(moved > 0)
}

/// The report of one org, from the live runtime (who is in a turn) and its effective settings.
/// Reads persisted `ot.hub_threads.our_active_at` (written atomically with turn completion by
/// `record_turn_end`, and by `thread_sent`) and idempotently catches up completed non-recovery
/// turns of direct binders, bound-project workers (ACK and round-robin), and mailbox holders/workers
/// without ever fabricating `Utc::now()` on reconnect.
#[cfg(test)]
#[logged]
pub async fn status_report(engine: &Engine, org_id: i64) -> Result<Report> {
    status_report_with(engine, org_id, true).await
}

/// SQL: the end of the last turn in which a worker handled a job of each thread link in `$2` (NULL: of the org
/// mailbox's own mail, when `$3`). `$1` the org. In a job claimed with ACK that is a turn that ran while it was open;
/// round-robin, the turn its copy came in.
///
/// It must stay cheap in an org of any age (it held up every message, 2026-12-22): only the projects' own mail is
/// read, by recipient (`OFFSET 0` keeps the planner from turning that into a read of all of `ot.mail`), and a worker's
/// turns only back to the first that counts.
const WORKED: &str = "WITH jobs AS MATERIALIZED (
      SELECT j.uid, (j.extra->'claimed'->>'by_id')::bigint AS worker, (j.extra->'org_inbox'->>'thread_link')::bigint AS link,
             coalesce(j.extra->'claimed'->>'ack', 'false') = 'true' AS ack,
             (j.extra->'claimed'->>'acked_at')::timestamptz AS acked, (j.extra->'claimed'->>'at')::timestamptz AS taken
        FROM ot.agents p
       CROSS JOIN LATERAL (
               SELECT m.uid, m.extra FROM ot.mail m
                WHERE m.recipient_agent_id = p.id AND m.recipient_kind = 'agent' AND m.org_id = $1 AND m.state = 'read'
                  AND m.extra ? 'org_inbox' AND (m.extra->'claimed'->>'by_id') ~ '^[0-9]+$'
                  AND NOT (m.extra ? 'dead_letter') AND coalesce(m.extra->>'revoked', '') <> 'true'
                  AND CASE WHEN m.extra->'org_inbox' ? 'thread_link' THEN (m.extra->'org_inbox'->>'thread_link')::bigint = ANY($2::bigint[]) ELSE $3::boolean END
               OFFSET 0) j
       WHERE p.org_id = $1 AND p.kind = 'project'),
    asked AS (SELECT link, worker, max(coalesce(acked, 'infinity')) AS until FROM jobs WHERE ack GROUP BY link, worker)
    SELECT x.link, max(x.ended_at) FROM (
      SELECT a.link, t.ended_at
        FROM asked a
        LEFT JOIN ot.hub_thread_links l ON l.id = a.link
       CROSS JOIN LATERAL (
               SELECT tu.ended_at FROM ot.turns tu
                WHERE tu.agent_id = a.worker AND tu.ended_at IS NOT NULL
                  AND NOT (tu.killed AND tu.error IS NOT DISTINCT FROM 'the engine stopped during this turn')
                  AND tu.started_at <= a.until AND (l.id IS NULL OR tu.ended_at >= l.granted_at)
                  AND EXISTS (SELECT 1 FROM jobs j
                               WHERE j.ack AND j.worker = a.worker AND j.link IS NOT DISTINCT FROM a.link
                                 AND (j.acked IS NULL OR j.acked >= tu.started_at) AND (j.taken IS NULL OR tu.ended_at >= j.taken))
                ORDER BY tu.id DESC LIMIT 1) t
      UNION ALL
      SELECT j.link, tu.ended_at
        FROM (SELECT DISTINCT worker FROM jobs WHERE NOT ack) w
       CROSS JOIN LATERAL (
               SELECT m.turn_id, m.extra->>'outside_job' AS job, m.extra ? 'hub_thread' AS threaded FROM ot.mail m
                WHERE m.recipient_agent_id = w.worker AND m.turn_id IS NOT NULL AND m.extra ? 'outside_job'
               OFFSET 0) c
        JOIN jobs j ON j.uid = c.job AND j.worker = w.worker AND NOT j.ack AND (j.link IS NULL OR c.threaded)
        JOIN ot.turns tu ON tu.id = c.turn_id AND tu.agent_id = w.worker AND tu.ended_at IS NOT NULL
                        AND NOT (tu.killed AND tu.error IS NOT DISTINCT FROM 'the engine stopped during this turn')
        LEFT JOIN ot.hub_thread_links l ON l.id = j.link
       WHERE l.id IS NULL OR tu.ended_at >= l.granted_at) x
     GROUP BY x.link";

/// `status_report`; `look`: also for workers' turn ends that `record_turn_end` missed (`WORKED`).
#[logged]
pub async fn status_report_with(engine: &Engine, org_id: i64, look: bool) -> Result<Report> {
    let c = engine.db.get().await?;
    let org_row = c.query_one("SELECT settings, killswitch IS NOT NULL FROM ot.orgs WHERE id = $1", &[&org_id]).await?;
    let raw: Value = org_row.get(0);
    let killswitch: bool = org_row.get(1);
    let gate_open = !matches!(gate(&raw, killswitch), Gate::Shut);
    let multi = crate::feed::groups::effective_settings(&raw, &engine.settings.defaults())["org_inbox_multi_holder"].as_bool().unwrap_or(false);
    // mid-turn as the chart shows it, not a turn row an engine stop may have left open (`net::presence::running`)
    let busy: BTreeSet<i64> = {
        let map = engine.agents.map.pin();
        map.iter()
            .filter(|(_, h)| h.org_id == org_id && h.view.load().get("busy").and_then(Value::as_bool).unwrap_or(false))
            .map(|(id, _)| *id)
            .collect()
    };
    let ours = our_side(&**c, org_id, multi, &busy).await?;
    let rows = c
        .query(
            "SELECT hub, peer, name, hub_ref, our_active_at, created_at FROM ot.hub_threads WHERE org_id = $1 AND open ORDER BY peer, name, hub",
            &[&org_id],
        )
        .await?;
    // 1. Direct binders' last finished non-recovery turn end
    let mut agent_ids: Vec<i64> = ours.bound_agents.values().flat_map(|v| v.iter().map(|(id, _)| *id)).collect();
    agent_ids.sort_unstable();
    agent_ids.dedup();
    let ends: BTreeMap<i64, DateTime<Utc>> = if agent_ids.is_empty() || !gate_open {
        BTreeMap::new()
    } else {
        crate::domain::orginbox::last_turn_ends(&**c, &agent_ids)
            .await?
            .into_iter()
            .filter_map(|(id, end)| end.map(|t| (id, t)))
            .collect()
    };
    // 2. Bound-project workers' completed non-recovery turns (ACK + round-robin)
    let mut worker_ends: BTreeMap<(String, String), DateTime<Utc>> = BTreeMap::new();
    // 3. Unbound open threads: mailbox holders / acting weak links and mailbox-project workers
    let mut mailbox_end: Option<DateTime<Utc>> = None;
    if gate_open && !rows.is_empty() {
        let has_unbound = rows.iter().any(|r| !ours.bound.contains_key(&(r.get::<_, String>(1), r.get::<_, String>(2))));
        if has_unbound {
            let holders = crate::domain::orginbox::holder_rows(&**c, org_id, multi).await?;
            let mut holder_names: Vec<String> = holders.iter().filter(|h| h.1 == "agent").map(|h| h.0.clone()).collect();
            holder_names.extend(crate::domain::orginbox::acting_weak(&**c, org_id, multi).await?);
            if !holder_names.is_empty() {
                let hids: Vec<i64> = c
                    .query(
                        "SELECT id FROM ot.agents WHERE org_id = $1 AND state = 'live' AND kind = 'agent' AND name = ANY($2)",
                        &[&org_id, &holder_names],
                    )
                    .await?
                    .iter()
                    .map(|r| r.get(0))
                    .collect();
                if !hids.is_empty() {
                    for (_, end) in crate::domain::orginbox::last_turn_ends(&**c, &hids).await? {
                        if let Some(at) = end {
                            mailbox_end = Some(mailbox_end.map_or(at, |cur| cur.max(at)));
                        }
                    }
                }
            }
        }
        if look {
            let links: BTreeMap<i64, (String, String)> = c
                .query(
                    "SELECT l.id, l.peer, l.name FROM ot.hub_thread_links l JOIN ot.agents a ON a.id = l.node_id AND a.kind = 'project'
                      WHERE l.org_id = $1 AND l.role = 'primary' AND l.ended_at IS NULL AND NOT l.pending",
                    &[&org_id],
                )
                .await?
                .iter()
                .map(|r| (r.get(0), (r.get(1), r.get(2))))
                .collect();
            if has_unbound || !links.is_empty() {
                let ids: Vec<i64> = links.keys().copied().collect();
                for r in c.query(WORKED, &[&org_id, &ids, &has_unbound]).await? {
                    let at: DateTime<Utc> = r.get(1);
                    match r.get::<_, Option<i64>>(0) {
                        Some(link) => {
                            if let Some(key) = links.get(&link) {
                                worker_ends.entry(key.clone()).and_modify(|t| *t = at.max(*t)).or_insert(at);
                            }
                        }
                        None => mailbox_end = Some(mailbox_end.map_or(at, |cur| cur.max(at))),
                    }
                }
            }
        }
    }
    // Collect per-thread stored max `our_active_at` and earliest `created_at` across hubs
    let mut stored_at: BTreeMap<(String, String), Option<DateTime<Utc>>> = BTreeMap::new();
    let mut earliest_created: BTreeMap<(String, String), Option<DateTime<Utc>>> = BTreeMap::new();
    for r in &rows {
        let key: (String, String) = (r.get(1), r.get(2));
        let at: Option<DateTime<Utc>> = r.get(4);
        let created: Option<DateTime<Utc>> = r.get(5);
        let slot = stored_at.entry(key.clone()).or_insert(None);
        if at.is_some() && at > *slot {
            *slot = at;
        }
        let cslot = earliest_created.entry(key).or_insert(None);
        if let Some(c_at) = created {
            if cslot.is_none_or(|cur| c_at < cur) {
                *cslot = Some(c_at);
            }
        }
    }
    let mut listening = BTreeMap::new();
    let mut active_now = BTreeSet::new();
    let mut effective_at: BTreeMap<(String, String), Option<DateTime<Utc>>> = BTreeMap::new();
    for (key, stored) in &stored_at {
        let (listens, active) = ours.bound.get(key).copied().unwrap_or(ours.default);
        listening.insert(key.clone(), listens);
        if active {
            active_now.insert(key.clone());
        }
        let mut cand: Option<DateTime<Utc>> = None;
        if let Some(binders) = ours.bound_agents.get(key) {
            for (aid, granted_at) in binders {
                if let Some(&ended) = ends.get(aid) {
                    if ended >= *granted_at {
                        cand = Some(cand.map_or(ended, |t| t.max(ended)));
                    }
                }
            }
        }
        if let Some(&w_end) = worker_ends.get(key) {
            cand = Some(cand.map_or(w_end, |t| t.max(w_end)));
        }
        if !ours.bound.contains_key(key) {
            if let Some(m_end) = mailbox_end {
                if earliest_created.get(key).copied().flatten().is_none_or(|c_at| m_end >= c_at) {
                    cand = Some(cand.map_or(m_end, |t| t.max(m_end)));
                }
            }
        }
        let best = match (stored, cand) {
            (Some(s), Some(n)) if n > *s => {
                c.execute(
                    "UPDATE ot.hub_threads SET our_active_at = $4
                      WHERE org_id = $1 AND peer = $2 AND name = $3
                        AND (our_active_at IS NULL OR our_active_at < $4)",
                    &[&org_id, &key.0, &key.1, &n],
                )
                .await?;
                Some(n)
            }
            (None, Some(n)) => {
                c.execute(
                    "UPDATE ot.hub_threads SET our_active_at = $4
                      WHERE org_id = $1 AND peer = $2 AND name = $3
                        AND (our_active_at IS NULL OR our_active_at < $4)",
                    &[&org_id, &key.0, &key.1, &n],
                )
                .await?;
                Some(n)
            }
            (s, _) => *s,
        };
        effective_at.insert(key.clone(), best);
    }
    let mut active_threads = Vec::new();
    for r in &rows {
        let (hub, peer, name, hub_ref): (String, String, String, String) = (r.get(0), r.get(1), r.get(2), r.get(3));
        let key = (peer.clone(), name.clone());
        let is_active = active_now.contains(&key);
        let at = effective_at.get(&key).copied().flatten();
        if is_active || at.is_some() {
            active_threads.push(ActiveThread {
                hub,
                with: peer.trim_start_matches("@net:").to_string(),
                thread: name,
                hub_ref: (!hub_ref.is_empty()).then_some(hub_ref),
                active: is_active,
                active_at: at,
            });
        }
    }
    Ok(Report { active_threads, listening, active_now, agents: ours.agents })
}

// ------------------------------------------------------------ notices

/// One passive notice from the engine to each live agent that holds the primary org mailbox link (every bind,
/// move, unbind and weak-link change is told to them, naming who did it; plan section 4.3). Returns the agents,
/// for the caller's `Change::Mailbox` after its commit. A notice wakes nobody. `ev`: the typed event the desktop
/// draws the note as (`hub_thread_ops::link_ev`), when the change has one.
#[logged]
pub async fn tell_holders(tx: &tokio_postgres::Transaction<'_>, org_id: i64, text: &str, ev: Option<&Value>) -> Result<Vec<i64>> {
    let holders = tx
        .query(
            "SELECT a.id, a.name FROM ot.audiences au JOIN ot.agents a ON a.org_id = au.org_id AND a.name = au.grantee
              WHERE au.org_id = $1 AND au.grantor = '@extern' AND au.revoked_at IS NULL AND NOT au.paused AND a.state = 'live' AND a.kind = 'agent'
              GROUP BY a.id, a.name ORDER BY a.id LIMIT 10000",
            &[&org_id],
        )
        .await?;
    let mut told = Vec::with_capacity(holders.len());
    for h in &holders {
        let (id, name): (i64, String) = (h.get(0), h.get(1));
        tx.execute(
            "INSERT INTO ot.mail (uid, org_id, sender, recipient_kind, recipient_agent_id, recipient_name, kind, notice, body, ev, state)
             VALUES ($1, $2, '@system', 'agent', $3, $4, 'system', true, $5, $6, 'pending')",
            &[&uid("m"), &org_id, &id, &name, &text, &crate::util::pg_json_option(&ev.cloned()).as_ref()],
        )
        .await?;
        told.push(id);
    }
    Ok(told)
}

#[cfg(test)]
#[path = "hub_threads_tests.rs"]
mod tests;
