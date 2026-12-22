//! Verified copies of one message through several mail hubs. `live` opens a
//! session with a hub that offers them; a poll can never do so.
use super::*;
use anyhow::{ensure, Context};
use orgtree_mailhub_routing::wire::{canonical, parse_unique, sha256};
use std::collections::HashMap;

mod bytes;
mod envelope;
pub(super) mod live;
pub(super) mod routes;
#[cfg(test)]
mod tests;
mod trust;

pub(super) use self::bytes::read_body;

#[derive(Default)]
pub(super) struct State {
    sessions: papaya::HashMap<(i64, String), Arc<Session>>,
    book: std::sync::Mutex<routes::Book>,
    /// what each hub last offered, until a session is opened with it (`live::open`)
    offers: papaya::HashMap<(i64, String), Arc<live::Offer>>,
    /// hubs polled as ordinary ones, as their last health answer decided: they offer no copies, or their key was refused
    ordinary: papaya::HashSet<(i64, String)>,
    /// one session is opened at a time, so nobody takes one that is just being opened for a refused one
    opening: tokio::sync::Mutex<()>,
    /// messages whose files are being read for their hashes; false: one could not be read
    pub(super) hashing: std::sync::Mutex<HashMap<i64, bool>>,
    /// mail whose agent was woken to ask a hub again (`receiver::held_back`): mail, session, when
    pub(super) held: std::sync::Mutex<HashMap<(i64, uuid::Uuid), std::time::Instant>>,
    #[cfg(test)]
    history: std::sync::Mutex<HashMap<(i64, String), Arc<Session>>>,
}

#[cfg(test)]
impl State {
    #[nolog]
    pub(super) fn close_for_test(&self, org: i64, hub: &str) {
        self.sessions.pin().remove(&(org, hub.to_owned()));
    }
}

/// How the organization shows itself on a hub that tells senders who can be reached there.
pub(super) struct RouteId {
    nonce: String,
    generation: i64,
    /// the hub also says which browsers it would notify
    push: bool,
}

pub(super) struct Session {
    // A fresh local identity on every bind, including the same key and URL.
    // Never copy credentials or trust a generation supplied on the wire.
    pub(super) epoch: uuid::Uuid,
    org: i64,
    hub: String,
    address: String,
    recipient: String,
    credential: Option<[u8; 32]>,
    keys: trust::Keys,
    limit: u64,
    route: Option<RouteId>,
}

// Only the future isolated harness may supply a local trust root, captured
// credential and independently addressed health response. No on-wire pinning.
#[cfg(test)]
#[allow(dead_code)]
#[nolog]
pub(super) fn bind_fixture(
    e: &Engine,
    p: &Part,
    hub: &str,
    address: &str,
    pin: &Value,
    health: &[u8],
    credential: Option<[u8; 32]>,
    ceiling: u64,
) -> Result<()> {
    let key = (p.org_id, hub.to_owned());
    let sessions = e.net.payload.sessions.pin();
    let mut history = e
        .net
        .payload
        .history
        .lock()
        .map_err(|_| anyhow::anyhow!("broken test binding"))?;
    sessions.remove(&key);
    ensure!(credential == e.net.tokens.token_fingerprint(e, address) && !e.net.tokens.is_held(address));
    let independent = trust::Keys::pinned(pin)?;
    let keys = if let Some(old) = history.get(&key) {
        ensure!(old.address == address && old.recipient == receiver::owner(p));
        old.keys.continue_from(independent)?
    } else {
        independent
    };
    let (keys, limit) = keys.negotiated(&decode(health)?, credential, ceiling)?;
    ensure!(receiver::active(e, p, hub, address, keys.instance));
    let session = Arc::new(Session {
        epoch: uuid::Uuid::new_v4(),
        org: p.org_id,
        hub: hub.into(),
        address: address.into(),
        recipient: receiver::owner(p),
        keys,
        credential,
        limit,
        route: None,
    });
    history.insert(key.clone(), session.clone());
    sessions.insert(key, session);
    Ok(())
}

#[nolog]
impl Session {
    pub(super) fn current(&self, e: &Engine, p: &Part) -> bool {
        self.org == p.org_id
            && self.recipient == receiver::owner(p)
            && receiver::active(e, p, &self.hub, &self.address, self.keys.instance)
            && !e.net.tokens.is_held(&self.address)
            && e.net.tokens.token_fingerprint(e, &self.address) == self.credential
            && e.net
                .payload
                .sessions
                .pin()
                .get(&(self.org, self.hub.clone()))
                .is_some_and(|s| std::ptr::eq(s.as_ref(), self))
    }

