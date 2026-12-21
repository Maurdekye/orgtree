//! One serialized in-memory adapter. All accounts, owner choices, channels
//! and server attestations are supplied by controls. No live providers.
//! One outstanding operation at a time is sufficient for this model.
use super::super::binding::{Channel, External, Revisions};
use super::*;
use crate::net::{receiver, tokens, Part};

mod sealed;
use sealed::{Blob, Kind, Location, Opened, Sealer, Target};
mod account;
use account::{Live, Record, View};
mod comparison;
mod controls;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Org(i64, Uuid);

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Place {
    org: Org,
    slot: String,
}

#[derive(Clone, PartialEq, Eq)]
struct Row {
    origin: String,
    incarnation: Uuid,
    enabled: bool,
    registration: Option<Record>,
}

#[derive(Clone, PartialEq, Eq)]
enum Fence {
    Pending(Target),
    Finalized(Target),
}

// No opened credentials or volatile request evidence in this image. The
// entire image revision fences first insert, alias updates and stale clears.
#[derive(Default, Clone, PartialEq, Eq)]
struct Image {
    version: u64,
    rows: BTreeMap<Place, Row>,
    books: BTreeMap<Org, Book>,
    fences: BTreeMap<String, Fence>,
    held: BTreeSet<String>,
}

#[nolog]
impl Image {
    fn book(&self, org: Org) -> Book {
        self.books.get(&org).cloned().unwrap_or_default()
    }

    fn retire(&mut self, p: &Place, disable: bool) -> Option<()> {
        let book = self.books.entry(p.org).or_default();
        book.revision = book.revision.checked_add(1)?;
        let removed = book.slots.remove(&p.slot);
        if disable {
            if let Some(c) = removed {
                book.disabled.insert(p.slot.clone(), c.subject);
            }
        } else {
            book.disabled.remove(&p.slot);
        }
        Some(())
    }
}

// The blob lives on the opposite side of the modeled atomic boundary.
// Remember exactly which target was present at the uncertain write.
struct Uncertain {
    before: Image,
    after: Image,
    origin: String,
    file: Option<Target>,
}

struct Adapter {
    image: Image,
    files: BTreeMap<String, Blob>,
    sealer: Sealer,
    uncertain: Option<Uncertain>,
    live: BTreeMap<Place, Live>,
    operation: Uuid,
}

// Neither a stale intent nor a successful save reply can establish a
// registration. Finalization requires the exact pending operation.
struct Intent {
    version: u64,
    previous: Option<Fence>,
    blob: Blob,
}

#[nolog]
impl Adapter {
    fn new() -> Self {
        Self {
            image: Image::default(),
            files: BTreeMap::new(),
            sealer: Sealer::new(),
            uncertain: None,
            live: BTreeMap::new(),
            operation: Uuid::new_v4(),
        }
    }

    fn restart(&mut self) {
        self.operation = Uuid::new_v4();
        self.live.clear();
    }

    fn issue(&mut self) -> Uuid {
        self.operation = Uuid::new_v4();
        self.operation
    }

    fn ready(&self) -> bool {
        self.uncertain.is_none() && self.image.version < u64::MAX
    }

    // Callers stage and apply in one mutable borrow after checking the
    // initiating version. No network, callbacks or await at publication.
    fn apply(&mut self, mut after: Image, origin: &str, fault: Fault) -> Outcome {
        if !self.ready() {
            return Outcome::Denied;
        }
        after.version = self.image.version + 1;
        self.issue();
        if matches!(fault, Fault::None) {
            self.image = after;
            return Outcome::Applied;
        }
        let hold = Uncertain {
            before: self.image.clone(),
            after,
            origin: origin.to_owned(),
            file: self.files.get(origin).map(Blob::target),
        };
        if matches!(fault, Fault::CommittedLostReply) {
            self.image = hold.after.clone();
        }
        self.uncertain = Some(hold);
        // Also invalidate account evidence on an aborted adverse clear,
        // even without restart. Readback itself never recreates it.
        self.live.clear();
        if matches!(fault, Fault::Failed) {
            Outcome::Failed
        } else {
            Outcome::Uncertain
        }
    }

