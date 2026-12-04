//! Hub threads on the wire (Mail hub 2.7.0 feature `threads`, schema 19; USER 2026-12-03 15:57Z, plan approved
//! 19:41Z m3bdf028e3871; docket implement-threads-mail-hub-2-7-0-hubchat-1-6-0-o; the engine's contract is
//! docs/rust-engine/hub-threads.md, the hub's is its docs/v2-additions.md, "Threads"). A thread is a named side
//! conversation between this org and one hub contact. `domain/hub_threads.rs` keeps the catalog and the rules;
//! this file speaks to the hubs:
//!
//! - **Asking**: the poll (the HTTP long poll and the stream's poll frame) carries `{"threads": {"<our address>":
//!   "<cursor>"}}` for the members whose hub lists `threads`, and nothing new otherwise: a hub without the feature
//!   sees exactly the requests it always saw. A poll that asked names each message's thread (`thread`) and
//!   carries thread news and the other side's `thread_status`; the cursor is kept with the news it follows.
//! - **A poll is never sent plain to a hub that may have threads**: a thread message polled without asking
//!   arrives without its `thread` and would be filed in the main conversation, to the mailbox holders. So the
//!   first polls of a connection wait for the hub's features (`Ask::Later`), and a hub that refuses a poll for
//!   one member's address (HTTP 422: it does not know that member) is asked for the others (`Asker`).
//! - **Calls**: `create` and `set_state`; the hub's answer is stored before they return.
//! - **Sending**: a queued row in a thread goes to `POST /api/threads/send` through a hub that holds the thread
//!   (`hub_for`), never to the plain send: a hub without the route (404) or without the thread (422
//!   `unknown_thread`) ends the row as failed (`refused`).
//!
//! Which node handles a thread never rides the wire: a hub is told a thread's name and nothing else.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use chrono::{DateTime, Utc};
use serde_json::{json, Value};

use super::presence;
use super::{connected, kick, pick_hub, request, request_error, set_registered, Part, HTTP};
use crate::changes::{self, Change};
use crate::domain::hub_threads::{self, Heard, News, Report};
use crate::engine::Engine;

/// One thread as a hub describes it to this org (the hub's thread object; `with` is the other address).
#[derive(Clone, Debug, PartialEq)]
pub struct HubThread {
    /// the hub's id of this thread: a thread made later under the same name has another
    pub id: String,
    pub with: String,
    pub thread: String,
    pub open: bool,
    pub rev: i64,
    pub created_by: Option<String>,
    pub created_at: Option<DateTime<Utc>>,
    pub state_by: Option<String>,
    pub state_at: Option<DateTime<Utc>>,
}

/// What a create came to: the hub made the thread, or one of that name was there (it is never taken over).
#[derive(Clone, Debug, PartialEq)]
pub enum Created {
    Made(HubThread),
    Exists(HubThread),
    /// the hub did not answer clearly: the thread may or may not exist there (the words say what happened)
    Unknown(String),
}

/// What the client keeps in memory about threads; the catalog itself is `ot.hub_threads`.
#[derive(Default)]
pub(crate) struct State {
    /// connections that went down ((org id, hub id)): what the other side reported there is no longer known
    lost: papaya::HashSet<(i64, String)>,
    /// connections whose status map was heard since they came up: the first word is no news
    heard: papaya::HashSet<(i64, String)>,
    /// the engine's first pass cleared what a former run had heard
    started: AtomicBool,
    /// org id → what it last reported of its threads: a change redraws the desktop's list and says
    /// `thread.listening.changed`
    reported: papaya::HashMap<i64, Arc<Report>>,
}

impl State {
    /// The org's connection to this hub went down.
    #[nolog]
    pub(super) fn forget(&self, org_id: i64, hub_id: &str) {
        self.heard.pin().remove(&(org_id, hub_id.to_string()));
        self.lost.pin().insert((org_id, hub_id.to_string()));
    }
}

/// One thread object of a hub's answer; None when it is not one. A malformed name or address never enters the
/// catalog.
#[nolog]
pub(crate) fn parse(v: &Value) -> Option<HubThread> {
    let id = v["id"].as_str().filter(|i| !i.is_empty() && i.len() <= 200)?;
    let with = v["with"].as_str().filter(|a| hub_threads::valid_address(a))?;
    let thread = v["thread"].as_str().filter(|n| hub_threads::valid_name(n))?;
    let open = match v["state"].as_str()? {
        "open" => true,
        "closed" => false,
        _ => return None,
    };
    let time = |k: &str| v[k].as_str().and_then(crate::util::parse_ts);
    let who = |k: &str| v[k].as_str().filter(|a| hub_threads::valid_address(a)).map(str::to_string);
    Some(HubThread {
        id: id.to_string(),
        with: with.to_string(),
        thread: thread.to_string(),
        open,
        rev: v["rev"].as_i64().unwrap_or(0),
        created_by: who("created_by"),
        created_at: time("created_at"),
        state_by: who("state_by"),
        state_at: time("state_at"),
    })
}

/// One entry of thread news: a thread as it is now, or `{id, with, thread, gone: true}`.
#[nolog]
pub(crate) fn change(v: &Value) -> Option<News> {
    if v["gone"] == true {
        let id = v["id"].as_str().filter(|i| !i.is_empty() && i.len() <= 200)?;
        let with = v["with"].as_str().filter(|a| hub_threads::valid_address(a))?;
        let thread = v["thread"].as_str().filter(|n| hub_threads::valid_name(n))?;
        return Some(News::Gone { id: id.to_string(), with: with.to_string(), thread: thread.to_string() });
    }
    parse(v).map(News::Is)
}

/// A hub's thread-news cursor: digits (the hub takes at most 18), or empty for the beginning.
#[nolog]
pub(crate) fn valid_cursor(cursor: &str) -> bool {
    cursor.len() <= 18 && cursor.bytes().all(|b| b.is_ascii_digit())
}

