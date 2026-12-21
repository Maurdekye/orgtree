//! Local comparison and simulated atomic decisions only. One serialized
//! gate per (org, saved slot). No network, session installation or real store.
use super::{decimal, decode, decode_fixed, sha256, text, verify};
use crate::http::receiver_verification::{Action, Owner};
use rand::RngCore;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::{Duration, Instant};
use uuid::Uuid;

mod binding;
mod decisions;
use binding::{Binding, Response, Saved};
use decisions::{Expected, Ledger};
mod tests;

const DEADLINE: Duration = Duration::from_secs(120);
const HEALTH_BYTES: usize = 256 * 1024;

// Only the public comparison and short-lived handle belong in the eventual
// private response. Nothing in this module is Debug or serializable.
#[derive(Clone, PartialEq, Eq)]
struct Comparison {
    origin: String,
    hub_id: String,
    role: &'static str,
    version: String,
    fingerprint: String,
}

#[derive(PartialEq, Eq)]
struct Evidence {
    display: Comparison,
    channel: binding::Channel,
    member_id: String,
    features: BTreeSet<String>,
    advertised: u64,
    limit: u64,
    history: Vec<Value>,
    keys: std::collections::BTreeMap<u64, [u8; 32]>,
}

enum Observation {
    NotAdmitted,
    ReplacedUuid(Uuid),
    ReplacedMember,
    ContinuityFailure,
    Valid(Evidence),
}

#[nolog]
fn inspect(binding: &Binding, reply: &Response<'_>) -> Option<Evidence> {
    match classify(binding, reply, None) {
        Observation::Valid(evidence) => Some(evidence),
        _ => None,
    }
}

#[nolog]
fn classify(binding: &Binding, reply: &Response<'_>, member: Option<&str>) -> Observation {
    admitted(binding, reply, member).unwrap_or(Observation::NotAdmitted)
}

// Establish channel, admission and eligibility before treating any history
// error as evidence against a known UUID. Never learn a replacement's keys.
#[nolog]
fn admitted(binding: &Binding, reply: &Response<'_>, member: Option<&str>) -> Option<Observation> {
    if !binding.accepts(reply) || reply.body.len() > HEALTH_BYTES {
        return None;
    }
    let h = decode(reply.body).ok()?;
    let token = &h["token"];
    if h["ok"] != true
        || h["secure"] != true
        || token["valid"] != true
        || token["kind"] != "member"
        || token.get("code").is_some()
    {
        return None;
    }
    let member_id = text(token, "id").ok()?;
    if !member_id.bytes().all(|b| b.is_ascii_graphic()) {
        return None;
    }
    let raw_id = text(&h, "hub_id").ok()?;
    let hub_id = Uuid::parse_str(raw_id).ok()?;
    if hub_id.is_nil() || hub_id.to_string() != raw_id {
        return None;
    }
    let mut features = BTreeSet::new();
    for f in h["features"].as_array()? {
        let name = f.as_str()?;
        if name.is_empty() || !features.insert(name.to_owned()) {
            return None;
        }
    }
    for required in ["retained_copy_reads_v1", "retained_poll_v1", "cancel_send"] {
        if !features.contains(required) {
            return None;
        }
    }
    let advertised = h["max_message_bytes"].as_u64()?;
    if !(1..(1u64 << 53)).contains(&advertised) {
        return None;
    }

    if hub_id != binding.subject.registered_instance {
        return Some(Observation::ReplacedUuid(hub_id));
    }
    if member.is_some_and(|expected| member_id != expected) {
        return Some(Observation::ReplacedMember);
    }
    Some(match verified_keys(&h, raw_id) {
        None => Observation::ContinuityFailure,
        Some(keys) => {
            let (&version, current) = keys.last_key_value()?;
            Observation::Valid(Evidence {
                display: Comparison {
                    origin: binding.subject.origin.clone(),
                    hub_id: raw_id.to_owned(),
                    role: "current",
                    version: version.to_string(),
                    fingerprint: format!("ed25519-sha256:{}", sha256(current)),
                },
                channel: reply.channel,
                member_id: member_id.to_owned(),
                features,
                advertised,
                limit: advertised.min(binding.ceiling),
                history: h["route_keys"].as_array()?.clone(),
                keys,
            })
        }
    })
}

#[nolog]
fn verified_keys(h: &Value, raw_id: &str) -> Option<std::collections::BTreeMap<u64, [u8; 32]>> {
    let mut keys = std::collections::BTreeMap::new();
    // Match the public projection, including the unendorsed v1 root.
    // Validate every link, even those preceding the offered current key.
    // This does not confer trust on any historical version.
    let history = h["route_keys"].as_array()?;
    let mut last: Option<(u64, [u8; 32])> = None;
    for link in history {
        let version = decimal(&link["version"]).ok()?;
        let key = decode_fixed::<32>(text(link, "public_key").ok()?).ok()?;
        let fields = link.as_object()?.len();
        if let Some((previous, prior)) = last {
            if fields != 4 || version <= previous || decimal(&link["previous"]).ok()? != previous {
                return None;
            }
            verify(
                &prior,
                json!([
                    "mailhub/rotation/v1",
                    raw_id,
                    link["previous"],
                    link["version"],
                    link["public_key"]
                ]),
                text(link, "endorsement").ok()?,
            )
            .ok()?;
        } else if fields != 2 || version != 1 {
            return None;
        }
        keys.insert(version, key);
        last = Some((version, key));
    }
    let (version, _) = last?;
    let tail = &h["route_key"];
    if tail.as_object()?.len() != 2
        || decimal(&tail["version"]).ok()? != version
        || tail["public_key"] != history.last()?["public_key"]
    {
        return None;
    }
    Some(keys)
}