    fn reconcile(&mut self, observed: &Image) -> bool {
        let Some(h) = &self.uncertain else {
            return false;
        };
        if observed != &self.image || (observed != &h.before && observed != &h.after) {
            return false;
        }
        match (self.files.get(&h.origin), &h.file) {
            (None, None) => {}
            (Some(file), Some(expected)) if self.sealer.open(file, expected).is_some() => {}
            _ => return false,
        }
        self.uncertain = None;
        self.restart();
        true
    }

    // Every call models an explicit settings mutation. None removes the
    // slot. Disable keeps only the recorded offline revoke target.
    fn configure(&mut self, p: &Place, setting: Option<(&str, bool)>) -> Option<()> {
        if !self.ready() || p.org.0 <= 0 || p.org.1.is_nil() || p.slot.is_empty() {
            return None;
        }
        let mut next = self.image.clone();
        next.retire(p, matches!(setting, Some((_, false))))?;
        next.rows.remove(p);
        if let Some((origin, enabled)) = setting {
            next.rows.insert(
                p.clone(),
                Row {
                    origin: origin.to_owned(),
                    enabled,
                    incarnation: Uuid::new_v4(),
                    registration: None,
                },
            );
        }
        self.live.remove(p);
        self.apply(next, "", Fault::None);
        Some(())
    }

    fn propose(&mut self, location: Location, kind: Kind, plain: &[u8]) -> Option<Intent> {
        let previous = self.image.fences.get(&location.origin).cloned();
        if !self.ready() || matches!(previous, Some(Fence::Pending(_))) {
            return None;
        }
        let blob = self.sealer.seal(location, kind, plain)?;
        self.sealer.open(&blob, &blob.target())?;
        Some(Intent {
            version: self.image.version,
            previous,
            blob,
        })
    }

    fn start_save(&mut self, intent: &Intent, fault: Fault) -> Outcome {
        let origin = &intent.blob.label.location.origin;
        if !self.ready()
            || self.image.version != intent.version
            || self.image.fences.get(origin) != intent.previous.as_ref()
            || self
                .sealer
                .open(&intent.blob, &intent.blob.target())
                .is_none()
        {
            return Outcome::Stale;
        }
        let mut next = self.image.clone();
        next.fences
            .insert(origin.clone(), Fence::Pending(intent.blob.target()));
        for (p, row) in &self.image.rows {
            if row.origin == *origin && row.enabled {
                if next.retire(p, false).is_none() {
                    return Outcome::Denied;
                }
                next.rows.get_mut(p).unwrap().registration = None;
            }
        }
        self.live
            .retain(|_, live| live.record.scope.origin != *origin);
        self.apply(next, origin, fault)
    }

    fn replace(&mut self, intent: &Intent) -> bool {
        let origin = &intent.blob.label.location.origin;
        if !self.ready()
            || self.image.fences.get(origin) != Some(&Fence::Pending(intent.blob.target()))
        {
            return false;
        }
        self.files.insert(origin.clone(), intent.blob.clone());
        true
    }

    fn finalize(&mut self, intent: &Intent, fault: Fault) -> Outcome {
        let target = intent.blob.target();
        let origin = &intent.blob.label.location.origin;
        if !self.ready()
            || self.image.fences.get(origin) != Some(&Fence::Pending(target.clone()))
            || self
                .files
                .get(origin)
                .and_then(|b| self.sealer.open(b, &target))
                .is_none()
        {
            return Outcome::Denied;
        }
        let mut next = self.image.clone();
        next.fences.insert(origin.clone(), Fence::Finalized(target));
        next.held.remove(origin);
        self.apply(next, origin, fault)
    }
}