/// The other side's word on the org's open threads on one hub (`thread_status[<our address>]` of a poll
/// answer): `(peer, thread)` → `(listening, active_now)`. Anything malformed is left out.
#[nolog]
pub(crate) fn status_map(v: &Value) -> BTreeMap<(String, String), (bool, bool)> {
    let mut out = BTreeMap::new();
    for (with, threads) in v.as_object().into_iter().flatten() {
        if !hub_threads::valid_address(with) {
            continue;
        }
        for (name, s) in threads.as_object().into_iter().flatten() {
            let Some(listening) = s["listening"].as_bool() else { continue };
            if hub_threads::valid_name(name) {
                out.insert((format!("@net:{with}"), name.clone()), (listening, s["active_now"].as_bool().unwrap_or(false)));
            }
        }
    }
    out
}

// ------------------------------------------------------------ asking

/// How many polls wait for a hub's features before it counts as a hub without threads.
const UNKNOWN_TRIES: u32 = 3;

/// What one poller knows about asking its hub for thread news.
#[derive(Default)]
pub(super) struct Asker {
    /// members the hub refused a thread poll for (it does not know their address): this poller asks for the
    /// others. A member that registers again changes the poller's members, and with that starts a new poller.
    refused: HashSet<i64>,
    /// members asked for one at a time, after a poll that named several was refused whole
    probe: Vec<i64>,
    /// polls put off because the hub's features could not be read
    unknown: u32,
    /// a poll answer of this hub named a version that has threads (`version_has_threads`): it is asked for
    /// thread news whatever its `/healthz` says or fails to say
    has_threads: bool,
}

/// Does a hub of this version (a poll answer's `version`) have threads (Mail hub 2.7.0)? None, or words that
/// are no version, is a hub from before versions were told: it has none.
#[nolog]
pub(super) fn version_has_threads(version: Option<&str>) -> bool {
    let mut parts = version.unwrap_or("").trim().trim_start_matches('v').split(|c: char| !c.is_ascii_digit()).map(|p| p.parse::<u32>().ok());
    match (parts.next().flatten(), parts.next().flatten()) {
        (Some(major), Some(minor)) => (major, minor) >= (2, 7),
        _ => false,
    }
}

/// What a poll asks.
pub(super) enum Ask {
    /// the hub's features are not known yet: poll a little later
    Later,
    /// today's poll, byte for byte: the hub lists no `threads`
    Plain,
    /// the poll's JSON body, the cursor sent for each member (org id), and whether the poll should answer at
    /// once (one member is being asked for alone)
    Threads { body: Value, sent: Vec<(i64, String)>, quick: bool },
}

#[logged]
impl Asker {
    /// What the next poll of these members on this hub address asks.
    pub(super) async fn ask(&mut self, engine: &Engine, members: &[(Part, String)], addr: &str) -> Ask {
        let Some((first, hid)) = members.first() else { return Ask::Plain };
        let threads = match presence::hub_features_known(engine, first.org_id, hid, addr).await {
            Some(f) => {
                self.unknown = 0;
                f.threads
            }
            None if self.has_threads => true,
            None if self.unknown < UNKNOWN_TRIES => {
                self.unknown += 1;
                return Ask::Later;
            }
            // a hub whose `/healthz` cannot be read while its poll can: as one without the feature. Its poll
            // answer says its version; `plain_answer` tells when that was wrong, before any mail is taken
            None => false,
        };
        if !(threads || self.has_threads) {
            return Ask::Plain;
        }
        while let Some(one) = self.probe.last().copied() {
            if members.iter().any(|(p, _)| p.org_id == one) {
                break;
            }
            self.probe.pop();
        }
        let one = self.probe.last().copied();
        let who: Vec<&(Part, String)> = members
            .iter()
            .filter(|(p, _)| match one {
                Some(o) => p.org_id == o,
                None => !self.refused.contains(&p.org_id),
            })
            .collect();
        if who.is_empty() {
            // the hub knows none of them: the plain poll's 401 makes them register again
            return Ask::Plain;
        }
        let ids: Vec<i64> = who.iter().map(|(p, _)| p.org_id).collect();
        let stored = match cursors(engine, &ids).await {
            Ok(s) => s,
            Err(e) => {
                tracing::warn!(hub = %addr, error = %format!("{e:#}"), "the thread cursors could not be read");
                return Ask::Later;
            }
        };
        let mut map = serde_json::Map::new();
        let mut sent = Vec::new();
        for (p, hid) in who {
            let cursor = stored.get(&p.org_id).and_then(|c| c[hid.as_str()].as_str()).filter(|c| valid_cursor(c)).unwrap_or("").to_string();
            map.insert(p.net_slug.clone(), json!(cursor));
            sent.push((p.org_id, cursor));
        }
        Ask::Threads { body: json!({ "threads": map }), sent, quick: one.is_some() }
    }

    /// The hub refused a poll that asked (HTTP 422): it does not know the credentials of an address the poll
    /// named. One member asked for alone is that member; several are asked for one at a time to find it.
    #[nolog]
    pub(super) fn refused_poll(&mut self, sent: &[(i64, String)]) {
        match sent {
            [one] => {
                self.refused.insert(one.0);
                self.probe.retain(|o| *o != one.0);
            }
            many => self.probe = many.iter().map(|s| s.0).collect(),
        }
    }

    /// A PLAIN poll was answered by a hub of this `version`. True: the hub has threads, so its answer does not
    /// say which of its mail lies in one, and none of it may be taken; the next poll asks for thread news
    /// (review 2026-12-04, second batch, finding 4).
    #[nolog]
    pub(super) fn plain_answer(&mut self, version: Option<&str>) -> bool {
        if version_has_threads(version) {
            self.has_threads = true;
        }
        self.has_threads
    }

    /// A poll that asked was answered: a member asked for alone is one the hub knows.
    #[nolog]
    pub(super) fn answered(&mut self, sent: &[(i64, String)]) {
        if let [one] = sent {
            self.probe.retain(|o| *o != one.0);
        }
    }
}

/// The thread-news cursors these orgs keep (`ot.orgs.net -> 'thread_cursors'`): org id → `{hub id: cursor}`.
#[logged]
async fn cursors(engine: &Engine, orgs: &[i64]) -> Result<HashMap<i64, Value>> {
    let c = engine.db.get().await?;
    let rows = c.query("SELECT id, coalesce(net->'thread_cursors', '{}'::jsonb) FROM ot.orgs WHERE id = ANY($1)", &[&orgs]).await?;
    Ok(rows.iter().map(|r| (r.get(0), r.get(1))).collect())
}

