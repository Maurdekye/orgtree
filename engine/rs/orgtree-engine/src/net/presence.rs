//! Busy presence (Mail hub 2.3.0; user 2026-10-30 23:03Z, docket
//! org-presence-busy-orange-when-no-org-inbox-holde): each org tells the hubs
//! it is connected to whether it is busy (`POST /api/presence {busy, dnd}`):
//! online, but none of its org-mailbox holders can start a turn
//! (`orginbox::busy`), and whether its outside mail is set to Do not disturb
//! (`dnd`, a part of busy; user 2026-10-31 08:51Z, `presence_of`). The
//! network pass (every 3 s, or at once on a kick)
//! works it out and says it when it changed, the first time on a connection
//! (the hub keeps it in memory only, so a connection that went down says it
//! again), and after `REFRESH`. A hub older than 2.3.0 answers 404 and is not
//! asked again until its connection comes back.
//!
//! Last active (Mail hub 2.6.0; docket hubchat-last-seen-time-for-orgs-people-and-indep,
//! USER 2026-11-24 11:44Z me20294def375 and med2518611a95 "last seen should
//! basically be the org sending a "last seen" event every time an agent with
//! an org inbox audience's turn ends"): the same post carries `active`, one
//! of the agents in charge of the org mailbox is mid-turn now, and
//! `active_at`, when they last finished a turn (`last_active`). In charge
//! (`orginbox::in_charge`): the live agent holders, and for a project holder
//! the live agents whose armed fair_queue listener targets it. A turn of one
//! of them starting or ending kicks the pass at once (`turn_edge`, from the
//! agent's runtime publish), so every turn end is said: turn ends between two
//! passes are said together, with the newest end. Posts are serialized (one
//! pass at a time); a failed post leaves `Said` as it was, so the next pass
//! says the current state again if it differs, and the refresh repeats the
//! whole body. The body carries this engine's `now`, so the hub corrects
//! its clock.
//!
//! The time never goes back (@coordinator-opus 2026-11-24 13:27Z, on USER
//! med2518611a95: each turn end is an event; a time said is never unsaid):
//! a per-org high-water mark kept in `ot.orgs.net` (`last_active_at`,
//! `orginbox::raise_last_active`) is raised by each newer end and never
//! lowered or cleared, so a holder change, a retirement or a revoked
//! audience leaves it, and an engine restart keeps it. Turns the engine's
//! start-up recovery closed are no turn ends (`orginbox::last_turn_ends`).
//! A weak link's send raises the same mark (`orginbox::weak_sent`, USER
//! 2026-11-25 meb7815aff52d) and kicks the pass; it never makes the org
//! active now (a weak link is never in charge).
//! Only hubs that list the feature `last_active` (read from `/healthz` once
//! per connection and again at each refresh) get the three fields, and turn edges kick the pass only
//! for orgs with such a hub: older hubs keep exactly today's traffic.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use super::{connected, request, Part, HTTP};
use crate::engine::Engine;

/// How long an unchanged busy stands before it is said again: the hub keeps
/// it in memory only, so one that restarted unnoticed hears it within this.
pub(crate) const REFRESH: Duration = Duration::from_secs(5 * 60);

/// What an org says to a hub.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Says {
    pub(crate) busy: bool,
    /// its outside mail set to Do not disturb (a part of busy)
    pub(crate) dnd: bool,
    /// an agent in charge of its org mailbox is mid-turn (Mail hub 2.6.0)
    pub(crate) active: bool,
    /// when those agents last finished a turn, unix milliseconds; None: none
    /// of them ever did (Mail hub 2.6.0)
    pub(crate) active_at: Option<i64>,
}

/// What an org last told one hub.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Said {
    pub(crate) says: Says,
    pub(crate) at: Instant,
    /// the hub answered 404: older than Mail hub 2.3.0
    pub(crate) unsupported: bool,
}

/// Cached `/healthz` features for one `(org_id, hub_id)` together with the hub
/// address and version reported when they were read.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct CachedFeatures {
    pub(crate) features: Features,
    pub(crate) at: Instant,
    pub(crate) addr: String,
    pub(crate) version: Option<String>,
    /// the hub's own id (`/healthz` `hub_id`), when it reported one (Mail hub feeds, K18/K19)
    pub(crate) hub_id: Option<String>,
}

/// Generation-guarded cache of `/healthz` features per `(org_id, hub_id)`.
/// Reads, invalidations, and publications all share one synchronous mutex so a
/// pre-invalidation `/healthz` response can never publish or be read after an
/// invalidation or disconnect completes.
#[derive(Default)]
struct FeatureCache {
    generation: u64,
    entries: HashMap<(i64, String), CachedFeatures>,
}

/// Outcome of attempting to publish a `/healthz` read under `FeatureCache`.
enum PublishOutcome {
    /// An invalidation or disconnect bumped `generation` before publication; nothing was written.
    Stale,
    /// Generation still matched; cache updated atomically under the same lock.
    Published {
        known: Option<Features>,
        news: bool,
    },
}

