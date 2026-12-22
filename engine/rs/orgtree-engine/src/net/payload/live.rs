//! Live sessions. A hub's signing key is remembered the first time this
//! organization is connected to that hub instance (coordinator decision
//! 2026-12-21 m7d8731b3f91a, on multi-hub-routing-r4 section 6: the key is
//! advertised on authenticated health and pinned per known instance).
//!
//! - The key comes only from the hub's own `/healthz` answer on a connection
//!   the organization is registered on. A message, a receipt or another hub
//!   never supplies one.
//! - A later key needs the remembered key's endorsement (`Keys::negotiated`).
//!   Anything else leaves the remembered key as it is and closes the session:
//!   that hub's mail then arrives as ordinary single-hub mail (`verifiable`).
//! - Removing the hub from the organization forgets its keys (`forget_removed`).
use super::*;

/// The most one copy may hold here, whatever its hub allows.
const CEILING: u64 = (1 << 53) - 1;

/// A health answer that offers copies, and the credential it was asked with.
pub(super) struct Offer {
    health: Value,
    credential: Option<[u8; 32]>,
}

/// A hub's health answer, read with `credential` on this connection. Called
/// after its features and instance are published (`presence`). The answer may
/// come before the organization is registered there (registering reads the
/// features too), so what it offers is kept for the poller (`open`).
#[nolog]
pub(in crate::net) async fn observe(
    e: &Engine,
    org: i64,
    hub: &str,
    address: &str,
    health: &Value,
    credential: Option<[u8; 32]>,
) {
    let slot = (org, hub.to_owned());
    let offered = ["message_copies_v1", "route_facts_v1"]
        .iter()
        .all(|f| health["features"].as_array().is_some_and(|l| l.iter().any(|v| v == f)));
    if !offered {
        e.net.payload.sessions.pin().remove(&slot);
        e.net.payload.offers.pin().remove(&slot);
        if let Err(error) = routes::forget(e, org, hub).await {
            tracing::warn!(org_id = org, hub = %address, error = %format!("{error:#}"), "who had a device on this hub could not be forgotten");
        }
        return;
    }
    e.net.payload.offers.pin().insert(slot, Arc::new(Offer { health: health.clone(), credential }));
    let part = e.net.parts.load().iter().find(|p| p.org_id == org).cloned();
    if let Some(p) = part {
        open(e, &p, hub, address).await;
    }
}

/// The hub's answer itself is not accepted: a wrong key, or no proper answer. Any other failure is a passing one.
#[derive(Debug)]
struct Refused;

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("refused")
    }
}

/// Take up what the hub last offered, once the organization is registered on
/// that very instance with the credential the offer was read with. The poller
/// asks before each poll; an offer is taken up, or refused, once. After a passing error (the database, a
/// connection that changed) it is kept for the next poll, and an open session goes on: without one the hub
/// would count as an ordinary one, and a device only it reaches would miss messages for good.
#[nolog]
pub(in crate::net) async fn open(e: &Engine, p: &Part, hub: &str, address: &str) {
    let slot = (p.org_id, hub.to_owned());
    let Some(offer) = e.net.payload.offers.pin().get(&slot).cloned() else { return };
    let registered = offer.health["hub_id"].as_str().and_then(|s| uuid::Uuid::parse_str(s).ok()).is_none_or(|i| receiver::active(e, p, hub, address, i));
    if !registered || offer.credential != e.net.tokens.token_fingerprint(e, address) || e.net.tokens.is_held(address) {
        return;
    }
    e.net.payload.offers.pin().remove(&slot);
    match bind(e, p, hub, address, &offer.health, offer.credential).await {
        Ok(()) => {}
        Err(error) if error.downcast_ref::<Refused>().is_none() => {
            // a newer offer that came meanwhile stands
            e.net.payload.offers.pin().get_or_insert(slot, offer);
            tracing::warn!(org = %p.slug, hub = %address, error = %format!("{error:#}"), "the session with this hub could not be opened yet; the next poll tries again");
        }
        Err(error) => {
            e.net.payload.sessions.pin().remove(&slot);
            tracing::warn!(org = %p.slug, hub = %address, error = %format!("{error:#}"),
                "this hub's signing key was not accepted; its mail is taken as single-hub mail");
        }
    }
}

