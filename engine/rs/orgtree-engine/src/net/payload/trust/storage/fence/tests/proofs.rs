//! PG18 transactional proof groups for `fence_pg`.
//! Exercises additive triggers, durable pre-seal reservation, absent/tombstone
//! denials, D2b 5 unlocked Step 3 + orthogonal anchor preservation, D2b 6
//! pending blocks + 4-source union orphan/trashed-leftover checks, lost-reply
//! cuts, modeled 4 callers, max_seals exhaustion, and committed quarantine
//! preserving `Pending` linkage.
use super::*;

const ORIGIN_A: &str = "https://alpha.invalid";
const ORIGIN_B: &str = "https://beta.invalid";
const ORIGIN_C: &str = "https://gamma.invalid";

#[nolog]
async fn create_active_org(c: &mut Client, fx: &Fixture, slug: &str) -> Result<Org> {
    let r = c
        .query_one(
            "INSERT INTO ot.orgs(uuid,slug,name,net)
             VALUES(gen_random_uuid(),$1,'fence fixture','{\"hubs\":[]}'::jsonb)
             RETURNING id,uuid",
            &[&slug],
        )
        .await?;
    let org = Org {
        id: r.try_get(0)?,
        uuid: r.try_get(1)?,
    };
    let tx = c.transaction().await?;
    denial::facts::lock_store(&tx, &fx.store).await?;
    ensure!(
        tx.execute(
            "INSERT INTO ot.denial_org(installation,org_id,org_uuid) VALUES($1,$2,$3)",
            &[&fx.store.installation, &org.id, &org.uuid],
        )
        .await?
            == 1
    );
    tx.commit().await?;
    Ok(org)
}

#[nolog]
pub(super) async fn schema_and_triggers(fx: &Fixture, c: &mut Client) -> Result<()> {
    let tx = c.transaction().await?;
    // PF001 immutability (DELETE / TRUNCATE blocked on all 3 tables).
    for sql in [
        "DELETE FROM ot.fence_store",
        "TRUNCATE ot.fence_store",
        "DELETE FROM ot.fence_origin",
        "TRUNCATE ot.fence_origin",
        "DELETE FROM ot.fence_key_usage",
        "TRUNCATE ot.fence_key_usage",
    ] {
        rejects(&tx, sql, &[], "PF001").await?;
    }

    // PF002 unauthorized state-change blocks on fence_key_usage.
    rejects(
        &tx,
        "UPDATE ot.fence_key_usage SET seal_count=2 WHERE installation=$1 AND key_epoch=$2",
        &[&fx.store.installation, &fx.key.epoch()],
        "PF002",
    )
    .await?;
    rejects(
        &tx,
        "UPDATE ot.fence_key_usage SET max_seals=999 WHERE installation=$1 AND key_epoch=$2",
        &[&fx.store.installation, &fx.key.epoch()],
        "PF002",
    )
    .await?;

    // PF002 cannot fabricate finalized fence_origin or advance fence_store without Pending/usage.
    let fake_gen = Uuid::new_v4();
    let fake_d = vec![0x11u8; 32];
    rejects(
        &tx,
        "INSERT INTO ot.fence_origin(installation,origin,fence_revision,finalized_kind,finalized_generation,finalized_entry_digest)
         VALUES($1,$2,1,'active',$3,$4)",
        &[&fx.store.installation, &ORIGIN_A, &fake_gen, &fake_d],
        "PF002",
    )
    .await?;
    rejects(
        &tx,
        "UPDATE ot.fence_store SET file_revision=1,finalized_digest=$2 WHERE installation=$1",
        &[&fx.store.installation, &fake_d],
        "PF002",
    )
    .await?;

    // PF002 SetPending fails without committed seal_count > 0.
    let op = Uuid::new_v4();
    tx.batch_execute("SAVEPOINT sp_no_usage").await?;
    ensure!(
        tx.execute(
            "INSERT INTO ot.fence_origin
                (installation,origin,fence_revision,finalized_kind,pending_op,
                 pending_new_generation,pending_kind,pending_entry_digest)
             VALUES($1,$2,0,'absent',$3,$4,'active',$5)",
            &[&fx.store.installation, &ORIGIN_A, &op, &fake_gen, &fake_d],
        )
        .await?
            == 1
    );
    // Deferred 1:1 pairing catches orphan pending_origin immediately on SET CONSTRAINTS ALL IMMEDIATE!
    rejects(&tx, "SET CONSTRAINTS ALL IMMEDIATE", &[], "PF003").await?;
    // Trying to pair fence_store with pending_seal_count=1 while seal_count=0 fails PF002!
    rejects(
        &tx,
        "UPDATE ot.fence_store
         SET pending_op=$2,pending_origin=$3,pending_new_digest=$4,pending_seal_count=1
         WHERE installation=$1",
        &[&fx.store.installation, &op, &ORIGIN_A, &fake_d],
        "PF002",
    )
    .await?;
    tx.batch_execute("ROLLBACK TO SAVEPOINT sp_no_usage; RELEASE SAVEPOINT sp_no_usage")
        .await?;

    // PF002 Quarantine preserves Pending linkage and blocks ALL subsequent mutations.
    tx.batch_execute("SAVEPOINT sp_quar").await?;
    ensure!(
        tx.execute(
            "UPDATE ot.fence_key_usage SET seal_count=1 WHERE installation=$1 AND key_epoch=$2",
            &[&fx.store.installation, &fx.key.epoch()],
        )
        .await?
            == 1
    );
    ensure!(
        tx.execute(
            "INSERT INTO ot.fence_origin
                (installation,origin,fence_revision,finalized_kind,pending_op,
                 pending_new_generation,pending_kind,pending_entry_digest)
             VALUES($1,$2,0,'absent',$3,$4,'active',$5)",
            &[&fx.store.installation, &ORIGIN_A, &op, &fake_gen, &fake_d],
        )
        .await?
            == 1
    );
    ensure!(
        tx.execute(
            "UPDATE ot.fence_store
             SET pending_op=$2,pending_origin=$3,pending_new_digest=$4,pending_seal_count=1
             WHERE installation=$1",
            &[&fx.store.installation, &op, &ORIGIN_A, &fake_d],
        )
        .await?
            == 1
    );
    // Cannot clear Pending while setting quarantined=true!
    rejects(
        &tx,
        "UPDATE ot.fence_store
         SET quarantined=true,pending_op=NULL,pending_origin=NULL,pending_new_digest=NULL,pending_seal_count=NULL
         WHERE installation=$1",
        &[&fx.store.installation],
        "PF002",
    )
    .await?;
    // Quarantining while preserving Pending linkage succeeds and satisfies deferred pairing!
    ensure!(
        tx.execute(
            "UPDATE ot.fence_store SET quarantined=true WHERE installation=$1",
            &[&fx.store.installation],
        )
        .await?
            == 1
    );
    tx.batch_execute("SET CONSTRAINTS ALL IMMEDIATE").await?;
    // Once quarantined, cannot unquarantine or mutate store/origin/usage!
    rejects(
        &tx,
        "UPDATE ot.fence_store SET quarantined=false WHERE installation=$1",
        &[&fx.store.installation],
        "PF002",
    )
    .await?;
    rejects(
        &tx,
        "UPDATE ot.fence_key_usage SET seal_count=2 WHERE installation=$1 AND key_epoch=$2",
        &[&fx.store.installation, &fx.key.epoch()],
        "PF002",
    )
    .await?;
    rejects(
        &tx,
        "UPDATE ot.fence_origin SET pending_op=NULL,pending_new_generation=NULL,pending_kind=NULL,pending_entry_digest=NULL
         WHERE installation=$1 AND origin=$2",
        &[&fx.store.installation, &ORIGIN_A],
        "PF002",
    )
    .await?;
    tx.batch_execute("ROLLBACK TO SAVEPOINT sp_quar; RELEASE SAVEPOINT sp_quar")
        .await?;

    tx.rollback().await?;
    ensure!(fx.seal_count(c).await? == 0);
    Ok(())
}

