//! Single explicitly selected case. Never discover a DB via the environment.
//! Only the existing pipe-bootstrapped disposable world may supply clients.
use super::*;
use crate::net::receiver_fixture::{run_with_supervisor, GuardedWorld, SecretMode};
use deadpool_postgres::{Object, Pool};
use std::time::Duration;
use tokio::time::timeout;
use tokio_postgres::{types::ToSql, Client};

mod constraints;
mod lifecycle;
mod outcomes;
mod schema;

pub(super) const HUBS: [&str; 2] = [
    "95ab826a-1406-46a2-b5be-dfb138ae3d98",
    "2a7169e3-4577-4c22-b259-ce157f130718",
];
const LARGE: u64 = 9_007_199_254_740_993;

#[tokio::test]
#[ignore = "requires the one-shot receiver fixture supervisor, --case withdrawal_pg"]
#[nolog]
async fn withdrawal_pg() {
    run_with_supervisor(
        "withdrawal_pg",
        HUBS,
        SecretMode::Ephemeral,
        |mut gw| async move {
            let result = Box::pin(exercise(&mut gw)).await;
            (gw, result)
        },
    )
    .await
    .expect("guarded receiver storage fixture");
}

#[nolog]
pub(super) async fn checked(pool: &Pool) -> Result<Object> {
    Ok(timeout(Duration::from_secs(12), pool.get()).await??)
}

#[nolog]
pub(super) async fn pid(c: &Client) -> Result<i32> {
    Ok(c.query_one("SELECT pg_backend_pid()", &[])
        .await?
        .try_get(0)?)
}

#[nolog]
pub(super) async fn snapshot(c: &mut Client, org: Org) -> Result<Snapshot> {
    let tx = c.transaction().await?;
    let s = read_org_snapshot(&tx, org).await?;
    tx.rollback().await?;
    Ok(s)
}

// One synthetic row per table. Compare every field, including unsent debt.
// Trust integers never pass through this independent custody projection.
#[nolog]
pub(super) async fn custody(c: &Client) -> Result<Vec<String>> {
    let mut rows = Vec::new();
    for table in [
        "net_received",
        "net_received_holders",
        "net_receive_conflicts",
        "net_received_legacy",
    ] {
        let sql = format!("SELECT row_to_json(r)::text FROM ot.{table} r");
        rows.push(c.query_one(&sql, &[]).await?.try_get(0)?);
    }
    let unpaid = c
        .query_one(
            "SELECT delivered_at IS NOT NULL AND NOT delivered_sent
                AND read_at IS NOT NULL AND NOT read_sent AND NOT cancelled
           FROM ot.net_received_holders",
            &[],
        )
        .await?;
    ensure!(unpaid.try_get::<_, bool>(0)?);
    Ok(rows)
}

