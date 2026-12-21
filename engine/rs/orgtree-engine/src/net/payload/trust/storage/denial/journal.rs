//! Store lock first, then the exact bounded scope. Each call returns facts
//! about the borrowed transaction only. Never treat them as a commit receipt.
use super::*;

#[nolog]
async fn room(tx: &Transaction<'_>, s: &Store) -> Result<()> {
    let row=tx.query_one("SELECT
        (SELECT count(*)<4096 FROM (SELECT 1 FROM ot.denial_intent WHERE installation=$1 LIMIT 4096) i)
        AND (SELECT count(*)<64 FROM (SELECT 1 FROM ot.denial_intent WHERE installation=$1
        AND phase<>'settled' LIMIT 64) a)",&[&s.installation]).await?;
    ensure!(row.try_get::<_, bool>(0)?, "denial capacity exhausted");
    Ok(())
}

#[nolog]
fn check_vector(plan: &Plan, image: &Image, after: bool) -> Result<()> {
    ensure!(plan.orgs.len() == image.orgs.len());
    for (step, (&id, row)) in plan.orgs.iter().zip(&image.orgs) {
        ensure!(
            step.id == id
                && step.uuid == row.d1.org.uuid
                && step.barrier == Barrier::new(step.barrier.before)?
                && row.busy == Some(plan.operation)
                && row.barrier == step.barrier.reserved
                && row.revision
                    == (if after {
                        step.membership.1
                    } else {
                        step.membership.0
                    })
                && row.d1.head.map(|h| (h.revision, h.mutation))
                    == (if after { step.head.1 } else { step.head.0 }),
            "changed denial scope"
        );
    }
    match (&plan.origin, &image.origin) {
        (None, None) => {}
        (Some(step), Some(row)) => ensure!(
            step.barrier == Barrier::new(step.barrier.before)?
                && row.busy == Some(plan.operation)
                && row.barrier == step.barrier.reserved
                && row.generation == step.generation
                && !row.pending
                && row.set_revision == step.set_revision
                && row.hold_revision == (if after { step.hold.1 } else { step.hold.0 })
                && row.mutation
                    == (after && plan.request.kind == Kind::Member403).then_some(plan.operation)
                && row.held
                    == (after && plan.request.kind == Kind::Member403).then_some(step.generation),
            "changed denial origin"
        ),
        _ => bail!("incomplete origin scope"),
    }
    Ok(())
}

#[nolog]
async fn barriers(tx: &Transaction<'_>, plan: &Plan, release: bool) -> Result<()> {
    let id = plan.store.installation;
    let old = release.then_some(plan.operation);
    let new = (!release).then_some(plan.operation);
    let movement = |b: &Barrier| {
        if release {
            (b.reserved, b.settled)
        } else {
            (b.before, b.reserved)
        }
    };
    if let Some(f) = &plan.origin {
        let (from, to) = movement(&f.barrier);
        ensure!(
            tx.execute(
                "UPDATE ot.denial_origin SET busy=$3,barrier=$4 WHERE installation=$1 AND origin=$2
            AND busy IS NOT DISTINCT FROM $5 AND barrier=$6",
                &[
                    &id,
                    &plan.request.origin,
                    &new,
                    &exact(to)?,
                    &old,
                    &exact(from)?
                ]
            )
            .await?
                == 1
        );
    }
    for o in &plan.orgs {
        let (from, to) = movement(&o.barrier);
        ensure!(
            tx.execute(
                "UPDATE ot.denial_org SET busy=$3,barrier=$4 WHERE installation=$1 AND org_id=$2
            AND busy IS NOT DISTINCT FROM $5 AND barrier=$6 AND org_uuid=$7",
                &[&id, &o.id, &new, &exact(to)?, &old, &exact(from)?, &o.uuid]
            )
            .await?
                == 1
        );
    }
    count_reservations(tx, plan, release).await
}

#[nolog]
async fn count_reservations(tx: &Transaction<'_>, plan: &Plan, release: bool) -> Result<()> {
    let id = plan.store.installation;
    let expected = if release {
        (0, 0)
    } else {
        (
            i64::try_from(plan.orgs.len())?,
            i64::from(plan.origin.is_some()),
        )
    };
    let r = tx
        .query_one(
            "SELECT
        (SELECT count(*) FROM (SELECT 1 FROM ot.denial_org WHERE installation=$1 AND busy=$2 LIMIT 17) a),
        (SELECT count(*) FROM (SELECT 1 FROM ot.denial_origin WHERE installation=$1 AND busy=$2 LIMIT 2) b)",
            &[&id, &plan.operation],
        )
        .await?;
    ensure!(
        (r.try_get::<_, i64>(0)?, r.try_get::<_, i64>(1)?) == expected,
        "reservation count"
    );
    Ok(())
}

// TX1. A matching typed preimage is necessary but cannot grant authority.
// No method here mints Authorized. The isolated fixture supplies its own.
#[nolog]
pub(in super::super) async fn reserve(tx: &Transaction<'_>, proof: &Authorized) -> Result<()> {
    let p = &proof.plan;
    lock_store(tx, &p.store).await?;
    room(tx, &p.store).await?;
    let image = capture(tx, &p.store, &p.request).await?;
    ensure!(
        Plan::derive(&p.store, p.operation, &p.request, &image)? == *p
            && image.bytes()? == proof.before,
        "stale authorization"
    );
    let spec = encode(p)?;
    ensure!(spec.len() <= 65536, "denial plan over limit");
    ensure!(
        tx.execute(
            "INSERT INTO ot.denial_intent
        (installation,operation,phase,spec,preimage,step_xid,step_pid)
        VALUES($1,$2,'pending',$3,$4,pg_current_xact_id(),pg_backend_pid())",
            &[&p.store.installation, &p.operation, &spec, &proof.before]
        )
        .await?
            == 1
    );
    barriers(tx, p, false).await?;
    let locked = capture(tx, &p.store, &p.request).await?;
    check_vector(p, &locked, false)?;
    ensure!(locked.bytes()? == proof.before, "reservation changed facts");
    Ok(())
}

// TX2. The D1 writer verifies all affected rows before writing its head.
// The intended mutation ID was fixed at reservation, including on retry.
#[nolog]
async fn apply(tx: &Transaction<'_>, p: &Plan, mut image: Image) -> Result<Vec<u8>> {
    let q = &p.request;
    let id = p.store.installation;
    if q.kind == Kind::Member403 {
        let f = image.origin.as_mut().context("missing origin")?;
        let version = advance(f.hold_revision)?;
        ensure!(
            tx.execute(
                "UPDATE ot.denial_origin SET held=generation,hold_revision=$4,hold_mutation=$3
            WHERE installation=$1 AND origin=$2 AND busy=$3 AND held IS NULL
            AND generation=$5 AND hold_revision=$6",
                &[
                    &id,
                    &q.origin,
                    &p.operation,
                    &exact(version)?,
                    &f.generation,
                    &exact(f.hold_revision)?
                ]
            )
            .await?
                == 1
        );
        f.hold_revision = version;
        f.held = Some(f.generation);
        f.mutation = Some(p.operation);
    } else {
        let org = image.orgs.get_mut(&q.org).context("missing org")?;
        let next = Head {
            revision: advance(org.d1.head.map_or(0, |h| h.revision))?,
            mutation: p.operation,
        };
        let lock = Locked {
            tx,
            before: org.d1.clone(),
            next,
        };
        let effect = match q.kind {
            Kind::Revoke(hub) => {
                lock.suspend_anchor(hub, Suspension::Revoke(&q.slot))
                    .await?
            }
            Kind::Continuity(hub) => lock.suspend_anchor(hub, Suspension::Continuity).await?,
            Kind::Account401 | Kind::Drift => {
                let slot = org.slots.get_mut(&q.slot).context("missing slot")?;
                ensure!(tx.execute("UPDATE ot.denial_slot SET registration=NULL,hub=NULL,member_id=NULL,
                    account=NULL,generation=NULL,version=$5 WHERE installation=$1 AND org_id=$2
                    AND slot_id=$3 AND incarnation=$4 AND version=$6 AND registration IS NOT DISTINCT FROM $7",
                    &[&id,&q.org,&q.slot,&q.incarnation,&exact(p.slot_version.1)?,&exact(p.slot_version.0)?,
                      &p.registration]).await?==1);
                slot.version = advance(slot.version)?;
                slot.record = None;
                let version = advance(org.revision)?;
                ensure!(
                    tx.execute(
                        "UPDATE ot.denial_org SET revision=$4
                    WHERE installation=$1 AND org_id=$2 AND busy=$3 AND revision=$5",
                        &[
                            &id,
                            &q.org,
                            &p.operation,
                            &exact(version)?,
                            &exact(org.revision)?
                        ]
                    )
                    .await?
                        == 1
                );
                org.revision = version;
                lock.retire_slot(Lifecycle::Replacement(&q.slot)).await?
            }
            Kind::Member403 => bail!("unexpected hold"),
        };
        ensure!(
            effect.mutation == p.operation
                && effect.before == org.d1
                && effect.after.targets.len() + p.removed_targets == effect.before.targets.len()
        );
        org.d1 = effect.after;
    }
    check_vector(p, &image, true)?;
    let bytes = image.bytes()?;
    let actual = capture(tx, &p.store, q).await?;
    check_vector(p, &actual, true)?;
    ensure!(actual.bytes()? == bytes, "effect mismatch");
    Ok(bytes)
}

#[nolog]
pub(in super::super) async fn outstanding(
    tx: &Transaction<'_>,
    store: &Store,
) -> Result<Vec<Uuid>> {
    lock_store(tx, store).await?;
    let rows = tx
        .query(
            "SELECT operation FROM ot.denial_intent WHERE installation=$1
        AND phase<>'settled' ORDER BY operation LIMIT 65",
            &[&store.installation],
        )
        .await?;
    ensure!(rows.len() <= 64, "incomplete startup enumeration");
    let mut ids = Vec::new();
    for row in rows {
        ids.push(v4(row.try_get(0)?)?);
    }
    let row=tx.query_one("SELECT NOT EXISTS(
        SELECT FROM ot.denial_org WHERE installation=$1 AND busy IS NOT NULL AND NOT (busy=ANY($2::uuid[]))
        UNION ALL SELECT FROM ot.denial_origin WHERE installation=$1 AND busy IS NOT NULL AND NOT (busy=ANY($2::uuid[])))",
        &[&store.installation,&ids]).await?;
    ensure!(row.try_get::<_, bool>(0)?, "orphan reservation");
    Ok(ids)
}