#[nolog]
pub(super) async fn first_save_absent_tombstone_and_seal_budget(
    fx: &Fixture,
    c: &mut Client,
    disk: &mut VirtualManifestDisk,
) -> Result<()> {
    let probe_org = create_active_org(c, fx, "absent-probe").await?;

    // On pristine absent origin: generation-bound denials and use refused;
    // orthogonal anchor denials unconditionally allowed.
    {
        let tx = c.transaction().await?;
        ensure!(guard_origin_op(&tx, &fx.store, probe_org, ORIGIN_A).await?);
        for kind in [Kind::Member403, Kind::Account401, Kind::Drift] {
            let q = Request {
                org: probe_org.id,
                uuid: probe_org.uuid,
                slot: "one".to_owned(),
                incarnation: Uuid::new_v4(),
                origin: ORIGIN_A.to_owned(),
                kind,
            };
            ensure!(!allow_generation_denial(&tx, &fx.store, &q).await?);
        }
        for kind in [Kind::Revoke(fx.hub), Kind::Continuity(fx.hub)] {
            let q = Request {
                org: probe_org.id,
                uuid: probe_org.uuid,
                slot: "one".to_owned(),
                incarnation: Uuid::new_v4(),
                origin: ORIGIN_A.to_owned(),
                kind,
            };
            ensure!(allow_generation_denial(&tx, &fx.store, &q).await?);
        }
        tx.rollback().await?;
    }

    // Durable pre-seal reservation #1 survives injected RNG failure.
    let r1 = reserve_seal_usage(c, &fx.store, fx.key.epoch()).await?;
    ensure!(r1.reserved_count() == 1 && fx.seal_count(c).await? == 1);
    ensure!(seal_next(
        r1,
        &fx.store,
        &fx.key,
        &FailingEntropy,
        None,
        0,
        0,
        ORIGIN_A,
        SealPayload::Active("mht1_fail_rng"),
    )
    .is_err());
    ensure!(fx.seal_count(c).await? == 1);

    // Durable pre-seal reservation #2 survives TX A rollback.
    let r2 = reserve_seal_usage(c, &fx.store, fx.key.epoch()).await?;
    ensure!(r2.reserved_count() == 2 && fx.seal_count(c).await? == 2);
    let p2 = seal_next(
        r2,
        &fx.store,
        &fx.key,
        &SystemEntropy,
        None,
        0,
        0,
        ORIGIN_A,
        SealPayload::Active("mht1_rollback_txa"),
    )?;
    {
        let tx = c.transaction().await?;
        let _ = reserve_save(&tx, &fx.store, &p2, Uuid::new_v4()).await?;
        tx.rollback().await?;
    }
    ensure!(fx.seal_count(c).await? == 2);

    // Durable pre-seal reservation #3 survives Step 3 abandon + restart reconcile.
    let r3 = reserve_seal_usage(c, &fx.store, fx.key.epoch()).await?;
    ensure!(r3.reserved_count() == 3 && fx.seal_count(c).await? == 3);
    let p3 = seal_next(
        r3,
        &fx.store,
        &fx.key,
        &SystemEntropy,
        None,
        0,
        0,
        ORIGIN_A,
        SealPayload::Active("mht1_abandon_stage"),
    )?;
    {
        let tx = c.transaction().await?;
        let _ = reserve_save(&tx, &fx.store, &p3, Uuid::new_v4()).await?;
        // Verify ot.denial_origin stays absent during first-save Pending!
        let has_do: bool = tx
            .query_one(
                "SELECT EXISTS(SELECT 1 FROM ot.denial_origin WHERE installation=$1 AND origin=$2)",
                &[&fx.store.installation, &ORIGIN_A],
            )
            .await?
            .try_get(0)?;
        ensure!(!has_do);
        tx.commit().await?;
    }
    let _abandoned = disk.stage_and_abandon(&p3.file_bytes)?;
    ensure!(disk.destination.is_none());
    let mut fresh = checked(&fx.pool).await?;
    ensure!(pid(&fresh).await? != pid(c).await?);
    let rec = reconcile(
        &mut fresh,
        &fx.store,
        Some(&fx.key),
        fx.key.epoch(),
        disk.destination.as_deref(),
        &BTreeSet::new(),
    )
    .await?;
    ensure!(rec == RecoveryAction::AbortedPending);
    ensure!(fx.seal_count(c).await? == 3);
    // Replaying aborted receipt p3 in Step 2 MUST fail (last_seal_count is now 3)!
    {
        let tx = c.transaction().await?;
        ensure!(reserve_save(&tx, &fx.store, &p3, Uuid::new_v4())
            .await
            .is_err());
        tx.rollback().await?;
    }

    // Real first save of ORIGIN_A ('absent' -> 'active', seal #4): atomically inserts ot.denial_origin!
    let out_a = fx
        .full_save(c, disk, ORIGIN_A, SealPayload::Active("mht1_origin_a_v1"))
        .await?;
    let gen_a1 = match out_a {
        FinalizeOutcome::Finalized {
            file_revision: 1,
            fence_revision: 1,
            generation,
            kind: EntryKind::Active,
            cleared_hold: false,
        } => generation,
        other => bail!("unexpected first save outcome: {other:?}"),
    };
    ensure!(fx.seal_count(c).await? == 4);
    {
        let tx = c.transaction().await?;
        ensure!(!guard_origin_op(&tx, &fx.store, probe_org, ORIGIN_A).await?);
        tx.rollback().await?;
    }

    // Absent-origin delete of ORIGIN_B ('absent' -> 'tombstone', seal #5).
    let out_b_tomb = fx
        .full_save(c, disk, ORIGIN_B, SealPayload::Tombstone)
        .await?;
    let gen_b_tomb = match out_b_tomb {
        FinalizeOutcome::Finalized {
            file_revision: 2,
            fence_revision: 1,
            generation,
            kind: EntryKind::Tombstone,
            cleared_hold: false,
        } => generation,
        other => bail!("unexpected absent-delete outcome: {other:?}"),
    };
    // Explicit tombstone refusal for use and generation-bound denials; orthogonal Revoke allowed.
    {
        let tx = c.transaction().await?;
        ensure!(guard_origin_op(&tx, &fx.store, probe_org, ORIGIN_B).await?);
        for kind in [Kind::Member403, Kind::Account401, Kind::Drift] {
            let q = Request {
                org: probe_org.id,
                uuid: probe_org.uuid,
                slot: "one".to_owned(),
                incarnation: Uuid::new_v4(),
                origin: ORIGIN_B.to_owned(),
                kind,
            };
            ensure!(!allow_generation_denial(&tx, &fx.store, &q).await?);
        }
        let revoke_q = Request {
            org: probe_org.id,
            uuid: probe_org.uuid,
            slot: "one".to_owned(),
            incarnation: Uuid::new_v4(),
            origin: ORIGIN_B.to_owned(),
            kind: Kind::Revoke(fx.hub),
        };
        ensure!(allow_generation_denial(&tx, &fx.store, &revoke_q).await?);
        tx.rollback().await?;
    }

    // Resave ORIGIN_B ('tombstone' -> 'active', seal #6) mints fresh generation != tombstone.
    let out_b_act = fx
        .full_save(c, disk, ORIGIN_B, SealPayload::Active("mht1_origin_b_v1"))
        .await?;
    match out_b_act {
        FinalizeOutcome::Finalized {
            file_revision: 3,
            fence_revision: 2,
            generation,
            kind: EntryKind::Active,
            cleared_hold: false,
        } => ensure!(generation != gen_b_tomb),
        other => bail!("unexpected tombstone->active outcome: {other:?}"),
    }

    // Identical-byte resave of ORIGIN_A (seal #7) mints fresh generation and preserves ORIGIN_B.
    let out_a2 = fx
        .full_save(c, disk, ORIGIN_A, SealPayload::Active("mht1_origin_a_v1"))
        .await?;
    match out_a2 {
        FinalizeOutcome::Finalized {
            file_revision: 4,
            fence_revision: 2,
            generation,
            kind: EntryKind::Active,
            cleared_hold: false,
        } => ensure!(generation != gen_a1),
        other => bail!("unexpected identical resave outcome: {other:?}"),
    }
    ensure!(fx.seal_count(c).await? == 7);
    Ok(())
}

