use super::*;

#[nolog]
pub(super) async fn retire(
    tx: &Transaction<'_>,
    org: Org,
    expected: &Snapshot,
    event: Lifecycle<'_>,
) -> Result<Pending> {
    let lock = lock_current(tx, org, expected).await?;
    if matches!(event, Lifecycle::Trash) {
        let n = tx
            .execute(
                "UPDATE ot.orgs SET state='trashed',trashed_at=now()
              WHERE id=$1 AND uuid=$2 AND state='active'",
                &[&org.id, &org.uuid],
            )
            .await?;
        ensure!(n == 1);
    }
    lock.retire_slot(event).await
}

#[nolog]
pub(super) async fn suspend(
    tx: &Transaction<'_>,
    org: Org,
    expected: &Snapshot,
    hub: Uuid,
    action: Suspension<'_>,
) -> Result<Pending> {
    lock_current(tx, org, expected)
        .await?
        .suspend_anchor(hub, action)
        .await
}

#[nolog]
pub(super) async fn conflict(c: &mut Client, id: i64) -> Result<()> {
    let tx = c.transaction().await?;
    rejects(
        &tx,
        "SELECT id FROM ot.orgs WHERE id=$1 FOR NO KEY UPDATE NOWAIT",
        &[&id],
        "55P03",
    )
    .await?;
    tx.rollback().await?;
    Ok(())
}

#[nolog]
pub(super) async fn first_insert(
    c: &mut Client,
    peer: &mut Client,
    org: Org,
    u: Uuid,
) -> Result<()> {
    let absent = snapshot(c, org).await?;
    ensure!(absent.head.is_none() && absent.anchors.is_empty() && absent.targets.is_empty());
    let tx = c.transaction().await?;
    ensure!(suspend(&tx, org, &absent, u, Suspension::Continuity)
        .await
        .is_err());
    ensure!(read_org_snapshot(&tx, org).await? == absent);
    tx.rollback().await?;

    let stale = snapshot(peer, org).await?;
    let tx = c.transaction().await?;
    let lock = lock_current(&tx, org, &absent).await?;
    // Two checked backends overlap. NOWAIT is the barrier, not a sleep.
    let other = peer.transaction().await?;
    other.batch_execute("SET LOCAL lock_timeout = '2s'").await?;
    for mode in ["NO KEY UPDATE", "SHARE", "UPDATE"] {
        rejects(
            &other,
            &format!("SELECT id FROM ot.orgs WHERE id=$1 FOR {mode} NOWAIT"),
            &[&org.id],
            "55P03",
        )
        .await?;
    }
    other
        .query_one(
            "SELECT id FROM ot.orgs WHERE id=$1 FOR KEY SHARE NOWAIT",
            &[&org.id],
        )
        .await?;
    let n = other
        .execute(
            "INSERT INTO ot.agents(org_id,name,parent_id,tier,state,born)
         SELECT org_id,'key-share',id,'sol','live','2026-12-01'
           FROM ot.agents WHERE org_id=$1 AND name='boss'",
            &[&org.id],
        )
        .await?;
    ensure!(n == 1);
    ensure!(
        other
            .execute(
                "INSERT INTO ot.mail(uid,org_id,sender,recipient_kind,recipient_name,body,state)
        VALUES('key-share',$1,'boss','user','@user','fixture','pending')",
                &[&org.id]
            )
            .await?
            == 1
    );
    other.rollback().await?;
    let p = lock.retire_slot(Lifecycle::Disable("missing")).await?;
    ensure!(
        p.after.head
            == Some(Head {
                revision: 1,
                mutation: p.mutation
            })
            && p.after.targets.is_empty()
    );
    conflict(peer, org.id).await?;
    tx.commit().await?;
    let tx = peer.transaction().await?;
    ensure!(retire(&tx, org, &stale, Lifecycle::Remove("missing"))
        .await
        .is_err());
    ensure!(read_org_snapshot(&tx, org).await? == p.after);
    tx.rollback().await?;
    Ok(())
}

// Independently vary one input on each attempt. Every failure must leave
// the exact locked preimage even before rolling back the transaction.
#[nolog]
async fn refuse_both(
    c: &mut Client,
    actual: &Snapshot,
    org: Org,
    bad: &Snapshot,
    u: Uuid,
) -> Result<()> {
    for revoke in [false, true] {
        let tx = c.transaction().await?;
        let result = if revoke {
            suspend(&tx, org, bad, u, Suspension::Revoke("h1")).await
        } else {
            retire(&tx, org, bad, Lifecycle::Remove("h1")).await
        };
        ensure!(result.is_err(), "unexpected stale write");
        ensure!(read_org_snapshot(&tx, actual.org).await? == *actual);
        tx.rollback().await?;
    }
    Ok(())
}

