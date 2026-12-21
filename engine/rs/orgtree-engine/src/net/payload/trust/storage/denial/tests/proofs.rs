use super::*;

// Model just the closed prerequisites. There is no positive writer or grant.
// Even a matching old Owner witness is unusable on a different boot.
struct Boot {
    id: Uuid,
    compared: Option<(Uuid, i64, Uuid, String, Uuid)>,
}

#[nolog]
impl Boot {
    fn start() -> Self {
        Self {
            id: Uuid::new_v4(),
            compared: None,
        }
    }
    fn needs_owner(&self, q: &Request) -> bool {
        self.compared.as_ref() != Some(&(self.id, q.org, q.uuid, q.slot.clone(), q.incarnation))
    }
}

// Cooperating positive and replacement writers must obey both barriers.
// The fixture never writes a positive decision. A zero-row UPDATE here is
// insufficient to pass: the guard must reject entry before either writer.
#[nolog]
async fn overlap(
    f: &Fixture,
    c: &mut Client,
    o: Org,
    q: &Request,
    race: &Authorized,
) -> Result<()> {
    let tx = c.transaction().await?;
    ensure!(blocked(&tx, &f.store, o, &q.origin).await?);
    let r = tx
        .query_one(
            "SELECT phase FROM ot.denial_intent i JOIN ot.denial_org o
        ON (i.installation,i.operation)=(o.installation,o.busy)
        WHERE o.installation=$1 AND o.org_id=$2",
            &[&f.store.installation, &o.id],
        )
        .await?;
    ensure!(matches!(r.try_get::<_, &str>(0)?, "pending" | "applied"));
    ensure!(reserve(&tx, race).await.is_err());
    tx.rollback().await?;
    ensure!(f.progress(c, race.plan.operation).await?.is_none());
    Ok(())
}