/// A registration on a hub was recorded: its thread news is read from the beginning (a hub that had forgotten
/// the org may be a rebuilt one, whose cursors mean something else).
#[logged]
pub(super) async fn registered(engine: &Engine, org_id: i64, hub_id: &str) {
    let done = async {
        engine
            .db
            .get()
            .await?
            .execute("UPDATE ot.orgs SET net = (net #- ARRAY['thread_cursors', $2::text]) #- ARRAY['thread_reading', $2::text] WHERE id = $1 AND (net->'thread_cursors' ? $2::text OR net->'thread_reading' ? $2::text)", &[&org_id, &hub_id])
            .await?;
        Ok::<(), anyhow::Error>(())
    }
    .await;
    if let Err(e) = done {
        tracing::warn!(org_id, hub = %hub_id, error = %format!("{e:#}"), "the thread cursor could not be reset");
    }
}

/// One poll answer's thread news and statuses, for the members that asked: stored before the answer's mail is
/// delivered, so a message finds its thread's links as the hub has them now. Returns whether a hub has more
/// news to give at once, and the organizations whose catalog is PROVEN whole for this answer: asked for, answered
/// with a cursor, stored, and nothing more to come. Only their thread mail of this answer is taken; anyone
/// else's stays on the hub and comes again (a member that was not asked for, an answer without its news, a
/// catalog that could not be written, another page outstanding; second batch, finding 4).
#[logged]
pub(super) async fn heard(engine: &Arc<Engine>, members: &[(Part, String)], data: &Value, sent: &[(i64, String)]) -> (bool, Vec<i64>) {
    let mut more = false;
    let mut whole = Vec::new();
    for (org_id, asked) in sent {
        let Some((p, hid)) = members.iter().find(|(p, _)| p.org_id == *org_id) else { continue };
        let news = &data["threads"][p.net_slug.as_str()];
        if let Some(cursor) = news["cursor"].as_str().filter(|c| valid_cursor(c)) {
            let changes: Vec<News> = news["changes"].as_array().into_iter().flatten().filter_map(change).collect();
            // asked from the beginning, or the hub says its news starts over (a cursor from another history)
            let start = asked.is_empty() || news["reset"] == true;
            let again = news["more"] == true && cursor != asked.as_str();
            if !changes.is_empty() || start || cursor != asked.as_str() {
                match hub_threads::hear_news(engine, p.org_id, hid, &p.net_slug, &changes, Some(Heard { cursor, more: again, start })).await {
                    Ok(()) => {
                        more |= again;
                        // more news of this hub is still to come: a thread named by this answer's mail may be
                        // in it, so that mail waits for the next answer too
                        if !again {
                            whole.push(p.org_id);
                        }
                    }
                    Err(e) => {
                        tracing::warn!(org = %p.slug, error = %format!("{e:#}"), "thread news could not be stored; this answer's thread mail stays on the hub");
                    }
                }
            } else {
                // nothing new since the cursor this organization holds: its catalog is as the hub has it
                whole.push(p.org_id);
            }
        } else {
            tracing::warn!(org = %p.slug, "a poll answer came without this organization's thread news; its thread mail stays on the hub");
        }
        // the whole map of what the other side says: a thread not in it has no status
        let status = status_map(&data["thread_status"][p.net_slug.as_str()]);
        let key = (p.org_id, hid.clone());
        let quiet = !engine.net.threads.heard.pin().contains(&key);
        match hub_threads::hear_status(engine, p.org_id, hid, &status, quiet).await {
            Ok(()) => {
                engine.net.threads.heard.pin().insert(key);
            }
            Err(e) => tracing::warn!(org = %p.slug, error = %format!("{e:#}"), "thread statuses could not be stored"),
        }
    }
    (more, whole)
}

// ------------------------------------------------------------ calls

#[nolog]
fn lists(engine: &Engine, addr: &str, address: &str) -> bool {
    engine.net.rosters.pin().get(addr).map(|r| r.iter().any(|x| x["slug"].as_str() == Some(address))).unwrap_or(false)
}

/// How a hub is named to a reader: the name it gave itself, else its address.
#[nolog]
fn hub_label(engine: &Engine, p: &Part, hub_id: &str) -> String {
    let Some((_, addr)) = p.hubs.iter().find(|(h, _)| h == hub_id) else { return format!("mail hub {hub_id}") };
    format!("mail hub {}", engine.net.names.pin().get(addr).cloned().unwrap_or_else(|| addr.clone()))
}

/// Why a hub refused with 403: a lockdown or a block, in the words a send's refusal uses.
#[nolog]
fn forbidden(address: &str, answer: &Value) -> String {
    if answer["locked"].is_string() {
        format!("@net:{address} is in lockdown and only takes messages from addresses on its list")
    } else if answer["blocked_by"].is_string() {
        format!("this org has been blocked by @net:{address}")
    } else if answer["blocking"].is_string() {
        format!("this org blocks @net:{address}; unblock them (orgtree_block) first")
    } else {
        answer["detail"].as_str().map(|d| crate::util::gist(d, 200)).unwrap_or_else(|| "the mail hub refused it (HTTP 403)".to_string())
    }
}

