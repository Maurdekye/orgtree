//! A linear round borrows no external state. Its private Gate works on a
//! snapshot of just one org book. Dropping a round discards its challenge.
use super::account::Open;
use super::*;

pub(super) struct Round<T> {
    operation: Uuid,
    version: u64,
    live: Live,
    binding: Binding,
    gate: Gate,
    token: T,
}

// An explicit local choice and a separate operator listing. No matched
// switch, echoed Comparison, secret, or Gate token in this input.
pub(super) struct Choice {
    pub place: Place,
    pub owner: Owner,
    pub handle: Handle,
    pub listing: Listing,
}

pub(super) struct Listing {
    pub origin: String,
    pub hub: String,
    pub role: String,
    pub version: String,
    pub fingerprint: String,
}

// Constructed only after operator fields, the exact offer and caller match.
pub(super) struct Compared(Second);

#[nolog]
impl<T> Round<T> {
    fn advance<U>(self, token: U) -> Round<U> {
        Round {
            token,
            operation: self.operation,
            version: self.version,
            live: self.live,
            binding: self.binding,
            gate: self.gate,
        }
    }

    fn rejoin(&mut self, a: &Adapter, v: &View<'_>) -> Option<Open> {
        let current = a.join(v).filter(|opened| {
            a.operation == self.operation
                && self.version == a.image.version
                && self.live == opened.live
                && Binding::headless(&opened.saved(v), &v.place.slot).as_ref()
                    == Some(&self.binding)
        });
        if current.is_none() {
            self.gate.invalidate();
        }
        current
    }

    fn check(&mut self, a: &mut Adapter, reply: &Response<'_>) -> bool {
        let registered = &self.live.record.hub.member;
        let obs = classify(&self.binding, reply, Some(registered));
        let confirmed = self
            .gate
            .ledger
            .borrow()
            .read(self.gate.org)
            .slots
            .contains_key(&self.gate.slot);
        // The existing gate has no expected member on an empty slot. On
        // confirmed slots it has the very same member (checked in join),
        // so pass replacement evidence through to retire just this slot.
        if reply.channel != self.live.channel || matches!(obs, Observation::NotAdmitted) {
            self.gate.invalidate();
            return false;
        }
        if !confirmed
            && matches!(
                obs,
                Observation::ReplacedMember | Observation::ReplacedUuid(_)
            )
        {
            a.live.remove(&self.live.record.scope.place);
            self.gate.invalidate();
            return false;
        }
        true
    }
}

#[nolog]
impl Round<Offer> {
    pub(super) fn offer(&self) -> &Offer {
        &self.token
    }
}

#[nolog]
impl Adapter {
    fn round(&mut self, v: &View<'_>) -> Option<(Round<()>, Open)> {
        let opened = self.join(v)?;
        let binding = Binding::headless(&opened.saved(v), &v.place.slot)?;
        let p = &v.place;
        let gate = Gate::new(p.org.0, &p.slot);
        gate.ledger
            .borrow_mut()
            .books
            .insert(p.org.0, self.image.book(p.org));
        Some((
            Round {
                operation: self.issue(),
                version: self.image.version,
                live: opened.live.clone(),
                binding,
                gate,
                token: (),
            },
            opened,
        ))
    }

    // Called only inside the same serialized operation as the last rejoin.
    fn publish_book(&mut self, p: &Place, gate: &Gate) {
        let book = gate.ledger.borrow().read(p.org.0);
        let previous = self.image.book(p.org);
        if previous != book {
            if previous.slots.contains_key(&p.slot) && !book.slots.contains_key(&p.slot) {
                self.live.remove(p);
            }
            self.image.books.insert(p.org, book);
            self.image.version += 1;
            self.issue();
        }
    }

    pub(super) fn begin(&mut self, v: &View<'_>, owner: Owner) -> Option<Round<First>> {
        let (mut r, opened) = self.round(v)?;
        let first = r.gate.begin(owner, &opened.saved(v))?;
        Some(r.advance(first))
    }