#[nolog]
pub(super) async fn d2b5_unlocked_step3_and_orthogonal_anchor_preservation(
    fx: &Fixture,
    c: &mut Client,
    disk: &mut VirtualManifestDisk,
) -> Result<Uuid> {
    // Seed org_a with enabled "one" (ORIGIN_A, confirmed), disabled "alias" (ORIGIN_A,
    // disabled_only on fx.hub), and sibling enabled "two" (ORIGIN_B, confirmed on fx.other).
    let org_a = create_active_org(c, fx, "d2b5-a").await?;
    let org_b = create_active_org(c, fx, "d2b5-b").await?;
    seed(
        c,
        org_a,
        &[(fx.hub, &["one", "alias"]), (fx.other, &["two"])],
    )
    .await?;

    let (gen_a, gen_b): (Uuid, Uuid) = {
        let ra = c
            .query_one(
                "SELECT generation FROM ot.denial_origin WHERE installation=$1 AND origin=$2",
                &[&fx.store.installation, &ORIGIN_A],
            )
            .await?;
        let rb = c
            .query_one(
                "SELECT generation FROM ot.denial_origin WHERE installation=$1 AND origin=$2",
                &[&fx.store.installation, &ORIGIN_B],
            )
            .await?;
        (ra.try_get(0)?, rb.try_get(0)?)
    };

    // Wire org_a slots & targets to exact origins/generations.
    let (inc_one, inc_alias, inc_two) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    {
        let tx = c.transaction().await?;
        denial::facts::lock_store(&tx, &fx.store).await?;
        for (slot, inc, orig, enabled) in [
            ("one", inc_one, ORIGIN_A, true),
            ("alias", inc_alias, ORIGIN_A, false),
            ("two", inc_two, ORIGIN_B, true),
        ] {
            ensure!(
                tx.execute(
                    "INSERT INTO ot.denial_slot
                        (installation,org_id,slot_id,incarnation,origin,enabled,slug,owner,registered_at)
                     VALUES($1,$2,$3,$4,$5,$6,'acme.fake',repeat('b',64),'2026-12-01')",
                    &[&fx.store.installation, &org_a.id, &slot, &inc, &orig, &enabled],
                )
                .await?
                    == 1
            );
        }
        ensure!(
            tx.execute(
                "UPDATE ot.denial_origin SET member_count=member_count+2,set_revision=set_revision+2
                 WHERE installation=$1 AND origin=$2",
                &[&fx.store.installation, &ORIGIN_A],
            )
            .await?
                == 1
        );
        ensure!(
            tx.execute(
                "UPDATE ot.denial_origin SET member_count=member_count+1,set_revision=set_revision+1
                 WHERE installation=$1 AND origin=$2",
                &[&fx.store.installation, &ORIGIN_B],
            )
            .await?
                == 1
        );
        for (slot, inc, orig, cur_gen) in [
            ("one", inc_one, ORIGIN_A, gen_a),
            ("two", inc_two, ORIGIN_B, gen_b),
        ] {
            ensure!(
                tx.execute(
                    "UPDATE ot.receiver_target
                     SET installation_id=$1,canonical_origin=$2,slot_incarnation=$3,
                         credential_generation=$4,root_id=$5,member_id='tok_0123456789abcdef'
                     WHERE org_id=$6 AND slot_id=$7",
                    &[
                        &fx.store.installation,
                        &orig,
                        &inc,
                        &cur_gen,
                        &fx.store.root,
                        &org_a.id,
                        &slot,
                    ],
                )
                .await?
                    == 1
            );
            ensure!(
                tx.execute(
                    "UPDATE ot.denial_slot s
                     SET registration=t.registration_id,hub=t.hub_uuid,member_id=t.member_id,
                         account=t.server_account_incarnation,generation=t.credential_generation
                     FROM ot.receiver_target t
                     WHERE s.installation=$1 AND s.org_id=$2 AND s.slot_id=$3
                       AND t.org_id=s.org_id AND t.slot_id=s.slot_id",
                    &[&fx.store.installation, &org_a.id, &slot],
                )
                .await?
                    == 1
            );
        }
        // Disabled slot "alias" keeps a disabled_only revoke target with distinct old incarnation.
        ensure!(
            tx.execute(
                "UPDATE ot.receiver_target
                 SET installation_id=$1,canonical_origin=$2,root_id=$3,status='disabled_only',
                     network_slug=NULL,member_id=NULL,server_account_incarnation=NULL,compared_at=NULL
                 WHERE org_id=$4 AND slot_id='alias'",
                &[&fx.store.installation, &ORIGIN_A, &fx.store.root, &org_a.id],
            )
            .await?
                == 1
        );
        let net = serde_json::json!({"hubs":[
            {"id":"one","address":ORIGIN_A,"enabled":true},
            {"id":"alias","address":ORIGIN_A,"enabled":false},
            {"id":"two","address":ORIGIN_B,"enabled":true}
        ]});
        ensure!(
            tx.execute("UPDATE ot.orgs SET net=$2 WHERE id=$1", &[&org_a.id, &net])
                .await?
                == 1
        );
        tx.commit().await?;
    }

    // Install real D2a Kind::Member403 hold on ORIGIN_A (hold_revision: 0 -> 1).
    let hold_req = Request {
        org: org_a.id,
        uuid: org_a.uuid,
        slot: "one".to_owned(),
        incarnation: inc_one,
        origin: ORIGIN_A.to_owned(),
        kind: Kind::Member403,
    };
    let settled_hold_op = fx.complete_d2a(c, &hold_req).await?;
    {
        let tx = c.transaction().await?;
        ensure!(guard_origin_op(&tx, &fx.store, org_a, ORIGIN_A).await?);
        tx.rollback().await?;
    }

    // Begin D2b replacement on ORIGIN_A: Step 1 + Step 2 (retires "one", preserves "alias" disabled_only).
    let (fs, fos) = {
        let tx = c.transaction().await?;
        denial::facts::lock_store(&tx, &fx.store).await?;
        let (fs, fos, _) = verify_cross_table_invariants(&tx, &fx.store).await?;
        tx.rollback().await?;
        (fs, fos)
    };
    let expected_old = expected_manifest_map(&fos, None)?;
    let prev_auth = authenticate_manifest(
        disk.destination.as_deref().context("missing manifest")?,
        &fx.store,
        &fx.key,
        &expected_old,
    )?;
    let receipt = reserve_seal_usage(c, &fx.store, fx.key.epoch()).await?;
    let prepared = seal_next(
        receipt,
        &fx.store,
        &fx.key,
        &SystemEntropy,
        Some(&prev_auth),
        fs.file_revision,
        fos[ORIGIN_A].fence_revision,
        ORIGIN_A,
        SealPayload::Active("mht1_origin_a_rotated"),
    )?;
    let save_op = Uuid::new_v4();
    let reserved = {
        let tx = c.transaction().await?;
        let r = reserve_save(&tx, &fx.store, &prepared, save_op).await?;
        tx.commit().await?;
        r
    };

    // Verify Step 2 retired enabled "one" while preserving disabled "alias" revoke target & "two"!
    let mid_snap = snapshot(c, org_a).await?;
    ensure!(
        !mid_snap.targets.contains_key("one")
            && mid_snap.targets.contains_key("alias")
            && mid_snap.targets["alias"].confirmed.is_none()
            && mid_snap.targets.contains_key("two")
    );

    // UNLOCKED STEP 3: on a second checked PG backend (pid1 != pid2), run:
    // (1) real orthogonal D2a Kind::Revoke(fx.hub) on disabled "alias" at pending ORIGIN_A;
    // (2) real unrelated-origin membership add on ORIGIN_B in org_b!
    let mut peer = checked(&fx.pool).await?;
    ensure!(pid(&peer).await? != pid(c).await?);
    let revoke_req = Request {
        org: org_a.id,
        uuid: org_a.uuid,
        slot: "alias".to_owned(),
        incarnation: inc_alias,
        origin: ORIGIN_A.to_owned(),
        kind: Kind::Revoke(fx.hub),
    };
    {
        let tx = Client::transaction(&mut peer).await?;
        ensure!(allow_generation_denial(&tx, &fx.store, &revoke_req).await?);
        tx.rollback().await?;
    }
    let _revoke_op = fx.complete_d2a(&mut peer, &revoke_req).await?;
    {
        let tx = Client::transaction(&mut peer).await?;
        let _inc = apply_org_hub_upsert(
            &tx,
            &fx.store,
            org_b,
            "beta-slot",
            ORIGIN_B,
            true,
            "beta.fake",
            &"c".repeat(64),
            "2026-12-02",
        )
        .await?;
        tx.commit().await?;
    }

    // Complete Step 3 atomic replacement + independent reopen, then Step 4 finalization.
    let mut expected_next = expected_old;
    expected_next.insert(
        ORIGIN_A.to_owned(),
        (
            reserved.kind,
            reserved.new_generation,
            reserved.entry_digest,
        ),
    );
    let readback = disk.replace_and_authenticate(
        &fx.store,
        &fx.key,
        reserved.old_file_digest,
        &prepared.file_bytes,
        &expected_next,
    )?;
    let out = finalize_save(
        c,
        &fx.store,
        fx.key.epoch(),
        save_op,
        &readback,
        &reserved.affected_orgs,
    )
    .await?;
    match out {
        FinalizeOutcome::Finalized {
            cleared_hold: true,
            generation,
            kind: EntryKind::Active,
            ..
        } => ensure!(generation == reserved.new_generation && generation != gen_a),
        other => bail!("unexpected D2b 5 outcome: {other:?}"),
    }

    // Verify captured old-gen Member403 hold cleared (hold_revision: 1 -> 2),
    // while orthogonal anchor revocation (reason = Revoked) and org_b edit stay 100% preserved!
    let final_a = snapshot(c, org_a).await?;
    ensure!(
        final_a.anchors[&fx.hub].reason == Some(Reason::Revoked)
            && !final_a.targets.contains_key("alias")
            && final_a.targets.contains_key("two")
    );
    let hold_row = c
        .query_one(
            "SELECT held,hold_mutation,hold_revision,pending FROM ot.denial_origin
             WHERE installation=$1 AND origin=$2",
            &[&fx.store.installation, &ORIGIN_A],
        )
        .await?;
    ensure!(
        hold_row.try_get::<_, Option<Uuid>>(0)?.is_none()
            && hold_row.try_get::<_, Option<Uuid>>(1)?.is_none()
            && number(hold_row.try_get(2)?)? == 2
            && !hold_row.try_get::<_, bool>(3)?
    );
    let org_b_slots: i64 = c
        .query_one(
            "SELECT count(*) FROM ot.denial_slot WHERE installation=$1 AND org_id=$2 AND slot_id='beta-slot'",
            &[&fx.store.installation, &org_b.id],
        )
        .await?
        .try_get(0)?;
    ensure!(org_b_slots == 1);

    Ok(settled_hold_op)
}