/// Where a thread with this contact is made: the hub a message to it would take (`pick_hub`) when that hub has
/// threads, else another connected hub of the org that lists the contact and has them.
#[logged]
async fn hub_to_create(engine: &Engine, org_id: i64, address: &str) -> Result<(Part, String, String)> {
    if super::offline() {
        crate::refuse!(Unprocessable, "network mail (@net:) is paused for this run (the engine started in safe start)");
    }
    let parts = engine.net.parts.load_full();
    let Some(p) = parts.iter().find(|p| p.org_id == org_id) else {
        crate::refuse!(Unprocessable, "no mail hub is connected for this organization (its org mailbox is closed, or no hub is enabled); nothing was created");
    };
    let up = |hid: &str| p.registered.contains(hid) && connected(engine, org_id, hid);
    // USER 2026-12-04 m2950bea2b35d: "if there are multiple hubs an identity is reachable through, but only one
    // of them supports threads, then prefer that one and don't refuse because any hub doesnt support it". The
    // hub a plain message would take is asked first, then every other connected hub that lists the contact.
    let mut tried: Vec<Tried> = Vec::new();
    let first = pick_hub(engine, p, address);
    let rest = p.hubs.iter().filter(|(hid, addr)| first.as_ref().map(|f| f.0.as_str()) != Some(hid.as_str()) && lists(engine, addr, address));
    for (hid, addr) in first.iter().chain(rest) {
        if !up(hid) {
            continue;
        }
        let known = presence::hub_features_known(engine, org_id, hid, addr).await;
        if known.is_some_and(|f| f.threads) {
            return Ok((p.clone(), hid.clone(), addr.clone()));
        }
        tried.push(Tried { label: hub_label(engine, p, hid), version: engine.net.versions.pin().get(addr).cloned(), asked: known.is_some() });
    }
    let any_up = p.hubs.iter().any(|(hid, _)| up(hid));
    crate::refuse!(Unprocessable, "{}", no_thread_hub(address, &tried, any_up));
}

/// A connected hub that reaches the contact and cannot hold a new thread: how it is named, the version it
/// told (a v1 hub tells none), and whether its `/healthz` could be read at all.
pub(super) struct Tried {
    pub label: String,
    pub version: Option<String>,
    pub asked: bool,
}

/// Why no thread can be made with `address` now (USER 2026-12-04 mbbad86631ed1: "opening threads should be
/// refused on a mailhub that doesn't support them"): the refusal names each hub and what it lacks. A hub that
/// could not be asked is not said to lack threads.
#[nolog]
pub(super) fn no_thread_hub(address: &str, tried: &[Tried], any_up: bool) -> String {
    if !any_up {
        return "no mail hub is connected for this organization right now; nothing was created".to_string();
    }
    if tried.is_empty() {
        return format!("no connected mail hub of this organization reaches {address} right now; nothing was created");
    }
    let named = |t: &Tried| match &t.version {
        Some(v) => format!("{} (Mail hub {})", t.label, v.trim_start_matches('v')),
        None => t.label.clone(),
    };
    let without: Vec<String> = tried.iter().filter(|t| t.asked).map(named).collect();
    let silent: Vec<String> = tried.iter().filter(|t| !t.asked).map(named).collect();
    let mut out = String::new();
    if !without.is_empty() {
        out.push_str(&format!(
            "{} {} no thread support: threads need Mail hub 2.7.0 or later",
            without.join(" and "),
            if without.len() == 1 { "has" } else { "have" }
        ));
    }
    if !silent.is_empty() {
        if !out.is_empty() {
            out.push_str("; ");
        }
        out.push_str(&format!("{} could not be asked whether {} threads (try again shortly)", silent.join(" and "), if silent.len() == 1 { "it has" } else { "they have" }));
    }
    out.push_str(&format!(". No other connected mail hub of this organization reaches {address}; nothing was created"));
    out
}

/// The hub a new thread with this contact is made on (`hub_to_create`). The caller writes it down with
/// its intent BEFORE `create` sends anything, so an unclear answer is settled on that hub.
#[logged]
pub async fn create_hub(engine: &Arc<Engine>, org_id: i64, peer: &str) -> Result<String> {
    let peer = hub_threads::peer_of(peer)?;
    Ok(hub_to_create(engine, org_id, peer.trim_start_matches("@net:")).await?.1)
}

