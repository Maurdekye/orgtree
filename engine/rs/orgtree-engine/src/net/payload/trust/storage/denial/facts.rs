//! Bounded, locked projections. No credential or transport is read here.
use super::*;
use crate::net::payload::trust::operator::external;

#[derive(Serialize)]
pub(in super::super) struct Registration {
    pub(in super::super) id: Uuid,
    pub(in super::super) hub: Uuid,
    pub(in super::super) member: String,
    pub(in super::super) account: Uuid,
    pub(in super::super) generation: Uuid,
}

#[derive(Serialize)]
pub(in super::super) struct Slot {
    pub(in super::super) incarnation: Uuid,
    pub(in super::super) origin: String,
    pub(in super::super) enabled: bool,
    pub(in super::super) version: u64,
    pub(in super::super) slug: String,
    pub(in super::super) owner: String,
    pub(in super::super) registered_at: String,
    pub(in super::super) record: Option<Registration>,
}

pub(in super::super) struct OrgImage {
    pub(in super::super) d1: Snapshot,
    pub(in super::super) slots: BTreeMap<String, Slot>,
    pub(in super::super) revision: u64,
    pub(in super::super) barrier: u64,
    pub(in super::super) busy: Option<Uuid>,
}

pub(super) struct Origin {
    pub generation: Uuid,
    pub pending: bool,
    pub set_revision: u64,
    pub member_count: i32,
    pub hold_revision: u64,
    pub held: Option<Uuid>,
    pub mutation: Option<Uuid>,
    pub barrier: u64,
    pub busy: Option<Uuid>,
}

pub(super) struct Image {
    pub orgs: BTreeMap<i64, OrgImage>,
    pub origin: Option<Origin>,
}

#[nolog]
impl Image {
    // The independent reservation vector is checked at each phase. Keep
    // complete D1 projections here, including absence, keys and timestamps.
    pub(super) fn bytes(&self) -> Result<Vec<u8>> {
        let mut entries = Vec::new();
        for (&id, row) in &self.orgs {
            let d = &row.d1;
            let anchors = d
                .anchors
                .iter()
                .map(|(id, a)| {
                    let reason = a.reason.map(|r| match r {
                        Reason::Revoked => "revoked",
                        Reason::Continuity => "continuity",
                    });
                    (
                        *id,
                        a.revision,
                        reason,
                        a.keys.iter().map(|(v, k)| (*v, k)).collect::<Vec<_>>(),
                    )
                })
                .collect::<Vec<_>>();
            let targets = d
                .targets
                .iter()
                .map(|(name, t)| {
                    let confirmed = t.confirmed.as_ref().map(|c| {
                        (
                            &c.network_slug,
                            &c.member_id,
                            c.server_account_incarnation,
                            c.compared_at.timestamp_micros(),
                        )
                    });
                    (
                        name,
                        t.hub,
                        t.slot_incarnation,
                        t.registration_id,
                        t.installation_id,
                        t.credential_generation,
                        &t.canonical_origin,
                        &t.owner,
                        &t.registered_at,
                        &t.root_id,
                        confirmed,
                    )
                })
                .collect::<Vec<_>>();
            entries.push((
                id,
                d.org.uuid,
                d.trashed,
                d.head.map(|h| (h.revision, h.mutation)),
                anchors,
                targets,
                row.revision,
                &row.slots,
            ));
        }
        let origin = self.origin.as_ref().map(|o| {
            (
                o.generation,
                o.pending,
                o.set_revision,
                o.member_count,
                o.hold_revision,
                o.held,
                o.mutation,
            )
        });
        encode(&(entries, origin))
    }
}

#[nolog]
pub(in super::super) fn address(s: &str, store: &Store) -> Result<()> {
    external(s).context("noncanonical origin")?;
    ensure!(store.hosted.as_deref() != Some(s), "hosted origin");
    Ok(())
}

#[nolog]
pub(in super::super) async fn lock_store(tx: &Transaction<'_>, s: &Store) -> Result<()> {
    v4(s.installation)?;
    ensure!(!s.root.trim().is_empty());
    if let Some(h) = &s.hosted {
        let url = reqwest::Url::parse(h)?;
        ensure!(
            matches!(url.scheme(), "http" | "https")
                && url.port_or_known_default().is_some_and(|p| p != 0)
                && url.origin().ascii_serialization() == *h
        );
    }
    let r = tx
        .query_one(
            "SELECT root_id,hosted,current_setting('transaction_isolation')
        FROM ot.denial_store WHERE installation=$1 FOR NO KEY UPDATE",
            &[&s.installation],
        )
        .await?;
    ensure!(
        r.try_get::<_, &str>(0)? == s.root
            && r.try_get::<_, Option<String>>(1)? == s.hosted
            && r.try_get::<_, &str>(2)? == "read committed",
        "unverified denial store"
    );
    Ok(())
}

