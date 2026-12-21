//! Local comparison only. One serialized gate per (org, saved slot). No
//! network, fixture pin, session map or persistence. A match here is input
//! to a future guarded trust transaction and grants no receiver authority.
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
use binding::{Binding, Response, Saved};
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
}

#[nolog]
fn inspect(binding: &Binding, reply: &Response<'_>) -> Option<Evidence> {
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
    if hub_id != binding.registered_instance || hub_id.to_string() != raw_id {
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
        last = Some((version, key));
    }
    let (version, current) = last?;
    let tail = &h["route_key"];
    if tail.as_object()?.len() != 2
        || decimal(&tail["version"]).ok()? != version
        || tail["public_key"] != history.last()?["public_key"]
    {
        return None;
    }
    Some(Evidence {
        display: Comparison {
            origin: binding.origin.clone(),
            hub_id: raw_id.to_owned(),
            role: "current",
            version: version.to_string(),
            fingerprint: format!("ed25519-sha256:{}", sha256(&current)),
        },
        channel: reply.channel,
        member_id: member_id.to_owned(),
        features,
        advertised,
        limit: advertised.min(binding.ceiling),
        history: history.clone(),
    })
}

#[derive(PartialEq, Eq)]
struct Handle([u8; 32]);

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
}

#[nolog]
impl Gate {
    fn new(org: i64, slot: &str) -> Self {
        Self {
            org,
            slot: slot.to_owned(),
            pending: None,
        }
    }

    // The future owner of this gate must call this under the same guard
    // before publishing a mutation, closing the owner window or revoking.
    fn invalidate(&mut self) {
        self.pending = None;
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
        let evidence = inspect(&attempt.binding, reply)?;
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

    // Explicit independent comparison is a human action. An echo on its own
    // does not count. Consume before returning a ticket for the second probe.
    fn confirm(
        &mut self,
        owner: Owner,
        saved: &Saved<'_>,
        offer: &Offer,
        matched: bool,
        now: Instant,
    ) -> Option<Second> {
        let session = owner.session(self.org, &self.slot, Action::Confirm)?;
        let pending = self.pending.as_ref()?;
        if session != pending.session
            || !matches!(&pending.phase,
            Phase::Offered { handle, .. } if *handle == offer.handle)
        {
            return None;
        }
        let mut attempt = self.pending.take()?;
        let Phase::Offered {
            handle,
            deadline,
            evidence,
        } = attempt.phase
        else {
            return None;
        };
        if !matched
            || now >= deadline
            || evidence.display != offer.display
            || attempt.binding != Binding::capture(saved, &self.slot)?
        {
            return None;
        }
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
        if session != pending.session {
            return None;
        }
        match &pending.phase {
            Phase::Probing => return None,
            Phase::Offered {
                handle: current, ..
            }
            | Phase::Confirming {
                handle: current, ..
            } if current != handle => return None,
            _ => self.invalidate(),
        }
        Some(())
    }

    // Synchronous decision under the same serialization as cancellation.
    // Sample the monotonic clock *after* proof checks. No public key, live
    // permit or authorization escapes this dry comparison.
    fn finish(
        &mut self,
        second: Second,
        saved: &Saved<'_>,
        reply: &Response<'_>,
        clock: impl FnOnce() -> Instant,
    ) -> Option<Comparison> {
        let attempt = self.take(&second.0)?;
        let Phase::Confirming {
            deadline, evidence, ..
        } = attempt.phase
        else {
            return None;
        };
        if inspect(&attempt.binding, reply)? != evidence
            || Binding::capture(saved, &self.slot)? != attempt.binding
            || clock() >= deadline
        {
            return None;
        }
        Some(evidence.display)
    }
}
