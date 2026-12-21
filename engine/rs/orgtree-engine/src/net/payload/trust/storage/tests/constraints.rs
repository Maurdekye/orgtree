use super::*;

#[nolog]
async fn check_numeric(tx: &Transaction<'_>, id: i64, hub: Uuid) -> Result<()> {
    // SQL literals deliberately go directly into unconstrained numeric.
    // In particular 1.4 and 1.0 must fail CHECK, not become 1 or hit a PK.
    for bad in [
        "-1",
        "1.4",
        "1.0",
        "18446744073709551616",
        "'NaN'",
        "'Infinity'",
        "'-Infinity'",
    ] {
        for statement in [
            format!("UPDATE ot.receiver_org SET org_revision={bad} WHERE org_id=$1"),
            format!("UPDATE ot.receiver_anchor SET anchor_revision={bad} WHERE org_id=$1"),
        ] {
            rejects(tx, &statement, &[&id], "23514").await?;
        }
        rejects(
            tx,
            &format!(
                "INSERT INTO ot.receiver_key VALUES($1,$2,{bad},decode(repeat('01',32),'hex'))"
            ),
            &[&id, &hub],
            "23514",
        )
        .await?;
    }
    rejects(
        tx,
        "INSERT INTO ot.receiver_key VALUES($1,$2,0,decode(repeat('01',32),'hex'))",
        &[&id, &hub],
        "23514",
    )
    .await?;
    for n in [31, 33] {
        rejects(
            tx,
            "INSERT INTO ot.receiver_key VALUES($1,$2,2,$3)",
            &[&id, &hub, &vec![0u8; n]],
            "23514",
        )
        .await?;
    }
    for sql in [
        "UPDATE ot.receiver_key SET public_key=decode(repeat('aa',32),'hex')",
        "DELETE FROM ot.receiver_key",
        "TRUNCATE ot.receiver_key",
    ] {
        rejects(tx, sql, &[], "P0001").await?;
    }
    ensure!(number(Decimal::new(10, 1)).is_err());
    ensure!(number(Decimal::new(-1, 0)).is_err());
    Ok(())
}

#[nolog]
async fn check_shape(tx: &Transaction<'_>, a: Org, b: Org, v: Uuid) -> Result<()> {
    // V exists only in A. A valid UUID in the wrong org must fail the FK.
    rejects(
        tx,
        "INSERT INTO ot.receiver_key VALUES($1,$2,2,decode(repeat('01',32),'hex'))",
        &[&b.id, &v],
        "23503",
    )
    .await?;
    rejects(
        tx,
        "UPDATE ot.receiver_target SET hub_uuid=$2 WHERE org_id=$1",
        &[&b.id, &v],
        "23503",
    )
    .await?;
    rejects(
        tx,
        "UPDATE ot.receiver_org SET org_uuid=$2 WHERE org_id=$1",
        &[&b.id, &a.uuid],
        "23505",
    )
    .await?;
    rejects(
        tx,
        "UPDATE ot.receiver_anchor SET reason='unknown' WHERE org_id=$1",
        &[&a.id],
        "23514",
    )
    .await?;
    for col in ["last_mutation_id", "org_uuid"] {
        rejects(
            tx,
            &format!("UPDATE ot.receiver_org SET {col}=$2 WHERE org_id=$1"),
            &[&a.id, &Uuid::nil()],
            "23514",
        )
        .await?;
    }
    for col in [
        "slot_incarnation",
        "registration_id",
        "installation_id",
        "credential_generation",
        "server_account_incarnation",
        "hub_uuid",
    ] {
        rejects(
            tx,
            &format!("UPDATE ot.receiver_target SET {col}=$2 WHERE org_id=$1"),
            &[&a.id, &Uuid::nil()],
            "23514",
        )
        .await?;
    }
    for expr in [
        "slot_id=' '",
        "owner=repeat('A',64)",
        "owner=repeat('0',63)",
        "registered_at=' '",
        "root_id=''",
        "canonical_origin='https://one.invalid/path'",
        "member_id=' '",
        "network_slug=''",
        "server_account_incarnation='95ab826a-1406-16a2-b5be-dfb138ae3d98'",
        "server_account_incarnation='95ab826a-1406-46a2-75be-dfb138ae3d98'",
        "compared_at='infinity'",
        "status='unknown'",
        "status='disabled_only'",
        "network_slug=NULL",
        "member_id=NULL",
        "server_account_incarnation=NULL",
        "compared_at=NULL",
    ] {
        rejects(
            tx,
            &format!("UPDATE ot.receiver_target SET {expr} WHERE org_id=$1 AND slot_id='h1'"),
            &[&a.id],
            "23514",
        )
        .await?;
    }
    tx.batch_execute("SAVEPOINT disabled").await?;
    ensure!(
        tx.execute(
            "UPDATE ot.receiver_target SET status='disabled_only',network_slug=NULL,member_id=NULL,
        server_account_incarnation=NULL,compared_at=NULL WHERE org_id=$1 AND slot_id='h1'",
            &[&a.id]
        )
        .await?
            == 1
    );
    for expr in [
        "network_slug='s'",
        "member_id='m'",
        "server_account_incarnation=gen_random_uuid()",
        "compared_at=now()",
        "status='confirmed'",
    ] {
        rejects(
            tx,
            &format!("UPDATE ot.receiver_target SET {expr} WHERE org_id=$1 AND slot_id='h1'"),
            &[&a.id],
            "23514",
        )
        .await?;
    }
    tx.batch_execute("ROLLBACK TO SAVEPOINT disabled; RELEASE SAVEPOINT disabled")
        .await?;
    Ok(())
}