#[nolog]
pub(super) async fn applied_blocks(f: &Fixture, c: &mut Client) -> Result<()> {
    let o = f.org(c, "blocked", true).await?;
    let deny = f.request(c, o, "alias", Kind::Revoke(f.hub)).await?;
    let q = f.request(c, o, "one", Kind::Account401).await?;
    let race = f.proof(c, &q).await?;
    let before = snapshot(c, o).await?;
    // Offline revoke is independent of the missing/unavailable credential.
    ensure!(
        c.execute(
            "UPDATE ot.denial_origin SET pending=true WHERE installation=$1 AND origin=$2",
            &[&f.store.installation, &deny.origin]
        )
        .await?
            == 1
    );
    let proof = f.proof(c, &deny).await?;
    let op = proof.plan.operation;
    ensure!(proof.plan.removed_targets == 2 && proof.plan.origin.is_none());
    ensure!(proof
        .plan
        .retired_subject
        .as_ref()
        .is_some_and(|s| s.0 != deny.incarnation));
    ensure!(!f.gated(c, o, &q.origin).await?);
    let mut writer = checked(&f.pool).await?;
    let tx = Client::transaction(&mut writer).await?;
    reserve(&tx, &proof).await?;
    ensure!(resume(&tx, &f.store, op).await.is_err());
    let peer = c.transaction().await?;
    rejects(
        &peer,
        "SELECT installation FROM ot.denial_store FOR NO KEY UPDATE NOWAIT",
        &[],
        "55P03",
    )
    .await?;
    peer.rollback().await?;
    tx.commit().await?;
    ensure!(
        snapshot(c, o).await? == before && f.progress(c, op).await?.as_deref() == Some("pending")
    );
    overlap(f, c, o, &q, &race).await?;

    // Inject only inside the disposable transaction. Prove alias removal,
    // D1 head and reason had all been written before forcing rollback.
    let tx = Client::transaction(&mut writer).await?;
    tx.batch_execute(r#"
        CREATE FUNCTION ot.denial_fault() RETURNS trigger LANGUAGE plpgsql AS $$
        BEGIN
          IF NEW.phase='applied' AND EXISTS (
            SELECT FROM ot.receiver_org r JOIN ot.receiver_anchor a USING(org_id)
             WHERE r.last_mutation_id=NEW.operation AND a.reason='revoked'
               AND NOT EXISTS (SELECT FROM ot.receiver_target t WHERE t.org_id=a.org_id AND t.hub_uuid=a.hub_uuid)
          ) THEN RAISE EXCEPTION 'after effect' USING ERRCODE='PD003'; END IF;
          RETURN NEW;
        END;
        $$;
        CREATE TRIGGER denial_fault AFTER UPDATE ON ot.denial_intent
          FOR EACH ROW EXECUTE FUNCTION ot.denial_fault();
    "#).await?;
    let err = resume(&tx, &f.store, op)
        .await
        .err()
        .context("fault missed")?;
    ensure!(
        err.downcast_ref::<tokio_postgres::Error>()
            .and_then(|e| e.code())
            .map(|c| c.code())
            == Some("PD003")
    );
    tx.rollback().await?;
    ensure!(
        snapshot(c, o).await? == before && f.progress(c, op).await?.as_deref() == Some("pending")
    );
    let tx = Client::transaction(&mut writer).await?;
    ensure!(resume(&tx, &f.store, op).await? == (Stage::Applied, proof.plan.clone()));
    tx.commit().await?;
    let changed = snapshot(c, o).await?;
    ensure!(
        changed.head.is_some_and(|h| h.mutation == op)
            && changed.anchors[&f.hub].reason == Some(Reason::Revoked)
            && changed.anchors[&f.hub].keys == before.anchors[&f.hub].keys
            && changed.anchors[&f.other] == before.anchors[&f.other]
            && changed.targets.len() == 1
            && changed.targets["two"] == before.targets["two"]
    );
    ensure!(f.progress(c, op).await?.as_deref() == Some("applied"));
    overlap(f, c, o, &q, &race).await?;
    let tx = Client::transaction(&mut writer).await?;
    ensure!(resume(&tx, &f.store, op).await.is_err()); // same backend
    tx.rollback().await?;
    let mut fresh = checked(&f.pool).await?;
    ensure!(pid(&fresh).await? != pid(&writer).await?);
    let tx = Client::transaction(&mut fresh).await?;
    ensure!(resume(&tx, &f.store, op).await? == (Stage::Settled, proof.plan.clone()));
    tx.commit().await?;
    ensure!(!f.gated(c, o, &q.origin).await? && snapshot(c, o).await? == changed);
    ensure!(f.evidence(c, op).await? == proof.plan);
    let tx = c.transaction().await?;
    ensure!(reserve(&tx, &race).await.is_err()); // stale after release
    tx.rollback().await?;
    let unknown = f
        .request(c, o, "one", Kind::Continuity(Uuid::new_v4()))
        .await?;
    ensure!(f.proof(c, &unknown).await.is_err());
    let cont = f.request(c, o, "one", Kind::Continuity(f.hub)).await?;
    let p = f.proof(c, &cont).await?;
    ensure!(p.plan.removed_targets == 0);
    finish(f, &p).await?;
    let later = snapshot(c, o).await?;
    ensure!(
        later.anchors[&f.hub].reason == Some(Reason::Revoked)
            && later.anchors[&f.hub].revision == 2
            && later.targets == changed.targets
    );
    Ok(())
}

#[nolog]
async fn finish(f: &Fixture, p: &Authorized) -> Result<()> {
    let op = p.plan.operation;
    f.lost(op, Some(p), true).await?;
    f.lost(op, None, true).await?;
    f.lost(op, None, true).await?;
    Ok(())
}

// A changed version without any visible account change must still close.
// Never infer an outcome from a mixed snapshot even on another backend.
#[nolog]
async fn mixed(f: &Fixture, c: &mut Client, q: &Request, op: Uuid) -> Result<()> {
    let tx = c.transaction().await?;
    ensure!(
        tx.execute(
            "UPDATE ot.denial_slot SET version=version+1 WHERE org_id=$1 AND slot_id=$2",
            &[&q.org, &q.slot]
        )
        .await?
            == 1
    );
    ensure!(resume(&tx, &f.store, op).await.is_err());
    tx.rollback().await?;
    Ok(())
}

#[nolog]
pub(super) async fn restart(f: &Fixture, c: &mut Client) -> Result<()> {
    let o = f.org(c, "restart", true).await?;
    let q = f.request(c, o, "one", Kind::Drift).await?;
    let before = snapshot(c, o).await?;
    let stale = f.proof(c, &q).await?;
    // Competing confirmation wins first. Use D1's real final-head writer.
    let tx = c.transaction().await?;
    lock_store(&tx, &f.store).await?;
    ensure!(!blocked(&tx, &f.store, o, &q.origin).await?);
    let locked = lock_current(&tx, o, &before).await?;
    ensure!(
        tx.execute(
            "UPDATE ot.receiver_target SET compared_at=compared_at+interval '1 second'
        WHERE org_id=$1 AND slot_id='one'",
            &[&o.id]
        )
        .await?
            == 1
    );
    let confirmed = locked.finish(read_org_snapshot(&tx, o).await?).await?.after;
    tx.commit().await?;
    let tx = c.transaction().await?;
    ensure!(reserve(&tx, &stale).await.is_err());
    tx.rollback().await?;
    ensure!(f.progress(c, stale.plan.operation).await?.is_none());
    let authorized = f.proof(c, &q).await?;
    let op = authorized.plan.operation;
    // A pre-intent crash cannot recreate the authorization.
    let tx = c.transaction().await?;
    ensure!(resume(&tx, &f.store, Uuid::new_v4()).await.is_err());
    tx.rollback().await?;
    f.lost(op, Some(&authorized), false).await?;
    ensure!(f.progress(c, op).await?.is_none() && Boot::start().needs_owner(&q));
    // Only the original, still-current action can resubmit TX1.
    let first = f.lost(op, Some(&authorized), true).await?;
    drop(authorized);
    let mut boot = Boot::start();
    ensure!(boot.needs_owner(&q) && f.progress(c, op).await?.as_deref() == Some("pending"));
    mixed(f, c, &q, op).await?;
    ensure!(f.lost(op, None, false).await? != first);
    ensure!(
        f.progress(c, op).await?.as_deref() == Some("pending")
            && snapshot(c, o).await? == confirmed
    );
    let second = f.lost(op, None, true).await?;
    ensure!(second != first && f.progress(c, op).await?.as_deref() == Some("applied"));
    let after = snapshot(c, o).await?;
    ensure!(
        after
            .head
            .is_some_and(|h| h.mutation == op && h.revision == 2)
            && !after.targets.contains_key("one")
            && after.targets.len() == 2
            && after.targets["alias"] == confirmed.targets["alias"]
            && after.targets["two"] == confirmed.targets["two"]
            && after.anchors == confirmed.anchors
    );
    let old_boot = boot.id;
    boot = Boot::start();
    boot.compared = Some((old_boot, q.org, q.uuid, q.slot.clone(), q.incarnation));
    ensure!(boot.needs_owner(&q) && f.gated(c, o, &q.origin).await?);
    mixed(f, c, &q, op).await?;
    ensure!(f.lost(op, None, false).await? != second);
    ensure!(
        f.progress(c, op).await?.as_deref() == Some("applied") && f.gated(c, o, &q.origin).await?
    );
    let third = f.lost(op, None, true).await?;
    ensure!(third != second && f.progress(c, op).await?.as_deref() == Some("settled"));
    let p = f.evidence(c, op).await?;
    ensure!(
        p.request == q
            && p.slot_version == (0, 1)
            && p.removed_targets == 1
            && p.orgs[0].membership == (0, 1)
            && p.orgs[0].barrier.settled == 2
    );
    ensure!(
        !f.gated(c, o, &q.origin).await? && boot.needs_owner(&q) && Boot::start().needs_owner(&q)
    );
    ensure!(snapshot(c, o).await? == after && f.proof(c, &q).await.is_err());
    let tx = c.transaction().await?;
    rejects(&tx, "UPDATE ot.denial_receipt SET spec=spec", &[], "PD001").await?;
    rejects(&tx, "DELETE FROM ot.denial_receipt", &[], "PD001").await?;
    rejects(&tx, "TRUNCATE ot.denial_receipt", &[], "PD001").await?;
    tx.rollback().await?;
    Ok(())
}

#[nolog]
pub(super) async fn histories(f: &Fixture, c: &mut Client) -> Result<()> {
    for (i, reverse) in [false, true].into_iter().enumerate() {
        let a = f.org(c, &format!("first-{i}"), true).await?;
        let b = f.org(c, &format!("second-{i}"), true).await?;
        let qa = f.request(c, a, "one", Kind::Account401).await?;
        let qb = f.request(c, b, "alias", Kind::Revoke(f.hub)).await?;
        let left = f.proof(c, &qa).await?;
        let right = f.proof(c, &qb).await?;
        let x = left.plan.operation;
        let y = right.plan.operation;
        tokio::try_join!(f.lost(x, Some(&left), true), f.lost(y, Some(&right), true))?;
        ensure!(f.gated(c, a, &qa.origin).await? && f.gated(c, b, &qb.origin).await?);
        tokio::try_join!(f.lost(x, None, true), f.lost(y, None, true))?;
        let order = if reverse { [y, x] } else { [x, y] };
        f.lost(order[0], None, true).await?;
        ensure!(f.progress(c, order[1]).await?.as_deref() == Some("applied"));
        f.lost(order[1], None, true).await?;
        // Advance both scopes again before looking for either old receipt.
        let hold = f.request(c, a, "one", Kind::Member403).await?;
        let later = f.proof(c, &hold).await?;
        finish(f, &later).await?;
        let cont = f.request(c, b, "one", Kind::Continuity(f.hub)).await?;
        let stronger = f.proof(c, &cont).await?;
        finish(f, &stronger).await?;
        ensure!(
            later.plan.orgs[0].barrier.before == left.plan.orgs[0].barrier.settled
                && stronger.plan.orgs[0].barrier.before == right.plan.orgs[0].barrier.settled
        );
        ensure!(f.evidence(c, x).await? == left.plan && f.evidence(c, y).await? == right.plan);
        ensure!(
            f.evidence(c, later.plan.operation).await? == later.plan
                && f.gated(c, a, &qa.origin).await?
        );
        let s = snapshot(c, b).await?;
        ensure!(
            s.head
                .is_some_and(|h| h.mutation == stronger.plan.operation)
                && s.anchors[&f.hub].reason == Some(Reason::Revoked)
        );
    }
    Ok(())
}

#[nolog]
pub(super) async fn no_heads(f: &Fixture, c: &mut Client) -> Result<()> {
    let a = f.org(c, "empty-a", false).await?;
    let b = f.org(c, "empty-b", false).await?;
    let sa = snapshot(c, a).await?;
    let sb = snapshot(c, b).await?;
    ensure!(sa.head.is_none() && sb.head.is_none());
    let q = f.request(c, a, "shared", Kind::Member403).await?;
    let other = f.request(c, b, "shared", Kind::Account401).await?;
    let unrelated = f.request(c, b, "one", Kind::Account401).await?;
    let p = f.proof(c, &q).await?;
    let race = f.proof(c, &other).await?;
    ensure!(q.origin == other.origin && p.plan.orgs.len() == 2 && p.plan.registration.is_none());
    // A replacement beats a delayed adverse observation, even when its
    // slot has no prior registration or corresponding D1 row.
    let tx = c.transaction().await?;
    ensure!(
        tx.execute(
            "UPDATE ot.denial_slot SET incarnation=gen_random_uuid()
        WHERE org_id=$1 AND slot_id='shared'",
            &[&b.id]
        )
        .await?
            == 1
    );
    ensure!(reserve(&tx, &p).await.is_err());
    tx.rollback().await?;
    let tx = c.transaction().await?;
    ensure!(
        tx.execute(
            "DELETE FROM ot.denial_slot WHERE org_id=$1 AND slot_id='shared'",
            &[&b.id]
        )
        .await?
            == 1
    );
    ensure!(capture(&tx, &f.store, &q).await.is_err());
    tx.rollback().await?;
    // A new slot in an otherwise unrelated org must respect the origin
    // reservation even when there is no slot at this origin yet.
    let outside = f.org(c, "outside", true).await?;
    ensure!(!f.gated(c, outside, &q.origin).await?);
    let op = p.plan.operation;
    f.lost(op, Some(&p), true).await?;
    ensure!(f.gated(c, outside, &q.origin).await?);
    overlap(f, c, b, &other, &race).await?;
    f.lost(op, None, true).await?;
    ensure!(f.gated(c, outside, &q.origin).await?);
    overlap(f, c, b, &other, &race).await?;
    f.lost(op, None, true).await?;
    ensure!(
        f.gated(c, a, &q.origin).await?
            && f.gated(c, b, &other.origin).await?
            && !f.gated(c, b, &unrelated.origin).await?
            && f.proof(c, &other).await.is_err()
    );
    ensure!(snapshot(c, a).await? == sa && snapshot(c, b).await? == sb);
    let receipt = f.evidence(c, op).await?;
    ensure!(
        receipt == p.plan
            && receipt.origin.as_ref().is_some_and(|s| s.hold == (0, 1))
            && receipt
                .orgs
                .iter()
                .all(|s| s.head == (None, None) && s.membership == (0, 0))
    );
    let r = c
        .query_one(
            "SELECT held=generation,hold_mutation FROM ot.denial_origin WHERE origin=$1",
            &[&q.origin],
        )
        .await?;
    ensure!(r.try_get::<_, bool>(0)? && r.try_get::<_, Uuid>(1)? == op);
    let clear = f.proof(c, &unrelated).await?;
    ensure!(clear.plan.registration.is_none() && clear.plan.removed_targets == 0);
    finish(f, &clear).await?;
    let state = snapshot(c, b).await?;
    ensure!(
        state.head
            == Some(Head {
                revision: 1,
                mutation: clear.plan.operation
            })
            && state.anchors.is_empty()
            && state.targets.is_empty()
            && snapshot(c, a).await? == sa
    );
    let tx = c.transaction().await?;
    lock_store(&tx, &f.store).await?;
    let image = capture(&tx, &f.store, &unrelated).await?;
    let row = &image.orgs[&b.id];
    ensure!(
        row.revision == 1
            && row.slots["one"].version == 1
            && row.slots["one"].record.is_none()
            && row.slots["shared"].version == 0
            && row.slots.len() == 2
    );
    tx.rollback().await?;
    ensure!(f.gated(c, b, &q.origin).await? && f.evidence(c, op).await? == receipt);
    // A full counter refuses the reservation before applying any effects.
    let tx = c.transaction().await?;
    ensure!(
        tx.execute(
            "UPDATE ot.denial_org SET barrier=18446744073709551614 WHERE org_id=$1",
            &[&b.id]
        )
        .await?
            == 1
    );
    let saturated = capture(&tx, &f.store, &unrelated).await?;
    ensure!(Plan::derive(&f.store, Uuid::new_v4(), &unrelated, &saturated).is_err());
    tx.rollback().await?;
    Ok(())
}