/// What each org last told each hub: (org id, hub id) → `Said`; whether each
/// hub lists `last_active` (read once per connection); and which agents are
/// in charge of an org mailbox now (agent id → org id) for orgs with such a
/// hub, as the last pass found them: their turns starting and ending kick
/// the pass.
#[derive(Default)]
pub(crate) struct State {
    said: papaya::HashMap<(i64, String), Said>,
    /// Synchronized `(org id, hub id) → CachedFeatures` and invalidation generation counter
    features: Mutex<FeatureCache>,
    in_charge: papaya::HashMap<i64, i64>,
    /// Hub threads (Mail hub 2.8.0 `client_kinds`): (org id, hub id) → the live `active: true`
    /// `(with, thread, hub_ref)` set last accepted by that hub
    thread_live_said: papaya::HashMap<(i64, String), std::sync::Arc<std::collections::BTreeSet<crate::domain::hub_threads::ThreadKey>>>,
    /// Hub threads (Mail hub 2.8.0 `client_kinds`): (org id, hub id) → `(with, thread, hub_ref) -> active_at`
    /// timestamps already acknowledged by that hub on the current connection (cleared in `forget` on reconnect)
    thread_acked: papaya::HashMap<(i64, String), std::sync::Arc<std::collections::BTreeMap<crate::domain::hub_threads::ThreadKey, chrono::DateTime<chrono::Utc>>>>,
    /// Hub threads (Mail hub 2.8.0 `client_kinds`): individual entries quarantined after returning HTTP 422 alone
    /// (kept strictly separate from `thread_acked`; expires after `REFRESH` or `forget`)
    thread_refused_entries: papaya::HashMap<(i64, String), std::sync::Arc<std::collections::BTreeMap<crate::domain::hub_threads::ThreadKey, Instant>>>,
    /// Hub threads (Mail hub 2.8.0 `client_kinds`): last whole-page payload that returned HTTP 422 and when,
    /// preventing tight 3 s retry loops while keeping `thread_acked` and `thread_live_said` untouched
    thread_refused_page: papaya::HashMap<(i64, String), (Value, Instant)>,
    /// agent id → org id: the agents whose turns move what an org says of its hub threads (a thread's binder, a
    /// worker holding a thread's job), as the last pass found them
    thread_agents: papaya::HashMap<i64, i64>,
    /// Test-only queue of `(entered, release)` barriers to pause `hub_features_known`
    /// after `/healthz` has been read and immediately before cache publication.
    #[cfg(test)]
    pub(super) pause_before_publish: std::sync::Mutex<
        std::collections::VecDeque<(std::sync::Arc<tokio::sync::Notify>, std::sync::Arc<tokio::sync::Notify>)>,
    >,
}

impl State {
    #[cfg(test)]
    #[nolog]
    pub(super) async fn maybe_pause_before_publish(&self) {
        let pair = self.pause_before_publish.lock().unwrap_or_else(|e| e.into_inner()).pop_front();
        if let Some((entered, release)) = pair {
            entered.notify_one();
            release.notified().await;
        }
    }

    /// What this hub last said it can do, when it was read on this connection (None: not read yet). Read
    /// from memory alone: the feed's hub rows tell the desktop (`net::block`), and nothing is asked for it.
    #[nolog]
    pub(crate) fn features_read(&self, org_id: i64, hub_id: &str) -> Option<Features> {
        let cache = self.features.lock().unwrap_or_else(|e| e.into_inner());
        cache.entries.get(&(org_id, hub_id.to_string())).map(|c| c.features)
    }

    /// The hub's own id as its `/healthz` reported it with the features read on this connection (None: not read
    /// yet, or the hub reports none). Hub feeds name a hub by it (K18 mentions, K19 links).
    #[nolog]
    pub(crate) fn hub_id_read(&self, org_id: i64, hub_id: &str) -> Option<String> {
        let cache = self.features.lock().unwrap_or_else(|e| e.into_inner());
        cache.entries.get(&(org_id, hub_id.to_string())).and_then(|c| c.hub_id.clone())
    }

    /// Snapshot the current invalidation generation and cached entry under the feature mutex.
    /// Returns `(gen_before, cached, fresh)` where `fresh` is true when the cached entry can be
    /// served without re-probing `/healthz`.
    #[nolog]
    fn begin_feature_read(&self, key: &(i64, String), now: Instant) -> (u64, Option<CachedFeatures>, bool) {
        let cache = self.features.lock().unwrap_or_else(|e| e.into_inner());
        let cached = cache.entries.get(key).cloned();
        let fresh = !features_due(cached.as_ref().map(|c| (true, c.at)), now);
        (cache.generation, cached, fresh)
    }

    /// Atomically validate `gen_before` and publish a `/healthz` read under the feature mutex.
    /// If any invalidation or disconnect bumped `cache.generation` since `begin_feature_read`, nothing is
    /// written and `PublishOutcome::Stale` is returned.
    #[nolog]
    fn publish_feature_read(
        &self,
        key: &(i64, String),
        addr: &str,
        gen_before: u64,
        began: Option<&CachedFeatures>,
        read: Option<Features>,
        read_version: Option<String>,
        read_hub_id: Option<String>,
        now: Instant,
    ) -> PublishOutcome {
        let mut cache = self.features.lock().unwrap_or_else(|e| e.into_inner());
        if cache.generation != gen_before {
            return PublishOutcome::Stale;
        }
        // Another read of the same hub may have finished while this one waited (review 2026-12-04, @threads-astra):
        // what is in the cache NOW is what this read replaces or keeps, not what was there when it began.
        let current = cache.entries.get(key).cloned();
        let (known, write) = after_features(
            began.map(|c| (c.features, c.at)),
            current.as_ref().map(|c| (c.features, c.at)),
            read,
            now,
        );
        if let Some((f, at)) = write {
            let (version, hub_id) = if read.is_some() {
                (read_version, read_hub_id)
            } else {
                (current.as_ref().and_then(|c| c.version.clone()), current.as_ref().and_then(|c| c.hub_id.clone()))
            };
            cache.entries.insert(
                key.clone(),
                CachedFeatures { features: f, at, addr: addr.to_string(), version, hub_id },
            );
        }
        let news = features_news(current.as_ref().map(|c| c.features), read);
        PublishOutcome::Published { known, news }
    }

    /// The org's connection to this hub went down: say it again once it is
    /// back (a hub that restarted has forgotten it), and read its features
    /// again (it may have been upgraded meanwhile).
    #[nolog]
    pub(crate) fn forget(&self, org_id: i64, hub_id: &str) {
        let key = (org_id, hub_id.to_string());
        {
            let mut cache = self.features.lock().unwrap_or_else(|e| e.into_inner());
            cache.generation = cache.generation.wrapping_add(1);
            cache.entries.remove(&key);
        }
        self.said.pin().remove(&key);
        self.thread_live_said.pin().remove(&key);
        self.thread_acked.pin().remove(&key);
        self.thread_refused_entries.pin().remove(&key);
        self.thread_refused_page.pin().remove(&key);
    }

