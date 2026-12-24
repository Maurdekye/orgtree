//! One message through several mail hubs. The planner (`payload::routes`)
//! chooses the hubs; each gets the same message under the same ID with its own
//! signed-copy request, kept in `ot.net_sent_legs` before anything is sent.
//! The message counts as sent when the first hub accepts it; the other legs go
//! on by themselves, also to a hub that was down and comes back within seven days.
//! Files are uploaded to each chosen hub (`ot.net_leg_files`, by the transfer
//! worker); a leg is sent once its hub has them all.
use super::*;
use orgtree_mailhub_routing::sender::OPEN_LEGS;
use orgtree_mailhub_routing::wire::{file_name, sha256, Content, FileDigest};
use payload::routes::Leg;

/// A leg a hub never took is given up after this long.
const KEEP: &str = "7 days";
/// Files up to this many bytes together go to every hub at once. Larger ones go to one
/// hub first, so that a slow connection is not shared before the message is sent.
const AT_ONCE: u64 = 8 * 1024 * 1024;

/// A file of a queued message, under the name every hub stores it as.
pub(super) struct Sent {
    no: i32,
    name: String,
    bytes: u64,
    sha: String,
}

pub(super) enum Files {
    Ready(Vec<Sent>),
    /// their hashes are being worked out; the message is looked at again after that
    Wait,
    /// one of them is held or failed; the message waits for the person
    Held(String),
    /// they can't be sent as copies: one is only on a hub, or can't be read
    No,
}

/// The files of a queued message, for its signed content.
#[nolog]
pub(super) async fn files(engine: &Arc<Engine>, row: i64, attached: usize) -> Result<Files> {
    if attached == 0 {
        return Ok(Files::Ready(Vec::new()));
    }
    let rows = engine
        .db
        .get()
        .await?
        .query("SELECT id,file_no,state,source,total,sha256,error FROM ot.net_transfers WHERE inbox_id=$1 ORDER BY file_no", &[&row])
        .await?;
    if rows.len() != attached {
        return Ok(Files::No);
    }
    if let Some(r) = rows.iter().find(|r| matches!(r.get(2), "failed" | "cancelled" | "paused")) {
        // it stays unbound, so that it can still go through several hubs when it is taken up again
        return Ok(Files::Held(r.get::<_, Option<String>>(6).unwrap_or_else(|| "attachment transfer is held; retry or remove the file".into())));
    }
    let (mut ready, mut unread) = (Vec::new(), Vec::new());
    for r in rows.iter().filter(|r| r.get::<_, &str>(2) != "removed") {
        let source: Value = r.get(3);
        let total: i64 = r.get(4);
        let (Some(path), "queued") = (source["path"].as_str(), r.get::<_, &str>(2)) else { return Ok(Files::No) };
        if source["hub_id"].is_string() {
            return Ok(Files::No);
        }
        match r.get::<_, Option<String>>(5) {
            Some(sha) => ready.push(Sent { no: r.get(1), name: file_name(source["name"].as_str().unwrap_or("file")), bytes: total as u64, sha }),
            None => unread.push((r.get::<_, String>(0), path.to_owned(), total as u64)),
        }
    }
    if ready.len() + unread.len() > 10 {
        return Ok(Files::No);
    }
    if unread.is_empty() {
        return Ok(Files::Ready(ready));
    }
    match engine.net.payload.hashing.lock().unwrap_or_else(|p| p.into_inner()).entry(row) {
        std::collections::hash_map::Entry::Occupied(x) => return Ok(if *x.get() { Files::Wait } else { Files::No }),
        std::collections::hash_map::Entry::Vacant(x) => x.insert(true),
    };
    let e = engine.clone();
    tokio::spawn(async move {
        let done = hash(&e, unread).await;
        let mut hashing = e.net.payload.hashing.lock().unwrap_or_else(|p| p.into_inner());
        match done {
            Ok(()) => hashing.remove(&row),
            // it goes through one hub, whose upload says what is wrong with the file
            Err(_) => hashing.insert(row, false),
        };
        drop(hashing);
        kick(&e);
    });
    Ok(Files::Wait)
}

#[nolog]
async fn hash(e: &Engine, unread: Vec<(String, String, u64)>) -> Result<()> {
    for (id, path, bytes) in unread {
        let sha = transfers::digest(std::path::Path::new(&path), bytes).await?;
        e.db.get().await?.execute("UPDATE ot.net_transfers SET sha256=$2 WHERE id=$1 AND sha256 IS NULL", &[&id, &sha]).await?;
    }
    Ok(())
}

