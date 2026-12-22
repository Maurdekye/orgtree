//! One thread on several mail hubs: what the organization still owes a hub
//! (`ot.hub_thread_owed`; docs/rust-engine/hub-threads.md section 17). A thread
//! made or written in here goes on every other multi-hub hub it shares with the
//! contact, and a close or reopen reaches a hub that was down once it's back.
use super::threads::{self, Said};
use super::*;
use crate::domain::hub_threads;
use orgtree_mailhub_routing::threads::{need, Kept, Need, Place};
use std::collections::HashMap;

/// The longest one pass waits: mail that follows goes out regardless.
const PASS: Duration = Duration::from_secs(5);
const CHANGED: &str = "the thread changed there in the meantime";

/// The thread was just made on hub `on`: every other hub of the organization owes a copy
/// until it is made there, or the hub turns out not to need one.
#[logged]
pub(crate) async fn made(engine: &Engine, org: i64, peer: &str, name: &str, on: &str) {
    let hubs: Vec<String> = engine
        .net
        .parts
        .load()
        .iter()
        .find(|p| p.org_id == org)
        .map(|p| p.hubs.iter().map(|(h, _)| h.clone()).filter(|h| h != on).collect())
        .unwrap_or_default();
    if hubs.is_empty() {
        return;
    }
    let kept = async {
        engine
            .db
            .get()
            .await?
            .execute(
                "INSERT INTO ot.hub_thread_owed (org_id, hub, peer, name, kind, thread_of)
                 SELECT t.org_id, h, t.peer, t.name, 'make', t.thread_of FROM ot.hub_threads t, unnest($5::text[]) h
                  WHERE t.org_id = $1 AND t.peer = $2 AND t.name = $3 AND t.hub = $4 AND t.thread_of <> ''
                 ON CONFLICT (org_id, peer, name, hub, kind) DO UPDATE
                    SET thread_of = EXCLUDED.thread_of, op = EXCLUDED.op, tries = 0, next_at = now(), last_err = NULL
                  WHERE hub_thread_owed.thread_of <> EXCLUDED.thread_of",
                &[&org, &peer, &name, &on, &hubs],
            )
            .await?;
        Ok::<_, anyhow::Error>(())
    }
    .await;
    match kept {
        Ok(()) => kick(engine),
        Err(e) => tracing::warn!(org_id = org, error = %format!("{e:#}"), "a new thread stays on one mail hub: its copies could not be noted"),
    }
}

/// The thread is `open` now on at least one hub. `hubs` could not be told and are told later;
/// what any hub was owed before is replaced by this decision, made at `decided`.
#[logged]
pub(super) async fn state(engine: &Engine, org: i64, peer: &str, name: &str, open: bool, decided: chrono::DateTime<chrono::Utc>, hubs: &[String]) -> Result<()> {
    let mut c = engine.db.get().await?;
    let tx = c.transaction().await?;
    tx.execute("DELETE FROM ot.hub_thread_owed WHERE org_id = $1 AND peer = $2 AND name = $3 AND kind = 'state'", &[&org, &peer, &name]).await?;
    tx.execute(
        "INSERT INTO ot.hub_thread_owed (org_id, hub, peer, name, kind, thread_of, open, decided_at)
         SELECT org_id, hub, peer, name, 'state', thread_of, $4, $6 FROM ot.hub_threads
          WHERE org_id = $1 AND peer = $2 AND name = $3 AND hub = ANY($5)",
        &[&org, &peer, &name, &open, &hubs, &decided],
    )
    .await?;
    tx.commit().await?;
    Ok(())
}

/// Somebody writes in the thread: every hub of the organization that doesn't hold it owes a
/// copy, also one that dropped its own. In the message's transaction, so the message never
/// leaves without it.
#[nolog]
pub(super) async fn written(tx: &tokio_postgres::Transaction<'_>, engine: &Engine, org: i64, peer: &str, name: &str) -> Result<()> {
    let hubs: Vec<String> =
        engine.net.parts.load().iter().find(|p| p.org_id == org).map(|p| p.hubs.iter().map(|(h, _)| h.clone()).collect()).unwrap_or_default();
    if hubs.len() < 2 {
        return Ok(());
    }
    tx.execute(
        "INSERT INTO ot.hub_thread_owed (org_id, hub, peer, name, kind, thread_of)
         SELECT $1, h, $2, $3, 'make', t.thread_of
           FROM (SELECT thread_of FROM ot.hub_threads WHERE org_id = $1 AND peer = $2 AND name = $3 AND hub_ref <> '' AND thread_of <> '' ORDER BY created_at NULLS LAST, hub LIMIT 1) t,
                unnest($4::text[]) h
          WHERE NOT EXISTS (SELECT 1 FROM ot.hub_threads x WHERE x.org_id = $1 AND x.peer = $2 AND x.name = $3 AND x.hub = h AND x.hub_ref <> '')
         ON CONFLICT (org_id, peer, name, hub, kind) DO UPDATE
            SET thread_of = EXCLUDED.thread_of, op = EXCLUDED.op, tries = 0, next_at = now(), last_err = NULL, refused = false
          WHERE hub_thread_owed.thread_of <> EXCLUDED.thread_of",
        &[&org, &peer, &name, &hubs],
    )
    .await?;
    Ok(())
}

