//! New ignored case only. Reuses the pipe guard, client witnesses, D1
//! candidate and custody controls. No environment connection or live schema.
use super::super::tests::{checked, custody, pid, prepare, rejects, seed, snapshot, HUBS};
use super::journal::{blocked, outstanding, reserve, resume};
use super::*;
use crate::net::receiver_fixture::{run_with_supervisor, GuardedWorld, SecretMode};
use deadpool_postgres::{Object, Pool};
use tokio_postgres::Client;

mod proofs;
mod schema;

#[nolog]
pub(in super::super) fn ddl() -> &'static str {
    schema::DDL
}

#[nolog]
pub(in super::super) async fn authorize(
    c: &mut Client,
    store: &Store,
    q: &Request,
) -> Result<(Uuid, Authorized)> {
    let tx = c.transaction().await?;
    lock_store(&tx, store).await?;
    let image = capture(&tx, store, q).await?;
    let op = Uuid::new_v4();
    let plan = Plan::derive(store, op, q, &image)?;
    let before = image.bytes()?;
    tx.rollback().await?;
    Ok((op, Authorized { plan, before }))
}

#[tokio::test]
#[ignore = "requires a separate allowlisted --case denial_pg in the one-shot receiver supervisor"]
#[nolog]
async fn denial_pg() {
    run_with_supervisor(
        "denial_pg",
        HUBS,
        SecretMode::Ephemeral,
        |mut gw| async move {
            let result = Box::pin(exercise(&mut gw)).await;
            (gw, result)
        },
    )
    .await
    .expect("guarded denial fixture");
}

struct Fixture {
    pool: Pool,
    store: Store,
    hub: Uuid,
    other: Uuid,
}

#[nolog]
impl Fixture {
    async fn setup(&self, c: &mut Client) -> Result<()> {
        let tx = c.transaction().await?;
        tx.batch_execute(schema::DDL).await?;
        tx.rollback().await?;
        ensure!(c
            .query_one(
                "SELECT to_regclass('ot.denial_intent') IS NULL
            AND to_regclass('ot.denial_slot') IS NULL AND to_regclass('ot.denial_receipt') IS NULL",
                &[]
            )
            .await?
            .try_get::<_, bool>(0)?);
        let tx = c.transaction().await?;
        tx.batch_execute(schema::DDL).await?;
        ensure!(
            tx.execute(
                "INSERT INTO ot.denial_store(installation,root_id,hosted) VALUES($1,$2,$3)",
                &[
                    &self.store.installation,
                    &self.store.root,
                    &self.store.hosted
                ]
            )
            .await?
                == 1
        );
        tx.commit().await?;
        Ok(())
    }