    fn owners(&self, e: &Engine, m: &Value, fact: &Value) -> bool {
        e.net.rosters.pin().get(&self.address).is_some_and(|roster| {
            [("from", "from_owner"), ("to", "to_owner")].iter().all(|&(slug, key)| {
                m[slug]
                    .as_str()
                    .and_then(|s| envelope::owner(roster, s).ok())
                    .is_some_and(|o| fact[key] == o)
            })
        })
    }
}

/// The owner a hub's roster gives this address; None when it lists none, or two.
#[nolog]
pub(super) fn owner_at(e: &Engine, address: &str, slug: &str) -> Option<String> {
    e.net.rosters.pin().get(address).and_then(|r| envelope::owner(r, slug).ok().map(str::to_owned))
}

#[nolog]
pub(super) fn capture(e: &Engine, p: &Part, hub: &str, address: &str) -> Option<Arc<Session>> {
    let session = e.net.payload.sessions.pin().get(&(p.org_id, hub.to_owned())).cloned()?;
    (session.address == address && session.hub == hub && session.current(e, p)).then_some(session)
}

#[nolog]
fn text<'a>(value: &'a Value, key: &str) -> Result<&'a str> {
    value[key]
        .as_str()
        .filter(|s| !s.is_empty())
        .context("missing copy field")
}

#[nolog]
fn decimal(value: &Value) -> Result<u64> {
    let s = value.as_str().context("missing decimal")?;
    ensure!(!s.starts_with('0') && s.bytes().all(|b| b.is_ascii_digit()));
    Ok(s.parse()?)
}

#[nolog]
pub(super) fn decode(raw: &[u8]) -> Result<Value> {
    parse_unique(raw).map_err(|_| anyhow::anyhow!("ambiguous poll JSON"))
}

#[nolog]
pub(super) fn marked(m: &Value) -> bool {
    ["copy", "route_facts", "content_digest", "conversation", "thread_ref"]
        .into_iter()
        .any(|k| m.get(k).is_some())
}

// An ACK names only a local ID. Do not let a legacy twin acknowledge an
// unresolved routed copy in the same recipient's batch.
#[nolog]
pub(super) fn ambiguous<'a>(messages: &[&'a Value]) -> HashSet<&'a str> {
    let mut seen = HashSet::new();
    let mut duplicates = HashSet::new();
    for &m in messages {
        if let Some(id) = m["id"].as_str() {
            if !seen.insert(id) {
                duplicates.insert(id);
            }
        }
    }
    duplicates
}

// The tagged object in the existing per-holder JSON column contains only
// this direct fact and this holder's local locators. Original offline fixture
// rows used a bare file array (or NULL), never a tagged object.
pub(super) struct Prepared<'a> {
    session: &'a Session,
    pub record: Value,
    scratch: bytes::Scratch,
}

/// The long text of an earlier verified copy of this very message: its hash and preview.
#[nolog]
async fn known_text(e: &Engine, p: &Part, mid: &str, fact: &Value) -> Result<Option<(String, String)>> {
    let row = e
        .db
        .get()
        .await?
        .query_opt(
            "SELECT h.files->>'body_sha256', h.files->'envelope'->>'body' FROM ot.net_received m
               JOIN ot.net_received_holders h USING (org_id,net_id)
              WHERE m.org_id=$1 AND m.net_id=$2 AND m.digest=$3 AND NOT h.cancelled AND jsonb_typeof(h.files)='object' LIMIT 1",
            &[&p.org_id, &mid, &text(fact, "content_digest")?],
        )
        .await?;
    Ok(row.and_then(|r| Some((r.get::<_, Option<String>>(0)?, r.get::<_, Option<String>>(1)?))))
}

#[nolog]
impl Prepared<'_> {
    pub fn epoch(&self) -> uuid::Uuid {
        self.session.epoch
    }

    pub fn job_id(&self) -> &str {
        &self.scratch.id
    }

    /// How many of the message's parts are already on disk: the long text, when there is one.
    pub fn fetched(&self) -> usize {
        self.scratch.created()
    }

    pub fn retain(&mut self) {
        self.scratch.retain();
    }

    pub fn current(&self, e: &Engine, p: &Part) -> bool {
        self.session.current(e, p) && self.session.owners(e, &self.record["envelope"], &self.record["fact"])
    }
}