#[nolog]
fn parse_slot(r: Row, store: &Store) -> Result<(String, Slot)> {
    let slot = text(r.try_get("slot_id")?)?;
    ensure!(slot != crate::net::LOCAL_HUB_ID);
    let origin: String = r.try_get("origin")?;
    address(&origin, store)?;
    let slug: String = r.try_get("slug")?;
    ensure!(
        (1..=128).contains(&slug.len())
            && matches!(slug.as_bytes()[0],b'a'..=b'z'|b'0'..=b'9')
            && slug
                .bytes()
                .all(|b| matches!(b,b'a'..=b'z'|b'0'..=b'9'|b'.'|b'_'|b'-'))
    );
    let owner: String = r.try_get("owner")?;
    ensure!(owner.len() == 64 && owner.bytes().all(|b| matches!(b,b'0'..=b'9'|b'a'..=b'f')));
    let enabled: bool = r.try_get("enabled")?;
    let record = match (
        r.try_get::<_, Option<Uuid>>("registration")?,
        r.try_get::<_, Option<Uuid>>("hub")?,
        r.try_get::<_, Option<String>>("member_id")?,
        r.try_get::<_, Option<Uuid>>("account")?,
        r.try_get::<_, Option<Uuid>>("generation")?,
    ) {
        (None, None, None, None, None) => None,
        (Some(id), Some(hub), Some(member), Some(account), Some(generation)) if enabled => {
            ensure!(
                member.len() == 20
                    && member.starts_with("tok_")
                    && member.as_bytes()[4..]
                        .iter()
                        .all(|b| matches!(*b,b'0'..=b'9'|b'a'..=b'f'))
            );
            Some(Registration {
                id: non_nil(id)?,
                hub: non_nil(hub)?,
                member,
                account: v4(account)?,
                generation: v4(generation)?,
            })
        }
        _ => bail!("partial registration"),
    };
    Ok((
        slot,
        Slot {
            incarnation: v4(r.try_get("incarnation")?)?,
            origin,
            enabled,
            version: number(r.try_get("version")?)?,
            slug,
            owner,
            registered_at: text(r.try_get("registered_at")?)?,
            record,
        },
    ))
}

#[nolog]
pub(in super::super) fn linked(
    store: &Store,
    d1: &Snapshot,
    slots: &BTreeMap<String, Slot>,
) -> Result<()> {
    for (name, t) in &d1.targets {
        let s = slots.get(name).context("orphan target")?;
        ensure!(
            t.installation_id == store.installation
                && t.root_id == store.root
                && t.canonical_origin == s.origin
                && t.owner == s.owner
                && t.registered_at == s.registered_at
        );
        if let Some(c) = &t.confirmed {
            let reg = s.record.as_ref().context("orphan confirmation")?;
            ensure!(
                s.enabled
                    && s.incarnation == t.slot_incarnation
                    && reg.id == t.registration_id
                    && reg.hub == t.hub
                    && reg.generation == t.credential_generation
                    && reg.member == c.member_id
                    && reg.account == c.server_account_incarnation
                    && s.slug == c.network_slug
            );
        } else {
            ensure!(!s.enabled && s.record.is_none() && t.slot_incarnation != s.incarnation);
        }
    }
    Ok(())
}

