//! Synchronous in-memory model. The only success visible to the comparison
//! caller remains the public display. No trust adapter or receiver session.
use super::binding::Subject;
use super::*;
use std::collections::BTreeMap;

mod adapter;
mod controls;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Suspension {
    Continuity,
    Revoked,
}

#[derive(Clone, PartialEq, Eq)]
struct Anchor {
    // Highest immutable version is the high-water mark. Earlier unconfirmed
    // links from the offer never enter this map.
    keys: BTreeMap<u64, [u8; 32]>,
    suspended: Option<Suspension>,
    revision: u64,
}

#[derive(Clone, PartialEq, Eq)]
struct Confirmation {
    subject: Subject,
    member: String,
}

#[derive(Clone, Default, PartialEq, Eq)]
struct Book {
    revision: u64,
    anchors: BTreeMap<Uuid, Anchor>,
    slots: BTreeMap<String, Confirmation>,
    // Inactive targets only. Disable permits offline revoke, never refresh.
    disabled: BTreeMap<String, Subject>,
}

// The entire org book is the write unit for this small double. Its revision
// fences alias changes and delete/reinsert even with identical field values.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct Expected {
    org: i64,
    uuid: Uuid,
    slot: String,
    revision: u64,
    anchor_revision: Option<u64>,
    confirmation: Option<Confirmation>,
    disabled: Option<Subject>,
    barrier: u64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Effect {
    Confirm,
    Rotate,
    Suspend,
    Retire,
}

enum Decision {
    Deny,
    Offer(Evidence),
    Unchanged,
    Write(Book, Effect),
}

// Private to this module. Only a matching live Confirming attempt supplies
// the first-probe evidence and its independently confirmed comparison.
enum Purpose<'a> {
    Offer,
    Confirm(&'a Evidence),
    Refresh,
}

#[nolog]
impl Book {
    fn suspended(&self, id: Uuid, reason: Suspension) -> Option<Self> {
        let mut next = self.clone();
        let a = next.anchors.get_mut(&id)?;
        if a.suspended != Some(Suspension::Revoked) {
            a.suspended = Some(reason);
        }
        a.revision = a.revision.checked_add(1)?;
        next.slots
            .retain(|_, c| c.subject.registered_instance != id);
        next.disabled.retain(|_, s| s.registered_instance != id);
        Some(next)
    }

    fn retired(&self, slot: &str) -> Self {
        let mut next = self.clone();
        next.slots.remove(slot);
        next.disabled.remove(slot);
        next
    }

    // Pure. No in-place additions during validation. The authenticated
    // chain verifier checked every endorsement, including the path from
    // the retained high-water through any newly advertised successors.
    fn decide(&self, s: &Subject, observation: Observation, purpose: Purpose<'_>) -> Decision {
        let id = s.registered_instance;
        let previous = self.anchors.get(&id);
        let suspend = || {
            self.suspended(id, Suspension::Continuity)
                .map_or(Decision::Deny, |b| Decision::Write(b, Effect::Suspend))
        };
        let evidence = match observation {
            Observation::NotAdmitted => return Decision::Deny,
            Observation::ReplacedUuid(other) if other == id => return Decision::Deny,
            Observation::ReplacedUuid(_) | Observation::ReplacedMember => {
                return if self.slots.contains_key(&s.slot) || self.disabled.contains_key(&s.slot) {
                    Decision::Write(self.retired(&s.slot), Effect::Retire)
                } else {
                    Decision::Deny
                };
            }
            Observation::ContinuityFailure => return suspend(),
            Observation::Valid(e) => e,
        };
        let Some((&version, &key)) = evidence.keys.last_key_value() else {
            return suspend();
        };
        if let Some(a) = previous {
            // Includes rollback and a valid chain skipping a trusted version.
            if a.keys.is_empty() || a.keys.iter().any(|(v, k)| evidence.keys.get(v) != Some(k)) {
                return suspend();
            }
        }
        let effect = match purpose {
            Purpose::Offer => return Decision::Offer(evidence),
            Purpose::Confirm(first) if first == &evidence => Effect::Confirm,
            Purpose::Confirm(_) => return Decision::Deny,
            Purpose::Refresh => {
                let Some(a) = previous else {
                    return Decision::Deny;
                };
                let Some(c) = self.slots.get(&s.slot) else {
                    return Decision::Deny;
                };
                if a.suspended.is_some() {
                    return Decision::Deny;
                }
                if &c.subject != s || c.member != evidence.member_id {
                    return Decision::Write(self.retired(&s.slot), Effect::Retire);
                }
                if a.keys.contains_key(&version) {
                    return Decision::Unchanged;
                }
                Effect::Rotate
            }
        };

        let mut next = self.clone();
        let a = next.anchors.entry(id).or_insert_with(|| Anchor {
            keys: BTreeMap::from([(version, key)]),
            suspended: None,
            revision: 0,
        });
        let high = *a.keys.last_key_value().unwrap().0;
        let Some(rev) = a.revision.checked_add(1) else {
            return Decision::Deny;
        };
        a.keys
            .extend(evidence.keys.into_iter().filter(|(v, _)| *v > high));
        a.revision = rev;
        if effect == Effect::Confirm {
            a.suspended = None;
            next.disabled.remove(&s.slot);
            next.slots.insert(
                s.slot.clone(),
                Confirmation {
                    subject: s.clone(),
                    member: evidence.member_id,
                },
            );
        }
        Decision::Write(next, effect)
    }
}

