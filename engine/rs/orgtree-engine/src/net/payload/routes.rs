//! What each hub says of who can be reached there, for choosing hubs
//! (multi-hub-v1 section 2). Kept in memory per organization and hub, dropped
//! with its session, and never logged: the values only mean something to the
//! planner.
use super::*;
use orgtree_mailhub_routing::observations::{assign_browser_push, Browser, Observations, Receiver, Selectors};
use orgtree_mailhub_routing::{Mode, Plan, Planner, Progress, Rank, Route, Safety};
use std::collections::BTreeMap;
use std::time::Instant;

const DAY_MS: i64 = 86_400_000;
/// A hub that could not answer (a clock near midnight, too much to say) is asked again after this.
const PAUSE: Duration = Duration::from_secs(60);

static START: std::sync::LazyLock<Instant> = std::sync::LazyLock::new(Instant::now);

#[nolog]
fn now_ms() -> u64 {
    START.elapsed().as_millis() as u64
}

#[derive(Default)]
struct Seen {
    /// the session these answers belong to
    epoch: uuid::Uuid,
    routes: Observations<Receiver>,
    paused: Option<Instant>,
}

#[derive(Default)]
pub(super) struct Book {
    seen: HashMap<(i64, String), Seen>,
    /// per organization, by hub: the shape `assign_browser_push` reads
    push: HashMap<i64, BTreeMap<String, Observations<Browser>>>,
}

/// The day both sides name their answers by, from the hubs' clocks.
#[nolog]
fn day(e: &Engine, addresses: &[&str]) -> u64 {
    let offsets = e.net.clock_offsets.pin();
    let mut known: Vec<i64> = addresses.iter().filter_map(|a| offsets.get(*a).copied()).collect();
    known.sort_unstable();
    let skew = known.get(known.len() / 2).copied().unwrap_or(0);
    ((chrono::Utc::now().timestamp_millis() + skew).max(0) / DAY_MS) as u64
}

#[nolog]
fn day_of(e: &Engine, p: &Part) -> u64 {
    day(e, &p.hubs.iter().map(|(_, a)| a.as_str()).collect::<Vec<_>>())
}

/// What a poll asked for, to read its answer by.
pub(in crate::net) struct Asked {
    slug: String,
    org: i64,
    hub: String,
    epoch: uuid::Uuid,
    day: u64,
    at: u64,
    push: bool,
}

/// Name this organization to the hub as one receiver, and ask who else can be reached there.
#[nolog]
pub(in crate::net) fn attach_poll(
    e: &Engine,
    members: &[(Part, String)],
    sessions: &[Option<Arc<Session>>],
    ask: &mut Option<Value>,
) -> Vec<Asked> {
    let mut asked = Vec::new();
    let mut book = e.net.payload.book.lock().unwrap_or_else(|p| p.into_inner());
    let book = &mut *book;
    for ((p, hub), session) in members.iter().zip(sessions) {
        let key = (p.org_id, hub.clone());
        let Some(s) = session.as_ref().filter(|s| s.route.is_some()) else {
            book.seen.remove(&key);
            book.push.entry(p.org_id).or_default().remove(hub);
            continue;
        };
        let Some(route) = &s.route else { continue };
        let seen = book.seen.entry(key).or_default();
        let hints = book.push.entry(p.org_id).or_default().entry(hub.clone()).or_default();
        if seen.epoch != s.epoch {
            *seen = Seen { epoch: s.epoch, ..Default::default() };
            hints.invalidate();
        }
        let day = day_of(e, p);
        let want = seen.paused.is_none_or(|t| t.elapsed() >= PAUSE);
        let cursor = |rev: Option<&str>, next: Option<&str>| {
            let mut v = json!({"want": true, "epoch": day});
            match (next, rev) {
                (Some(n), _) => v["next"] = json!(n),
                (None, Some(r)) => v["rev"] = json!(r),
                _ => {}
            }
            v
        };
        let mut routes = if want { cursor(seen.routes.revision(), seen.routes.continuation()) } else { json!({}) };
        routes["advertise"] = json!(route.nonce);
        routes["generation"] = json!(route.generation.to_string());
        let body = ask.get_or_insert_with(|| json!({}));
        body["routes"][&p.net_slug] = routes;
        if want {
            if route.push {
                body["push_dedup"][&p.net_slug] = cursor(hints.revision(), hints.continuation());
            }
            asked.push(Asked { slug: p.net_slug.clone(), org: p.org_id, hub: hub.clone(), epoch: s.epoch, day, at: now_ms(), push: route.push });
        }
    }
    asked
}

/// Take what the answer says; true when the hub has more to say at once.
#[nolog]
pub(in crate::net) fn heard(e: &Engine, data: &Value, asked: &[Asked]) -> bool {
    let mut book = e.net.payload.book.lock().unwrap_or_else(|p| p.into_inner());
    let book = &mut *book;
    let now = now_ms();
    let mut more = false;
    for a in asked {
        let Some(seen) = book.seen.get_mut(&(a.org, a.hub.clone())).filter(|s| s.epoch == a.epoch) else { continue };
        let mut failed = false;
        // a section the hub left out is taken again with the next poll
        if let Some(v) = data["routes"].get(&a.slug) {
            failed |= seen.routes.apply(v, a.day, a.at, now).is_err();
            more |= seen.routes.continuation().is_some();
        }
        if a.push {
            if let (Some(v), Some(h)) = (data["push_dedup"].get(&a.slug), book.push.get_mut(&a.org).and_then(|m| m.get_mut(&a.hub))) {
                failed |= h.apply(v, a.day, a.at, now).is_err();
                more |= h.continuation().is_some();
            }
        }
        seen.paused = failed.then(Instant::now);
    }
    more
}