// The parent lock serializes all cooperating writers. Bound D1 cardinality
// and variable-width columns before asking D1 for its complete projection.
#[nolog]
pub(in super::super) async fn bounded(tx: &Transaction<'_>, id: i64) -> Result<()> {
    let r=tx.query_one("SELECT
        (SELECT count(*)<=32 FROM (SELECT 1 FROM ot.receiver_anchor WHERE org_id=$1 LIMIT 33) a)
        AND (SELECT count(*)<=256 FROM (SELECT 1 FROM ot.receiver_key WHERE org_id=$1 LIMIT 257) k)
        AND (SELECT count(*)<=32 AND coalesce(bool_and(
            octet_length(slot_id)<=128 AND octet_length(canonical_origin)<=300 AND
            octet_length(root_id)<=512 AND octet_length(registered_at)<=128 AND
            coalesce(octet_length(network_slug),0)<=128 AND coalesce(octet_length(member_id),0)<=20),true)
            FROM (SELECT * FROM ot.receiver_target WHERE org_id=$1 LIMIT 33) t)
        AND (SELECT jsonb_array_length(net->'hubs')<=32 AND octet_length((net->'hubs')::text)<=32768
            FROM ot.orgs WHERE id=$1)",&[&id]).await?;
    ensure!(r.try_get::<_, bool>(0)?, "denial scope over limit");
    Ok(())
}

// Strict fixture projection of configured external slots. Never fetch the
// identity secret or the rest of ot.orgs.net. No inferred legacy membership.
#[nolog]
pub(in super::super) async fn members(
    tx: &Transaction<'_>,
    store: &Store,
    d1: Snapshot,
) -> Result<OrgImage> {
    let id = d1.org.id;
    let r = tx
        .query_one(
            "SELECT org_uuid,revision,barrier,busy FROM ot.denial_org
        WHERE installation=$1 AND org_id=$2 FOR NO KEY UPDATE",
            &[&store.installation, &id],
        )
        .await?;
    ensure!(r.try_get::<_, Uuid>(0)? == d1.org.uuid);
    let mut slots = BTreeMap::new();
    let rows = tx
        .query(
            "SELECT slot_id,incarnation,origin,enabled,version,slug,owner,registered_at,
        registration,hub,member_id,account,generation FROM ot.denial_slot WHERE installation=$1 AND org_id=$2
        ORDER BY slot_id COLLATE \"C\" LIMIT 33 FOR NO KEY UPDATE",
            &[&store.installation, &id],
        )
        .await?;
    ensure!(rows.len() <= 32);
    for row in rows {
        let (name, slot) = parse_slot(row, store)?;
        ensure!(slots.insert(name, slot).is_none());
    }
    let rows=tx.query("SELECT h->>'id',h->>'address',coalesce(h->'enabled','true'::jsonb),
        jsonb_typeof(h->'id')='string' AND jsonb_typeof(h->'address')='string'
        FROM ot.orgs o CROSS JOIN LATERAL jsonb_array_elements(o.net->'hubs') h WHERE o.id=$1 LIMIT 33",
        &[&id]).await?;
    ensure!(rows.len() == slots.len(), "incomplete membership");
    let mut seen = std::collections::BTreeSet::new();
    for cfg in rows {
        let name = cfg.try_get::<_, String>(0)?;
        let slot = slots.get(&name).context("unknown configured slot")?;
        ensure!(
            seen.insert(name)
                && cfg.try_get::<_, &str>(1)? == slot.origin
                && cfg.try_get::<_, serde_json::Value>(2)?.as_bool() == Some(slot.enabled)
                && cfg.try_get::<_, bool>(3)?
        );
    }
    linked(store, &d1, &slots)?;
    Ok(OrgImage {
        d1,
        slots,
        revision: number(r.try_get(1)?)?,
        barrier: number(r.try_get(2)?)?,
        busy: r.try_get(3)?,
    })
}

// Caller holds the store lock, including during origin-set discovery. The
// scope for an offline withdrawal deliberately excludes the credential fence.
#[nolog]
pub(super) async fn capture(tx: &Transaction<'_>, store: &Store, q: &Request) -> Result<Image> {
    ensure!(q.org > 0 && !q.uuid.is_nil());
    address(&q.origin, store)?;
    let origin = if matches!(q.kind, Kind::Continuity(_) | Kind::Revoke(_)) {
        None
    } else {
        let r=tx.query_one("SELECT generation,pending,set_revision,hold_revision,held,barrier,busy,hold_mutation,member_count
            FROM ot.denial_origin WHERE installation=$1 AND origin=$2 FOR NO KEY UPDATE",
            &[&store.installation,&q.origin]).await?;
        let generation = v4(r.try_get(0)?)?;
        let held: Option<Uuid> = r.try_get(4)?;
        ensure!(held.is_none_or(|h| h == generation));
        Some(Origin {
            generation,
            pending: r.try_get(1)?,
            set_revision: number(r.try_get(2)?)?,
            hold_revision: number(r.try_get(3)?)?,
            held,
            mutation: r.try_get(7)?,
            member_count: r.try_get(8)?,
            barrier: number(r.try_get(5)?)?,
            busy: r.try_get(6)?,
        })
    };
    let mut ids = std::collections::BTreeSet::from([q.org]);
    if q.kind == Kind::Member403 {
        let rows = tx
            .query(
                "SELECT org_id FROM ot.denial_slot WHERE installation=$1 AND origin=$2
            ORDER BY org_id,slot_id LIMIT 513",
                &[&store.installation, &q.origin],
            )
            .await?;
        let expected = origin
            .as_ref()
            .context("missing origin projection")?
            .member_count;
        ensure!(
            rows.len() <= 512 && i32::try_from(rows.len())? == expected,
            "incomplete origin membership"
        );
        for r in rows {
            ids.insert(r.try_get(0)?);
        }
    }
    ensure!(ids.len() <= 16, "too many affected orgs");
    let mut parents = Vec::new();
    for id in ids {
        let row = tx
            .query_one(
                "SELECT uuid FROM ot.orgs WHERE id=$1 AND state='active' FOR NO KEY UPDATE",
                &[&id],
            )
            .await?;
        parents.push(Org {
            id,
            uuid: non_nil(row.try_get(0)?)?,
        });
    }
    let mut snapshots = Vec::new();
    for org in parents {
        bounded(tx, org.id).await?;
        snapshots.push(read_org_snapshot(tx, org).await?);
    }
    let mut orgs = BTreeMap::new();
    for d1 in snapshots {
        let row = members(tx, store, d1).await?;
        if let Some(f) = &origin {
            for s in row.slots.values().filter(|s| s.origin == q.origin) {
                ensure!(
                    s.record
                        .as_ref()
                        .is_none_or(|r| r.generation == f.generation),
                    "generation mismatch"
                );
            }
        }
        orgs.insert(row.d1.org.id, row);
    }
    let a = orgs.get(&q.org).context("absent denial org")?;
    let s = a.slots.get(&q.slot).context("absent denial slot")?;
    ensure!(
        a.d1.org.uuid == q.uuid && s.incarnation == q.incarnation && s.origin == q.origin,
        "stale denial"
    );
    Ok(Image { orgs, origin })
}