#[nolog]
pub(super) async fn check(
    c: &mut Client,
    a: &Snapshot,
    b: &Snapshot,
    u: Uuid,
    v: Uuid,
) -> Result<()> {
    let org = a.org;
    let tx = c.transaction().await?;
    ensure!(org.id < b.org.id);
    ensure!(read_org_snapshot(&tx, org).await? == *a);
    ensure!(read_org_snapshot(&tx, b.org).await? == *b);
    check_numeric(&tx, org.id, u).await?;
    check_shape(&tx, org, b.org, v).await?;
    ensure!(read_org_snapshot(&tx, org).await? == *a && read_org_snapshot(&tx, b.org).await? == *b);
    tx.rollback().await?;

    // Corrupt yet individually encodable rows must stop projection itself.
    for sql in [
        "UPDATE ot.receiver_org SET org_uuid=gen_random_uuid() WHERE org_id=$1",
        "INSERT INTO ot.receiver_anchor VALUES($1,gen_random_uuid(),0,NULL)",
        "UPDATE ot.receiver_anchor SET reason='revoked' WHERE org_id=$1",
        "UPDATE ot.receiver_target SET canonical_origin='https://localhost' WHERE org_id=$1",
    ] {
        let tx = c.transaction().await?;
        ensure!(read_org_snapshot(&tx, org).await? == *a);
        ensure!(tx.execute(sql, &[&org.id]).await? > 0);
        ensure!(read_org_snapshot(&tx, org).await.is_err());
        tx.rollback().await?;
    }

    for global in [true, false] {
        let tx = c.transaction().await?;
        ensure!(read_org_snapshot(&tx, org).await? == *a);
        if global {
            ensure!(
                tx.execute(
                    "UPDATE ot.receiver_org SET org_revision=$2 WHERE org_id=$1",
                    &[&org.id, &exact(u64::MAX)?]
                )
                .await?
                    == 1
            );
        } else {
            let n = tx.execute(
                "UPDATE ot.receiver_anchor SET anchor_revision=$3 WHERE org_id=$1 AND hub_uuid=$2",
                &[&org.id,&u,&exact(u64::MAX)?],
            ).await?;
            ensure!(n == 1);
        }
        let full = read_org_snapshot(&tx, org).await?;
        if global {
            ensure!(full.head.context("missing head")?.revision == u64::MAX);
            ensure!(lock_current(&tx, org, &full).await.is_err());
        } else {
            ensure!(full.anchors[&u].revision == u64::MAX);
            ensure!(lock_current(&tx, org, &full)
                .await?
                .suspend_anchor(u, Suspension::Revoke("h1"))
                .await
                .is_err());
        }
        ensure!(read_org_snapshot(&tx, org).await? == full);
        tx.rollback().await?;
    }
    let tx = c
        .build_transaction()
        .isolation_level(tokio_postgres::IsolationLevel::RepeatableRead)
        .start()
        .await?;
    ensure!(read_org_snapshot(&tx, org).await.is_err());
    tx.rollback().await?;
    ensure!(snapshot(c, org).await? == *a && snapshot(c, b.org).await? == *b);
    Ok(())
}