/// One hub a message could take.
pub(in crate::net) struct Way {
    pub hub: String,
    pub address: String,
    pub quoted: bool,
    pub recent: bool,
}

/// The hubs chosen for one message.
pub(in crate::net) enum Choice {
    /// nothing is known that changes how this message goes today
    AsBefore,
    /// one hub reaches everyone who can be reached
    One(String),
    /// several, in rank order
    Several(Vec<Leg>),
}

pub(in crate::net) struct Leg {
    pub hub: String,
    pub address: String,
    pub instance: uuid::Uuid,
    pub push: Selectors,
    pub from_owner: String,
    pub to_owner: String,
}

/// Choose from the hubs this message may take. Several hubs are chosen only
/// when each has a session, all name the same recipient, everyone there shows a
/// message once, and each browser is given to one of them.
#[nolog]
pub(in crate::net) fn choose(e: &Engine, p: &Part, peer: &str, ways: &[Way]) -> Choice {
    let from = receiver::owner(p);
    let mut to: Option<String> = None;
    let mut taken = HashSet::new();
    let mut routes = Vec::new();
    let mut legs = HashMap::new();
    let mut book = e.net.payload.book.lock().unwrap_or_else(|x| x.into_inner());
    let (day, now) = (day_of(e, p), now_ms());
    for (i, w) in ways.iter().enumerate() {
        let session = capture(e, p, &w.hub, &w.address).filter(|s| s.route.is_some());
        let instance = e.net.presence.hub_id_read(p.org_id, &w.hub).unwrap_or_else(|| w.hub.clone());
        // two addresses of one hub are one way
        if !taken.insert(instance) {
            continue;
        }
        let mut safety = Safety::default();
        let mut snapshot = None;
        if let Some(s) = &session {
            let owner = e.net.rosters.pin().get(&w.address).and_then(|r| envelope::owner(r, peer).ok().map(str::to_owned));
            let Some(owner) = owner else { continue };
            // the contact is somebody else on one of the hubs: nothing is combined
            if to.get_or_insert_with(|| owner.clone()) != &owner {
                return Choice::AsBefore;
            }
            if let Some(seen) = book.seen.get(&(p.org_id, w.hub.clone())).filter(|x| x.epoch == s.epoch) {
                let row = seen.routes.get(&owner, day, now);
                snapshot = row.map(|r| r.snapshot());
                safety = Safety {
                    single_only: false,
                    unsafe_to: row.is_none_or(|r| r.unsafe_live),
                    unsafe_from: seen.routes.get(&from, day, now).is_none_or(|r| r.unsafe_live),
                };
            }
            legs.insert(w.hub.clone(), (w.address.clone(), s.keys.instance));
        }
        routes.push(Route {
            hub: w.hub.clone(),
            endpoint: w.address.clone(),
            rank: Rank { quoted: w.quoted, recent: w.recent, automatic: i as u32 },
            eligible: true,
            safety,
            snapshot,
        });
    }
    let Some(to) = to else { return Choice::AsBefore };
    let mut planner = Planner::new(&routes, None, day, now);
    let plan: Plan = match planner.step(50_000) {
        Progress::Ready(plan) => plan,
        // far more hubs than anyone has: one hub, as before
        Progress::Pending { .. } => return Choice::AsBefore,
    };
    if plan.mode != Mode::Cover {
        return Choice::AsBefore;
    }
    if let [only] = plan.selected.as_slice() {
        return Choice::One(only.hub.clone());
    }
    let hints = book.push.entry(p.org_id).or_default();
    let Some(push) = assign_browser_push(&plan, hints, &from, &to, day, now).filter(|a| a.complete) else {
        // a browser could be left without its notification
        return Choice::AsBefore;
    };
    let mut assigned = push.legs;
    let chosen: Option<Vec<Leg>> = plan
        .selected
        .iter()
        .map(|t| {
            let (address, instance) = legs.remove(&t.hub)?;
            Some(Leg { hub: t.hub.clone(), address, instance, push: assigned.remove(&t.hub)?, from_owner: from.clone(), to_owner: to.clone() })
        })
        .collect();
    chosen.map_or(Choice::AsBefore, Choice::Several)
}

/// The routing number of this organization and a new generation of it, for a new session.
#[nolog]
pub(super) async fn number(c: &impl tokio_postgres::GenericClient, org: i64, owner: &str) -> Result<(String, i64)> {
    use base64::Engine as _;
    let fresh = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(rand::random::<[u8; 16]>());
    let r = c
        .query_one(
            "INSERT INTO ot.net_route_ids AS n (org_id,owner,nonce) VALUES ($1,$2,$3)
             ON CONFLICT (org_id) DO UPDATE SET generation=n.generation+1, owner=EXCLUDED.owner,
                    nonce=CASE WHEN n.owner=EXCLUDED.owner THEN n.nonce ELSE EXCLUDED.nonce END
             RETURNING nonce, generation",
            &[&org, &owner, &fresh],
        )
        .await?;
    Ok((r.get(0), r.get(1)))
}