#[nolog]
pub(super) async fn prepare(
    observer: &mut Client,
    id: i64,
    hub: Uuid,
) -> Result<(Org, Org, Vec<String>)> {
    let tx = observer.transaction().await?;
    let org = Org {
        id,
        uuid: tx
            .query_one(
                "SELECT uuid FROM ot.orgs WHERE id=$1 FOR NO KEY UPDATE",
                &[&id],
            )
            .await?
            .try_get(0)?,
    };
    let row = tx
        .query_one(
            "INSERT INTO ot.orgs(uuid,slug,name)
         VALUES(gen_random_uuid(),'second','Second') RETURNING id,uuid",
            &[],
        )
        .await?;
    let other = Org {
        id: row.try_get(0)?,
        uuid: row.try_get(1)?,
    };
    let received = tx
        .execute(
            "INSERT INTO ot.net_received(org_id,net_id,anchor,sender,recipient,from_owner,
                                     to_owner,digest,published_at,read_at)
         VALUES($1,'n','h1','sender.fake','acme.fake',repeat('a',64),
                repeat('b',64),repeat('c',64),now(),now())",
            &[&id],
        )
        .await?;
    let holders = tx
        .execute(
            "INSERT INTO ot.net_received_holders(org_id,net_id,hub,address,instance,
                                             accepted_at,delivered_at,read_at)
         VALUES($1,'n','h1','https://one.invalid',$2,now(),now(),now())",
            &[&id, &hub],
        )
        .await?;
    ensure!(received == 1 && holders == 1);
    ensure!(
        tx.execute(
            "INSERT INTO ot.net_receive_conflicts(org_id,net_id,hub) VALUES($1,'n','h2')",
            &[&id]
        )
        .await?
            == 1
    );
    ensure!(
        tx.execute(
            "INSERT INTO ot.net_received_legacy(org_id,net_id,anchor) VALUES($1,'prior','h1')",
            &[&id]
        )
        .await?
            == 1
    );
    tx.commit().await?;
    let before = custody(observer).await?;
    let tx = observer.transaction().await?;
    tx.batch_execute(schema::CANDIDATE).await?;
    tx.rollback().await?;
    let absent = observer.query_one(
        "SELECT to_regclass('ot.receiver_org') IS NULL AND to_regclass('ot.receiver_anchor') IS NULL
            AND to_regclass('ot.receiver_key') IS NULL AND to_regclass('ot.receiver_target') IS NULL
            AND to_regprocedure('ot.reject_receiver_key_change()') IS NULL",
        &[],
    ).await?;
    ensure!(absent.try_get::<_, bool>(0)?);
    ensure!(custody(observer).await? == before);
    let tx = observer.transaction().await?;
    tx.batch_execute(schema::CANDIDATE).await?;
    tx.commit().await?;
    Ok((org, other, before))
}

// Test data only. Caller holds the owner and has checked its preimage.
#[nolog]
async fn insert_target(tx: &Transaction<'_>, org: Org, slot: &str, hub: Uuid) -> Result<()> {
    let n = tx.execute("INSERT INTO ot.receiver_target
        (org_id,slot_id,hub_uuid,slot_incarnation,registration_id,installation_id,credential_generation,
         canonical_origin,owner,registered_at,root_id,status,network_slug,member_id,server_account_incarnation,compared_at)
        VALUES($1,$2,$3,gen_random_uuid(),gen_random_uuid(),gen_random_uuid(),gen_random_uuid(),
         'https://one.invalid',repeat('b',64),'2026-12-01','root-1','confirmed','acme.fake','member-1',gen_random_uuid(),
         '2026-12-01 00:00:00.123456+00')",
        &[&org.id, &slot, &hub],
    ).await?;
    ensure!(n == 1);
    Ok(())
}

