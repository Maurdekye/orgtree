//! Inbound reconciliation below the authenticated copy adapter. The adapter
//! must supply a *locally* verified direct acceptance and recomputed digest.
//! Nothing in ordinary poll JSON is proof. No capability is advertised here.
use super::{cancels::CancelOrigin, incoming, kick, lockdown, payload, Part};
use crate::{domain::orginbox, engine::Engine};
use anyhow::{ensure, Result};
use serde_json::Value;
use sha2::{Digest, Sha256};
use tokio_postgres::Transaction;

/// Input to the private adapter, never deserialized from the network. The
/// verifier associates the authenticated roster and the local pinned key
/// with the exact envelope. Third-party facts are not direct copies.
#[allow(dead_code)]
pub(super) struct Verified<'a> {
    pub envelope: &'a Value,
    pub instance: uuid::Uuid,
    pub sender_owner: &'a str,
    pub recipient_owner: &'a str,
    pub digest: &'a str,
    pub accepted_at: chrono::DateTime<chrono::Utc>,
}

#[nolog]
pub(super) fn owner(p: &Part) -> String {
    let fp = hex::encode(Sha256::digest(p.secret.as_bytes()));
    hex::encode(Sha256::digest(format!(
        "orgtree-picture-owner-v1\0{}\0{fp}",
        p.net_slug
    )))
}

#[nolog]
pub(super) fn active(e: &Engine, p: &Part, hub: &str, address: &str, instance: uuid::Uuid) -> bool {
    p.registered.contains(hub)
        && p.hubs.iter().any(|(h, a)| h == hub && a == address)
        && e.net.parts.load().iter().any(|current| {
            current.org_id == p.org_id
                && current.net_slug == p.net_slug
                && current.secret == p.secret
                && current.registered.contains(hub)
                && current.hubs.iter().any(|(h, a)| h == hub && a == address)
        })
        && e.net
            .presence
            .hub_id_read(p.org_id, hub)
            .is_some_and(|u| u == instance.to_string())
}

/// Only offline fixtures can supply a bare verification without the adapter.
#[cfg(test)]
#[nolog]
pub(super) async fn accept(
    e: &Engine,
    p: &Part,
    hub: &str,
    address: &str,
    v: Verified<'_>,
) -> Result<Option<String>> {
    accept_inner(e, p, hub, address, v, None).await
}

