//! What each hub says of who can be reached there, for choosing hubs
//! (multi-hub-v1 sections 2 and 3). The rules are the shared crate's
//! (`orgtree_mailhub_routing::sender`), the same as Hubchat's; this file gives it
//! the engine's hubs, sessions and clocks. Kept in memory per organization and
//! never logged: it shows which devices a contact has. Only which contacts have a
//! device on which hub is stored (`ot.net_contact_hubs`), so a restart while a hub
//! is down loses nobody.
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
/// then a message that could need several hubs waits. After it the hub counts as one that is
/// down: what only it reached is owed a copy there, and the message goes through the others.
const READY: Duration = Duration::from_secs(30);

/// Per organization; a hub goes by its id in the organization's list.
#[derive(Default)]
pub(super) struct Book {
    orgs: HashMap<i64, sender::Book>,
    /// connected, but its session is not ready yet, since
    unready: HashMap<(i64, String), Instant>,
    /// what `ot.net_contact_hubs` holds; None until it has been read
    saved: Option<HashMap<(i64, String), Saved>>,
}

/// Who had a device on one hub, as stored.
#[derive(Clone, PartialEq)]
struct Saved {
    instance: uuid::Uuid,
    /// owner: whether one of the devices is an old app
    owners: std::collections::BTreeMap<String, bool>,
    /// address: its owner
    names: std::collections::BTreeMap<String, String>,
    /// when the rows were last written
    at: Option<Instant>,
}

/// How long a contact counts without being seen, and how often a row says it still is.
const KEEP_DAYS: &str = "30 days";
const REFRESH: Duration = Duration::from_secs(24 * 60 * 60);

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

/// Read once, before the first message goes: who had a device on a hub before the restart.
#[nolog]
pub(in crate::net) async fn recall(e: &Engine) -> Result<()> {
    if book(e).saved.is_some() {
        return Ok(());
    }
    let c = e.db.get().await?;
    c.execute(&format!("DELETE FROM ot.net_contact_hubs WHERE seen_at < now() - interval '{KEEP_DAYS}'"), &[]).await?;
    let rows = c.query("SELECT org_id, hub, instance, owner, old_app, address FROM ot.net_contact_hubs", &[]).await?;
    drop(c);
    let mut book = book(e);
    if book.saved.is_some() {
        return Ok(());
    }
    let mut saved: HashMap<(i64, String), Saved> = HashMap::new();
    for r in rows {
        let (org, hub, owner): (i64, String, String) = (r.get(0), r.get(1), r.get(3));
        book.orgs.entry(org).or_default().restore(&hub, &owner, r.get(4), now_ms());
        let s = saved.entry((org, hub)).or_insert_with(|| Saved { instance: r.get(2), owners: Default::default(), names: Default::default(), at: None });
        if let Some(address) = r.get::<_, Option<String>>(5) {
            s.names.insert(address, owner.clone());
        }
        s.owners.insert(owner, r.get(4));
    }
    book.saved = Some(saved);
    Ok(())
}

/// Store who has a device on each hub that just answered, when that changed, and once a day.
#[nolog]
pub(in crate::net) async fn save(e: &Engine, members: &[(Part, String)], sessions: &[Option<Arc<Session>>]) -> Result<()> {
    for ((p, hub), session) in members.iter().zip(sessions) {
        let Some(session) = session.as_ref().filter(|s| s.route.is_some()) else { continue };
        let now = {
            let book = book(e);
            let (Some(saved), Some(seen)) = (&book.saved, book.orgs.get(&p.org_id)) else { continue };
            let owners: std::collections::BTreeMap<_, _> = seen.people(hub, day_of(e, p), now_ms()).into_iter().collect();
            let last = saved.get(&(p.org_id, hub.clone()));
            let mut names = last.map(|s| s.names.clone()).unwrap_or_default();
            if let Some(roster) = e.net.rosters.pin().get(&session.address) {
                names.extend(roster.iter().filter_map(|x| Some((x["slug"].as_str()?.to_owned(), x["picture_owner"].as_str()?.to_owned()))));
            }
            names.retain(|_, o| owners.contains_key(o));
            let now = Saved { instance: session.keys.instance, owners, names, at: Some(Instant::now()) };
            let same = last
                .map_or(now.owners.is_empty(), |s| s.instance == now.instance && s.owners == now.owners && s.names == now.names && s.at.is_some_and(|at| at.elapsed() < REFRESH));
            if same {
                continue;
            }
            now
        };
        let (owners, old): (Vec<&String>, Vec<bool>) = now.owners.iter().map(|(o, old)| (o, *old)).unzip();
        let name_of: HashMap<&String, &String> = now.names.iter().map(|(name, o)| (o, name)).collect();
        let addresses: Vec<Option<&String>> = owners.iter().map(|o| name_of.get(o).copied()).collect();
        let mut c = e.db.get().await?;
        let tx = c.transaction().await?;
        tx.execute("DELETE FROM ot.net_contact_hubs WHERE org_id=$1 AND hub=$2 AND NOT (owner=ANY($3) AND instance=$4)", &[&p.org_id, &hub, &owners, &now.instance]).await?;
        tx.execute(
            "INSERT INTO ot.net_contact_hubs (org_id,hub,instance,owner,old_app,address) SELECT $1,$2,$3,o,x,a FROM unnest($4::text[],$5::boolean[],$6::text[]) AS t(o,x,a)
             ON CONFLICT (org_id,hub,owner) DO UPDATE SET old_app=EXCLUDED.old_app, address=EXCLUDED.address, seen_at=now()",
            &[&p.org_id, &hub, &now.instance, &owners, &old, &addresses],
        )
        .await?;
        tx.commit().await?;
        if let Some(saved) = &mut book(e).saved {
            saved.insert((p.org_id, hub.clone()), now);
        }
    }
    Ok(())
}