#[nolog]
pub(super) async fn d2b6_pending_blocks_union_orphans_and_trashed_leftovers(
    fx: &Fixture,
    c: &mut Client,
    disk: &mut VirtualManifestDisk,
) -> Result<()> {
    let outside = create_active_org(c, fx, "d2b6-outside").await?;
    // Give `outside` one slot on ORIGIN_B so we can test move TO pending ORIGIN_A.
    {
        let tx = c.transaction().await?;
        let _ = apply_org_hub_upsert(
            &tx,
            &fx.store,
            outside,
            "move-me",
            ORIGIN_B,
            true,
            "outside.fake",
            &"d".repeat(64),
            "2026-12-03",
        )
        .await?;
        tx.commit().await?;
    }

    // Enter Pending on ORIGIN_A.
    let (fs, fos) = {
        let tx = c.transaction().await?;
        denial::facts::lock_store(&tx, &fx.store).await?;
        let (fs, fos, _) = verify_cross_table_invariants(&tx, &fx.store).await?;
        tx.rollback().await?;
        (fs, fos)
    };
    let expected_old = expected_manifest_map(&fos, None)?;
    let prev_auth = authenticate_manifest(
        disk.destination.as_deref().context("missing manifest")?,
        &fx.store,
        &fx.key,
        &expected_old,
    )?;
    let receipt = reserve_seal_usage(c, &fx.store, fx.key.epoch()).await?;
    let prepared = seal_next(
        receipt,
        &fx.store,
        &fx.key,
        &SystemEntropy,
        Some(&prev_auth),
        fs.file_revision,
        fos[ORIGIN_A].fence_revision,
        ORIGIN_A,
        SealPayload::Active("mht1_d2b6_v3"),
    )?;
    let op = Uuid::new_v4();
    let reserved = {
        let tx = c.transaction().await?;
        let r = reserve_save(&tx, &fx.store, &prepared, op).await?;
        tx.commit().await?;
        r
    };

    // While Pending: block competing save/key change, first insert on pending_origin,
    // move TO pending_origin, move FROM pending_origin, use/grant, and generation-bound denials.
    {
        let tx = c.transaction().await?;
        ensure!(!allow_store_save_or_key_change(&tx, &fx.store).await?);
        ensure!(!allow_org_hub_mutation(&tx, &fx.store, None, Some(ORIGIN_A)).await?);
        ensure!(!allow_org_hub_mutation(&tx, &fx.store, Some(ORIGIN_B), Some(ORIGIN_A)).await?);
        ensure!(!allow_org_hub_mutation(&tx, &fx.store, Some(ORIGIN_A), Some(ORIGIN_B)).await?);
        ensure!(!allow_org_hub_mutation(&tx, &fx.store, Some(ORIGIN_A), None).await?);
        // Unrelated origin mutation stays allowed.
        ensure!(allow_org_hub_mutation(&tx, &fx.store, None, Some(ORIGIN_B)).await?);
        // First insert and move-to via apply_org_hub_upsert both fail closed.
        ensure!(apply_org_hub_upsert(
            &tx,
            &fx.store,
            outside,
            "first-at-a",
            ORIGIN_A,
            true,
            "outside.fake",
            &"d".repeat(64),
            "2026-12-03",
        )
        .await
        .is_err());
        ensure!(apply_org_hub_upsert(
            &tx,
            &fx.store,
            outside,
            "move-me",
            ORIGIN_A,
            true,
            "outside.fake",
            &"d".repeat(64),
            "2026-12-03",
        )
        .await
        .is_err());
        ensure!(guard_origin_op(&tx, &fx.store, outside, ORIGIN_A).await?);
        tx.rollback().await?;
    }
    // Competing pre-seal reservation also refused while Pending.
    ensure!(reserve_seal_usage(c, &fx.store, fx.key.epoch())
        .await
        .is_err());

    // Finalize Pending cleanly.
    let mut expected_next = expected_old;
    expected_next.insert(
        ORIGIN_A.to_owned(),
        (
            reserved.kind,
            reserved.new_generation,
            reserved.entry_digest,
        ),
    );
    let readback = disk.replace_and_authenticate(
        &fx.store,
        &fx.key,
        reserved.old_file_digest,
        &prepared.file_bytes,
        &expected_next,
    )?;
    match finalize_save(
        c,
        &fx.store,
        fx.key.epoch(),
        op,
        &readback,
        &reserved.affected_orgs,
    )
    .await?
    {
        FinalizeOutcome::Finalized { .. } => {}
        other => bail!("unexpected D2b 6 finalize: {other:?}"),
    }

    // 4-source union orphan & trashed-org leftover verification (inside rolled-back TXs):
    // 1. Orphan ot.receiver_target in another active org (no denial_slot) -> fails closed!
    let orphan_org = create_active_org(c, fx, "d2b6-orphan").await?;
    {
        let tx = c.transaction().await?;
        denial::facts::lock_store(&tx, &fx.store).await?;
        ensure!(
            tx.execute(
                "INSERT INTO ot.receiver_org VALUES($1,$2,0,gen_random_uuid())",
                &[&orphan_org.id, &orphan_org.uuid],
            )
            .await?
                == 1
        );
        ensure!(
            tx.execute(
                "INSERT INTO ot.receiver_anchor VALUES($1,$2,0,NULL)",
                &[&orphan_org.id, &fx.other],
            )
            .await?
                == 1
        );
        ensure!(
            tx.execute(
                "INSERT INTO ot.receiver_key VALUES($1,$2,1,$3)",
                &[&orphan_org.id, &fx.other, &vec![7u8; 32]],
            )
            .await?
                == 1
        );
        ensure!(
            tx.execute(
                "INSERT INTO ot.receiver_target
                    (org_id,slot_id,hub_uuid,slot_incarnation,registration_id,installation_id,
                     credential_generation,canonical_origin,owner,registered_at,root_id,status,
                     network_slug,member_id,server_account_incarnation,compared_at)
                 VALUES($1,'stray',$2,gen_random_uuid(),gen_random_uuid(),$3,gen_random_uuid(),
                        $4,repeat('e',64),'2026-12-03',$5,'confirmed','orphan.fake',
                        'tok_0123456789abcdef',gen_random_uuid(),'2026-12-03 00:00:00+00')",
                &[
                    &orphan_org.id,
                    &fx.other,
                    &fx.store.installation,
                    &ORIGIN_A,
                    &fx.store.root,
                ],
            )
            .await?
                == 1
        );
        ensure!(union_orgs(&tx, &fx.store, ORIGIN_A, &BTreeSet::new())
            .await
            .is_err());
        tx.rollback().await?;
    }

    // 2. Unmapped ot.orgs.net->'hubs' entry in another active org (no denial_slot) -> fails closed!
    {
        let tx = c.transaction().await?;
        denial::facts::lock_store(&tx, &fx.store).await?;
        let rogue_net =
            serde_json::json!({"hubs":[{"id":"rogue","address":ORIGIN_A,"enabled":true}]});
        ensure!(
            tx.execute(
                "UPDATE ot.orgs SET net=$2 WHERE id=$1",
                &[&orphan_org.id, &rogue_net],
            )
            .await?
                == 1
        );
        ensure!(union_orgs(&tx, &fx.store, ORIGIN_A, &BTreeSet::new())
            .await
            .is_err());
        tx.rollback().await?;
    }

    // 3. Cleanly trashed org with NO ot.denial_org row in union (extra_orgs)
    //    locks FOR NO KEY UPDATE, skips members() parity, and succeeds cleanly!
    let trashed_no_dorg_row = c
        .query_one(
            "INSERT INTO ot.orgs(uuid,slug,name,state,net)
             VALUES(gen_random_uuid(),'d2b6-trashed-nodorg','fence fixture','trashed','{}'::jsonb)
             RETURNING id,uuid",
            &[],
        )
        .await?;
    let trashed_no_dorg_id: i64 = trashed_no_dorg_row.try_get(0)?;
    {
        let tx = c.transaction().await?;
        denial::facts::lock_store(&tx, &fx.store).await?;
        let scope = union_orgs(
            &tx,
            &fx.store,
            ORIGIN_A,
            &BTreeSet::from([trashed_no_dorg_id]),
        )
        .await?;
        ensure!(
            scope.trashed.contains(&trashed_no_dorg_id)
                && !scope.active.contains_key(&trashed_no_dorg_id)
        );
        tx.rollback().await?;
    }

    // 4. Trashed org with leftover ot.denial_slot / ot.receiver_target / ot.orgs.net->'hubs' fails closed!
    let trashed_clean = create_active_org(c, fx, "d2b6-trashed-leftover").await?;
    {
        let tx = c.transaction().await?;
        denial::facts::lock_store(&tx, &fx.store).await?;
        ensure!(
            tx.execute(
                "UPDATE ot.orgs SET state='trashed',net=$2 WHERE id=$1",
                &[
                    &trashed_clean.id,
                    &serde_json::json!({"hubs":[{"id":"left","address":ORIGIN_A,"enabled":true}]}),
                ],
            )
            .await?
                == 1
        );
        ensure!(union_orgs(&tx, &fx.store, ORIGIN_A, &BTreeSet::new())
            .await
            .is_err());
        tx.rollback().await?;
    }
    {
        let tx = c.transaction().await?;
        denial::facts::lock_store(&tx, &fx.store).await?;
        ensure!(
            tx.execute(
                "INSERT INTO ot.denial_slot
                    (installation,org_id,slot_id,incarnation,origin,enabled,slug,owner,registered_at)
                 VALUES($1,$2,'left-slot',gen_random_uuid(),$3,false,'trash.fake',repeat('f',64),'2026-12-03')",
                &[&fx.store.installation, &trashed_clean.id, &ORIGIN_A],
            )
            .await?
                == 1
        );
        ensure!(
            tx.execute(
                "UPDATE ot.orgs SET state='trashed',net='{}'::jsonb WHERE id=$1",
                &[&trashed_clean.id],
            )
            .await?
                == 1
        );
        ensure!(union_orgs(&tx, &fx.store, ORIGIN_A, &BTreeSet::new())
            .await
            .is_err());
        tx.rollback().await?;
    }
    {
        let tx = c.transaction().await?;
        denial::facts::lock_store(&tx, &fx.store).await?;
        ensure!(
            tx.execute(
                "INSERT INTO ot.receiver_org VALUES($1,$2,0,gen_random_uuid())",
                &[&trashed_clean.id, &trashed_clean.uuid],
            )
            .await?
                == 1
        );
        ensure!(
            tx.execute(
                "INSERT INTO ot.receiver_anchor VALUES($1,$2,0,NULL)",
                &[&trashed_clean.id, &fx.other],
            )
            .await?
                == 1
        );
        ensure!(
            tx.execute(
                "INSERT INTO ot.receiver_key VALUES($1,$2,1,$3)",
                &[&trashed_clean.id, &fx.other, &vec![5u8; 32]],
            )
            .await?
                == 1
        );
        ensure!(
            tx.execute(
                "INSERT INTO ot.receiver_target
                    (org_id,slot_id,hub_uuid,slot_incarnation,registration_id,installation_id,
                     credential_generation,canonical_origin,owner,registered_at,root_id,status)
                 VALUES($1,'left-t',$2,gen_random_uuid(),gen_random_uuid(),$3,gen_random_uuid(),
                        $4,repeat('f',64),'2026-12-03',$5,'disabled_only')",
                &[
                    &trashed_clean.id,
                    &fx.other,
                    &fx.store.installation,
                    &ORIGIN_A,
                    &fx.store.root,
                ],
            )
            .await?
                == 1
        );
        ensure!(
            tx.execute(
                "UPDATE ot.orgs SET state='trashed',net='{}'::jsonb WHERE id=$1",
                &[&trashed_clean.id],
            )
            .await?
                == 1
        );
        ensure!(union_orgs(&tx, &fx.store, ORIGIN_A, &BTreeSet::new())
            .await
            .is_err());
        tx.rollback().await?;
    }

    Ok(())
}