/// The request for each chosen hub, or None when the message cannot be sent as
/// signed copies (it then goes through one hub).
#[nolog]
fn requests(base: &Value, legs: &[&Leg], thread: Option<&str>, refs: &serde_json::Map<String, Value>, files: &[Sent]) -> Option<Vec<Value>> {
    let text = |k: &str| base[k].as_str();
    let conversation = thread.map_or_else(|| "main".to_string(), |t| format!("thread:{t}"));
    let first = legs.first()?;
    let files: Vec<_> = files.iter().map(|f| FileDigest { name: &f.name, bytes: f.bytes, sha256: &f.sha }).collect();
    let digest = Content {
        id: text("id")?,
        from_owner: &first.from_owner,
        to_owner: &first.to_owner,
        conversation: &conversation,
        sent_at: text("sent_at")?,
        kind: text("kind"),
        thread_id: None,
        reply_to: text("reply_to"),
        meta: &base["meta"],
        body_sha256: &sha256(text("body")?.as_bytes()),
        files: &files,
    }
    .digest()
    .ok()?;
    legs.iter()
        .map(|l| {
            let mut m = base.clone();
            if thread.is_some() {
                match refs.get(&l.hub).and_then(Value::as_str).filter(|r| !r.is_empty()) {
                    Some(id) => m["thread_ref"] = json!(id),
                    // the hub is still to get the thread: its id is read when it has (`drain`)
                    None if l.owed => {}
                    None => return None,
                }
            }
            m["copy"] = json!({"v": 1, "from_owner": l.from_owner, "to_owner": l.to_owner, "conversation": conversation,
                "content_digest": digest, "generation": "1", "intended_legs": legs.len().max(OPEN_LEGS), "push_selectors": l.push});
            Some(m)
        })
        .collect()
}

/// Write the legs of one queued message, also a single one that another hub may join
/// (`stand_in`). False: it goes as an ordinary message.
#[allow(clippy::too_many_arguments)]
#[nolog]
pub(super) async fn queue(
    engine: &Engine,
    org: i64,
    row: i64,
    base: &Value,
    legs: &[Leg],
    thread: Option<&str>,
    refs: &serde_json::Map<String, Value>,
    files: &[Sent],
) -> Result<bool> {
    let mut legs: Vec<&Leg> = legs.iter().collect();
    if !files.is_empty() {
        // the hub that reaches the most devices gets the files first, one that is down last
        legs.sort_by_key(|l| (l.owed, std::cmp::Reverse(l.reaches)));
    }
    let in_turn = files.iter().map(|f| f.bytes).sum::<u64>() > AT_ONCE;
    let Some(bodies) = requests(base, &legs, thread, refs, files) else { return Ok(false) };
    let id = base["id"].as_str().unwrap_or_default();
    let mut c = engine.db.get().await?;
    let tx = c.transaction().await?;
    // only while it is still waiting, and under the ID the requests name
    let mine = tx
        .execute("UPDATE ot.org_inbox SET net_id=$2 WHERE id=$1 AND state='queued' AND (net_id IS NULL OR net_id=$2)", &[&row, &id])
        .await?;
    if mine != 1 {
        return Ok(false);
    }
    for (rank, (leg, body)) in legs.iter().zip(&bodies).enumerate() {
        tx.execute(
            "INSERT INTO ot.net_sent_legs (inbox_id,org_id,hub,instance,rank,payload,owed) VALUES ($1,$2,$3,$4,$5,$6,$7)",
            &[&row, &org, &leg.hub, &leg.instance, &(rank as i32), body, &leg.owed],
        )
        .await?;
        for f in files {
            tx.execute(
                "INSERT INTO ot.net_leg_files (id,org_id,inbox_id,hub,address,file_no,name,total,sha256,in_turn) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10)",
                &[&crate::util::uid("transfer"), &org, &row, &leg.hub, &leg.address, &f.no, &f.name, &(f.bytes as i64), &f.sha, &in_turn],
            )
            .await?;
        }
    }
    tx.commit().await?;
    Ok(true)
}

/// The person holds or changes a file of a message that may go through several hubs:
/// its copies are dropped, and it is planned again when it can go. False: a hub was
/// already asked to take it. Returns the uploads to stop after the commit.
#[nolog]
pub(super) async fn withdraw(tx: &tokio_postgres::Transaction<'_>, row: i64) -> Result<Option<Vec<String>>> {
    let legs = tx.query("SELECT asked FROM ot.net_sent_legs WHERE inbox_id=$1 AND state<>'refused' FOR UPDATE", &[&row]).await?;
    if legs.iter().any(|r| r.get(0)) {
        return Ok(None);
    }
    let stop = tx.query("DELETE FROM ot.net_leg_files WHERE inbox_id=$1 RETURNING id", &[&row]).await?.iter().map(|r| r.get(0)).collect();
    tx.execute("DELETE FROM ot.net_sent_legs WHERE inbox_id=$1 AND state<>'refused'", &[&row]).await?;
    Ok(Some(stop))
}