    /// A hub at `addr` reported a new version in `set_roster` without disconnecting.
    /// Invalidate cached presence & feature state for every org connected to `addr` so
    /// subsequent checks re-probe `/healthz` immediately instead of waiting for `REFRESH`.
    /// Always advances `cache.generation` (including on first version observation) so no
    /// pre-observation `/healthz` read can overwrite a retained entry or publish stale features.
    /// When `had_prev_version` is false (first version observation), entries already read from
    /// that exact `new_version` stay cached so cold start avoids a redundant `/healthz` probe.
    /// Returns true if any cached state was invalidated.
    #[nolog]
    pub(crate) fn invalidate_for_addr(
        &self,
        addr: &str,
        new_version: Option<&str>,
        parts: &[Part],
        had_prev_version: bool,
    ) -> bool {
        let (to_forget_presence, invalidated) = {
            let mut cache = self.features.lock().unwrap_or_else(|e| e.into_inner());
            cache.generation = cache.generation.wrapping_add(1);
            let mut keys: Vec<(i64, String)> = cache
                .entries
                .iter()
                .filter(|(_, c)| c.addr == addr)
                .map(|(k, _)| k.clone())
                .collect();
            for p in parts {
                for (hid, a) in &p.hubs {
                    if a == addr {
                        let k = (p.org_id, hid.clone());
                        if !keys.contains(&k) {
                            keys.push(k);
                        }
                    }
                }
            }
            if had_prev_version {
                for k in &keys {
                    cache.entries.remove(k);
                }
                (keys, true)
            } else {
                // First version observation (None -> Some(v)): invalidate any cached entry whose
                // recorded /healthz version differs (e.g., v1 -> v2 upgrade in place) while keeping
                // entries already read from `new_version` so cold start avoids a redundant `/healthz`.
                // `cache.generation` already advanced above, fencing any earlier overlapping read.
                let mismatched: Vec<(i64, String)> = keys
                    .into_iter()
                    .filter(|k| {
                        cache
                            .entries
                            .get(k)
                            .is_some_and(|c| c.version.as_deref() != new_version)
                    })
                    .collect();
                for k in &mismatched {
                    cache.entries.remove(k);
                }
                let invalidated = !mismatched.is_empty();
                (mismatched, invalidated)
            }
        };
        for key in to_forget_presence {
            self.said.pin().remove(&key);
            self.thread_live_said.pin().remove(&key);
            self.thread_acked.pin().remove(&key);
            self.thread_refused_entries.pin().remove(&key);
            self.thread_refused_page.pin().remove(&key);
        }
        invalidated
    }

    /// The agents whose turns move what `org_id` says of its hub threads are now `ids` (none: no hub of the org
    /// lists `threads`): the others of that org leave the map, other orgs' entries stay.
    #[nolog]
    pub(crate) fn set_thread_agents(&self, org_id: i64, ids: &[i64]) {
        let map = self.thread_agents.pin();
        let stale: Vec<i64> = map.iter().filter(|(id, org)| **org == org_id && !ids.contains(id)).map(|(id, _)| *id).collect();
        for id in stale {
            map.remove(&id);
        }
        for id in ids {
            map.insert(*id, org_id);
        }
    }

    /// Whether the agent's turns move what its org says of a hub thread.
    #[nolog]
    pub(crate) fn moves_thread(&self, agent_id: i64) -> bool {
        self.thread_agents.pin().contains_key(&agent_id)
    }

    /// The agents in charge of `org_id`'s org mailbox are now `ids` (none:
    /// the org has no hub with `last_active`): the others of that org leave
    /// the map, other orgs' entries stay.
    #[nolog]
    pub(crate) fn set_in_charge(&self, org_id: i64, ids: &[i64]) {
        let map = self.in_charge.pin();
        let stale: Vec<i64> = map.iter().filter(|(id, org)| **org == org_id && !ids.contains(id)).map(|(id, _)| *id).collect();
        for id in stale {
            map.remove(&id);
        }
        for id in ids {
            map.insert(*id, org_id);
        }
    }

    /// Whether the agent is in charge of an org mailbox (tests and turn_edge).
    #[nolog]
    pub(crate) fn is_in_charge(&self, agent_id: i64) -> bool {
        self.in_charge.pin().contains_key(&agent_id)
    }
}

/// Whether to tell the hub now: never told on this connection, changed (busy,
/// DND, active or the last turn end), or told `REFRESH` ago; never a hub
/// older than busy.
#[nolog]
pub(crate) fn due(last: Option<Said>, says: Says, now: Instant) -> bool {
    match last {
        None => true,
        Some(s) if s.unsupported => false,
        Some(s) => s.says != says || now.saturating_duration_since(s.at) >= REFRESH,
    }
}

/// From each agent in charge of the org mailbox: whether it is mid-turn now,
/// and when its last finished turn ended (unix ms): the org is active while
/// any of them is mid-turn, and was last active at the newest of those ends
/// (an agent still running keeps it active while another's end moves the
/// time on).
#[nolog]
pub(crate) fn last_active(agents: &[(bool, Option<i64>)]) -> (bool, Option<i64>) {
    (agents.iter().any(|a| a.0), agents.iter().filter_map(|a| a.1).max())
}

/// What a hub is told: all of it for a hub that lists `last_active`; busy and
/// DND alone for an older one, so its traffic stays as it was.
#[nolog]
pub(crate) fn for_hub(says: Says, last_active: bool) -> Says {
    if last_active { says } else { Says { active: false, active_at: None, ..says } }
}

/// Whether the agent is mid-turn: its live runtime view (what the chart
/// shows), not a turn row an engine stop may have left open.
#[nolog]
pub(crate) fn running(engine: &Engine, agent_id: i64) -> bool {
    engine.agents.get(agent_id).is_some_and(|h| h.view.load().get("busy").and_then(Value::as_bool).unwrap_or(false))
}