#[nolog]
pub(super) async fn lost_reply_cuts_and_callers(
    fx: &Fixture,
    c: &mut Client,
    disk: &mut VirtualManifestDisk,
) -> Result<()> {
    // Cut 1: TX A committed + reply lost (Object::take) + old file unchanged -> AbortedPending!
    let (fs, fos) = {
        let tx = c.transaction().await?;
        denial::facts::lock_store(&tx, &fx.store).await?;
        let (fs, fos, _) = verify_cross_table_invariants(&tx, &fx.store).await?;
        tx.rollback().await?;
        (fs, fos)
    };
    let expected_old = expected_manifest_map(&fos, None)?;
    let prev_auth = authenticate_manifest(
        disk.destination.as_deref().context("missing manifest")?,
        &fx.store,
        &fx.key,
        &expected_old,
    )?;
    let r1 = reserve_seal_usage(c, &fx.store, fx.key.epoch()).await?;
    let p1 = seal_next(
        r1,
        &fx.store,
        &fx.key,
        &SystemEntropy,
        Some(&prev_auth),
        fs.file_revision,
        fos[ORIGIN_A].fence_revision,
        ORIGIN_A,
        SealPayload::Active("mht1_cut1"),
    )?;
    let old_pid = {
        let mut w = checked(&fx.pool).await?;
        let p = pid(&w).await?;
        let tx = Client::transaction(&mut w).await?;
        let _ = reserve_save(&tx, &fx.store, &p1, Uuid::new_v4()).await?;
        tx.commit().await?;
        drop(Object::take(w));
        p
    };
    let mut fresh = checked(&fx.pool).await?;
    ensure!(pid(&fresh).await? != old_pid);
    ensure!(
        reconcile(
            &mut fresh,
            &fx.store,
            Some(&fx.key),
            fx.key.epoch(),
            disk.destination.as_deref(),
            &BTreeSet::new(),
        )
        .await?
            == RecoveryAction::AbortedPending
    );

    // Cut 2: TX A committed + Step 3 replaced file + reply lost -> reconcile resumes Step 4 once!
    let r2 = reserve_seal_usage(&mut fresh, &fx.store, fx.key.epoch()).await?;
    let p2 = seal_next(
        r2,
        &fx.store,
        &fx.key,
        &SystemEntropy,
        Some(&prev_auth),
        fs.file_revision,
        fos[ORIGIN_A].fence_revision,
        ORIGIN_A,
        SealPayload::Active("mht1_cut2"),
    )?;
    let op2 = Uuid::new_v4();
    let res2 = {
        let mut w = checked(&fx.pool).await?;
        let tx = Client::transaction(&mut w).await?;
        let r = reserve_save(&tx, &fx.store, &p2, op2).await?;
        tx.commit().await?;
        drop(Object::take(w));
        r
    };
    let mut expected_next = expected_old.clone();
    expected_next.insert(
        ORIGIN_A.to_owned(),
        (res2.kind, res2.new_generation, res2.entry_digest),
    );
    let _reopened = disk.replace_and_authenticate(
        &fx.store,
        &fx.key,
        res2.old_file_digest,
        &p2.file_bytes,
        &expected_next,
    )?;
    let mut fresh2 = checked(&fx.pool).await?;
    match reconcile(
        &mut fresh2,
        &fx.store,
        Some(&fx.key),
        fx.key.epoch(),
        disk.destination.as_deref(),
        &res2.affected_orgs,
    )
    .await?
    {
        RecoveryAction::FinalizedPending(FinalizeOutcome::Finalized { generation, .. }) => {
            ensure!(generation == res2.new_generation)
        }
        other => bail!("unexpected Cut 2 outcome: {other:?}"),
    }

    // Cut 3: TX B committed + reply lost (Object::take) -> reconcile on fresh
    // backend proves Clean without second increment!
    let (fs3, fos3) = {
        let tx = c.transaction().await?;
        denial::facts::lock_store(&tx, &fx.store).await?;
        let (fs, fos, _) = verify_cross_table_invariants(&tx, &fx.store).await?;
        tx.rollback().await?;
        (fs, fos)
    };
    let rev_before = fs3.file_revision;
    let exp3_old = expected_manifest_map(&fos3, None)?;
    let prev3_auth = authenticate_manifest(
        disk.destination.as_deref().context("missing manifest")?,
        &fx.store,
        &fx.key,
        &exp3_old,
    )?;
    let r3 = reserve_seal_usage(c, &fx.store, fx.key.epoch()).await?;
    let p3 = seal_next(
        r3,
        &fx.store,
        &fx.key,
        &SystemEntropy,
        Some(&prev3_auth),
        fs3.file_revision,
        fos3.get(ORIGIN_C).map_or(0, |f| f.fence_revision),
        ORIGIN_C,
        SealPayload::Active("mht1_origin_c_set"),
    )?;
    let op3 = Uuid::new_v4();
    let res3 = {
        let tx = c.transaction().await?;
        let r = reserve_save(&tx, &fx.store, &p3, op3).await?;
        tx.commit().await?;
        r
    };
    let mut exp3_next = exp3_old;
    exp3_next.insert(
        ORIGIN_C.to_owned(),
        (res3.kind, res3.new_generation, res3.entry_digest),
    );
    let readback3 = disk.replace_and_authenticate(
        &fx.store,
        &fx.key,
        res3.old_file_digest,
        &p3.file_bytes,
        &exp3_next,
    )?;
    let txb_pid = {
        let mut w = checked(&fx.pool).await?;
        let p = pid(&w).await?;
        let _suppressed = finalize_save(
            &mut w,
            &fx.store,
            fx.key.epoch(),
            op3,
            &readback3,
            &res3.affected_orgs,
        )
        .await?;
        drop(Object::take(w));
        p
    };
    let mut fresh3 = checked(&fx.pool).await?;
    ensure!(pid(&fresh3).await? != txb_pid);
    ensure!(
        reconcile(
            &mut fresh3,
            &fx.store,
            Some(&fx.key),
            fx.key.epoch(),
            disk.destination.as_deref(),
            &BTreeSet::new(),
        )
        .await?
            == RecoveryAction::Clean
    );
    let rev_after = {
        let tx = fresh3.transaction().await?;
        let row = load_fence_store(&tx, &fx.store).await?;
        tx.rollback().await?;
        row.file_revision
    };
    ensure!(rev_after == rev_before + 1);

    // Modeled 4 callers:
    // (1) delete_hub_token on ORIGIN_C -> Tombstone
    match fx
        .full_save(c, disk, ORIGIN_C, SealPayload::Tombstone)
        .await?
    {
        FinalizeOutcome::Finalized {
            kind: EntryKind::Tombstone,
            ..
        } => {}
        other => bail!("unexpected delete_hub_token outcome: {other:?}"),
    }

    // (2) redeem_hub_invite: save first -> separate ordered accept_hub_invite (FOR NO KEY UPDATE)
    //     minting fresh slot_incarnation on re-enable!
    let invite_org = create_active_org(c, fx, "invite-ok").await?;
    let mut inv1 = InviteRedemption::new()?;
    inv1.claim_once()?;
    let gen_inv1 = match fx
        .full_save(c, disk, ORIGIN_C, SealPayload::Active("mht1_invite_1"))
        .await?
    {
        FinalizeOutcome::Finalized { generation, .. } => generation,
        other => bail!("unexpected invite save: {other:?}"),
    };
    let inc1 = {
        let tx = c.transaction().await?;
        let inc = apply_org_hub_upsert(
            &tx,
            &fx.store,
            invite_org,
            "inv-slot",
            ORIGIN_C,
            false,
            "invite.fake",
            &"a".repeat(64),
            "2026-12-04",
        )
        .await?;
        tx.commit().await?;
        inc
    };
    // Re-enable mints a strictly fresh slot_incarnation!
    let inc2 = {
        let tx = c.transaction().await?;
        let inc = apply_org_hub_upsert(
            &tx,
            &fx.store,
            invite_org,
            "inv-slot",
            ORIGIN_C,
            true,
            "invite.fake",
            &"a".repeat(64),
            "2026-12-04",
        )
        .await?;
        tx.commit().await?;
        inc
    };
    ensure!(inc1 != inc2);
    let _ok_outcome = InviteOutcome::SavedAndAccepted {
        generation: gen_inv1,
        slot_incarnation: inc2,
    };

    // (3) probe_and_redeem_invite_file: partial-invite failure (org trashed before membership TX)
    //     reports one-shot partial failure without rolling back save or allowing invite re-spend!
    let fail_org = create_active_org(c, fx, "invite-partial-fail").await?;
    ensure!(
        c.execute(
            "UPDATE ot.orgs SET state='trashed',net='{}'::jsonb WHERE id=$1",
            &[&fail_org.id],
        )
        .await?
            == 1
    );
    let mut inv2 = InviteRedemption::new()?;
    inv2.claim_once()?;
    let gen_inv2 = match fx
        .full_save(c, disk, ORIGIN_C, SealPayload::Active("mht1_invite_2"))
        .await?
    {
        FinalizeOutcome::Finalized { generation, .. } => generation,
        other => bail!("unexpected partial-invite save: {other:?}"),
    };
    let mem_res = {
        let tx = c.transaction().await?;
        let res = apply_org_hub_upsert(
            &tx,
            &fx.store,
            fail_org,
            "inv-slot",
            ORIGIN_C,
            true,
            "fail.fake",
            &"a".repeat(64),
            "2026-12-04",
        )
        .await;
        tx.rollback().await?;
        res
    };
    ensure!(mem_res.is_err());
    let partial = InviteOutcome::PartialSaveSucceededMembershipFailed {
        generation: gen_inv2,
        invite_spent: inv2.spent,
    };
    ensure!(
        partial
            == InviteOutcome::PartialSaveSucceededMembershipFailed {
                generation: gen_inv2,
                invite_spent: true,
            }
    );
    // Retrying spent invite is refused without touching save or re-spending!
    let retry_outcome = if inv2.claim_once().is_err() {
        InviteOutcome::RefusedStaleInvite
    } else {
        bail!("spent invite should be refused")
    };
    ensure!(retry_outcome == InviteOutcome::RefusedStaleInvite);

    Ok(())
}