#[nolog]
pub(super) async fn accept_inner(
    e: &Engine,
    p: &Part,
    hub: &str,
    address: &str,
    v: Verified<'_>,
    mut prepared: Option<&mut payload::Prepared<'_>>,
) -> Result<Option<String>> {
    let m = v.envelope;
    ensure!(prepared.is_some() || cfg!(test));
    let org = p.org_id;
    let mid = m["id"]
        .as_str()
        .filter(|s| {
            !s.is_empty()
                && s.len() <= 128
                && !matches!(*s, "." | "..")
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b".-_~".contains(&b))
        })
        .ok_or_else(|| anyhow::anyhow!("missing message ID"))?;
    let from = m["from"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| anyhow::anyhow!("missing sender"))?;
    ensure!(
        m["to"] == p.net_slug && owner(p) == v.recipient_owner,
        "wrong recipient"
    );
    ensure!(active(e, p, hub, address, v.instance), "unverified holder");
    let hash = |s: &str| {
        s.len() == 64
            && s.bytes()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
    };
    ensure!(hash(v.digest) && hash(v.sender_owner), "invalid provenance");
    ensure!(
        m.get("thread").is_none_or(|s| s.is_null() || s.is_string()),
        "bad thread"
    );
    ensure!(
        prepared.is_some() || !m["body_bytes"].is_number(),
        "long body requires verified full content"
    );
    for file in m["attachments"].as_array().into_iter().flatten() {
        ensure!(
            file["sha256"].as_str().is_some_and(hash) && file["bytes"].as_u64().is_some(),
            "missing immutable file facts"
        );
    }
    let mut c = e.db.get().await?;
    let tx = c.transaction().await?;
    orginbox::admit(&tx, &[org]).await?;
    ensure!(prepared.as_ref().is_none_or(|r| r.current(e,p) && r.record["envelope"] == *m));
    let ack = Some(mid.to_owned());
    // Only news for this authenticated identity and this instance can
    // precede its copy. The legacy slot-only ring has no authority here.
    let origin = CancelOrigin {
        instance: v.instance,
        recipient: v.recipient_owner.into(),
        epoch: prepared.as_ref().map(|r| r.epoch()),
    };
    if origin.seen(&tx, org, hub, mid).await? {
        ensure!(prepared.as_ref().is_none_or(|r| r.current(e, p)));
        return Ok(ack);
    }
    match lockdown::admit(&*tx, org, hub, from).await? {
        lockdown::Admission::Deliver => {}
        lockdown::Admission::Drop => {
            tx.commit().await?;
            return Ok(ack);
        }
        lockdown::Admission::SetAside => {
            if prepared.is_some() { return Ok(None); }
            if tx
                .query_opt(
                    "SELECT 1 FROM ot.net_received WHERE org_id=$1 AND net_id=$2",
                    &[&org, &mid],
                )
                .await?
                .is_none()
            {
                orginbox::store_aside(&*tx, org, hub, m).await?;
            }
            tx.commit().await?;
            crate::changes::notify_id(e, org, vec![crate::changes::Change::OrgInbox]);
            return Ok(ack);
        }
    }
    let thread_ref = m["thread_ref"].as_str();
    let incarnation = match m["thread"].as_str() {
        None if thread_ref.is_none() => None,
        Some(name)
            if crate::domain::hub_threads::valid_name(name)
                && thread_ref.is_some_and(|s| !s.is_empty()) =>
        {
            let row = tx.query_opt(
                "SELECT thread_of,peer_owner FROM ot.hub_threads
                 WHERE org_id=$1 AND hub=$2 AND peer=$3 AND name=$4 AND hub_ref=$5 AND thread_of<>'' AND NOT stale FOR SHARE",
                &[&org,&hub,&format!("@net:{from}"),&name,&thread_ref]).await?;
            let Some(row) = row else { return Ok(None) };
            if prepared.is_some() && row.get::<_,Option<&str>>(1) != Some(v.sender_owner) {
                return Ok(None);
            }
            Some(row.get::<_, String>(0))
        }
        _ => return Ok(None),
    };
    let known=tx.query_opt("SELECT sender=$3 AND recipient=$4 AND from_owner=$5 AND to_owner=$6 AND thread_of IS NOT DISTINCT FROM $7 AND digest=$8, published_at, read_at
 FROM ot.net_received WHERE org_id=$1 AND net_id=$2",&[&org,&mid,&from,&p.net_slug,&v.sender_owner,&v.recipient_owner,&incarnation,&v.digest]).await?;
    let mut mismatch = known.as_ref().is_some_and(|row| !row.get::<_, bool>(0));
    if known.is_none() {
        // Mail nobody vouched for may already stand under this ID: a copy whose
        // check failed, or a hub without a session. It is not this message, so
        // it neither becomes its copy nor keeps it out. One still arriving is
        // waited for (the hub offers this copy again); one that is here gives up
        // the ID and stays as the ordinary mail it is (@coordinator-opus
        // 2026-12-21 maec1fcb446a7: twice on screen is acceptable, losing the
        // real one is not).
        let arriving: bool = tx
            .query_one("SELECT EXISTS(SELECT 1 FROM ot.net_incoming WHERE org_id=$1 AND net_id=$2 AND state<>'complete')", &[&org, &mid])
            .await?
            .get(0);
        if arriving {
            return Ok(None);
        }
        tx.execute("UPDATE ot.org_inbox SET net_id=NULL WHERE org_id=$1 AND dir='in' AND net_id=$2", &[&org, &mid]).await?;
        // no read claim, receipt or cancellation of the real message reaches it
        tx.execute("UPDATE ot.mail SET net_id=NULL, net_hub=NULL WHERE org_id=$1 AND net_id=$2 AND net_hub IS NOT NULL", &[&org, &mid]).await?;
        tx.execute("DELETE FROM ot.net_received_legacy WHERE org_id=$1 AND net_id=$2", &[&org, &mid]).await?;
        tx.execute("DELETE FROM ot.net_incoming WHERE org_id=$1 AND net_id=$2 AND state='complete'", &[&org, &mid]).await?;
    }
    let existing=tx.query_opt("SELECT hub=$3 AND instance=$4 AND address=$5 AND thread_ref IS NOT DISTINCT FROM $6,files->'fact' FROM ot.net_received_holders
 WHERE org_id=$1 AND net_id=$2 AND (hub=$3 OR instance=$4) LIMIT 1",&[&org,&mid,&hub,&v.instance,&address,&thread_ref]).await?;
    if let (Some(held),Some(adapter)) = (&existing,prepared.as_ref()) {
        mismatch |= held.get::<_,Option<Value>>(1).as_ref() != adapter.record.get("fact");
    }
    if mismatch || existing.as_ref().is_some_and(|r| !r.get::<_, bool>(0)) {
        tx.execute("INSERT INTO ot.net_receive_conflicts(org_id,net_id,hub) VALUES($1,$2,$3) ON CONFLICT DO NOTHING",&[&org,&mid,&hub]).await?;
        tx.commit().await?;
        return Ok(ack);
    }
    if existing.is_some() {
        return Ok(ack);
    }
    if known.is_some()
        && !tx
            .query_one(
                "SELECT EXISTS(SELECT 1 FROM ot.net_received_holders
                       WHERE org_id=$1 AND net_id=$2 AND NOT cancelled)",
                &[&org, &mid],
            )
            .await?
            .get::<_, bool>(0)
    {
        return Ok(ack);
    }
    if known.is_none() {
        tx.execute(
            "INSERT INTO ot.net_received(org_id,net_id,anchor,sender,recipient,from_owner,to_owner,thread_of,digest)
             VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9)",
            &[&org,&mid,&hub,&from,&p.net_slug,&v.sender_owner,&v.recipient_owner,&incarnation,&v.digest]).await?;
    }
    let evidence = prepared.as_ref().map(|r| &r.record).or_else(|| m.get("attachments"));
    tx.execute("INSERT INTO ot.net_received_holders(org_id,net_id,hub,address,instance,accepted_at,thread_ref,files,delivered_at,read_at)
     SELECT org_id,net_id,$3,$4,$5,$6,$7,$8,CASE WHEN published_at IS NOT NULL THEN now() END,read_at
     FROM ot.net_received WHERE org_id=$1 AND net_id=$2",
     &[&org,&mid,&hub,&address,&v.instance,&v.accepted_at,&thread_ref,&evidence]).await?;
    // One durable stage even for inline copies. The transfer worker owns the
    // only publication attempt, including phone, forwarding and thread effects.
    if let Some(r) = prepared.as_deref_mut() {
        if known.is_none() {
            incoming::enqueue_ready(e, &tx, org, &p.slug, hub, address, m, Some((r.job_id(), r.fetched()))).await?;
        }
        ensure!(r.current(e,p), "copy session changed before commit");
        if known.is_none() { r.retain(); }
    } else if known.is_none() {
        let mut envelope = m.clone();
        if let Some(obj) = envelope.as_object_mut() {
            obj.retain(|key, _| {
                matches!(
                    key.as_str(),
                    "id" | "from"
                        | "to"
                        | "body"
                        | "kind"
                        | "meta"
                        | "sent_at"
                        | "reply_to"
                        | "thread"
                        | "thread_ref"
                        | "attachments"
                )
            });
        }
        incoming::enqueue(e, &tx, org, &p.slug, hub, address, &envelope).await?;
    }
    tx.commit().await?;
    kick(e);
    Ok(ack)
}