/// An agent's runtime view changed (`runtime::actor` publish): when its turn
/// started or ended (`busy` flipped) and it is in charge of the org mailbox
/// of an org with a hub that lists `last_active`, run the network pass at
/// once, so the org says it (USER med2518611a95).
#[nolog]
pub(crate) fn turn_edge(engine: &Engine, agent_id: i64, old: &Value, new: &Value) {
    // also the turns of a hub thread's binder and of a worker holding a thread's job: they move the thread's
    // "active now" (USER 2026-12-03 m3bdf028e3871, plan section 6)
    if old.get("busy") != new.get("busy") && (engine.net.presence.is_in_charge(agent_id) || engine.net.presence.moves_thread(agent_id)) {
        super::kick(engine);
    }
}

/// What an org says to its hubs, from its settings and whether its org-mailbox
/// holders are busy (`orginbox::busy`): (busy, dnd). Do not disturb is its
/// outside mail's mode, `orginbox::mode` "dnd" (a closed inbox is not DND and
/// keeps today's presence, coordinator 2026-10-31 09:00Z). A DND org is busy
/// too, so a hub or client that knows busy but not DND shows it busy.
#[nolog]
pub(crate) fn presence_of(settings: &Value, holders_busy: bool) -> (bool, bool) {
    let dnd = crate::domain::orginbox::mode(settings) == "dnd";
    (holders_busy || dnd, dnd)
}

/// Whether the org is busy now, whether its outside mail is set to Do not
/// disturb (its settings also say whether several may hold its org mailbox),
/// and, when one of its hubs lists `last_active`, whether and when it was
/// last active. Notes the agents in charge, so their turns kick the pass.
#[logged]
async fn org_presence(engine: &Engine, org_id: i64, any_last_active: bool) -> anyhow::Result<Says> {
    let client = engine.db.get().await?;
    let raw: Value = client.query_one("SELECT settings FROM ot.orgs WHERE id = $1", &[&org_id]).await?.get(0);
    let multi = crate::feed::groups::effective_settings(&raw, &engine.settings.defaults())["org_inbox_multi_holder"].as_bool().unwrap_or(false);
    let holders_busy = crate::domain::orginbox::busy(&**client, org_id, multi).await?;
    let (busy, dnd) = presence_of(&raw, holders_busy);
    if !any_last_active {
        engine.net.presence.set_in_charge(org_id, &[]);
        return Ok(Says { busy, dnd, ..Says::default() });
    }
    let ids = crate::domain::orginbox::in_charge(&**client, org_id, multi).await?;
    engine.net.presence.set_in_charge(org_id, &ids);
    // the flags first, then the ends: a turn ending in between is said as
    // still running with its end, never as idle with the end before it
    let flags: Vec<bool> = ids.iter().map(|id| running(engine, *id)).collect();
    let ends = crate::domain::orginbox::last_turn_ends(&**client, &ids).await?;
    let agents: Vec<(bool, Option<i64>)> =
        ids.iter().zip(flags).map(|(id, run)| (run, ends.iter().find(|e| e.0 == *id).and_then(|e| e.1).map(|t| t.timestamp_millis()))).collect();
    let (active, newest) = last_active(&agents);
    // never back: the org's mark, raised by a newer end
    let newest = newest.and_then(chrono::DateTime::<chrono::Utc>::from_timestamp_millis);
    let mark = crate::domain::orginbox::raise_last_active(&**client, org_id, newest).await?;
    Ok(Says { busy, dnd, active, active_at: mark.map(|t| t.timestamp_millis()) })
}

/// The body of the post: busy and dnd as ever; for a hub that lists
/// `last_active` (Mail hub 2.6.0) also active, active_at and this engine's
/// clock now (the hub moves active_at onto its own clock by the difference).
#[nolog]
pub(crate) fn body(net_slug: &str, says: Says, last_active: bool, now: chrono::DateTime<chrono::Utc>) -> Value {
    if !last_active {
        return json!({ "slug": net_slug, "busy": says.busy, "dnd": says.dnd });
    }
    let at = says.active_at.and_then(chrono::DateTime::<chrono::Utc>::from_timestamp_millis).map(crate::util::iso);
    json!({ "slug": net_slug, "busy": says.busy, "dnd": says.dnd, "active": says.active, "active_at": at, "now": crate::util::iso(now) })
}

/// How long a pass waits on a hub's `/healthz` for its features: short, so a
/// hub that can't be read never holds the serialized pass for long
/// (@coordinator-opus 2026-11-24 13:47Z, R5).
pub(crate) const FEATURES_TIMEOUT: Duration = Duration::from_secs(2);

/// Whether the cached answer on a hub's features is to be read again: never
/// read on this connection, or read `REFRESH` ago (a hub upgraded in place
/// while the connection stayed up; R2).
#[nolog]
pub(crate) fn features_due(cached: Option<(bool, Instant)>, now: Instant) -> bool {
    cached.is_none_or(|(_, at)| now.saturating_duration_since(at) >= REFRESH)
}

/// What a read of the features leaves (`read`: None when `/healthz` could
/// not be read): the answer, and what to cache. A failed read keeps the
/// cached answer until the next refresh; with none cached the hub counts as
/// without the feature, and the next pass reads again.
#[nolog]
pub(crate) fn after_read(cached: Option<(bool, Instant)>, read: Option<bool>, now: Instant) -> (bool, Option<(bool, Instant)>) {
    match (read, cached) {
        (Some(yes), _) => (yes, Some((yes, now))),
        (None, Some((yes, _))) => (yes, Some((yes, now))),
        (None, None) => (false, None),
    }
}

/// Whether the hub lists `last_active` (Mail hub 2.6.0): read from its
/// `/healthz` once per connection (`State::forget` clears it) and again at
/// each `REFRESH`, waiting `FEATURES_TIMEOUT` at most (`after_read`).
#[logged]
pub(crate) async fn hub_last_active(engine: &Engine, org_id: i64, hub_id: &str, addr: &str) -> bool {
    hub_features(engine, org_id, hub_id, addr).await.last_active
}