/// Create a thread with a contact on hub `hid` of the org, as operation `op`. The hub's answer is in the
/// catalog before this returns. A name that exists is never taken over: `Created::Exists` carries the thread
/// as it stands. The hub answers a repeat of `op` by the same organization as it answered the first
/// (`Created::Made`), and a thread of that name made by anything else as `Exists`: that is how `again`, the
/// settling of a create whose answer was unclear, learns what became of it (review 2026-12-04, second batch,
/// finding 3). With `again` everything that may pass (hub not connected, 401, 429) is `Unknown`, never a
/// refusal.
#[logged]
pub async fn create(engine: &Arc<Engine>, org_id: i64, peer: &str, name: &str, hid: &str, op: &str, again: bool) -> Result<Created> {
    let peer = hub_threads::peer_of(peer)?;
    let address = peer.trim_start_matches("@net:").to_string();
    if !hub_threads::valid_name(name) {
        crate::refuse!(BadRequest, "{}", hub_threads::NAME_RULE);
    }
    if super::offline() {
        if again {
            return Ok(Created::Unknown("network mail (@net:) is paused for this run".to_string()));
        }
        crate::refuse!(Unprocessable, "network mail (@net:) is paused for this run (the engine started in safe start)");
    }
    let parts = engine.net.parts.load_full();
    let found = parts.iter().find(|p| p.org_id == org_id).and_then(|p| p.hubs.iter().find(|(h, _)| h == hid).map(|(_, addr)| (p.clone(), addr.clone())));
    let Some((p, addr)) = found else {
        // Not among the hubs this pass polls. While the organization still HAS that hub (it is switched off for
        // now, or the org mailbox is closed) the question waits: the hub may have made the thread, and its links
        // are not dropped for not being able to ask (review 2026-12-04, OT-22). Only a hub the organization no
        // longer has can never answer.
        if again {
            let c = engine.db.get().await?;
            let has: bool = c
                .query_one(
                    "SELECT EXISTS (SELECT 1 FROM ot.orgs o, jsonb_array_elements(CASE WHEN jsonb_typeof(o.net->'hubs') = 'array' THEN o.net->'hubs' ELSE '[]'::jsonb END) h
                                     WHERE o.id = $1 AND h->>'id' = $2)",
                    &[&org_id, &hid],
                )
                .await?
                .get(0);
            if has {
                return Ok(Created::Unknown("the mail hub is switched off for this organization right now".to_string()));
            }
        }
        crate::refuse!(Unprocessable, "the mail hub this thread was to be made on is no longer connected for this organization; nothing was created");
    };
    if again && !(p.registered.contains(hid) && connected(engine, org_id, hid)) {
        return Ok(Created::Unknown("the mail hub is not connected right now".to_string()));
    }
    let hid = hid.to_string();
    let body = json!({ "with": address, "thread": name, "op": op, "slug": p.net_slug });
    let res = request(
        engine,
        &[org_id],
        HTTP.post(format!("{addr}/api/threads")).timeout(Duration::from_secs(15)).header("X-Org-Auth", p.auth()).json(&body),
    )
    .await;
    let resp = match res {
        Ok(r) => r,
        // the request may have reached the hub: whether the thread was made is not known (review 2026-12-04,
        // finding 5). The caller keeps its intent until the hub's news says which
        Err(e) => return Ok(Created::Unknown(format!("the mail hub did not answer ({})", request_error(&e)))),
    };
    let code = resp.status().as_u16();
    let answer = resp.json::<Value>().await.unwrap_or(Value::Null);
    match code {
        200 | 409 => {
            let Some(t) = parse(&answer["thread"]) else {
                return Ok(Created::Unknown(format!("the mail hub's answer named no thread (HTTP {code})")));
            };
            // the hub's answer stands whether or not it could be written down now: its news brings it again
            if let Err(e) = hub_threads::hear_news(engine, org_id, &hid, &p.net_slug, &[News::Is(t.clone())], None).await {
                tracing::warn!(org_id, error = %format!("{e:#}"), "a created thread was not recorded now; the hub's thread news records it");
            }
            Ok(if code == 200 { Created::Made(t) } else { Created::Exists(t) })
        }
        500..=599 => Ok(Created::Unknown(format!("the mail hub failed while it answered (HTTP {code})"))),
        401 | 429 if again => {
            if code == 401 {
                let _ = set_registered(engine, org_id, &hid, None).await;
                kick(engine);
            }
            Ok(Created::Unknown(format!("the mail hub did not take the question now (HTTP {code})")))
        }
        401 => {
            let _ = set_registered(engine, org_id, &hid, None).await;
            kick(engine);
            crate::refuse!(Unprocessable, "the mail hub did not recognize this organization; it is registering again, try again shortly. Nothing was created");
        }
        403 => crate::refuse!(Forbidden, "{}; nothing was created", forbidden(&address, &answer)),
        404 => crate::refuse!(Unprocessable, "{} has no thread support: threads need Mail hub 2.7.0 or later; nothing was created", hub_label(engine, &p, &hid)),
        429 => crate::refuse!(
            Unprocessable,
            "the mail hub takes 30 new threads a minute from one address; try again in {} seconds. Nothing was created",
            answer["retry_after"].as_i64().unwrap_or(60)
        ),
        _ => crate::refuse!(
            Unprocessable,
            "{}; nothing was created",
            answer["detail"].as_str().map(|d| crate::util::gist(d, 300)).unwrap_or_else(|| format!("the mail hub answered HTTP {code}"))
        ),
    }
}

/// Close or reopen a thread on every hub that holds it. The ones that can be reached are done; a hub that
/// cannot be reached, or that refuses, is named in the refusal.
#[logged]
pub async fn set_state(engine: &Arc<Engine>, org_id: i64, peer: &str, name: &str, open: bool) -> Result<()> {
    let peer = hub_threads::peer_of(peer)?;
    let address = peer.trim_start_matches("@net:").to_string();
    if !hub_threads::valid_name(name) {
        crate::refuse!(BadRequest, "{}", hub_threads::NAME_RULE);
    }
    if super::offline() {
        crate::refuse!(Unprocessable, "network mail (@net:) is paused for this run (the engine started in safe start)");
    }
    // with the revision this organization knows of each hub's copy: the hub applies the change only to the state
    // the caller decided on (review 2026-12-04, finding 3). A thread the other side closed or reopened meanwhile
    // keeps the state it has, and the caller is told
    let held: Vec<(String, String, i64)> = {
        let c = engine.db.get().await?;
        c.query("SELECT hub, hub_ref, rev FROM ot.hub_threads WHERE org_id = $1 AND peer = $2 AND name = $3 ORDER BY hub", &[&org_id, &peer, &name])
            .await?
            .iter()
            .map(|r| (r.get(0), r.get(1), r.get(2)))
            .collect()
    };
    if held.is_empty() {
        crate::refuse!(NotFound, "no thread named {name} with {peer} on this organization's mail hubs (orgtree_thread action=list shows them)");
    }
    let parts = engine.net.parts.load_full();
    let Some(p) = parts.iter().find(|p| p.org_id == org_id) else {
        crate::refuse!(Unprocessable, "no mail hub is connected for this organization (its org mailbox is closed, or no hub is enabled); nothing was changed");
    };
    let word = if open { "open" } else { "closed" };
    let mut done = 0usize;
    let mut failed: Vec<String> = Vec::new();
    for (hid, hub_ref, rev) in &held {
        let label = hub_label(engine, p, hid);
        let Some((_, addr)) = p.hubs.iter().find(|(h, _)| h == hid).filter(|(h, _)| p.registered.contains(h)) else {
            failed.push(format!("{label} (not connected)"));
            continue;
        };
        // a hub that says it has no threads is not asked (USER 2026-12-04 mbbad86631ed1; review, @threads-astra:
        // a row kept from before the endpoint changed made a request to it). The others still are; a hub that
        // cannot be read now is asked, and answers for itself.
        if presence::hub_features_known(engine, org_id, hid, addr).await.is_some_and(|f| !f.threads) {
            failed.push(format!("{label} (it has no thread support: threads need Mail hub 2.7.0 or later)"));
            continue;
        }
        let mut ask = json!({ "with": address, "thread": name, "state": word, "slug": p.net_slug });
        // (a hub's revisions start at 1: 0 is a row whose revision was never heard)
        if *rev > 0 {
            ask["if_rev"] = json!(rev);
        }
        // and the id of the thread this organization knows there: a thread made later under the same name is
        // another one, and is not changed by a decision about this one
        if !hub_ref.is_empty() {
            ask["thread_ref"] = json!(hub_ref);
        }
        let res = request(
            engine,
            &[org_id],
            HTTP.post(format!("{addr}/api/threads/state")).timeout(Duration::from_secs(15)).header("X-Org-Auth", p.auth()).json(&ask),
        )
        .await;
        let resp = match res {
            Ok(r) => r,
            Err(e) => {
                failed.push(format!("{label} ({})", request_error(&e)));
                continue;
            }
        };
        let code = resp.status().as_u16();
        let answer = resp.json::<Value>().await.unwrap_or(Value::Null);
        match code {
            200 => match parse(&answer["thread"]) {
                Some(t) => {
                    hub_threads::hear_news(engine, org_id, hid, &p.net_slug, &[News::Was(t)], None).await?;
                    done += 1;
                }
                None => failed.push(format!("{label} (its answer named no thread)")),
            },
            // it changed there since this organization last heard of it: the hub's state stays, and is recorded
            409 => {
                let now = match parse(&answer["thread"]) {
                    Some(t) => {
                        let word = if t.open { "open" } else { "closed" };
                        hub_threads::hear_news(engine, org_id, hid, &p.net_slug, &[News::Was(t)], None).await?;
                        format!("it is {word} now")
                    }
                    None => "orgtree_thread action=list shows its state".to_string(),
                };
                failed.push(format!("{label} (the thread changed there in the meantime, so nothing was changed: {now}. Ask again if you still want it {word})"));
            }
            // the hub no longer has it: on that hub it is gone
            422 if answer["unknown_thread"].is_string() => {
                let gone = News::Gone { id: hub_ref.clone(), with: address.clone(), thread: name.to_string() };
                hub_threads::hear_news(engine, org_id, hid, &p.net_slug, &[gone], None).await?;
                failed.push(format!("{label} (it has no such thread any more)"));
            }
            401 => {
                let _ = set_registered(engine, org_id, hid, None).await;
                kick(engine);
                failed.push(format!("{label} (it did not recognize this organization; registering again)"));
            }
            403 => failed.push(format!("{label} ({})", forbidden(&address, &answer))),
            _ => failed.push(format!("{label} ({})", answer["detail"].as_str().map(|d| crate::util::gist(d, 200)).unwrap_or_else(|| format!("HTTP {code}")))),
        }
    }
    if failed.is_empty() {
        return Ok(());
    }
    let verb = if open { "reopened" } else { "closed" };
    if done == 0 {
        crate::refuse!(Unprocessable, "thread {name} with {peer} was not {verb}: {}", failed.join("; "));
    }
    crate::refuse!(Unprocessable, "thread {name} with {peer} was {verb} on {done} mail hub(s), but not on: {}", failed.join("; "));
}