enum Fault {
    None,
    Failed,
    AbortedLostReply,
    CommittedLostReply,
}
#[derive(PartialEq, Eq)]
enum Outcome {
    Applied,
    // Authentic account drift committed a retirement, never a renewal.
    Retired,
    Denied,
    Stale,
    Failed,
    Uncertain,
}

struct Write {
    expected: Expected,
    after: Book,
    effect: Effect,
}

// Separate fail-closed intent, retained through simulated client restart.
// Actual crash-safe journaling and reconciliation need a storage design.
struct Hold {
    before: Book,
    after: Book,
    must_retry: bool,
}

#[derive(Default)]
pub(super) struct Ledger {
    books: BTreeMap<i64, Book>,
    holds: BTreeMap<i64, Hold>,
    barriers: BTreeMap<i64, u64>,
}

#[nolog]
impl Ledger {
    fn read(&self, org: i64) -> Book {
        self.books.get(&org).cloned().unwrap_or_default()
    }

    fn expected(&self, org: i64, slot: &str, uuid: Uuid) -> Option<Expected> {
        let barrier = self.barriers.get(&org).copied().unwrap_or(0);
        if self.holds.contains_key(&org) || barrier == u64::MAX {
            return None;
        }
        let b = self.read(org);
        if b.revision == u64::MAX || b.anchors.get(&uuid).is_some_and(|a| a.revision == u64::MAX) {
            return None;
        }
        Some(Expected {
            org,
            uuid,
            slot: slot.to_owned(),
            revision: b.revision,
            anchor_revision: b.anchors.get(&uuid).map(|a| a.revision),
            confirmation: b.slots.get(slot).cloned(),
            disabled: b.disabled.get(slot).cloned(),
            barrier,
        })
    }

    fn current(&self, x: &Expected) -> bool {
        self.expected(x.org, &x.slot, x.uuid).as_ref() == Some(x)
    }

    fn apply(&mut self, mut write: Write, fault: Fault) -> Outcome {
        let x = &write.expected;
        if !self.current(x) {
            return Outcome::Stale;
        }
        let Some(rev) = x.revision.checked_add(1) else {
            return Outcome::Denied;
        };
        write.after.revision = rev;
        let before = self.read(x.org);
        let adverse = matches!(write.effect, Effect::Suspend | Effect::Retire);
        // The single replacement is the only publication to simulated storage.
        if matches!(fault, Fault::None | Fault::CommittedLostReply) {
            self.books.insert(x.org, write.after.clone());
        }
        if matches!(fault, Fault::None) {
            return Outcome::Applied;
        }
        self.barriers.insert(x.org, x.barrier + 1);
        self.holds.insert(
            x.org,
            Hold {
                before,
                after: write.after,
                must_retry: adverse,
            },
        );
        if matches!(fault, Fault::Failed) {
            Outcome::Failed
        } else {
            Outcome::Uncertain
        }
    }

    // No retry of a positive ambiguous decision. A failed denial needs its
    // exact write first. Neither retry nor readback validates a session.
    fn retry_denial(&mut self, org: i64) -> bool {
        let Some(h) = self.holds.get(&org) else {
            return false;
        };
        if !h.must_retry || self.read(org) != h.before {
            return false;
        }
        self.books.insert(org, h.after.clone());
        true
    }