/// What a hub's `/healthz` lists of the features this client asks about.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Features {
    /// `last_active` (Mail hub 2.6.0)
    pub last_active: bool,
    /// `threads` (Mail hub 2.7.0): named side conversations (`net/threads.rs`)
    pub threads: bool,
    /// `client_kinds` (Mail hub 2.8.0): symmetric client kinds (`agent/org` register, `thread_active` last seen)
    pub client_kinds: bool,
    /// `thread_pictures` (Mail hub 2.8.0+): optional square PNG picture per hub thread
    pub thread_pictures: bool,
    /// `reactions` (Mail hub 2.9.0): plain message reactions & sync (`net/reactions.rs`)
    pub reactions: bool,
    /// `cancel_send` (Mail hub 2.9.0): unsend unread messages & cancel-aware polling (`net/cancels.rs`)
    pub cancel_send: bool,
    /// `offline` (Mail hub 2.10.1): immediate graceful-shutdown presence signal (`POST /api/offline`)
    pub offline: bool,
    /// `feeds` (Mail hub 2.11.0): open boards on the hub (`net/feeds.rs`, `domain::hub_feeds`)
    pub feeds: bool,
    /// `message_copies_v1` (multi-hub delivery): a message and a thread may be on this hub and others. Not in
    /// `names`: nothing on screen depends on it
    pub message_copies: bool,
    /// `max_feed_history` beside `feeds` (contract A1): the hub's cap on posts per read; None: not reported,
    /// which is unknown, never a value of the client's own
    pub max_feed_history: Option<u32>,
}

impl Features {
    /// The features as the hub's `/healthz` names them, those the engine acts on: a hub row of the feed
    /// carries them once they were read, so the desktop can say beforehand that a hub has no threads.
    #[nolog]
    pub(crate) fn names(self) -> Vec<&'static str> {
        [(self.last_active, "last_active"), (self.threads, "threads"), (self.client_kinds, "client_kinds"), (self.thread_pictures, "thread_pictures"), (self.reactions, "reactions"), (self.cancel_send, "cancel_send"), (self.offline, "offline"), (self.feeds, "feeds")]
            .into_iter()
            .filter(|f| f.0)
            .map(|f| f.1)
            .collect()
    }
}

/// The hub's features, read from its `/healthz` once per connection (`State::forget` clears them) and again at
/// each `REFRESH`, waiting `FEATURES_TIMEOUT` at most. None: never read on this connection and unreadable now
/// (`after_read`'s rule: a failed read keeps the cached answer until the next refresh). The poller must know
/// the difference: it never polls a hub plainly while the hub may have threads (`threads::Asker`).
#[logged]
pub(crate) async fn hub_features_known(engine: &Engine, org_id: i64, hub_id: &str, addr: &str) -> Option<Features> {
    let key = (org_id, hub_id.to_string());
    for attempt in 0..3 {
        let now = Instant::now();
        // `features_due` and `after_read` judge by the time of the read alone
        let (gen_before, cached, fresh) = engine.net.presence.begin_feature_read(&key, now);
        if fresh {
            return cached.map(|c| c.features);
        }
        let asked_ms = chrono::Utc::now().timestamp_millis();
        let token = engine.net.tokens.token_fingerprint(engine, addr);
        let health = super::transport::healthz_for(engine, addr, FEATURES_TIMEOUT).await;
        let answered_ms = chrono::Utc::now().timestamp_millis();
        let (read, read_version, read_hub_id) = match &health {
            Some(health) => {
                if let Some((off, true)) = super::record_clock_offset(engine, addr, health["now"].as_i64(), (asked_ms + answered_ms) / 2) {
                    if let Ok(c) = engine.db.get().await {
                        let _ = super::persist_clock_offset(&**c, org_id, hub_id, off).await;
                    }
                }
                let ver = health["version"].as_str().filter(|v| !v.is_empty()).map(str::to_string);
                (Some(features_of(health)), ver, hub_id_of(health))
            }
            None => (None, None, None),
        };
        #[cfg(test)]
        engine.net.presence.maybe_pause_before_publish().await;
        // Generation check and cache update execute atomically under the feature mutex so a
        // pre-invalidation `/healthz` response can never publish after invalidation completes.
        match engine.net.presence.publish_feature_read(
            &key,
            addr,
            gen_before,
            cached.as_ref(),
            read,
            read_version,
            read_hub_id,
            Instant::now(),
        ) {
            PublishOutcome::Stale => {
                if attempt < 2 {
                    continue;
                }
                return None;
            }
            PublishOutcome::Published { known, news } => {
                // the hub's signing key, for copies of one message through several hubs
                if let Some(health) = &health {
                    super::payload::live::observe(engine, org_id, hub_id, addr, health, token).await;
                }
                // its short name, for feed mentions: the feeds' rows and the hub rows carry it
                let renamed = match &health {
                    Some(health) => super::feeds::keep_hub_name(engine, org_id, hub_id, health).await,
                    None => false,
                };
                if renamed {
                    crate::changes::notify_id(engine, org_id, vec![crate::changes::Change::Net, crate::changes::Change::OrgInbox]);
                }
                // the feed's hub rows carry them (`net::block`): the desktop reads again when they are first known or have
                // changed, and hears nothing of a refresh that says the same
                if news {
                    crate::changes::notify_id(engine, org_id, vec![crate::changes::Change::Net]);
                }
                return known;
            }
        }
    }
    None
}

