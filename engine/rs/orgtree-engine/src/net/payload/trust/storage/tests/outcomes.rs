use super::lifecycle::{conflict, retire, suspend};
use super::*;

// A fixture-only competing writer. It needs the same exact preimage as
// withdrawal and must never revive a suspended anchor.
#[nolog]
async fn confirm(tx: &Transaction<'_>, s: &Snapshot, hub: Uuid, slot: &str) -> Result<Snapshot> {
    let lock = lock_current(tx, s.org, s).await?;
    ensure!(!s.targets.contains_key(slot) && s.anchors[&hub].reason.is_none());
    insert_target(tx, s.org, slot, hub).await?;
    let after = read_org_snapshot(tx, s.org).await?;
    ensure!(after.targets[slot].confirmed.is_some() && after.targets.len() == s.targets.len() + 1);
    Ok(lock.finish(after).await?.after)
}

// Raise only if both the anchor change and alias deletion are visible at
// the final write. A different failure cannot satisfy this control.
#[nolog]
async fn fail_last(c: &mut Client, s: &Snapshot, u: Uuid) -> Result<()> {
    let tx = c.transaction().await?;
    let lock = lock_current(&tx, s.org, s).await?;
    tx.batch_execute(r#"
        CREATE FUNCTION ot.probe_revision() RETURNS trigger LANGUAGE plpgsql AS $$
        BEGIN
            IF EXISTS (
                SELECT FROM ot.receiver_anchor a WHERE a.org_id=NEW.org_id AND a.reason='revoked'
                  AND a.anchor_revision=1 AND NOT EXISTS (
                    SELECT FROM ot.receiver_target t WHERE t.org_id=a.org_id AND t.hub_uuid=a.hub_uuid)
            ) THEN
                RAISE EXCEPTION 'fixture final revision fault' USING ERRCODE='PT001';
            END IF;
            RETURN NEW;
        END;
        $$;
        CREATE TRIGGER probe_revision BEFORE UPDATE ON ot.receiver_org
            FOR EACH ROW EXECUTE FUNCTION ot.probe_revision();
    "#).await?;
    let err = lock
        .suspend_anchor(u, Suspension::Revoke("alias"))
        .await
        .err()
        .context("revision fault not reached")?;
    ensure!(
        err.downcast_ref::<tokio_postgres::Error>()
            .and_then(|e| e.code())
            .map(|code| code.code())
            == Some("PT001")
    );
    tx.rollback().await?;
    ensure!(snapshot(c, s.org).await? == *s);
    Ok(())
}

// The harness knows which outcome it induced. Only the pending record and
// freshly read facts reach the matcher. Detach instead of recycling the old
// backend, even following a successful explicit rollback.
#[nolog]
async fn lose(
    pool: &Pool,
    mut writer: Object,
    peer: &mut Client,
    s: &Snapshot,
    u: Uuid,
    commit: bool,
) -> Result<(Object, Pending, Snapshot)> {
    let old = pid(&writer).await?;
    let prior = snapshot(peer, s.org).await?;
    ensure!(prior == *s);
    let pending = {
        let tx = Client::transaction(&mut writer).await?;
        let p = suspend(&tx, s.org, s, u, Suspension::Revoke("alias")).await?;
        conflict(peer, s.org.id).await?;
        if commit {
            tx.commit().await?;
        } else {
            tx.rollback().await?;
        }
        p
    };
    drop(Object::take(writer));
    let mut next = checked(pool).await?;
    let new = pid(&next).await?;
    ensure!(new != old && new != pid(peer).await?);
    let actual = snapshot(&mut next, s.org).await?;
    ensure!(readback(Some(&pending), None) == Observation::Unresolved);
    let observed = readback(Some(&pending), Some(&actual));
    if commit {
        ensure!(observed == Observation::Committed && actual == pending.after);
        // Revoke won the second race. A newly supplied confirmation based
        // on the old snapshot loses, even for a previously empty slot.
        let tx = peer.transaction().await?;
        ensure!(confirm(&tx, &prior, u, "late").await.is_err());
        ensure!(read_org_snapshot(&tx, s.org).await? == actual);
        tx.rollback().await?;
    } else {
        ensure!(observed == Observation::PriorNeedsRetry && actual == prior);
    }
    let mut mixed = pending.after.clone();
    mixed.targets = prior.targets.clone();
    ensure!(readback(Some(&pending), Some(&mixed)) == Observation::Unresolved);
    Ok((next, pending, actual))
}

#[nolog]
pub(super) async fn check(
    pool: &Pool,
    mut writer: Object,
    peer: &mut Client,
    s: &Snapshot,
    u: Uuid,
    v: Uuid,
) -> Result<()> {
    let org = s.org;
    // Confirmation wins first. The second backend observes the conflict
    // before commit and cannot revoke using its old snapshot afterwards.
    let stale = snapshot(peer, org).await?;
    let confirmed = {
        let tx = Client::transaction(&mut writer).await?;
        let added = confirm(&tx, s, u, "third").await?;
        conflict(peer, org.id).await?;
        tx.commit().await?;
        added
    };
    let tx = peer.transaction().await?;
    ensure!(suspend(&tx, org, &stale, u, Suspension::Revoke("h1"))
        .await
        .is_err());
    ensure!(read_org_snapshot(&tx, org).await? == confirmed);
    tx.rollback().await?;

    let tx = peer.transaction().await?;
    let before = retire(&tx, org, &confirmed, Lifecycle::Disable("alias"))
        .await?
        .after;
    tx.commit().await?;
    ensure!(
        before.targets["alias"].confirmed.is_none()
            && before.targets["h1"].confirmed.is_some()
            && before.targets["third"].confirmed.is_some()
    );
    fail_last(&mut writer, &before, u).await?;
    ensure!(snapshot(peer, org).await? == before);

    let (writer, aborted, prior) = lose(pool, writer, peer, &before, u, false).await?;
    drop(aborted);
    let reopened = snapshot(peer, org).await?;
    ensure!(reopened == prior && readback(None, Some(&reopened)) == Observation::Unresolved);

    // Freshly validate the still-current denial before retrying it.
    let (mut writer, committed, actual) = lose(pool, writer, peer, &reopened, u, true).await?;
    let mut expected = prior.clone();
    expected.targets.retain(|_, t| t.hub != u);
    let anchor = expected.anchors.get_mut(&u).unwrap();
    anchor.reason = Some(Reason::Revoked);
    anchor.revision = 1;
    expected.head = Some(Head {
        revision: prior.head.unwrap().revision + 1,
        mutation: committed.mutation,
    });
    ensure!(
        actual == expected && actual.targets.len() == 1 && actual.targets["h2"] == s.targets["h2"]
    );
    ensure!(actual.anchors[&v] == s.anchors[&v] && actual.anchors[&u].keys == s.anchors[&u].keys);

    // A later denial has zero aliases left. It must advance both counters,
    // preserve Revoked and make old result evidence inconclusive.
    let tx = peer.transaction().await?;
    let newer = suspend(&tx, org, &actual, u, Suspension::Continuity).await?;
    tx.commit().await?;
    let current = snapshot(&mut writer, org).await?;
    expected.anchors.get_mut(&u).unwrap().revision += 1;
    expected.head = Some(Head {
        revision: expected.head.unwrap().revision + 1,
        mutation: newer.mutation,
    });
    ensure!(current == expected && current == newer.after);
    ensure!(readback(Some(&committed), Some(&current)) == Observation::Unresolved);
    let tx = peer.transaction().await?;
    ensure!(
        suspend(&tx, org, &committed.before, u, Suspension::Revoke("alias"))
            .await
            .is_err()
    );
    ensure!(read_org_snapshot(&tx, org).await? == current);
    tx.rollback().await?;
    drop((committed, newer));
    let reopened = snapshot(peer, org).await?;
    ensure!(reopened == current && readback(None, Some(&reopened)) == Observation::Unresolved);
    Ok(())
}