/// The hubs that are still to get the thread. A message in it can be owed to them meanwhile.
#[nolog]
pub(super) async fn coming(engine: &Engine, org: i64, peer: &str, name: &str) -> Result<Vec<String>> {
    Ok(engine
        .db
        .get()
        .await?
        .query("SELECT hub FROM ot.hub_thread_owed WHERE org_id = $1 AND peer = $2 AND name = $3 AND kind = 'make' AND NOT refused", &[&org, &peer, &name])
        .await?
        .iter()
        .map(|r| r.get(0))
        .collect())
}

struct Owed {
    hub: String,
    address: String,
    peer: String,
    name: String,
    thread_of: String,
    op: String,
    /// Some: a close or reopen; None: make the thread there
    open: Option<bool>,
    decided_at: chrono::DateTime<chrono::Utc>,
    last_err: Option<String>,
    part: Part,
}

enum After {
    /// done, or it no longer applies
    Forget,
    Later(String),
    /// the hub's own no: asked again after a day
    Refused(String),
}

/// One hub's copy of the thread, as the catalog has it.
struct Held {
    hub: String,
    hub_ref: String,
    rev: i64,
    open: bool,
    /// on this machine's clock
    state_at: Option<chrono::DateTime<chrono::Utc>>,
    owner: Option<String>,
    pictured: bool,
}

/// Do what is owed to every hub that can be reached now.
#[logged]
pub(super) async fn drain(engine: &Arc<Engine>, parts: &[Part]) {
    match tokio::time::timeout(PASS, pass(engine, parts)).await {
        Ok(Ok(())) | Err(_) => {}
        Ok(Err(e)) => tracing::warn!(error = %format!("{e:#}"), "what is owed to mail hubs about threads could not be read"),
    }
}

#[nolog]
async fn pass(engine: &Arc<Engine>, parts: &[Part]) -> Result<()> {
    use futures::FutureExt;
    let orgs: Vec<i64> = parts.iter().map(|p| p.org_id).collect();
    let c = engine.db.get().await?;
    // a hub removed from the organization is owed nothing; one that is only switched off still is
    c.execute(
        &format!("DELETE FROM ot.hub_thread_owed w WHERE w.org_id = ANY($1) AND NOT {}", listed("w")),
        &[&orgs],
    )
    .await?;
    // chosen before the limit: what a hub that is away is owed never hides what another one can be told
    let (mut ready_orgs, mut ready_hubs): (Vec<i64>, Vec<String>) = (Vec::new(), Vec::new());
    for p in parts {
        for (hub, address) in &p.hubs {
            if p.registered.contains(hub) && connected(engine, p.org_id, hub) && !backed_off(engine, address) && engine.net.tokens.hold_for(address).is_none() {
                ready_orgs.push(p.org_id);
                ready_hubs.push(hub.clone());
            }
        }
    }
    let rows = c
        .query(
            "SELECT w.org_id, w.hub, w.peer, w.name, w.thread_of, w.op, w.open, w.decided_at, w.last_err FROM ot.hub_thread_owed w
               JOIN unnest($1::bigint[],$2::text[]) AS ready(org,hub) ON ready.org=w.org_id AND ready.hub=w.hub
              WHERE w.next_at <= now() ORDER BY w.decided_at LIMIT 100",
            &[&ready_orgs, &ready_hubs],
        )
        .await?;
    let due: Vec<Owed> = rows.iter().filter_map(|r| {
        let (org, hub): (i64, String) = (r.get(0), r.get(1));
        let part = parts.iter().find(|p| p.org_id == org)?.clone();
        let address = part.hubs.iter().find(|(h, _)| *h == hub)?.1.clone();
        Some(Owed { hub, address, peer: r.get(2), name: r.get(3), thread_of: r.get(4), op: r.get(5), open: r.get(6), decided_at: r.get(7), last_err: r.get(8), part })
    })
    .collect();
    drop(c);
    let mut hubs = Vec::new();
    for due in by_hub(due.into_iter().map(|o| (o.address.clone(), o))) {
        hubs.push(to_one_hub(engine, due).boxed());
    }
    futures::future::join_all(hubs).await;
    Ok(())
}