/// What a read of a hub's features leaves: the answer, and what to write to the cache (None: leave it).
/// `began`: the entry when the read began; `current`: the entry now. A read that succeeded is written. A read
/// that failed keeps the cached answer until the next refresh (`after_read`'s rule) only when nobody wrote
/// since it began: a newer entry stays as it is, and is the answer.
#[nolog]
pub(crate) fn after_features(began: Option<(Features, Instant)>, current: Option<(Features, Instant)>, read: Option<Features>, now: Instant) -> (Option<Features>, Option<(Features, Instant)>) {
    match (read, current) {
        (Some(f), _) => (Some(f), Some((f, now))),
        (None, Some(c)) if began.is_some_and(|b| b.1 == c.1) => (Some(c.0), Some((c.0, now))),
        (None, c) => (c.map(|c| c.0), None),
    }
}

/// What a hub's `/healthz` answer lists of the features this client asks about.
#[nolog]
pub(crate) fn features_of(health: &Value) -> Features {
    let lists = |name: &str| health["features"].as_array().is_some_and(|f| f.iter().any(|x| x == name));
    let feeds = lists("feeds");
    Features {
        last_active: lists("last_active"),
        threads: lists("threads"),
        client_kinds: lists("client_kinds"),
        thread_pictures: lists("thread_pictures"),
        reactions: lists("reactions"),
        cancel_send: lists("cancel_send"),
        offline: lists("offline"),
        feeds,
        message_copies: lists("message_copies_v1"),
        max_feed_history: if feeds { health["max_feed_history"].as_u64().filter(|n| *n > 0).and_then(|n| u32::try_from(n).ok()) } else { None },
    }
}

/// The hub's own id in its `/healthz` answer.
#[nolog]
pub(crate) fn hub_id_of(health: &Value) -> Option<String> {
    health["hub_id"].as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string)
}

/// Is what a hub just said of its features news to the feed: read now, and not what was known before?
#[nolog]
pub(crate) fn features_news(cached: Option<Features>, read: Option<Features>) -> bool {
    read.is_some() && read != cached
}

/// `hub_features_known`, a hub that cannot be read counting as one without the features.
#[logged]
pub(crate) async fn hub_features(engine: &Engine, org_id: i64, hub_id: &str, addr: &str) -> Features {
    hub_features_known(engine, org_id, hub_id, addr).await.unwrap_or_default()
}

/// Bounded pages per hub per network pass so large timestamp backlogs drain without starving sibling hubs.
const MAX_THREAD_PAGES_PER_PASS: usize = 8;

/// Bounded bisection probes after an HTTP 422 on `thread_active` so valid entries in the same batch still
/// succeed without unbounded network traffic.
const MAX_422_PROBES: usize = 16;

/// Helper: post a `POST /api/presence` carrying `thread_active` for `entries`.
#[logged]
async fn post_thread_entries(
    engine: &Engine,
    p: &Part,
    addr: &str,
    says: Says,
    last_active: bool,
    entries: &[crate::domain::hub_threads::PageEntry],
) -> anyhow::Result<reqwest::Response> {
    let clock_now = chrono::Utc::now();
    let mut post = body(&p.net_slug, says, last_active, clock_now);
    post["thread_active"] = crate::domain::hub_threads::thread_active_payload(entries);
    if post.get("now").is_none() {
        post["now"] = json!(crate::util::iso(clock_now));
    }
    request(
        engine,
        &[p.org_id],
        HTTP.post(format!("{addr}/api/presence"))
            .timeout(Duration::from_secs(10))
            .header("X-Org-Auth", p.auth())
            .json(&post),
    )
    .await
}

/// Merge newly acknowledged timestamps from `entries` into `thread_acked` for `key`.
#[nolog]
fn record_acked_entries(
    engine: &Engine,
    key: &(i64, String),
    entries: &[crate::domain::hub_threads::PageEntry],
) {
    let mut next_acked = engine
        .net
        .presence
        .thread_acked
        .pin()
        .get(key)
        .map(|a| (**a).clone())
        .unwrap_or_default();
    let mut changed = false;
    for e in entries {
        if let Some(at) = e.active_at {
            let tk = e.key();
            next_acked
                .entry(tk)
                .and_modify(|prev| {
                    if at > *prev {
                        *prev = at;
                        changed = true;
                    }
                })
                .or_insert_with(|| {
                    changed = true;
                    at
                });
        }
    }
    if changed {
        engine.net.presence.thread_acked.pin().insert(key.clone(), std::sync::Arc::new(next_acked));
    }
}

/// Quarantine one individually refused `ThreadKey` in `thread_refused_entries` (never in `thread_acked`).
#[nolog]
fn record_refused_entry(
    engine: &Engine,
    key: &(i64, String),
    tk: crate::domain::hub_threads::ThreadKey,
    now: Instant,
) {
    let mut map = engine
        .net
        .presence
        .thread_refused_entries
        .pin()
        .get(key)
        .map(|m| (**m).clone())
        .unwrap_or_default();
    map.insert(tk, now);
    engine.net.presence.thread_refused_entries.pin().insert(key.clone(), std::sync::Arc::new(map));
}

