//! Typed observations from a synthetic future account authority. Ordinary
//! net.state and Part here are the proposed local registration view. Even a
//! matching roster and successful member health cannot mint an attestation.
use super::*;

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
impl Open {
    pub(super) fn saved<'a>(&'a self, v: &'a View<'_>) -> Saved<'a> {
        let r = &self.live.record;
        let scope = &r.scope;
        Saved {
            org: scope.place.org.0,
            desktop_session: v.session,
            registered_instance: r.hub.instance,
            slot_incarnation: scope.incarnation,
            registration_id: r.registration,
            active_inbox: v.active,
            net: v.net,
            part: v.part,
            root_id: &scope.root,
            external: Some(External {
                origin: &scope.origin,
                token: &self.token,
                installation: scope.installation,
                entry_generation: scope.generation,
                held: v.held,
            }),
            hosted: v.hosted,
            configured_port: v.configured_port,
            revisions: v.changes.clone(),
            ceiling: v.ceiling,
            fixture: None,
        }
    }
}

// This represents a separate account-authenticated assertion. There is
// deliberately no conversion from JSON, Response, roster or local state.
pub(super) struct Attestation {
    pub request: Uuid,
    pub origin: String,
    pub slug: String,
    pub owner: String,
    pub hub: Hub,
    pub channel: Channel,
    pub carrier: u64,
    pub generation: Uuid,
    pub fingerprint: [u8; 32],
}

#[derive(Clone, Copy)]
pub(super) enum Purpose {
    Register,
    Revalidate,
}

pub(super) struct Ticket {
    request: Uuid,
    purpose: Purpose,
    prior: Option<Record>,
    version: u64,
    admission: Live,
    binding: Binding,
}

#[nolog]
impl Ticket {
    pub(super) fn request(&self) -> Uuid {
        self.request
    }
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
    fn open(&self, v: &View<'_>, hub: &Hub, registration: Uuid) -> Option<Open> {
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
            || hub.instance.is_nil()
            || hub.member.is_empty()
            || !hub.member.bytes().all(|b| b.is_ascii_graphic())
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
        if scope.registered_at.trim().is_empty() {
            return None;
        }
        let live = Live {
            record: Record {
                scope,
                hub: hub.clone(),
                registration,
            },
            channel: v.channel,
            changes: v.changes.clone(),
            fingerprint: Sha256::digest(token.expose().as_bytes()).into(),
        };
        let opened = Open { live, token };
        Binding::headless(&opened.saved(v), &p.slot)?;
        Some(opened)
    }

    // An initiating observation pins a candidate only. Binding::accepts,
    // inside classify, independently checks the peer, scheme, port, channel,
    // opened token and carrier before any account statement can be used.
    pub(super) fn initiate(
        &mut self,
        v: &View<'_>,
        purpose: Purpose,
        hub: Hub,
        admission: &Response<'_>,
    ) -> Option<Ticket> {
        let prior = self.image.rows.get(&v.place)?.registration.clone();
        let registration = match purpose {
            Purpose::Register => Uuid::new_v4(),
            Purpose::Revalidate => prior.as_ref()?.registration,
        };
        let opened = self.open(v, &hub, registration)?;
        if matches!(purpose, Purpose::Revalidate) && prior.as_ref() != Some(&opened.live.record) {
            return None;
        }
        let binding = Binding::headless(&opened.saved(v), &v.place.slot)?;
        if admission.channel != v.channel
            || !matches!(
                classify(&binding, admission, Some(&hub.member)),
                Observation::Valid(_)
            )
        {
            return None;
        }
        // A lost or refused account attestation cannot fall back to the
        // previous volatile witness, even on the same connection.
        self.live.remove(&v.place);
        Some(Ticket {
            request: self.issue(),
            purpose,
            prior,
            version: self.image.version,
            admission: opened.live,
            binding,
        })
    }

    pub(super) fn accept(
        &mut self,
        v: &View<'_>,
        t: Ticket,
        proof: Attestation,
        fault: Fault,
    ) -> Outcome {
        if t.request != self.operation || t.version != self.image.version {
            return Outcome::Stale;
        }
        self.issue();
        let live = &t.admission;
        let r = &live.record;
        let s = &r.scope;
        let Some(opened) = self.open(v, &r.hub, r.registration) else {
            return Outcome::Denied;
        };
        if &opened.live != live
            || Binding::headless(&opened.saved(v), &v.place.slot).as_ref() != Some(&t.binding)
            || self.image.rows[&v.place].registration != t.prior
        {
            return Outcome::Stale;
        }
        if proof.request != t.request
            || proof.origin != s.origin
            || proof.slug != s.slug
            || proof.owner != s.owner
            || proof.hub != r.hub
            || proof.channel != live.channel
            || proof.carrier != live.changes.carrier
            || proof.generation != s.generation
            || proof.fingerprint != live.fingerprint
        {
            return Outcome::Denied;
        }

        if matches!(t.purpose, Purpose::Register) {
            let mut next = self.image.clone();
            if next.retire(&v.place, false).is_none() {
                return Outcome::Denied;
            }
            next.rows.get_mut(&v.place).unwrap().registration = Some(r.clone());
            self.live.remove(&v.place);
            let result = self.apply(next, &s.origin, fault);
            if result != Outcome::Applied {
                return result;
            }
        }
        self.live.insert(v.place.clone(), t.admission);
        Outcome::Applied
    }

    pub(super) fn join(&self, v: &View<'_>) -> Option<Open> {
        let record = self.image.rows.get(&v.place)?.registration.as_ref()?;
        let opened = self.open(v, &record.hub, record.registration)?;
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
        let mut next = self.image.clone();
        let origin = &t.live.record.scope.origin;
        match reason {
            Rejection::Account401 => {
                if next.retire(&v.place, false).is_none() {
                    return Outcome::Denied;
                }
                next.rows.get_mut(&v.place).unwrap().registration = None;
                self.live.remove(&v.place);
            }
            Rejection::Member403 => {
                next.held.insert(origin.clone());
                self.live.retain(|_, l| l.record.scope.origin != *origin);
            }
        }
        self.apply(next, origin, fault)
    }
}
