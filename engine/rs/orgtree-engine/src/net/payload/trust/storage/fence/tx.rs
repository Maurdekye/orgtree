//! Additive READ COMMITTED PostgreSQL fencing transactions (D2b-1).
//! Preserves D2a schema and denial_pg unchanged. Enforces common lock order:
//! `denial_store -> fence_store -> fence_key_usage -> fence_origin ->
//!  denial_origin -> sorted union ot.orgs (FOR NO KEY UPDATE) -> D1 ->
//!  denial_org -> denial_slot`.
use super::seal::{
    authenticate_manifest, digests_equal, AuthenticatedManifest, EnrolledKey, PreparedSave,
};
use super::*;
use tokio_postgres::Client;

/// Committed pre-seal budget receipt minted strictly by `reserve_seal_usage`
/// (`TX_SEAL_RESERVE`) BEFORE calling RNG or AEAD. Non-Clone, non-Copy.
pub(super) struct PreSealReceipt {
    installation: Uuid,
    key_epoch: Uuid,
    reserved_count: u64,
    max_seals: u64,
}

#[nolog]
impl PreSealReceipt {
    pub(super) fn installation(&self) -> Uuid {
        self.installation
    }

    pub(super) fn key_epoch(&self) -> Uuid {
        self.key_epoch
    }

    pub(super) fn reserved_count(&self) -> u64 {
        self.reserved_count
    }

    pub(super) fn max_seals(&self) -> u64 {
        self.max_seals
    }