/// Isolate a batch that returned HTTP 422: never advance `thread_acked` or `thread_live_said` for refused
/// entries. When live entries alone succeed (or there are no live entries), bisect the inactive entries
/// (carrying live entries on every post so replacement semantics never clear live state) to deliver all
/// valid entries and quarantine only offending entries in `thread_refused_entries`. Returns `true` if at
/// least one presence post succeeded (2xx), `false` if the whole page remained refused.
#[logged]
async fn isolate_422_page(
    engine: &Engine,
    p: &Part,
    key: &(i64, String),
    addr: &str,
    says: Says,
    last_active: bool,
    page: &crate::domain::hub_threads::ThreadActivePage,
    now: Instant,
) -> bool {
    let live_entries: Vec<_> = page.entries.iter().filter(|e| e.active).cloned().collect();
    let inactive_entries: Vec<_> = page.entries.iter().filter(|e| !e.active).cloned().collect();
    let mut probes = 0usize;
    let mut any_ok = false;

    if !live_entries.is_empty() {
        if inactive_entries.is_empty() {
            return false;
        }
        probes += 1;
        match post_thread_entries(engine, p, addr, says, last_active, &live_entries).await {
            Ok(r) if r.status().is_success() => {
                any_ok = true;
                let live_keys: std::collections::BTreeSet<_> = live_entries.iter().map(|e| e.key()).collect();
                engine.net.presence.said.pin().insert(key.clone(), Said { says, at: now, unsupported: false });
                engine.net.presence.thread_live_said.pin().insert(key.clone(), std::sync::Arc::new(live_keys));
                record_acked_entries(engine, key, &live_entries);
                engine.net.presence.thread_refused_page.pin().remove(key);
            }
            _ => return false,
        }
    } else if inactive_entries.len() <= 1 {
        if let Some(only) = inactive_entries.first() {
            record_refused_entry(engine, key, only.key(), now);
        }
        return false;
    }

    let mut stack: Vec<Vec<crate::domain::hub_threads::PageEntry>> = Vec::new();
    if inactive_entries.len() == 1 {
        record_refused_entry(engine, key, inactive_entries[0].key(), now);
        return any_ok;
    }
    let mid = inactive_entries.len() / 2;
    stack.push(inactive_entries[mid..].to_vec());
    stack.push(inactive_entries[..mid].to_vec());

    while let Some(chunk) = stack.pop() {
        if chunk.is_empty() || probes >= MAX_422_PROBES {
            break;
        }
        probes += 1;
        let mut combined = live_entries.clone();
        combined.extend(chunk.iter().cloned());
        match post_thread_entries(engine, p, addr, says, last_active, &combined).await {
            Ok(r) if r.status().is_success() => {
                any_ok = true;
                engine.net.presence.said.pin().insert(key.clone(), Said { says, at: now, unsupported: false });
                if live_entries.is_empty() {
                    engine.net.presence.thread_live_said.pin().insert(key.clone(), std::sync::Arc::new(std::collections::BTreeSet::new()));
                }
                record_acked_entries(engine, key, &chunk);
                engine.net.presence.thread_refused_page.pin().remove(key);
            }
            Ok(r) if r.status().as_u16() == 422 => {
                if chunk.len() == 1 {
                    record_refused_entry(engine, key, chunk[0].key(), now);
                } else {
                    let m = chunk.len() / 2;
                    stack.push(chunk[m..].to_vec());
                    stack.push(chunk[..m].to_vec());
                }
            }
            _ => break,
        }
    }
    any_ok
}

/// Whether a `client_kinds` hub needs a `thread_active` post now: first post on this connection,
/// live `active: true` set changed, or at least one unacknowledged `our_active_at` timestamp is ready.
#[nolog]
pub(crate) fn thread_page_due(
    prev_live: Option<&std::collections::BTreeSet<crate::domain::hub_threads::ThreadKey>>,
    page: &crate::domain::hub_threads::ThreadActivePage,
) -> bool {
    prev_live != Some(&page.live) || page.unacked_count > 0
}

/// Tell each of these hubs (hub id, address, whether it lists `last_active`)
/// what the org says, when due.
#[logged]
pub(crate) async fn tell(engine: &Engine, p: &Part, hubs: &[(&str, &str, bool)], says: Says) {
    tell_with(engine, p, hubs, says, None, &std::collections::HashSet::new()).await
}