// ------------------------------------------------------------ sending

/// The hub a queued thread message goes through: one of those that hold the thread it was queued for (`refs`,
/// the row's `thread_refs`), chosen among those as `pick_hub` chooses (one whose roster holds the contact, else a
/// connected one, else the first). The `Err` says why the row waits for now.
#[nolog]
pub(super) fn hub_for(engine: &Engine, p: &Part, peer: &str, name: &str, refs: &serde_json::Map<String, Value>) -> std::result::Result<(String, String), String> {
    let pool: Vec<&(String, String)> = p.hubs.iter().filter(|(hid, _)| refs.contains_key(hid)).collect();
    let on_roster = pool.iter().find(|(_, addr)| lists(engine, addr, peer));
    let picked = on_roster.or_else(|| pool.iter().find(|(hid, _)| connected(engine, p.org_id, hid))).or_else(|| pool.first());
    picked.map(|h| (h.0.clone(), h.1.clone())).ok_or_else(|| format!("the mail hub that holds thread {name} is not enabled for this organization"))
}

/// Why a queued thread message ends when its thread went first.
pub(super) const GONE_BEFORE_SENT: &str = "the thread was removed on the mail hub before this was sent; it was not sent anywhere";

/// Hub `hub_id` answered that it has no such thread for queued row `row_id`: its id leaves the row's
/// `thread_refs`. True when another hub that held the thread at admission is left to try.
#[logged]
pub(super) async fn retire_ref(engine: &Arc<Engine>, org_id: i64, row_id: i64, hub_id: &str) -> Result<bool> {
    let c = engine.db.get().await?;
    let left: Option<Value> = c
        .query_opt(
            "UPDATE ot.org_inbox SET thread_refs = thread_refs - $3::text WHERE id = $2 AND org_id = $1 AND state = 'queued' AND thread_refs IS NOT NULL RETURNING thread_refs",
            &[&org_id, &row_id, &hub_id],
        )
        .await?
        .map(|r| r.get(0));
    Ok(left.as_ref().and_then(|v| v.as_object()).is_some_and(|m| !m.is_empty()))
}

/// Queued thread mail whose thread is on no hub any more (`hub_threads::hear_news` took the last of its
/// `thread_refs`): it was written for THAT thread and ends here (failed, its sender told). A row queued for a
/// thread made later under the same name has that thread's ids and is not touched.
#[logged]
pub(crate) async fn orphaned(engine: &Arc<Engine>, org_id: i64) -> Result<()> {
    let rows: Vec<(i64, String, String)> = engine
        .db
        .get()
        .await?
        .query("SELECT id, peer, hub_thread FROM ot.org_inbox WHERE org_id = $1 AND dir = 'out' AND state = 'queued' AND hub_thread IS NOT NULL AND thread_refs = '{}'::jsonb ORDER BY id", &[&org_id])
        .await?
        .iter()
        .map(|r| (r.get(0), r.get(1), r.get(2)))
        .collect();
    for (id, peer, name) in rows {
        refused(engine, org_id, id, peer.trim_start_matches("@net:"), &name, GONE_BEFORE_SENT).await?;
    }
    Ok(())
}