/// Check the pinned connection again before reading a staged file. Do not
/// infer verification from arbitrary keys in the envelope.
#[nolog]
pub(super) async fn checked_stage(
    e: &Engine,
    p: &Part,
    job: &incoming::Job,
    mid: &str,
) -> Result<(bool, Option<String>)> {
    let row =
        e.db.get()
            .await?
            .query_opt(
                "SELECT m.to_owner,h.instance,h.address,h.cancelled,m.anchor,h.files,m.digest,m.from_owner FROM ot.net_received m
 JOIN ot.net_received_holders h USING(org_id,net_id)
 WHERE m.org_id=$1 AND m.net_id=$2 AND h.hub=$3",
                &[&job.org, &mid, &job.hub],
            )
            .await?;
    let Some(r) = row else {
        ensure!(job.envelope.get("content_digest").is_none(), "copy lost its holder");
        return Ok((false,None))
    };
    let record = r.get::<_,Option<Value>>(5);
    ensure!(payload::retained(e,p,&job.hub,&job.address,mid,r.get(7),record.as_ref()), "unconfirmed holder");
    let mut body_hash = None;
    if let Some(proof) = record.filter(Value::is_object) {
        ensure!(proof["envelope"] == job.envelope && proof["fact"]["content_digest"] == r.get::<_,&str>(6)
            && proof["fact"]["from_owner"] == r.get::<_,&str>(7), "copy stage differs from acceptance");
        body_hash = proof["body_sha256"].as_str().map(String::from);
    }
    ensure!(
        owner(p) == r.get::<_, &str>(0)
            && job.hub == r.get::<_, &str>(4)
            && !r.get::<_, bool>(3)
            && job.address == r.get::<_, &str>(2)
            && active(e, p, &job.hub, &job.address, r.get(1)),
        "stale copy source"
    );
    Ok((true,body_hash))
}

#[nolog]
pub(super) async fn verify_file(path: &std::path::Path, file: &Value) -> Result<()> {
    use tokio::io::AsyncReadExt;
    let mut f = tokio::fs::File::open(path).await?;
    let mut hash = Sha256::new();
    let mut buf = vec![0; 65536];
    let mut size = 0_u64;
    loop {
        let n = f.read(&mut buf).await?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
        size += n as u64;
    }
    if file["bytes"].as_u64() != Some(size) || file["sha256"] != hex::encode(hash.finalize()) {
        return Err(super::transfers::permanent(
            "file differs from accepted message",
        ));
    }
    Ok(())
}

/// Only the elected job may publish. Recheck thread incarnation in the
/// same transaction as the inbox insert, even after a long download.
#[nolog]
pub(crate) async fn authorize_publication(
    e: &Engine,
    tx: &Transaction<'_>,
    org: i64,
    mid: &str,
    hub: &str,
    job: Option<&str>,
    thread: Option<&str>,
) -> Result<bool> {
    // Both delivery and lockdown storage must still own the exact stage.
    if let Some(id) = job {
        if tx
            .query_opt(
                "SELECT 1 FROM ot.net_incoming WHERE id=$1 AND state='delivering'
             AND org_id=$2 AND net_id=$3 AND hub=$4 FOR UPDATE",
                &[&id, &org, &mid, &hub],
            )
            .await?
            .is_none()
        {
            return Ok(false);
        }
    }
    let Some(r) = tx
        .query_opt(
            "SELECT m.anchor,m.thread_of,m.sender,h.files,h.address,m.from_owner,h.cancelled FROM ot.net_received m
            LEFT JOIN ot.net_received_holders h ON h.org_id=m.org_id AND h.net_id=m.net_id AND h.hub=m.anchor
            WHERE m.org_id=$1 AND m.net_id=$2",
            &[&org, &mid],
        )
        .await?
    else {
        return Ok(true);
    };
    if job.is_none() || r.get::<_, &str>(0) != hub {
        return Ok(false);
    }
    ensure!(r.get::<_,Option<bool>>(6) == Some(false),"missing or cancelled copy holder");
    let proof: Option<Value> = r.get(3);
    if proof.as_ref().is_some_and(Value::is_object) {
        let parts = e.net.parts.load_full();
        ensure!(parts.iter().any(|p| p.org_id == org && payload::retained(e,p,hub,r.get(4),mid,r.get(5),proof.as_ref())),
            "copy binding changed before publication");
    }
    if let Some(token) = r.get::<_, Option<String>>(1) {
        ensure!(tx.query_opt(
 "SELECT 1 FROM ot.hub_threads t JOIN ot.net_received_holders h ON t.org_id=h.org_id AND t.hub=h.hub AND t.hub_ref=h.thread_ref
 WHERE h.org_id=$1 AND h.net_id=$2 AND h.hub=$3 AND t.peer=$4 AND t.name=$5 AND t.thread_of=$6 AND NOT t.stale AND NOT h.cancelled
 AND (jsonb_typeof(h.files) IS DISTINCT FROM 'object' OR t.peer_owner=$7) FOR SHARE OF t",
 &[&org,&mid,&hub,&format!("@net:{}",r.get::<_,&str>(2)),&thread,&token,&r.get::<_,&str>(5)]).await?.is_some(),"thread changed before delivery");
    }
    Ok(true)
}