    // Populate synthetic settings only on newly created fixture orgs.
    // Each pair of empty orgs shares a generation without any D1 head.
    async fn org(&self, c: &mut Client, name: &str, full: bool) -> Result<Org> {
        let r = c
            .query_one(
                "INSERT INTO ot.orgs(uuid,slug,name)
            VALUES(gen_random_uuid(),$1,'denial fixture') RETURNING id,uuid",
                &[&name],
            )
            .await?;
        let org = Org {
            id: r.try_get(0)?,
            uuid: r.try_get(1)?,
        };
        if full {
            seed(
                c,
                org,
                &[(self.hub, &["one", "alias"]), (self.other, &["two"])],
            )
            .await?;
        }
        let tx = c.transaction().await?;
        let id = self.store.installation;
        lock_store(&tx, &self.store).await?;
        ensure!(
            tx.execute(
                "INSERT INTO ot.denial_org(installation,org_id,org_uuid) VALUES($1,$2,$3)",
                &[&id, &org.id, &org.uuid]
            )
            .await?
                == 1
        );
        let mut hubs = Vec::new();
        let slots: &[&str] = if full {
            &["one", "alias", "two"]
        } else {
            &["one", "shared"]
        };
        for &slot in slots {
            let origin = if slot == "shared" {
                "https://shared.invalid".to_owned()
            } else {
                format!("https://{name}-{slot}.invalid")
            };
            let enabled = slot != "alias";
            hubs.push(serde_json::json!({"id":slot,"address":origin,"enabled":enabled}));
            let f = tx
                .query_one(
                    "INSERT INTO ot.denial_origin AS cur(installation,origin,generation,set_revision,member_count)
                VALUES($1,$2,gen_random_uuid(),1,1) ON CONFLICT(installation,origin)
                DO UPDATE SET set_revision=cur.set_revision+1,member_count=cur.member_count+1
                WHERE cur.busy IS NULL RETURNING generation",
                    &[&id, &origin],
                )
                .await?;
            let generation: Uuid = f.try_get(0)?;
            let incarnation = Uuid::new_v4();
            ensure!(
                tx.execute(
                    "INSERT INTO ot.denial_slot
                (installation,org_id,slot_id,incarnation,origin,enabled,slug,owner,registered_at)
                VALUES($1,$2,$3,$4,$5,$6,'acme.fake',repeat('b',64),'2026-12-01')",
                    &[&id, &org.id, &slot, &incarnation, &origin, &enabled]
                )
                .await?
                    == 1
            );
            if full {
                if enabled {
                    ensure!(tx.execute("UPDATE ot.receiver_target SET installation_id=$1,canonical_origin=$2,
                        slot_incarnation=$3,credential_generation=$4,member_id='tok_0123456789abcdef'
                        WHERE org_id=$5 AND slot_id=$6",&[&id,&origin,&incarnation,&generation,&org.id,&slot]).await?==1);
                    ensure!(tx.execute("UPDATE ot.denial_slot s SET registration=t.registration_id,hub=t.hub_uuid,
                        member_id=t.member_id,account=t.server_account_incarnation,generation=t.credential_generation
                        FROM ot.receiver_target t WHERE s.org_id=$1 AND s.slot_id=$2 AND s.org_id=t.org_id AND s.slot_id=t.slot_id",
                        &[&org.id,&slot]).await?==1);
                } else {
                    ensure!(tx.execute("UPDATE ot.receiver_target SET installation_id=$1,canonical_origin=$2,
                        status='disabled_only',network_slug=NULL,member_id=NULL,server_account_incarnation=NULL,compared_at=NULL
                        WHERE org_id=$3 AND slot_id=$4",&[&id,&origin,&org.id,&slot]).await?==1);
                }
            }
        }
        let net = serde_json::json!({"hubs":hubs});
        ensure!(
            tx.execute("UPDATE ot.orgs SET net=$2 WHERE id=$1", &[&org.id, &net])
                .await?
                == 1
        );
        tx.commit().await?;
        Ok(org)
    }

    async fn request(&self, c: &Client, o: Org, name: &str, kind: Kind) -> Result<Request> {
        let row = c
            .query_one(
                "SELECT incarnation,origin FROM ot.denial_slot
            WHERE installation=$1 AND org_id=$2 AND slot_id=$3",
                &[&self.store.installation, &o.id, &name],
            )
            .await?;
        Ok(Request {
            org: o.id,
            uuid: o.uuid,
            slot: name.into(),
            incarnation: row.try_get(0)?,
            origin: row.try_get(1)?,
            kind,
        })
    }

    // Synthetic authority supplied at this boundary only. No live ticket,
    // session, token, issuer or transport can reach reserve through this case.
    async fn proof(&self, c: &mut Client, q: &Request) -> Result<Authorized> {
        let tx = c.transaction().await?;
        lock_store(&tx, &self.store).await?;
        let image = capture(&tx, &self.store, q).await?;
        let plan = Plan::derive(&self.store, Uuid::new_v4(), q, &image)?;
        let before = image.bytes()?;
        tx.rollback().await?;
        Ok(Authorized { plan, before })
    }

    async fn progress(&self, c: &mut Client, op: Uuid) -> Result<Option<String>> {
        let tx = c.transaction().await?;
        let pending = outstanding(&tx, &self.store).await?;
        let row = tx
            .query_opt(
                "SELECT phase FROM ot.denial_intent WHERE installation=$1 AND operation=$2",
                &[&self.store.installation, &op],
            )
            .await?;
        let phase: Option<String> = row.map(|r| r.try_get(0)).transpose()?;
        ensure!(pending.contains(&op) == matches!(phase.as_deref(), Some("pending" | "applied")));
        tx.rollback().await?;
        Ok(phase)
    }

    // Commit or abort, suppress any result and detach the backend. Later
    // callers discover the durable phase by key, never from the old object.
    async fn lost(&self, op: Uuid, proof: Option<&Authorized>, commit: bool) -> Result<i32> {
        let mut worker = checked(&self.pool).await?;
        let old = pid(&worker).await?;
        let tx = Client::transaction(&mut worker).await?;
        if let Some(a) = proof {
            ensure!(a.plan.operation == op);
            reserve(&tx, a).await?;
        } else {
            resume(&tx, &self.store, op).await?;
        }
        if commit {
            tx.commit().await?;
        } else {
            tx.rollback().await?;
        }
        drop(Object::take(worker));
        Ok(old)
    }

    async fn evidence(&self, c: &mut Client, op: Uuid) -> Result<Plan> {
        let tx = c.transaction().await?;
        let (step, plan) = resume(&tx, &self.store, op).await?;
        ensure!(step == Stage::Settled);
        tx.rollback().await?;
        Ok(plan)
    }

    async fn gated(&self, c: &mut Client, org: Org, address: &str) -> Result<bool> {
        let tx = c.transaction().await?;
        let closed = blocked(&tx, &self.store, org, address).await?;
        tx.rollback().await?;
        Ok(closed)
    }
}

#[nolog]
async fn exercise(gw: &mut GuardedWorld) -> Result<()> {
    gw.witness().await?;
    let id = gw.w().org;
    let fx = Fixture {
        pool: gw.w().engine.db.clone(),
        store: Store {
            installation: Uuid::new_v4(),
            root: "root-1".to_owned(),
            hosted: Some("https://hosted.invalid".to_owned()),
        },
        hub: Uuid::parse_str(HUBS[0])?,
        other: Uuid::parse_str(HUBS[1])?,
    };
    let (_, _, debt) = prepare(&mut gw.w_mut().c, id, fx.hub).await?;
    let mut c = checked(&fx.pool).await?;
    ensure!(pid(&c).await? != pid(&gw.w().c).await?);
    fx.setup(&mut c).await?;
    gw.witness().await?;
    proofs::applied_blocks(&fx, &mut c).await?;
    ensure!(custody(&gw.w().c).await? == debt);
    proofs::restart(&fx, &mut c).await?;
    ensure!(custody(&gw.w().c).await? == debt);
    proofs::histories(&fx, &mut c).await?;
    ensure!(custody(&gw.w().c).await? == debt);
    proofs::no_heads(&fx, &mut c).await?;
    ensure!(custody(&gw.w().c).await? == debt);
    let tx = Client::transaction(&mut c).await?;
    ensure!(outstanding(&tx, &fx.store).await?.is_empty());
    tx.rollback().await?;
    drop(c);
    gw.witness().await
}