/// The hub no longer says who is there, or was removed: nothing is owed to it any more.
#[nolog]
pub(super) async fn forget(e: &Engine, org: i64, hub: &str) -> Result<()> {
    let stored = {
        let mut book = book(e);
        if let Some(b) = book.orgs.get_mut(&org) {
            b.forget(hub);
        }
        book.saved.as_mut().is_some_and(|s| s.remove(&(org, hub.to_owned())).is_some())
    };
    if !stored {
        return Ok(());
    }
    e.db.get().await?.execute("DELETE FROM ot.net_contact_hubs WHERE org_id=$1 AND hub=$2", &[&org, &hub]).await?;
    Ok(())
}

/// Fixtures: the engine starts again. Only what is stored is left, and nobody is connected.
#[cfg(test)]
#[nolog]
pub(in crate::net) fn restarted(e: &Engine) {
    *book(e) = Book::default();
}

/// Who the contact at this address is: as a hub says it, else as stored before a restart.
#[nolog]
fn contact(e: &Engine, book: &Book, p: &Part, peer: &str) -> Option<String> {
    p.hubs.iter().find_map(|(_, a)| owner_at(e, a, peer)).or_else(|| {
        let saved = book.saved.as_ref()?;
        p.hubs.iter().find_map(|(hub, _)| saved.get(&(p.org_id, hub.clone()))?.names.get(peer).cloned())
    })
}

/// Is this contact stored with a device on one of the organization's hubs? Then a message to them never goes to a
/// hub picked blindly: it waits until one that reaches them is connected (`net::drain`). With one hub there is
/// nothing to miss, and it is sent as ever.
#[nolog]
pub(in crate::net) fn known(e: &Engine, p: &Part, peer: &str) -> bool {
    let book = book(e);
    p.hubs.len() > 1
        && book.saved.as_ref().is_some_and(|s| p.hubs.iter().any(|(hub, _)| s.get(&(p.org_id, hub.clone())).is_some_and(|s| s.names.contains_key(peer))))
}

/// Can this hub reach the contact? As its own list of addresses says; while it has said nothing since a restart, as
/// stored before. The list is read once, so its first arrival can't fall between two questions.
#[nolog]
pub(in crate::net) fn reaches(e: &Engine, p: &Part, hub: &str, address: &str, peer: &str) -> bool {
    let roster = e.net.rosters.pin().get(address).cloned();
    match roster {
        Some(r) => r.iter().any(|x| x["slug"].as_str() == Some(peer)),
        None => {
            let book = book(e);
            contact(e, &book, p, peer).is_some_and(|o| book.saved.as_ref().and_then(|s| s.get(&(p.org_id, hub.to_owned()))).is_some_and(|s| s.owners.contains_key(&o)))
        }
    }
}

/// Did this hub ever offer copies, as far as is known here? Also before a restart.
#[nolog]
pub(super) fn offered(e: &Engine, org: i64, hub: &str) -> bool {
    let slot = (org, hub.to_owned());
    e.net.payload.sessions.pin().contains_key(&slot) || book(e).saved.as_ref().is_some_and(|s| s.contains_key(&slot))
}