/// Publication and the liability to each holder commit together.
#[nolog]
pub(crate) async fn published(
    tx: &Transaction<'_>,
    org: i64,
    mid: &str,
    hub: &str,
    inc_id: &str,
) -> Result<()> {
    let first = tx
        .execute(
            "UPDATE ot.net_received SET published_at=now()
         WHERE org_id=$1 AND net_id=$2 AND anchor=$3 AND published_at IS NULL",
            &[&org, &mid, &hub],
        )
        .await?;
    if first > 0 {
        tx.execute(
            "UPDATE ot.net_incoming SET state='complete',updated_at=now() WHERE id=$1",
            &[&inc_id],
        )
        .await?;
        tx.execute(
            "UPDATE ot.net_received_holders SET delivered_at=now()
                    WHERE org_id=$1 AND net_id=$2 AND NOT cancelled",
            &[&org, &mid],
        )
        .await?;
    }
    Ok(())
}

/// Only an exact local connection and identity can settle this route's debt.
/// The WHERE guard ensures a late delivered ACK cannot clear a later read.
#[nolog]
pub(super) async fn flush(e: &Engine, parts: &[Part]) -> Result<()> {
    if parts.is_empty() {
        return Ok(());
    }
    // A single partial-index check for the whole pass when no receipts are due.
    let orgs: Vec<_> = parts.iter().map(|p| p.org_id).collect();
    let due =
        e.db.get()
            .await?
            .query(
                "SELECT DISTINCT org_id, hub FROM ot.net_received_holders
         WHERE org_id=ANY($1) AND NOT cancelled AND next_at<=now()
         AND ((delivered_at IS NOT NULL AND NOT delivered_sent)
           OR (read_at IS NOT NULL AND NOT read_sent))",
                &[&orgs],
            )
            .await?;
    let mut calls = Vec::new();
    for row in due {
        let org: i64 = row.get(0);
        let id: &str = row.get(1);
        if let Some(p) = parts
            .iter()
            .find(|p| p.org_id == org && p.registered.contains(id))
        {
            if let Some((hub, addr)) = p.hubs.iter().find(|(h, _)| h == id) {
                calls.push(flush_holder(e, p, hub, addr));
            }
        }
    }
    for result in futures::future::join_all(calls).await {
        result?;
    }
    Ok(())
}

#[nolog]
async fn flush_holder(e: &Engine, p: &Part, hub: &str, addr: &str) -> Result<()> {
    let recipient = owner(p);
    let Some(instance) = e
        .net
        .presence
        .hub_id_read(p.org_id, hub)
        .and_then(|s| uuid::Uuid::parse_str(&s).ok())
    else {
        return Ok(());
    };
    let rows=e.db.get().await?.query(
 "WITH due AS (SELECT h.net_id FROM ot.net_received_holders h JOIN ot.net_received m USING(org_id,net_id)
 WHERE h.org_id=$1 AND h.hub=$2 AND h.instance=$3 AND h.address=$4 AND m.to_owner=$5 AND NOT h.cancelled
 AND ((h.delivered_at IS NOT NULL AND NOT h.delivered_sent) OR (h.read_at IS NOT NULL AND NOT h.read_sent))
 AND h.next_at<=now() ORDER BY h.next_at,h.net_id LIMIT 128 FOR UPDATE OF h SKIP LOCKED)
 UPDATE ot.net_received_holders h SET next_at=now()+interval '30 seconds' FROM due WHERE h.org_id=$1 AND h.hub=$2 AND h.net_id=due.net_id
 RETURNING h.net_id,CASE WHEN NOT delivered_sent THEN delivered_at END, CASE WHEN NOT read_sent THEN read_at END,h.files,
  (SELECT m.from_owner FROM ot.net_received m WHERE m.org_id=h.org_id AND m.net_id=h.net_id)",
 &[&p.org_id,&hub,&instance,&addr,&recipient]).await?;
    if rows.is_empty() {
        return Ok(());
    }
    let mut body = Vec::new();
    let mut delivered = Vec::new();
    let mut read = Vec::new();
    for row in &rows {
        let mid: String = row.get(0);
        if !payload::retained(e,p,hub,addr,&mid,row.get(4),row.get::<_,Option<Value>>(3).as_ref()) {continue;}
        for (i, state, ids) in [(1, "delivered", &mut delivered), (2, "read", &mut read)] {
            if let Some(at) = row.get::<_, Option<chrono::DateTime<chrono::Utc>>>(i) {
                body.push(serde_json::json!({"id":mid,"state":state,"at":at.to_rfc3339_opts(chrono::SecondsFormat::Millis,true)}));
                ids.push(mid.clone());
            }
        }
    }
    if body.is_empty() || !active(e, p, hub, addr, instance) {
        return Ok(());
    }
    let req = super::HTTP
        .post(format!("{addr}/api/receipts"))
        .timeout(std::time::Duration::from_secs(10))
        .header("X-Org-Auth", p.auth())
        .json(&serde_json::json!({"receipts":body}));
    if super::request(e, &[p.org_id], req)
        .await
        .is_ok_and(|r| r.status().is_success())
    {
        e.db.get().await?.execute(
 "UPDATE ot.net_received_holders SET delivered_sent=delivered_sent OR net_id=ANY($4),read_sent=read_sent OR net_id=ANY($5),next_at=now()
 WHERE org_id=$1 AND hub=$2 AND instance=$3 AND (net_id=ANY($4) OR net_id=ANY($5)) AND NOT cancelled",
 &[&p.org_id,&hub,&instance,&delivered,&read]).await?;
    }
    Ok(())
}

