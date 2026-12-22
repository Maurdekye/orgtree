//! What each hub says of who can be reached there, for choosing hubs
//! (multi-hub-v1 sections 2 and 3). The rules are the shared crate's
//! (`orgtree_mailhub_routing::sender`), the same as Hubchat's; this file gives it
//! the engine's hubs, sessions and clocks. Kept in memory per organization and
//! never logged or stored: it shows which devices a contact has.
use super::*;
use orgtree_mailhub_routing::observations::Selectors;
use orgtree_mailhub_routing::sender;
use std::num::NonZeroU64;
use std::time::Instant;

static START: std::sync::LazyLock<Instant> = std::sync::LazyLock::new(Instant::now);

#[nolog]
fn now_ms() -> u64 {
    START.elapsed().as_millis() as u64
}

/// A hub that is back is known again (its features, its session) within this time. Until
/// then a message that could need several hubs waits.
const READY: Duration = Duration::from_secs(30);

/// Per organization; a hub goes by its id in the organization's list.
#[derive(Default)]
pub(super) struct Book {
    orgs: HashMap<i64, sender::Book>,
    /// connected, but its session is not ready yet, since
    unready: HashMap<(i64, String), Instant>,
}

#[nolog]
fn book(e: &Engine) -> std::sync::MutexGuard<'_, Book> {
    e.net.payload.book.lock().unwrap_or_else(|p| p.into_inner())
}

/// The day both sides name their answers by, from the hubs' clocks.
#[nolog]
fn day_of(e: &Engine, p: &Part) -> u64 {
    let offsets = e.net.clock_offsets.pin();
    sender::day(chrono::Utc::now().timestamp_millis(), p.hubs.iter().filter_map(|(_, a)| offsets.get(a).copied()).collect())
}

/// What a poll asked for, to read its answer by.
pub(in crate::net) struct Asked {
    slug: String,
    org: i64,
    asked: sender::Asked,
}

/// Name this organization to the hub as one receiver, and ask who else can be reached there.
#[nolog]
pub(in crate::net) fn attach_poll(
    e: &Engine,
    members: &[(Part, String)],
    sessions: &[Option<Arc<Session>>],
    ask: &mut Option<Value>,
) -> Vec<Asked> {
    use base64::Engine as _;
    let mut asked = Vec::new();
    let mut book = book(e);
    for ((p, hub), session) in members.iter().zip(sessions) {
        let device = session.as_ref().and_then(|s| {
            let route = s.route.as_ref()?;
            let nonce: [u8; 16] = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(&route.nonce).ok()?.try_into().ok()?;
            Some((s.epoch.as_u64_pair().0, nonce, NonZeroU64::new(u64::try_from(route.generation).ok()?)?, route.push))
        });
        let book = book.orgs.entry(p.org_id).or_default();
        let Some((session, nonce, generation, push)) = device else {
            // the connection is not ready yet, or the hub no longer says who is there
            book.lost(hub, now_ms());
            continue;
        };
        let (members, question) = book.ask(hub, session, sender::Device { nonce: &nonce, generation }, push, day_of(e, p), now_ms());
        let body = ask.get_or_insert_with(|| json!({}));
        for section in ["routes", "push_dedup"] {
            if let Some(v) = members.get(section) {
                body[section][&p.net_slug] = v.clone();
            }
        }
        asked.push(Asked { slug: p.net_slug.clone(), org: p.org_id, asked: question });
    }
    asked
}

/// Take what the answer says; true when the hub has more to say at once.
#[nolog]
pub(in crate::net) fn heard(e: &Engine, data: &Value, asked: &[Asked]) -> bool {
    let mut book = book(e);
    let mut more = false;
    for a in asked {
        let Some(book) = book.orgs.get_mut(&a.org) else { continue };
        more |= book.heard(&a.asked, data["routes"].get(&a.slug), data["push_dedup"].get(&a.slug), now_ms());
    }
    more
}

/// The connection to this hub was lost. Who was there still counts for a while.
#[nolog]
pub(in crate::net) fn lost(e: &Engine, org: i64, hub: &str) {
    if let Some(book) = book(e).orgs.get_mut(&org) {
        book.lost(hub, now_ms());
    }
}

/// The last session with a hub, also while it is down. Never for receiving or for
/// sending now: `capture` is.
#[nolog]
fn remembered(e: &Engine, p: &Part, hub: &str, address: &str) -> Option<Arc<Session>> {
    let s = e.net.payload.sessions.pin().get(&(p.org_id, hub.to_owned())).cloned()?;
    (s.address == address && s.recipient == receiver::owner(p) && s.route.is_some()).then_some(s)
}

/// One hub a message could take.
pub(in crate::net) struct Way {
    pub hub: String,
    pub address: String,
    /// connected now
    pub up: bool,
    /// the connection is gone; not merely refused by a hub that answers
    pub away: bool,
    pub quoted: bool,
    pub recent: bool,
}

/// The hubs chosen for one message.
pub(in crate::net) enum Choice {
    /// nothing is known that changes how this message goes today
    AsBefore,
    /// no hub can take it, or one is just back and not known yet. Sent now, it could go
    /// through that hub alone and miss the devices of the others
    Wait,
    /// one hub reaches everyone who can be reached, or as many as one message may. With a
    /// leg, another hub could take over should this one go silent (`stand_in`): the message
    /// goes as that copy, with `sender::OPEN_LEGS`
    One(String, Option<Leg>),
    /// several, in rank order, those that are down last
    Several(Vec<Leg>),
}

