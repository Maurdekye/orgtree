//! D1. Private, uncalled storage facts and withdrawals, never authority.
//! All mutations borrow the caller's READ COMMITTED transaction. The caller
//! must roll back the entire transaction on any error or cancellation. No
//! transport, file I/O or credential work belongs inside this boundary.
use anyhow::{bail, ensure, Context, Result};
use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use std::collections::BTreeMap;
use tokio_postgres::{Row, Transaction};
use uuid::Uuid;

mod denial;
mod fence;

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, PartialEq, Eq)]
struct Org {
    id: i64,
    uuid: Uuid,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Head {
    revision: u64,
    mutation: Uuid,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Reason {
    Continuity,
    Revoked,
}

#[derive(Clone, PartialEq, Eq)]
struct Anchor {
    revision: u64,
    reason: Option<Reason>,
    // Nonempty. The greatest retained version is the high-water mark.
    keys: BTreeMap<u64, [u8; 32]>,
}

#[derive(Clone, PartialEq, Eq)]
struct Confirmation {
    network_slug: String,
    member_id: String,
    server_account_incarnation: Uuid,
    compared_at: DateTime<Utc>,
}

#[derive(Clone, PartialEq, Eq)]
struct Target {
    // Org and slot are the enclosing snapshot and map key.
    hub: Uuid,
    slot_incarnation: Uuid,
    registration_id: Uuid,
    installation_id: Uuid,
    credential_generation: Uuid,
    canonical_origin: String,
    owner: String,
    registered_at: String,
    root_id: String,
    // None preserves only the recorded subject for offline revoke.
    confirmed: Option<Confirmation>,
}

#[derive(Clone, PartialEq, Eq)]
struct Snapshot {
    org: Org,
    trashed: bool,
    head: Option<Head>,
    anchors: BTreeMap<Uuid, Anchor>,
    targets: BTreeMap<String, Target>,
}

#[nolog]
fn number(n: Decimal) -> Result<u64> {
    ensure!(n.scale() == 0, "fractional receiver integer");
    let value = u64::try_from(n.mantissa())?;
    ensure!(Decimal::from(value) == n, "inexact receiver integer");
    Ok(value)
}

#[nolog]
fn exact(value: u64) -> Result<Decimal> {
    let n = Decimal::from(value);
    ensure!(number(n)? == value, "receiver integer overflow");
    Ok(n)
}

#[nolog]
fn non_nil(id: Uuid) -> Result<Uuid> {
    ensure!(!id.is_nil(), "nil receiver identity");
    Ok(id)
}

#[nolog]
fn text(value: String) -> Result<String> {
    ensure!(!value.trim().is_empty(), "blank receiver field");
    Ok(value)
}

#[nolog]
fn target(row: Row) -> Result<(String, Target)> {
    let canonical_origin: String = row.try_get("canonical_origin")?;
    super::operator::external(&canonical_origin).context("invalid receiver origin")?;
    let owner: String = row.try_get("owner")?;
    ensure!(
        owner.len() == 64
            && owner
                .bytes()
                .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')),
        "invalid receiver owner"
    );
    let status: &str = row.try_get("status")?;
    let account: Option<Uuid> = row.try_get("server_account_incarnation")?;
    let slug: Option<String> = row.try_get("network_slug")?;
    let member: Option<String> = row.try_get("member_id")?;
    let compared: Option<DateTime<Utc>> = row.try_get("compared_at")?;
    let confirmed = match (status, slug, member, account, compared) {
        ("disabled_only", None, None, None, None) => None,
        ("confirmed", Some(s), Some(m), Some(id), Some(at)) => {
            ensure!(
                id.as_bytes()[6] >> 4 == 4 && id.as_bytes()[8] >> 6 == 2,
                "invalid account incarnation"
            );
            Some(Confirmation {
                network_slug: text(s)?,
                member_id: text(m)?,
                server_account_incarnation: id,
                compared_at: at,
            })
        }
        _ => bail!("inconsistent receiver status"),
    };
    Ok((
        text(row.try_get("slot_id")?)?,
        Target {
            hub: non_nil(row.try_get("hub_uuid")?)?,
            slot_incarnation: non_nil(row.try_get("slot_incarnation")?)?,
            registration_id: non_nil(row.try_get("registration_id")?)?,
            installation_id: non_nil(row.try_get("installation_id")?)?,
            credential_generation: non_nil(row.try_get("credential_generation")?)?,
            canonical_origin,
            owner,
            registered_at: text(row.try_get("registered_at")?)?,
            root_id: text(row.try_get("root_id")?)?,
            confirmed,
        },
    ))
}

// Serialize even absent receiver_org rows on the real owner. Each query then
// sees a fresh committed view. All writers must take this parent lock first.
#[nolog]
async fn read_org_snapshot(tx: &Transaction<'_>, org: Org) -> Result<Snapshot> {
    ensure!(org.id > 0 && !org.uuid.is_nil(), "invalid org identity");
    let parent = tx
        .query_one(
            "SELECT uuid, state, current_setting('transaction_isolation')
           FROM ot.orgs WHERE id=$1 FOR NO KEY UPDATE",
            &[&org.id],
        )
        .await?;
    ensure!(
        parent.try_get::<_, Uuid>(0)? == org.uuid
            && parent.try_get::<_, &str>(2)? == "read committed",
        "stale org or wrong isolation"
    );
    let trashed = match parent.try_get::<_, &str>(1)? {
        "active" => false,
        "trashed" => true,
        _ => bail!("unknown org state"),
    };
    let row = tx
        .query_opt(
            "SELECT org_uuid, org_revision, last_mutation_id
           FROM ot.receiver_org WHERE org_id=$1 FOR NO KEY UPDATE",
            &[&org.id],
        )
        .await?;
    let head = if let Some(row) = row {
        ensure!(
            row.try_get::<_, Uuid>(0)? == org.uuid,
            "receiver org mismatch"
        );
        Some(Head {
            revision: number(row.try_get(1)?)?,
            mutation: non_nil(row.try_get(2)?)?,
        })
    } else {
        None
    };
    let mut anchors = BTreeMap::new();
    let rows = tx
        .query(
            "SELECT hub_uuid, anchor_revision, reason
           FROM ot.receiver_anchor WHERE org_id=$1 ORDER BY hub_uuid FOR NO KEY UPDATE",
            &[&org.id],
        )
        .await?;
    for row in rows {
        let hub = non_nil(row.try_get(0)?)?;
        let reason = match row.try_get::<_, Option<&str>>(2)? {
            None => None,
            Some("continuity") => Some(Reason::Continuity),
            Some("revoked") => Some(Reason::Revoked),
            _ => bail!("unknown receiver suspension"),
        };
        let a = Anchor {
            revision: number(row.try_get(1)?)?,
            reason,
            keys: BTreeMap::new(),
        };
        ensure!(
            head.is_some() && anchors.insert(hub, a).is_none(),
            "inconsistent receiver anchor"
        );
    }
    let mut targets = BTreeMap::new();
    let rows = tx
        .query(
            "SELECT slot_id, hub_uuid, slot_incarnation, registration_id, installation_id,
                credential_generation, canonical_origin, owner, registered_at, root_id,
                status, network_slug, member_id, server_account_incarnation, compared_at
           FROM ot.receiver_target WHERE org_id=$1 ORDER BY slot_id FOR NO KEY UPDATE",
            &[&org.id],
        )
        .await?;
    for row in rows {
        let (slot, t) = target(row)?;
        ensure!(
            anchors.get(&t.hub).is_some_and(|a| a.reason.is_none()),
            "target lacks an active anchor"
        );
        ensure!(targets.insert(slot, t).is_none(), "duplicate receiver slot");
    }
    let rows = tx
        .query(
            "SELECT hub_uuid, key_version, public_key
           FROM ot.receiver_key WHERE org_id=$1 ORDER BY hub_uuid, key_version",
            &[&org.id],
        )
        .await?;
    for row in rows {
        let hub: Uuid = row.try_get(0)?;
        let anchor = anchors.get_mut(&hub).context("key lacks anchor")?;
        let version = number(row.try_get(1)?)?;
        let bytes: &[u8] = row.try_get(2)?;
        let key = <[u8; 32]>::try_from(bytes)?;
        ensure!(
            version > 0 && anchor.keys.insert(version, key).is_none(),
            "invalid key version"
        );
    }
    ensure!(
        anchors.values().all(|a| !a.keys.is_empty()),
        "missing receiver history"
    );
    Ok(Snapshot {
        org,
        trashed,
        head,
        anchors,
        targets,
    })
}

enum Lifecycle<'a> {
    Disable(&'a str),
    Remove(&'a str),
    ReEnable(&'a str),
    Replacement(&'a str),
    Trash,
}

enum Suspension<'a> {
    Revoke(&'a str),
    Continuity,
}

struct Pending {
    before: Snapshot,
    after: Snapshot,
    mutation: Uuid,
}

#[derive(PartialEq, Eq)]
enum Observation {
    Committed,
    PriorNeedsRetry,
    Unresolved,
}

// An in-process comparison after discarding the old connection. No outcome
// releases a hold or authorizes a read. Missing Pending on restart stays closed
// until D2 reconciles durable denials and origin generations and the owner
// reconfirms. This cannot detect restoration of an entire older database.
#[nolog]
fn readback(pending: Option<&Pending>, facts: Option<&Snapshot>) -> Observation {
    match (pending, facts) {
        (Some(p), Some(s)) if *s == p.after && s.head.is_some_and(|h| h.mutation == p.mutation) => {
            Observation::Committed
        }
        (Some(p), Some(s)) if *s == p.before => Observation::PriorNeedsRetry,
        _ => Observation::Unresolved,
    }
}

struct Locked<'a, 'db> {
    tx: &'a Transaction<'db>,
    before: Snapshot,
    next: Head,
}

#[nolog]
fn advance(revision: u64) -> Result<u64> {
    revision
        .checked_add(1)
        .context("receiver revision exhausted")
}

#[nolog]
async fn lock_current<'a, 'db>(
    tx: &'a Transaction<'db>,
    org: Org,
    expected: &Snapshot,
) -> Result<Locked<'a, 'db>> {
    let before = read_org_snapshot(tx, org).await?;
    ensure!(
        !before.trashed && before == *expected,
        "stale receiver snapshot"
    );
    let next = Head {
        revision: advance(before.head.map_or(0, |h| h.revision))?,
        mutation: Uuid::new_v4(),
    };
    ensure!(
        before.head.is_none_or(|h| h.mutation != next.mutation),
        "repeated mutation"
    );
    Ok(Locked { tx, before, next })
}

#[nolog]
impl Locked<'_, '_> {
    // The caller performs the actual active -> trashed transition between
    // lock_current and retire_slot, on this very transaction. Check it before
    // deleting targets. No D1 operation itself writes the parent.
    async fn retire_slot(self, event: Lifecycle<'_>) -> Result<Pending> {
        let id = self.before.org.id;
        let mut after = self.before.clone();
        after.trashed = matches!(event, Lifecycle::Trash);
        ensure!(
            read_org_snapshot(self.tx, after.org).await? == after,
            "unexpected lifecycle state"
        );
        let (count, expected) = match event {
            Lifecycle::Trash => {
                let n = after.targets.len();
                after.targets.clear();
                (
                    self.tx
                        .execute("DELETE FROM ot.receiver_target WHERE org_id=$1", &[&id])
                        .await?,
                    n,
                )
            }
            Lifecycle::Disable(slot) => {
                ensure!(!slot.trim().is_empty(), "empty slot");
                let changed = after
                    .targets
                    .get_mut(slot)
                    .and_then(|t| t.confirmed.take())
                    .is_some();
                let count = self
                    .tx
                    .execute(
                        "UPDATE ot.receiver_target SET status='disabled_only', network_slug=NULL,
                            member_id=NULL, server_account_incarnation=NULL, compared_at=NULL
                      WHERE org_id=$1 AND slot_id=$2 AND status='confirmed'",
                        &[&id, &slot],
                    )
                    .await?;
                (count, usize::from(changed))
            }
            Lifecycle::Remove(slot) | Lifecycle::ReEnable(slot) | Lifecycle::Replacement(slot) => {
                ensure!(!slot.trim().is_empty(), "empty slot");
                let removed = after.targets.remove(slot).is_some();
                (
                    self.tx
                        .execute(
                            "DELETE FROM ot.receiver_target WHERE org_id=$1 AND slot_id=$2",
                            &[&id, &slot],
                        )
                        .await?,
                    usize::from(removed),
                )
            }
        };
        ensure!(
            count == u64::try_from(expected)?,
            "incorrect retirement count"
        );
        self.finish(after).await
    }

    // Requires independent owner authorization or authenticated adverse
    // evidence at a future caller. A stored subject is not either proof.
    async fn suspend_anchor(self, hub: Uuid, action: Suspension<'_>) -> Result<Pending> {
        ensure!(self.before.head.is_some(), "missing receiver org");
        let org = self.before.org;
        ensure!(
            read_org_snapshot(self.tx, org).await? == self.before,
            "changed suspension state"
        );
        let mut after = self.before.clone();
        let anchor = after
            .anchors
            .get_mut(&hub)
            .context("missing receiver anchor")?;
        let requested = match action {
            Suspension::Revoke(slot) => {
                ensure!(
                    after.targets.get(slot).is_some_and(|t| t.hub == hub),
                    "missing revoke subject"
                );
                Reason::Revoked
            }
            Suspension::Continuity => Reason::Continuity,
        };
        let old = anchor.revision;
        anchor.revision = advance(old)?;
        if anchor.reason != Some(Reason::Revoked) {
            anchor.reason = Some(requested);
        }
        let reason = if anchor.reason == Some(Reason::Revoked) {
            "revoked"
        } else {
            "continuity"
        };
        let count = self
            .tx
            .execute(
                "UPDATE ot.receiver_anchor SET reason=$3,anchor_revision=$4
               WHERE org_id=$1 AND hub_uuid=$2 AND anchor_revision=$5",
                &[
                    &org.id,
                    &hub,
                    &reason,
                    &exact(anchor.revision)?,
                    &exact(old)?,
                ],
            )
            .await?;
        ensure!(count == 1, "anchor revision changed");
        let total = after.targets.len();
        after.targets.retain(|_, t| t.hub != hub);
        let deleted = self
            .tx
            .execute(
                "DELETE FROM ot.receiver_target WHERE org_id=$1 AND hub_uuid=$2",
                &[&org.id, &hub],
            )
            .await?;
        ensure!(
            deleted == u64::try_from(total - after.targets.len())?,
            "incorrect alias count"
        );
        self.finish(after).await
    }

    async fn finish(self, mut after: Snapshot) -> Result<Pending> {
        let org = self.before.org;
        let mutation = self.next.mutation;
        let revision = exact(self.next.revision)?;
        let n = match self.before.head {
            Some(h) => {
                self.tx
                    .execute(
                        "UPDATE ot.receiver_org SET org_revision=$3, last_mutation_id=$4
                  WHERE org_id=$1 AND org_uuid=$2 AND org_revision=$5 AND last_mutation_id=$6",
                        &[
                            &org.id,
                            &org.uuid,
                            &revision,
                            &mutation,
                            &exact(h.revision)?,
                            &h.mutation,
                        ],
                    )
                    .await?
            }
            None => self
                .tx
                .execute(
                    "INSERT INTO ot.receiver_org(org_id, org_uuid, org_revision, last_mutation_id)
                 VALUES ($1,$2,$3,$4)",
                    &[&org.id, &org.uuid, &revision, &mutation],
                )
                .await?,
        };
        ensure!(n == 1, "receiver revision changed");
        after.head = Some(self.next);
        ensure!(
            read_org_snapshot(self.tx, org).await? == after,
            "receiver write mismatch"
        );
        Ok(Pending {
            before: self.before,
            after,
            mutation,
        })
    }
}
