//! One message through several mail hubs. The planner (`payload::routes`)
//! chooses the hubs; each gets the same message under the same ID with its own
//! signed-copy request, kept in `ot.net_sent_legs` before anything is sent.
//! The message counts as sent when the first hub accepts it; the other legs go
//! on by themselves, also to a hub that was down and comes back within seven days. Text only: a message with files goes through one hub.
use super::*;
use orgtree_mailhub_routing::wire::{sha256, Content};
use payload::routes::Leg;

/// A leg a hub never took is given up after this long.
const KEEP: &str = "7 days";

/// The request for each chosen hub, or None when the message cannot be sent as
/// signed copies (it then goes through one hub).
#[nolog]
fn requests(base: &Value, legs: &[Leg], thread: Option<&str>, refs: &serde_json::Map<String, Value>) -> Option<Vec<Value>> {
    let text = |k: &str| base[k].as_str();
    let conversation = thread.map_or_else(|| "main".to_string(), |t| format!("thread:{t}"));
    let first = legs.first()?;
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
        files: &[],
    }
    .digest()
    .ok()?;
    legs.iter()
        .map(|l| {
            let mut m = base.clone();
            if thread.is_some() {
                m["thread_ref"] = json!(refs.get(&l.hub)?.as_str().filter(|r| !r.is_empty())?);
            }
            m["copy"] = json!({"v": 1, "from_owner": l.from_owner, "to_owner": l.to_owner, "conversation": conversation,
                "content_digest": digest, "generation": "1", "intended_legs": legs.len(), "push_selectors": l.push});
            Some(m)
        })
        .collect()
}

/// Write the legs of one queued message. False: it goes through one hub.
#[nolog]
pub(super) async fn queue(
    engine: &Engine,
    org: i64,
    row: i64,
    base: &Value,
    legs: &[Leg],
    thread: Option<&str>,
    refs: &serde_json::Map<String, Value>,
) -> Result<bool> {
    let Some(bodies) = requests(base, legs, thread, refs) else { return Ok(false) };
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
    }
    tx.commit().await?;
    Ok(true)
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
    age_ms: i64,
    /// the message's other hubs, when this one was down and has not been asked yet
    others: Option<Vec<String>>,
}

enum Outcome {
    Accepted(Value),
    Refused(String, Value),
    Later(String),
}

/// Send every leg that is due, a few at a time, then tell the hubs of finished messages where they went.
#[logged]
pub(super) async fn drain(engine: &Arc<Engine>, parts: &[Part]) -> Result<()> {
    use futures::StreamExt;
    let orgs: Vec<i64> = parts.iter().map(|p| p.org_id).collect();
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
        c.query(
            "SELECT l.inbox_id, l.org_id, l.hub, l.instance, l.payload, l.tries, i.peer, i.hub_thread,
                    greatest(0, extract(epoch FROM now() - i.at) * 1000)::bigint,
                    CASE WHEN l.owed AND l.tries=0 THEN ARRAY(SELECT o.hub FROM ot.net_sent_legs o WHERE o.inbox_id=l.inbox_id AND o.hub<>l.hub) END
               FROM ot.net_sent_legs l JOIN ot.org_inbox i ON i.id=l.inbox_id
              WHERE l.state='queued' AND l.next_at<=now() AND l.org_id=ANY($1) ORDER BY l.inbox_id, l.rank LIMIT 100",
            &[&orgs],
        )
        .await?
        .iter()
        .filter_map(|r| {
            let (org, hub, instance): (i64, String, uuid::Uuid) = (r.get(1), r.get(2), r.get(3));
            let part = parts.iter().find(|p| p.org_id == org)?.clone();
            let address = part.hubs.iter().find(|(h, _)| *h == hub).map(|(_, a)| a.clone())?;
            let ready = receiver::active(engine, &part, &hub, &address, instance)
                && !backed_off(engine, &address)
                && engine.net.tokens.hold_for(&address).is_none();
            let peer = r.get::<_, String>(6).trim_start_matches("@net:").to_string();
            ready.then(|| Due { row: r.get(0), hub, address, part, payload: r.get(4), tries: r.get(5), peer, thread: r.get(7), age_ms: r.get(8), others: r.get(9) })
        })
        .collect()
    };
    futures::stream::iter(due)
        .for_each_concurrent(8, |d| async move {
            let outcome = send(engine, &d).await;
            if let Err(e) = record(engine, &d, outcome).await {
                tracing::warn!(org_id = d.part.org_id, row_id = d.row, error = %format!("{e:#}"), "a copy's outcome could not be kept; it is sent again under the same ID");
            }
        })
        .await;
    settle(engine, parts).await
}