#[nolog]
pub(super) async fn mismatches(c: &mut Client, s: &Snapshot, u: Uuid, v: Uuid) -> Result<()> {
    let a = s.org;
    for org in [
        Org { id: 0, ..a },
        Org { id: -1, ..a },
        Org { id: i64::MAX, ..a },
        Org {
            uuid: Uuid::nil(),
            ..a
        },
        Org {
            uuid: Uuid::new_v4(),
            ..a
        },
    ] {
        let mut bad = s.clone();
        bad.org = org;
        refuse_both(c, s, org, &bad, u).await?;
    }
    let edits: &[fn(&mut Snapshot, Uuid, Uuid)] = &[
        |b, _, _| b.org.id += 1,
        |b, _, _| b.org.uuid = Uuid::new_v4(),
        |b, _, _| b.trashed = true,
        |b, _, _| b.head = None,
        |b, _, _| b.head.as_mut().unwrap().revision += 1,
        |b, _, _| b.head.as_mut().unwrap().mutation = Uuid::new_v4(),
        |b, u, _| b.anchors.get_mut(&u).unwrap().revision += 1,
        |b, u, _| b.anchors.get_mut(&u).unwrap().reason = Some(Reason::Continuity),
        |b, u, _| {
            b.anchors.remove(&u);
        },
        |b, u, _| {
            b.anchors.get_mut(&u).unwrap().keys.remove(&LARGE);
        },
        |b, u, _| b.anchors.get_mut(&u).unwrap().keys.get_mut(&1).unwrap()[31] ^= 1,
        |b, _, _| {
            b.targets.remove("alias");
        },
        |b, _, _| {
            let t = b.targets.remove("h1").unwrap();
            b.targets.insert("swap".into(), t);
        },
        |b, _, v| b.targets.get_mut("h1").unwrap().hub = v,
        |b, _, _| b.targets.get_mut("h1").unwrap().slot_incarnation = Uuid::new_v4(),
        |b, _, _| b.targets.get_mut("h1").unwrap().registration_id = Uuid::new_v4(),
        |b, _, _| b.targets.get_mut("h1").unwrap().installation_id = Uuid::new_v4(),
        |b, _, _| b.targets.get_mut("h1").unwrap().credential_generation = Uuid::new_v4(),
        |b, _, _| b.targets.get_mut("h1").unwrap().canonical_origin = "https://two.invalid".into(),
        |b, _, _| b.targets.get_mut("h1").unwrap().owner = "c".repeat(64),
        |b, _, _| b.targets.get_mut("h1").unwrap().registered_at.push('1'),
        |b, _, _| b.targets.get_mut("h1").unwrap().root_id.push('2'),
        |b, _, _| b.targets.get_mut("h1").unwrap().confirmed = None,
        |b, _, _| {
            b.targets
                .get_mut("h1")
                .unwrap()
                .confirmed
                .as_mut()
                .unwrap()
                .member_id
                .push('x')
        },
        |b, _, _| {
            b.targets
                .get_mut("h1")
                .unwrap()
                .confirmed
                .as_mut()
                .unwrap()
                .network_slug
                .push('x')
        },
        |b, _, _| {
            b.targets
                .get_mut("h1")
                .unwrap()
                .confirmed
                .as_mut()
                .unwrap()
                .server_account_incarnation = Uuid::new_v4()
        },
        |b, _, _| {
            b.targets
                .get_mut("h1")
                .unwrap()
                .confirmed
                .as_mut()
                .unwrap()
                .compared_at += chrono::Duration::microseconds(1)
        },
    ];
    for edit in edits {
        let mut bad = s.clone();
        edit(&mut bad, u, v);
        ensure!(bad != *s);
        refuse_both(c, s, a, &bad, u).await?;
    }
    for (hub, action) in [
        (Uuid::new_v4(), Suspension::Continuity),
        (Uuid::nil(), Suspension::Continuity),
        (u, Suspension::Revoke("missing")),
        (u, Suspension::Revoke("h2")),
    ] {
        let tx = c.transaction().await?;
        ensure!(suspend(&tx, a, s, hub, action).await.is_err());
        ensure!(read_org_snapshot(&tx, a).await? == *s);
        tx.rollback().await?;
    }
    Ok(())
}

