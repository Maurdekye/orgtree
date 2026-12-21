//! D2a. Private negative transitions only. No caller outside the guarded fixture.
//! The caller must close admission and drain affected users before SQL. Each
//! step borrows a separate READ COMMITTED transaction. Roll back on any error,
//! discard the backend on an uncertain commit, and never publish a read grant.
//! Only non-secret, versioned local facts cross the durable boundary.
use super::*;
use serde::{Deserialize, Serialize};

pub(super) mod facts;
pub(super) mod journal;
#[cfg(test)]
pub(super) mod tests;

use facts::{capture, lock_store, Image};

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Store {
    pub(super) installation: Uuid,
    pub(super) root: String,
    pub(super) hosted: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum Kind {
    Revoke(Uuid),
    Continuity(Uuid),
    Account401,
    Drift,
    Member403,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Request {
    pub(super) org: i64,
    pub(super) uuid: Uuid,
    pub(super) slot: String,
    pub(super) incarnation: Uuid,
    pub(super) origin: String,
    pub(super) kind: Kind,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Barrier {
    before: u64,
    reserved: u64,
    settled: u64,
}

#[nolog]
impl Barrier {
    fn new(before: u64) -> Result<Self> {
        let reserved = advance(before)?;
        Ok(Self {
            before,
            reserved,
            settled: advance(reserved)?,
        })
    }
}

// The receipt retains this exact vector after compacting the two images.
// The operation UUID doubles as the planned mutation ID in each affected
// table. The store never reuses an operation, even after settlement.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
struct OrgStep {
    id: i64,
    uuid: Uuid,
    barrier: Barrier,
    membership: (u64, u64),
    // Keep scoped slot identities even after the heavy images are gone.
    slots: Vec<(String, Uuid, Option<Uuid>, Option<(Uuid, Uuid)>)>,
    head: (Option<(u64, Uuid)>, Option<(u64, Uuid)>),
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
struct OriginStep {
    barrier: Barrier,
    generation: Uuid,
    set_revision: u64,
    hold: (u64, u64),
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Plan {
    store: Store,
    pub(super) operation: Uuid,
    request: Request,
    orgs: Vec<OrgStep>,
    origin: Option<OriginStep>,
    registration: Option<Uuid>,
    slot_version: (u64, u64),
    anchor_revision: Option<(u64, u64)>,
    removed_targets: usize,
    // Preserve the original disabled-only revoke subject across compaction.
    retired_subject: Option<(Uuid, Uuid, Uuid, String, String)>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Stage {
    Pending,
    Applied,
    Settled,
}

// Only a future trusted local boundary may supply current Owner / verified
// observation evidence. No decoder, status code, or public construction here.
// A stale preimage cannot be rebased on a new registration by reserve().
pub(super) struct Authorized {
    plan: Plan,
    before: Vec<u8>,
}

#[nolog]
pub(super) fn v4(id: Uuid) -> Result<Uuid> {
    ensure!(
        id.as_bytes()[6] >> 4 == 4 && id.as_bytes()[8] >> 6 == 2,
        "invalid denial UUID"
    );
    Ok(id)
}

#[nolog]
fn encode<T: Serialize>(v: &T) -> Result<Vec<u8>> {
    // Native u64 throughout. No Decimal, floating point or generic JSON value.
    let bytes = serde_json::to_vec(v)?;
    ensure!(bytes.len() <= 4 * 1024 * 1024, "denial image too large");
    Ok(bytes)
}

#[nolog]
impl Plan {
    fn derive(store: &Store, operation: Uuid, request: &Request, image: &Image) -> Result<Self> {
        v4(operation)?;
        let org = image
            .orgs
            .get(&request.org)
            .context("absent initiating org")?;
        let slot = org
            .slots
            .get(&request.slot)
            .context("missing denial slot")?;
        let retire = matches!(request.kind, Kind::Account401 | Kind::Drift);
        let mut orgs = Vec::new();
        for (&id, row) in &image.orgs {
            ensure!(row.busy.is_none(), "org reserved");
            let head = row.d1.head.map(|h| (h.revision, h.mutation));
            let changes_head = id == request.org && request.kind != Kind::Member403;
            let next = if changes_head {
                ensure!(head.is_none_or(|(_, m)| m != operation));
                Some((advance(head.map_or(0, |h| h.0))?, operation))
            } else {
                head
            };
            let rev = row.revision;
            orgs.push(OrgStep {
                id,
                uuid: row.d1.org.uuid,
                barrier: Barrier::new(row.barrier)?,
                slots: row
                    .slots
                    .iter()
                    .map(|(name, s)| {
                        (
                            name.clone(),
                            s.incarnation,
                            s.record.as_ref().map(|r| r.id),
                            row.d1
                                .targets
                                .get(name)
                                .map(|t| (t.slot_incarnation, t.registration_id)),
                        )
                    })
                    .collect(),
                membership: (
                    rev,
                    if id == request.org && retire {
                        advance(rev)?
                    } else {
                        rev
                    },
                ),
                head: (head, next),
            });
        }
        let mut anchor_revision = None;
        let removed_targets = match request.kind {
            Kind::Revoke(hub) | Kind::Continuity(hub) => {
                let anchor = org.d1.anchors.get(&hub).context("unknown anchor")?;
                anchor_revision = Some((anchor.revision, advance(anchor.revision)?));
                if matches!(request.kind, Kind::Revoke(_)) {
                    ensure!(
                        org.d1
                            .targets
                            .get(&request.slot)
                            .is_some_and(|t| t.hub == hub),
                        "missing revoke target"
                    );
                } else {
                    ensure!(
                        slot.enabled && slot.record.as_ref().is_some_and(|r| r.hub == hub),
                        "wrong continuity subject"
                    );
                }
                org.d1.targets.values().filter(|t| t.hub == hub).count()
            }
            Kind::Account401 | Kind::Drift | Kind::Member403 => {
                ensure!(
                    slot.enabled && (request.kind != Kind::Drift || slot.record.is_some()),
                    "wrong registration"
                );
                usize::from(retire && org.d1.targets.contains_key(&request.slot))
            }
        };
        let origin = if let Some(f) = &image.origin {
            ensure!(
                f.busy.is_none() && f.held.is_none() && !f.pending,
                "origin unavailable"
            );
            Some(OriginStep {
                barrier: Barrier::new(f.barrier)?,
                generation: f.generation,
                set_revision: f.set_revision,
                hold: (
                    f.hold_revision,
                    if request.kind == Kind::Member403 {
                        advance(f.hold_revision)?
                    } else {
                        f.hold_revision
                    },
                ),
            })
        } else {
            None
        };
        Ok(Self {
            store: store.clone(),
            operation,
            request: request.clone(),
            orgs,
            origin,
            registration: slot.record.as_ref().map(|r| r.id),
            slot_version: (
                slot.version,
                if retire {
                    advance(slot.version)?
                } else {
                    slot.version
                },
            ),
            anchor_revision,
            removed_targets,
            retired_subject: org.d1.targets.get(&request.slot).map(|t| {
                (
                    t.slot_incarnation,
                    t.registration_id,
                    t.credential_generation,
                    t.owner.clone(),
                    t.registered_at.clone(),
                )
            }),
        })
    }
}