    fn readback(&mut self, org: i64) -> Option<Book> {
        let h = self.holds.get(&org)?;
        let observed = self.read(org);
        if observed != h.after && (h.must_retry || observed != h.before) {
            return None;
        }
        self.holds.remove(&org);
        Some(observed)
    }
}

// This value stays inside the module. An outstanding write is revocable
// until commit, including after all signature and comparison checks.
struct Final {
    second: Second,
    write: Write,
}

struct Refresh {
    lifetime: Arc<()>,
    binding: Binding,
    expected: Expected,
}

#[nolog]
impl Gate {
    pub(super) fn current(&self, attempt: &Attempt) -> bool {
        self.ledger.borrow().current(&attempt.expected)
    }

    pub(super) fn start_version(&self, binding: &Binding) -> Option<Expected> {
        let subject = &binding.subject;
        if subject.org != self.org || subject.slot != self.slot {
            return None;
        }
        let mut db = self.ledger.borrow_mut();
        let x = db.expected(self.org, &self.slot, subject.registered_instance)?;
        if x.confirmation
            .as_ref()
            .map(|c| &c.subject)
            .or(x.disabled.as_ref())
            .is_some_and(|old| old != subject)
        {
            // Registration, installation or slot changed. Retire only the
            // stale association, then require a new explicit comparison.
            let after = db.read(self.org).retired(&self.slot);
            db.apply(
                Write {
                    expected: x,
                    after,
                    effect: Effect::Retire,
                },
                Fault::None,
            );
            return None;
        }
        Some(x)
    }

    pub(super) fn first_observation(
        &self,
        attempt: &Attempt,
        reply: &Response<'_>,
    ) -> Option<Evidence> {
        if !self.current(attempt) {
            return None;
        }
        let book = self.ledger.borrow().read(self.org);
        let b = &attempt.binding;
        let member = attempt
            .expected
            .confirmation
            .as_ref()
            .map(|c| c.member.as_str());
        match book.decide(&b.subject, classify(b, reply, member), Purpose::Offer) {
            Decision::Offer(e) => Some(e),
            Decision::Write(after, effect) => {
                self.ledger.borrow_mut().apply(
                    Write {
                        expected: attempt.expected.clone(),
                        after,
                        effect,
                    },
                    Fault::None,
                );
                None
            }
            _ => None,
        }
    }

    // No caller can submit an evidence object or a successful verdict. The
    // consumed offer remains in Confirming and cancellable through staging.
    fn prepare(
        &mut self,
        second: Second,
        saved: &Saved<'_>,
        reply: &Response<'_>,
    ) -> Option<Final> {
        let a = self.pending.as_ref()?;
        if !Arc::ptr_eq(&a.generation, &second.0) {
            return None;
        }
        let Phase::Confirming { evidence, .. } = &a.phase else {
            return None;
        };
        if self.current(a) && Binding::capture(saved, &self.slot).as_ref() == Some(&a.binding) {
            let book = self.ledger.borrow().read(self.org);
            let result = book.decide(
                &a.binding.subject,
                classify(&a.binding, reply, Some(&evidence.member_id)),
                Purpose::Confirm(evidence),
            );
            if let Decision::Write(after, effect) = result {
                return Some(Final {
                    second,
                    write: Write {
                        expected: a.expected.clone(),
                        after,
                        effect,
                    },
                });
            }
        }
        self.invalidate();
        None
    }

    // Cancellation and commit both require &mut self. A cancelled or
    // superseded ticket cannot consume a replacement attempt. No await here.
    fn commit(
        &mut self,
        staged: Final,
        saved: &Saved<'_>,
        clock: impl FnOnce() -> Instant,
        fault: Fault,
    ) -> Result<Comparison, Outcome> {
        let a = self.take(&staged.second.0).ok_or(Outcome::Stale)?;
        let Phase::Confirming {
            deadline, evidence, ..
        } = a.phase
        else {
            return Err(Outcome::Stale);
        };
        let mut db = self.ledger.borrow_mut();
        if Binding::capture(saved, &self.slot).as_ref() != Some(&a.binding)
            || a.expected != staged.write.expected
            || !db.current(&a.expected)
            || clock() >= deadline
        {
            return Err(Outcome::Stale);
        }
        let effect = staged.write.effect;
        match db.apply(staged.write, fault) {
            Outcome::Applied if effect == Effect::Confirm => Ok(evidence.display),
            Outcome::Applied => Err(Outcome::Denied),
            error => Err(error),
        }
    }