pub(in crate::net) struct Leg {
    pub hub: String,
    pub address: String,
    pub instance: uuid::Uuid,
    pub push: Selectors,
    pub from_owner: String,
    pub to_owner: String,
    /// the hub is down: its copy goes when it is back
    pub owed: bool,
    /// how many of the contact's devices this hub reaches
    pub reaches: usize,
}

/// What one hub is to this message.
struct Hub<'a> {
    way: &'a Way,
    session: Option<Arc<Session>>,
    usable: bool,
    /// the contact's owner there
    owner: Option<String>,
}

#[nolog]
impl Hub<'_> {
    fn way(&self) -> sender::Way<'_> {
        sender::Way {
            hub: &self.way.hub,
            endpoint: &self.way.address,
            usable: self.usable,
            quoted: self.way.quoted,
            recent: self.way.recent,
            to_owner: self.owner.as_deref(),
            limit: Some(self.session.as_ref().map_or(u64::MAX, |s| s.limit)),
        }
    }
}

/// Each hub once, those that are up first. True: one is away, or just back and not known yet.
#[nolog]
fn hubs<'a>(e: &Engine, book: &mut Book, p: &Part, peer: &str, ways: &'a [Way]) -> (Vec<Hub<'a>>, bool) {
    let mut wait = false;
    let mut taken = HashSet::new();
    let mut hubs: Vec<Hub<'_>> = Vec::new();
    for up in [true, false] {
        for w in ways.iter().filter(|w| w.up == up) {
            let live = capture(e, p, &w.hub, &w.address).filter(|s| w.up && s.route.is_some());
            let mut session = live.clone().or_else(|| remembered(e, p, &w.hub, &w.address));
            let key = (p.org_id, w.hub.clone());
            if live.is_some() || !w.up || session.is_none() {
                wait |= w.away && session.is_some();
                book.unready.remove(&key);
            } else if book.unready.entry(key).or_insert_with(Instant::now).elapsed() < READY {
                wait = true;
            } else {
                session = None;
            }
            if session.is_none() && !w.up {
                continue;
            }
            // two addresses of one hub are one way
            let instance = session
                .as_ref()
                .map(|s| s.keys.instance.to_string())
                .or_else(|| e.net.presence.hub_id_read(p.org_id, &w.hub))
                .unwrap_or_else(|| w.hub.clone());
            if !taken.insert(instance) {
                continue;
            }
            let owner = match &session {
                None => None,
                Some(_) => match owner_at(e, &w.address, peer) {
                    Some(owner) => Some(owner),
                    None => continue,
                },
            };
            hubs.push(Hub { way: w, usable: live.is_some() || session.is_none(), session, owner });
        }
    }
    (hubs, wait)
}

#[nolog]
fn leg(hubs: &[Hub<'_>], l: sender::Leg) -> Option<Leg> {
    let instance = hubs.iter().find(|h| h.way.hub == l.hub)?.session.as_ref()?.keys.instance;
    Some(Leg { hub: l.hub, address: l.endpoint, instance, push: l.push, from_owner: l.from_owner, to_owner: l.to_owner, owed: l.owed, reaches: l.reaches })
}

/// Choose from the hubs this message may take. `size` is its text and files together.
/// Several hubs are chosen only when each has a session, all name the same recipient,
/// everyone there shows a message once, and each browser is given to one of them.
#[nolog]
pub(in crate::net) fn choose(e: &Engine, p: &Part, peer: &str, ways: &[Way], size: u64) -> Choice {
    let mut book = book(e);
    let (hubs, wait) = hubs(e, &mut book, p, peer, ways);
    // with one hub there is nothing to choose, and it is sent as ever
    if wait && hubs.len() > 1 && !hubs.iter().any(|h| h.usable) {
        return Choice::Wait;
    }
    let list: Vec<_> = hubs.iter().map(Hub::way).collect();
    let Some(book) = book.orgs.get(&p.org_id) else { return Choice::AsBefore };
    match book.choose(&list, size, None, &receiver::owner(p), day_of(e, p), now_ms()) {
        sender::Choice::Usual => Choice::AsBefore,
        sender::Choice::One { hub, open, .. } => Choice::One(hub, open.and_then(|l| leg(&hubs, l))),
        sender::Choice::Several { legs, .. } => Choice::Several(legs.into_iter().filter_map(|l| leg(&hubs, l)).collect()),
    }
}

/// The hubs to add to a message whose hubs, `tried`, gave no clear answer. Empty: it waits.
#[nolog]
pub(in crate::net) fn stand_in(e: &Engine, p: &Part, peer: &str, ways: &[Way], size: u64, tried: &[&str], to_owner: &str) -> Vec<Leg> {
    let mut book = book(e);
    let (hubs, _) = hubs(e, &mut book, p, peer, ways);
    let list: Vec<_> = hubs.iter().map(Hub::way).collect();
    let Some(book) = book.orgs.get(&p.org_id) else { return Vec::new() };
    book.stand_in(&list, size, tried, None, &receiver::owner(p), to_owner, day_of(e, p), now_ms())
        .into_iter()
        .filter_map(|l| leg(&hubs, l))
        .collect()
}

/// The browsers a copy through `hub` alerts, worked out at each attempt: what a hub says of
/// them lasts minutes. `others`: the hubs before it in the plan. None: not known.
#[nolog]
pub(in crate::net) fn late_push(e: &Engine, p: &Part, hub: &str, others: &[&str], from_owner: &str, to_owner: &str) -> Option<Selectors> {
    book(e).orgs.get(&p.org_id)?.late_push(hub, others, from_owner, to_owner, day_of(e, p), now_ms())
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
