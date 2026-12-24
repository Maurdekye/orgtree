//! Hub threads on the wire (Mail hub 2.7.0 feature `threads`, schema 19; USER 2026-12-03 15:57Z, plan approved
//! 19:41Z m3bdf028e3871; docket implement-threads-mail-hub-2-7-0-hubchat-1-6-0-o; the engine's contract is
//! docs/rust-engine/hub-threads.md, the hub's is its docs/v2-additions.md, "Threads"). A thread is a named side
//! conversation between this org and one hub contact. `domain/hub_threads.rs` keeps the catalog and the rules;
//! this file speaks to the hubs:
//!
//! - **Asking**: the poll (the HTTP long poll and the stream's poll frame) carries `{"threads": {"<our address>":
//!   "<cursor>"}}` for the members whose hub lists `threads`, and nothing new otherwise: a hub without the feature
//!   sees exactly the requests it always saw. A poll that asked names each message's thread (`thread`) and
//!   carries thread news and the other side's `thread_active`; the cursor is kept with the news it follows.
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

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Result;
use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use chrono::{DateTime, Utc};
use futures::StreamExt;
use serde_json::{json, Value};

use super::presence;
use super::{connected, kick, pick_hub, request, request_error, set_registered, Part, HTTP};
use crate::changes::{self, Change};
use crate::domain::hub_threads::{self, Heard, News, Report};
use crate::engine::Engine;
use crate::profile_pictures::wire::{self as pic_wire, PictureMeta, PictureRecord};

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
    /// Mail hub 2.8.0 (`client_kinds`): when the contact was last active in this thread
    pub active_at: Option<DateTime<Utc>>,
    /// Hub-assigned identity token for `with`, scoping cached thread pictures against address reuse
    pub peer_owner: Option<String>,
    /// Mail hub 2.8.0+ (`thread_pictures`): optional square PNG picture metadata (sha256 None = removed)
    pub picture: Option<PictureMeta>,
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
pub(crate) struct State {
    /// connections that went down ((org id, hub id)): what the other side reported there is no longer known
    lost: papaya::HashSet<(i64, String)>,
    /// the engine's first pass cleared what a former run had heard
    started: AtomicBool,
    /// org id → what it last reported of its threads: a change redraws the desktop's list and says
    /// `thread.listening.changed` (local side only)
    reported: papaya::HashMap<i64, Arc<Report>>,
    /// org id → when workers' missed turn ends were last looked for
    caught_up: papaya::HashMap<i64, Instant>,
    /// (org id, peer, thread, revision) → when a failed/empty picture fetch was last attempted
    picture_tried: papaya::HashMap<(i64, String, String, String), Instant>,
    /// bounded concurrent on-demand thread picture fetches
    picture_slots: Arc<tokio::sync::Semaphore>,
}

impl Default for State {
    #[nolog]
    fn default() -> Self {
        Self {
            lost: Default::default(),
            started: AtomicBool::new(false),
            reported: Default::default(),
            caught_up: Default::default(),
            picture_tried: Default::default(),
            picture_slots: Arc::new(tokio::sync::Semaphore::new(4)),
        }
    }
}