#[nolog]
pub(super) async fn edges(c: &mut Client, s: &Snapshot, u: Uuid, v: Uuid) -> Result<()> {
    let a = s.org;
    for disable in [false, true] {
        for event in [
            Lifecycle::Remove("h1"),
            Lifecycle::Replacement("h1"),
            Lifecycle::ReEnable("h1"),
        ] {
            let tx = c.transaction().await?;
            let mut prior = s.clone();
            if disable {
                for i in 1..=2 {
                    let p = retire(&tx, a, &prior, Lifecycle::Disable("h1")).await?;
                    prior.targets.get_mut("h1").unwrap().confirmed = None;
                    prior.head = Some(Head {
                        revision: LARGE + i,
                        mutation: p.mutation,
                    });
                    ensure!(prior == p.after);
                }
            }
            let p = retire(&tx, a, &prior, event).await?;
            prior.targets.remove("h1").context("missing target")?;
            prior.head = Some(Head {
                revision: prior.head.unwrap().revision + 1,
                mutation: p.mutation,
            });
            ensure!(p.after == prior);
            for absent in [
                Lifecycle::Disable("h1"),
                Lifecycle::Remove("h1"),
                Lifecycle::ReEnable("h1"),
                Lifecycle::Replacement("h1"),
            ] {
                let p = retire(&tx, a, &prior, absent).await?;
                prior.head = Some(Head {
                    revision: prior.head.unwrap().revision + 1,
                    mutation: p.mutation,
                });
                ensure!(prior == p.after);
            }
            tx.rollback().await?;
        }
    }

    // Known U may fail continuity on an unconfirmed alias. Cover both
    // surviving aliases and a known anchor with no targets left.
    for empty in [false, true] {
        let tx = c.transaction().await?;
        let mut prior = s.clone();
        if empty {
            for slot in ["h1", "alias"] {
                prior = retire(&tx, a, &prior, Lifecycle::Remove(slot)).await?.after;
            }
        }
        ensure!(!prior.targets.contains_key("unconfirmed"));
        let changed = suspend(&tx, a, &prior, u, Suspension::Continuity)
            .await?
            .after;
        ensure!(
            changed.anchors[&u].reason == Some(Reason::Continuity)
                && changed.anchors[&u].revision == 1
        );
        ensure!(
            changed.anchors[&u].keys == s.anchors[&u].keys && changed.anchors[&v] == s.anchors[&v]
        );
        ensure!(changed.targets.len() == 1 && changed.targets["h2"] == s.targets["h2"]);
        tx.rollback().await?;
    }
    trash(c, s).await
}

#[nolog]
async fn trash(c: &mut Client, s: &Snapshot) -> Result<()> {
    let org = s.org;
    let tx = c.transaction().await?;
    ensure!(lock_current(&tx, org, s)
        .await?
        .retire_slot(Lifecycle::Trash)
        .await
        .is_err());
    tx.rollback().await?;

    let tx = c.transaction().await?;
    let disabled = retire(&tx, org, s, Lifecycle::Disable("h1")).await?.after;
    let trashed = retire(&tx, org, &disabled, Lifecycle::Trash).await?.after;
    ensure!(trashed.trashed && trashed.targets.is_empty() && trashed.anchors == s.anchors);
    ensure!(
        lock_current(&tx, org, &trashed).await.is_err() && lock_current(&tx, org, s).await.is_err()
    );
    let new = tx
        .query_one(
            "INSERT INTO ot.orgs(uuid,slug,name)
         VALUES(gen_random_uuid(),'acme','Replacement') RETURNING id,uuid",
            &[],
        )
        .await?;
    let fresh = Org {
        id: new.try_get(0)?,
        uuid: new.try_get(1)?,
    };
    let blank = read_org_snapshot(&tx, fresh).await?;
    ensure!(
        fresh.id != org.id
            && fresh.uuid != org.uuid
            && blank.head.is_none()
            && blank.anchors.is_empty()
            && blank.targets.is_empty()
    );
    ensure!(
        tx.execute(
            "UPDATE ot.orgs SET slug='restored',state='active',trashed_at=NULL WHERE id=$1",
            &[&org.id]
        )
        .await?
            == 1
    );
    let restored = read_org_snapshot(&tx, org).await?;
    ensure!(
        !restored.trashed
            && restored.targets.is_empty()
            && restored.anchors == s.anchors
            && restored.head == trashed.head
    );
    ensure!(lock_current(&tx, org, s).await.is_err());
    tx.rollback().await?;
    Ok(())
}
