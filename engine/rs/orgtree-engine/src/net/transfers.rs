//! Durable outgoing attachment workers. No credentials enter these rows.
//! Byte progress is transport consumption; only a hub response confirms it.
use super::*;
use futures::FutureExt;
use std::collections::HashSet;
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use tokio::task::JoinSet;

const PIECE: u64 = 8 * 1024 * 1024;

#[derive(Debug)]
pub(super) struct Permanent(String);
impl std::fmt::Display for Permanent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for Permanent {}

#[logged]
pub(super) fn permanent(message: &str) -> anyhow::Error {
    Permanent(message.to_string()).into()
}

/// The hash of a file's full bytes, which must be as many as when it was attached.
#[nolog]
pub(super) async fn digest(path: &std::path::Path, bytes: u64) -> Result<String> {
    let mut file = tokio::fs::File::open(path)
        .await
        .map_err(|_| permanent("staged attachment cannot be read; restore it or remove this file before sending"))?;
    if file.metadata().await?.len() != bytes {
        return Err(permanent("staged attachment size changed; remove it and attach it again"));
    }
    let mut hasher = Sha256::new();
    let mut buf = vec![0; 256 * 1024];
    loop {
        let n = file.read(&mut buf).await?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

#[derive(Debug)]
struct Job {
    /// an upload to one of several hubs (`ot.net_leg_files`), else the file's only one
    leg: bool,
    id: String,
    org: i64,
    inbox: i64,
    hub: String,
    address: String,
    source: Value,
    total: i64,
    session: Option<String>,
    sha: Option<String>,
    attempt: i32,
}

#[nolog]
fn table(leg: bool) -> &'static str {
    if leg { "ot.net_leg_files" } else { "ot.net_transfers" }
}

/// IDs are allocated in the same transaction as the queued message, before
/// returning to its sender. The route is bound later, when a hub is chosen.
#[logged]
pub(super) async fn plan(tx: &tokio_postgres::Transaction<'_>, org: i64, inbox: i64, hub: &str, address: &str, files: &[Value]) -> Result<Vec<String>> {
    for (index, file) in files.iter().enumerate() {
        let total = file["bytes"].as_u64().and_then(|n| i64::try_from(n).ok()).unwrap_or(0);
        let id = crate::util::uid("transfer");
        // Existing completed IDs are retained for pre-migration queued mail.
        let result = file["hub_id"].as_str();
        tx.execute(
            "INSERT INTO ot.net_transfers (id,org_id,inbox_id,file_no,hub,address,source,total,state,result_id,confirmed,processed)
            VALUES ($1,$2,$3,$4,$5,$6,$7,$8,CASE WHEN $9::text IS NULL THEN 'queued' ELSE 'complete' END,$9,
                CASE WHEN $9::text IS NULL THEN 0::bigint ELSE $8::bigint END,CASE WHEN $9::text IS NULL THEN 0::bigint ELSE $8::bigint END)
            ON CONFLICT (inbox_id,file_no) DO NOTHING",
            &[&id, &org, &inbox, &(index as i32), &hub, &address, &crate::util::pg_json(file).as_ref(), &total, &result],
        )
        .await?;
    }
    Ok(tx.query("SELECT id FROM ot.net_transfers WHERE inbox_id=$1 ORDER BY file_no", &[&inbox]).await?
        .iter().map(|r| r.get(0)).collect())
}

/// Prepare jobs without doing file/network I/O. An empty result means wait.
#[logged]
pub(super) async fn ready(engine: &Engine, org: i64, inbox: i64, hub: &str, address: &str, files: &[Value]) -> Result<Option<Vec<String>>> {
    ready_for(engine, org, inbox, hub, address, files, false).await
}

/// The files of a message that a hub refused because it doesn't know the contact, and that may go through several
/// hubs now: each of those gets its own upload.
#[logged]
pub(super) async fn unbind(engine: &Engine, inbox: i64) -> Result<()> {
    engine
        .db
        .get()
        .await?
        .execute(
            "UPDATE ot.net_transfers t
                SET hub='', address='', state='queued', result_id=NULL, session_id=NULL,
                    confirmed=0, processed=0, attempt=0, error=NULL, next_at=now(), updated_at=now()
               FROM ot.org_inbox i
              WHERE t.inbox_id=$1 AND t.hub<>'' AND t.state='complete' AND i.id=t.inbox_id AND i.state='queued' AND i.hub IS NULL",
            &[&inbox],
        )
        .await?;
    Ok(())
}

/// Like [`ready`], optionally re-targeting existing transfers onto a different hub when `allow_retarget`
/// is true (a message tied to no hub, and hub threads whose outbound hub moved; same-hub URL edits keep the
/// permanent error).
#[logged]
pub(super) async fn ready_for(
    engine: &Engine,
    org: i64,
    inbox: i64,
    hub: &str,
    address: &str,
    files: &[Value],
    allow_retarget: bool,
) -> Result<Option<Vec<String>>> {
    let mut c = engine.db.get().await?;
    let tx = c.transaction().await?;
    plan(&tx, org, inbox, hub, address, files).await?;
    tx.execute("UPDATE ot.net_transfers SET hub=$2,address=$3 WHERE inbox_id=$1 AND hub='' AND address=''", &[&inbox,&hub,&address]).await?;
    let mut retargeted: Vec<String> = Vec::new();
    if allow_retarget {
        let moved = tx
            .query(
                "UPDATE ot.net_transfers
                    SET hub=$2, address=$3, state='queued', result_id=NULL, session_id=NULL,
                        confirmed=0, processed=0, attempt=0, error=NULL, next_at=now(), updated_at=now()
                  WHERE inbox_id=$1 AND hub<>'' AND hub<>$2
                    AND state NOT IN ('removed', 'failed', 'cancelled', 'paused')
                  RETURNING id",
                &[&inbox, &hub, &address],
            )
            .await?;
        retargeted = moved.iter().map(|r| r.get(0)).collect();
        if !retargeted.is_empty() {
            tx.execute("UPDATE ot.org_inbox SET hub=$2 WHERE id=$1 AND state='queued'", &[&inbox, &hub]).await?;
        }
    }
    tx.execute("UPDATE ot.org_inbox SET hub=$2 WHERE id=$1 AND hub IS NULL", &[&inbox, &hub]).await?;
    let rows = tx.query("SELECT state,result_id,address,error FROM ot.net_transfers WHERE inbox_id=$1 ORDER BY file_no", &[&inbox]).await?;
    tx.commit().await?;
    drop(c);
    if !retargeted.is_empty() {
        let stops = engine.net.transfer_stops.pin();
        for id in &retargeted {
            if let Some(tok) = stops.get(id) {
                tok.cancel();
            }
        }
        changes::notify_id(engine, org, vec![Change::OrgInbox]);
    }
    let mut ids = Vec::new();
    for r in rows {
        let state: String = r.get(0);
        if state == "removed" { continue; }
        if r.get::<_, String>(2) != address {
            return Err(permanent("the transfer's hub address changed; restore that hub or retry on the new hub"));
        }
        if matches!(state.as_str(), "failed" | "cancelled" | "paused") {
            return Err(permanent(r.get::<_, Option<String>>(3).as_deref().unwrap_or("attachment transfer is held; retry or remove the file")));
        }
        if state != "complete" {
            return Ok(None);
        }
        ids.push(r.get::<_, Option<String>>(1).ok_or_else(|| permanent("completed upload has no hub attachment ID"))?);
    }
    Ok(Some(ids))
}

#[logged]
pub(super) fn start(engine: &Arc<Engine>) {
    let e = engine.clone();
    tokio::spawn(async move {
        if let Err(err) = scheduler(&e).await {
            tracing::error!(error=%format!("{err:#}"), "transfer scheduler stopped");
        }
    });
}

#[derive(Debug)]
enum Work {
    Upload(Job, Part),
    Download(incoming::Job, Part),
}

impl Work {
    #[nolog]
    fn id(&self) -> &str {
        match self { Self::Upload(j, _) => &j.id, Self::Download(j, _) => &j.id }
    }
    #[nolog]
    fn address(&self) -> &str {
        match self {
            Self::Upload(j, _) => &j.address,
            Self::Download(j, _) => &j.address,
        }
    }
}
#[logged]
async fn run_work(work: &Work, e: &Arc<Engine>) -> Result<String> {
    match work {
        Work::Upload(j, p) => isolation::run(e, &[p.org_id], upload(e, p, j)).await,
        Work::Download(j, p) => incoming::run(e, p, j).await,
    }
}
#[logged]
async fn settle_work(work: &Work, e: &Engine, result: Result<String>) -> Result<()> {
    match work {
        Work::Upload(j, _) => settle(e, j, result).await,
        Work::Download(j, _) => incoming::settle(e, j, result).await,
    }
}

#[logged]
async fn claim_work(e: &Engine, active: &HashSet<String>, incoming_first: bool) -> Result<Option<Work>> {
    if incoming_first {
        if let Some((j, p)) = incoming::claim(e, active).await? {
            return Ok(Some(Work::Download(j, p)));
        }
    }
    if let Some((j, p)) = claim(e, active).await? {
        return Ok(Some(Work::Upload(j, p)));
    }
    if !incoming_first {
        if let Some((j, p)) = incoming::claim(e, active).await? {
            return Ok(Some(Work::Download(j, p)));
        }
    }
    Ok(None)
}

#[logged]
async fn scheduler(e: &Arc<Engine>) -> Result<()> {
    // The old process cannot still own a request after engine startup.
    e.db.get()
        .await?
        .execute("UPDATE ot.net_transfers SET state='queued',next_at=now() WHERE state IN ('preparing','uploading','confirming')", &[])
        .await?;
    e.db.get().await?.execute("UPDATE ot.net_leg_files SET state='queued',next_at=now() WHERE state IN ('preparing','uploading','confirming')", &[]).await?;
    e.db.get().await?.execute("UPDATE ot.net_incoming SET state='queued',next_at=now() WHERE state IN ('downloading','delivering')", &[]).await?;
    let mut tasks = JoinSet::new();
    let mut incoming_first = false;
    let mut active = HashSet::<String>::new();
    let mut stages_after = String::new();
    let mut stages_checked = Instant::now() - Duration::from_secs(5);
    loop {
        if stages_checked.elapsed() >= Duration::from_secs(5) {
            if let Err(err) = crate::domain::staging::sweep(e,&mut stages_after).await {
                tracing::warn!(error=%err,"local staging cleanup deferred");
            }
            if let Err(err) = incoming::reroute(e).await {
                tracing::warn!(error=%format!("{err:#}"), "downloads from another hub deferred");
            }
            stages_checked=Instant::now();
        }
        if let Err(err) = failures::dispatch(e).await {
            tracing::warn!(error=%format!("{err:#}"), "transfer failure notification deferred");
        }
        while tasks.len() < 2 {
            incoming_first = !incoming_first;
            match claim_work(e, &active, incoming_first).await {
                Ok(Some(work)) => {
                    active.insert(work.address().to_owned());
                    let e = e.clone();
                    tasks.spawn(async move {
                        let address = work.address().to_owned();
                        let id = work.id().to_owned();
                        let stop = CancellationToken::new();
                        e.net.transfer_stops.pin().insert(id.clone(), stop.clone());
                        let future = async {
                            // Register before checking intent: a racing cancel either
                            // sees this token or the worker sees the persisted cancel.
                            if !control::running(&e, &id).await? { return Ok(()); }
                            let outcome = tokio::select! {
                                biased;
                                _ = stop.cancelled() => return Ok(()),
                                result = run_work(&work, &e) => result,
                            };
                            settle_work(&work, &e, outcome).await
                        };
                        let result = tokio::select! {
                            _=e.shutdown.cancelled()=>return address,
                            result=std::panic::AssertUnwindSafe(future).catch_unwind()=>
                                result.unwrap_or_else(|_|Err(anyhow::anyhow!("transfer worker failed unexpectedly"))),
                        };
                        e.net.transfer_stops.pin().remove(&id);
                        if let Err(err) = result {
                            tracing::warn!(error=%format!("{err:#}"),"transfer worker or result write failed");
                        }
                        // Even a panic returns ownership; claim recovers any unfinished state.
                        address
                    });
                }
                Ok(None) => break,
                Err(err) => {
                    tracing::warn!(error=%format!("{err:#}"), "transfer claim failed");
                    break;
                }
            }
        }
        tokio::select! {
            _ = e.shutdown.cancelled() => { tasks.abort_all(); while tasks.join_next().await.is_some() {} return Ok(()); }
            done = tasks.join_next(), if !tasks.is_empty() => {
                match done {
                    Some(Ok(address)) => { active.remove(&address); }
                    Some(Err(err)) => tracing::error!(error=%err, "transfer worker panicked"),
                    None => {}
                }
            }
            _ = tokio::time::sleep(Duration::from_secs(1)) => {}
        }
    }
}

/// Aligned route columns keep org, hub and address together. Filter before
/// SQL's limit so a disconnected backlog cannot hide an eligible transfer.
#[logged]
pub(super) fn eligible(e: &Engine, parts: &[Part], active: &HashSet<String>) -> (Vec<i64>, Vec<String>, Vec<String>) {
    let mut orgs = Vec::new();
    let mut hubs = Vec::new();
    let mut addresses = Vec::new();
    for part in parts {
        for (hub, address) in &part.hubs {
            if part.registered.contains(hub) && !active.contains(address) && !backed_off(e, address) {
                orgs.push(part.org_id);
                hubs.push(hub.clone());
                addresses.push(address.clone());
            }
        }
    }
    (orgs, hubs, addresses)
}

#[logged]
async fn claim(e: &Engine, active: &HashSet<String>) -> Result<Option<(Job, Part)>> {
    let parts = e.net.parts.load_full();
    let addresses: Vec<String> = active.iter().cloned().collect();
    let orgs: Vec<i64> = parts.iter().map(|p| p.org_id).collect();
    let (eligible_orgs, eligible_hubs, eligible_addresses) = eligible(e, &parts, active);
    let mut c = e.db.get().await?;
    let tx = c.transaction().await?;
    // A result write can fail transiently after the worker exits. Reclaim
    // only requests which this scheduler no longer owns, never live workers.
    for leg in [false, true] {
        tx.execute(
            &format!("UPDATE {} SET state='retry_wait',next_at=now() WHERE state IN ('preparing','uploading','confirming')
            AND NOT(address=ANY($1)) AND org_id=ANY($2)", table(leg)),
            &[&addresses, &orgs],
        )
        .await?;
    }
    let mut rows = tx
        .query(
            "SELECT t.id,t.org_id,t.inbox_id,t.hub,t.address,t.source,t.total,t.session_id,t.sha256,t.attempt
        FROM ot.net_transfers t JOIN ot.org_inbox i ON i.id=t.inbox_id
        WHERE t.state IN ('queued','retry_wait') AND t.next_at<=now() AND i.state='queued'
          AND EXISTS(SELECT 1 FROM unnest($1::bigint[],$2::text[],$3::text[]) AS route(org,hub,address)
            WHERE route.org=t.org_id AND route.hub=t.hub AND route.address=t.address)
        ORDER BY t.next_at,t.updated_at,t.id LIMIT 1 FOR UPDATE OF t SKIP LOCKED",
            &[&eligible_orgs, &eligible_hubs, &eligible_addresses],
        )
        .await?;
    let leg = rows.is_empty();
    if leg {
        // A large message goes to the first hub that has not refused it. The others wait
        // until it is sent, and then get their files one at a time.
        rows = tx
            .query(
                "SELECT f.id,f.org_id,f.inbox_id,f.hub,f.address,jsonb_build_object('path',t.source->'path','name',f.name),f.total,f.session_id,f.sha256,f.attempt
            FROM ot.net_leg_files f JOIN ot.net_sent_legs l USING (inbox_id,hub) JOIN ot.org_inbox i ON i.id=f.inbox_id
              JOIN ot.net_transfers t ON t.inbox_id=f.inbox_id AND t.file_no=f.file_no
            WHERE f.state IN ('queued','retry_wait') AND f.next_at<=now() AND l.state='queued'
              AND (NOT f.in_turn
                OR (i.state='queued' AND l.rank=(SELECT min(q.rank) FROM ot.net_sent_legs q WHERE q.inbox_id=f.inbox_id AND q.state='queued'))
                OR (i.state<>'queued' AND NOT EXISTS(SELECT 1 FROM ot.net_leg_files b WHERE b.org_id=f.org_id AND b.in_turn AND b.state IN ('preparing','uploading','confirming'))))
              AND EXISTS(SELECT 1 FROM unnest($1::bigint[],$2::text[],$3::text[]) AS route(org,hub,address)
                WHERE route.org=f.org_id AND route.hub=f.hub AND route.address=f.address)
            ORDER BY (i.state<>'queued'),f.next_at,l.rank,f.file_no LIMIT 1 FOR UPDATE OF f SKIP LOCKED",
                &[&eligible_orgs, &eligible_hubs, &eligible_addresses],
            )
            .await?;
    }
    for r in rows {
        let job = Job {
            leg,
            id: r.get(0),
            org: r.get(1),
            inbox: r.get(2),
            hub: r.get(3),
            address: r.get(4),
            source: r.get(5),
            total: r.get(6),
            session: r.get(7),
            sha: r.get(8),
            attempt: r.get(9),
        };
        let Some(part) = parts
            .iter()
            .find(|p| p.org_id == job.org && p.registered.contains(&job.hub) && p.hubs.iter().any(|(h, a)| h == &job.hub && a == &job.address))
        else {
            continue;
        };
        tx.execute(&format!("UPDATE {} SET state='preparing',attempt=attempt+1,error=NULL,updated_at=now() WHERE id=$1", table(leg)), &[&job.id]).await?;
        tx.commit().await?;
        return Ok(Some((job, part.clone())));
    }
    tx.commit().await?;
    Ok(None)
}

#[logged]
async fn progress(e: &Engine, leg: bool, id: &str, hub: &str, address: &str, state: &str, processed: i64, confirmed: i64) -> Result<()> {
    let c = e.db.get().await?;
    c.execute(
        &format!("UPDATE {} SET state=$4,processed=$5,confirmed=$6,updated_at=now() WHERE id=$1
        AND hub=$2 AND address=$3 AND state IN ('preparing','uploading','confirming')", table(leg)),
        &[&id, &hub, &address, &state, &processed, &confirmed],
    )
    .await?;
    Ok(())
}

/// The transfer worker's next upload, run to its end: the hub it went to.
#[cfg(test)]
#[nolog]
pub(super) async fn upload_one(e: &Arc<Engine>) -> Result<Option<String>> {
    let Some((job, part)) = claim(e, &HashSet::new()).await? else { return Ok(None) };
    let outcome = upload(e, &part, &job).await;
    settle(e, &job, outcome).await?;
    Ok(Some(job.hub))
}

/// Bounded stream; progress updates at most four times per second.
#[logged]
async fn body(e: &Arc<Engine>, job: &Job, offset: u64, length: u64) -> Result<reqwest::Body> {
    let path = job.source["path"].as_str().ok_or_else(|| permanent("staged attachment has no path"))?;
    let mut file = tokio::fs::File::open(path)
        .await
        .map_err(|_| permanent("staged attachment cannot be read; restore it or remove this file before sending"))?;
    file.seek(std::io::SeekFrom::Start(offset)).await?;
    let leg = job.leg;
    let context = (file.take(length), e.clone(), job.id.clone(), job.hub.clone(), job.address.clone(), offset, offset, Instant::now());
    let stream = futures::stream::try_unfold(context, move |(mut file, e, id, hub, address, mut at, confirmed, mut last)| async move {
        let mut bytes = vec![0u8; 64 * 1024];
        let n = file.read(&mut bytes).await?;
        if n == 0 {
            return Ok::<_, std::io::Error>(None);
        }
        bytes.truncate(n);
        at += n as u64;
        if last.elapsed() >= Duration::from_millis(250) {
            progress(&e, leg, &id, &hub, &address, "uploading", at as i64, confirmed as i64).await.map_err(std::io::Error::other)?;
            last = Instant::now();
        }
        Ok(Some((bytes, (file, e, id, hub, address, at, confirmed, last))))
    });
    Ok(reqwest::Body::wrap_stream(stream))
}

#[logged]
async fn json_response(e: &Engine, job: &Job, r: reqwest::Response) -> Result<Value> {
    let addr = job.address.as_str();
    let code = r.status().as_u16();
    if job.leg && code == 401 {
        // the hub forgot this organization, which registers again; another hub is not affected
        return Err(anyhow::anyhow!("the hub did not recognize this organization"));
    }
    if job.leg && code == 507 {
        return Err(permanent("the hub's disk is full"));
    }
    if code == 403 {
        let body = r.json::<Value>().await.unwrap_or(Value::Null);
        if let Some((tcode, detail)) = tokens::parse_hub_token_error(403, &body) {
            note_token_hold(e, addr, &tcode, &detail);
            return Err(anyhow::anyhow!("{detail}"));
        }
        return Err(permanent("attachment transfer HTTP 403; retry after correcting the cause"));
    }
    if matches!(code, 400 | 401 | 410 | 413 | 422) {
        return Err(permanent(&format!("attachment transfer HTTP {code}; retry after correcting the cause")));
    }
    Ok(r.error_for_status()?.json().await?)
}

#[logged]
async fn upload(e: &Arc<Engine>, p: &Part, job: &Job) -> Result<String> {
    let path = job.source["path"].as_str().ok_or_else(|| permanent("staged attachment has no path"))?;
    let digest = digest(std::path::Path::new(path), job.total as u64).await?;
    if job.sha.as_ref().is_some_and(|old| old != &digest) {
        return Err(permanent("staged attachment contents changed; remove it and attach it again"));
    }
    e.db.get().await?.execute(&format!("UPDATE {} SET sha256=$2 WHERE id=$1 AND hub=$3 AND address=$4", table(job.leg)), &[&job.id, &digest, &job.hub, &job.address]).await?;
    let health =
        transport::send_for(e, HTTP.get(format!("{}/healthz", job.address)).timeout(Duration::from_secs(5))).await?.error_for_status()?.json::<Value>().await?;
    let limit = AttachmentLimit::from_health(&health);
    if job.total as u64 > limit.bytes {
        return Err(permanent(&limit.message()));
    }
    let resumable = health["features"].as_array().is_some_and(|fs| fs.iter().any(|f| f == "uploads"));
    if !resumable {
        progress(e, job.leg, &job.id, &job.hub, &job.address, "uploading", 0, 0).await?;
        let result = json_response(
            e,
            job,
            transport::stream_for(e, |http| async move {Ok(http.post(format!("{}/api/attachments", job.address))
                .timeout(FILE_TIMEOUT)
                .header("X-Org-Auth", p.auth())
                .query(&[("name", job.source["name"].as_str().unwrap_or("file"))])
                .header(reqwest::header::CONTENT_LENGTH, job.total)
                .body(body(e, job, 0, job.total as u64).await?))})
                .await?,
        )
        .await?;
        return result["id"].as_str().map(str::to_owned).ok_or_else(|| anyhow::anyhow!("hub upload response has no attachment ID"));
    }
    let mut status = Value::Null;
    if let Some(id) = &job.session {
        let r = transport::send_for(e, HTTP.get(format!("{}/api/uploads/{id}", job.address)).timeout(Duration::from_secs(10)).header("X-Org-Auth", p.auth())).await?;
        if !matches!(r.status().as_u16(), 404 | 410) {
            status = json_response(e, job, r).await?;
        }
        // Missing, expired or damaged sessions start over; transient errors retain them.
    }
    if status.is_null() {
        status = json_response(
            e,
            job,
            transport::send_for(e, HTTP.post(format!("{}/api/uploads", job.address))
                .timeout(Duration::from_secs(10))
                .header("X-Org-Auth", p.auth())
                .json(&json!({"bytes":job.total,"name":job.source["name"],"sha256":digest})))
                .await?,
        )
        .await?;
        let id = status["id"].as_str().ok_or_else(|| anyhow::anyhow!("hub session response has no ID"))?;
        e.db.get().await?.execute(&format!("UPDATE {} SET session_id=$2,processed=0,confirmed=0 WHERE id=$1 AND hub=$3 AND address=$4", table(job.leg)), &[&job.id, &id, &job.hub, &job.address]).await?;
    }
    let id = status["id"].as_str().ok_or_else(|| anyhow::anyhow!("hub session response has no ID"))?.to_string();
    loop {
        let offset = status["offset"].as_u64().ok_or_else(|| anyhow::anyhow!("hub session response has no offset"))?;
        if offset > job.total as u64 || status["bytes"].as_i64() != Some(job.total) {
            return Err(permanent("hub upload session does not match this attachment"));
        }
        if status["complete"] == true {
            if offset != job.total as u64 {
                return Err(permanent("hub completed an attachment at the wrong size"));
            }
            return Ok(id);
        }
        let length = PIECE.min(job.total as u64 - offset);
        if length == 0 {
            return Err(anyhow::anyhow!("hub has all bytes but has not confirmed completion"));
        }
        progress(e, job.leg, &job.id, &job.hub, &job.address, "uploading", offset as i64, offset as i64).await?;
        let upload_id=&id;
        let r = transport::stream_for(e, |http| async move {Ok(http
            .patch(format!("{}/api/uploads/{upload_id}", job.address))
            .query(&[("offset", offset)])
            .timeout(FILE_TIMEOUT)
            .header("X-Org-Auth", p.auth())
            .header(reqwest::header::CONTENT_LENGTH, length)
            .body(body(e, job, offset, length).await?))})
            .await?;
        progress(e, job.leg, &job.id, &job.hub, &job.address, "confirming", (offset + length) as i64, offset as i64).await?;
        status = json_response(e, job, r).await?;
        if status["offset"].as_u64().unwrap_or(0) <= offset {
            return Err(anyhow::anyhow!("hub upload made no confirmed progress"));
        }
    }
}

#[logged]
async fn settle(e: &Engine, job: &Job, outcome: Result<String>) -> Result<()> {
    if let (true, Err(err)) = (job.leg, &outcome) {
        if err.is::<Permanent>() {
            // this hub does not get the message; the others go on, and with none left it goes as an ordinary one
            legs::refused(e, job.inbox, &job.hub, &err.to_string()).await?;
            kick(e);
            return Ok(());
        }
    }
    let mut c = e.db.get().await?;
    let tx = c.transaction().await?;
    match outcome {
        Ok(id) => {
            tx.execute(
                &format!("UPDATE {} SET state='complete',processed=total,confirmed=total,result_id=$2,error=NULL,updated_at=now()
                  WHERE id=$1 AND hub=$3 AND address=$4 AND state IN ('preparing','uploading','confirming')", table(job.leg)),
                &[&job.id, &id, &job.hub, &job.address],
            )
            .await?;
        }
        Err(err) => {
            let state = if err.is::<Permanent>() { "failed" } else { "retry_wait" };
            let error = err.downcast_ref::<reqwest::Error>().map(short_error).unwrap_or_else(|| crate::util::gist(&err.to_string(), 300));
            let delay = (2i32.pow((job.attempt as u32).min(8))).min(300);
            let n = tx
                .execute(
                    &format!("UPDATE {} SET state=$2,error=$3,next_at=now()+make_interval(secs=>$4),updated_at=now()
                      WHERE id=$1 AND hub=$5 AND address=$6 AND state IN ('preparing','uploading','confirming')", table(job.leg)),
                    &[&job.id, &state, &error, &(delay as f64), &job.hub, &job.address],
                )
                .await?;
            if n > 0 {
                tx.execute("UPDATE ot.org_inbox SET last_err=$2 WHERE id=$1 AND state='queued'", &[&job.inbox,&error]).await?;
                if state == "failed" { failures::record(&tx,job.org,&job.id,true,&error).await?; }
            }
        }
    }
    tx.commit().await?;
    drop(c);
    changes::notify_id(e, job.org, vec![Change::OrgInbox]);
    kick(e);
    Ok(())
}

/// Loopback-only proof entry: real spool, database, HTTP stream and result
/// persistence, without registering any real network identity.
#[cfg(debug_assertions)]
#[logged]
pub(super) async fn rig_attempt(e: &Arc<Engine>, org: i64, args: &Value) -> Result<Value> {
    let address = args["address"].as_str().unwrap_or("");
    let url = reqwest::Url::parse(address)?;
    anyhow::ensure!(
        url.scheme() == "http" && url.host_str() == Some("127.0.0.1") && url.username().is_empty() && url.password().is_none(),
        "rig transfer needs loopback HTTP"
    );
    let part = Part {
        org_id: org,
        slug: "rig".into(),
        name: "rig".into(),
        net_slug: "rig.transfer".into(),
        secret: "synthetic-proof".into(),
        hubs: vec![("rig-transfer".into(), address.into())],
        registered: HashSet::from(["rig-transfer".into()]),
    };
    if args["action"] == "notifications" {
        failures::dispatch(e).await?;
        return Ok(json!({"ok":true}));
    }
    if args["action"] == "workers" {
        anyhow::ensure!(offline(), "worker proof requires network-offline rig");
        e.net.parts.store(Arc::new(vec![part]));
        if !e.net.rig_workers.swap(true, std::sync::atomic::Ordering::SeqCst) {
            start(e);
        }
        return Ok(json!({"ok":true}));
    }
    if args["action"] == "receive" {
        let message = &args["message"];
        let ack = deliver_inbound(e, &part, "rig-transfer", address, message).await?;
        return Ok(json!({"ack":ack}));
    }
    if args["action"] == "drain" {
        drain(e, &[part]).await?;
        return Ok(json!({"ok":true}));
    }
    if args["action"] == "plan" {
        let total = args["bytes"].as_u64().unwrap_or(1024).min(32 * 1024 * 1024);
        let path = e.cfg.path(&crate::util::uid("rig-transfer"));
        if args["missing"] != true {
            tokio::fs::write(&path, vec![b'x'; total as usize]).await?;
        }
        let count = args["file_count"].as_u64().unwrap_or(1).clamp(1,10);
        let files: Vec<Value> = (0..count).map(|n| json!({"path":path.to_string_lossy(),"name":format!("proof-{n}.bin"),"bytes":total})).collect();
        let by = args["by"].as_str().unwrap_or("user");
        let sender = if by == "user" { None } else {
            e.db.get().await?.query_opt("SELECT id,generation FROM ot.agents WHERE org_id=$1 AND name=$2", &[&org,&by]).await?.map(|r| (r.get(0),r.get(1)))
        };
        let (uid, _, queued_ids) = queue_row(e, org, "peer.rig", "transfer proof", by, sender, "message", &files, None, &[], &[], None, false, None).await?;
        let c = e.db.get().await?;
        let inbox: i64 = c.query_one("SELECT id FROM ot.org_inbox WHERE uid=$1", &[&uid]).await?.get(0);
        drop(c);
        if args["unbound"] == true {
            return Ok(json!({"id":queued_ids[0],"ids":queued_ids,"inbox":inbox,"queued":true}));
        }
        let available = ready(e, org, inbox, "rig-transfer", address, &files).await?;
        let c = e.db.get().await?;
        let ids: Vec<String> = c.query("SELECT id FROM ot.net_transfers WHERE inbox_id=$1 ORDER BY file_no", &[&inbox]).await?.iter().map(|r|r.get(0)).collect();
        return Ok(json!({"id":ids[0],"ids":ids,"inbox":inbox,"ready":available.is_some(),"queued_ids":queued_ids}));
    }
    let id = args["id"].as_str().unwrap_or("");
    let c = e.db.get().await?;
    let r = c
        .query_one(
            "SELECT id,org_id,inbox_id,hub,address,source,total,session_id,sha256,attempt FROM ot.net_transfers WHERE id=$1 AND org_id=$2",
            &[&id, &org],
        )
        .await?;
    let job = Job {
        leg: false,
        id: r.get(0),
        org: r.get(1),
        inbox: r.get(2),
        hub: r.get(3),
        address: r.get(4),
        source: r.get(5),
        total: r.get(6),
        session: r.get(7),
        sha: r.get(8),
        attempt: r.get(9),
    };
    anyhow::ensure!(job.address == address, "rig transfer address changed");
    c.execute("UPDATE ot.net_transfers SET state='preparing',attempt=attempt+1 WHERE id=$1", &[&id]).await?;
    drop(c);
    let result = upload(e, &part, &job).await;
    settle(e, &job, result).await?;
    let c = e.db.get().await?;
    let state: String = c.query_one("SELECT state FROM ot.net_transfers WHERE id=$1", &[&id]).await?.get(0);
    Ok(json!({"state":state}))
}