impl State {
    /// The org's connection to this hub went down.
    #[nolog]
    pub(super) fn forget(&self, org_id: i64, hub_id: &str) {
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
    let peer_owner = v["peer_owner"].as_str().filter(|s| !s.is_empty() && s.len() <= 128).map(str::to_string);
    let picture = v
        .get("picture")
        .filter(|p| !p.is_null())
        .and_then(|p| serde_json::from_value::<PictureMeta>(p.clone()).ok())
        .filter(PictureMeta::valid);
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
        active_at: time("active_at"),
        peer_owner,
        picture,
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

/// Which threads the other side is active in now on one hub (`thread_active[<our address>]` of a poll
/// answer, Mail hub 2.8.0 `client_kinds`): `{peer: [thread, ...]}` → `BTreeSet<("@net:<peer>", thread)>`.
/// Anything malformed is left out. Legacy `thread_status` is retired and ignored.
#[nolog]
pub(crate) fn active_map(v: &Value) -> BTreeSet<(String, String)> {
    let mut out = BTreeSet::new();
    for (with, threads) in v.as_object().into_iter().flatten() {
        if !hub_threads::valid_address(with) {
            continue;
        }
        for name in threads.as_array().into_iter().flatten().filter_map(Value::as_str) {
            if hub_threads::valid_name(name) {
                out.insert((format!("@net:{with}"), name.to_string()));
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
        let (threads, thread_pictures) = match presence::hub_features_known(engine, first.org_id, hid, addr).await {
            Some(f) => {
                self.unknown = 0;
                (f.threads, Some(f.thread_pictures))
            }
            None if self.has_threads => (true, None),
            None if self.unknown < UNKNOWN_TRIES => {
                self.unknown += 1;
                return Ask::Later;
            }
            // a hub whose `/healthz` cannot be read while its poll can: as one without the feature. Its poll
            // answer says its version; `plain_answer` tells when that was wrong, before any mail is taken
            None => (false, None),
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
        let mut reset_any = false;
        for (p, hid) in who {
            let (cur_map, seen_map) = match stored.get(&p.org_id) {
                Some((c, s)) => (Some(c), Some(s)),
                None => (None, None),
            };
            let seen = seen_map.and_then(|s| s[hid.as_str()].as_bool()).unwrap_or(false);
            let mut cursor = cur_map
                .and_then(|c| c[hid.as_str()].as_str())
                .filter(|c| valid_cursor(c))
                .unwrap_or("")
                .to_string();
            match thread_pictures {
                Some(true) if !seen => match note_thread_pictures_feature(engine, p.org_id, hid, true).await {
                    Ok(true) => {
                        cursor.clear();
                        reset_any = true;
                    }
                    Ok(false) => {}
                    Err(e) => {
                        tracing::warn!(org_id = p.org_id, hub = %hid, error = %format!("{e:#}"), "the thread picture backfill cursor reset failed");
                        return Ask::Later;
                    }
                },
                Some(false) if seen => {
                    if let Err(e) = note_thread_pictures_feature(engine, p.org_id, hid, false).await {
                        tracing::warn!(org_id = p.org_id, hub = %hid, error = %format!("{e:#}"), "the thread_pictures_seen marker could not be cleared");
                    }
                }
                _ => {}
            }
            map.insert(p.net_slug.clone(), json!(cursor));
            sent.push((p.org_id, cursor));
        }
        Ask::Threads { body: json!({ "threads": map, "client_kinds": true }), sent, quick: one.is_some() || reset_any }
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

    #[nolog]
    pub(super) fn refused(&self) -> &HashSet<i64> {
        &self.refused
    }
}

/// The thread-news cursors and `thread_pictures` sight markers these orgs keep
/// (`ot.orgs.net -> 'thread_cursors'` and `-> 'thread_pictures_seen'`): org id → `(cursors, seen)`.
#[logged]
async fn cursors(engine: &Engine, orgs: &[i64]) -> Result<HashMap<i64, (Value, Value)>> {
    let c = engine.db.get().await?;
    let rows = c
        .query(
            "SELECT id, coalesce(net->'thread_cursors', '{}'::jsonb), coalesce(net->'thread_pictures_seen', '{}'::jsonb)
               FROM ot.orgs WHERE id = ANY($1)",
            &[&orgs],
        )
        .await?;
    Ok(rows.iter().map(|r| (r.get(0), (r.get(1), r.get(2)))).collect())
}

/// Record whether `hub_id` advertises `thread_pictures` for `org_id`.
/// On transition to `supported == true`, atomically marks `net -> 'thread_pictures_seen' -> hub_id = true`
/// and clears `thread_cursors` + `thread_reading` for that hub so the next poll replays thread news once
/// with `start = true` (backfilling `picture_meta` and `peer_owner` with no spurious `thread.created` events).
#[logged]
async fn note_thread_pictures_feature(engine: &Engine, org_id: i64, hub_id: &str, supported: bool) -> Result<bool> {
    let c = engine.db.get().await?;
    if supported {
        let moved = c
            .execute(
                "UPDATE ot.orgs
                    SET net = (
                          jsonb_set(
                            CASE WHEN jsonb_typeof(net->'thread_pictures_seen') = 'object'
                                 THEN net
                                 ELSE net || '{\"thread_pictures_seen\":{}}'
                            END,
                            ARRAY['thread_pictures_seen', $2::text],
                            'true'::jsonb,
                            true
                          )
                          #- ARRAY['thread_cursors', $2::text]
                        ) #- ARRAY['thread_reading', $2::text]
                  WHERE id = $1
                    AND NOT coalesce((net->'thread_pictures_seen'->>$2::text)::boolean, false)",
                &[&org_id, &hub_id],
            )
            .await?;
        Ok(moved > 0)
    } else {
        c.execute(
            "UPDATE ot.orgs
                SET net = net #- ARRAY['thread_pictures_seen', $2::text]
              WHERE id = $1 AND net->'thread_pictures_seen' ? $2::text",
            &[&org_id, &hub_id],
        )
        .await?;
        Ok(false)
    }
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
            .execute(
                "UPDATE ot.orgs
                    SET net = ((net #- ARRAY['thread_cursors', $2::text]) #- ARRAY['thread_reading', $2::text]) #- ARRAY['thread_pictures_seen', $2::text]
                  WHERE id = $1
                    AND (net->'thread_cursors' ? $2::text OR net->'thread_reading' ? $2::text OR net->'thread_pictures_seen' ? $2::text)",
                &[&org_id, &hub_id],
            )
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
        // live per-thread active map (Mail hub 2.8.0 `client_kinds`): absent or empty means none active now
        let active = active_map(&data["thread_active"][p.net_slug.as_str()]);
        if let Err(e) = hub_threads::hear_active(engine, p.org_id, hid, &active).await {
            tracing::warn!(org = %p.slug, error = %format!("{e:#}"), "thread active state could not be stored");
        }
    }
    (more, whole)
}

// ------------------------------------------------------------ calls

#[nolog]
pub(super) fn lists(engine: &Engine, addr: &str, address: &str) -> bool {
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

/// Where a thread with this contact is made: the hub a message to it would take when that hub has
/// threads (and `thread_pictures` when `need_pictures`), else another connected hub of the org that lists the
/// contact and has them.
#[logged]
async fn hub_to_create(engine: &Engine, org_id: i64, address: &str, need_pictures: bool) -> Result<(Part, String, String)> {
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
    let first = hubs_now(engine, p, address, None).await?.into_iter().next();
    let rest = p.hubs.iter().filter(|(hid, addr)| first.as_ref().map(|f| f.0.as_str()) != Some(hid.as_str()) && lists(engine, addr, address));
    for (hid, addr) in first.iter().chain(rest) {
        if !up(hid) {
            continue;
        }
        let known = presence::hub_features_known(engine, org_id, hid, addr).await;
        if known.is_some_and(|f| f.threads && (!need_pictures || f.thread_pictures)) {
            return Ok((p.clone(), hid.clone(), addr.clone()));
        }
        tried.push(Tried { label: hub_label(engine, p, hid), version: engine.net.versions.pin().get(addr).cloned(), asked: known.is_some() });
    }
    let any_up = p.hubs.iter().any(|(hid, _)| up(hid));
    let why = if need_pictures { no_thread_picture_hub(address, &tried, any_up) } else { no_thread_hub(address, &tried, any_up) };
    crate::refuse!(Unprocessable, "{why}");
}

/// The hubs a message to this contact would take now, the first one first; none that is down. `thread`: its name
/// and the hubs that hold it, `{hub: id}`; None: the main conversation. What a message quotes and carries isn't
/// known here.
#[nolog]
pub(super) async fn hubs_now(engine: &Engine, p: &Part, address: &str, thread: Option<(&str, &serde_json::Map<String, Value>)>) -> Result<Vec<(String, String)>> {
    let latest = |of: &str| format!("SELECT hub FROM ot.org_inbox WHERE org_id=$1 AND peer=$2 AND dir='in' AND {of} AND set_aside_at IS NULL ORDER BY at DESC, id DESC LIMIT 1");
    let peer = format!("@net:{address}");
    let c = engine.db.get().await?;
    let row = match thread {
        Some((name, _)) => c.query_opt(&latest("hub_thread=$3"), &[&p.org_id, &peer, &name]).await?,
        None => c.query_opt(&latest("hub_thread IS NULL"), &[&p.org_id, &peer]).await?,
    };
    drop(c);
    let wrote: Option<String> = row.and_then(|r| r.get(0));
    // in a thread the hub they last wrote through is preferred as well (`net::drain`)
    let recent = wrote.as_deref().filter(|_| thread.is_some());
    let ways = super::ways(engine, p, address, thread.map(|(_, refs)| refs), &[], None, recent, wrote.as_deref());
    use super::payload::routes::{choose, Choice};
    let chosen = match choose(engine, p, address, &ways, 0) {
        Choice::One(hub, _) => vec![hub],
        Choice::Several(legs) => legs.into_iter().filter(|l| !l.owed).map(|l| l.hub).collect(),
        Choice::AsBefore | Choice::Wait => Vec::new(),
    };
    let hubs: Vec<_> = chosen.iter().filter_map(|id| p.hubs.iter().find(|(h, _)| h == id).cloned()).collect();
    if !hubs.is_empty() {
        return Ok(hubs);
    }
    let usual = match thread {
        Some((name, refs)) => hub_for(engine, p, address, name, refs, recent).ok(),
        None => pick_hub(engine, p, address),
    };
    Ok(usual.into_iter().collect())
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

/// Why no thread with a picture can be made with `address` now.
#[nolog]
pub(super) fn no_thread_picture_hub(address: &str, tried: &[Tried], any_up: bool) -> String {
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
            "{} {} no thread picture support: thread pictures need a mail hub with the thread_pictures feature",
            without.join(" and "),
            if without.len() == 1 { "has" } else { "have" }
        ));
    }
    if !silent.is_empty() {
        if !out.is_empty() {
            out.push_str("; ");
        }
        out.push_str(&format!(
            "{} could not be asked whether {} thread pictures (try again shortly)",
            silent.join(" and "),
            if silent.len() == 1 { "it has" } else { "they have" }
        ));
    }
    out.push_str(&format!(". No other connected mail hub of this organization reaches {address}; nothing was created"));
    out
}

/// The hub a new thread with this contact is made on (`hub_to_create`). The caller writes it down with
/// its intent BEFORE `create` sends anything, so an unclear answer is settled on that hub.
#[logged]
pub async fn create_hub(engine: &Arc<Engine>, org_id: i64, peer: &str) -> Result<String> {
    create_hub_for(engine, org_id, peer, false).await
}

/// Like [`create_hub`], optionally requiring `thread_pictures` support when a picture is requested at create time.
#[logged]
pub async fn create_hub_for(engine: &Arc<Engine>, org_id: i64, peer: &str, need_pictures: bool) -> Result<String> {
    let peer = hub_threads::peer_of(peer)?;
    Ok(hub_to_create(engine, org_id, peer.trim_start_matches("@net:"), need_pictures).await?.1)
}

/// Create a thread with a contact on hub `hid` of the org, as operation `op`. The hub's answer is in the
/// catalog before this returns. A name that exists is never taken over: `Created::Exists` carries the thread
/// as it stands. The hub answers a repeat of `op` by the same organization as it answered the first
/// (`Created::Made`), and a thread of that name made by anything else as `Exists`: that is how `again`, the
/// settling of a create whose answer was unclear, learns what became of it (review 2026-12-04, second batch,
/// finding 3). With `again` everything that may pass (hub not connected, 401, 429) is `Unknown`, never a
/// refusal. `since`: this is a copy of a thread another hub has, whose state is that old (Mail hub 2.12.0 dates
/// the copy by it, an older hub ignores it); None: a new thread.
#[logged]
#[allow(clippy::too_many_arguments)]
pub async fn create(engine: &Arc<Engine>, org_id: i64, peer: &str, name: &str, hid: &str, op: &str, again: bool, since: Option<DateTime<Utc>>) -> Result<Created> {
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
    let mut body = json!({ "with": address, "thread": name, "op": op, "slug": p.net_slug });
    if let Some(t) = since {
        body["age_ms"] = json!((Utc::now() - t).num_milliseconds().max(0));
    }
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
        403 if again && super::tokens::parse_hub_token_error(403, &answer).is_some() => {
            if let Some((tcode, detail)) = super::tokens::parse_hub_token_error(403, &answer) {
                super::record_token_hold(engine, &addr, &tcode, &detail).await;
            }
            Ok(Created::Unknown("the mail hub does not take this organization's token now".to_string()))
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

/// What one hub said to a close or reopen.
pub(super) enum Said {
    Done,
    /// it changed there since this organization last heard of it, and is open (or not) now
    Changed(Option<bool>),
    /// the hub has no such thread any more
    Gone,
    /// not reached, or not now
    Later(String),
    Refused(String),
}

/// Ask one hub to close or reopen its copy (`hub_ref`, at revision `rev`), decided at `decided` by this machine's
/// clock. What it answers of the thread is in the catalog before this returns.
#[nolog]
#[allow(clippy::too_many_arguments)]
pub(super) async fn say_state(engine: &Arc<Engine>, p: &Part, hid: &str, addr: &str, peer: &str, name: &str, hub_ref: &str, rev: i64, open: bool, decided: DateTime<Utc>) -> Result<Said> {
    let org_id = p.org_id;
    let address = peer.trim_start_matches("@net:");
    // how long ago it was decided: the hub dates the change by that, and refuses it when something newer happened
    // there (Mail hub 2.12.0; an older hub ignores it and goes by `if_rev`)
    let age = (Utc::now() - decided).num_milliseconds().max(0);
    let mut ask = json!({ "with": address, "thread": name, "state": if open { "open" } else { "closed" }, "slug": p.net_slug, "age_ms": age });
    // (a hub's revisions start at 1: 0 is a row whose revision was never heard)
    if rev > 0 {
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
        Err(e) => return Ok(Said::Later(request_error(&e))),
    };
    let code = resp.status().as_u16();
    let answer = resp.json::<Value>().await.unwrap_or(Value::Null);
    let detail = || answer["detail"].as_str().map(|d| crate::util::gist(d, 200)).unwrap_or_else(|| format!("HTTP {code}"));
    Ok(match code {
        200 => match parse(&answer["thread"]) {
            Some(t) => {
                hub_threads::hear_news(engine, org_id, hid, &p.net_slug, &[News::Was(t)], None).await?;
                Said::Done
            }
            None => Said::Refused("its answer named no thread".to_string()),
        },
        // the hub's state stays, and is recorded
        409 => match parse(&answer["thread"]) {
            Some(t) => {
                let now = t.open;
                hub_threads::hear_news(engine, org_id, hid, &p.net_slug, &[News::Was(t)], None).await?;
                Said::Changed(Some(now))
            }
            None => Said::Changed(None),
        },
        // the hub no longer has it: on that hub it is gone
        422 if answer["unknown_thread"].is_string() => {
            let gone = News::Gone { id: hub_ref.to_string(), with: address.to_string(), thread: name.to_string() };
            hub_threads::hear_news(engine, org_id, hid, &p.net_slug, &[gone], None).await?;
            Said::Gone
        }
        401 => {
            let _ = set_registered(engine, org_id, hid, None).await;
            kick(engine);
            Said::Later("it did not recognize this organization; registering again".to_string())
        }
        403 => match super::tokens::parse_hub_token_error(403, &answer) {
            Some((tcode, detail)) => {
                super::record_token_hold(engine, addr, &tcode, &detail).await;
                Said::Later(detail)
            }
            None => Said::Refused(forbidden(address, &answer)),
        },
        429 | 500..=599 => Said::Later(detail()),
        _ => Said::Refused(detail()),
    })
}

/// Close or reopen a thread on every hub that holds it. Once one hub did it, a hub that cannot be reached now is
/// told when it is back (`net/thread_owed.rs`), and the labels of those hubs are returned. A hub that refuses is
/// named in the refusal; when no hub did it, nothing is kept for later.
#[logged]
pub async fn set_state(engine: &Arc<Engine>, org_id: i64, peer: &str, name: &str, open: bool) -> Result<Vec<String>> {
    let peer = hub_threads::peer_of(peer)?;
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
        // a hub removed from the organization is not asked, now or later
        c.query(&format!("SELECT hub, hub_ref, rev FROM ot.hub_threads t WHERE org_id = $1 AND peer = $2 AND name = $3 AND {} ORDER BY hub", super::listed("t")), &[&org_id, &peer, &name])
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
    let decided = Utc::now();
    let mut done = 0usize;
    let mut failed: Vec<String> = Vec::new();
    // (hub, label, why): told later
    let mut away: Vec<(String, String, String)> = Vec::new();
    for (hid, hub_ref, rev) in &held {
        let label = hub_label(engine, p, hid);
        let Some((_, addr)) = p.hubs.iter().find(|(h, _)| h == hid).filter(|(h, _)| p.registered.contains(h)) else {
            away.push((hid.clone(), label, "not connected".to_string()));
            continue;
        };
        // a hub that says it has no threads is not asked (USER 2026-12-04 mbbad86631ed1; review, @threads-astra:
        // a row kept from before the endpoint changed made a request to it). The others still are; a hub that
        // cannot be read now is asked, and answers for itself.
        if presence::hub_features_known(engine, org_id, hid, addr).await.is_some_and(|f| !f.threads) {
            failed.push(format!("{label} (it has no thread support: threads need Mail hub 2.7.0 or later)"));
            continue;
        }
        match say_state(engine, p, hid, addr, &peer, name, hub_ref, *rev, open, decided).await? {
            Said::Done => done += 1,
            Said::Changed(now) => {
                let now = match now {
                    Some(open) => format!("it is {} now", if open { "open" } else { "closed" }),
                    None => "orgtree_thread action=list shows its state".to_string(),
                };
                failed.push(format!("{label} (the thread changed there in the meantime, so nothing was changed: {now}. Ask again if you still want it {word})"));
            }
            Said::Gone => failed.push(format!("{label} (it has no such thread any more)")),
            Said::Later(why) => away.push((hid.clone(), label, why)),
            Said::Refused(why) => failed.push(format!("{label} ({why})")),
        }
    }
    let verb = if open { "reopened" } else { "closed" };
    if done == 0 {
        failed.extend(away.iter().map(|(_, label, why)| format!("{label} ({why})")));
        crate::refuse!(Unprocessable, "thread {name} with {peer} was not {verb}: {}", failed.join("; "));
    }
    let hubs: Vec<String> = away.iter().map(|(hid, _, _)| hid.clone()).collect();
    super::thread_owed::state(engine, org_id, &peer, name, open, decided, &hubs).await?;
    let labels: Vec<String> = away.into_iter().map(|(_, label, _)| label).collect();
    if failed.is_empty() {
        return Ok(labels);
    }
    let later = if labels.is_empty() { String::new() } else { format!(". On {} it follows when that hub can be reached", labels.join(" and ")) };
    crate::refuse!(Unprocessable, "thread {name} with {peer} was {verb} on {done} mail hub(s), but not on: {}{later}", failed.join("; "));
}

// ------------------------------------------------------------ thread pictures

const PICTURE_CACHE_MAX: i64 = 256;
const PICTURE_RETRY: Duration = Duration::from_secs(60);

/// Read a picture HTTP answer without allowing an unbounded body onto the heap.
#[nolog]
async fn read_bounded_json(resp: reqwest::Response) -> Result<(u16, Value)> {
    let code = resp.status().as_u16();
    anyhow::ensure!(resp.content_length().is_none_or(|n| n <= pic_wire::MAX_WIRE_BYTES as u64), "thread picture response exceeds limit");
    let mut bytes = Vec::new();
    let mut stream = resp.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk?;
        anyhow::ensure!(bytes.len() + chunk.len() <= pic_wire::MAX_WIRE_BYTES, "thread picture response exceeds limit");
        bytes.extend_from_slice(&chunk);
    }
    Ok((code, serde_json::from_slice::<Value>(&bytes).unwrap_or(Value::Null)))
}

/// Validate a hub's `GET` or `POST /api/threads/picture` answer against the expected thread incarnation,
/// contact identity token, minimum revision and normalized PNG contract. Returns `Ok(None)` when the hub
/// reports no picture set yet, `Ok(Some((record, None)))` for an explicit removal tombstone, and
/// `Ok(Some((record, Some(png_bytes))))` for verified PNG pixels.
#[nolog]
pub(crate) fn accept_picture(
    answer: &Value,
    expected_id: &str,
    expected_owner: Option<&str>,
    min_revision: Option<&str>,
) -> Result<Option<(PictureRecord, Option<Vec<u8>>)>> {
    if !expected_id.is_empty() {
        anyhow::ensure!(answer["id"].as_str() == Some(expected_id), "thread picture id mismatch");
    }
    if let Some(owner) = expected_owner.filter(|s| !s.is_empty()) {
        anyhow::ensure!(answer["peer_owner"].as_str() == Some(owner), "thread picture peer owner changed");
    }
    if answer["picture"].is_null() {
        return Ok(None);
    }
    let record: PictureRecord = serde_json::from_value(answer["picture"].clone())?;
    if let Some(min) = min_revision {
        anyhow::ensure!(record.meta.revision.as_str() >= min, "stale thread picture revision");
    }
    let bytes = record.decoded()?;
    Ok(Some((record, bytes)))
}

/// Store verified PNG bytes in `ot.hub_thread_pictures` ONLY while `ot.hub_threads` still holds the matching
/// `(hub_ref, peer_owner)` row, and cap cached rows per org.
#[nolog]
#[allow(clippy::too_many_arguments)]
async fn cache_picture(
    engine: &Engine,
    org_id: i64,
    hub: &str,
    peer: &str,
    name: &str,
    hub_ref: &str,
    peer_owner: &str,
    meta: &PictureMeta,
    bytes: Option<&[u8]>,
) -> Result<()> {
    let c = engine.db.get().await?;
    let meta_json = serde_json::to_value(meta)?;
    // Advance stored metadata if newer on the same incarnation & contact identity. $7 is cast where it is first read:
    // PostgreSQL types the WHERE before the SET list, and an untyped `$7->>` matches json's and jsonb's operator alike
    // ("operator is not unique: unknown ->> unknown", GitHub #9).
    let advanced = c
        .execute(
            "UPDATE ot.hub_threads
                SET picture_meta = $7::jsonb
              WHERE org_id = $1 AND hub = $2 AND peer = $3 AND name = $4
                AND hub_ref = $5 AND coalesce(peer_owner, '') = $6
                AND (picture_meta IS NULL OR (picture_meta->>'revision') COLLATE \"C\" < ($7::jsonb->>'revision') COLLATE \"C\")",
            &[&org_id, &hub, &peer, &name, &hub_ref, &peer_owner, &meta_json],
        )
        .await?;
    match (bytes, meta.sha256.as_deref()) {
        (Some(png), Some(sha)) => {
            c.execute(
                "INSERT INTO ot.hub_thread_pictures (org_id, hub, peer, name, hub_ref, peer_owner, revision, sha256, width, height, bytes, data, updated_at)
                 SELECT t.org_id, t.hub, t.peer, t.name, t.hub_ref, coalesce(t.peer_owner, ''), $7, $8, $9, $10, $11, $12, now()
                   FROM ot.hub_threads t
                  WHERE t.org_id = $1 AND t.hub = $2 AND t.peer = $3 AND t.name = $4
                    AND t.hub_ref = $5 AND coalesce(t.peer_owner, '') = $6
                 ON CONFLICT (org_id, hub, peer, name) DO UPDATE SET
                   hub_ref = EXCLUDED.hub_ref, peer_owner = EXCLUDED.peer_owner,
                   revision = EXCLUDED.revision, sha256 = EXCLUDED.sha256,
                   width = EXCLUDED.width, height = EXCLUDED.height, bytes = EXCLUDED.bytes,
                   data = EXCLUDED.data, updated_at = now()",
                &[
                    &org_id, &hub, &peer, &name, &hub_ref, &peer_owner,
                    &meta.revision, &sha, &(meta.width as i32), &(meta.height as i32), &(meta.bytes as i32), &png,
                ],
            )
            .await?;
            c.execute(
                "DELETE FROM ot.hub_thread_pictures
                  WHERE (org_id, hub, peer, name) IN (
                    SELECT org_id, hub, peer, name FROM ot.hub_thread_pictures
                     WHERE org_id = $1 ORDER BY updated_at DESC OFFSET $2
                  )",
                &[&org_id, &PICTURE_CACHE_MAX],
            )
            .await?;
        }
        _ => {
            c.execute(
                "DELETE FROM ot.hub_thread_pictures WHERE org_id = $1 AND hub = $2 AND peer = $3 AND name = $4",
                &[&org_id, &hub, &peer, &name],
            )
            .await?;
        }
    }
    if advanced > 0 {
        changes::notify_id(engine, org_id, vec![Change::OrgInbox]);
    }
    Ok(())
}

/// Fetch a hub thread's verified square PNG picture for desktop display: reads `ot.hub_thread_pictures` first
/// (strictly matched against the thread's current `hub_ref`, `peer_owner`, `revision` and `sha256`), and on a
/// cache miss fetches on demand from a connected hub holding the thread. Returns `Ok(None)` when unset,
/// removed, offline, unsupported or unreadable (never fabricates a picture).
#[nolog]
pub async fn get_picture(engine: &Arc<Engine>, org_id: i64, peer: &str, name: &str) -> Result<Option<PictureRecord>> {
    let peer = hub_threads::peer_of(peer)?;
    if !hub_threads::valid_name(name) {
        return Ok(None);
    }
    let rows: Vec<(String, String, String, Option<PictureMeta>)> = {
        let c = engine.db.get().await?;
        c.query(
            "SELECT hub, hub_ref, coalesce(peer_owner, ''), picture_meta
               FROM ot.hub_threads
              WHERE org_id = $1 AND peer = $2 AND name = $3
              ORDER BY hub",
            &[&org_id, &peer, &name],
        )
        .await?
        .iter()
        .map(|r| {
            let meta = r
                .get::<_, Option<Value>>(3)
                .and_then(|v| serde_json::from_value::<PictureMeta>(v).ok())
                .filter(PictureMeta::valid);
            (r.get(0), r.get(1), r.get(2), meta)
        })
        .collect()
    };
    let mut winning: Option<PictureMeta> = None;
    for (_, _, _, meta) in &rows {
        if let Some(m) = meta {
            if winning.as_ref().is_none_or(|w| m.revision > w.revision) {
                winning = Some(m.clone());
            }
        }
    }
    let Some(winning) = winning else { return Ok(None) };
    let Some(want_sha) = winning.sha256.as_deref() else { return Ok(None) };
    // Check DB cache scoped to an active row carrying the winning revision & hash.
    {
        let c = engine.db.get().await?;
        if let Some(r) = c
            .query_opt(
                "SELECT p.revision, p.sha256, p.width, p.height, p.bytes, p.data
                   FROM ot.hub_thread_pictures p
                   JOIN ot.hub_threads t
                     ON t.org_id = p.org_id AND t.hub = p.hub AND t.peer = p.peer AND t.name = p.name
                    AND t.hub_ref = p.hub_ref AND coalesce(t.peer_owner, '') = p.peer_owner
                  WHERE p.org_id = $1 AND p.peer = $2 AND p.name = $3
                    AND p.revision = $4 AND p.sha256 = $5
                  LIMIT 1",
                &[&org_id, &peer, &name, &winning.revision, &want_sha],
            )
            .await?
        {
            let data: Vec<u8> = r.get(5);
            let width = r.get::<_, i32>(2) as u32;
            let height = r.get::<_, i32>(3) as u32;
            let bytes = r.get::<_, i32>(4) as u32;
            let record = PictureRecord {
                meta: PictureMeta {
                    revision: r.get(0),
                    sha256: Some(r.get(1)),
                    width,
                    height,
                    bytes,
                },
                data: Some(B64.encode(&data)),
            };
            if record.decoded().is_ok_and(|b| b.is_some()) {
                return Ok(Some(record));
            }
        }
    }
    if super::offline() {
        return Ok(None);
    }
    let parts = engine.net.parts.load_full();
    let Some(p) = parts.iter().find(|p| p.org_id == org_id).cloned() else {
        return Ok(None);
    };
    let retry_key = (org_id, peer.clone(), name.to_string(), winning.revision.clone());
    if engine.net.threads.picture_tried.pin().get(&retry_key).is_some_and(|at| at.elapsed() < PICTURE_RETRY) {
        return Ok(None);
    }
    let _slot = engine.net.threads.picture_slots.acquire().await?;
    let address = peer.trim_start_matches("@net:");
    // Prefer hubs already advertising the winning revision, then any other hub holding the thread.
    let mut candidates: Vec<&(String, String, String, Option<PictureMeta>)> =
        rows.iter().filter(|(_, _, _, m)| m.as_ref().is_some_and(|m| m.revision == winning.revision)).collect();
    for row in &rows {
        if !candidates.iter().any(|c| c.0 == row.0) {
            candidates.push(row);
        }
    }
    for (hid, hub_ref, peer_owner, _) in candidates {
        let Some((_, addr)) = p.hubs.iter().find(|(h, _)| h == hid).filter(|(h, _)| p.registered.contains(h)) else {
            continue;
        };
        if presence::hub_features_known(engine, org_id, hid, addr).await.is_some_and(|f| !f.thread_pictures) {
            continue;
        }
        let mut req = HTTP
            .get(format!("{addr}/api/threads/picture"))
            .timeout(Duration::from_secs(10))
            .header("X-Org-Auth", p.auth())
            .query(&[("with", address), ("thread", name), ("slug", p.net_slug.as_str())]);
        if !hub_ref.is_empty() {
            req = req.query(&[("thread_ref", hub_ref.as_str())]);
        }
        let Ok(resp) = request(engine, &[org_id], req).await else { continue };
        let Ok((200, answer)) = read_bounded_json(resp).await else { continue };
        let expected_owner = (!peer_owner.is_empty()).then_some(peer_owner.as_str());
        match accept_picture(&answer, hub_ref, expected_owner, Some(&winning.revision)) {
            Ok(Some((record, Some(png)))) => {
                let effective_owner = if peer_owner.is_empty() {
                    answer["peer_owner"].as_str().unwrap_or("")
                } else {
                    peer_owner.as_str()
                };
                let _ = cache_picture(engine, org_id, hid, &peer, name, hub_ref, effective_owner, &record.meta, Some(&png)).await;
                engine.net.threads.picture_tried.pin().remove(&retry_key);
                return Ok(Some(record));
            }
            Ok(Some((record, None))) => {
                let effective_owner = if peer_owner.is_empty() {
                    answer["peer_owner"].as_str().unwrap_or("")
                } else {
                    peer_owner.as_str()
                };
                let _ = cache_picture(engine, org_id, hid, &peer, name, hub_ref, effective_owner, &record.meta, None).await;
                return Ok(None);
            }
            _ => continue,
        }
    }
    let tried = engine.net.threads.picture_tried.pin();
    if tried.len() >= 256 {
        if let Some(oldest) = tried.iter().min_by_key(|(_, at)| **at).map(|(k, _)| k.clone()) {
            tried.remove(&oldest);
        }
    }
    tried.insert(retry_key, Instant::now());
    Ok(None)
}

/// Give one hub's copy of a thread this picture. The inner error says why the hub has not got it.
#[nolog]
#[allow(clippy::too_many_arguments)]
async fn put_picture(engine: &Arc<Engine>, p: &Part, hid: &str, addr: &str, peer: &str, name: &str, hub_ref: &str, peer_owner: &str, picture: &PictureRecord) -> Result<std::result::Result<PictureRecord, String>> {
    let org_id = p.org_id;
    let address = peer.trim_start_matches("@net:");
    let mut ask = json!({ "with": address, "thread": name, "slug": p.net_slug, "picture": picture });
    if !hub_ref.is_empty() {
        ask["thread_ref"] = json!(hub_ref);
    }
    let res = request(
        engine,
        &[org_id],
        HTTP.post(format!("{addr}/api/threads/picture")).timeout(Duration::from_secs(15)).header("X-Org-Auth", p.auth()).json(&ask),
    )
    .await;
    let resp = match res {
        Ok(r) => r,
        Err(e) => return Ok(Err(request_error(&e))),
    };
    let (code, answer) = match read_bounded_json(resp).await {
        Ok(v) => v,
        Err(e) => return Ok(Err(e.to_string())),
    };
    Ok(Err(match code {
        200 => match accept_picture(&answer, hub_ref, (!peer_owner.is_empty()).then_some(peer_owner), None) {
            Ok(Some((record, bytes))) => {
                if let Some(t) = parse(&answer["thread"]) {
                    hub_threads::hear_news(engine, org_id, hid, &p.net_slug, &[News::Was(t)], None).await?;
                }
                let owner = if peer_owner.is_empty() { answer["peer_owner"].as_str().unwrap_or("") } else { peer_owner };
                cache_picture(engine, org_id, hid, peer, name, hub_ref, owner, &record.meta, bytes.as_deref()).await?;
                return Ok(Ok(record));
            }
            _ => "its answer carried no valid thread picture".to_string(),
        },
        404 => "it has no thread picture support: thread pictures need a mail hub with the thread_pictures feature".to_string(),
        422 if answer["unknown_thread"].is_string() => {
            let gone = News::Gone { id: hub_ref.to_string(), with: address.to_string(), thread: name.to_string() };
            hub_threads::hear_news(engine, org_id, hid, &p.net_slug, &[gone], None).await?;
            "it has no such thread any more".to_string()
        }
        401 => {
            let _ = set_registered(engine, org_id, hid, None).await;
            kick(engine);
            "it did not recognize this organization; registering again".to_string()
        }
        403 => forbidden(address, &answer),
        _ => answer["detail"].as_str().map(|d| crate::util::gist(d, 200)).unwrap_or_else(|| format!("HTTP {code}")),
    }))
}

/// Give a hub's new copy of a thread the picture the thread has on the other hubs.
#[nolog]
pub(super) async fn copy_picture(engine: &Arc<Engine>, p: &Part, hid: &str, addr: &str, peer: &str, name: &str) -> Result<()> {
    if presence::hub_features_known(engine, p.org_id, hid, addr).await.is_none_or(|f| !f.thread_pictures) {
        return Ok(());
    }
    let Some(picture) = get_picture(engine, p.org_id, peer, name).await?.filter(|r| r.meta.sha256.is_some()) else { return Ok(()) };
    let mine: Option<(String, String)> = engine
        .db
        .get()
        .await?
        .query_opt("SELECT hub_ref, coalesce(peer_owner, '') FROM ot.hub_threads WHERE org_id = $1 AND hub = $2 AND peer = $3 AND name = $4", &[&p.org_id, &hid, &peer, &name])
        .await?
        .map(|r| (r.get(0), r.get(1)));
    let Some((hub_ref, owner)) = mine else { return Ok(()) };
    if let Err(why) = put_picture(engine, p, hid, addr, peer, name, &hub_ref, &owner, &picture).await? {
        anyhow::bail!(why);
    }
    Ok(())
}

/// Set or remove a thread's picture on every hub that holds the thread, minting a logical LWW revision strictly
/// above every observed revision and storing the verified winning result in `ot.hub_threads` and
/// `ot.hub_thread_pictures`.
#[nolog]
pub async fn set_picture(engine: &Arc<Engine>, org_id: i64, peer: &str, name: &str, mut prepared: PictureRecord) -> Result<PictureRecord> {
    let peer = hub_threads::peer_of(peer)?;
    if !hub_threads::valid_name(name) {
        crate::refuse!(BadRequest, "{}", hub_threads::NAME_RULE);
    }
    if super::offline() {
        crate::refuse!(Unprocessable, "network mail (@net:) is paused for this run (the engine started in safe start)");
    }
    let held: Vec<(String, String, String, Option<PictureMeta>)> = {
        let c = engine.db.get().await?;
        c.query(
            "SELECT hub, hub_ref, coalesce(peer_owner, ''), picture_meta
               FROM ot.hub_threads
              WHERE org_id = $1 AND peer = $2 AND name = $3
              ORDER BY hub",
            &[&org_id, &peer, &name],
        )
        .await?
        .iter()
        .map(|r| {
            let meta = r
                .get::<_, Option<Value>>(3)
                .and_then(|v| serde_json::from_value::<PictureMeta>(v).ok())
                .filter(PictureMeta::valid);
            (r.get(0), r.get(1), r.get(2), meta)
        })
        .collect()
    };
    if held.is_empty() {
        crate::refuse!(NotFound, "no thread named {name} with {peer} on this organization's mail hubs (orgtree_thread action=list shows them)");
    }
    let mut observed: Option<PictureMeta> = None;
    for (_, _, _, meta) in &held {
        if let Some(m) = meta {
            if observed.as_ref().is_none_or(|o| m.revision > o.revision) {
                observed = Some(m.clone());
            }
        }
    }
    let now_ms = chrono::Utc::now().timestamp_millis().max(0) as u64;
    prepared.meta.revision = pic_wire::next_revision_timed(observed.as_ref(), now_ms)?;
    prepared.decoded()?;

    let parts = engine.net.parts.load_full();
    let Some(p) = parts.iter().find(|p| p.org_id == org_id) else {
        crate::refuse!(Unprocessable, "no mail hub is connected for this organization (its org mailbox is closed, or no hub is enabled); nothing was changed");
    };
    let mut done = 0usize;
    let mut winning = prepared.clone();
    let mut failed: Vec<String> = Vec::new();
    for (hid, hub_ref, peer_owner, _) in &held {
        let label = hub_label(engine, p, hid);
        let Some((_, addr)) = p.hubs.iter().find(|(h, _)| h == hid).filter(|(h, _)| p.registered.contains(h)) else {
            failed.push(format!("{label} (not connected)"));
            continue;
        };
        if presence::hub_features_known(engine, org_id, hid, addr).await.is_some_and(|f| !f.thread_pictures) {
            failed.push(format!("{label} (it has no thread picture support: thread pictures need a mail hub with the thread_pictures feature)"));
            continue;
        }
        match put_picture(engine, p, hid, addr, &peer, name, hub_ref, peer_owner, &prepared).await? {
            Ok(record) => {
                if record.meta.revision >= winning.meta.revision {
                    winning = record;
                }
                done += 1;
            }
            Err(why) => failed.push(format!("{label} ({why})")),
        }
    }
    if failed.is_empty() {
        return Ok(winning);
    }
    if done == 0 {
        crate::refuse!(Unprocessable, "thread {name} with {peer}'s picture was not updated: {}", failed.join("; "));
    }
    crate::refuse!(Unprocessable, "thread {name} with {peer}'s picture was updated on {done} mail hub(s), but not on: {}", failed.join("; "));
}

// ------------------------------------------------------------ sending

/// One candidate hub holding a thread, evaluated by [`choose_thread_hub`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ThreadHubCandidate<'a> {
    pub id: &'a str,
    pub addr: &'a str,
    pub connected: bool,
    pub on_roster: bool,
}

/// Pure hub selection among hubs holding a thread (USER 2026-12-08 ruling #4):
/// prefer connected hubs over disconnected ones with stale rosters, and prefer `preferred`
/// (the thread's most recent inbound hub, or its already-bound transfer hub) among equals.
#[nolog]
pub(crate) fn choose_thread_hub<'a>(
    candidates: &[ThreadHubCandidate<'a>],
    preferred: Option<&str>,
) -> Option<(&'a str, &'a str)> {
    let pick = |pred: &dyn Fn(&ThreadHubCandidate<'a>) -> bool| {
        candidates.iter().find(|c| pred(c)).map(|c| (c.id, c.addr))
    };
    let is_pref = |c: &ThreadHubCandidate<'a>| preferred == Some(c.id);
    pick(&|c| is_pref(c) && c.connected && c.on_roster)
        .or_else(|| pick(&|c| c.connected && c.on_roster))
        .or_else(|| pick(&|c| is_pref(c) && c.connected))
        .or_else(|| pick(&|c| c.connected))
        .or_else(|| pick(&|c| is_pref(c) && c.on_roster))
        .or_else(|| pick(&|c| c.on_roster))
        .or_else(|| pick(&|c| is_pref(c)))
        .or_else(|| candidates.first().map(|c| (c.id, c.addr)))
}

/// The hub a queued thread message goes through: one of those that hold the thread it was queued for (`refs`,
/// the row's `thread_refs`), preferring connected hubs (especially `preferred`, the thread's latest inbound
/// hub) over disconnected hubs even when a disconnected hub's stale roster still lists `peer`.
#[nolog]
pub(super) fn hub_for(
    engine: &Engine,
    p: &Part,
    peer: &str,
    name: &str,
    refs: &serde_json::Map<String, Value>,
    preferred: Option<&str>,
) -> std::result::Result<(String, String), String> {
    let candidates: Vec<ThreadHubCandidate<'_>> = p
        .hubs
        .iter()
        .filter(|(hid, _)| refs.contains_key(hid))
        .map(|(hid, addr)| ThreadHubCandidate {
            id: hid.as_str(),
            addr: addr.as_str(),
            connected: p.registered.contains(hid) && connected(engine, p.org_id, hid) && !super::backed_off(engine, addr),
            on_roster: lists(engine, addr, peer),
        })
        .collect();
    choose_thread_hub(&candidates, preferred)
        .map(|(id, addr)| (id.to_string(), addr.to_string()))
        .ok_or_else(|| format!("the mail hub that holds thread {name} is not enabled for this organization"))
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

/// What the org reports of its threads now:
/// - local `listening` is computed whenever any connected hub lists `threads` (drives canvas dimming and local
///   `thread.listening.changed` events);
/// - returns the shared `Report` so `net/presence.rs` can page `thread_active` (`active` + monotonic `active_at`,
///   Mail hub 2.8.0 `client_kinds`) per hub without dropping live threads past `MAX_OVERRIDES`.
#[logged]
pub(super) async fn status(engine: &Engine, p: &Part, any_threads: bool) -> Option<Arc<Report>> {
    if !any_threads {
        engine.net.presence.set_thread_agents(p.org_id, &[]);
        return None;
    }
    // a turn's end is written down as it happens; one that was missed is looked for now and then
    let look = engine.net.threads.caught_up.pin().get(&p.org_id).is_none_or(|at| at.elapsed() >= super::presence::REFRESH);
    let report = match hub_threads::status_report_with(engine, p.org_id, look).await {
        Ok(r) => {
            if look {
                engine.net.threads.caught_up.pin().insert(p.org_id, Instant::now());
            }
            r
        }
        Err(e) => {
            // the hubs keep the last report (a post without the key leaves it standing)
            tracing::warn!(org = %p.slug, error = %format!("{e:#}"), "could not compute thread activity");
            return None;
        }
    };
    engine.net.presence.set_thread_agents(p.org_id, &report.agents);
    let report = Arc::new(report);
    reported(engine, p.org_id, report.clone());
    Some(report)
}

/// The org's report as it is now: when it differs from the last one, the desktop's thread list is redrawn, and
/// each open thread whose listening changed says `thread.listening.changed` (the first report since the engine
/// started is no news; "active now" alone is never an event).
#[nolog]
fn reported(engine: &Engine, org_id: i64, report: Arc<Report>) {
    let before = engine.net.threads.reported.pin().get(&org_id).cloned();
    if before.as_deref() == Some(report.as_ref()) {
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
    engine.net.threads.reported.pin().insert(org_id, report);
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
    // (a create-and-bind whose outcome was never recorded asks its hub: `net::errands`)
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
        let mut raw = thread("17", "closed");
        raw["active_at"] = json!("2026-12-03T12:30:00.000Z");
        let t = parse(&raw).expect("a thread object");
        assert_eq!((t.id.as_str(), t.with.as_str(), t.thread.as_str(), t.open, t.rev), ("17", "alex.3f9c2a", "auth-fix", false, 2));
        assert_eq!((t.created_by.as_deref(), t.state_by.as_deref()), (Some("alex.3f9c2a"), Some("acme.user.abc123")));
        assert!(t.created_at.is_some() && t.state_at > t.created_at && t.active_at > t.state_at);
        let open = parse(&thread("17", "open")).unwrap();
        assert!(open.open && open.active_at.is_none());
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
    fn the_other_sides_active_threads_keep_only_valid_entries() {
        let heard = json!({
            "alex.3f9c2a": ["auth-fix", "notes", "Bad Name", 42],
            "Not A Slug": ["x"]
        });
        let map = active_map(&heard);
        assert_eq!(map.len(), 2, "{map:?}");
        assert!(map.contains(&("@net:alex.3f9c2a".to_string(), "auth-fix".to_string())));
        assert!(map.contains(&("@net:alex.3f9c2a".to_string(), "notes".to_string())));
        assert!(active_map(&Value::Null).is_empty(), "the hub leaves the key out when no thread is active");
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

    #[test]
    #[nolog]
    fn thread_picture_metadata_and_answers_are_strictly_verified() {
        let mut bytes = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut bytes, 2, 2);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            enc.write_header().unwrap().write_image_data(&[9; 16]).unwrap();
        }
        let rev1 = pic_wire::next_revision_timed(None, 1_700_000_000_000).unwrap();
        let rec1 = pic_wire::from_png(rev1.clone(), bytes, 2).unwrap();
        let rev2 = pic_wire::next_revision_timed(Some(&rec1.meta), 1_700_000_000_000).unwrap();
        let gone = PictureRecord::removed(rev2.clone());

        let mut raw = thread("17", "open");
        raw["picture"] = serde_json::to_value(&rec1.meta).unwrap();
        let parsed = parse(&raw).unwrap();
        assert_eq!(parsed.peer_owner.as_deref(), Some("tok"));
        assert_eq!(parsed.picture.as_ref(), Some(&rec1.meta));
        // malformed picture metadata is ignored rather than poisoning the thread object
        let mut bad_meta = thread("17", "open");
        bad_meta["picture"] = json!({"revision": "bad", "sha256": null, "width": 0, "height": 0, "bytes": 0});
        assert!(parse(&bad_meta).unwrap().picture.is_none());

        let good_ans = json!({ "id": "17", "peer_owner": "tok", "picture": rec1 });
        let (got, png) = accept_picture(&good_ans, "17", Some("tok"), Some(&rev1)).unwrap().unwrap();
        assert_eq!(got.meta, rec1.meta);
        assert!(png.is_some());

        // tombstone accepted with None bytes
        let gone_ans = json!({ "id": "17", "peer_owner": "tok", "picture": gone });
        let (got_gone, no_png) = accept_picture(&gone_ans, "17", Some("tok"), Some(&rev1)).unwrap().unwrap();
        assert_eq!(got_gone.meta.revision, rev2);
        assert!(no_png.is_none());

        // rejects wrong id, changed peer_owner, stale revision, tampered PNG
        assert!(accept_picture(&good_ans, "18", Some("tok"), None).is_err());
        assert!(accept_picture(&good_ans, "17", Some("other"), None).is_err());
        assert!(accept_picture(&good_ans, "17", Some("tok"), Some(&rev2)).is_err());
        let mut bad_bytes = rec1.clone();
        bad_bytes.data = Some(B64.encode(b"not-a-png"));
        assert!(accept_picture(&json!({ "id": "17", "peer_owner": "tok", "picture": bad_bytes }), "17", Some("tok"), None).is_err());

        let hub = |label: &str, version: Option<&str>, asked: bool| Tried { label: format!("mail hub {label}"), version: version.map(str::to_string), asked };
        let why = no_thread_picture_hub("alex.3f9c2a", &[hub("office", Some("2.7.0"), true)], true);
        assert!(why.contains("thread_pictures") && why.contains("nothing was created"), "{why}");
    }

    #[test]
    #[nolog]
    fn choose_thread_hub_prefers_connected_and_recent_inbound_hub_over_stale_roster() {
        let down_a = ThreadHubCandidate { id: "hub_a", addr: "http://a", connected: false, on_roster: true };
        let up_b = ThreadHubCandidate { id: "hub_b", addr: "http://b", connected: true, on_roster: true };
        let up_a = ThreadHubCandidate { id: "hub_a", addr: "http://a", connected: true, on_roster: true };
        // Hub A down with stale roster, Hub B up -> picks Hub B even though Hub A is first and preferred.
        assert_eq!(choose_thread_hub(&[down_a.clone(), up_b.clone()], Some("hub_a")), Some(("hub_b", "http://b")));
        // Both up -> prefers recent inbound Hub B over first-listed Hub A.
        assert_eq!(choose_thread_hub(&[up_a.clone(), up_b.clone()], Some("hub_b")), Some(("hub_b", "http://b")));
        // Both up, no preference -> preserves configured order (Hub A).
        assert_eq!(choose_thread_hub(&[up_a, up_b], None), Some(("hub_a", "http://a")));
        // None connected -> falls back to preferred/roster candidate cleanly.
        let down_b = ThreadHubCandidate { id: "hub_b", addr: "http://b", connected: false, on_roster: true };
        assert_eq!(choose_thread_hub(&[down_a, down_b], Some("hub_b")), Some(("hub_b", "http://b")));
        assert_eq!(choose_thread_hub(&[], None), None);
    }

    #[tokio::test]
    #[ignore = "needs the orginbox_queue_fixture PostgreSQL database (ORGTREE_ORGINBOX_TEST_URL, ORGTREE_ORGINBOX_TEST_ROOT)"]
    #[nolog]
    async fn thread_pictures_first_sight_resets_cursor_once_without_spurious_created_events() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio_postgres::NoTls;

        async fn start_healthz(initial: Vec<String>) -> (String, Arc<std::sync::Mutex<Vec<String>>>, tokio::task::JoinHandle<()>) {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = format!("http://{}", listener.local_addr().unwrap());
            let features = Arc::new(std::sync::Mutex::new(initial));
            let f_srv = features.clone();
            let handle = tokio::spawn(async move {
                while let Ok((mut sock, _)) = listener.accept().await {
                    let f = f_srv.clone();
                    tokio::spawn(async move {
                        let mut buf = [0u8; 4096];
                        let _ = sock.read(&mut buf).await;
                        let body = json!({
                            "ok": true,
                            "name": "primordial",
                            "version": "2.9.0",
                            "features": f.lock().unwrap().clone()
                        })
                        .to_string();
                        let _ = sock
                            .write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body).as_bytes())
                            .await;
                    });
                }
            });
            (addr, features, handle)
        }

        let url = std::env::var("ORGTREE_ORGINBOX_TEST_URL").expect("explicit synthetic fixture URL");
        let cfg: tokio_postgres::Config = url.parse().unwrap();
        assert_eq!(cfg.get_dbname(), Some("orginbox_queue_fixture"));
        assert_eq!(cfg.get_user(), Some("orginbox_queue_fixture"));
        let (mut c, connection) = cfg.connect(NoTls).await.unwrap();
        tokio::spawn(async move { let _ = connection.await; });
        c.batch_execute("DROP SCHEMA IF EXISTS ot CASCADE; DROP TABLE IF EXISTS public.ot_migrations").await.unwrap();
        crate::migrate::run(&mut c, &|_| {}).await.unwrap();
        let org: i64 = c
            .query_one(
                "INSERT INTO ot.orgs(uuid,slug,name,settings,net)
                 VALUES(gen_random_uuid(),'primordial-engine','Primordial','{}',
                        '{\"thread_cursors\":{\"star\":\"5\",\"legacy\":\"9\"}}'::jsonb)
                 RETURNING id",
                &[],
            )
            .await
            .unwrap()
            .get(0);
        let mut engine = crate::engine::Engine::for_tests(std::path::PathBuf::from(
            std::env::var("ORGTREE_ORGINBOX_TEST_ROOT").expect("owned engine root"),
        ));
        let mgr = deadpool_postgres::Manager::from_config(cfg, NoTls, deadpool_postgres::ManagerConfig { recycling_method: deadpool_postgres::RecyclingMethod::Fast });
        Arc::get_mut(&mut engine).unwrap().db = deadpool_postgres::Pool::builder(mgr).max_size(4).runtime(deadpool_postgres::Runtime::Tokio1).build().unwrap();
        engine.orgs.insert(crate::orgs::provisional(org, "primordial-engine".into(), "primordial-engine".into(), "Primordial".into()));

        // Seed existing pre-upgrade thread row (picture_meta = NULL, cursor already at "5").
        let peer_addr = "alex.3f9c2a";
        let peer = format!("@net:{peer_addr}");
        let ours = "primordial-engine.user.ce07d8";
        let pre_row = HubThread {
            id: "t-5".into(),
            with: peer_addr.into(),
            thread: "world-creation".into(),
            open: true,
            rev: 1,
            created_by: Some(peer_addr.into()),
            created_at: None,
            state_by: Some(peer_addr.into()),
            state_at: None,
            active_at: None,
            peer_owner: None,
            picture: None,
        };
        hub_threads::hear_news(&engine, org, "star", ours, &[News::Is(pre_row)], None).await.unwrap();
        // Subscribe directly to the engine thread.* event bus to prove replay (start = true) emits NO spurious thread.created events.
        let (ev_sub, mut ev_rx) = crate::runtime::watchdogs::events::subscribe(&engine, 1);
        ev_sub.target.store(Some(Arc::new("thread.*".to_string())));

        let (star_addr, _star_f, star_srv) = start_healthz(vec!["threads".into(), "thread_pictures".into()]).await;
        let (legacy_addr, legacy_f, legacy_srv) = start_healthz(vec!["threads".into()]).await;
        let part = Part {
            org_id: org,
            slug: "primordial-engine".into(),
            name: "Primordial".into(),
            net_slug: ours.into(),
            secret: "s3cret".into(),
            hubs: vec![("star".into(), star_addr.clone()), ("legacy".into(), legacy_addr.clone())],
            registered: ["star".to_string(), "legacy".to_string()].into_iter().collect(),
        };
        let star_members = vec![(part.clone(), "star".to_string())];
        let legacy_members = vec![(part.clone(), "legacy".to_string())];

        // 1) First sight of thread_pictures on "star": cursor resets to "" once (quick = true).
        let mut star_asker = Asker::default();
        let (sent_r1, quick_r1) = match star_asker.ask(&engine, &star_members, &star_addr).await {
            Ask::Threads { body, sent, quick } => {
                assert_eq!(body["threads"][ours], json!(""), "first thread_pictures sight must replay cursor from empty: {body}");
                (sent, quick)
            }
            _ => panic!("expected Ask::Threads for star"),
        };
        assert!(quick_r1, "first thread_pictures cursor reset must ask immediately (quick=true)");
        assert_eq!(sent_r1, vec![(org, String::new())]);

        // Feed poll answer carrying world-creation with picture metadata + cursor "5" (start=true via asked=="").
        let mut png_bytes = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut png_bytes, 1, 1);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            enc.write_header().unwrap().write_image_data(&[10, 20, 30, 255]).unwrap();
        }
        let rev = pic_wire::next_revision_timed(None, 1_765_000_000_000).unwrap();
        let pic = pic_wire::from_png(rev, png_bytes, 1).unwrap();
        let poll_ans = json!({
            "threads": {
                ours: {
                    "cursor": "5",
                    "more": false,
                    "reset": false,
                    "changes": [
                        {
                            "id": "t-5",
                            "with": peer_addr,
                            "peer_owner": "owner-tok-1",
                            "thread": "world-creation",
                            "state": "open",
                            "rev": 1,
                            "created_by": peer_addr,
                            "picture": pic.meta
                        },
                        {
                            "id": "t-4",
                            "with": peer_addr,
                            "peer_owner": "owner-tok-1",
                            "thread": "replayed-other",
                            "state": "open",
                            "rev": 1,
                            "created_by": peer_addr
                        }
                    ]
                }
            }
        });
        let (more, whole) = heard(&engine, &star_members, &poll_ans, &sent_r1).await;
        assert!(!more);
        assert_eq!(whole, vec![org]);

        // Verify picture_meta backfilled and ZERO spurious thread.* events emitted during start=true replay.
        let view = hub_threads::get(&c, org, &peer, "world-creation").await.unwrap().expect("thread row");
        assert_eq!(view.picture, Some(pic.meta.clone()));
        let mut replay_events = Vec::new();
        while let Ok(ev) = ev_rx.try_recv() {
            replay_events.push(ev.name);
        }
        assert!(
            replay_events.is_empty(),
            "backfill replay with start=true must not emit spurious thread.* events: {replay_events:?}"
        );

        // 2) Second poll on "star": resumes saved cursor "5", NEVER replays "" again.
        let sent_r2 = match star_asker.ask(&engine, &star_members, &star_addr).await {
            Ask::Threads { body, sent, quick } => {
                assert_eq!(body["threads"][ours], json!("5"), "second poll must resume saved cursor: {body}");
                assert_eq!(sent, vec![(org, "5".to_string())]);
                assert!(!quick);
                sent
            }
            _ => panic!("expected Ask::Threads on second star poll"),
        };
        // Positive control: a genuinely new thread arriving AFTER backfill emits thread.created normally.
        let live_ans = json!({
            "threads": {
                ours: {
                    "cursor": "6",
                    "more": false,
                    "reset": false,
                    "changes": [{
                        "id": "t-6",
                        "with": peer_addr,
                        "peer_owner": "owner-tok-1",
                        "thread": "live-after",
                        "state": "open",
                        "rev": 1,
                        "created_by": peer_addr
                    }]
                }
            }
        });
        let _ = heard(&engine, &star_members, &live_ans, &sent_r2).await;
        let ev = ev_rx.try_recv().expect("positive control: live new thread after backfill must emit thread.created");
        assert_eq!(ev.name, "thread.created");

        // 3) Hub without thread_pictures ("legacy") keeps cursor "9"; once it upgrades to advertise
        //    thread_pictures, the next poll resets cursor to "" exactly once.
        let mut legacy_asker = Asker::default();
        match legacy_asker.ask(&engine, &legacy_members, &legacy_addr).await {
            Ask::Threads { body, sent, quick } => {
                assert_eq!(body["threads"][ours], json!("9"), "hub without thread_pictures must keep cursor");
                assert_eq!(sent, vec![(org, "9".to_string())]);
                assert!(!quick);
            }
            _ => panic!("expected Ask::Threads for legacy before upgrade"),
        }

        // Upgrade legacy hub to advertise thread_pictures and invalidate cached features (as set_roster does).
        *legacy_f.lock().unwrap() = vec!["threads".into(), "thread_pictures".into()];
        engine.net.presence.forget(org, "legacy");
        let sent_leg = match legacy_asker.ask(&engine, &legacy_members, &legacy_addr).await {
            Ask::Threads { body, sent, quick } => {
                assert_eq!(body["threads"][ours], json!(""), "upgraded hub gaining thread_pictures must replay cursor once");
                assert!(quick);
                sent
            }
            _ => panic!("expected Ask::Threads for legacy after upgrade"),
        };
        let leg_ans = json!({ "threads": { ours: { "cursor": "9", "more": false, "reset": false, "changes": [] } } });
        let _ = heard(&engine, &legacy_members, &leg_ans, &sent_leg).await;
        match legacy_asker.ask(&engine, &legacy_members, &legacy_addr).await {
            Ask::Threads { body, quick, .. } => {
                assert_eq!(body["threads"][ours], json!("9"), "upgraded hub must not replay twice");
                assert!(!quick);
            }
            _ => panic!("expected Ask::Threads for legacy steady state"),
        }

        star_srv.abort();
        legacy_srv.abort();
    }

    /// GitHub #9 (docket orgtree-thread-action-picture-fails-operator-is-n): setting a thread picture failed with
    /// "operator is not unique: unknown ->> unknown". PostgreSQL types an UPDATE's WHERE before its SET list, so in
    /// cache_picture's `($7->>'revision')` the bound metadata was still untyped and `->>` could be json's or jsonb's.
    /// It is reached by every picture write that a hub accepts (the desktop upload and orgtree_thread action=picture).
    #[tokio::test]
    #[ignore = "needs the orginbox_queue_fixture PostgreSQL database (ORGTREE_ORGINBOX_TEST_URL, ORGTREE_ORGINBOX_TEST_ROOT)"]
    #[nolog]
    async fn cache_picture_advances_the_stored_meta_on_real_postgres() {
        use tokio_postgres::NoTls;
        let url = std::env::var("ORGTREE_ORGINBOX_TEST_URL").expect("explicit synthetic fixture URL");
        let cfg: tokio_postgres::Config = url.parse().unwrap();
        assert_eq!(cfg.get_dbname(), Some("orginbox_queue_fixture"));
        assert_eq!(cfg.get_user(), Some("orginbox_queue_fixture"));
        let (mut c, connection) = cfg.connect(NoTls).await.unwrap();
        tokio::spawn(async move { let _ = connection.await; });
        c.batch_execute("DROP SCHEMA IF EXISTS ot CASCADE; DROP TABLE IF EXISTS public.ot_migrations").await.unwrap();
        crate::migrate::run(&mut c, &|_| {}).await.unwrap();
        let org: i64 = c
            .query_one("INSERT INTO ot.orgs(uuid,slug,name,settings,net) VALUES(gen_random_uuid(),'pic-engine','Pic','{}','{}'::jsonb) RETURNING id", &[])
            .await
            .unwrap()
            .get(0);
        let mut engine = crate::engine::Engine::for_tests(std::path::PathBuf::from(
            std::env::var("ORGTREE_ORGINBOX_TEST_ROOT").expect("owned engine root"),
        ));
        let mgr = deadpool_postgres::Manager::from_config(cfg, NoTls, deadpool_postgres::ManagerConfig { recycling_method: deadpool_postgres::RecyclingMethod::Fast });
        Arc::get_mut(&mut engine).unwrap().db = deadpool_postgres::Pool::builder(mgr).max_size(4).runtime(deadpool_postgres::Runtime::Tokio1).build().unwrap();
        engine.orgs.insert(crate::orgs::provisional(org, "pic-engine".into(), "pic-engine".into(), "Pic".into()));
        let row = HubThread {
            id: "t-9".into(), with: "alex.3f9c2a".into(), thread: "pictures".into(), open: true, rev: 1,
            created_by: Some("alex.3f9c2a".into()), created_at: None, state_by: Some("alex.3f9c2a".into()), state_at: None,
            active_at: None, peer_owner: None, picture: None,
        };
        hub_threads::hear_news(&engine, org, "star", "pic-engine.user.ce07d8", &[News::Is(row)], None).await.unwrap();
        let held = c.query_one("SELECT peer, hub_ref FROM ot.hub_threads WHERE org_id = $1 AND hub = 'star' AND name = 'pictures'", &[&org]).await.unwrap();
        let (peer, hub_ref): (String, String) = (held.get(0), held.get(1));
        let meta = |n: u64| PictureMeta { revision: format!("{n:020}-{}", "0".repeat(32)), sha256: None, width: 0, height: 0, bytes: 0 };
        let stored = |c: tokio_postgres::Client| async move {
            c.query_one("SELECT picture_meta->>'revision' FROM ot.hub_threads WHERE org_id = $1 AND hub = 'star' AND name = 'pictures'", &[&org])
                .await.unwrap().get::<_, Option<String>>(0)
        };
        cache_picture(&engine, org, "star", &peer, "pictures", &hub_ref, "", &meta(2), None)
            .await
            .expect("a newer picture's metadata is stored, not refused by the database");
        let (c2, conn2) = url.parse::<tokio_postgres::Config>().unwrap().connect(NoTls).await.unwrap();
        tokio::spawn(async move { let _ = conn2.await; });
        assert_eq!(stored(c2).await.as_deref(), Some(meta(2).revision.as_str()), "the first metadata lands on the row");
        cache_picture(&engine, org, "star", &peer, "pictures", &hub_ref, "", &meta(1), None).await.expect("an older one is not an error either");
        cache_picture(&engine, org, "star", &peer, "pictures", &hub_ref, "", &meta(3), None).await.expect("and a newer one");
        let (c3, conn3) = url.parse::<tokio_postgres::Config>().unwrap().connect(NoTls).await.unwrap();
        tokio::spawn(async move { let _ = conn3.await; });
        assert_eq!(stored(c3).await.as_deref(), Some(meta(3).revision.as_str()), "an older revision never replaces a newer one; a newer one does");
    }
}

#[cfg(test)]
#[path = "thread_follow_tests.rs"]
mod follow_tests;