/// Is this stored copy the one its hub signed? `sender`: the owner stored with it. The hub's list of today says
/// nothing here: the sender may have left it since.
#[nolog]
pub(super) fn retained(e: &Engine, p: &Part, hub: &str, address: &str, mid: &str, sender: &str, files: Option<&Value>) -> bool {
    let Some(record) = files.filter(|v| !v.is_null() && !v.is_array()) else {
        return cfg!(test);
    };
    let Some(session) = capture(e, p, hub, address) else {
        return false;
    };
    let m = &record["envelope"];
    let fact = &record["fact"];
    record["v"] == 1
        && m["id"] == mid
        && m["to"] == p.net_slug
        && fact["to_owner"] == session.recipient
        && fact["accepted_at"] == m["received_at"]
        && fact["from_owner"] == sender
        && session.keys.direct(fact).is_ok()
        && record["body_sha256"].as_str().is_some_and(|hash| {
            (m.get("body_bytes").is_some() || m["body"].as_str().is_some_and(|s| sha256(s.as_bytes()) == hash))
                && envelope::check_digest(m, fact, hash).is_ok()
        })
}

/// Take one copy. The hub signed the digest of the whole content, which names each
/// file's size and hash, so the files themselves are not fetched here: a large one
/// would hold up everything else this hub has for us. The transfer worker fetches and
/// checks them before the message is shown (`incoming::run`).
#[nolog]
pub(super) async fn receive(
    e: &Engine,
    p: &Part,
    session: &Session,
    poll: &Value,
    m: &Value,
) -> Result<Option<String>> {
    ensure!(session.current(e, p), "poll binding changed");
    let roster = poll["roster"].as_array().context("missing roster")?;
    let direct = envelope::inspect(&session.keys, session.limit, &p.net_slug, &session.recipient, roster, m)?;
    crate::domain::orginbox::require_enabled(e, p.org_id).await?;
    let id = text(m, "id")?;
    let from = text(m, "from")?;
    {
        let mut client = e.db.get().await?;
        let tx = client.transaction().await?;
        crate::domain::orginbox::admit(&tx, &[p.org_id]).await?;
        ensure!(session.current(e, p) && session.owners(e, m, direct.fact));
        // No downloads or incomplete promotion under lockdown. Hold an
        // unverifiable set-aside at the source rather than saving a preview.
        match lockdown::admit(&*tx, p.org_id, &session.hub, from).await? {
            lockdown::Admission::Drop => {
                tx.commit().await?;
                return Ok(Some(id.to_owned()));
            }
            lockdown::Admission::SetAside => return Ok(None),
            lockdown::Admission::Deliver => {}
        }
        let origin = cancels::CancelOrigin {
            instance: session.keys.instance,
            recipient: session.recipient.clone(),
            epoch: Some(session.epoch),
        };
        if origin.seen(&tx, p.org_id, &session.hub, id).await? {
            ensure!(session.current(e, p));
            return Ok(Some(id.to_owned()));
        }
        if let Some(name) = m["thread"].as_str() {
            let local = text(m, "thread_ref")?;
            let owner = text(direct.fact, "from_owner")?;
            if tx
                .query_opt(
                    "SELECT 1 FROM ot.hub_threads WHERE org_id=$1 AND hub=$2 AND peer=$3 AND name=$4
                AND hub_ref=$5 AND peer_owner=$6 AND thread_of<>'' AND NOT stale",
                    &[&p.org_id, &session.hub, &format!("@net:{from}"), &name, &local, &owner],
                )
                .await?
                .is_none()
            {
                return Ok(None);
            }
        }
        tx.commit().await?;
    }
    let mut scratch = bytes::Scratch::new();
    let known = match direct.external {
        Some(_) => known_text(e, p, id, direct.fact).await?,
        None => None,
    };
    let (body_hash, display) = if let Some(known) = known {
        // checked below against this hub's own signed digest
        known
    } else if let Some(size) = direct.external {
        isolation::run(
            e,
            &[p.org_id],
            scratch.fetch(e, p, session, &["api", "messages", id, "body"], size, true),
        )
        .await?
    } else {
        let body = m["body"].as_str().context("no copy body")?;
        (sha256(body.as_bytes()), body.to_owned())
    };
    let projected = envelope::project(m, &display)?;
    envelope::check_digest(&projected, direct.fact, &body_hash)?;
    let verified = receiver::Verified {
        envelope: &projected,
        instance: session.keys.instance,
        sender_owner: text(direct.fact, "from_owner")?,
        recipient_owner: &session.recipient,
        digest: text(direct.fact, "content_digest")?,
        accepted_at: direct.accepted,
    };
    let mut ready = Prepared {
        session,
        scratch,
        record: json!({"v":1,"fact":direct.fact,"body_sha256":body_hash,"envelope":projected}),
    };
    receiver::accept_inner(e, p, &session.hub, &session.address, verified, Some(&mut ready)).await
}