/// Return the original routing anchor only when ordinary withdrawal should
/// run. A tombstone affects one leg, not its siblings or the inbox's identity.
#[nolog]
pub(crate) async fn cancel(
    e: &Engine,
    tx: &Transaction<'_>,
    org: i64,
    slug: &str,
    hub: &str,
    mid: &str,
    origin: Option<&CancelOrigin>,
    replaced: &mut Vec<String>,
) -> Result<Option<String>> {
    let record = tx
        .query_opt(
            "SELECT m.anchor, m.published_at IS NOT NULL, m.read_at IS NOT NULL, m.to_owner, h.instance,h.address,h.files,m.from_owner,h.cancelled
         FROM ot.net_received m LEFT JOIN ot.net_received_holders h
           ON (h.org_id,h.net_id,h.hub)=(m.org_id,m.net_id,$3)
         WHERE m.org_id=$1 AND m.net_id=$2",
            &[&org, &mid, &hub],
        )
        .await?;
    // Record pre-arrival evidence under the same admission lock as accept.
    // Legacy cancellations can still withdraw legacy mail, never a holder.
    let Some(origin) = origin else {
        return Ok(record.is_none().then(|| hub.into()));
    };
    ensure!(origin.current(e, org, hub), "cancellation binding changed");
    let Some(row) = record
        .as_ref()
        .filter(|r| r.get::<_, Option<uuid::Uuid>>(4).is_some())
    else {
        // The unbound ring exists only for the original offline adapter.
        // It never suppresses a signed copy, even in a test build.
        if origin.epoch.is_some() || cfg!(test) {
            super::cancels::remember(tx, org, hub, origin.ring(), &origin.marker(mid)).await?;
        }
        return Ok(record.is_none().then(|| hub.into()));
    };
    if origin.recipient != row.get::<_, &str>(3) || origin.instance != row.get::<_, uuid::Uuid>(4) {
        return Ok(None);
    }
    // A hub tells a new session every unsend again. This one is done.
    if row.get::<_, Option<bool>>(8) == Some(true) {
        return Ok(None);
    }
    let proof:Option<Value> = row.get(6);
    if proof.as_ref().is_some_and(Value::is_object) {
        // An ordinary poll can still consume legacy news on this hub.
        // The bound cursor will replay the page when trust is available.
        if origin.epoch.is_none() { return Ok(None); }
        if !e.net.parts.load().iter().any(|p| p.org_id == org && payload::retained(e,p,hub,row.get(5),mid,row.get(7),proof.as_ref())) {
            // asked again only when the connection changed meanwhile. A copy this hub's session can't confirm
            // stays as it is, and the unsends after it are still reached
            ensure!(origin.current(e, org, hub), "cancellation binding changed");
            tracing::warn!(org_id = org, hub, net_id = mid, "an unsend named a copy this hub's keys do not confirm; it was not applied");
            return Ok(None);
        }
    } else if !cfg!(test) {
        return Ok(None);
    }
    let anchor: String = row.get(0);
    let n = tx
        .execute(
            "UPDATE ot.net_received_holders SET cancelled=true
         WHERE org_id=$1 AND net_id=$2 AND hub=$3 AND NOT cancelled",
            &[&org, &mid, &hub],
        )
        .await?;
    if n == 0 || row.get::<_, bool>(2) {
        return Ok(None);
    }
    // a hub that was removed from the organization says nothing more of its copy
    let other = tx
        .query_opt(
            &format!("SELECT h.hub,h.address,h.thread_ref,h.files FROM ot.net_received_holders h
         WHERE h.org_id=$1 AND h.net_id=$2 AND NOT h.cancelled AND {} ORDER BY h.fetched_at,h.hub LIMIT 1", super::listed("h")),
            &[&org, &mid],
        )
        .await?;
    let Some(other) = other else {
        return Ok(Some(anchor));
    };
    if hub == anchor && !row.get::<_, bool>(1) {
        // The original source went away before publication.
        replaced.extend(restage(e, tx, org, slug, mid, hub, &other).await?);
    }
    Ok(None)
}

/// A hub that is just back can hear of an unsend only from the sender's app, which must reach it first. A message
/// already taken back on another hub is not asked for there before this much of the connection has passed
/// (@coordinator-opus 2026-12-22 m0b2c4c73f5f6). Known limit: with the sender's app closed, it is still delivered.
const UNSEND_GRACE: std::time::Duration = std::time::Duration::from_secs(60);

#[nolog]
fn heard_out(e: &Engine, org: i64, hub: &str) -> bool {
    e.net.status.pin().get(&(org, hub.to_owned())).and_then(|s| s.since).is_some_and(|at| at.elapsed() >= UNSEND_GRACE)
}

/// Fixtures: this connection began longer ago than `UNSEND_GRACE`.
#[cfg(test)]
#[nolog]
pub(super) fn long_connected(e: &Engine, org: i64, hub: &str) {
    let since = Some(std::time::Instant::now() - UNSEND_GRACE);
    e.net.status.pin().insert((org, hub.to_owned()), super::Status { connected: true, since, ..Default::default() });
}

/// Unread mail its sender took back on one hub, while another hub's copy may still stand (`claim_batch` holds it
/// back). Once every other copy is on a hub that was removed, it is withdrawn; when one of those hubs can be asked
/// again, its agent is woken to ask: once for each connection, then every few minutes.
#[nolog]
pub(super) async fn held_back(e: &std::sync::Arc<Engine>) -> Result<()> {
    const AGAIN: std::time::Duration = std::time::Duration::from_secs(300);
    let orgs: Vec<i64> = e.net.parts.load().iter().map(|p| p.org_id).collect();
    let rows = e
        .db
        .get()
        .await?
        .query(
            &format!("SELECT m.id,m.org_id,m.recipient_agent_id,m.net_id,
                    COALESCE((SELECT jsonb_agg(jsonb_build_array(h.hub,h.address)) FROM ot.net_received_holders h
                      WHERE h.org_id=m.org_id AND h.net_id=m.net_id AND NOT h.cancelled AND {}),'[]')
               FROM ot.mail m JOIN ot.net_received r ON r.org_id=m.org_id AND r.net_id=m.net_id
              WHERE m.org_id=ANY($1) AND m.state='pending' AND m.net_id IS NOT NULL AND r.read_at IS NULL
                AND EXISTS (SELECT 1 FROM ot.net_received_holders c WHERE c.org_id=m.org_id AND c.net_id=m.net_id AND c.cancelled)", super::listed("h")),
            &[&orgs],
        )
        .await?;
    let asked = &e.net.payload.held;
    asked.lock().unwrap_or_else(|p| p.into_inner()).retain(|(mail, _), _| rows.iter().any(|r| r.get::<_, i64>(0) == *mail));
    for r in rows {
        let (mail, org, agent, mid): (i64, i64, Option<i64>, String) = (r.get(0), r.get(1), r.get(2), r.get(3));
        let left: Value = r.get(4);
        let left = left.as_array().map(Vec::as_slice).unwrap_or_default();
        if left.is_empty() {
            orginbox::withdraw_abandoned(e, org, &mid).await?;
            continue;
        }
        let epoch = left.iter().find_map(|h| {
            let (hub, address) = (h[0].as_str()?, h[1].as_str()?);
            let session = e.net.parts.load().iter().find(|p| p.org_id == org).and_then(|p| payload::capture(e, p, hub, address))?;
            (!super::backed_off(e, address) && heard_out(e, org, hub)).then_some(session.epoch)
        });
        let (Some(epoch), Some(agent)) = (epoch, agent) else { continue };
        let now = std::time::Instant::now();
        let due = {
            let mut asked = asked.lock().unwrap_or_else(|p| p.into_inner());
            let due = asked.get(&(mail, epoch)).is_none_or(|at| now.duration_since(*at) >= AGAIN);
            if due { asked.insert((mail, epoch), now); }
            due
        };
        if due { crate::runtime::wake(e, org, agent); }
    }
    Ok(())
}

/// Every copy of an unread message is withdrawn or on a hub that was removed, and at least one was withdrawn:
/// the message goes too. Returns the hub its inbox row names.
#[nolog]
pub(crate) async fn abandoned(tx: &Transaction<'_>, org: i64, mid: &str) -> Result<Option<String>> {
    let anchor: Option<String> = tx
        .query_opt(
            &format!("SELECT m.anchor FROM ot.net_received m WHERE m.org_id=$1 AND m.net_id=$2 AND m.read_at IS NULL
                AND EXISTS (SELECT 1 FROM ot.net_received_holders c WHERE c.org_id=m.org_id AND c.net_id=m.net_id AND c.cancelled)
                AND NOT EXISTS (SELECT 1 FROM ot.net_received_holders h WHERE h.org_id=m.org_id AND h.net_id=m.net_id AND NOT h.cancelled AND {})", super::listed("h")),
            &[&org, &mid],
        )
        .await?
        .map(|r| r.get(0));
    if anchor.is_some() {
        tx.execute("UPDATE ot.net_received_holders SET cancelled=true WHERE org_id=$1 AND net_id=$2 AND NOT cancelled", &[&org, &mid]).await?;
    }
    Ok(anchor)
}

/// Rebuild an unpublished message's download plan with another holder's handles
/// (`other`: hub, address, thread_ref, files), never the old offsets or old file
/// paths. Returns the retired stage; its worker and files are the caller's to stop
/// and clean after the commit.
#[nolog]
async fn restage(
    e: &Engine,
    tx: &Transaction<'_>,
    org: i64,
    slug: &str,
    mid: &str,
    hub: &str,
    other: &tokio_postgres::Row,
) -> Result<Option<String>> {
    let next: String = other.get(0);
    let Some(stage) = tx
        .query_opt(
            "DELETE FROM ot.net_incoming WHERE org_id=$1 AND net_id=$2 AND hub=$3
             AND state IN ('queued','retry_wait','failed','downloading','delivering','cancelled')
             RETURNING envelope,id,state,cancelled_by,error,created_at",
            &[&org, &mid, &hub],
        )
        .await?
    else {
        return Ok(None);
    };
    let old: String = stage.get(1);
    let mut envelope: Value = stage.get(0);
    let source = other.get::<_, Option<Value>>(3).unwrap_or(Value::Null);
    if source.is_object() {
        // This holder may expose a different preview, full-body
        // locator, thread reference and file handles. Start at zero.
        ensure!(source["v"] == 1 && source["envelope"]["id"] == mid);
        envelope = source["envelope"].clone();
    } else {
        envelope["attachments"] = source;
        envelope["thread_ref"] = Value::from(other.get::<_, Option<String>>(2));
    }
    incoming::enqueue(e, tx, org, slug, &next, other.get(1), &envelope).await?;
    // The sender's later messages still wait for this one.
    let new: String = tx
        .query_one(
            "UPDATE ot.net_incoming SET created_at=$4 WHERE org_id=$1 AND net_id=$2 AND hub=$3 AND state='queued' RETURNING id",
            &[&org, &mid, &next, &stage.get::<_, chrono::DateTime<chrono::Utc>>(5)],
        )
        .await?
        .get(0);
    if stage.get::<_, &str>(2) == "cancelled" {
        // A local pause belongs to the message. Move it atomically
        // with the anchor, using a new ID so the retired writer and
        // its cleanup cannot race the replacement's files or Retry.
        tx.execute(
            "UPDATE ot.net_incoming SET state='cancelled',cancelled_by=$2,error=$3 WHERE id=$1",
            &[&new, &stage.get::<_, Option<String>>(3), &stage.get::<_, Option<String>>(4)],
        )
        .await?;
        // A pending agent-cancel notice must resolve on the new ID.
        tx.execute(
            "UPDATE ot.net_transfer_failures SET message_key=$3,detail=jsonb_set(detail,'{transfer_id}',to_jsonb($3::text))
             WHERE org_id=$1 AND message_key=$2 AND NOT resolved",
            &[&org, &old, &new],
        )
        .await?;
    }
    tx.execute("UPDATE ot.net_received SET anchor=$3 WHERE org_id=$1 AND net_id=$2", &[&org, &mid, &next]).await?;
    Ok(Some(old))
}

/// Why a verified message is to be fetched from another hub that has it.
pub(super) enum Move {
    /// this hub could not give it
    Failed,
    /// this hub can't be asked now
    Away,
}

/// Fetch a verified message from the next hub that has it. False: there is none, and
/// the job stays as it is. A hub that failed is not tried again until somebody retries
/// the download; the files start again from zero, and are checked like the first time.
#[nolog]
pub(super) async fn next_holder(e: &Engine, job: &incoming::Job, why: Move) -> Result<bool> {
    let Some(org) = e.orgs.by_id(job.org) else { return Ok(false) };
    let mid = job.envelope["id"].as_str().unwrap_or_default();
    let mut c = e.db.get().await?;
    let tx = c.transaction().await?;
    orginbox::admit(&tx, &[job.org]).await?;
    let failed = matches!(why, Move::Failed);
    // still this job, unpublished and anchored here
    let mine = tx
        .query_opt(
            "SELECT 1 FROM ot.net_incoming n JOIN ot.net_received m ON m.org_id=n.org_id AND m.net_id=n.net_id AND m.anchor=n.hub
              WHERE n.id=$1 AND n.org_id=$2 AND n.hub=$3 AND m.published_at IS NULL
                AND (n.state IN ('queued','retry_wait') OR ($4 AND n.state IN ('downloading','failed'))) FOR UPDATE OF n",
            &[&job.id, &job.org, &job.hub, &failed],
        )
        .await?
        .is_some();
    if !mine {
        return Ok(false);
    }
    if failed {
        tx.execute("UPDATE ot.net_received_holders SET source_failed=true WHERE org_id=$1 AND net_id=$2 AND hub=$3", &[&job.org, &mid, &job.hub]).await?;
    }
    let others = tx
        .query(
            "SELECT hub,address,thread_ref,files FROM ot.net_received_holders
              WHERE org_id=$1 AND net_id=$2 AND hub<>$3 AND NOT cancelled AND NOT source_failed AND jsonb_typeof(files)='object'
              ORDER BY fetched_at,hub",
            &[&job.org, &mid, &job.hub],
        )
        .await?;
    let usable = |r: &tokio_postgres::Row| usable(e, job.org, r.get(0), r.get(1));
    let next = match others.iter().find(|r| usable(r)) {
        Some(r) => Some(r),
        // the only other hub is away as well: wait for it, unless this one may still come back
        None => others.first().filter(|_| failed),
    };
    let Some(next) = next else {
        tx.commit().await?;
        return Ok(false);
    };
    let old = restage(e, &tx, job.org, &org.slug, mid, &job.hub, next).await?;
    if let Some(old) = &old {
        super::failures::resolve(&tx, old, false).await?;
    }
    tx.commit().await?;
    drop(c);
    orginbox::clean_cancelled_stages(e, &org.slug, old.as_slice()).await;
    crate::changes::notify_id(e, job.org, vec![crate::changes::Change::OrgInbox]);
    kick(e);
    Ok(true)
}

/// Can this hub be asked for a verified message's files now?
#[nolog]
pub(super) fn usable(e: &Engine, org: i64, hub: &str, address: &str) -> bool {
    !super::backed_off(e, address)
        && e.net.parts.load().iter().any(|p| p.org_id == org && payload::capture(e, p, hub, address).is_some())
}

// Return a decision only for a verified inbound ID. Legacy candidates use
// the original per-anchor result. Resolve all IDs under the same 3 s window.
#[nolog]
pub(crate) async fn claim_batch(
    e: &Engine,
    org: i64,
    mut items: Vec<(String, String)>,
) -> Result<(
    std::collections::HashMap<(String, String), super::cancels::ClaimOutcome>,
    std::collections::HashMap<String, bool>,
)> {
    use super::cancels::{self, ClaimOutcome};
    use std::collections::{HashMap, HashSet};
    if items.is_empty() {
        return Ok((HashMap::new(), HashMap::new()));
    }
    let ids: Vec<_> = items.iter().map(|(mid, _)| mid.clone()).collect();
    let rows=e.db.get().await?.query(
 "SELECT m.net_id,m.anchor,m.to_owner,h.hub,h.address,h.instance,h.cancelled,m.read_at IS NOT NULL,h.files,m.from_owner
 FROM ot.net_received m JOIN ot.net_received_holders h USING(org_id,net_id)
 WHERE m.org_id=$1 AND m.net_id=ANY($2)",&[&org,&ids]).await?;
    let part = super::part_for_org(e, org).await;
    let mut decisions = HashMap::new();
    let mut tracked = HashMap::new();
    let mut anchors = HashMap::new();
    let wanted: HashSet<_> = items.iter().cloned().collect();
    let unsent: HashSet<String> = rows.iter().filter(|r| r.get::<_, bool>(6)).map(|r| r.get(0)).collect();
    for row in rows {
        let mid: String = row.get(0);
        let anchor: String = row.get(1);
        decisions.insert(mid.clone(), false);
        if !wanted.contains(&(mid.clone(), anchor.clone())) {
            continue;
        }
        let hub: String = row.get(3);
        anchors.insert(mid.clone(), anchor);
        let Some(p) = part.as_ref() else { continue };
        let proof: Option<Value> = row.get(8);
        let origin = CancelOrigin {
            instance: row.get(5),
            recipient: row.get(2),
            epoch: payload::capture(e, p, &hub, row.get(4)).map(|s| s.epoch),
        };
        if !row.get::<_, bool>(6) && !row.get::<_, bool>(7)
            && owner(p) == origin.recipient && active(e, p, &hub, row.get(4), origin.instance)
            && (origin.epoch.is_some() || !proof.as_ref().is_some_and(Value::is_object))
            && payload::retained(e, p, &hub, row.get(4), &mid, row.get(9), proof.as_ref())
            && origin.current(e, org, &hub)
            && (!unsent.contains(&mid) || heard_out(e, org, &hub))
        {
            tracked.insert((mid, hub), origin);
        }
    }
    items.retain(|(mid, _)| !decisions.contains_key(mid));
    items.extend(tracked.keys().cloned());
    let mut outcomes = cancels::claim_reads(e, org, &items, part, &tracked).await;
    if decisions.is_empty() {
        return Ok((outcomes, decisions));
    }
    // Poll cancellations already commit on the exact holder under admit,
    // even if they raced the read. Never reinterpret the legacy ID cache.
    let mut taken_back = HashSet::new();
    for (key, origin) in &tracked {
        let (mid, hub) = key;
        if outcomes.get(key) == Some(&ClaimOutcome::Cancelled) {
            // The sender took it back. If that can't be written now, it is not shown either: the hub tells the
            // next connection of it again.
            if let Err(error) = orginbox::cancel_inbound_from(e, org, hub, mid, Some(origin)).await {
                tracing::warn!(org_id = org, hub = %hub, net_id = %mid, error = %format!("{error:#}"), "an unsend heard while reading waits for the hub to be back");
                taken_back.insert(mid.clone());
            }
        } else if !origin.current(e, org, hub) {
            // The connection was lost while it was asked: as if the hub had not answered.
            outcomes.insert(key.clone(), ClaimOutcome::Unreachable);
        }
    }
    // Never keep a DB transaction open across a hub request. A concurrent
    // tombstone or new holder wins according to the state under admission.
    let mut client = e.db.get().await?;
    let tx = client.transaction().await?;
    orginbox::admit(&tx, &[org]).await?;
    for (mid, anchor) in anchors {
        if taken_back.contains(&mid) {
            continue;
        }
        let holders=tx.query(
 "SELECT h.hub,h.cancelled,m.read_at IS NOT NULL FROM ot.net_received m JOIN ot.net_received_holders h USING(org_id,net_id)
 WHERE m.org_id=$1 AND m.net_id=$2 AND m.anchor=$3 AND m.published_at IS NOT NULL
 AND EXISTS(SELECT 1 FROM ot.org_inbox WHERE org_id=$1 AND dir='in' AND net_id=$2 AND hub=$3 AND set_aside_at IS NULL)",&[&org,&mid,&anchor]).await?;
        let mut cancelled = false;
        let mut claimed = Vec::new();
        if holders.is_empty() {
            continue;
        }
        if !holders[0].get::<_, bool>(2) {
            for h in holders {
                let hub: String = h.get(0);
                if h.get::<_, bool>(1) {
                    cancelled = true;
                } else if outcomes.get(&(mid.clone(), hub.clone())) == Some(&ClaimOutcome::Claimed)
                {
                    claimed.push(hub);
                }
            }
            // Uncertain survivors stay pending, not withdrawn. In the absence
            // of any cancellation retain the existing availability fallback.
            if cancelled && claimed.is_empty() {
                continue;
            }
            tx.execute(
                "UPDATE ot.net_received SET read_at=now() WHERE org_id=$1 AND net_id=$2",
                &[&org, &mid],
            )
            .await?;
            tx.execute(
                "UPDATE ot.net_received_holders SET read_at=now(),read_sent=(hub=ANY($3)),next_at=now()
                 WHERE org_id=$1 AND net_id=$2 AND NOT cancelled",
                &[&org,&mid,&claimed]).await?;
        }
        decisions.insert(mid, true);
    }
    tx.commit().await?;
    kick(e);
    Ok((outcomes, decisions))
}