/// A hub that can never take this thread message (an older hub: no such route; or it has no such thread): the
/// row ends `failed`, is never retried and never sent as a plain message, and its sender is told (as a send a
/// block refuses is).
#[logged]
pub(super) async fn refused(engine: &Arc<Engine>, org_id: i64, row_id: i64, peer: &str, name: &str, why: &str) -> Result<()> {
    let row = engine
        .db
        .get()
        .await?
        .query_opt(
            "UPDATE ot.org_inbox SET state='failed', state_at=now(), last_err=$2, tries=tries+1 WHERE id=$1 AND state='queued' RETURNING sender_agent_id, sender_generation",
            &[&row_id, &why],
        )
        .await?;
    if let Some(o) = engine.orgs.by_id(org_id) {
        changes::notify(engine, &o, vec![Change::OrgInbox]);
    }
    let Some(row) = row else { return Ok(()) };
    let sender: Option<(i64, i32)> = match (row.get::<_, Option<i64>>(0), row.get::<_, Option<i32>>(1)) {
        (Some(a), Some(g)) => Some((a, g)),
        _ => None,
    };
    let body = format!("Not delivered to @net:{peer} in thread {name}: {why}.");
    // without a known sender, only the user hears it (never every holder)
    super::blocks::tell(engine, org_id, Some(sender.unwrap_or((0, 0))), &body, json!({ "thread_message": row_id, "peer": peer, "thread": name })).await
}

// ------------------------------------------------------------ who is listening, and the pass

/// What the org tells each of these hubs (the ones that list `threads`) of its threads now: hub id → the
/// `thread_status` of its presence post. Notes the agents whose turns move it, so they kick the pass, and says
/// what changed since the last report. No hub with threads: nothing, and none of that.
#[logged]
pub(super) async fn status(engine: &Engine, p: &Part, hubs: &[&str]) -> HashMap<String, Value> {
    if hubs.is_empty() {
        engine.net.presence.set_thread_agents(p.org_id, &[]);
        return HashMap::new();
    }
    let report = match hub_threads::status_report(engine, p.org_id).await {
        Ok(r) => r,
        Err(e) => {
            // the hubs keep the last report (a post without the key leaves it standing)
            tracing::warn!(org = %p.slug, error = %format!("{e:#}"), "could not tell who is listening on the org's threads");
            return HashMap::new();
        }
    };
    engine.net.presence.set_thread_agents(p.org_id, &report.agents);
    let out: HashMap<String, Value> = hubs.iter().map(|h| (h.to_string(), report.for_hub(h))).collect();
    reported(engine, p.org_id, report);
    out
}

/// The org's report as it is now: when it differs from the last one, the desktop's thread list is redrawn, and
/// each open thread whose listening changed says `thread.listening.changed` (the first report since the engine
/// started is no news; "active now" alone is never an event).
#[nolog]
fn reported(engine: &Engine, org_id: i64, report: Report) {
    let before = engine.net.threads.reported.pin().get(&org_id).cloned();
    if before.as_deref() == Some(&report) {
        return;
    }
    if !report.listening.is_empty() || before.as_ref().is_some_and(|was| !was.listening.is_empty()) {
        changes::notify_id(engine, org_id, vec![Change::OrgInbox]);
    }
    if let Some(was) = &before {
        for (key, now) in &report.listening {
            if was.listening.get(key).is_some_and(|w| w != now) {
                let state = if *now { "active" } else { "inactive" };
                crate::domain::hub_thread_events::emit(engine, org_id, "thread.listening.changed", &key.0, &key.1, json!({ "side": "us", "state": state }), None);
            }
        }
    }
    engine.net.threads.reported.pin().insert(org_id, Arc::new(report));
}