    pub(super) fn finish_with_ledger(
        &mut self,
        second: Second,
        saved: &Saved<'_>,
        reply: &Response<'_>,
        clock: impl FnOnce() -> Instant,
    ) -> Option<Comparison> {
        let staged = self.prepare(second, saved, reply)?;
        self.commit(staged, saved, clock, Fault::None).ok()
    }

    fn begin_refresh(&self, saved: &Saved<'_>) -> Option<Refresh> {
        let binding = Binding::headless(saved, &self.slot)?;
        let expected = self.start_version(&binding)?;
        expected.confirmation.as_ref()?;
        Some(Refresh {
            lifetime: self.lifetime.clone(),
            binding,
            expected,
        })
    }

    fn refresh(
        &self,
        request: Refresh,
        saved: &Saved<'_>,
        reply: &Response<'_>,
        fault: Fault,
    ) -> Outcome {
        let Refresh {
            lifetime,
            binding,
            expected,
        } = request;
        if !Arc::ptr_eq(&lifetime, &self.lifetime) {
            return Outcome::Stale;
        }
        if expected.org != self.org || expected.slot != self.slot {
            return Outcome::Stale;
        }
        let Some(c) = expected.confirmation.as_ref() else {
            return Outcome::Denied;
        };
        let observation = classify(&binding, reply, Some(&c.member));
        let mut db = self.ledger.borrow_mut();
        if !db.current(&expected) || Binding::headless(saved, &self.slot).as_ref() != Some(&binding)
        {
            return Outcome::Stale;
        }
        match db
            .read(self.org)
            .decide(&binding.subject, observation, Purpose::Refresh)
        {
            Decision::Unchanged => Outcome::Applied,
            Decision::Write(after, effect) => {
                match db.apply(
                    Write {
                        expected,
                        after,
                        effect,
                    },
                    fault,
                ) {
                    Outcome::Applied if effect != Effect::Rotate => Outcome::Denied,
                    outcome => outcome,
                }
            }
            _ => Outcome::Denied,
        }
    }

    // Local settings events invalidate attempts by revision even when no
    // confirmation exists. A transient token hold alone is not removal.
    fn lifecycle(&mut self, event: Lifecycle) -> Outcome {
        self.invalidate();
        let mut db = self.ledger.borrow_mut();
        let mut after = db.read(self.org);
        let removed = after.slots.remove(&self.slot);
        let id = removed
            .as_ref()
            .map_or(Uuid::nil(), |c| c.subject.registered_instance);
        let Some(expected) = db.expected(self.org, &self.slot, id) else {
            return Outcome::Denied;
        };
        match event {
            Lifecycle::Disable => {
                if let Some(c) = removed {
                    after.disabled.insert(self.slot.clone(), c.subject);
                }
            }
            Lifecycle::Remove => {
                after.disabled.remove(&self.slot);
            }
            Lifecycle::Trash => {
                after.slots.clear();
                after.disabled.clear();
            }
        }
        db.apply(
            Write {
                expected,
                after,
                effect: Effect::Retire,
            },
            Fault::None,
        )
    }

    // No live Part, health, token, settings or inbox is required. The org
    // revision (or the uncertainty barrier) invalidates every alias ticket,
    // including a verified comparison still waiting for commit.
    fn revoke(&mut self, owner: Owner, session: Uuid, recorded: &Subject, fault: Fault) -> Outcome {
        if owner.session(self.org, &self.slot, Action::Revoke) != Some(session) {
            return Outcome::Denied;
        }
        let mut db = self.ledger.borrow_mut();
        let book = db.read(self.org);
        let target = book
            .slots
            .get(&self.slot)
            .map(|c| &c.subject)
            .or_else(|| book.disabled.get(&self.slot));
        if target != Some(recorded) {
            return Outcome::Denied;
        }
        let id = recorded.registered_instance;
        let Some(expected) = db.expected(self.org, &self.slot, id) else {
            return Outcome::Denied;
        };
        let Some(after) = book.suspended(id, Suspension::Revoked) else {
            return Outcome::Denied;
        };
        db.apply(
            Write {
                expected,
                after,
                effect: Effect::Suspend,
            },
            fault,
        )
    }
}

enum Lifecycle {
    Disable,
    Remove,
    Trash,
}