/// What one hub is owed, a few at a time.
#[nolog]
async fn to_one_hub(engine: &Arc<Engine>, due: Vec<Owed>) {
    use futures::StreamExt;
    futures::stream::iter(due)
        .for_each_concurrent(8, |o| async move {
            // what was asked before found this hub away: no try of this one
            if backed_off(engine, &o.address) || engine.net.tokens.hold_for(&o.address).is_some() {
                return;
            }
            if let Err(e) = one(engine, &o).await {
                tracing::warn!(org_id = o.part.org_id, hub = %o.hub, error = %format!("{e:#}"), "a mail hub is still owed a thread change");
            }
        })
        .await;
}

#[nolog]
async fn one(engine: &Arc<Engine>, o: &Owed) -> Result<()> {
    let org = o.part.org_id;
    let kind = if o.open.is_some() { "state" } else { "make" };
    // the next try is set before the hub is asked, so one that never answers can't hold up every pass
    let mine = engine
        .db
        .get()
        .await?
        .execute(
            "UPDATE ot.hub_thread_owed SET tries = tries + 1, next_at = now() + make_interval(secs => least(300, 5 * power(2, least(tries, 6))))
              WHERE org_id = $1 AND hub = $2 AND peer = $3 AND name = $4 AND kind = $5 AND op = $6",
            &[&org, &o.hub, &o.peer, &o.name, &kind, &o.op],
        )
        .await?;
    if mine != 1 {
        return Ok(());
    }
    let held = held(engine, o).await?;
    let after = match o.open {
        Some(open) => tell(engine, o, open, &held).await?,
        None => make(engine, o, &held).await?,
    };
    let (gone, why, refused) = match after {
        After::Forget => (true, None, false),
        After::Later(why) => (false, Some(crate::util::gist(&why, 200)), false),
        After::Refused(why) => (false, Some(crate::util::gist(&why, 200)), true),
    };
    // `op` differs when somebody decided again meanwhile: that row stays as it is
    let c = engine.db.get().await?;
    let key: [&(dyn tokio_postgres::types::ToSql + Sync); 6] = [&org, &o.hub, &o.peer, &o.name, &kind, &o.op];
    if gone {
        c.execute("DELETE FROM ot.hub_thread_owed WHERE org_id = $1 AND hub = $2 AND peer = $3 AND name = $4 AND kind = $5 AND op = $6", &key).await?;
    } else {
        c.execute(
            "UPDATE ot.hub_thread_owed SET last_err = $7, refused = $8, next_at = CASE WHEN $8 THEN now() + interval '1 day' ELSE next_at END WHERE org_id = $1 AND hub = $2 AND peer = $3 AND name = $4 AND kind = $5 AND op = $6",
            &[&org, &o.hub, &o.peer, &o.name, &kind, &o.op, &why, &refused],
        )
        .await?;
    }
    Ok(())
}

/// Every hub's copy of the very thread that is owed; none once it is gone everywhere.
#[nolog]
async fn held(engine: &Engine, o: &Owed) -> Result<Vec<Held>> {
    let org = o.part.org_id;
    let c = engine.db.get().await?;
    let saved: Value = c.query_one("SELECT coalesce(net->'hub_clock_offsets', '{}'::jsonb) FROM ot.orgs WHERE id = $1", &[&org]).await?.get(0);
    let mut offsets: HashMap<String, i64> = saved.as_object().into_iter().flatten().filter_map(|(h, v)| Some((h.clone(), v.as_i64()?))).collect();
    offsets.extend(clock_offsets_for_org(engine, org));
    let rows = c
        .query(
            "SELECT hub, hub_ref, rev, open, state_at, peer_owner, coalesce(picture_meta->>'sha256', '') <> ''
               FROM ot.hub_threads WHERE org_id = $1 AND peer = $2 AND name = $3 AND thread_of = $4 AND hub_ref <> ''",
            &[&org, &o.peer, &o.name, &o.thread_of],
        )
        .await?;
    let address = o.peer.trim_start_matches("@net:");
    Ok(rows
        .iter()
        .map(|r| {
            let hub: String = r.get(0);
            let owner = r.get::<_, Option<String>>(5).or_else(|| {
                let at = &o.part.hubs.iter().find(|(h, _)| *h == hub)?.1;
                payload::owner_at(engine, at, address)
            });
            Held { state_at: hub_threads::normalized_state_at(&hub, r.get(4), &offsets), hub_ref: r.get(1), rev: r.get(2), open: r.get(3), pictured: r.get(6), owner, hub }
        })
        .collect())
}