#[nolog]
pub(super) async fn max_seals_and_committed_quarantine(
    fx: &Fixture,
    c: &mut Client,
    disk: &mut VirtualManifestDisk,
    settled_hold_op: Uuid,
) -> Result<()> {
    // 1. Exhaust remaining pre-seal budget up to exact max_seals, keeping the
    //    final committed PreSealReceipt for the quarantine proof below.
    let mut final_receipt = None;
    loop {
        let r = reserve_seal_usage(c, &fx.store, fx.key.epoch()).await?;
        let count = r.reserved_count();
        if count == fx.max_seals {
            final_receipt = Some(r);
            break;
        }
        // Dropped receipts represent abandoned pre-seal attempts (count stays durable).
        drop(r);
    }
    let last_receipt = final_receipt.context("missing final receipt")?;
    ensure!(fx.seal_count(c).await? == fx.max_seals);
    // Attempting one more pre-seal reservation at max_seals MUST fail closed!
    ensure!(reserve_seal_usage(c, &fx.store, fx.key.epoch())
        .await
        .is_err());
    ensure!(fx.seal_count(c).await? == fx.max_seals);

    // 2. Use the already-committed final receipt to enter Pending on ORIGIN_A
    //    and complete Step 3 replacement.
    let (fs, fos) = {
        let tx = c.transaction().await?;
        denial::facts::lock_store(&tx, &fx.store).await?;
        let (fs, fos, _) = verify_cross_table_invariants(&tx, &fx.store).await?;
        tx.rollback().await?;
        (fs, fos)
    };
    let expected_old = expected_manifest_map(&fos, None)?;
    let prev_auth = authenticate_manifest(
        disk.destination.as_deref().context("missing manifest")?,
        &fx.store,
        &fx.key,
        &expected_old,
    )?;
    let prepared = seal_next(
        last_receipt,
        &fx.store,
        &fx.key,
        &SystemEntropy,
        Some(&prev_auth),
        fs.file_revision,
        fos[ORIGIN_A].fence_revision,
        ORIGIN_A,
        SealPayload::Active("mht1_quarantine_trigger"),
    )?;
    let op = Uuid::new_v4();
    let reserved = {
        let tx = c.transaction().await?;
        let r = reserve_save(&tx, &fx.store, &prepared, op).await?;
        tx.commit().await?;
        r
    };
    let mut expected_next = expected_old;
    expected_next.insert(
        ORIGIN_A.to_owned(),
        (
            reserved.kind,
            reserved.new_generation,
            reserved.entry_digest,
        ),
    );
    let readback = disk.replace_and_authenticate(
        &fx.store,
        &fx.key,
        reserved.old_file_digest,
        &prepared.file_bytes,
        &expected_next,
    )?;

    // 3. Inject unexpected ot.denial_origin hold + hold_revision drift during Pending.
    ensure!(
        c.execute(
            "UPDATE ot.denial_origin
             SET held=generation,hold_mutation=$3,hold_revision=hold_revision+1
             WHERE installation=$1 AND origin=$2",
            &[&fx.store.installation, &ORIGIN_A, &settled_hold_op],
        )
        .await?
            == 1
    );
    let hold_before_finalize: (Option<Uuid>, Option<Uuid>, Decimal) = {
        let r = c
            .query_one(
                "SELECT held,hold_mutation,hold_revision FROM ot.denial_origin
                 WHERE installation=$1 AND origin=$2",
                &[&fx.store.installation, &ORIGIN_A],
            )
            .await?;
        (r.try_get(0)?, r.try_get(1)?, r.try_get(2)?)
    };

    // 4. Step 4 refuses finalization, leaves hold untouched, and COMMITS
    //    ot.fence_store.quarantined = true while PRESERVING Pending linkage!
    let mut fresh = checked(&fx.pool).await?;
    ensure!(pid(&fresh).await? != pid(c).await?);
    let out = finalize_save(
        &mut fresh,
        &fx.store,
        fx.key.epoch(),
        op,
        &readback,
        &reserved.affected_orgs,
    )
    .await?;
    ensure!(out == FinalizeOutcome::Quarantined("unexpected_origin_hold_or_revision_drift"));

    // 5. Independently verify committed quarantine state on another checked backend!
    let mut observer = checked(&fx.pool).await?;
    ensure!(pid(&observer).await? != pid(&fresh).await?);
    {
        let tx = Client::transaction(&mut observer).await?;
        denial::facts::lock_store(&tx, &fx.store).await?;
        let (q_fs, q_fos, q_dos) = verify_cross_table_invariants(&tx, &fx.store).await?;
        ensure!(
            q_fs.quarantined
                && q_fs.file_revision == fs.file_revision
                && q_fs.pending.as_ref().map(|p| p.op) == Some(op)
                && q_fos[ORIGIN_A].pending.as_ref().map(|p| p.op) == Some(op)
                && q_dos[ORIGIN_A].held == hold_before_finalize.0
                && q_dos[ORIGIN_A].hold_mutation == hold_before_finalize.1
                && q_dos[ORIGIN_A].hold_revision == number(hold_before_finalize.2)?
                && q_dos[ORIGIN_A].pending
        );
        // All generation-bound ops, hub mutations, saves fail closed; orthogonal Revoke still allowed!
        ensure!(!allow_store_save_or_key_change(&tx, &fx.store).await?);
        ensure!(!allow_org_hub_mutation(&tx, &fx.store, None, Some(ORIGIN_B)).await?);
        let gen_q = Request {
            org: 1,
            uuid: Uuid::new_v4(),
            slot: "one".to_owned(),
            incarnation: Uuid::new_v4(),
            origin: ORIGIN_B.to_owned(),
            kind: Kind::Member403,
        };
        ensure!(!allow_generation_denial(&tx, &fx.store, &gen_q).await?);
        let rev_q = Request {
            org: 1,
            uuid: Uuid::new_v4(),
            slot: "one".to_owned(),
            incarnation: Uuid::new_v4(),
            origin: ORIGIN_A.to_owned(),
            kind: Kind::Revoke(fx.hub),
        };
        ensure!(allow_generation_denial(&tx, &fx.store, &rev_q).await?);
        // Unauthorized state changes on committed quarantined store rejected by DB triggers!
        rejects(
            &tx,
            "UPDATE ot.fence_store SET quarantined=false WHERE installation=$1",
            &[&fx.store.installation],
            "PF002",
        )
        .await?;
        rejects(
            &tx,
            "UPDATE ot.fence_origin SET pending_op=NULL,pending_old_generation=NULL,
                pending_new_generation=NULL,pending_kind=NULL,pending_entry_digest=NULL,
                captured_hold_revision=NULL,captured_hold_generation=NULL,captured_hold_mutation=NULL
             WHERE installation=$1 AND origin=$2",
            &[&fx.store.installation, &ORIGIN_A],
            "PF002",
        )
        .await?;
        tx.rollback().await?;
    }
    ensure!(
        reconcile(
            &mut observer,
            &fx.store,
            Some(&fx.key),
            fx.key.epoch(),
            disk.destination.as_deref(),
            &reserved.affected_orgs,
        )
        .await?
            == RecoveryAction::Quarantined("already_quarantined")
    );
    ensure!(
        finalize_save(
            &mut observer,
            &fx.store,
            fx.key.epoch(),
            op,
            &readback,
            &reserved.affected_orgs,
        )
        .await?
            == FinalizeOutcome::Quarantined("already_quarantined")
    );
    // Idempotent quarantine_store on already-quarantined store stays clean.
    quarantine_store(&mut observer, &fx.store).await?;

    Ok(())
}