/// Uploads of legs that are finished: nothing asks for them again.
#[nolog]
async fn sweep(engine: &Engine, orgs: &[i64]) -> Result<()> {
    let gone = engine
        .db
        .get()
        .await?
        .query(
            "DELETE FROM ot.net_leg_files f USING ot.net_sent_legs l
              WHERE l.inbox_id=f.inbox_id AND l.hub=f.hub AND l.state<>'queued' AND f.org_id=ANY($1) RETURNING f.id",
            &[&orgs],
        )
        .await?;
    let stops = engine.net.transfer_stops.pin();
    for r in gone {
        if let Some(stop) = stops.get(&r.get::<_, String>(0)) {
            stop.cancel();
        }
    }
    Ok(())
}

struct Due {
    row: i64,
    hub: String,
    address: String,
    part: Part,
    payload: Value,
    tries: i32,
    peer: String,
    thread: Option<String>,
    /// the hubs before this one in the plan: they alert the browsers they know
    before: Vec<String>,
    /// this hub's id of the thread
    thread_ref: Option<String>,
    /// what this hub calls the message's files
    files: Value,
}

enum Outcome {
    Accepted(Value),
    Refused(String, Value),
    Later(String),
}

/// The hubs that can be asked now, as aligned columns: organization, hub, instance. The queries choose from
/// these before their limit, so what waits for a hub that is away never hides what another one can take.
#[nolog]
fn ready(engine: &Engine, parts: &[Part]) -> (Vec<i64>, Vec<String>, Vec<uuid::Uuid>) {
    let (mut orgs, mut hubs, mut instances) = (Vec::new(), Vec::new(), Vec::new());
    for p in parts {
        for (hub, address) in &p.hubs {
            let Some(instance) = engine.net.presence.hub_id_read(p.org_id, hub).and_then(|s| s.parse::<uuid::Uuid>().ok()) else { continue };
            if receiver::active(engine, p, hub, address, instance) && !backed_off(engine, address) && engine.net.tokens.hold_for(address).is_none() {
                orgs.push(p.org_id);
                hubs.push(hub.clone());
                instances.push(instance);
            }
        }
    }
    (orgs, hubs, instances)
}

/// A message a hub has taken is sent, also when Orgtree stopped before it could say so.
#[nolog]
async fn finish_accepted(engine: &Arc<Engine>, parts: &[Part]) -> Result<()> {
    let orgs: Vec<i64> = parts.iter().map(|p| p.org_id).collect();
    let rows = engine
        .db
        .get()
        .await?
        .query(
            "SELECT DISTINCT ON (i.id) i.id, i.org_id, i.peer, i.hub_thread, l.hub FROM ot.org_inbox i JOIN ot.net_sent_legs l ON l.inbox_id=i.id
              WHERE i.dir='out' AND i.state='queued' AND i.org_id=ANY($1) AND l.state='accepted' ORDER BY i.id, l.rank LIMIT 100",
            &[&orgs],
        )
        .await?;
    for r in rows {
        let (row, org, hub): (i64, i64, String) = (r.get(0), r.get(1), r.get(4));
        let Some(address) = parts.iter().find(|p| p.org_id == org).and_then(|p| p.hubs.iter().find(|(h, _)| *h == hub)).map(|(_, a)| a) else {
            // that hub is switched off meanwhile: only the message moves on
            engine
                .db
                .get()
                .await?
                .execute("UPDATE ot.org_inbox SET state='sent', state_at=now(), hub=$2, last_err=NULL, tries=0 WHERE id=$1 AND state='queued'", &[&row, &hub])
                .await?;
            changes::notify_id(engine, org, vec![Change::OrgInbox]);
            kick(engine);
            continue;
        };
        let peer = r.get::<_, String>(2).trim_start_matches("@net:").to_string();
        accepted(engine, org, row, &hub, address, &peer, r.get::<_, Option<String>>(3).as_deref(), &Value::Null).await?;
        kick(engine);
    }
    Ok(())
}