/// Close or reopen the hub's copy, unless something newer happened to the thread anywhere.
#[nolog]
async fn tell(engine: &Arc<Engine>, o: &Owed, open: bool, held: &[Held]) -> Result<After> {
    let Some(mine) = held.iter().find(|h| h.hub == o.hub) else { return Ok(After::Forget) };
    let newer = held.iter().any(|h| h.open != open && h.state_at.is_some_and(|at| at > o.decided_at));
    if mine.open == open || newer {
        return Ok(After::Forget);
    }
    Ok(match threads::say_state(engine, &o.part, &o.hub, &o.address, &o.peer, &o.name, &mine.hub_ref, mine.rev, open, o.decided_at).await? {
        Said::Done | Said::Gone | Said::Refused(_) => After::Forget,
        // its state is in the catalog now, and the next pass judges by it. An older hub says this of a revision
        // that is only stale here; a second time, something newer than this decision happened there
        Said::Changed(_) if o.last_err.as_deref() == Some(CHANGED) => After::Forget,
        Said::Changed(_) => After::Later(CHANGED.into()),
        Said::Later(why) => After::Later(why),
    })
}

/// Make the hub's copy of the thread, unless it can't or needn't be there.
#[nolog]
async fn make(engine: &Arc<Engine>, o: &Owed, held: &[Held]) -> Result<After> {
    let org = o.part.org_id;
    let address = o.peer.trim_start_matches("@net:");
    let listed = engine.net.rosters.pin().contains_key(&o.address);
    let owner = payload::owner_at(engine, &o.address, address);
    // a hub whose roster hasn't arrived hasn't answered yet
    let able = presence::hub_features_known(engine, org, &o.hub, &o.address).await.map(|f| f.threads && f.message_copies).filter(|able| listed || !able);
    let mut places: Vec<Place<'_>> = held
        .iter()
        .map(|h| Place { hub: &h.hub, able: Some(true), owner: h.owner.as_deref(), copy: Some(Kept { open: h.open, state_at_ms: h.state_at.map(|t| t.timestamp_millis()) }) })
        .collect();
    if !held.iter().any(|h| h.hub == o.hub) {
        places.push(Place { hub: &o.hub, able, owner: owner.as_deref(), copy: None });
    }
    match need(&o.hub, &places) {
        Need::Nothing => return Ok(After::Forget),
        Need::Wait => return Ok(After::Later("the hub or the thread isn't ready".into())),
        Need::Make => {}
    }
    let since = held.iter().filter_map(|h| h.state_at).max();
    match threads::create(engine, org, &o.peer, &o.name, &o.hub, &o.op, true, since).await {
        Ok(threads::Created::Made(_) | threads::Created::Exists(_)) => {}
        Ok(threads::Created::Unknown(why)) => return Ok(After::Later(why)),
        // the hub's own no: a block, or as many threads as it keeps for two addresses
        Err(e) if e.downcast_ref::<crate::domain::UserError>().is_some() => {
            tracing::info!(org_id = org, hub = %o.hub, why = %e, "a mail hub took no copy of a thread");
            return Ok(After::Refused(e.to_string()));
        }
        Err(e) => return Err(e),
    }
    let now = self::held(engine, o).await?;
    let others = || now.iter().filter(|h| h.hub != o.hub);
    // closed while the copy was made: a new copy is open, so it is closed too
    let last = others().filter_map(|h| h.state_at).max();
    if others().next().is_some() && !others().any(|h| h.open && h.state_at == last) {
        // dated by the close itself; a hub that dated the copy by its making gets a close as new as that
        let own = now.iter().find(|h| h.hub == o.hub).and_then(|h| h.state_at);
        close_copy(engine, o, last.max(own)).await?;
    }
    if others().any(|h| h.pictured) {
        if let Err(e) = threads::copy_picture(engine, &o.part, &o.hub, &o.address, &o.peer, &o.name).await {
            tracing::warn!(org_id = org, hub = %o.hub, error = %format!("{e:#}"), "a thread's copy has no picture on this hub");
        }
    }
    Ok(After::Forget)
}

#[nolog]
async fn close_copy(engine: &Engine, o: &Owed, decided: Option<chrono::DateTime<chrono::Utc>>) -> Result<()> {
    engine
        .db
        .get()
        .await?
        .execute(
            "INSERT INTO ot.hub_thread_owed (org_id, hub, peer, name, kind, thread_of, open, decided_at) VALUES ($1, $2, $3, $4, 'state', $5, false, coalesce($6, now()))
             ON CONFLICT (org_id, peer, name, hub, kind) DO NOTHING",
            &[&o.part.org_id, &o.hub, &o.peer, &o.name, &o.thread_of, &decided],
        )
        .await?;
    Ok(())
}