/// Each network pass: forget what the other side reported over a connection that is down (at the engine's
/// start: over every one), and hand on mail held for a create-and-bind that is no longer pending.
#[logged]
pub(super) async fn pass(engine: &Arc<Engine>) {
    if !engine.net.threads.started.swap(true, Ordering::Relaxed) {
        if let Err(e) = hub_threads::clear_statuses(engine).await {
            engine.net.threads.started.store(false, Ordering::Relaxed);
            tracing::warn!(error = %format!("{e:#}"), "thread statuses of a former run could not be cleared");
        }
    }
    let lost: Vec<(i64, String)> = {
        let set = engine.net.threads.lost.pin();
        set.iter().cloned().collect()
    };
    for key in lost {
        engine.net.threads.lost.pin().remove(&key);
        // back already: its next poll answer says the whole map again
        if connected(engine, key.0, &key.1) {
            continue;
        }
        if let Err(e) = hub_threads::forget_status(engine, key.0, &key.1).await {
            tracing::warn!(org_id = key.0, hub = %key.1, error = %format!("{e:#}"), "a lost hub's thread statuses could not be cleared");
        }
    }
    // a create-and-bind whose outcome was never recorded: its links stand or go, and its held mail moves on
    crate::domain::hub_thread_ops::settle_stale(engine).await;
    if let Err(e) = hub_threads::sweep_held(engine).await {
        tracing::warn!(error = %format!("{e:#}"), "mail held for a thread could not be released");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// USER 2026-12-04 mbbad86631ed1: "opening threads should be refused on a mailhub that doesn't support
    /// them". The refusal names the hub and what it lacks; a hub that could not be asked is not said to lack it.
    #[test]
    #[nolog]
    fn the_refusal_of_a_new_thread_names_the_hub_and_what_it_lacks() {
        let hub = |label: &str, version: Option<&str>, asked: bool| Tried { label: format!("mail hub {label}"), version: version.map(str::to_string), asked };
        assert_eq!(
            no_thread_hub("alex.3f9c2a", &[hub("office", Some("2.6.1"), true)], true),
            "mail hub office (Mail hub 2.6.1) has no thread support: threads need Mail hub 2.7.0 or later. No other connected mail hub of this organization reaches alex.3f9c2a; nothing was created"
        );
        // a v1 hub tells no version; two hubs are both named
        assert_eq!(
            no_thread_hub("alex.3f9c2a", &[hub("office", Some("v2.6.1"), true), hub("http://h:8765", None, true)], true),
            "mail hub office (Mail hub 2.6.1) and mail hub http://h:8765 have no thread support: threads need Mail hub 2.7.0 or later. No other connected mail hub of this organization reaches alex.3f9c2a; nothing was created"
        );
        // a hub whose features could not be read: asked again, never called a hub without threads
        let silent = no_thread_hub("alex.3f9c2a", &[hub("office", Some("2.7.0"), false)], true);
        assert_eq!(silent, "mail hub office (Mail hub 2.7.0) could not be asked whether it has threads (try again shortly). No other connected mail hub of this organization reaches alex.3f9c2a; nothing was created");
        assert!(!silent.contains("no thread support"));
        let both = no_thread_hub("alex.3f9c2a", &[hub("old", Some("2.6.0"), true), hub("far", None, false)], true);
        assert!(both.starts_with("mail hub old (Mail hub 2.6.0) has no thread support: threads need Mail hub 2.7.0 or later; mail hub far could not be asked whether it has threads (try again shortly). "), "{both}");
        // nothing reaches the contact, or nothing is connected
        assert_eq!(no_thread_hub("alex.3f9c2a", &[], true), "no connected mail hub of this organization reaches alex.3f9c2a right now; nothing was created");
        assert_eq!(no_thread_hub("alex.3f9c2a", &[hub("office", None, true)], false), "no mail hub is connected for this organization right now; nothing was created");
    }

    fn thread(id: &str, state: &str) -> Value {
        json!({ "id": id, "with": "alex.3f9c2a", "peer_owner": "tok", "thread": "auth-fix", "state": state, "rev": 2,
                "created_by": "alex.3f9c2a", "created_at": "2026-12-03T10:00:00.000Z", "state_by": "acme.user.abc123", "state_at": "2026-12-03T11:00:00.000Z" })
    }

    /// Second review batch, finding 4: a plain poll's answer is taken only from a hub that is proven to have
    /// no threads; the version in the answer is that proof.
    #[test]
    #[nolog]
    fn a_plain_answer_from_a_hub_with_threads_is_not_taken() {
        for (v, has) in [(Some("2.7.0"), true), (Some("2.7.0-alpha.3"), true), (Some("v2.10.1"), true), (Some("3.0.0"), true),
                         (Some("2.6.9"), false), (Some("1.12.0"), false), (Some(""), false), (Some("dev"), false), (None, false)] {
            assert_eq!(version_has_threads(v), has, "{v:?}");
        }
        let mut a = Asker::default();
        assert!(!a.plain_answer(Some("2.6.0")), "POSITIVE CONTROL: an older hub's plain answer is taken as before");
        assert!(a.plain_answer(Some("2.7.0")));
        assert!(a.plain_answer(None), "once seen, the hub is asked for thread news from then on");
    }

    #[test]
    #[nolog]
    fn a_thread_object_is_read_as_the_hub_writes_it() {
        let t = parse(&thread("17", "closed")).expect("a thread object");
        assert_eq!((t.id.as_str(), t.with.as_str(), t.thread.as_str(), t.open, t.rev), ("17", "alex.3f9c2a", "auth-fix", false, 2));
        assert_eq!((t.created_by.as_deref(), t.state_by.as_deref()), (Some("alex.3f9c2a"), Some("acme.user.abc123")));
        assert!(t.created_at.is_some() && t.state_at > t.created_at);
        assert!(parse(&thread("17", "open")).unwrap().open);
    }

    #[test]
    #[nolog]
    fn a_malformed_thread_never_enters_the_catalog() {
        for (key, bad) in [("thread", json!("Auth Fix")), ("thread", json!("a--b")), ("thread", json!("")), ("with", json!("Not A Slug")), ("with", json!("")),
                           ("id", json!("")), ("id", json!(17)), ("state", json!("ajar")), ("state", Value::Null)] {
            let mut v = thread("17", "open");
            v[key] = bad.clone();
            assert!(parse(&v).is_none(), "{key} = {bad}");
        }
        assert!(parse(&json!("auth-fix")).is_none() && parse(&Value::Null).is_none());
    }

    #[test]
    #[nolog]
    fn a_news_entry_is_a_thread_or_a_removal() {
        assert_eq!(change(&thread("17", "open")), Some(News::Is(parse(&thread("17", "open")).unwrap())));
        let gone = json!({ "id": "17", "with": "alex.3f9c2a", "thread": "auth-fix", "gone": true });
        assert_eq!(change(&gone), Some(News::Gone { id: "17".into(), with: "alex.3f9c2a".into(), thread: "auth-fix".into() }));
        assert_eq!(change(&json!({ "id": "17", "with": "alex.3f9c2a", "thread": "Bad Name", "gone": true })), None);
    }

    #[test]
    #[nolog]
    fn a_cursor_is_digits_or_the_beginning() {
        for good in ["", "0", "42", "999999999999999999"] {
            assert!(valid_cursor(good), "{good:?}");
        }
        for bad in ["nonsense", "-1", "1.5", " 7", "1234567890123456789"] {
            assert!(!valid_cursor(bad), "{bad:?}: the hub would refuse the whole poll");
        }
    }

    #[test]
    #[nolog]
    fn the_other_sides_status_is_the_whole_map_and_nothing_malformed() {
        let heard = json!({ "alex.3f9c2a": { "auth-fix": { "listening": true, "active_now": true }, "notes": { "listening": false },
                                             "Bad Name": { "listening": true }, "half": { "active_now": true } },
                            "Not A Slug": { "x": { "listening": true } } });
        let map = status_map(&heard);
        assert_eq!(map.len(), 2, "{map:?}");
        assert_eq!(map[&("@net:alex.3f9c2a".to_string(), "auth-fix".to_string())], (true, true));
        assert_eq!(map[&("@net:alex.3f9c2a".to_string(), "notes".to_string())], (false, false), "active_now left out is false");
        assert!(status_map(&Value::Null).is_empty(), "the hub leaves the key out when no thread has a status");
    }

    #[test]
    #[nolog]
    fn a_refused_thread_poll_finds_the_member_the_hub_does_not_know() {
        let mut a = Asker::default();
        // two members asked for together: each is asked for alone
        a.refused_poll(&[(1, String::new()), (2, "7".into())]);
        assert_eq!(a.probe, vec![1, 2]);
        assert!(a.refused.is_empty());
        // the one asked for alone and answered is fine; the one refused alone is left out from then on
        a.answered(&[(2, "7".into())]);
        assert_eq!(a.probe, vec![1]);
        a.refused_poll(&[(1, String::new())]);
        assert!(a.probe.is_empty());
        assert!(a.refused.contains(&1) && !a.refused.contains(&2));
        // an answer to a poll for several changes nothing
        a.answered(&[(2, "7".into()), (3, "9".into())]);
        assert!(a.refused.contains(&1));
    }
}