#[nolog]
async fn bind(e: &Engine, p: &Part, hub: &str, address: &str, health: &Value, credential: Option<[u8; 32]>) -> Result<()> {
    let id = text(health, "hub_id").context(Refused)?;
    let instance = uuid::Uuid::parse_str(id).context(Refused)?;
    if instance.is_nil() || instance.to_string() != id {
        return Err(anyhow::anyhow!("bad hub id").context(Refused));
    }
    ensure!(receiver::active(e, p, hub, address, instance), "not connected to this hub instance");
    let client = e.db.get().await?;
    let saved: Option<Value> = client
        .query_opt("SELECT keys FROM ot.net_hub_keys WHERE org_id=$1 AND hub=$2 AND instance=$3", &[&p.org_id, &hub, &instance])
        .await?
        .map(|r| r.get(0));
    if saved.is_none() {
        // A rebuilt hub is another hub: the earlier instance keeps its own keys,
        // and nothing this one signs counts for it.
        for r in client.query("SELECT instance FROM ot.net_hub_keys WHERE org_id=$1 AND hub=$2", &[&p.org_id, &hub]).await? {
            tracing::warn!(org = %p.slug, hub = %address, old = %r.get::<_, uuid::Uuid>(0), new = %instance, "this address now answers as another mail hub instance; it is remembered as a new hub");
        }
    }
    let known = match &saved {
        Some(keys) => trust::Keys::restore(instance, keys).context(Refused)?,
        None => trust::Keys::first(instance, &health["route_key"]).context(Refused)?,
    };
    let (keys, limit) = known.negotiated(health, credential, CEILING).context(Refused)?;
    let now = keys.stored();
    if saved.as_ref() != Some(&now) {
        // Two reads may race: never drop or replace a key already saved.
        let wrote = client
            .execute(
                "INSERT INTO ot.net_hub_keys AS k (org_id,hub,instance,keys,accepted) VALUES ($1,$2,$3,$4,'first_use')
                 ON CONFLICT (org_id,hub,instance) DO UPDATE SET keys=EXCLUDED.keys, changed_at=now()
                 WHERE EXCLUDED.keys @> k.keys",
                &[&p.org_id, &hub, &instance, &now],
            )
            .await?;
        ensure!(wrote == 1, "another key was saved for this hub");
    }
    ensure!(receiver::active(e, p, hub, address, instance), "the hub connection changed");
    let lists = |f: &str| health["features"].as_array().is_some_and(|l| l.iter().any(|v| v == f));
    // An unchanged session keeps its epoch: cancel cursors and holders are bound to it.
    if capture(e, p, hub, address).is_some_and(|old| {
        old.keys == keys
            && old.limit == limit
            && old.route.is_some() == lists("device_routes_v1")
            && old.route.as_ref().is_none_or(|r| r.push == lists("push_ids_v1"))
    }) {
        return Ok(());
    }
    let recipient = receiver::owner(p);
    let route = if lists("device_routes_v1") {
        let (nonce, generation) = routes::number(&**client, p.org_id, &recipient).await?;
        Some(RouteId { nonce, generation, push: lists("push_ids_v1") })
    } else {
        None
    };
    let session = Session {
        epoch: uuid::Uuid::new_v4(),
        org: p.org_id,
        hub: hub.into(),
        address: address.into(),
        recipient,
        keys,
        credential,
        limit,
        route,
    };
    e.net.payload.sessions.pin().insert((p.org_id, hub.to_owned()), Arc::new(session));
    Ok(())
}

/// May this message go through the verified path? When its proof does not hold
/// up (or its hub has no session at all) it is ordinary mail of the hub that delivered
/// it, which the message ID still keeps to one entry.
#[nolog]
pub(in crate::net) fn verifiable(s: &Session, p: &Part, poll: &Value, m: &Value) -> bool {
    marked(m)
        && poll["roster"]
            .as_array()
            .is_some_and(|roster| envelope::inspect(&s.keys, s.limit, &p.net_slug, &s.recipient, roster, m).is_ok())
}

/// Tell each hub with a session that this organization shows a message once,
/// whichever hubs bring it (`receiver_dedup_v1`, multi-hub-v1 section 2).
#[nolog]
pub(in crate::net) fn attach_poll(members: &[(Part, String)], sessions: &[Option<Arc<Session>>], ask: &mut Option<Value>) {
    let safe: serde_json::Map<String, Value> =
        members.iter().zip(sessions).filter(|(_, s)| s.is_some()).map(|((p, _), _)| (p.net_slug.clone(), json!(true))).collect();
    if !safe.is_empty() {
        ask.get_or_insert_with(|| json!({}))["receiver_dedup_v1"] = Value::Object(safe);
    }
}

/// The organization's hub list was saved: a hub that is not in it any more is
/// forgotten, so adding it again starts with the key it has then.
#[nolog]
pub(in crate::net) async fn forget_removed(c: &impl tokio_postgres::GenericClient, org: i64) -> Result<()> {
    c.execute(
        "DELETE FROM ot.net_hub_keys k USING ot.orgs o WHERE o.id=$1 AND k.org_id=$1
          AND NOT EXISTS (SELECT 1 FROM jsonb_array_elements(CASE WHEN jsonb_typeof(o.net->'hubs')='array' THEN o.net->'hubs' ELSE '[]' END) h
                           WHERE h->>'id' = k.hub)",
        &[&org],
    )
    .await?;
    c.execute(&format!("DELETE FROM ot.net_contact_hubs n WHERE n.org_id=$1 AND NOT {}", listed("n")), &[&org]).await?;
    Ok(())
}