/// `tell`, and to each hub in `thread_hubs` (hubs that list `threads` and `client_kinds`) also the org's
/// per-thread last-seen and active state from `thread_report`: live threads first on every page, unacknowledged
/// `our_active_at` timestamps paged newest-first across bounded `MAX_OVERRIDES` posts, and repeated on
/// reconnect or refresh. Legacy `thread_status` is retired and never sent. Hubs outside `thread_hubs` get
/// exactly the plain presence body they always got.
#[logged]
pub(crate) async fn tell_with(
    engine: &Engine,
    p: &Part,
    hubs: &[(&str, &str, bool)],
    says: Says,
    thread_report: Option<&crate::domain::hub_threads::Report>,
    thread_hubs: &std::collections::HashSet<&str>,
) {
    for (hid, addr, last_active) in hubs {
        let key = (p.org_id, hid.to_string());
        let says = for_hub(says, *last_active);
        let now = Instant::now();
        let report = thread_report.filter(|_| thread_hubs.contains(*hid));
        if let Some(report) = report {
            let mut plain_fallback_needed = false;
            for page_idx in 0..MAX_THREAD_PAGES_PER_PASS {
                let acked = engine.net.presence.thread_acked.pin().get(&key).cloned().unwrap_or_default();
                let skipped: std::collections::BTreeSet<_> = engine
                    .net
                    .presence
                    .thread_refused_entries
                    .pin()
                    .get(&key)
                    .map(|m| {
                        m.iter()
                            .filter(|(_, at)| now.saturating_duration_since(**at) < REFRESH)
                            .map(|(k, _)| k.clone())
                            .collect()
                    })
                    .unwrap_or_default();
                let page = report.active_page_for_hub_excluding(hid, &acked, &skipped);
                let prev_live = engine.net.presence.thread_live_said.pin().get(&key).cloned();
                let moved = thread_page_due(prev_live.as_deref(), &page);
                let refused_cooldown = engine
                    .net
                    .presence
                    .thread_refused_page
                    .pin()
                    .get(&key)
                    .is_some_and(|(p_val, at)| *p_val == page.payload && now.saturating_duration_since(*at) < REFRESH);
                if refused_cooldown {
                    plain_fallback_needed = true;
                    break;
                }
                if !moved && !due(engine.net.presence.said.pin().get(&key).copied(), says, now) {
                    break;
                }
                let clock_now = chrono::Utc::now();
                let mut post = body(&p.net_slug, says, *last_active, clock_now);
                post["thread_active"] = page.payload.clone();
                if post.get("now").is_none() {
                    post["now"] = json!(crate::util::iso(clock_now));
                }
                let res = request(
                    engine,
                    &[p.org_id],
                    HTTP.post(format!("{addr}/api/presence"))
                        .timeout(Duration::from_secs(10))
                        .header("X-Org-Auth", p.auth())
                        .json(&post),
                )
                .await;
                match res {
                    Ok(r) if r.status().is_success() => {
                        engine.net.presence.said.pin().insert(key.clone(), Said { says, at: now, unsupported: false });
                        engine.net.presence.thread_live_said.pin().insert(key.clone(), std::sync::Arc::new(page.live));
                        engine.net.presence.thread_refused_page.pin().remove(&key);
                        if !page.sent_times.is_empty() {
                            let mut next_acked = (*acked).clone();
                            for (tk, at) in page.sent_times {
                                next_acked.entry(tk).and_modify(|prev| { if at > *prev { *prev = at; } }).or_insert(at);
                            }
                            engine.net.presence.thread_acked.pin().insert(key.clone(), std::sync::Arc::new(next_acked));
                        }
                        if !page.has_more {
                            break;
                        }
                        if page_idx + 1 == MAX_THREAD_PAGES_PER_PASS {
                            super::kick(engine);
                        }
                    }
                    Ok(r) if r.status() == reqwest::StatusCode::NOT_FOUND => {
                        engine.net.presence.said.pin().insert(key.clone(), Said { says, at: now, unsupported: true });
                        break;
                    }
                    // A hub that refuses a thread_active batch with HTTP 422 must NEVER advance
                    // `thread_acked` or `thread_live_said` for refused entries: isolate valid entries
                    // from offending ones, record refused cooldown separately, and keep plain presence moving.
                    Ok(r) if r.status().as_u16() == 422 => {
                        tracing::warn!(org = %p.slug, hub = %hid, "the hub refused what the org says of its threads");
                        let partial_ok = isolate_422_page(engine, p, &key, addr, says, *last_active, &page, now).await;
                        if !partial_ok {
                            engine.net.presence.thread_refused_page.pin().insert(key.clone(), (page.payload, now));
                            let plain = request(
                                engine,
                                &[p.org_id],
                                HTTP.post(format!("{addr}/api/presence"))
                                    .timeout(Duration::from_secs(10))
                                    .header("X-Org-Auth", p.auth())
                                    .json(&body(&p.net_slug, says, *last_active, chrono::Utc::now())),
                            )
                            .await;
                            if plain.is_ok_and(|r| r.status().is_success()) {
                                engine.net.presence.said.pin().insert(key.clone(), Said { says, at: now, unsupported: false });
                            }
                        }
                        break;
                    }
                    Ok(r) => {
                        tracing::warn!(org = %p.slug, hub = %hid, status = r.status().as_u16(), "the hub refused the org's busy");
                        break;
                    }
                    Err(e) => {
                        tracing::debug!(org = %p.slug, hub = %hid, error = %format!("{e:#}"), "could not tell the hub whether the org is busy");
                        break;
                    }
                }
            }
            if !plain_fallback_needed {
                continue;
            }
        }
        if !due(engine.net.presence.said.pin().get(&key).copied(), says, now) {
            continue;
        }
        let post = body(&p.net_slug, says, *last_active, chrono::Utc::now());
        let res = request(
            engine,
            &[p.org_id],
            HTTP.post(format!("{addr}/api/presence"))
                .timeout(Duration::from_secs(10))
                .header("X-Org-Auth", p.auth())
                .json(&post),
        )
        .await;
        match res {
            Ok(r) if r.status().is_success() => {
                engine.net.presence.said.pin().insert(key, Said { says, at: now, unsupported: false });
            }
            Ok(r) if r.status() == reqwest::StatusCode::NOT_FOUND => {
                engine.net.presence.said.pin().insert(key, Said { says, at: now, unsupported: true });
            }
            Ok(r) => tracing::warn!(org = %p.slug, hub = %hid, status = r.status().as_u16(), "the hub refused the org's busy"),
            Err(e) => tracing::debug!(org = %p.slug, hub = %hid, error = %format!("{e:#}"), "could not tell the hub whether the org is busy"),
        }
    }
}

/// Tell each connected hub of each org whether the org is busy (and, to a
/// hub that lists `last_active`, whether and when it was last active), when
/// due. Runs beside the pass, one run at a time (`net::beside`).
#[logged]
pub(super) async fn declare(engine: std::sync::Arc<Engine>) {
    let engine = &*engine;
    let parts = engine.net.parts.load_full();
    for p in parts.iter() {
        let mut hubs: Vec<(&str, &str, bool)> = Vec::new();
        // any hub with `threads`: compute local thread state (canvas dimming + local listening events);
        // hubs with both `threads` and `client_kinds` (Mail hub 2.8.0) receive `thread_active` on the wire
        let mut any_threads = false;
        let mut thread_active_hubs: std::collections::HashSet<&str> = std::collections::HashSet::new();
        for (hid, addr) in p.hubs.iter().filter(|(hid, _)| p.registered.contains(hid) && connected(engine, p.org_id, hid)) {
            let features = hub_features(engine, p.org_id, hid, addr).await;
            hubs.push((hid.as_str(), addr.as_str(), features.last_active));
            if features.threads {
                any_threads = true;
                if features.client_kinds {
                    thread_active_hubs.insert(hid.as_str());
                }
            }
        }
        if hubs.is_empty() {
            engine.net.presence.set_in_charge(p.org_id, &[]);
            engine.net.presence.set_thread_agents(p.org_id, &[]);
            continue;
        }
        let says = match org_presence(engine, p.org_id, hubs.iter().any(|h| h.2)).await {
            Ok(s) => s,
            Err(e) => {
                tracing::warn!(org = %p.slug, error = %format!("{e:#}"), "could not tell whether the org is busy");
                continue;
            }
        };
        // local listening + per-thread active/last-seen report for `client_kinds` hubs
        let thread_report = super::threads::status(engine, p, any_threads).await;
        tell_with(engine, p, &hubs, says, thread_report.as_deref(), &thread_active_hubs).await;
    }
}

#[cfg(test)]
#[path = "presence_tests.rs"]
mod tests;