/// Send every leg that is due, a few at a time, then tell the hubs of finished messages where they went.
#[logged]
pub(super) async fn drain(engine: &Arc<Engine>, parts: &[Part]) -> Result<()> {
    use futures::FutureExt;
    let orgs: Vec<i64> = parts.iter().map(|p| p.org_id).collect();
    finish_accepted(engine, parts).await?;
    let due: Vec<Due> = {
        let c = engine.db.get().await?;
        c.execute(
            &format!("UPDATE ot.net_sent_legs SET state='refused', last_err='no answer from this hub for {KEEP}'
                       WHERE state='queued' AND org_id=ANY($1) AND created_at < now() - interval '{KEEP}'"),
            &[&orgs],
        )
        .await?;
        c.execute(
            &format!("UPDATE ot.net_sent_legs l SET state='refused', last_err='this mail hub was removed from the organization'
                       WHERE l.state='queued' AND l.org_id=ANY($1) AND NOT {}", listed("l")),
            &[&orgs],
        )
        .await?;
        c.execute(
            // no copy of the thread came, and none will
            "UPDATE ot.net_sent_legs l SET state='refused', last_err='this mail hub did not get the thread' FROM ot.org_inbox i
              WHERE i.id=l.inbox_id AND l.state='queued' AND l.org_id=ANY($1) AND i.hub_thread IS NOT NULL AND l.payload->>'thread_ref' IS NULL
                AND NOT EXISTS (SELECT 1 FROM ot.hub_threads t WHERE t.org_id=i.org_id AND t.peer=i.peer AND t.name=i.hub_thread AND t.hub=l.hub AND t.hub_ref<>'')
                AND NOT EXISTS (SELECT 1 FROM ot.hub_thread_owed w WHERE w.org_id=i.org_id AND w.peer=i.peer AND w.name=i.hub_thread AND w.hub=l.hub AND w.kind='make' AND NOT w.refused)",
            &[&orgs],
        )
        .await?;
        drop(c);
        sweep(engine, &orgs).await?;
        let (ready_orgs, ready_hubs, ready_instances) = ready(engine, parts);
        let c = engine.db.get().await?;
        c.query(
            "SELECT * FROM (SELECT l.inbox_id, l.org_id, l.hub, l.instance, l.payload, l.tries, i.peer, i.hub_thread,
                    ARRAY(SELECT o.hub FROM ot.net_sent_legs o WHERE o.inbox_id=l.inbox_id AND o.rank<l.rank AND o.state<>'refused' ORDER BY o.rank),
                    COALESCE((SELECT jsonb_agg(f.result_id ORDER BY f.file_no) FROM ot.net_leg_files f WHERE f.inbox_id=l.inbox_id AND f.hub=l.hub), '[]'),
                    CASE WHEN i.hub_thread IS NOT NULL THEN COALESCE(l.payload->>'thread_ref', (SELECT t.hub_ref FROM ot.hub_threads t
                      WHERE t.org_id=i.org_id AND t.peer=i.peer AND t.name=i.hub_thread AND t.hub=l.hub AND t.hub_ref<>'' AND (i.thread_of IS NULL OR t.thread_of=i.thread_of))) END AS thread_ref,
                    l.rank
               FROM ot.net_sent_legs l JOIN ot.org_inbox i ON i.id=l.inbox_id
               JOIN unnest($1::bigint[],$2::text[],$3::uuid[]) AS ready(org,hub,instance) ON ready.org=l.org_id AND ready.hub=l.hub AND ready.instance=l.instance
              WHERE l.state='queued' AND l.next_at<=now()
                AND NOT EXISTS (SELECT 1 FROM ot.net_leg_files f WHERE f.inbox_id=l.inbox_id AND f.hub=l.hub AND f.state<>'complete')) due
              WHERE hub_thread IS NULL OR thread_ref IS NOT NULL ORDER BY inbox_id, rank LIMIT 100",
            &[&ready_orgs, &ready_hubs, &ready_instances],
        )
        .await?
        .iter()
        .filter_map(|r| {
            let (org, hub, instance): (i64, String, uuid::Uuid) = (r.get(1), r.get(2), r.get(3));
            let part = parts.iter().find(|p| p.org_id == org)?.clone();
            let address = part.hubs.iter().find(|(h, _)| *h == hub).map(|(_, a)| a.clone())?;
            let (thread, thread_ref): (Option<String>, Option<String>) = (r.get(7), r.get(10));
            let ready = receiver::active(engine, &part, &hub, &address, instance);
            let peer = r.get::<_, String>(6).trim_start_matches("@net:").to_string();
            ready.then(|| Due { row: r.get(0), hub, address, part, payload: r.get(4), tries: r.get(5), peer, thread, before: r.get(8), files: r.get(9), thread_ref })
        })
        .collect()
    };
    let mut hubs = Vec::new();
    for due in by_hub(due.into_iter().map(|d| (d.address.clone(), d))) {
        hubs.push(to_one_hub(engine, due).boxed());
    }
    futures::future::join_all(hubs).await;
    stand_in(engine, parts).await?;
    settle(engine, parts).await
}

/// What one hub is due, a few at a time.
#[nolog]
async fn to_one_hub(engine: &Arc<Engine>, due: Vec<Due>) {
    use futures::StreamExt;
    futures::stream::iter(due)
        .for_each_concurrent(8, |d| async move {
            // another copy found this hub away: no try of this one
            if backed_off(engine, &d.address) || engine.net.tokens.hold_for(&d.address).is_some() {
                return;
            }
            let age_ms = match asked(engine, &d).await {
                Ok(Some(age)) => age,
                // withdrawn meanwhile, or asked again at the next pass
                Ok(None) => return,
                Err(e) => return tracing::warn!(org_id = d.part.org_id, row_id = d.row, error = %format!("{e:#}"), "a copy waits for the database"),
            };
            let outcome = send(engine, &d, age_ms).await;
            if let Err(e) = record(engine, &d, outcome).await {
                tracing::warn!(org_id = d.part.org_id, row_id = d.row, error = %format!("{e:#}"), "a copy's outcome could not be kept; it is sent again under the same ID");
            }
        })
        .await;
}

/// A text message no hub has taken, whose hubs gave no clear answer, also goes through
/// others that reach the contact (multi-hub-v1 section 4, "One hub is enough, and goes
/// silent"). The silent hub keeps its copy and is asked again. Its first try has 10
/// seconds (`send`), so the message doesn't wait longer than that for it.
#[nolog]
async fn stand_in(engine: &Engine, parts: &[Part]) -> Result<()> {
    let orgs: Vec<i64> = parts.iter().map(|p| p.org_id).collect();
    let rows = engine
        .db
        .get()
        .await?
        .query(
            "SELECT i.id, i.org_id, i.peer, i.hub_thread, i.thread_refs, jsonb_agg(jsonb_build_array(l.hub, l.state, l.tries, l.owed) ORDER BY l.rank),
                    (array_agg(l.payload ORDER BY l.rank))[1]
               FROM ot.org_inbox i JOIN ot.net_sent_legs l ON l.inbox_id=i.id
              WHERE i.state='queued' AND i.org_id=ANY($1) AND NOT EXISTS (SELECT 1 FROM ot.net_transfers t WHERE t.inbox_id=i.id)
              GROUP BY i.id HAVING bool_or(l.state='queued') AND NOT bool_or(l.state='accepted') ORDER BY i.id LIMIT 100",
            &[&orgs],
        )
        .await?;
    for r in rows {
        let (row, org): (i64, i64) = (r.get(0), r.get(1));
        let Some(p) = parts.iter().find(|p| p.org_id == org) else { continue };
        let peer = r.get::<_, String>(2).trim_start_matches("@net:").to_string();
        let thread: Option<String> = r.get(3);
        let refs = r.get::<_, Option<Value>>(4).and_then(|v| v.as_object().cloned()).unwrap_or_default();
        let legs: Value = r.get(5);
        let legs = legs.as_array().map(Vec::as_slice).unwrap_or_default();
        let ways = ways(engine, p, &peer, thread.is_some().then_some(&refs), &[], None, None, None);
        // every chosen hub was asked in vain, or can't be asked
        let silent = |l: &Value| l[1] != "queued" || l[2].as_i64() > Some(0) || !ways.iter().any(|w| w.up && l[0] == w.hub);
        if !legs.iter().all(silent) {
            continue;
        }
        let tried: Vec<&str> = legs.iter().filter_map(|l| l[0].as_str()).collect();
        let first: Value = r.get(6);
        let size = first["body"].as_str().map_or(0, |b| b.len() as u64);
        let added = payload::routes::stand_in(engine, p, &peer, &ways, size, &tried, first["copy"]["to_owner"].as_str().unwrap_or_default());
        if added.is_empty() {
            continue;
        }
        if add(engine, org, row, &first, &added, thread.is_some().then_some(&refs)).await? {
            kick(engine);
        }
    }
    Ok(())
}

/// Add legs in one step with the check that no hub has the message. A hub that accepts
/// meanwhile waits for the rows locked here, and settling waits for the added legs.
#[nolog]
async fn add(engine: &Engine, org: i64, row: i64, first: &Value, legs: &[Leg], refs: Option<&serde_json::Map<String, Value>>) -> Result<bool> {
    let mut c = engine.db.get().await?;
    let tx = c.transaction().await?;
    let held = tx.query("SELECT state, rank FROM ot.net_sent_legs WHERE inbox_id=$1 ORDER BY rank FOR UPDATE", &[&row]).await?;
    let waiting = tx.query_opt("SELECT 1 FROM ot.org_inbox WHERE id=$1 AND state='queued'", &[&row]).await?.is_some();
    if !waiting || held.iter().any(|h| h.get::<_, &str>(0) == "accepted") {
        return Ok(false);
    }
    let count = held.len() + legs.len();
    let next = held.iter().map(|h| h.get::<_, i32>(1)).max().unwrap_or(-1) + 1;
    for (i, leg) in legs.iter().enumerate() {
        let mut body = first.clone();
        body["copy"]["intended_legs"] = json!(count);
        body["copy"]["push_selectors"] = json!(leg.push);
        if let Some(refs) = refs {
            let Some(id) = refs.get(&leg.hub).and_then(Value::as_str).filter(|r| !r.is_empty()) else { return Ok(false) };
            body["thread_ref"] = json!(id);
        }
        tx.execute(
            "INSERT INTO ot.net_sent_legs (inbox_id,org_id,hub,instance,rank,payload,owed) VALUES ($1,$2,$3,$4,$5,$6,$7)",
            &[&row, &org, &leg.hub, &leg.instance, &(next + i as i32), &body, &leg.owed],
        )
        .await?;
    }
    tx.commit().await?;
    Ok(true)
}

/// The longest a hub has to take a copy.
const LONGEST: Duration = Duration::from_secs(30);

/// The copy leaves now: how old the message is, in ms. None: it is not to be sent any more.
///
/// The hub counts the age back from when the request arrives, so a slow request makes the message
/// look younger. One written before a close of its thread that is known here gets the longest a
/// request can take on top: it must never look newer than the close, or the hub opens the thread again.
#[nolog]
async fn asked(engine: &Engine, d: &Due) -> Result<Option<i64>> {
    let live = json!(clock_offsets_for_org(engine, d.part.org_id));
    let row = engine
        .db
        .get()
        .await?
        .query_opt(
            "UPDATE ot.net_sent_legs l SET asked=true FROM ot.org_inbox i JOIN ot.orgs g ON g.id=i.org_id
              WHERE l.inbox_id=$1 AND l.hub=$2 AND l.state='queued' AND i.id=l.inbox_id
          RETURNING greatest(0, extract(epoch FROM now() - i.at) * 1000)::bigint,
                    EXISTS (SELECT 1 FROM ot.hub_threads t
                      WHERE t.org_id=i.org_id AND t.peer=i.peer AND t.name=i.hub_thread AND (i.thread_of IS NULL OR t.thread_of=i.thread_of) AND NOT t.open
                        AND t.state_at - make_interval(secs => coalesce(($3::jsonb->>t.hub)::float8, (g.net->'hub_clock_offsets'->>t.hub)::float8, 0) / 1000) > i.at)
                    OR EXISTS (SELECT 1 FROM ot.hub_thread_owed w
                      WHERE w.org_id=i.org_id AND w.peer=i.peer AND w.name=i.hub_thread AND (i.thread_of IS NULL OR w.thread_of=i.thread_of)
                        AND w.kind='state' AND NOT w.open AND w.decided_at > i.at)",
            &[&d.row, &d.hub, &live],
        )
        .await?;
    Ok(row.map(|r| r.get::<_, i64>(0) + if r.get(1) { LONGEST.as_millis() as i64 } else { 0 }))
}

#[nolog]
async fn send(engine: &Arc<Engine>, d: &Due, age_ms: i64) -> Outcome {
    // said anew at each attempt: a copy written before the thread was closed doesn't reopen it
    let mut body = d.payload.clone();
    body["copy"]["age_ms"] = json!(age_ms);
    // these too, for the browsers no earlier hub of the message knows: what a hub says of them
    // lasts minutes, and it reads them only when it takes the message
    let owner = |k: &str| d.payload["copy"][k].as_str().unwrap_or_default();
    let before: Vec<&str> = d.before.iter().map(String::as_str).collect();
    if let Some(push) = payload::routes::late_push(engine, &d.part, &d.hub, &before, owner("from_owner"), owner("to_owner")) {
        body["copy"]["push_selectors"] = json!(push);
    }
    body["attachments"] = d.files.clone();
    if let Some(id) = &d.thread_ref {
        body["thread_ref"] = json!(id);
    }
    let url = if d.thread.is_some() { "threads/send" } else { "send" };
    // a hub that says nothing holds up a text for 10 seconds, then others are asked as well (`stand_in`).
    // Later tries of a long text have the time a slow connection may need; a short one that got no answer is
    // asked again under the same ID, so no try of it holds up the pass for longer
    let small = body["body"].as_str().is_none_or(|b| b.len() <= 64 * 1024);
    let patience = if small || (d.tries == 0 && d.files.as_array().is_none_or(Vec::is_empty)) { Duration::from_secs(10) } else { LONGEST };
    let res = request(
        engine,
        &[d.part.org_id],
        HTTP.post(format!("{}/api/{url}", d.address)).timeout(patience).header("X-Org-Auth", d.part.auth()).json(&body),
    )
    .await;
    let resp = match res {
        Ok(r) => r,
        Err(e) => {
            failed(engine, &d.address);
            return Outcome::Later(request_error(&e));
        }
    };
    let code = resp.status().as_u16();
    let answer = resp.json::<Value>().await.unwrap_or(Value::Null);
    match code {
        200..=299 => {
            succeeded(engine, &d.address);
            Outcome::Accepted(answer)
        }
        401 => {
            let _ = set_registered(engine, d.part.org_id, &d.hub, None).await;
            Outcome::Later("the hub did not recognize this organization — registering again".into())
        }
        403 => match tokens::parse_hub_token_error(403, &answer) {
            Some((tcode, detail)) => {
                record_token_hold(engine, &d.address, &tcode, &detail).await;
                Outcome::Later(detail)
            }
            None if answer["blocked_by"].is_string() || answer["blocking"].is_string() || answer["locked"].is_string() => Outcome::Refused("blocked".into(), answer),
            None => Outcome::Later("HTTP 403".into()),
        },
        // 507: its disk is full. No other hub is looked for (first version).
        404 | 409 | 413 | 422 | 507 => {
            let why = answer["detail"].as_str().map(str::to_string).unwrap_or_else(|| format!("HTTP {code}"));
            Outcome::Refused(why, answer)
        }
        _ => Outcome::Later(format!("HTTP {code}")),
    }
}

#[nolog]
async fn record(engine: &Arc<Engine>, d: &Due, outcome: Outcome) -> Result<()> {
    let org = d.part.org_id;
    match outcome {
        Outcome::Accepted(answer) => {
            // each file as people see it is with the first hub that took the message
            engine
                .db
                .get()
                .await?
                .execute(
                    "UPDATE ot.net_transfers t SET state='complete',processed=t.total,confirmed=t.total,hub=f.hub,address=f.address,result_id=f.result_id,error=NULL,updated_at=now()
                       FROM ot.net_leg_files f WHERE f.inbox_id=$1 AND f.hub=$2 AND t.inbox_id=f.inbox_id AND t.file_no=f.file_no AND t.state='queued'",
                    &[&d.row, &d.hub],
                )
                .await?;
            let fact = answer["route_facts"]["facts"].as_array().and_then(|f| f.first()).cloned();
            engine
                .db
                .get()
                .await?
                .execute(
                    // without a signed receipt there is nothing to tell the other hubs
                    "UPDATE ot.net_sent_legs SET state='accepted', fact=$3, last_err=NULL, tries=0, next_at=now(), settled=($3::jsonb IS NULL)
                      WHERE inbox_id=$1 AND hub=$2 AND state<>'accepted'",
                    &[&d.row, &d.hub, &fact],
                )
                .await?;
            // the first hub to take it makes the message sent; a later one changes nothing on screen
            let waiting = engine.db.get().await?.query_opt("SELECT 1 FROM ot.org_inbox WHERE id=$1 AND state='queued'", &[&d.row]).await?.is_some();
            if waiting {
                accepted(engine, org, d.row, &d.hub, &d.address, &d.peer, d.thread.as_deref(), &answer).await?;
            }
            Ok(())
        }
        Outcome::Later(why) => {
            let wait = (5_i64 << d.tries.clamp(0, 6)).min(300) as f64;
            engine
                .db
                .get()
                .await?
                .execute(
                    "UPDATE ot.net_sent_legs SET tries=tries+1, last_err=$3, next_at=now()+make_interval(secs=>$4) WHERE inbox_id=$1 AND hub=$2 AND state='queued'",
                    &[&d.row, &d.hub, &crate::util::gist(&why, 200), &wait],
                )
                .await?;
            // the person sees why only while no hub has it
            stamp_waiting(engine, org, d.row, &why).await
        }
        Outcome::Refused(why, answer) => {
            let left = refused(engine, d.row, &d.hub, &why).await?;
            if left == 0 && why == "blocked" {
                return blocks::refused(engine, org, d.row, &d.peer, &answer).await;
            }
            // every hub said no to a copy: `net::drain` sends it once more through one hub, which decides
            stamp_waiting(engine, org, d.row, &why).await
        }
    }
}

/// This hub does not get the message. Returns how many legs are left.
#[nolog]
pub(super) async fn refused(engine: &Engine, row: i64, hub: &str, why: &str) -> Result<i64> {
    let c = engine.db.get().await?;
    c.execute("UPDATE ot.net_sent_legs SET state='refused', last_err=$3 WHERE inbox_id=$1 AND hub=$2 AND state='queued'", &[&row, &hub, &crate::util::gist(why, 200)])
        .await?;
    // no hub that is there took it: it goes as an ordinary message, and doesn't wait for one that is down.
    // That one gets its copy afterwards (`went_ordinary`)
    c.execute(
        "UPDATE ot.net_sent_legs l SET state='refused', last_err=$2 WHERE l.inbox_id=$1 AND l.state='queued' AND l.owed AND l.tries=0
            AND NOT EXISTS (SELECT 1 FROM ot.net_sent_legs o WHERE o.inbox_id=l.inbox_id AND (o.state='accepted' OR (o.state='queued' AND NOT (o.owed AND o.tries=0))))",
        &[&row, &ASIDE],
    )
        .await?;
    Ok(c.query_one("SELECT count(*) FROM ot.net_sent_legs WHERE inbox_id=$1 AND state<>'refused'", &[&row]).await?.get(0))
}

/// A copy set aside until its message has gone as an ordinary one.
const ASIDE: &str = "the message went as an ordinary one";

/// The message was taken as an ordinary one: the hubs that were down are still owed their copies.
#[nolog]
pub(super) async fn went_ordinary(c: &impl tokio_postgres::GenericClient, row: i64) -> Result<()> {
    c.execute("UPDATE ot.net_sent_legs SET state='queued', last_err=NULL, next_at=now() WHERE inbox_id=$1 AND state='refused' AND owed AND last_err=$2", &[&row, &ASIDE]).await?;
    Ok(())
}

#[nolog]
async fn stamp_waiting(engine: &Engine, org: i64, row: i64, why: &str) -> Result<()> {
    let queued: Option<Option<String>> = engine
        .db
        .get()
        .await?
        .query_opt("SELECT last_err FROM ot.org_inbox WHERE id=$1 AND state='queued'", &[&row])
        .await?
        .map(|r| r.get(0));
    match queued {
        Some(prev) => stamp(engine, org, row, prev.as_deref(), why, true).await,
        None => Ok(()),
    }
}

/// Every leg has its outcome: each hub that has the message learns the full
/// list, so any device can show where it went. Nothing is sent for it again.
#[nolog]
async fn settle(engine: &Engine, parts: &[Part]) -> Result<()> {
    let (orgs, hubs, instances) = ready(engine, parts);
    let rows = engine
        .db
        .get()
        .await?
        .query(
            "SELECT l.inbox_id, l.org_id, l.hub, l.instance, l.payload->>'id', l.tries,
                    (SELECT jsonb_agg(a.fact ORDER BY a.rank) FROM ot.net_sent_legs a WHERE a.inbox_id=l.inbox_id AND a.fact IS NOT NULL)
               FROM ot.net_sent_legs l
               JOIN unnest($1::bigint[],$2::text[],$3::uuid[]) AS ready(org,hub,instance) ON ready.org=l.org_id AND ready.hub=l.hub AND ready.instance=l.instance
              WHERE l.state='accepted' AND NOT l.settled AND l.next_at<=now()
                AND NOT EXISTS (SELECT 1 FROM ot.net_sent_legs q WHERE q.inbox_id=l.inbox_id AND q.state='queued')
              ORDER BY l.inbox_id LIMIT 100",
            &[&orgs, &hubs, &instances],
        )
        .await?;
    for r in rows {
        let (row, org, hub, instance): (i64, i64, String, uuid::Uuid) = (r.get(0), r.get(1), r.get(2), r.get(3));
        let Some(p) = parts.iter().find(|p| p.org_id == org) else { continue };
        let Some((_, address)) = p.hubs.iter().find(|(h, _)| *h == hub) else { continue };
        if !receiver::active(engine, p, &hub, address, instance) || backed_off(engine, address) {
            continue;
        }
        let (id, tries, facts): (String, i32, Value) = (r.get(4), r.get(5), r.get(6));
        let code = request(
            engine,
            &[org],
            HTTP.post(format!("{address}/api/messages/{id}/routes"))
                .timeout(Duration::from_secs(10))
                .header("X-Org-Auth", p.auth())
                .json(&json!({"generation": "1", "settled": true, "facts": facts})),
        )
        .await
        .map(|a| a.status().as_u16())
        .unwrap_or(0);
        if code == 0 {
            // the others for this hub wait too
            failed(engine, address);
        }
        // a hub that no longer has the message, or keeps another list, is not asked again
        let done = (200..300).contains(&code) || matches!(code, 404 | 409 | 422);
        engine
            .db
            .get()
            .await?
            .execute(
                "UPDATE ot.net_sent_legs SET settled=$3, tries=tries+1, next_at=now()+make_interval(secs=>$4) WHERE inbox_id=$1 AND hub=$2",
                &[&row, &hub, &done, &((5_i64 << tries.clamp(0, 6)).min(300) as f64)],
            )
            .await?;
    }
    Ok(())
}
