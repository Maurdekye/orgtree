//! Typed observations from a synthetic future account authority. Ordinary
//! net.state and Part here are the proposed local registration view. Even a
//! matching roster and successful member health cannot mint an attestation.
use super::*;
pub(super) mod exchange;

pub(super) struct View<'a> {
    pub place: Place,
    pub location: Location,
    pub net: &'a Value,
    pub part: &'a Part,
    pub session: Uuid,
    pub channel: Channel,
    pub changes: Revisions,
    pub active: bool,
    pub held: bool,
    pub configured_port: u16,
    pub hosted: Option<&'a str>,
    pub ceiling: u64,
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Scope {
    pub place: Place,
    pub incarnation: Uuid,
    pub origin: String,
    pub root: String,
    pub installation: Uuid,
    pub generation: Uuid,
    pub slug: String,
    pub owner: String,
    pub registered_at: String,
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Hub {
    pub instance: Uuid,
    pub member: String,
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Record {
    pub scope: Scope,
    pub hub: Hub,
    pub registration: Uuid,
    pub account_incarnation: Uuid,
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Live {
    pub record: Record,
    pub channel: Channel,
    pub changes: Revisions,
    pub fingerprint: [u8; 32],
}

pub(super) struct Open {
    pub live: Live,
    token: tokens::SecretToken,
}

#[nolog]
fn saved<'a, I>(
    v: &'a View<'_>,
    s: &'a Scope,
    registration: Uuid,
    instance: I,
    token: &'a tokens::SecretToken,
) -> Saved<'a, I> {
    Saved {
        org: s.place.org.0,
        desktop_session: v.session,
        registered_instance: instance,
        slot_incarnation: s.incarnation,
        registration_id: registration,
        active_inbox: v.active,
        net: v.net,
        part: v.part,
        root_id: &s.root,
        external: Some(External {
            origin: &s.origin,
            token,
            installation: s.installation,
            entry_generation: s.generation,
            held: v.held,
        }),
        hosted: v.hosted,
        configured_port: v.configured_port,
        revisions: v.changes.clone(),
        ceiling: v.ceiling,
        fixture: None,
    }
}

#[nolog]
impl Open {
    pub(super) fn saved<'a>(&'a self, v: &'a View<'_>) -> Saved<'a> {
        let r = &self.live.record;
        saved(v, &r.scope, r.registration, r.hub.instance, &self.token)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Purpose {
    Register,
    Revalidate,
}

// Volatile only. A registration candidate has no instance, member or health
// assertion. The opened token never leaves the local check or enters Ticket.
#[derive(PartialEq, Eq)]
struct Candidate {
    scope: Scope,
    registration: Uuid,
    session: Uuid,
    channel: Channel,
    hosted: Option<String>,
    configured_port: u16,
    ceiling: u64,
    changes: Revisions,
    fingerprint: [u8; 32],
}

#[nolog]
impl Candidate {
    fn binding(&self, v: &View<'_>, token: &tokens::SecretToken, hub: &Hub) -> Option<Binding> {
        if !exchange::member(&hub.member)
            || !Binding::channel_accepts(&self.scope.origin, None, self.channel)
        {
            return None;
        }
        Binding::headless(
            &saved(v, &self.scope, self.registration, hub.instance, token),
            &v.place.slot,
        )
    }

    fn prior(&self, v: &View<'_>, token: &tokens::SecretToken, r: &Record) -> Option<Binding> {
        if r.scope != self.scope
            || self.registration != r.registration
            || !exchange::v4(r.account_incarnation)
        {
            return None;
        }
        self.binding(v, token, &r.hub)
    }

    fn live(self, hub: Hub, account_incarnation: Uuid) -> Live {
        Live {
            record: Record {
                scope: self.scope,
                registration: self.registration,
                hub,
                account_incarnation,
            },
            channel: self.channel,
            changes: self.changes,
            fingerprint: self.fingerprint,
        }
    }
}

pub(super) struct Ticket {
    request: Uuid,
    purpose: Purpose,
    prior: Option<Record>,
    prior_binding: Option<Binding>,
    version: u64,
    candidate: Candidate,
    stream: Option<exchange::Stream>,
}

pub(super) struct PendingClear {
    request: Uuid,
    version: u64,
    live: Live,
}

pub(super) enum Rejection {
    Account401,
    Member403,
}

#[nolog]
impl Adapter {
    fn open_candidate(
        &self,
        v: &View<'_>,
        registration: Uuid,
    ) -> Option<(Candidate, tokens::SecretToken)> {
        let p = &v.place;
        let row = self.image.rows.get(p)?;
        let r = &v.changes;
        if !self.ready()
            || !row.enabled
            || !v.active
            || v.held
            || p.org.0 <= 0
            || p.org.1.is_nil()
            || row.incarnation.is_nil()
            || registration.is_nil()
            || [
                r.settings,
                r.registration,
                r.policy,
                r.hosting,
                r.hold,
                r.trust,
                r.carrier,
                r.owner_session,
            ]
            .contains(&u64::MAX)
            || row.origin != v.location.origin
            || self.image.held.contains(&row.origin)
        {
            return None;
        }
        let Fence::Finalized(target) = self.image.fences.get(&row.origin)? else {
            return None;
        };
        if target.label.location != v.location {
            return None;
        }
        let Opened::Active(token) = self.sealer.open(self.files.get(&row.origin)?, target)? else {
            return None;
        };
        let scope = Scope {
            place: p.clone(),
            incarnation: row.incarnation,
            origin: row.origin.clone(),
            root: v.location.root.clone(),
            installation: v.location.installation,
            generation: target.label.generation,
            slug: v.part.net_slug.clone(),
            owner: receiver::owner(v.part),
            registered_at: text(&v.net["state"][&p.slot], "registered_at")
                .ok()?
                .to_owned(),
        };
        if scope.registered_at.trim().is_empty()
            || !exchange::slug(&scope.slug)
            || !Binding::channel_accepts(&scope.origin, None, v.channel)
        {
            return None;
        }
        Binding::headless_candidate(&saved(v, &scope, registration, (), &token), &p.slot)?;
        let candidate = Candidate {
            scope,
            registration,
            channel: v.channel,
            session: v.session,
            hosted: v.hosted.map(str::to_owned),
            configured_port: v.configured_port,
            ceiling: v.ceiling,
            changes: v.changes.clone(),
            fingerprint: Sha256::digest(token.expose().as_bytes()).into(),
        };
        Some((candidate, token))
    }

    fn open(&self, v: &View<'_>, record: &Record) -> Option<Open> {
        let (c, token) = self.open_candidate(v, record.registration)?;
        c.prior(v, &token, record)?;
        Some(Open {
            live: c.live(record.hub.clone(), record.account_incarnation),
            token,
        })
    }

    pub(super) fn initiate_observe(&mut self, v: &View<'_>, purpose: Purpose) -> Option<Ticket> {
        let prior = self.image.rows.get(&v.place)?.registration.clone();
        let registration = match purpose {
            Purpose::Register => Uuid::new_v4(),
            Purpose::Revalidate => prior.as_ref()?.registration,
        };
        let (candidate, token) = self.open_candidate(v, registration)?;
        let prior_binding = match purpose {
            Purpose::Register => None,
            Purpose::Revalidate => Some(candidate.prior(v, &token, prior.as_ref()?)?),
        };
        self.live.remove(&v.place);
        Some(Ticket {
            request: self.issue(),
            purpose,
            prior,
            prior_binding,
            version: self.image.version,
            candidate,
            stream: None,
        })
    }

    fn current(&self, v: &View<'_>, t: &Ticket) -> Option<tokens::SecretToken> {
        if t.request != self.operation
            || t.version != self.image.version
            || self.image.rows.get(&v.place)?.registration != t.prior
        {
            return None;
        }
        let (current, token) = self.open_candidate(v, t.candidate.registration)?;
        if current != t.candidate {
            return None;
        }
        if t.purpose == Purpose::Revalidate
            && Some(current.prior(v, &token, t.prior.as_ref()?)?) != t.prior_binding
        {
            return None;
        }
        Some(token)
    }

    // Only entry for observe completions. Moving the private ticket spends
    // it even when stale or denied. No need to issue away a newer operation.
    pub(super) fn complete_observe(
        &mut self,
        v: &View<'_>,
        t: Ticket,
        exchange: Option<exchange::Exchange>,
        fault: Fault,
    ) -> Outcome {
        let Some(token) = self.current(v, &t) else {
            return Outcome::Stale;
        };
        match exchange.and_then(|x| x.verify(&t)) {
            None => Outcome::Denied,
            Some(exchange::ObservationProof::Positive(proof)) => {
                self.accept(v, t, &token, proof, fault)
            }
            Some(exchange::ObservationProof::Adverse(proof)) => self.reject(v, proof, fault),
        }
    }

    fn accept(
        &mut self,
        v: &View<'_>,
        t: Ticket,
        token: &tokens::SecretToken,
        proof: exchange::Attestation,
        fault: Fault,
    ) -> Outcome {
        if t.candidate.binding(v, token, &proof.hub).is_none() {
            return Outcome::Denied;
        }
        let live = t.candidate.live(proof.hub, proof.incarnation);
        if t.purpose == Purpose::Revalidate {
            if t.prior.as_ref() != Some(&live.record) {
                return match self.retire_registration(v, None, fault) {
                    Outcome::Applied => Outcome::Retired,
                    other => other,
                };
            }
            self.issue();
        } else {
            let outcome = self.retire_registration(v, Some(live.record.clone()), fault);
            if outcome != Outcome::Applied {
                return outcome;
            }
        }
        self.live.insert(v.place.clone(), live);
        Outcome::Applied
    }

    fn retire_registration(
        &mut self,
        v: &View<'_>,
        registration: Option<Record>,
        fault: Fault,
    ) -> Outcome {
        let mut next = self.image.clone();
        if next.retire(&v.place, false).is_none() {
            return Outcome::Denied;
        }
        let Some(row) = next.rows.get_mut(&v.place) else {
            return Outcome::Stale;
        };
        row.registration = registration;
        self.live.remove(&v.place);
        self.apply(next, &v.location.origin, fault)
    }

    fn reject(
        &mut self,
        v: &View<'_>,
        proof: exchange::AdverseObservation,
        fault: Fault,
    ) -> Outcome {
        // A ticket already dropped its Live witness. Neither an observation
        // after restart nor a first registration can require begin_clear.
        self.apply_refusal(v, proof.reason, fault)
    }

    fn apply_refusal(&mut self, v: &View<'_>, reason: Rejection, fault: Fault) -> Outcome {
        match reason {
            Rejection::Account401 => self.retire_registration(v, None, fault),
            Rejection::Member403 => {
                let origin = &v.location.origin;
                let mut next = self.image.clone();
                next.held.insert(origin.clone());
                self.live.retain(|_, l| l.record.scope.origin != *origin);
                self.apply(next, origin, fault)
            }
        }
    }

    pub(super) fn join(&self, v: &View<'_>) -> Option<Open> {
        let record = self.image.rows.get(&v.place)?.registration.as_ref()?;
        let opened = self.open(v, record)?;
        if &opened.live.record != record || self.live.get(&v.place)? != &opened.live {
            return None;
        }
        let book = self.image.book(v.place.org);
        if let Some(c) = book.slots.get(&v.place.slot) {
            let b = Binding::headless(&opened.saved(v), &v.place.slot)?;
            if c.subject != b.subject || c.member != record.hub.member {
                return None;
            }
        }
        Some(opened)
    }

    pub(super) fn begin_clear(&mut self, v: &View<'_>) -> Option<PendingClear> {
        let live = self.join(v)?.live;
        Some(PendingClear {
            request: self.issue(),
            version: self.image.version,
            live,
        })
    }

    pub(super) fn clear(
        &mut self,
        v: &View<'_>,
        t: PendingClear,
        reason: Rejection,
        fault: Fault,
    ) -> Outcome {
        if self.operation != t.request
            || t.version != self.image.version
            || self.join(v).is_none_or(|o| o.live != t.live)
        {
            return Outcome::Stale;
        }
        self.apply_refusal(v, reason, fault)
    }
}