// TX2 or TX3, exactly one step selected from durable state. A historical
// read is keyed by operation and never touches current reservations or Live.
#[nolog]
pub(in super::super) async fn resume(
    tx: &Transaction<'_>,
    store: &Store,
    op: Uuid,
) -> Result<(Stage, Plan)> {
    lock_store(tx, store).await?;
    v4(op)?;
    let id = store.installation;
    let row = tx
        .query_one(
            "SELECT phase,spec,preimage,postimage,step_xid<>pg_current_xact_id(),
        step_pid<>pg_backend_pid() FROM ot.denial_intent WHERE installation=$1 AND operation=$2
        FOR NO KEY UPDATE",
            &[&id, &op],
        )
        .await?;
    let raw: &[u8] = row.try_get(1)?;
    let p: Plan =
        serde_json::from_slice(raw).map_err(|_| anyhow::anyhow!("invalid denial plan"))?;
    ensure!(
        p.operation == op && p.store == *store && encode(&p)? == raw,
        "wrong denial identity"
    );
    let phase = match row.try_get::<_, &str>(0)? {
        "pending" => Stage::Pending,
        "applied" => Stage::Applied,
        "settled" => Stage::Settled,
        _ => bail!("unknown denial stage"),
    };
    ensure!(row.try_get::<_, bool>(4)?, "uncommitted predecessor");
    if phase == Stage::Settled {
        let proof = tx
            .query_one(
                "SELECT spec FROM ot.denial_receipt WHERE installation=$1 AND operation=$2
            AND outcome='settled'",
                &[&id, &op],
            )
            .await?;
        ensure!(
            proof.try_get::<_, &[u8]>(0)? == raw,
            "historical receipt mismatch"
        );
        return Ok((Stage::Settled, p));
    }
    count_reservations(tx, &p, false).await?;
    let mut image = capture(tx, store, &p.request).await?;
    check_vector(&p, &image, phase == Stage::Applied)?;
    if phase == Stage::Pending {
        ensure!(
            image.bytes()? == row.try_get::<_, &[u8]>(2)?,
            "mixed preimage"
        );
        // Re-derive the plan from the preimage and checked reservation vector.
        for (step, s) in p.orgs.iter().zip(image.orgs.values_mut()) {
            s.barrier = step.barrier.before;
            s.busy = None;
        }
        if let (Some(step), Some(f)) = (&p.origin, &mut image.origin) {
            f.barrier = step.barrier.before;
            f.busy = None;
        }
        ensure!(
            Plan::derive(store, op, &p.request, &image)? == p,
            "unplanned effect"
        );
        let locked = capture(tx, store, &p.request).await?;
        check_vector(&p, &locked, false)?;
        ensure!(locked.bytes()? == row.try_get::<_, &[u8]>(2)?);
        let bytes = apply(tx, &p, locked).await?;
        ensure!(
            tx.execute(
                "UPDATE ot.denial_intent SET phase='applied',postimage=$3,
            step_xid=pg_current_xact_id(),step_pid=pg_backend_pid()
            WHERE installation=$1 AND operation=$2 AND phase='pending'",
                &[&id, &op, &bytes]
            )
            .await?
                == 1
        );
        return Ok((Stage::Applied, p));
    }
    // TX3 runs even on ordinary success. Never compact on an unverified
    // effect or on the backend that wrote it.
    ensure!(
        row.try_get::<_, bool>(5)?,
        "settlement requires fresh backend"
    );
    ensure!(
        image.bytes()? == row.try_get::<_, &[u8]>(3)?,
        "mixed postimage"
    );
    ensure!(
        tx.execute(
            "INSERT INTO ot.denial_receipt(installation,operation,outcome,spec)
        VALUES($1,$2,'settled',$3)",
            &[&id, &op, &raw]
        )
        .await?
            == 1
    );
    barriers(tx, &p, true).await?;
    let released = capture(tx, store, &p.request).await?;
    ensure!(released.bytes()? == image.bytes()?);
    for step in &p.orgs {
        let s = released
            .orgs
            .get(&step.id)
            .context("missing released scope")?;
        ensure!(s.busy.is_none() && s.barrier == step.barrier.settled);
    }
    if let Some(step) = &p.origin {
        let f = released.origin.context("missing released origin")?;
        ensure!(f.busy.is_none() && f.barrier == step.barrier.settled);
    }
    ensure!(
        tx.execute(
            "UPDATE ot.denial_intent SET phase='settled',preimage=NULL,postimage=NULL,
        step_xid=pg_current_xact_id(),step_pid=pg_backend_pid()
        WHERE installation=$1 AND operation=$2 AND phase='applied'",
            &[&id, &op]
        )
        .await?
            == 1
    );
    Ok((Stage::Settled, p))
}