struct Handle([u8; 32]);

#[nolog]
impl Handle {
    fn matches(&self, other: &Self) -> bool {
        crate::client_tokens::constant_eq(&self.0, &other.0)
    }
}

struct Offer {
    display: Comparison,
    handle: Handle,
}

// First and second are distinct, single-use capabilities. Even an identical
// replacement binding cannot revive a stale probe (including after restart).
struct First(Arc<()>);
struct Second(Arc<()>);

struct Attempt {
    generation: Arc<()>,
    session: Uuid,
    binding: Binding,
    expected: Expected,
    phase: Phase,
}

enum Phase {
    Probing,
    Offered {
        handle: Handle,
        deadline: Instant,
        evidence: Evidence,
    },
    Confirming {
        handle: Handle,
        deadline: Instant,
        evidence: Evidence,
    },
}

struct Gate {
    org: i64,
    slot: String,
    pending: Option<Attempt>,
    lifetime: Arc<()>,
    ledger: std::rc::Rc<std::cell::RefCell<Ledger>>,
}

#[nolog]
impl Gate {
    fn new(org: i64, slot: &str) -> Self {
        Self {
            org,
            slot: slot.to_owned(),
            pending: None,
            lifetime: Arc::new(()),
            ledger: Default::default(),
        }
    }

    // The future owner of this gate must call this under the same guard
    // before publishing a mutation, closing the owner window or revoking.
    fn invalidate(&mut self) {
        self.pending = None;
        self.lifetime = Arc::new(());
    }

    fn begin(&mut self, owner: Owner, saved: &Saved<'_>) -> Option<First> {
        let session = owner.session(self.org, &self.slot, Action::Begin)?;
        if saved.org != self.org || saved.desktop_session != session {
            return None;
        }
        self.invalidate();
        let binding = Binding::capture(saved, &self.slot)?;
        let generation = Arc::new(());
        self.pending = Some(Attempt {
            generation: generation.clone(),
            session,
            expected: self.start_version(&binding)?,
            binding,
            phase: Phase::Probing,
        });
        Some(First(generation))
    }

    fn take(&mut self, ticket: &Arc<()>) -> Option<Attempt> {
        if !Arc::ptr_eq(ticket, &self.pending.as_ref()?.generation) {
            return None;
        }
        self.pending.take()
    }

    fn offer(
        &mut self,
        first: First,
        saved: &Saved<'_>,
        reply: &Response<'_>,
        now: Instant,
    ) -> Option<Offer> {
        let mut attempt = self.take(&first.0)?;
        if !matches!(attempt.phase, Phase::Probing)
            || attempt.binding != Binding::capture(saved, &self.slot)?
        {
            return None;
        }
        let evidence = self.first_observation(&attempt, reply)?;
        let display = evidence.display.clone();
        let mut opaque = [0u8; 32];
        rand::rngs::OsRng.try_fill_bytes(&mut opaque).ok()?;
        attempt.phase = Phase::Offered {
            handle: Handle(opaque),
            deadline: now.checked_add(DEADLINE)?,
            evidence,
        };
        self.pending = Some(attempt);
        Some(Offer {
            display,
            handle: Handle(opaque),
        })
    }

    // Only the scoped owner may spend an offer. A matched handle authorizes
    // one comparison attempt, never the comparison result itself.
    fn confirm(
        &mut self,
        owner: Owner,
        saved: &Saved<'_>,
        offer: &Offer,
        operator_origin: &str,
        document: &[u8],
        now: Instant,
    ) -> Option<Second> {
        let session = owner.session(self.org, &self.slot, Action::Confirm)?;
        let pending = self.pending.as_ref()?;
        if session != pending.session
            || session != saved.desktop_session
            || saved.org != self.org
            || pending.binding != Binding::capture(saved, &self.slot)?
            || !matches!(&pending.phase,
            Phase::Offered { handle, .. } if handle.matches(&offer.handle))
        {
            return None;
        }
        let mut attempt = self.pending.take()?;
        if !self.current(&attempt) {
            return None;
        }
        let Phase::Offered {
            handle,
            deadline,
            evidence,
        } = attempt.phase
        else {
            return None;
        };
        if now >= deadline || evidence.display != offer.display {
            return None;
        }
        super::operator::compare(
            operator_origin,
            document,
            &evidence.display.origin,
            &evidence.display.hub_id,
            &evidence.keys,
        )?;
        let second = Second(attempt.generation.clone());
        attempt.phase = Phase::Confirming {
            handle,
            deadline,
            evidence,
        };
        self.pending = Some(attempt);
        Some(second)
    }

    fn cancel(&mut self, owner: Owner, handle: &Handle) -> Option<()> {
        let session = owner.session(self.org, &self.slot, Action::Cancel)?;
        let pending = self.pending.as_ref()?;
        if session != pending.session || !self.current(pending) {
            return None;
        }
        match &pending.phase {
            Phase::Probing => return None,
            Phase::Offered {
                handle: current, ..
            }
            | Phase::Confirming {
                handle: current, ..
            } if !current.matches(handle) => return None,
            _ => self.invalidate(),
        }
        Some(())
    }

    // The private write and cancellation share a serialized decision. Only
    // the public comparison may escape, never a grant or session.
    fn finish(
        &mut self,
        second: Second,
        saved: &Saved<'_>,
        reply: &Response<'_>,
        clock: impl FnOnce() -> Instant,
    ) -> Option<Comparison> {
        self.finish_with_ledger(second, saved, reply, clock)
    }
}