    pub(super) fn offer(
        &mut self,
        v: &View<'_>,
        mut r: Round<First>,
        reply: &Response<'_>,
        now: Instant,
    ) -> Option<Round<Offer>> {
        let opened = r.rejoin(self, v)?;
        if !r.check(self, reply) {
            return None;
        }
        let Round {
            operation,
            version,
            live,
            binding,
            mut gate,
            token,
        } = r;
        let result = gate.offer(token, &opened.saved(v), reply, now);
        self.publish_book(&v.place, &gate);
        Some(Round {
            operation,
            version,
            live,
            binding,
            gate,
            token: result?,
        })
    }

    pub(super) fn compare(
        &self,
        v: &View<'_>,
        mut r: Round<Offer>,
        choice: Choice,
        now: Instant,
    ) -> Option<Round<Compared>> {
        let opened = r.rejoin(self, v)?;
        let offer = &r.token;
        let shown = &offer.display;
        let l = choice.listing;
        if choice.place != v.place
            || !offer.handle.matches(&choice.handle)
            || l.origin != shown.origin
            || l.hub != shown.hub_id
            || l.role != "current"
            || l.role != shown.role
            || l.version != shown.version
            || l.fingerprint != shown.fingerprint
        {
            r.gate.invalidate();
            return None;
        }
        let second = r
            .gate
            .confirm(choice.owner, &opened.saved(v), offer, true, now)?;
        Some(r.advance(Compared(second)))
    }

    pub(super) fn finish(
        &mut self,
        v: &View<'_>,
        mut r: Round<Compared>,
        reply: &Response<'_>,
        clock: impl FnOnce() -> Instant,
    ) -> Option<Comparison> {
        let opened = r.rejoin(self, v)?;
        if !r.check(self, reply) {
            return None;
        }
        let saved = opened.saved(v);
        let staged = r.gate.prepare(r.token.0, &saved, reply)?;
        // Reopen at commit. The existing gate still samples the supplied
        // monotonic clock at its decision boundary.
        let current = self.join(v)?;
        if current.live != r.live
            || self.image.version != r.version
            || self.operation != r.operation
        {
            r.gate.invalidate();
            return None;
        }
        let result = r.gate.commit(staged, &current.saved(v), clock, Fault::None);
        self.publish_book(&v.place, &r.gate);
        result.ok()
    }

    pub(super) fn start_refresh(&mut self, v: &View<'_>) -> Option<Round<Refresh>> {
        if !v.session.is_nil() {
            return None;
        }
        let (r, opened) = self.round(v)?;
        let request = r.gate.begin_refresh(&opened.saved(v))?;
        Some(r.advance(request))
    }

    pub(super) fn refresh(
        &mut self,
        v: &View<'_>,
        mut r: Round<Refresh>,
        reply: &Response<'_>,
    ) -> Outcome {
        let Some(opened) = r.rejoin(self, v) else {
            return Outcome::Stale;
        };
        if !r.check(self, reply) {
            return Outcome::Denied;
        }
        let result = r
            .gate
            .refresh(r.token, &opened.saved(v), reply, Fault::None);
        self.publish_book(&v.place, &r.gate);
        result
    }

    pub(super) fn revoke_disabled(&mut self, p: &Place, owner: Owner, session: Uuid) -> Outcome {
        if !self.ready() {
            return Outcome::Denied;
        }
        let book = self.image.book(p.org);
        let Some(recorded) = book.disabled.get(&p.slot).cloned() else {
            return Outcome::Denied;
        };
        let mut gate = Gate::new(p.org.0, &p.slot);
        gate.ledger.borrow_mut().books.insert(p.org.0, book);
        let result = gate.revoke(owner, session, &recorded, Fault::None);
        self.publish_book(p, &gate);
        result
    }
}