    #[cfg(test)]
    pub(super) fn for_offline_unit_test(
        installation: Uuid,
        key_epoch: Uuid,
        reserved_count: u64,
        max_seals: u64,
    ) -> Result<Self> {
        v4(installation)?;
        v4(key_epoch)?;
        ensure!(
            reserved_count > 0 && reserved_count <= max_seals,
            "invalid offline unit test receipt"
        );
        Ok(Self {
            installation,
            key_epoch,
            reserved_count,
            max_seals,
        })
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct PendingStore {
    pub(super) op: Uuid,
    pub(super) origin: String,
    pub(super) old_digest: Option<[u8; 32]>,
    pub(super) new_digest: [u8; 32],
    pub(super) seal_count: u64,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct FenceStoreRow {
    pub(super) key_epoch: Uuid,
    pub(super) file_revision: u64,
    pub(super) finalized_digest: Option<[u8; 32]>,
    pub(super) quarantined: bool,
    pub(super) last_seal_count: u64,
    pub(super) pending: Option<PendingStore>,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct PendingOrigin {
    pub(super) op: Uuid,
    pub(super) old_generation: Option<Uuid>,
    pub(super) new_generation: Uuid,
    pub(super) kind: EntryKind,
    pub(super) entry_digest: [u8; 32],
    pub(super) captured_hold_revision: Option<u64>,
    pub(super) captured_hold_generation: Option<Uuid>,
    pub(super) captured_hold_mutation: Option<Uuid>,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct FenceOriginRow {
    pub(super) origin: String,
    pub(super) fence_revision: u64,
    pub(super) finalized_kind: OriginKind,
    pub(super) finalized_generation: Option<Uuid>,
    pub(super) finalized_entry_digest: Option<[u8; 32]>,
    pub(super) pending: Option<PendingOrigin>,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct DenialOriginRow {
    pub(super) origin: String,
    pub(super) generation: Uuid,
    pub(super) pending: bool,
    pub(super) member_count: i32,
    pub(super) set_revision: u64,
    pub(super) hold_revision: u64,
    pub(super) held: Option<Uuid>,
    pub(super) hold_mutation: Option<Uuid>,
    pub(super) barrier: u64,
    pub(super) busy: Option<Uuid>,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct ReservedSave {
    pub(super) operation: Uuid,
    pub(super) origin: String,
    pub(super) affected_orgs: BTreeSet<i64>,
    pub(super) base_file_revision: u64,
    pub(super) base_fence_revision: u64,
    pub(super) old_file_digest: Option<[u8; 32]>,
    pub(super) new_file_digest: [u8; 32],
    pub(super) old_generation: Option<Uuid>,
    pub(super) new_generation: Uuid,
    pub(super) kind: EntryKind,
    pub(super) entry_digest: [u8; 32],
    pub(super) seal_count: u64,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) enum FinalizeOutcome {
    Finalized {
        file_revision: u64,
        fence_revision: u64,
        generation: Uuid,
        kind: EntryKind,
        cleared_hold: bool,
    },
    Quarantined(&'static str),
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) enum RecoveryAction {
    Clean,
    AbortedPending,
    FinalizedPending(FinalizeOutcome),
    Quarantined(&'static str),
}

pub(super) struct UnionScope {
    pub(super) all_orgs: BTreeSet<i64>,
    pub(super) active: BTreeMap<i64, denial::facts::OrgImage>,
    pub(super) trashed: BTreeSet<i64>,
    pub(super) origin_slot_count: i32,
}

#[nolog]
pub(super) async fn load_fence_store(tx: &Transaction<'_>, store: &Store) -> Result<FenceStoreRow> {
    let r = tx
        .query_one(
            "SELECT key_epoch,file_revision,finalized_digest,quarantined,last_seal_count,
                    pending_op,pending_origin,pending_old_digest,pending_new_digest,pending_seal_count
             FROM ot.fence_store WHERE installation=$1 FOR NO KEY UPDATE",
            &[&store.installation],
        )
        .await?;
    let key_epoch = v4(r.try_get(0)?)?;
    let file_revision = number(r.try_get(1)?)?;
    let finalized_digest = r
        .try_get::<_, Option<Vec<u8>>>(2)?
        .map(|v| parse_digest32(&v))
        .transpose()?;
    let quarantined: bool = r.try_get(3)?;
    let last_seal_count = number(r.try_get(4)?)?;
    let pending = match (
        r.try_get::<_, Option<Uuid>>(5)?,
        r.try_get::<_, Option<String>>(6)?,
        r.try_get::<_, Option<Vec<u8>>>(7)?,
        r.try_get::<_, Option<Vec<u8>>>(8)?,
        r.try_get::<_, Option<Decimal>>(9)?,
    ) {
        (None, None, None, None, None) => None,
        (Some(op), Some(origin), old_d, Some(new_d), Some(sc)) => {
            denial::facts::address(&origin, store)?;
            Some(PendingStore {
                op: v4(op)?,
                origin,
                old_digest: old_d.map(|v| parse_digest32(&v)).transpose()?,
                new_digest: parse_digest32(&new_d)?,
                seal_count: number(sc)?,
            })
        }
        _ => bail!("inconsistent pending fence_store columns"),
    };
    Ok(FenceStoreRow {
        key_epoch,
        file_revision,
        finalized_digest,
        quarantined,
        last_seal_count,
        pending,
    })
}

#[nolog]
async fn load_fence_origins(
    tx: &Transaction<'_>,
    store: &Store,
) -> Result<BTreeMap<String, FenceOriginRow>> {
    let rows = tx
        .query(
            "SELECT origin,fence_revision,finalized_kind,finalized_generation,finalized_entry_digest,
                    pending_op,pending_old_generation,pending_new_generation,pending_kind,
                    pending_entry_digest,captured_hold_revision,captured_hold_generation,captured_hold_mutation
             FROM ot.fence_origin WHERE installation=$1
             ORDER BY origin COLLATE \"C\" LIMIT 65 FOR NO KEY UPDATE",
            &[&store.installation],
        )
        .await?;
    ensure!(
        rows.len() <= MAX_MANIFEST_ENTRIES,
        "fence_origin count over limit"
    );
    let mut map = BTreeMap::new();
    for r in rows {
        let origin: String = r.try_get(0)?;
        denial::facts::address(&origin, store)?;
        let fence_revision = number(r.try_get(1)?)?;
        let finalized_kind = OriginKind::parse(r.try_get(2)?)?;
        let finalized_generation = r.try_get::<_, Option<Uuid>>(3)?.map(v4).transpose()?;
        let finalized_entry_digest = r
            .try_get::<_, Option<Vec<u8>>>(4)?
            .map(|v| parse_digest32(&v))
            .transpose()?;
        let pending = match (
            r.try_get::<_, Option<Uuid>>(5)?,
            r.try_get::<_, Option<Uuid>>(6)?,
            r.try_get::<_, Option<Uuid>>(7)?,
            r.try_get::<_, Option<&str>>(8)?,
            r.try_get::<_, Option<Vec<u8>>>(9)?,
            r.try_get::<_, Option<Decimal>>(10)?,
            r.try_get::<_, Option<Uuid>>(11)?,
            r.try_get::<_, Option<Uuid>>(12)?,
        ) {
            (None, None, None, None, None, None, None, None) => None,
            (
                Some(op),
                old_gen,
                Some(new_gen),
                Some(kind_s),
                Some(ed),
                cap_rev,
                cap_gen,
                cap_mut,
            ) => Some(PendingOrigin {
                op: v4(op)?,
                old_generation: old_gen.map(v4).transpose()?,
                new_generation: v4(new_gen)?,
                kind: EntryKind::parse(kind_s)?,
                entry_digest: parse_digest32(&ed)?,
                captured_hold_revision: cap_rev.map(number).transpose()?,
                captured_hold_generation: cap_gen.map(v4).transpose()?,
                captured_hold_mutation: cap_mut.map(v4).transpose()?,
            }),
            _ => bail!("inconsistent pending fence_origin columns"),
        };
        let row = FenceOriginRow {
            origin: origin.clone(),
            fence_revision,
            finalized_kind,
            finalized_generation,
            finalized_entry_digest,
            pending,
        };
        ensure!(map.insert(origin, row).is_none(), "duplicate fence_origin");
    }
    Ok(map)
}

#[nolog]
async fn load_denial_origins(
    tx: &Transaction<'_>,
    store: &Store,
) -> Result<BTreeMap<String, DenialOriginRow>> {
    let rows = tx
        .query(
            "SELECT origin,generation,pending,member_count,set_revision,hold_revision,
                    held,hold_mutation,barrier,busy
             FROM ot.denial_origin WHERE installation=$1
             ORDER BY origin COLLATE \"C\" LIMIT 65 FOR NO KEY UPDATE",
            &[&store.installation],
        )
        .await?;
    ensure!(
        rows.len() <= MAX_MANIFEST_ENTRIES,
        "denial_origin count over limit"
    );
    let mut map = BTreeMap::new();
    for r in rows {
        let origin: String = r.try_get(0)?;
        denial::facts::address(&origin, store)?;
        let generation = v4(r.try_get(1)?)?;
        let held = r.try_get::<_, Option<Uuid>>(6)?.map(v4).transpose()?;
        let hold_mutation = r.try_get::<_, Option<Uuid>>(7)?.map(v4).transpose()?;
        ensure!(
            held.is_none_or(|h| h == generation) && held.is_none() == hold_mutation.is_none(),
            "inconsistent denial_origin hold"
        );
        let row = DenialOriginRow {
            origin: origin.clone(),
            generation,
            pending: r.try_get(2)?,
            member_count: r.try_get(3)?,
            set_revision: number(r.try_get(4)?)?,
            hold_revision: number(r.try_get(5)?)?,
            held,
            hold_mutation,
            barrier: number(r.try_get(8)?)?,
            busy: r.try_get::<_, Option<Uuid>>(9)?.map(v4).transpose()?,
        };
        ensure!(map.insert(origin, row).is_none(), "duplicate denial_origin");
    }
    Ok(map)
}

#[nolog]
async fn load_key_usage(
    tx: &Transaction<'_>,
    store: &Store,
    key_epoch: Uuid,
) -> Result<(u64, u64)> {
    let r = tx
        .query_one(
            "SELECT seal_count,max_seals FROM ot.fence_key_usage
             WHERE installation=$1 AND key_epoch=$2 FOR NO KEY UPDATE",
            &[&store.installation, &key_epoch],
        )
        .await?;
    let count = number(r.try_get(0)?)?;
    let max_seals = number(r.try_get(1)?)?;
    ensure!(
        max_seals > 0 && count <= max_seals,
        "invalid fence_key_usage counter"
    );
    Ok((count, max_seals))
}

#[nolog]
pub(super) async fn verify_cross_table_invariants(
    tx: &Transaction<'_>,
    store: &Store,
) -> Result<(
    FenceStoreRow,
    BTreeMap<String, FenceOriginRow>,
    BTreeMap<String, DenialOriginRow>,
)> {
    let fs = load_fence_store(tx, store).await?;
    let (seal_count, max_seals) = load_key_usage(tx, store, fs.key_epoch).await?;
    let fence_origins = load_fence_origins(tx, store).await?;
    let denial_origins = load_denial_origins(tx, store).await?;

    ensure!(
        (fs.file_revision == 0) == fs.finalized_digest.is_none(),
        "inconsistent file_revision and finalized_digest"
    );
    ensure!(
        fs.last_seal_count <= seal_count && seal_count <= max_seals,
        "inconsistent fence_store and fence_key_usage counts"
    );

    let pending_origins: Vec<&FenceOriginRow> = fence_origins
        .values()
        .filter(|fo| fo.pending.is_some())
        .collect();
    match &fs.pending {
        None => ensure!(pending_origins.is_empty(), "orphan pending fence_origin"),
        Some(ps) => {
            ensure!(
                pending_origins.len() == 1,
                "expected exactly one pending fence_origin"
            );
            let fo = pending_origins[0];
            let po = fo.pending.as_ref().context("missing pending_origin")?;
            ensure!(
                fo.origin == ps.origin
                    && po.op == ps.op
                    && ps.old_digest == fs.finalized_digest
                    && fs
                        .finalized_digest
                        .is_none_or(|d| !digests_equal(&d, &ps.new_digest))
                    && ps.seal_count > fs.last_seal_count
                    && ps.seal_count <= seal_count,
                "mismatched pending fence pair"
            );
        }
    }

    for origin in denial_origins.keys() {
        let fo = fence_origins
            .get(origin)
            .context("orphan denial_origin lacking fence_origin")?;
        ensure!(
            fo.finalized_kind != OriginKind::Absent,
            "unexpected denial_origin for absent fence_origin"
        );
    }

    for (origin, fo) in &fence_origins {
        if fs.file_revision == 0 {
            ensure!(
                fo.finalized_kind == OriginKind::Absent,
                "finalized origin present at file_revision 0"
            );
        }
        match fo.finalized_kind {
            OriginKind::Absent => {
                ensure!(
                    fo.finalized_generation.is_none()
                        && fo.finalized_entry_digest.is_none()
                        && !denial_origins.contains_key(origin),
                    "inconsistent absent fence_origin"
                );
            }
            OriginKind::Active | OriginKind::Tombstone => {
                let finalized_gen = fo
                    .finalized_generation
                    .context("missing finalized generation")?;
                ensure!(
                    fo.finalized_entry_digest.is_some(),
                    "missing finalized entry digest"
                );
                let d = denial_origins
                    .get(origin)
                    .context("missing denial_origin for finalized fence_origin")?;
                ensure!(
                    d.generation == finalized_gen && d.pending == fo.pending.is_some(),
                    "denial_origin generation or pending drift"
                );
                if fo.finalized_kind == OriginKind::Tombstone {
                    ensure!(
                        d.held.is_none() && d.hold_mutation.is_none() && d.busy.is_none(),
                        "tombstone origin carries unexpected hold or busy reservation"
                    );
                }
            }
        }
        if let Some(po) = &fo.pending {
            ensure!(
                po.old_generation == fo.finalized_generation
                    && fo.finalized_generation != Some(po.new_generation)
                    && (fo.finalized_kind == OriginKind::Absent)
                        == po.captured_hold_revision.is_none()
                    && po.captured_hold_generation.is_none() == po.captured_hold_mutation.is_none(),
                "inconsistent pending fence_origin metadata"
            );
            if let Some(cap_gen) = po.captured_hold_generation {
                ensure!(
                    fo.finalized_kind == OriginKind::Active
                        && fo.finalized_generation == Some(cap_gen),
                    "captured hold generation mismatch"
                );
            }
        }
    }

    Ok((fs, fence_origins, denial_origins))
}

/// Lock ALL orgs across the bounded 4-source union in ascending `id` order
/// (`ot.orgs FOR NO KEY UPDATE`). Run `members()` parity ONLY for `active`
/// orgs, and fail closed on ANY `trashed` org retaining leftover
/// `ot.receiver_target`, `ot.denial_slot`, or `ot.orgs.net->'hubs'` at `origin`.
#[nolog]
pub(super) async fn union_orgs(
    tx: &Transaction<'_>,
    store: &Store,
    origin: &str,
    extra_orgs: &BTreeSet<i64>,
) -> Result<UnionScope> {
    denial::facts::address(origin, store)?;
    let malformed = tx
        .query_one(
            "SELECT EXISTS(
                SELECT 1 FROM ot.orgs
                WHERE net IS NOT NULL AND net ? 'hubs'
                  AND jsonb_typeof(net->'hubs') <> 'array'
                LIMIT 1
            )",
            &[],
        )
        .await?
        .try_get::<_, bool>(0)?;
    ensure!(!malformed, "malformed org hubs json");

    let mut ids: BTreeSet<i64> = extra_orgs.clone();

    // Source 1: ot.denial_slot
    let slot_rows = tx
        .query(
            "SELECT org_id FROM ot.denial_slot
             WHERE installation=$1 AND origin=$2
             ORDER BY org_id,slot_id LIMIT 513",
            &[&store.installation, &origin],
        )
        .await?;
    ensure!(
        slot_rows.len() <= MAX_ORIGIN_SLOTS,
        "too many slots at origin"
    );
    let origin_slot_count = i32::try_from(slot_rows.len())?;
    for r in slot_rows {
        ids.insert(r.try_get(0)?);
    }

    // Source 2: ot.receiver_target (catches orphan D1 targets lacking denial_slot)
    let target_rows = tx
        .query(
            "SELECT DISTINCT org_id FROM ot.receiver_target
             WHERE canonical_origin=$1
             ORDER BY org_id LIMIT 17",
            &[&origin],
        )
        .await?;
    ensure!(
        target_rows.len() <= MAX_AFFECTED_ORGS,
        "too many receiver_target orgs at origin"
    );
    for r in target_rows {
        ids.insert(r.try_get(0)?);
    }

    // Source 3: ot.orgs.net->'hubs' (catches unmapped configured org hubs)
    let cfg_rows = tx
        .query(
            "SELECT id FROM ot.orgs
             WHERE net IS NOT NULL
               AND jsonb_typeof(net->'hubs')='array'
               AND EXISTS (
                   SELECT 1 FROM jsonb_array_elements(net->'hubs') h
                   WHERE h->>'address'=$1
               )
             ORDER BY id LIMIT 17",
            &[&origin],
        )
        .await?;
    ensure!(
        cfg_rows.len() <= MAX_AFFECTED_ORGS,
        "too many configured orgs at origin"
    );
    for r in cfg_rows {
        ids.insert(r.try_get(0)?);
    }

    ensure!(
        ids.len() <= MAX_AFFECTED_ORGS,
        "union org scope exceeds limit"
    );

    // Lock EVERY org in the union in strictly ascending id order.
    let mut locked = Vec::with_capacity(ids.len());
    for &id in &ids {
        ensure!(id > 0, "invalid org id");
        let r = tx
            .query_one(
                "SELECT uuid,state FROM ot.orgs WHERE id=$1 FOR NO KEY UPDATE",
                &[&id],
            )
            .await?;
        let org = Org {
            id,
            uuid: non_nil(r.try_get(0)?)?,
        };
        let is_active = match r.try_get::<_, &str>(1)? {
            "active" => true,
            "trashed" => false,
            _ => bail!("unknown org state"),
        };
        locked.push((org, is_active));
    }

    let mut active = BTreeMap::new();
    let mut trashed = BTreeSet::new();
    for (org, is_active) in locked {
        if is_active {
            denial::facts::bounded(tx, org.id).await?;
            let d1 = read_org_snapshot(tx, org).await?;
            ensure!(!d1.trashed, "active org unexpectedly trashed");
            let img = denial::facts::members(tx, store, d1).await?;
            active.insert(org.id, img);
        } else {
            // Do NOT call members() on trashed orgs; fail closed on ANY
            // leftover D1 target, denial_slot, or configured hub at origin.
            let d1 = read_org_snapshot(tx, org).await?;
            ensure!(d1.trashed, "trashed org state mismatch");
            ensure!(
                d1.targets.is_empty(),
                "trashed org retains leftover receiver_target"
            );
            let has_slot = tx
                .query_one(
                    "SELECT EXISTS(
                        SELECT 1 FROM ot.denial_slot
                        WHERE installation=$1 AND org_id=$2 AND origin=$3
                        LIMIT 1
                    )",
                    &[&store.installation, &org.id, &origin],
                )
                .await?
                .try_get::<_, bool>(0)?;
            ensure!(!has_slot, "trashed org retains leftover denial_slot");
            let has_hub = tx
                .query_one(
                    "SELECT EXISTS(
                        SELECT 1 FROM ot.orgs o
                        CROSS JOIN LATERAL jsonb_array_elements(
                            CASE WHEN o.net IS NOT NULL AND jsonb_typeof(o.net->'hubs')='array'
                                 THEN o.net->'hubs' ELSE '[]'::jsonb END
                        ) h
                        WHERE o.id=$1 AND h->>'address'=$2
                        LIMIT 1
                    )",
                    &[&org.id, &origin],
                )
                .await?
                .try_get::<_, bool>(0)?;
            ensure!(!has_hub, "trashed org retains leftover configured hub");
            trashed.insert(org.id);
        }
    }

    Ok(UnionScope {
        all_orgs: ids,
        active,
        trashed,
        origin_slot_count,
    })
}

/// Step 1a (`TX_SEAL_RESERVE`): durably increment and COMMIT
/// `ot.fence_key_usage.seal_count + 1` BEFORE calling RNG or AEAD so RNG
/// failure, TX A rollback, abandon, crash, or restart never loses the count.
#[nolog]
pub(super) async fn reserve_seal_usage(
    c: &mut Client,
    store: &Store,
    expected_key_epoch: Uuid,
) -> Result<PreSealReceipt> {
    v4(expected_key_epoch)?;
    let tx = c.transaction().await?;
    denial::facts::lock_store(&tx, store).await?;
    let fs = load_fence_store(&tx, store).await?;
    ensure!(!fs.quarantined, "fence store quarantined");
    ensure!(fs.key_epoch == expected_key_epoch, "key epoch mismatch");
    ensure!(fs.pending.is_none(), "competing pending save");
    let (count, max_seals) = load_key_usage(&tx, store, expected_key_epoch).await?;
    let next = advance(count)?;
    ensure!(next <= max_seals, "sealing key usage limit exhausted");
    let updated = tx
        .execute(
            "UPDATE ot.fence_key_usage SET seal_count=$3
             WHERE installation=$1 AND key_epoch=$2 AND seal_count=$4 AND $3<=max_seals",
            &[
                &store.installation,
                &expected_key_epoch,
                &exact(next)?,
                &exact(count)?,
            ],
        )
        .await?;
    ensure!(updated == 1, "failed to reserve pre-seal usage");
    tx.commit().await?;
    Ok(PreSealReceipt {
        installation: store.installation,
        key_epoch: expected_key_epoch,
        reserved_count: next,
        max_seals,
    })
}

/// Commit fail-closed quarantine (`ot.fence_store.quarantined = true`) while
/// preserving any `Pending` linkage in `fence_store`/`fence_origin` and
/// leaving `ot.denial_origin` holds untouched.
#[nolog]
pub(super) async fn quarantine_store(c: &mut Client, store: &Store) -> Result<()> {
    let tx = c.transaction().await?;
    denial::facts::lock_store(&tx, store).await?;
    let fs = load_fence_store(&tx, store).await?;
    if !fs.quarantined {
        let updated = tx
            .execute(
                "UPDATE ot.fence_store SET quarantined=true
                 WHERE installation=$1 AND NOT quarantined",
                &[&store.installation],
            )
            .await?;
        ensure!(updated == 1, "failed to quarantine fence_store");
    }
    tx.commit().await?;
    Ok(())
}

/// Cooperating negative gate for registration, grant, enrollment, or protected
/// use on `(org, origin)`. Returns `Ok(true)` when BLOCKED (including absent,
/// tombstone, pending, quarantined, or D2a held/busy).
#[nolog]
pub(super) async fn guard_origin_op(
    tx: &Transaction<'_>,
    store: &Store,
    org: Org,
    origin: &str,
) -> Result<bool> {
    denial::facts::lock_store(tx, store).await?;
    denial::facts::address(origin, store)?;
    let (fs, fence_origins, _) = verify_cross_table_invariants(tx, store).await?;
    if fs.quarantined || fs.pending.as_ref().is_some_and(|p| p.origin == origin) {
        return Ok(true);
    }
    match fence_origins.get(origin) {
        None => Ok(true),
        Some(fo) => match fo.finalized_kind {
            OriginKind::Absent | OriginKind::Tombstone => Ok(true),
            OriginKind::Active => denial::journal::blocked(tx, store, org, origin).await,
        },
    }
}

/// Cooperating gate for D2a denials. Orthogonal anchor denials
/// (`Kind::Revoke`, `Kind::Continuity`) remain unconditionally allowed across
/// absent, active, tombstone, pending, and quarantined states. Generation-bound
/// denials (`Member403`, `Account401`, `Drift`) are explicitly refused on
/// absent, tombstone, pending, or quarantined origins.
#[nolog]
pub(super) async fn allow_generation_denial(
    tx: &Transaction<'_>,
    store: &Store,
    q: &Request,
) -> Result<bool> {
    denial::facts::lock_store(tx, store).await?;
    denial::facts::address(&q.origin, store)?;
    if matches!(q.kind, Kind::Revoke(_) | Kind::Continuity(_)) {
        return Ok(true);
    }
    let (fs, fence_origins, _) = verify_cross_table_invariants(tx, store).await?;
    if fs.quarantined || fs.pending.as_ref().is_some_and(|p| p.origin == q.origin) {
        return Ok(false);
    }
    Ok(fence_origins
        .get(&q.origin)
        .is_some_and(|fo| fo.finalized_kind == OriginKind::Active && fo.pending.is_none()))
}

/// Cooperating D2b 6 gate for create, import, add, edit, move, delete,
/// disable, or re-enable events. Blocks touching `pending_origin` on EITHER
/// old OR new side in any org (including first insert with no prior slot).
#[nolog]
pub(super) async fn allow_org_hub_mutation(
    tx: &Transaction<'_>,
    store: &Store,
    old_origin: Option<&str>,
    new_origin: Option<&str>,
) -> Result<bool> {
    denial::facts::lock_store(tx, store).await?;
    if let Some(o) = old_origin {
        denial::facts::address(o, store)?;
    }
    if let Some(n) = new_origin {
        denial::facts::address(n, store)?;
    }
    let fs = load_fence_store(tx, store).await?;
    if fs.quarantined {
        return Ok(false);
    }
    if let Some(ps) = &fs.pending {
        if old_origin == Some(ps.origin.as_str()) || new_origin == Some(ps.origin.as_str()) {
            return Ok(false);
        }
    }
    Ok(true)
}

#[nolog]
pub(super) async fn allow_store_save_or_key_change(
    tx: &Transaction<'_>,
    store: &Store,
) -> Result<bool> {
    denial::facts::lock_store(tx, store).await?;
    let fs = load_fence_store(tx, store).await?;
    Ok(!fs.quarantined && fs.pending.is_none())
}

/// Step 2 (`TX A`): bind to the committed `PreSealReceipt`, lock union orgs,
/// verify cross-table and D2a invariants, publish `Pending` pair, and retire
/// enabled slots at `prepared.origin` while preserving disabled slots and
/// `disabled_only` D1 revoke targets. Caller commits or rolls back `tx`.
#[nolog]
pub(super) async fn reserve_save(
    tx: &Transaction<'_>,
    store: &Store,
    prepared: &PreparedSave,
    operation: Uuid,
) -> Result<ReservedSave> {
    v4(operation)?;
    denial::facts::address(&prepared.origin, store)?;
    ensure!(
        prepared.receipt.installation() == store.installation,
        "pre-seal receipt installation mismatch"
    );

    denial::facts::lock_store(tx, store).await?;
    let (fs, fence_origins, denial_origins) = verify_cross_table_invariants(tx, store).await?;
    ensure!(!fs.quarantined, "fence store quarantined");
    ensure!(fs.pending.is_none(), "competing pending save");
    ensure!(
        fs.key_epoch == prepared.receipt.key_epoch(),
        "key epoch mismatch"
    );
    ensure!(
        fs.file_revision == prepared.base_file_revision
            && fs.finalized_digest == prepared.old_file_digest,
        "stale fence_store base state"
    );

    // Bind Step 2 strictly to the committed PreSealReceipt in ot.fence_key_usage.
    let (usage_count, max_seals) = load_key_usage(tx, store, fs.key_epoch).await?;
    let reserved_count = prepared.receipt.reserved_count();
    ensure!(
        reserved_count > 0
            && reserved_count > fs.last_seal_count
            && reserved_count <= usage_count
            && usage_count <= max_seals
            && prepared.receipt.max_seals() == max_seals,
        "uncommitted or stale pre-seal receipt"
    );

    let fo = fence_origins.get(&prepared.origin);
    let do_row = denial_origins.get(&prepared.origin);
    let (base_fence_rev, old_kind, old_gen) = match fo {
        None => (0, OriginKind::Absent, None),
        Some(f) => (f.fence_revision, f.finalized_kind, f.finalized_generation),
    };
    ensure!(
        base_fence_rev == prepared.base_fence_revision
            && old_gen == prepared.old_generation
            && old_gen != Some(prepared.new_generation),
        "stale origin fence base state"
    );

    let (cap_rev, cap_gen, cap_mut, expected_member_count) = match (old_kind, do_row) {
        (OriginKind::Absent, None) => (None, None, None, 0),
        (OriginKind::Active | OriginKind::Tombstone, Some(d)) => {
            ensure!(
                !d.pending && d.busy.is_none() && Some(d.generation) == old_gen,
                "denial_origin busy or drifted"
            );
            if old_kind == OriginKind::Tombstone {
                ensure!(
                    d.held.is_none() && d.hold_mutation.is_none(),
                    "unexpected hold on tombstone origin"
                );
            }
            (
                Some(d.hold_revision),
                d.held,
                d.hold_mutation,
                d.member_count,
            )
        }
        _ => bail!("inconsistent fence_origin and denial_origin presence"),
    };

    // Confirm whole-store D2a consistency (no orphan busy reservations).
    let _unsettled = denial::journal::outstanding(tx, store).await?;

    // Lock ALL 4-source union orgs (active -> members(), trashed -> fail closed on leftovers).
    let empty_extra = BTreeSet::new();
    let scope = union_orgs(tx, store, &prepared.origin, &empty_extra).await?;
    ensure!(
        scope.origin_slot_count == expected_member_count,
        "origin member_count mismatch"
    );
    for img in scope.active.values() {
        ensure!(img.busy.is_none(), "affected org has unsettled denial");
        for slot in img.slots.values().filter(|s| s.origin == prepared.origin) {
            if let Some(reg) = &slot.record {
                ensure!(
                    old_kind == OriginKind::Active && Some(reg.generation) == old_gen,
                    "slot registration generation mismatch"
                );
            }
        }
        if old_kind != OriginKind::Active {
            for t in img
                .d1
                .targets
                .values()
                .filter(|t| t.canonical_origin == prepared.origin)
            {
                ensure!(
                    t.confirmed.is_none(),
                    "confirmed target on absent or tombstone origin"
                );
            }
        }
    }

    // Write Pending pair: ot.fence_origin FIRST (so fence_store FK resolves), then ot.fence_store.
    let cap_rev_dec = cap_rev.map(exact).transpose()?;
    let entry_digest_slice: &[u8] = &prepared.entry_digest;
    if fo.is_none() {
        ensure!(
            tx.execute(
                "INSERT INTO ot.fence_origin
                    (installation,origin,fence_revision,finalized_kind,finalized_generation,
                     finalized_entry_digest,pending_op,pending_old_generation,pending_new_generation,
                     pending_kind,pending_entry_digest,captured_hold_revision,
                     captured_hold_generation,captured_hold_mutation)
                 VALUES($1,$2,0,'absent',NULL,NULL,$3,NULL,$4,$5,$6,NULL,NULL,NULL)",
                &[
                    &store.installation,
                    &prepared.origin,
                    &operation,
                    &prepared.new_generation,
                    &prepared.kind.as_str(),
                    &entry_digest_slice,
                ],
            )
            .await?
                == 1,
            "failed to insert pending fence_origin"
        );
    } else {
        ensure!(
            tx.execute(
                "UPDATE ot.fence_origin
                 SET pending_op=$3,pending_old_generation=$4,pending_new_generation=$5,
                     pending_kind=$6,pending_entry_digest=$7,captured_hold_revision=$8,
                     captured_hold_generation=$9,captured_hold_mutation=$10
                 WHERE installation=$1 AND origin=$2 AND fence_revision=$11 AND pending_op IS NULL",
                &[
                    &store.installation,
                    &prepared.origin,
                    &operation,
                    &old_gen,
                    &prepared.new_generation,
                    &prepared.kind.as_str(),
                    &entry_digest_slice,
                    &cap_rev_dec,
                    &cap_gen,
                    &cap_mut,
                    &exact(base_fence_rev)?,
                ],
            )
            .await?
                == 1,
            "failed to update pending fence_origin"
        );
    }

    let old_digest_opt: Option<&[u8]> = prepared.old_file_digest.as_ref().map(|d| d.as_slice());
    let new_digest_slice: &[u8] = &prepared.new_file_digest;
    ensure!(
        tx.execute(
            "UPDATE ot.fence_store
             SET pending_op=$2,pending_origin=$3,pending_old_digest=$4,
                 pending_new_digest=$5,pending_seal_count=$6
             WHERE installation=$1 AND file_revision=$7 AND NOT quarantined AND pending_op IS NULL",
            &[
                &store.installation,
                &operation,
                &prepared.origin,
                &old_digest_opt,
                &new_digest_slice,
                &exact(reserved_count)?,
                &exact(fs.file_revision)?,
            ],
        )
        .await?
            == 1,
        "failed to update pending fence_store"
    );

    if let Some(d) = do_row {
        ensure!(
            tx.execute(
                "UPDATE ot.denial_origin SET pending=true
                 WHERE installation=$1 AND origin=$2 AND NOT pending AND busy IS NULL AND generation=$3",
                &[&store.installation, &prepared.origin, &d.generation],
            )
            .await?
                == 1,
            "failed to mark denial_origin pending"
        );
    }

    // Retire strictly ENABLED slots at prepared.origin across active union orgs
    // (preserving disabled slots, disabled_only revoke targets, anchors, keys, 0109 debt).
    for (&org_id, img) in &scope.active {
        let mut enabled_match: Option<(&str, &denial::facts::Slot)> = None;
        for (slot_id, slot) in &img.slots {
            if slot.origin == prepared.origin && slot.enabled {
                ensure!(
                    enabled_match.is_none(),
                    "multiple enabled slots for same org and origin"
                );
                enabled_match = Some((slot_id.as_str(), slot));
            }
        }
        if let Some((slot_id, slot)) = enabled_match {
            let needs_retire = slot.record.is_some() || img.d1.targets.contains_key(slot_id);
            if needs_retire {
                let next_slot_ver = advance(slot.version)?;
                ensure!(
                    tx.execute(
                        "UPDATE ot.denial_slot
                         SET registration=NULL,hub=NULL,member_id=NULL,account=NULL,
                             generation=NULL,version=$5
                         WHERE installation=$1 AND org_id=$2 AND slot_id=$3
                           AND incarnation=$4 AND enabled AND version=$6",
                        &[
                            &store.installation,
                            &org_id,
                            &slot_id,
                            &slot.incarnation,
                            &exact(next_slot_ver)?,
                            &exact(slot.version)?,
                        ],
                    )
                    .await?
                        == 1,
                    "failed to clear enabled slot registration"
                );
                let next_org_rev = advance(img.revision)?;
                ensure!(
                    tx.execute(
                        "UPDATE ot.denial_org SET revision=$3
                         WHERE installation=$1 AND org_id=$2 AND busy IS NULL AND revision=$4",
                        &[
                            &store.installation,
                            &org_id,
                            &exact(next_org_rev)?,
                            &exact(img.revision)?,
                        ],
                    )
                    .await?
                        == 1,
                    "failed to advance denial_org revision"
                );
                let locked = lock_current(tx, img.d1.org, &img.d1).await?;
                let _pending = locked.retire_slot(Lifecycle::Replacement(slot_id)).await?;
            }
        }
    }

    // Re-verify cross-table Pending invariants and post-retirement cleanliness.
    let _ = verify_cross_table_invariants(tx, store).await?;
    let post = union_orgs(tx, store, &prepared.origin, &scope.all_orgs).await?;
    for img in post.active.values() {
        for slot in img.slots.values().filter(|s| s.origin == prepared.origin) {
            ensure!(
                slot.record.is_none(),
                "post-retirement registration remains"
            );
        }
        for target in img
            .d1
            .targets
            .values()
            .filter(|t| t.canonical_origin == prepared.origin)
        {
            ensure!(
                target.confirmed.is_none(),
                "post-retirement confirmed target remains"
            );
        }
    }

    Ok(ReservedSave {
        operation,
        origin: prepared.origin.clone(),
        affected_orgs: scope.all_orgs,
        base_file_revision: fs.file_revision,
        base_fence_revision: base_fence_rev,
        old_file_digest: prepared.old_file_digest,
        new_file_digest: prepared.new_file_digest,
        old_generation: old_gen,
        new_generation: prepared.new_generation,
        kind: prepared.kind,
        entry_digest: prepared.entry_digest,
        seal_count: reserved_count,
    })
}

/// Helper building the expected sealed manifest entry map for a finalized or
/// pending-applied state (strictly non-secret metadata + digests).
#[nolog]
pub(super) fn expected_manifest_map(
    fence_origins: &BTreeMap<String, FenceOriginRow>,
    apply_pending: Option<(&str, &PendingOrigin)>,
) -> Result<BTreeMap<String, (EntryKind, Uuid, [u8; 32])>> {
    let mut map = BTreeMap::new();
    for (origin, fo) in fence_origins {
        if let Some((p_origin, po)) = apply_pending {
            if origin == p_origin {
                map.insert(
                    origin.clone(),
                    (po.kind, po.new_generation, po.entry_digest),
                );
                continue;
            }
        }
        if let Some(ek) = fo.finalized_kind.entry_kind() {
            let finalized_gen = fo
                .finalized_generation
                .context("missing finalized generation")?;
            let ed = fo
                .finalized_entry_digest
                .context("missing finalized entry digest")?;
            map.insert(origin.clone(), (ek, finalized_gen, ed));
        }
    }
    if let Some((p_origin, po)) = apply_pending {
        map.entry(p_origin.to_owned())
            .or_insert((po.kind, po.new_generation, po.entry_digest));
    }
    Ok(map)
}

/// Step 4 (`TX B`): file/origin-only finalization.
/// Any unexpected `ot.denial_origin` hold/revision/appearance drift, readback
/// mismatch, reappearing registration/confirmation, union orphan, or trashed
/// org leftover rolls back `TX B` and commits fail-closed quarantine on
/// `ot.fence_store` while preserving `Pending` linkage and existing holds.
/// Orthogonal anchor holds (`revoked`/`continuity`) and unrelated membership
/// changes remain unconditionally preserved (zero D1/org/slot writes).
#[nolog]
pub(super) async fn finalize_save(
    c: &mut Client,
    store: &Store,
    expected_key_epoch: Uuid,
    operation: Uuid,
    readback: &AuthenticatedManifest,
    extra_orgs: &BTreeSet<i64>,
) -> Result<FinalizeOutcome> {
    v4(expected_key_epoch)?;
    v4(operation)?;

    let tx = c.transaction().await?;
    denial::facts::lock_store(&tx, store).await?;
    let fs = load_fence_store(&tx, store).await?;
    if fs.quarantined {
        tx.rollback().await?;
        return Ok(FinalizeOutcome::Quarantined("already_quarantined"));
    }
    if fs.key_epoch != expected_key_epoch {
        tx.rollback().await?;
        quarantine_store(c, store).await?;
        return Ok(FinalizeOutcome::Quarantined("key_epoch_mismatch"));
    }

    let fence_origins = load_fence_origins(&tx, store).await?;
    let denial_origins = load_denial_origins(&tx, store).await?;

    let Some(ps) = fs.pending.clone() else {
        tx.rollback().await?;
        bail!("no pending operation to finalize");
    };
    if ps.op != operation {
        tx.rollback().await?;
        bail!("pending operation mismatch");
    }

    // Verify 1:1 Pending pairing and authenticated readback match.
    let pending_count = fence_origins
        .values()
        .filter(|f| f.pending.is_some())
        .count();
    let Some(fo) = fence_origins.get(&ps.origin) else {
        tx.rollback().await?;
        quarantine_store(c, store).await?;
        return Ok(FinalizeOutcome::Quarantined("missing_pending_fence_origin"));
    };
    let Some(po) = fo.pending.clone() else {
        tx.rollback().await?;
        quarantine_store(c, store).await?;
        return Ok(FinalizeOutcome::Quarantined(
            "unpaired_pending_fence_origin",
        ));
    };
    if pending_count != 1 || po.op != operation {
        tx.rollback().await?;
        quarantine_store(c, store).await?;
        return Ok(FinalizeOutcome::Quarantined("corrupt_pending_fence_pair"));
    }

    let expected_next = expected_manifest_map(&fence_origins, Some((&ps.origin, &po)))?;
    let readback_matches = readback.installation_id == store.installation
        && readback.root_id == store.root
        && readback.key_epoch == fs.key_epoch
        && digests_equal(&readback.file_digest, &ps.new_digest)
        && readback.entries.len() == expected_next.len()
        && expected_next.iter().all(|(orig, (ek, exp_gen, ed))| {
            readback
                .entries
                .get(orig)
                .is_some_and(|e| e.kind == *ek && e.generation == *exp_gen)
                && readback
                    .entry_digests
                    .get(orig)
                    .is_some_and(|d| digests_equal(d, ed))
        });
    if !readback_matches {
        tx.rollback().await?;
        quarantine_store(c, store).await?;
        return Ok(FinalizeOutcome::Quarantined(
            "readback_digest_or_entry_mismatch",
        ));
    }

    // Fail-closed quarantine on ANY unexpected ot.denial_origin hold/revision/
    // mutation/busy/pending/generation drift or unexpected appearance on absent.
    let do_row = denial_origins.get(&ps.origin);
    match (fo.finalized_kind, do_row) {
        (OriginKind::Absent, None) => {}
        (OriginKind::Absent, Some(_)) => {
            tx.rollback().await?;
            quarantine_store(c, store).await?;
            return Ok(FinalizeOutcome::Quarantined(
                "unexpected_denial_origin_on_absent",
            ));
        }
        (OriginKind::Active | OriginKind::Tombstone, None) => {
            tx.rollback().await?;
            quarantine_store(c, store).await?;
            return Ok(FinalizeOutcome::Quarantined("missing_denial_origin"));
        }
        (OriginKind::Active | OriginKind::Tombstone, Some(d)) => {
            let exact_hold = d.pending
                && d.busy.is_none()
                && Some(d.generation) == fo.finalized_generation
                && Some(d.hold_revision) == po.captured_hold_revision
                && d.held == po.captured_hold_generation
                && d.hold_mutation == po.captured_hold_mutation;
            if !exact_hold {
                tx.rollback().await?;
                quarantine_store(c, store).await?;
                return Ok(FinalizeOutcome::Quarantined(
                    "unexpected_origin_hold_or_revision_drift",
                ));
            }
        }
    }

    // Lock ALL 4-source union orgs; active -> members() parity + zero active
    // registrations / zero confirmed targets; trashed -> fail closed on leftovers.
    let scope = match union_orgs(&tx, store, &ps.origin, extra_orgs).await {
        Ok(s) => s,
        Err(_) => {
            tx.rollback().await?;
            quarantine_store(c, store).await?;
            return Ok(FinalizeOutcome::Quarantined(
                "union_orphan_or_trashed_leftover",
            ));
        }
    };
    let expected_member_count = do_row.map_or(0, |d| d.member_count);
    if scope.origin_slot_count != expected_member_count {
        tx.rollback().await?;
        quarantine_store(c, store).await?;
        return Ok(FinalizeOutcome::Quarantined("origin_member_count_drift"));
    }
    for img in scope.active.values() {
        let has_reg = img
            .slots
            .values()
            .any(|s| s.origin == ps.origin && s.record.is_some());
        let has_confirmed = img
            .d1
            .targets
            .values()
            .any(|t| t.canonical_origin == ps.origin && t.confirmed.is_some());
        if has_reg || has_confirmed {
            tx.rollback().await?;
            quarantine_store(c, store).await?;
            return Ok(FinalizeOutcome::Quarantined(
                "unexpected_registration_or_confirmation_during_pending",
            ));
        }
    }

    // File/origin-only finalization (ZERO D1, denial_org, or denial_slot writes).
    // Update fence_store FIRST (clears FK reference), then fence_origin, then denial_origin.
    let next_file_rev = advance(fs.file_revision)?;
    let next_fence_rev = advance(fo.fence_revision)?;
    let new_digest_slice: &[u8] = &ps.new_digest;
    ensure!(
        tx.execute(
            "UPDATE ot.fence_store
             SET file_revision=$2,finalized_digest=$3,last_seal_count=$4,
                 pending_op=NULL,pending_origin=NULL,pending_old_digest=NULL,
                 pending_new_digest=NULL,pending_seal_count=NULL
             WHERE installation=$1 AND file_revision=$5 AND pending_op=$6 AND NOT quarantined",
            &[
                &store.installation,
                &exact(next_file_rev)?,
                &new_digest_slice,
                &exact(ps.seal_count)?,
                &exact(fs.file_revision)?,
                &operation,
            ],
        )
        .await?
            == 1,
        "failed to finalize fence_store"
    );

    let entry_digest_slice: &[u8] = &po.entry_digest;
    ensure!(
        tx.execute(
            "UPDATE ot.fence_origin
             SET fence_revision=$3,finalized_kind=$4,finalized_generation=$5,
                 finalized_entry_digest=$6,pending_op=NULL,pending_old_generation=NULL,
                 pending_new_generation=NULL,pending_kind=NULL,pending_entry_digest=NULL,
                 captured_hold_revision=NULL,captured_hold_generation=NULL,
                 captured_hold_mutation=NULL
             WHERE installation=$1 AND origin=$2 AND fence_revision=$7 AND pending_op=$8",
            &[
                &store.installation,
                &ps.origin,
                &exact(next_fence_rev)?,
                &po.kind.as_str(),
                &po.new_generation,
                &entry_digest_slice,
                &exact(fo.fence_revision)?,
                &operation,
            ],
        )
        .await?
            == 1,
        "failed to finalize fence_origin"
    );

    let cleared_hold = match (fo.finalized_kind, do_row) {
        (OriginKind::Absent, None) => {
            ensure!(
                tx.execute(
                    "INSERT INTO ot.denial_origin
                        (installation,origin,generation,pending,member_count,set_revision,
                         hold_revision,held,hold_mutation,barrier,busy)
                     VALUES($1,$2,$3,false,0,0,0,NULL,NULL,0,NULL)",
                    &[&store.installation, &ps.origin, &po.new_generation],
                )
                .await?
                    == 1,
                "failed to insert denial_origin on first save"
            );
            false
        }
        (OriginKind::Active | OriginKind::Tombstone, Some(d)) => {
            let clear = po.captured_hold_generation.is_some()
                && po.captured_hold_generation == fo.finalized_generation;
            let cap_rev = po
                .captured_hold_revision
                .context("missing captured hold revision")?;
            let next_hold_rev = if clear { advance(cap_rev)? } else { cap_rev };
            ensure!(
                tx.execute(
                    "UPDATE ot.denial_origin
                     SET generation=$3,pending=false,held=NULL,hold_mutation=NULL,hold_revision=$4
                     WHERE installation=$1 AND origin=$2 AND pending=true AND busy IS NULL
                       AND generation=$5 AND hold_revision=$6
                       AND held IS NOT DISTINCT FROM $7 AND hold_mutation IS NOT DISTINCT FROM $8",
                    &[
                        &store.installation,
                        &ps.origin,
                        &po.new_generation,
                        &exact(next_hold_rev)?,
                        &d.generation,
                        &exact(cap_rev)?,
                        &po.captured_hold_generation,
                        &po.captured_hold_mutation,
                    ],
                )
                .await?
                    == 1,
                "failed to finalize denial_origin"
            );
            clear
        }
        _ => bail!("unreachable denial_origin state"),
    };

    let _ = verify_cross_table_invariants(&tx, store).await?;
    tx.commit().await?;
    Ok(FinalizeOutcome::Finalized {
        file_revision: next_file_rev,
        fence_revision: next_fence_rev,
        generation: po.new_generation,
        kind: po.kind,
        cleared_hold,
    })
}

/// Lost-reply / crash-cut reconciliation on a fresh checked backend.
/// Releases SQL locks before reopening/authenticating file bytes. Never rolls
/// back retirement, never rolls back `seal_count`, never promotes stray stage.
#[nolog]
pub(super) async fn reconcile(
    c: &mut Client,
    store: &Store,
    key: Option<&EnrolledKey>,
    expected_key_epoch: Uuid,
    current_file_bytes: Option<&[u8]>,
    extra_orgs: &BTreeSet<i64>,
) -> Result<RecoveryAction> {
    v4(expected_key_epoch)?;
    let (fs, fence_origins) = {
        let tx = c.transaction().await?;
        denial::facts::lock_store(&tx, store).await?;
        let fs = load_fence_store(&tx, store).await?;
        if fs.quarantined {
            tx.rollback().await?;
            return Ok(RecoveryAction::Quarantined("already_quarantined"));
        }
        let inv = verify_cross_table_invariants(&tx, store).await;
        tx.rollback().await?;
        match inv {
            Ok((fs_checked, fos, _)) => (fs_checked, fos),
            Err(_) => {
                quarantine_store(c, store).await?;
                return Ok(RecoveryAction::Quarantined("cross_table_invariant_failure"));
            }
        }
    };

    let Some(enrolled_key) = key else {
        quarantine_store(c, store).await?;
        return Ok(RecoveryAction::Quarantined("missing_enrolled_key"));
    };
    if enrolled_key.epoch() != fs.key_epoch || expected_key_epoch != fs.key_epoch {
        quarantine_store(c, store).await?;
        return Ok(RecoveryAction::Quarantined("key_epoch_mismatch"));
    }

    let expected_old = expected_manifest_map(&fence_origins, None)?;
    match &fs.pending {
        None => {
            if fs.file_revision == 0 {
                if current_file_bytes.is_some() {
                    quarantine_store(c, store).await?;
                    return Ok(RecoveryAction::Quarantined("stray_file_at_revision_zero"));
                }
                return Ok(RecoveryAction::Clean);
            }
            let Some(raw) = current_file_bytes else {
                quarantine_store(c, store).await?;
                return Ok(RecoveryAction::Quarantined("missing_finalized_file"));
            };
            let Some(expected_digest) = fs.finalized_digest else {
                quarantine_store(c, store).await?;
                return Ok(RecoveryAction::Quarantined("missing_finalized_digest"));
            };
            match authenticate_manifest(raw, store, enrolled_key, &expected_old) {
                Ok(auth) if digests_equal(&auth.file_digest, &expected_digest) => {
                    Ok(RecoveryAction::Clean)
                }
                _ => {
                    quarantine_store(c, store).await?;
                    Ok(RecoveryAction::Quarantined(
                        "finalized_file_verification_failed",
                    ))
                }
            }
        }
        Some(ps) => {
            let fo = fence_origins
                .get(&ps.origin)
                .context("missing pending fence_origin")?;
            let po = fo.pending.as_ref().context("missing pending_origin")?;
            let expected_new = expected_manifest_map(&fence_origins, Some((&ps.origin, po)))?;

            // Case 2a: file still matches OLD finalized state -> abort Pending cleanly
            // (preserving retirement and permanent seal_count / last_seal_count).
            let matches_old = if fs.file_revision == 0 {
                current_file_bytes.is_none()
            } else if let (Some(raw), Some(old_d)) = (current_file_bytes, ps.old_digest) {
                authenticate_manifest(raw, store, enrolled_key, &expected_old)
                    .is_ok_and(|auth| digests_equal(&auth.file_digest, &old_d))
            } else {
                false
            };
            if matches_old {
                let tx = c.transaction().await?;
                denial::facts::lock_store(&tx, store).await?;
                let live_fs = load_fence_store(&tx, store).await?;
                if live_fs.quarantined {
                    tx.rollback().await?;
                    return Ok(RecoveryAction::Quarantined("already_quarantined"));
                }
                ensure!(
                    live_fs.file_revision == fs.file_revision
                        && live_fs.pending.as_ref() == Some(ps),
                    "pending state changed during abort recovery"
                );
                // Clear fence_store FIRST, then fence_origin, then denial_origin.pending.
                ensure!(
                    tx.execute(
                        "UPDATE ot.fence_store
                         SET last_seal_count=$2,pending_op=NULL,pending_origin=NULL,
                             pending_old_digest=NULL,pending_new_digest=NULL,pending_seal_count=NULL
                         WHERE installation=$1 AND file_revision=$3 AND pending_op=$4 AND NOT quarantined",
                        &[
                            &store.installation,
                            &exact(ps.seal_count)?,
                            &exact(fs.file_revision)?,
                            &ps.op,
                        ],
                    )
                    .await?
                        == 1,
                    "failed to abort pending fence_store"
                );
                ensure!(
                    tx.execute(
                        "UPDATE ot.fence_origin
                         SET pending_op=NULL,pending_old_generation=NULL,pending_new_generation=NULL,
                             pending_kind=NULL,pending_entry_digest=NULL,captured_hold_revision=NULL,
                             captured_hold_generation=NULL,captured_hold_mutation=NULL
                         WHERE installation=$1 AND origin=$2 AND fence_revision=$3 AND pending_op=$4",
                        &[
                            &store.installation,
                            &ps.origin,
                            &exact(fo.fence_revision)?,
                            &ps.op,
                        ],
                    )
                    .await?
                        == 1,
                    "failed to abort pending fence_origin"
                );
                if fo.finalized_kind != OriginKind::Absent {
                    ensure!(
                        tx.execute(
                            "UPDATE ot.denial_origin SET pending=false
                             WHERE installation=$1 AND origin=$2 AND pending=true AND busy IS NULL",
                            &[&store.installation, &ps.origin],
                        )
                        .await?
                            == 1,
                        "failed to clear pending flag on denial_origin"
                    );
                }
                let _ = verify_cross_table_invariants(&tx, store).await?;
                tx.commit().await?;
                return Ok(RecoveryAction::AbortedPending);
            }

            // Case 2b: destination file authenticates as exact NEW pending image -> resume Step 4 once.
            if let Some(raw) = current_file_bytes {
                if let Ok(auth) = authenticate_manifest(raw, store, enrolled_key, &expected_new) {
                    if digests_equal(&auth.file_digest, &ps.new_digest) {
                        let outcome =
                            finalize_save(c, store, expected_key_epoch, ps.op, &auth, extra_orgs)
                                .await?;
                        return Ok(RecoveryAction::FinalizedPending(outcome));
                    }
                }
            }

            // Case 2c: torn, missing, wrong-key, rolled-back, or substituted -> quarantine.
            quarantine_store(c, store).await?;
            Ok(RecoveryAction::Quarantined("pending_file_mismatch_or_torn"))
        }
    }
}

/// Modeled cooperating org-hub mutation (`accept_hub_invite` / create / edit /
/// move / re-enable) enforcing `lock_store -> allow_org_hub_mutation ->
/// ot.orgs FOR NO KEY UPDATE` and fresh `slot_incarnation` on re-enable/import
/// without ever importing registrations or confirmations.
#[allow(clippy::too_many_arguments)]
#[nolog]
pub(super) async fn apply_org_hub_upsert(
    tx: &Transaction<'_>,
    store: &Store,
    org: Org,
    slot_id: &str,
    new_origin: &str,
    enabled: bool,
    slug: &str,
    owner: &str,
    registered_at: &str,
) -> Result<Uuid> {
    valid_slot_id(slot_id)?;
    denial::facts::address(new_origin, store)?;
    valid_slug(slug)?;
    valid_owner(owner)?;
    valid_registered_at(registered_at)?;

    denial::facts::lock_store(tx, store).await?;
    let existing_origin: Option<String> = tx
        .query_opt(
            "SELECT origin FROM ot.denial_slot WHERE installation=$1 AND org_id=$2 AND slot_id=$3",
            &[&store.installation, &org.id, &slot_id],
        )
        .await?
        .map(|r| r.try_get(0))
        .transpose()?;
    ensure!(
        allow_org_hub_mutation(tx, store, existing_origin.as_deref(), Some(new_origin)).await?,
        "org hub mutation blocked by pending or quarantined fence"
    );

    // Confirm target origin exists and is finalized (cannot bind to absent origin).
    let origin_ok = tx
        .query_opt(
            "SELECT finalized_kind,pending_op FROM ot.fence_origin
             WHERE installation=$1 AND origin=$2 FOR NO KEY UPDATE",
            &[&store.installation, &new_origin],
        )
        .await?;
    match origin_ok {
        Some(r) => {
            let kind = OriginKind::parse(r.try_get(0)?)?;
            let pend: Option<Uuid> = r.try_get(1)?;
            ensure!(
                kind == OriginKind::Active && pend.is_none(),
                "cannot bind org slot to non-active or pending origin"
            );
        }
        None => bail!("cannot bind org slot to absent origin"),
    }

    // Lock touched denial_origin rows in sorted order BEFORE locking ot.orgs.
    let mut touched_origins = BTreeSet::from([new_origin.to_owned()]);
    if let Some(ref old_orig) = existing_origin {
        touched_origins.insert(old_orig.clone());
    }
    for orig in &touched_origins {
        let _ = tx
            .query_one(
                "SELECT generation FROM ot.denial_origin
                 WHERE installation=$1 AND origin=$2 AND busy IS NULL FOR NO KEY UPDATE",
                &[&store.installation, orig],
            )
            .await?;
    }

    // Lock parent org row with FOR NO KEY UPDATE (never FOR UPDATE).
    let parent = tx
        .query_one(
            "SELECT uuid,state FROM ot.orgs WHERE id=$1 FOR NO KEY UPDATE",
            &[&org.id],
        )
        .await?;
    ensure!(
        parent.try_get::<_, Uuid>(0)? == org.uuid && parent.try_get::<_, &str>(1)? == "active",
        "org not active"
    );
    let d1 = read_org_snapshot(tx, org).await?;
    let org_row = tx
        .query_one(
            "SELECT revision,busy FROM ot.denial_org
             WHERE installation=$1 AND org_id=$2 AND org_uuid=$3 FOR NO KEY UPDATE",
            &[&store.installation, &org.id, &org.uuid],
        )
        .await?;
    let org_rev = number(org_row.try_get(0)?)?;
    ensure!(
        org_row.try_get::<_, Option<Uuid>>(1)?.is_none(),
        "org busy in denial"
    );

    let fresh_incarnation = v4(Uuid::new_v4())?;
    if let Some(old_orig) = existing_origin {
        let cur = tx
            .query_one(
                "SELECT version,incarnation FROM ot.denial_slot
                 WHERE installation=$1 AND org_id=$2 AND slot_id=$3 FOR NO KEY UPDATE",
                &[&store.installation, &org.id, &slot_id],
            )
            .await?;
        let ver = number(cur.try_get(0)?)?;
        let old_inc: Uuid = cur.try_get(1)?;
        ensure!(old_inc != fresh_incarnation, "reused slot incarnation");
        if d1.targets.contains_key(slot_id) && (enabled || old_orig != new_origin) {
            let locked = lock_current(tx, org, &d1).await?;
            let _ = locked.retire_slot(Lifecycle::ReEnable(slot_id)).await?;
        }
        ensure!(
            tx.execute(
                "UPDATE ot.denial_slot
                 SET incarnation=$4,origin=$5,enabled=$6,version=$7,
                     registration=NULL,hub=NULL,member_id=NULL,account=NULL,generation=NULL
                 WHERE installation=$1 AND org_id=$2 AND slot_id=$3 AND version=$8",
                &[
                    &store.installation,
                    &org.id,
                    &slot_id,
                    &fresh_incarnation,
                    &new_origin,
                    &enabled,
                    &exact(advance(ver)?)?,
                    &exact(ver)?,
                ],
            )
            .await?
                == 1,
            "failed to update denial_slot"
        );
        if old_orig != new_origin {
            ensure!(
                tx.execute(
                    "UPDATE ot.denial_origin SET member_count=member_count-1,set_revision=set_revision+1
                     WHERE installation=$1 AND origin=$2 AND member_count>0 AND busy IS NULL",
                    &[&store.installation, &old_orig],
                )
                .await?
                    == 1,
                "failed to decrement old origin member_count"
            );
            ensure!(
                tx.execute(
                    "UPDATE ot.denial_origin SET member_count=member_count+1,set_revision=set_revision+1
                     WHERE installation=$1 AND origin=$2 AND busy IS NULL",
                    &[&store.installation, &new_origin],
                )
                .await?
                    == 1,
                "failed to increment new origin member_count"
            );
        }
    } else {
        ensure!(
            tx.execute(
                "INSERT INTO ot.denial_slot
                    (installation,org_id,slot_id,incarnation,origin,enabled,slug,owner,registered_at)
                 VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9)",
                &[
                    &store.installation,
                    &org.id,
                    &slot_id,
                    &fresh_incarnation,
                    &new_origin,
                    &enabled,
                    &slug,
                    &owner,
                    &registered_at,
                ],
            )
            .await?
                == 1,
            "failed to insert denial_slot"
        );
        ensure!(
            tx.execute(
                "UPDATE ot.denial_origin SET member_count=member_count+1,set_revision=set_revision+1
                 WHERE installation=$1 AND origin=$2 AND busy IS NULL",
                &[&store.installation, &new_origin],
            )
            .await?
                == 1,
            "failed to increment origin member_count"
        );
    }

    ensure!(
        tx.execute(
            "UPDATE ot.denial_org SET revision=$3
             WHERE installation=$1 AND org_id=$2 AND revision=$4",
            &[
                &store.installation,
                &org.id,
                &exact(advance(org_rev)?)?,
                &exact(org_rev)?,
            ],
        )
        .await?
            == 1,
        "failed to advance denial_org revision"
    );

    // Keep ot.orgs.net->'hubs' in exact 1:1 parity with ot.denial_slot.
    let slot_rows = tx
        .query(
            "SELECT slot_id,origin,enabled FROM ot.denial_slot
             WHERE installation=$1 AND org_id=$2 ORDER BY slot_id COLLATE \"C\" LIMIT 33",
            &[&store.installation, &org.id],
        )
        .await?;
    let mut hubs = Vec::with_capacity(slot_rows.len());
    for r in slot_rows {
        hubs.push(serde_json::json!({
            "id": r.try_get::<_, String>(0)?,
            "address": r.try_get::<_, String>(1)?,
            "enabled": r.try_get::<_, bool>(2)?,
        }));
    }
    let net = serde_json::json!({"hubs": hubs});
    ensure!(
        tx.execute("UPDATE ot.orgs SET net=$2 WHERE id=$1", &[&org.id, &net])
            .await?
            == 1,
        "failed to update org hubs json"
    );
    Ok(fresh_incarnation)
}