/// The hub was down when the message was written, so which browsers it alerts is settled
/// now, before it is first asked: those no other hub of the message knows.
#[nolog]
async fn alerts(engine: &Engine, d: &Due, body: &mut Value) -> Result<()> {
    let Some(others) = &d.others else { return Ok(()) };
    let others: Vec<&str> = others.iter().map(String::as_str).collect();
    let owner = |k: &str| d.payload["copy"][k].as_str().unwrap_or_default();
    let Some(push) = payload::routes::late_push(engine, &d.part, &d.hub, &others, owner("from_owner"), owner("to_owner")) else { return Ok(()) };
    let push = json!(push);
    // a later try repeats the same request
    engine
        .db
        .get()
        .await?
        .execute(
            "UPDATE ot.net_sent_legs SET payload=jsonb_set(payload,'{copy,push_selectors}',$3) WHERE inbox_id=$1 AND hub=$2 AND state='queued'",
            &[&d.row, &d.hub, &push],
        )
        .await?;
    body["copy"]["push_selectors"] = push;
    Ok(())
}

#[nolog]
async fn send(engine: &Arc<Engine>, d: &Due) -> Outcome {
    // said anew at each attempt: a copy written before the thread was closed doesn't reopen it
    let mut body = d.payload.clone();
    body["copy"]["age_ms"] = json!(d.age_ms);
    if let Err(e) = alerts(engine, d, &mut body).await {
        return Outcome::Later(crate::util::gist(&format!("{e:#}"), 200));
    }
    let url = if d.thread.is_some() { "threads/send" } else { "send" };
    let res = request(
        engine,
        &[d.part.org_id],
        HTTP.post(format!("{}/api/{url}", d.address)).timeout(Duration::from_secs(30)).header("X-Org-Auth", d.part.auth()).json(&body),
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
        404 | 409 | 422 => {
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
            let c = engine.db.get().await?;
            c.execute("UPDATE ot.net_sent_legs SET state='refused', last_err=$3 WHERE inbox_id=$1 AND hub=$2 AND state='queued'", &[&d.row, &d.hub, &crate::util::gist(&why, 200)])
                .await?;
            // no hub that is there took it: it goes as an ordinary message, and doesn't wait for one that is down
            c.execute(
                "UPDATE ot.net_sent_legs l SET state='refused', last_err='the message went as an ordinary one' WHERE l.inbox_id=$1 AND l.state='queued' AND l.owed AND l.tries=0
                    AND NOT EXISTS (SELECT 1 FROM ot.net_sent_legs o WHERE o.inbox_id=l.inbox_id AND (o.state='accepted' OR (o.state='queued' AND NOT (o.owed AND o.tries=0))))",
                &[&d.row],
            )
            .await?;
            let left: i64 = c.query_one("SELECT count(*) FROM ot.net_sent_legs WHERE inbox_id=$1 AND state<>'refused'", &[&d.row]).await?.get(0);
            drop(c);
            if left == 0 && why == "blocked" {
                return blocks::refused(engine, org, d.row, &d.peer, &answer).await;
            }
            // every hub said no to a copy: `net::drain` sends it once more through one hub, which decides
            stamp_waiting(engine, org, d.row, &why).await
        }
    }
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
    let orgs: Vec<i64> = parts.iter().map(|p| p.org_id).collect();
    let rows = engine
        .db
        .get()
        .await?
        .query(
            "SELECT l.inbox_id, l.org_id, l.hub, l.instance, l.payload->>'id', l.tries,
                    (SELECT jsonb_agg(a.fact ORDER BY a.rank) FROM ot.net_sent_legs a WHERE a.inbox_id=l.inbox_id AND a.fact IS NOT NULL)
               FROM ot.net_sent_legs l
              WHERE l.state='accepted' AND NOT l.settled AND l.next_at<=now() AND l.org_id=ANY($1)
                AND NOT EXISTS (SELECT 1 FROM ot.net_sent_legs q WHERE q.inbox_id=l.inbox_id AND q.state='queued')
              ORDER BY l.inbox_id LIMIT 100",
            &[&orgs],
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