#[nolog]
pub(super) async fn seed(
    c: &mut Client,
    org: Org,
    entries: &[(Uuid, &[&str])],
) -> Result<Snapshot> {
    let tx = c.transaction().await?;
    let empty = read_org_snapshot(&tx, org).await?;
    ensure!(!empty.trashed && empty.anchors.is_empty() && empty.targets.is_empty());
    if let Some(h) = empty.head {
        ensure!(h.revision == 1);
        let n = tx
            .execute(
                "UPDATE ot.receiver_org SET org_revision=$2,last_mutation_id=gen_random_uuid()
              WHERE org_id=$1",
                &[&org.id, &exact(LARGE)?],
            )
            .await?;
        ensure!(n == 1);
    } else {
        ensure!(
            tx.execute(
                "INSERT INTO ot.receiver_org VALUES($1,$2,$3,gen_random_uuid())",
                &[&org.id, &org.uuid, &exact(0)?]
            )
            .await?
                == 1
        );
    }
    for &(hub, slots) in entries {
        ensure!(
            tx.execute(
                "INSERT INTO ot.receiver_anchor VALUES($1,$2,$3,NULL)",
                &[&org.id, &hub, &exact(0)?]
            )
            .await?
                == 1
        );
        for (v, byte) in [(1, 11u8), (LARGE, 22), (u64::MAX, 33)] {
            ensure!(
                tx.execute(
                    "INSERT INTO ot.receiver_key VALUES($1,$2,$3,$4)",
                    &[&org.id, &hub, &exact(v)?, &vec![byte; 32]]
                )
                .await?
                    == 1
            );
        }
        for slot in slots {
            insert_target(&tx, org, slot, hub).await?;
        }
    }
    let s = read_org_snapshot(&tx, org).await?;
    ensure!(s
        .head
        .is_some_and(|h| h.revision == if empty.head.is_some() { LARGE } else { 0 }));
    ensure!(s.anchors.len() == entries.len());
    ensure!(s.targets.len() == entries.iter().map(|(_, slots)| slots.len()).sum::<usize>());
    for &(hub, slots) in entries {
        ensure!(slots.iter().all(|slot| s.targets[*slot].hub == hub));
    }
    for a in s.anchors.values() {
        ensure!(
            a.revision == 0
                && a.reason.is_none()
                && a.keys
                    == BTreeMap::from([(1, [11; 32]), (LARGE, [22; 32]), (u64::MAX, [33; 32])])
        );
    }
    ensure!(s.targets.values().all(|t| t
        .confirmed
        .as_ref()
        .is_some_and(|c| c.compared_at.timestamp_subsec_micros() == 123456)));
    tx.commit().await?;
    ensure!(snapshot(c, org).await? == s);
    Ok(s)
}

// A known SQLSTATE is required. A timeout or a bad statement cannot count
// as evidence for a projection constraint or a lock conflict.
#[nolog]
pub(super) async fn rejects(
    tx: &Transaction<'_>,
    sql: &str,
    params: &[&(dyn ToSql + Sync)],
    expected: &str,
) -> Result<()> {
    tx.batch_execute("SAVEPOINT negative").await?;
    let result = tx.query(sql, params).await;
    tx.batch_execute("ROLLBACK TO SAVEPOINT negative; RELEASE SAVEPOINT negative")
        .await?;
    let err = result.err().context("unexpected SQL acceptance")?;
    ensure!(
        err.code().map(|code| code.code()) == Some(expected),
        "wrong rejection for {sql}: {err}"
    );
    Ok(())
}

#[nolog]
async fn exercise(gw: &mut GuardedWorld) -> Result<()> {
    gw.witness().await?;
    let id = gw.w().org;
    let (u, v) = (Uuid::parse_str(HUBS[0])?, Uuid::parse_str(HUBS[1])?);
    let (a, b, debt) = prepare(&mut gw.w_mut().c, id, u).await?;
    gw.witness().await?;
    let pool = gw.w().engine.db.clone();
    let mut left = checked(&pool).await?;
    let mut right = checked(&pool).await?;
    let (p, q, r) = (pid(&left).await?, pid(&right).await?, pid(&gw.w().c).await?);
    ensure!(p != q && p != r && q != r);
    lifecycle::first_insert(&mut left, &mut right, a, u).await?;
    let a0 = seed(&mut left, a, &[(u, &["h1", "alias"]), (v, &["h2"])]).await?;
    let b0 = seed(&mut right, b, &[(u, &["h1"])]).await?;
    constraints::check(&mut left, &a0, &b0, u, v).await?;
    lifecycle::mismatches(&mut left, &a0, u, v).await?;
    lifecycle::edges(&mut left, &a0, u, v).await?;
    ensure!(snapshot(&mut right, a).await? == a0 && snapshot(&mut right, b).await? == b0);
    ensure!(custody(&gw.w().c).await? == debt);
    outcomes::check(&pool, left, &mut right, &a0, u, v).await?;
    ensure!(snapshot(&mut right, b).await? == b0);
    ensure!(custody(&gw.w().c).await? == debt);
    drop(right);
    gw.witness().await
}