// A negative gate only. Call under the same store lock before any purported
// use or overlapping mutation, including additions with no old slot. Passing
// this check supplies neither membership nor registration nor boot authority.
#[nolog]
pub(in super::super) async fn blocked(
    tx: &Transaction<'_>,
    store: &Store,
    org: Org,
    origin: &str,
) -> Result<bool> {
    lock_store(tx, store).await?;
    facts::address(origin, store)?;
    ensure!(org.id > 0 && !org.uuid.is_nil());
    let f = tx
        .query_one(
            "SELECT busy IS NOT NULL OR held IS NOT NULL OR pending
        FROM ot.denial_origin WHERE installation=$1 AND origin=$2 FOR NO KEY UPDATE",
            &[&store.installation, &origin],
        )
        .await?;
    let a = tx
        .query_one(
            "SELECT uuid,state FROM ot.orgs WHERE id=$1 FOR NO KEY UPDATE",
            &[&org.id],
        )
        .await?;
    ensure!(a.try_get::<_, Uuid>(0)? == org.uuid && a.try_get::<_, &str>(1)? == "active");
    let r = tx
        .query_one(
            "SELECT busy IS NOT NULL FROM ot.denial_org WHERE installation=$1 AND org_id=$2
        AND org_uuid=$3 FOR NO KEY UPDATE",
            &[&store.installation, &org.id, &org.uuid],
        )
        .await?;
    Ok(f.try_get::<_, bool>(0)? || r.try_get::<_, bool>(0)?)
}