/// The connection to this hub was lost. Who was there still counts for a while.
#[nolog]
pub(in crate::net) fn lost(e: &Engine, org: i64, hub: &str) {
    if let Some(book) = book(e).orgs.get_mut(&org) {
        book.lost(hub, now_ms());
    }
}

/// Fixtures: this hub has been connected without a session for longer than `READY`.
#[cfg(test)]
#[nolog]
pub(in crate::net) fn long_unready(e: &Engine, org: i64, hub: &str) {
    book(e).unready.insert((org, hub.to_owned()), Instant::now() - READY - Duration::from_secs(1));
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
    /// the contact's latest message in this conversation came through this hub
    pub wrote_here: bool,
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
    /// which hub it is: its session's, else the one stored before a restart
    instance: Option<uuid::Uuid>,
    usable: bool,
    /// the contact's owner there
    owner: Option<String>,
    online: sender::Online,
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
            wrote_here: self.way.wrote_here,
            online: self.online,
            to_owner: self.owner.as_deref(),
            limit: Some(self.session.as_ref().map_or(u64::MAX, |s| s.limit)),
        }
    }
}

/// Is the contact online, as this hub's list of addresses says? An organization is one device. Only a hub
/// that says so makes it one: a person's other devices must not be taken for reached.
#[nolog]
fn online(roster: Option<&Vec<Value>>, peer: &str) -> sender::Online {
    let Some(x) = roster.and_then(|r| r.iter().find(|x| x["slug"].as_str() == Some(peer))).filter(|x| x["online"] == true) else {
        return sender::Online::No;
    };
    let kind = x["kind"].as_str().unwrap_or_default();
    if kind == "org" || kind == "agent/org" || kind.starts_with("agent/org/") { sender::Online::All } else { sender::Online::Some }
}

/// Each hub once, those that are up first. True: one is away, or just back and not known yet.
#[nolog]
fn hubs<'a>(e: &Engine, book: &mut Book, p: &Part, peer: &str, ways: &'a [Way]) -> (Vec<Hub<'a>>, bool) {
    let mut wait = false;
    let mut taken = HashSet::new();
    let mut hubs: Vec<Hub<'_>> = Vec::new();
    // who the contact is, for a hub that hasn't been heard since a restart
    let contact = contact(e, book, p, peer);
    for up in [true, false] {
        for w in ways.iter().filter(|w| w.up == up) {
            let live = capture(e, p, &w.hub, &w.address).filter(|s| w.up && s.route.is_some());
            let session = live.clone().or_else(|| remembered(e, p, &w.hub, &w.address));
            let key = (p.org_id, w.hub.clone());
            let there = contact.as_ref().and_then(|o| book.saved.as_ref()?.get(&key).filter(|s| s.owners.contains_key(o))).map(|s| s.instance);
            let saved = there.filter(|_| session.is_none());
            // the session is open, and its first answer still to come
            let roster = e.net.rosters.pin().get(&w.address).cloned();
            let unheard = roster.is_none() && session.as_ref().is_some_and(|s| there == Some(s.keys.instance));
            let known = session.is_some() || saved.is_some();
            if live.is_some() || !w.up || !known {
                wait |= w.away && known;
                book.unready.remove(&key);
            } else if book.unready.entry(key).or_insert_with(Instant::now).elapsed() < READY {
                wait = true;
            }
            if !known && !w.up {
                continue;
            }
            // two addresses of one hub are one way
            let instance = session
                .as_ref()
                .map(|s| s.keys.instance)
                .or(saved)
                .map(|i| i.to_string())
                .or_else(|| e.net.presence.hub_id_read(p.org_id, &w.hub))
                .unwrap_or_else(|| w.hub.clone());
            if !taken.insert(instance) {
                continue;
            }
            let online = online(roster.as_deref(), peer);
            let owner = match known {
                false => None,
                true => match roster.and_then(|r| envelope::owner(&r, peer).ok().map(str::to_owned)).or_else(|| contact.clone().filter(|_| saved.is_some() || unheard)) {
                    Some(owner) => Some(owner),
                    None => continue,
                },
            };
            hubs.push(Hub { way: w, usable: live.is_some() || !known, instance: session.as_ref().map(|s| s.keys.instance).or(saved), session, owner, online });
        }
    }
    (hubs, wait)
}

#[nolog]
fn leg(hubs: &[Hub<'_>], l: sender::Leg) -> Option<Leg> {
    let instance = hubs.iter().find(|h| h.way.hub == l.hub)?.instance?;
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
