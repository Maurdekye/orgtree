//! Project holders of the org mailbox, and hub threading (USER 2026-11-03 m99ee62b87e70, mdf5da6c51202,
//! m896fa990fc53, m63e16cf45188; spec org-inbox-queue-spec.md rev 2, D5-D8, D13, D14).
//!
//! Routing order for one received row (called from `publish_new` and `release_page`; Do not disturb acts first):
//! 1. a hub reply to an agent's own message goes to that agent alone (D13);
//! 2. a follow-up to the sender's own earlier message goes to its recipients (D14);
//! 3. otherwise every holder: agents as copies, projects as one queued job each (D6, D8).
//!
//! ⚠ AUTHORITY: every job and copy keeps `sender` = the exact envelope peer. Only this module writes
//! `mail.extra.org_inbox` and `mail.extra.outside_job`; a worker's reply right comes from them (D10), never
//! from a caller's arguments.

use super::*;
use tokio_postgres::Transaction;

use crate::domain::replies;

/// One job inserted into a project's mailbox.
pub(super) struct Job {
    pub project: i64,
    pub name: String,
    pub mail: String,
    /// where its spark starts on the canvas: the thread's node for a job of thread mail, else the org mailbox
    /// (`hub_threads::spark_end_of`)
    pub spark: String,
}

/// What a routed row produced, for the post-commit wakes.
pub(super) struct Published {
    pub route: Route,
    pub copies: Vec<(i64, String, String, bool)>,
    pub jobs: Vec<Job>,
    pub changed: bool,
    /// kept back while its hub thread's create-and-bind is pending (`thread_held`): nobody was told
    pub held: bool,
    /// the row lies in a hub thread: who it reached and by which route, for `thread.mail.waiting` after commit
    pub thread_mail: Vec<crate::domain::hub_threads::ThreadMail>,
    /// the row's hub thread had no binder and got one (`hub_thread_ops::bind_on_first_mail`): what that tells
    /// after the commit (`super::thread_bound`); empty otherwise
    pub after: crate::domain::hub_thread_ops::FirstBound,
}

/// What `thread.mail.waiting` says of a row that lies in a hub thread (none for the main conversation).
#[logged]
fn in_thread(row: &Value, route: &'static str, only: Vec<i64>) -> Vec<crate::domain::hub_threads::ThreadMail> {
    match (row["peer"].as_str(), row["hub_thread"].as_str()) {
        (Some(peer), Some(thread)) => vec![crate::domain::hub_threads::ThreadMail { peer: peer.to_string(), thread: thread.to_string(), route, only }],
        _ => Vec::new(),
    }
}

/// A row of a hub thread nobody is bound to gives the thread its binder (`hub_thread_ops::bind_on_first_mail`; USER
/// 2026-12-04 m3f1af8bc29a9). Called for every received row at the moment the org first holds it, WHETHER OR NOT
/// it is delivered now: before it is routed (`publish`), and before it is kept back for Org Do not disturb or
/// behind a backlog (`super::publish_new`, `super::release_thread_held`). A row kept back and never bound could be
/// pulled by a holder, marked read and so never routed, which left the thread without a binder and the holder
/// unable to answer in it (review 2026-12-04, @threads-astra). Returns what to publish after the commit.
#[logged]
pub(super) async fn bind_thread(engine: &Engine, tx: &Transaction<'_>, org: i64, raw: &Value, row: &Value) -> Result<crate::domain::hub_thread_ops::FirstBound> {
    let (Some(peer), Some(name)) = (row["peer"].as_str(), row["hub_thread"].as_str()) else { return Ok(Default::default()) };
    // mail of a thread that was removed never binds the thread that took its name
    if !crate::domain::hub_threads::row_in_todays_thread(tx, org, row).await? {
        return Ok(Default::default());
    }
    let multi = crate::feed::groups::effective_settings(raw, &engine.settings.defaults())["org_inbox_multi_holder"].as_bool().unwrap_or(false);
    crate::domain::hub_thread_ops::bind_on_first_mail(tx, org, peer, name, row["id"].as_i64().unwrap_or(0), multi).await
}

/// Route and publish one received `org_inbox` row (D5 steps 2-4).
#[logged]
pub(super) async fn publish(engine: &Engine, tx: &Transaction<'_>, org: i64, raw: &Value, row: &Value) -> Result<Published> {
    // threaded is decided once, before routing (review item 3): a reply whose references resolve never reaches the
    // acting weak link; with every owner cut off it waits for the holders
    // A hub thread with a handler inside the org comes first: its mail goes to that handler and never to the
    // mailbox's holders (USER 2026-12-03 m3bdf028e3871, plan section 4). An unbound thread routes as the mailbox
    // always did, D13/D14 within that one conversation (`thread_owners`).
    // A thread nobody is bound to gets its binder now, before the row is routed (USER 2026-12-04 m3f1af8bc29a9):
    // every thread that carries mail has a binder, and with it a node on the canvas.
    let after = bind_thread(engine, tx, org, raw, row).await?;
    if let Some(way) = crate::domain::hub_threads::route_in(tx, org, row).await? {
        let mut p = publish_thread(tx, org, row, way).await?;
        p.after = after;
        return Ok(p);
    }
    let (threads, resolved) = threaded(tx, org, row).await?;
    if let Some(mut p) = threads {
        p.after = after;
        return Ok(p);
    }
    let arrival = if resolved { super::Arrival::Thread } else { super::Arrival::New };
    let (route, changed) = route_tx(tx, org, None, raw, &engine.settings.defaults(), arrival).await?;
    let copies = publish_row(tx, org, &route.to, row).await?;
    let jobs = publish_jobs(tx, org, &route.projects, row).await?;
    record_projects(tx, row, &copies, &jobs).await?;
    let thread_mail = in_thread(row, "mailbox", copies.iter().map(|c| c.0).collect());
    Ok(Published { route, copies, jobs, changed, held: false, thread_mail, after })
}

/// Whether this job (its mail's uid) was made under this binding of its hub thread.
#[logged]
async fn job_of_link(tx: &Transaction<'_>, org: i64, job: &str, link: i64) -> Result<bool> {
    Ok(tx
        .query_opt("SELECT 1 FROM ot.mail WHERE org_id=$1 AND uid=$2 AND extra->'org_inbox'->>'thread_link' = $3::text", &[&org, &job, &link.to_string()])
        .await?
        .is_some())
}

/// A row in a hub thread that has a handler inside the org (`hub_threads::route_in` decided how; USER 2026-12-03
/// m3bdf028e3871, plan section 4). No copy goes to the mailbox's holders.
#[logged]
async fn publish_thread(tx: &Transaction<'_>, org: i64, row: &Value, way: crate::domain::hub_threads::In) -> Result<Published> {
    use crate::domain::hub_threads::In;
    match way {
        // create-and-bind is pending: kept back, in order, until that is settled (`super::release_thread_held`)
        In::Held => {
            tx.execute("UPDATE ot.org_inbox SET thread_held=true WHERE uid=$1", &[&row["uid"].as_str().unwrap_or("")]).await?;
            let route = Route { to: Vec::new(), waiting: false, projects: Vec::new() };
            Ok(Published { route, copies: Vec::new(), jobs: Vec::new(), changed: false, held: true, thread_mail: Vec::new(), after: Default::default() })
        }
        // the binder alone; a halted or frozen binder's copy waits in its own mailbox
        In::Agent { id, name } => {
            let to = vec![name];
            let copies = publish_row(tx, org, &to, row).await?;
            let thread_mail = in_thread(row, "binder", vec![id]);
            Ok(Published { route: Route { to, waiting: false, projects: Vec::new() }, copies, jobs: Vec::new(), changed: false, held: false, thread_mail, after: Default::default() })
        }
        // a reply to what weak thread links wrote: to them; an agent binder reads along (one passive copy)
        In::Weak { agents, binders } => {
            let to: Vec<String> = agents.iter().map(|a| a.1.clone()).collect();
            let mut copies = publish_row(tx, org, &to, row).await?;
            // the event names everyone who got this mail: the weak links, and the agent binder with its passive
            // copy, once (review 2026-12-04, finding 6). A project binder gets no copy, so it is not named.
            let mut told: Vec<i64> = agents.iter().map(|a| a.0).collect();
            for (bid, _) in &binders {
                if !told.contains(bid) {
                    told.push(*bid);
                }
            }
            let mut after = row.clone();
            after["delivered_to"] = delivered_with(row, &to.iter().map(String::as_str).collect::<Vec<_>>());
            // one passive copy per agent binder (several while the org allows several holders)
            for (bid, bname) in binders {
                let mail = passive_copy(tx, org, (bid, bname.as_str()), row, &to).await?;
                record_delivered(tx, &after, &[bname.as_str()]).await?;
                after["delivered_to"] = delivered_with(&after, &[bname.as_str()]);
                // never a wake: it is a copy to read at the binder's next turn
                copies.push((bid, bname, mail, false));
            }
            let thread_mail = in_thread(row, "weak", told);
            Ok(Published { route: Route { to, waiting: false, projects: Vec::new() }, copies, jobs: Vec::new(), changed: false, held: false, thread_mail, after: Default::default() })
        }
        In::Binders { agents, projects } => publish_binders(tx, org, row, agents, projects).await,
        // the project's queue, by its own rules within this thread: D13 (the worker whose job reply is answered) and
        // D14 (a follow-up to a message the project already has a job for) count only for jobs made under this
        // binding; anything else is one new job
        In::Project { id, name, link } => publish_project(tx, org, row, id, name, link).await,
    }
}

/// One received row of a hub thread bound to a project: the queue's own rules within this thread (`link`: the
/// binding). The single binder's arm of `publish_thread`, and each project of several binders.
#[logged]
async fn publish_project(tx: &Transaction<'_>, org: i64, row: &Value, id: i64, name: String, link: i64) -> Result<Published> {
    // the job carries the binding (`insert_job`): a worker's right to write in the thread comes with it
    let mut row = row.clone();
    row["thread_link"] = json!(link);
    let (owners, _) = thread_owners(tx, org, &row).await?;
    let mut copies = Vec::new();
    let mut jobs = Vec::new();
    let mut agents: Vec<String> = Vec::new();
    let mut followed = false;
    for owner in owners {
        match owner {
            Owner::Sent { name: worker, job: Some(job) } => {
                if !job_of_link(tx, org, &job, link).await? {
                    continue;
                }
                let c = publish_row(tx, org, std::slice::from_ref(&worker), &row).await?;
                row["delivered_to"] = delivered_with(&row, &[worker.as_str()]);
                stamp_outside_job(tx, &c, &job).await?;
                copies.extend(c);
                agents.push(worker);
            }
            Owner::Got { id: nid, kind, o_uid, .. } => {
                if followed || kind == "agent" || nid != id {
                    continue;
                }
                let under = tx
                    .query_opt(
                        "SELECT 1 FROM ot.mail WHERE org_id=$1 AND recipient_agent_id=$2 AND extra->'org_inbox'->>'uid' = $3 AND extra->'org_inbox'->>'thread_link' = $4::text LIMIT 1",
                        &[&org, &id, &o_uid, &link.to_string()],
                    )
                    .await?
                    .is_some();
                if !under {
                    continue;
                }
                follow_up(tx, org, id, &name, &row, &o_uid, &mut copies, &mut jobs).await?;
                followed = true;
            }
            Owner::Sent { .. } => {}
        }
    }
    if copies.is_empty() && jobs.is_empty() && !followed {
        // one job per message no earlier one covers (D8), the project row locked as `publish_jobs` locks it
        let live = tx
            .query_opt("SELECT 1 FROM ot.agents WHERE id=$1 AND org_id=$2 AND kind='project' AND state='live' FOR NO KEY UPDATE", &[&id, &org])
            .await?
            .is_some();
        if live {
            let mail = insert_job(tx, org, id, &name, &row, "pending", json!({})).await?;
            jobs.push(Job { project: id, name: name.clone(), mail, spark: crate::domain::hub_threads::spark_end_of(&row) });
        }
    }
    let via_project = followed || !jobs.is_empty();
    if via_project {
        // recorded like any job: the agents, then the project
        let all: Vec<&str> = agents.iter().map(String::as_str).chain(std::iter::once(name.as_str())).collect();
        let blank = json!({ "uid": row["uid"], "delivered_to": row["delivered_to"] });
        record_delivered(tx, &blank, &all).await?;
    }
    // workers told directly hear `thread.mail.waiting` now; a queued job says it when it is handed out
    let thread_mail = in_thread(&row, "project", copies.iter().map(|c| c.0).collect());
    let projects = if via_project { vec![name] } else { Vec::new() };
    Ok(Published { route: Route { to: agents, waiting: false, projects }, copies, jobs, changed: false, held: false, thread_mail, after: Default::default() })
}

/// Several binders of one thread (`In::Binders`): the binders that own what the row quotes (D13: an agent binder
/// that sent it, a project binder whose worker sent it through a job of that binding; D14: the binders the
/// contact's own quoted mail went to), else every binder: the agents that can run (each one, as waiting copies,
/// when none can; nobody stands in), and each project by its queue's own rules within this thread.
#[logged]
async fn publish_binders(tx: &Transaction<'_>, org: i64, row: &Value, agents: Vec<(i64, String)>, projects: Vec<(i64, String, i64)>) -> Result<Published> {
    let peer = row["peer"].as_str().unwrap_or("");
    let thread = row["hub_thread"].as_str();
    let refs = org_refs(row);
    let mut own_agents: Vec<(i64, String)> = Vec::new();
    let mut own_projects: Vec<(i64, String, i64)> = Vec::new();
    if !refs.is_empty() {
        let quoted = tx
            .query(
                "SELECT o.dir, o.sender_agent_id, o.delivered_to, m.extra->'org_inbox'->>'thread_link'
                   FROM ot.org_inbox o LEFT JOIN ot.mail m ON m.org_id = o.org_id AND m.uid = o.via_job
                  WHERE o.org_id = $1 AND o.uid = ANY($2) AND o.peer = $3 AND o.hub_thread IS NOT DISTINCT FROM $4::text",
                &[&org, &refs, &peer, &thread],
            )
            .await?;
        for q in &quoted {
            let (dir, sender, delivered, link): (String, Option<i64>, Value, Option<String>) = (q.get(0), q.get(1), q.get(2), q.get(3));
            if dir == "out" {
                match link.and_then(|l| l.parse::<i64>().ok()) {
                    // a worker's answer through its job: the project bound by that link
                    Some(l) => own_projects.extend(projects.iter().filter(|p| p.2 == l).cloned()),
                    None => own_agents.extend(agents.iter().filter(|a| Some(a.0) == sender).cloned()),
                }
            } else {
                let got: Vec<&str> = delivered.as_array().into_iter().flatten().filter_map(Value::as_str).collect();
                own_agents.extend(agents.iter().filter(|a| got.contains(&a.1.as_str())).cloned());
                own_projects.extend(projects.iter().filter(|p| got.contains(&p.1.as_str())).cloned());
            }
        }
        own_agents.sort();
        own_agents.dedup();
        own_projects.sort();
        own_projects.dedup();
    }
    let owned = !own_agents.is_empty() || !own_projects.is_empty();
    let (to_agents, to_projects) = if owned {
        (own_agents, own_projects)
    } else {
        // as the holders: those that can run; with none, each keeps a waiting copy (a thread has no stand-in)
        let names: Vec<String> = agents.iter().map(|a| a.1.clone()).collect();
        let ready = super::runnable(tx, org, &names).await?;
        let to = if ready.is_empty() { agents } else { agents.into_iter().filter(|a| ready.contains(&a.1)).collect() };
        (to, projects)
    };
    let to: Vec<String> = to_agents.iter().map(|a| a.1.clone()).collect();
    let mut copies = publish_row(tx, org, &to, row).await?;
    let mut thread_mail = in_thread(row, "binder", to_agents.iter().map(|a| a.0).collect());
    let mut row = row.clone();
    row["delivered_to"] = delivered_with(&row, &to.iter().map(String::as_str).collect::<Vec<_>>());
    let mut route = Route { to, waiting: false, projects: Vec::new() };
    let mut jobs = Vec::new();
    for (id, name, link) in to_projects {
        let p = publish_project(tx, org, &row, id, name, link).await?;
        // the next project's record starts from what this one wrote
        let now: Value = tx.query_one("SELECT delivered_to FROM ot.org_inbox WHERE uid = $1", &[&row["uid"].as_str().unwrap_or("")]).await?.get(0);
        row["delivered_to"] = now;
        route.to.extend(p.route.to);
        route.projects.extend(p.route.projects);
        copies.extend(p.copies);
        jobs.extend(p.jobs);
        thread_mail.extend(p.thread_mail);
    }
    Ok(Published { route, copies, jobs, changed: false, held: false, thread_mail, after: Default::default() })
}

/// One passive copy of a reply in a hub thread for the thread's agent binder, when the reply itself went to the
/// weak thread links it answers (`to`): a notice to read, never a wake. The outside peer stays its sender, and
/// `extra.thread_copy` says why the binder holds it (`hub_threads::copy_note` words the wrapper line).
#[logged]
async fn passive_copy(tx: &Transaction<'_>, org: i64, binder: (i64, &str), row: &Value, to: &[String]) -> Result<String> {
    let quotes = replies::snapshots(row.get("reply_to"), row.get("replies"));
    let reply = quotes.first().cloned();
    let peer = row["peer"].as_str().unwrap_or("");
    let body = row["body"].as_str().unwrap_or("");
    let kind = row["kind"].as_str().unwrap_or("message");
    let ev = crate::events::ordinary(peer, kind, true, body);
    let extra = json!({ "org_inbox_source": row["uid"], "hub_thread": row["hub_thread"], "thread_copy": { "dir": "in", "to": to.join(", ") } });
    let mail_uid = uid("m");
    tx.execute(
        "INSERT INTO ot.mail(uid,org_id,sender,recipient_kind,recipient_agent_id,recipient_name,kind,body,attachments,reply_to,ev,state,net_id,net_hub,replies,extra,notice)
         VALUES($1,$2,$3,'agent',$4,$5,$6,$7,$8,$9,$10,'pending',$11,$12,$13,$14,true)",
        &[&mail_uid, &org, &peer, &binder.0, &binder.1, &kind, &crate::util::pg_text(body).as_ref(),
          &crate::util::pg_json(&row["attachments"]).as_ref(), &crate::util::pg_json_option(&reply).as_ref(),
          &crate::util::pg_json(&ev).as_ref(), &row["net_id"].as_str(), &row["hub"].as_str(),
          &json!(quotes), &extra],
    )
    .await?;
    Ok(mail_uid)
}

/// `delivered_to` also names the projects that got a job, after the agents (delivery order).
#[logged]
async fn record_projects(tx: &Transaction<'_>, row: &Value, copies: &[(i64, String, String, bool)], jobs: &[Job]) -> Result<()> {
    if jobs.is_empty() {
        return Ok(());
    }
    let agents: Vec<&str> = copies.iter().map(|c| c.1.as_str()).collect();
    let mut after = row.clone();
    after["delivered_to"] = delivered_with(row, &agents);
    let names: Vec<&str> = jobs.iter().map(|j| j.name.as_str()).collect();
    record_delivered(tx, &after, &names).await
}

/// One pending job per project holder, locking the project rows in id order (D8).
#[logged]
async fn publish_jobs(tx: &Transaction<'_>, org: i64, projects: &[String], row: &Value) -> Result<Vec<Job>> {
    if projects.is_empty() {
        return Ok(Vec::new());
    }
    let rows = tx
        .query(
            "SELECT id, name FROM ot.agents WHERE org_id=$1 AND name=ANY($2) AND kind='project' AND state='live' ORDER BY id FOR NO KEY UPDATE",
            &[&org, &projects],
        )
        .await?;
    let mut jobs = Vec::new();
    for r in rows {
        let (id, name): (i64, String) = (r.get(0), r.get(1));
        let mail = insert_job(tx, org, id, &name, row, "pending", json!({})).await?;
        jobs.push(Job { project: id, name, mail, spark: crate::domain::hub_threads::spark_end_of(row) });
    }
    Ok(jobs)
}

/// The job row (D8): the exact outside peer as sender, no agent identity, `extra.org_inbox` marking it.
#[logged]
async fn insert_job(tx: &Transaction<'_>, org: i64, project: i64, name: &str, row: &Value, state: &str, more: Value) -> Result<String> {
    let quotes = replies::snapshots(row.get("reply_to"), row.get("replies"));
    let reply = quotes.first().cloned();
    let peer = row["peer"].as_str().unwrap_or("");
    let body = row["body"].as_str().unwrap_or("");
    let kind = row["kind"].as_str().unwrap_or("message");
    let ev = crate::events::ordinary(peer, kind, false, body);
    let mut extra = json!({ "org_inbox": { "uid": row["uid"], "peer": peer } });
    // A job of mail in a hub thread names the thread and, for a project-bound thread, the binding it came by
    // (`publish_thread`): inside `org_inbox`, so a relayed child job carries both (USER 2026-12-03 m3bdf028e3871).
    if let Some(thread) = row["hub_thread"].as_str() {
        extra["org_inbox"]["hub_thread"] = json!(thread);
        if let Some(link) = row["thread_link"].as_i64() {
            extra["org_inbox"]["thread_link"] = json!(link);
        }
    }
    if let (Some(x), Some(m)) = (extra.as_object_mut(), more.as_object()) {
        for (k, v) in m {
            x.insert(k.clone(), v.clone());
        }
    }
    let mail_uid = uid("m");
    tx.execute(
        "INSERT INTO ot.mail(uid,org_id,sender,recipient_kind,recipient_agent_id,recipient_name,kind,body,attachments,reply_to,ev,state,net_id,net_hub,replies,extra)
         VALUES($1,$2,$3,'agent',$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15)",
        &[&mail_uid, &org, &peer, &project, &name, &kind, &crate::util::pg_text(body).as_ref(),
          &crate::util::pg_json(&row["attachments"]).as_ref(), &crate::util::pg_json_option(&reply).as_ref(),
          &crate::util::pg_json(&ev).as_ref(), &state, &row["net_id"].as_str(), &row["hub"].as_str(),
          &json!(quotes), &extra],
    )
    .await?;
    Ok(mail_uid)
}

/// Stamp `extra.outside_job` on these copies (D10: the worker's reply right travels with the thread).
#[logged]
async fn stamp_outside_job(tx: &Transaction<'_>, copies: &[(i64, String, String, bool)], job: &str) -> Result<()> {
    let uids: Vec<&str> = copies.iter().map(|c| c.2.as_str()).collect();
    tx.execute("UPDATE ot.mail SET extra = extra || jsonb_build_object('outside_job', $2::text) WHERE uid = ANY($1)", &[&uids, &job]).await?;
    Ok(())
}

/// A node by id that can still receive: live. Halted or frozen ones count (they get it waiting).
#[logged]
async fn live_node(tx: &Transaction<'_>, org: i64, id: i64) -> Result<Option<(String, String)>> {
    Ok(tx
        .query_opt("SELECT name, kind FROM ot.agents WHERE org_id=$1 AND id=$2 AND state='live'", &[&org, &id])
        .await?
        .map(|r| (r.get(0), r.get(1))))
}

#[logged]
async fn live_by_name(tx: &Transaction<'_>, org: i64, name: &str) -> Result<Option<(i64, String)>> {
    Ok(tx
        .query_opt("SELECT id, kind FROM ot.agents WHERE org_id=$1 AND name=$2 AND state='live'", &[&org, &name])
        .await?
        .map(|r| (r.get(0), r.get(1))))
}

/// The org-mailbox rows a received row quotes (in order): `box = org` references.
#[nolog]
fn org_refs(row: &Value) -> Vec<String> {
    replies::snapshots(row.get("reply_to"), row.get("replies"))
        .iter()
        .filter(|q| q["box"] == "org")
        .filter_map(|q| q["id"].as_str().map(str::to_string))
        .collect()
}

/// The agent or project `id` that can still own a thread: live, or retired (archived), whose copy waits for a rehire.
#[logged]
async fn owner_by_id(tx: &Transaction<'_>, org: i64, id: i64) -> Result<Option<(String, String, bool)>> {
    Ok(tx
        .query_opt("SELECT name, kind, state='live' FROM ot.agents WHERE org_id=$1 AND id=$2 AND state IN ('live','archived')", &[&org, &id])
        .await?
        .map(|r| (r.get(0), r.get(1), r.get(2))))
}

#[logged]
async fn owner_by_name(tx: &Transaction<'_>, org: i64, name: &str) -> Result<Option<(i64, String, bool)>> {
    Ok(tx
        .query_opt("SELECT id, kind, state='live' FROM ot.agents WHERE org_id=$1 AND name=$2 AND state IN ('live','archived')", &[&org, &name])
        .await?
        .map(|r| (r.get(0), r.get(1), r.get(2))))
}

/// A: whether a retired node still holds its primary grant (the grant stands): its threads wait for it (@coordinator-opus
/// Q1; USER 2026-11-25 mff1aa564451b A, "frozen or retired with its grant intact, it waits"). A replaced or revoked
/// one, primary or weak, is cut off ("removing the link cuts it off").
#[logged]
async fn was_holder(tx: &Transaction<'_>, org: i64, name: &str) -> Result<bool> {
    Ok(tx
        .query_opt("SELECT 1 FROM ot.audiences WHERE org_id=$1 AND grantee=$2 AND grantor='@extern' AND revoked_at IS NULL", &[&org, &name])
        .await?
        .is_some())
}

/// A: an agent keeps its threads while it holds a link (primary or weak) and is live, or is retired with its primary
/// grant standing (it waits for a rehire).
#[logged]
async fn keeps_thread(tx: &Transaction<'_>, org: i64, name: &str, live: bool) -> Result<bool> {
    Ok(if live { super::mailbox_link(tx, org, name).await?.is_some() } else { was_holder(tx, org, name).await? })
}

/// How a reply reaches one owner of a message it answers.
enum Owner {
    /// D13: the agent that sent the answered mail as the org; the job its send travelled with, if any
    Sent { name: String, job: Option<String> },
    /// D14: a node the outside party's own earlier message was delivered to
    Got { name: String, id: i64, kind: String, o_uid: String, o_net: Option<String> },
}

impl Owner {
    #[nolog]
    fn name(&self) -> &str {
        match self {
            Owner::Sent { name, .. } | Owner::Got { name, .. } => name,
        }
    }
}

/// The owners of the messages a received row answers (D13 sender, D14 recipients), each once in reference order, and
/// whether any reference resolved to a message of this org (`threaded`, `pullable`).
#[logged]
async fn thread_owners(tx: &Transaction<'_>, org: i64, row: &Value) -> Result<(Vec<Owner>, bool)> {
    let peer = row["peer"].as_str().unwrap_or("");
    let mut owners: Vec<Owner> = Vec::new();
    let mut resolved = false;
    if !peer.starts_with("@net:") && !peer.starts_with("@org:") {
        return Ok((owners, false));
    }
    // D13 and D14 never cross conversations: a reply follows only messages of its own hub thread, or of the main
    // conversation when it lies in none (NULL on both sides; USER 2026-12-03 m3bdf028e3871)
    let thread = row["hub_thread"].as_str();
    for id in &org_refs(row) {
        // D13: one of this org's own sent messages
        if let Some(sent) = tx
            .query_opt(
                "SELECT sender_agent_id, via_job, via_weak FROM ot.org_inbox WHERE org_id=$1 AND uid=$2 AND dir='out' AND peer=$3 AND hub_thread IS NOT DISTINCT FROM $4::text",
                &[&org, id, &peer, &thread],
            )
            .await?
        {
            resolved = true;
            let (sender, via, weak): (Option<i64>, Option<String>, bool) = (sent.get(0), sent.get(1), sent.get(2));
            // B: the user's own mail from the org mailbox has no agent owner: the holders get the reply
            let Some(sender) = sender else { continue };
            let Some((name, _, live)) = owner_by_id(tx, org, sender).await? else { continue };
            // a job's worker keeps its job thread while live (H covers the job itself); a weak sender only while it is
            // live and holds its link; anyone else by A
            let keeps = if via.is_some() { live } else if weak { live && super::mailbox_link(tx, org, &name).await?.is_some() } else { keeps_thread(tx, org, &name, live).await? };
            if !keeps {
                continue;
            }
            owners.push(Owner::Sent { name, job: via });
            continue;
        }
        // D14: the sender's own earlier message
        let Some(orig) = tx
            .query_opt(
                "SELECT uid, net_id, delivered_to, pulled_by FROM ot.org_inbox WHERE org_id=$1 AND uid=$2 AND dir='in' AND peer=$3 AND set_aside_at IS NULL AND hub_thread IS NOT DISTINCT FROM $4::text",
                &[&org, id, &peer, &thread],
            )
            .await?
        else {
            continue;
        };
        resolved = true;
        let (o_uid, o_net): (String, Option<String>) = (orig.get(0), orig.get(1));
        let delivered: Value = orig.get(2);
        let mut names: Vec<String> = delivered.as_array().into_iter().flatten().filter_map(|v| v.as_str().map(str::to_string)).collect();
        if names.is_empty() {
            if let Some(p) = orig.get::<_, Option<i64>>(3) {
                if let Some((name, _, true)) = owner_by_id(tx, org, p).await? {
                    names.push(name);
                }
            }
        }
        for name in names {
            let Some((nid, kind, live)) = owner_by_name(tx, org, &name).await? else { continue };
            // A: an agent keeps the thread while it holds a link; any other goes to the holders
            if kind == "agent" && !keeps_thread(tx, org, &name, live).await? {
                continue;
            }
            if kind != "agent" && !live {
                continue;
            }
            owners.push(Owner::Got { name, id: nid, kind, o_uid: o_uid.clone(), o_net: o_net.clone() });
        }
    }
    // each owner once, in reference order
    let mut seen: Vec<String> = Vec::new();
    owners.retain(|o| if seen.iter().any(|n| n == o.name()) { false } else { seen.push(o.name().to_string()); true });
    Ok((owners, resolved))
}

/// F (USER 2026-11-25 mff1aa564451b): a holder pulling during the org's Do not disturb never takes another agent's
/// reply: a held row whose thread has owners is pullable only by one of them; those rows are delivered to their
/// owners when Do not disturb ends.
///
/// `mailbox`: the puller may take the mailbox's own mail (it holds the mailbox). An agent that is here only as a
/// thread's binder takes that thread's mail and nothing else: a row that no thread of today owns (the main
/// conversation, a thread nobody is bound to, or mail of a thread that was removed and whose name another thread
/// has now, which `route_in` passes by) is the mailbox's, never the binder's (review 2026-12-04, @threads-astra:
/// such a row passed as "ordinary mail" for a replacement thread's binder).
#[logged]
pub(crate) async fn pullable(tx: &Transaction<'_>, org: i64, row: &Value, puller: &str, mailbox: bool) -> Result<bool> {
    // mail of a hub thread with a handler is that handler's: an agent binder may pull it, nobody else (USER
    // 2026-12-03 m3bdf028e3871, plan section 4)
    match crate::domain::hub_threads::route_in(tx, org, row).await? {
        Some(crate::domain::hub_threads::In::Agent { name, .. }) => return Ok(name == puller),
        Some(_) => return Ok(false),
        None => {}
    }
    if !mailbox {
        return Ok(false);
    }
    let (owners, resolved) = thread_owners(tx, org, row).await?;
    Ok(!resolved || owners.is_empty() || owners.iter().any(|o| o.name() == puller))
}

/// D13 and D14 for an inbound `@net:`/`@org:` row: `(Some, _)` delivered to the thread's owners; `(None, true)` it
/// answers messages of this org but every owner is cut off (it waits for the holders, `Arrival::Thread`); `(None,
/// false)` unthreaded (D6). A reply goes to whoever sent or received each message it answers (USER 2026-11-25
/// m459f4474ab14), once to each distinct owner (a multi-reply, USER mc9c61d55a4ca), and waits for an owner that can't
/// run now: halted, frozen, or a retired holder (a rehire gets it; m6786e284ed6c, @coordinator-opus Q1). Cut off: a
/// weak-link sender whose link is gone or who retired, a recipient that holds no link (review item 6), and a deleted
/// or unrecoverable owner (item 5).
#[logged]
async fn threaded(tx: &Transaction<'_>, org: i64, row: &Value) -> Result<(Option<Published>, bool)> {
    let peer = row["peer"].as_str().unwrap_or("");
    if !peer.starts_with("@net:") && !peer.starts_with("@org:") {
        return Ok((None, false));
    }
    let (owners, resolved) = thread_owners(tx, org, row).await?;
    if owners.is_empty() {
        return Ok((None, resolved));
    }
    let mut copies = Vec::new();
    let mut jobs = Vec::new();
    let mut reached: Vec<String> = Vec::new();
    let mut agent_names: Vec<String> = Vec::new();
    let mut project_names: Vec<String> = Vec::new();
    // each publish writes the row's whole delivered_to list: carry it along so one owner's never replaces another's
    let mut row = row.clone();
    for owner in owners {
        match owner {
            Owner::Sent { name, job } => {
                let c = publish_row(tx, org, std::slice::from_ref(&name), &row).await?;
                row["delivered_to"] = delivered_with(&row, &[name.as_str()]);
                if let Some(job) = &job {
                    stamp_outside_job(tx, &c, job).await?;
                }
                copies.extend(c);
                agent_names.push(name.clone());
                reached.push(name);
            }
            Owner::Got { name, id: nid, kind, o_uid, o_net } => {
                if kind == "agent" {
                    let carry: Option<String> = match &o_net {
                        Some(n) => tx
                            .query_opt(
                                "SELECT extra->>'outside_job' FROM ot.mail WHERE org_id=$1 AND recipient_agent_id=$2 AND net_id=$3 AND sender=$4 AND sender_agent_id IS NULL AND net_id IS NOT NULL ORDER BY id DESC LIMIT 1",
                                &[&org, &nid, n, &peer],
                            )
                            .await?
                            .and_then(|r| r.get(0)),
                        None => None,
                    };
                    let c = publish_row(tx, org, std::slice::from_ref(&name), &row).await?;
                    row["delivered_to"] = delivered_with(&row, &[name.as_str()]);
                    if let Some(job) = &carry {
                        stamp_outside_job(tx, &c, job).await?;
                    }
                    copies.extend(c);
                    agent_names.push(name.clone());
                } else {
                    follow_up(tx, org, nid, &name, &row, &o_uid, &mut copies, &mut jobs).await?;
                    project_names.push(name.clone());
                }
                reached.push(name);
            }
        }
    }
    if !project_names.is_empty() {
        // The follow-up is recorded like the original job: the agents, then the projects. The worker a direct
        // follow-up was handed to is a detail of the job, not a recipient (a reply routes by the job's state).
        let all: Vec<&str> = agent_names.iter().chain(project_names.iter()).map(String::as_str).collect();
        let blank = json!({ "uid": row["uid"], "delivered_to": row["delivered_to"] });
        record_delivered(tx, &blank, &all).await?;
    }
    // an unbound hub thread's reply reached its owners by the mailbox's own rules
    let thread_mail = in_thread(&row, "mailbox", copies.iter().map(|c| c.0).collect());
    Ok((Some(Published { route: Route { to: reached, waiting: false, projects: Vec::new() }, copies, jobs, changed: false, held: false, thread_mail, after: Default::default() }), true))
}

/// D14 for one project recipient: bundle with a job not yet handed out; send straight to the holder of
/// an unacked job (ACK mode); otherwise a new job threaded to the original.
#[logged]
#[allow(clippy::too_many_arguments)]
async fn follow_up(tx: &Transaction<'_>, org: i64, project: i64, name: &str, row: &Value, o_uid: &str,
    copies: &mut Vec<(i64, String, String, bool)>, jobs: &mut Vec<Job>) -> Result<()> {
    tx.execute("SELECT 1 FROM ot.agents WHERE id=$1 FOR NO KEY UPDATE", &[&project]).await?;
    let mut job = tx
        .query_opt(
            "SELECT uid, state, extra FROM ot.mail WHERE recipient_agent_id=$1 AND extra ? 'org_inbox'
                AND extra->'org_inbox'->>'uid'=$2 ORDER BY id LIMIT 1 FOR UPDATE",
            &[&project, &o_uid],
        )
        .await?;
    // a reply quoting a follow-up that travelled with a job follows that JOB's state
    if let Some(parent) = job.as_ref().and_then(|j| j.get::<_, Value>(2)["bundled_with"].as_str().map(str::to_string)) {
        job = tx
            .query_opt("SELECT uid, state, extra FROM ot.mail WHERE recipient_agent_id=$1 AND uid=$2 FOR UPDATE", &[&project, &parent])
            .await?;
    }
    // R9: a job that was relayed follows its child into the relaying project, while the relay's custody lasts
    if let Some(j) = &job {
        if let Some((q, qname)) = relayed_to(tx, &j.get::<_, Value>(2)).await? {
            return Box::pin(follow_up(tx, org, q, &qname, row, o_uid, copies, jobs)).await;
        }
    }
    if let Some(j) = &job {
        let (j_uid, state, extra): (String, String, Value) = (j.get(0), j.get(1), j.get(2));
        if state == "pending" {
            insert_job(tx, org, project, name, row, "read", json!({ "bundled_with": j_uid })).await?;
            return Ok(());
        }
        let claim = &extra["claimed"];
        let holder = claim["by_id"].as_i64();
        // H (USER 2026-11-25 mff1aa564451b): the worker finished it (acked): to that worker while it is live under the
        // project, with the job's reply right; otherwise a new job in the queue below
        if state == "read" && claim["ack"] == true && !claim["acked_at"].is_null() && claim["by_user"] != true {
            if let Some(w) = holder {
                if let Some(r) = tx.query_opt("SELECT name FROM ot.agents WHERE org_id=$1 AND id=$2 AND state='live' AND id IN (SELECT ot.reports_of($1,$3))",
                    &[&org, &w, &project]).await? {
                    let worker: String = r.get(0);
                    let c = publish_row(tx, org, std::slice::from_ref(&worker), row).await?;
                    stamp_outside_job(tx, &c, &j_uid).await?;
                    copies.extend(c);
                    return Ok(());
                }
            }
        }
        if state == "read" && claim["ack"] == true && claim["acked_at"].is_null() && claim["by_user"] != true {
            if let Some((holder_name, _)) = match holder {
                Some(h) => live_node(tx, org, h).await?,
                None => None,
            } {
                let c = publish_row(tx, org, std::slice::from_ref(&holder_name), row).await?;
                let own = insert_job(tx, org, project, name, row, "read", json!({ "bundled_with": j_uid })).await?;
                let via = json!({ "id": project, "name": name, "mail": own, "dog": claim["dog"], "ack": false, "outside": true, "followup": true, "job": j_uid });
                let uids: Vec<&str> = c.iter().map(|x| x.2.as_str()).collect();
                tx.execute(
                    "UPDATE ot.mail SET extra = extra || jsonb_build_object('outside_job', $2::text, 'via_project', $3::jsonb) WHERE uid = ANY($1)",
                    &[&uids, &j_uid, &via],
                )
                .await?;
                copies.extend(c);
                return Ok(());
            }
        }
    }
    let mail = insert_job(tx, org, project, name, row, "pending", json!({})).await?;
    jobs.push(Job { project, name: name.to_string(), mail, spark: crate::domain::hub_threads::spark_end_of(row) });
    Ok(())
}

/// R9: the live relaying project a job (its `extra`) was relayed into while its relay claim is still open, and the child
/// job there still stands (not revoked). `None`: the job's own project decides.
#[logged]
async fn relayed_to(tx: &Transaction<'_>, extra: &Value) -> Result<Option<(i64, String)>> {
    let (claim, to) = (&extra["claimed"], &extra["relayed_to"]);
    if claim["by_project"].is_null() || !claim["acked_at"].is_null() || !extra["revoked"].is_null() { return Ok(None); }
    let (Some(q), Some(child)) = (to["project"].as_i64(), to["job"].as_str()) else { return Ok(None) };
    Ok(tx
        .query_opt(
            "SELECT p.name FROM ot.mail c JOIN ot.agents p ON p.id = c.recipient_agent_id AND p.kind = 'project' AND p.state = 'live'
              WHERE c.uid = $1 AND c.recipient_agent_id = $2 AND coalesce(c.extra->>'revoked', '') <> 'true'",
            &[&child, &q],
        )
        .await?
        .map(|r| (q, r.get(0))))
}

/// After commit: tell the projects' desks, then hand the jobs out (D8). Unwatched projects get the same
/// nudge a user post gets.
#[logged]
pub(super) fn wake_jobs(engine: &Arc<Engine>, org_id: i64, jobs: Vec<Job>) {
    if jobs.is_empty() {
        return;
    }
    let mut ch = vec![Change::OrgInbox];
    let mut projects: Vec<(i64, String)> = Vec::new();
    for j in &jobs {
        ch.push(Change::Mailbox(j.project));
        ch.push(Change::Spark { from: j.spark.clone(), to: j.name.clone() });
        ch.push(Change::EngineEvent(crate::runtime::watchdogs::events::event(
            "mail.waiting",
            crate::runtime::watchdogs::events::Scope::Agent(org_id, j.project),
            json!({ "agent_id": j.project, "mail_id": j.mail }),
        )));
        if !projects.iter().any(|p| p.0 == j.project) {
            projects.push((j.project, j.name.clone()));
        }
    }
    changes::notify_id(engine, org_id, ch);
    for (id, name) in projects {
        let engine = engine.clone();
        tokio::spawn(async move {
            match crate::domain::projects::dispatch(&engine, org_id, id).await {
                Ok(handed) => {
                    if handed.is_empty() {
                        crate::domain::mail::nudge_unwatched(&engine, org_id, id, &name).await;
                    }
                }
                Err(error) => tracing::warn!(org_id, project = id, %error, "outside job dispatch deferred"),
            }
        });
    }
}

/// The outcome of D10's check for one outside send by an agent.
pub(super) enum Reply {
    /// the message answers outside mail the sender holds from a project queue; carries the job's uid
    Allowed(String),
    /// the message names no outside-job copy: the ordinary rules decide
    NotApplicable,
    /// it names one, but the right is gone or the target is not that job's sender
    Refused,
}

#[nolog]
fn bare(peer: &str) -> &str {
    peer.trim().trim_start_matches('@')
}

/// D10: an agent that is neither a holder nor top-level may still reply to the exact outside sender of a job
/// its project queue handed it: before the ACK in ACK mode, without limit otherwise, and only while it is still
/// a member of the job's project (D10a). The right comes from the copy's `extra.outside_job` and the job's claim,
/// never from the caller's arguments.
#[logged]
pub(super) async fn reply_right(engine: &Engine, org: i64, agent: i64, out: &Outgoing) -> Result<Reply> {
    let client = engine.db.get().await?;
    reply_right_tx(&**client, org, agent, out).await
}

/// The same check on the caller's own transaction: the job row is read `FOR SHARE`, so a concurrent ack,
/// reclaim or move cannot slip between this check and the send that relies on it (spec §5).
#[logged]
pub(super) async fn reply_right_tx(client: &impl tokio_postgres::GenericClient, org: i64, agent: i64, out: &Outgoing) -> Result<Reply> {
    if out.replies.len() > 1 {
        return Ok(Reply::NotApplicable);
    }
    let Some(id) = out.reply_to.as_ref().and_then(|q| q["id"].as_str()).or_else(|| out.replies.first().and_then(|q| q["id"].as_str())) else {
        return Ok(Reply::NotApplicable);
    };
    reply_right_of(client, org, agent, id, &out.to).await
}

/// D10's check for ONE answered mail (`id`) and the contact the answer is to (`to`, with or without its `@`): what
/// `reply_right_tx` decides for a send, also asked by what must follow the send's rule without being one (typing
/// in a thread, `orginbox::may_write_in_thread`). It reads the job as it is NOW: its claim, its ack, its project.
#[logged]
pub(super) async fn reply_right_of(client: &impl tokio_postgres::GenericClient, org: i64, agent: i64, id: &str, to: &str) -> Result<Reply> {
    let Some(copy) = client
        .query_opt("SELECT sender, extra->>'outside_job' FROM ot.mail WHERE org_id=$1 AND uid=$2 AND recipient_agent_id=$3", &[&org, &id, &agent])
        .await?
    else {
        return Ok(Reply::NotApplicable);
    };
    let (sender, job): (String, Option<String>) = (copy.get(0), copy.get(1));
    let Some(job) = job else { return Ok(Reply::NotApplicable) };
    if bare(&sender) != bare(to) {
        return Ok(Reply::Refused);
    }
    let Some(j) = client
        .query_opt(
            "SELECT j.state, j.extra->'claimed',
                    EXISTS (WITH RECURSIVE up(id, parent_id) AS (
                              SELECT a.id, a.parent_id FROM ot.agents a WHERE a.id = $3
                              UNION
                              SELECT a.id, a.parent_id FROM ot.agents a JOIN up ON a.id = up.parent_id)
                            SELECT 1 FROM up WHERE up.id = j.recipient_agent_id) AS member, j.extra->>'revoked'
               FROM ot.mail j JOIN ot.agents p ON p.id = j.recipient_agent_id AND p.kind = 'project' AND p.state = 'live'
              WHERE j.org_id=$1 AND j.uid=$2 AND j.extra ? 'org_inbox' FOR SHARE OF j",
            &[&org, &job, &agent],
        )
        .await?
    else {
        return Ok(Reply::Refused);
    };
    let (state, claim, member, revoked): (String, Option<Value>, bool, Option<String>) = (j.get(0), j.get(1), j.get(2), j.get(3));
    let claim = claim.unwrap_or(Value::Null);
    let held = state == "read" && claim["by_id"].as_i64() == Some(agent);
    let open = claim["ack"] != true || claim["acked_at"].is_null();
    // R5: a job the user took back from its relay keeps its worker, but not the reply right
    Ok(if held && open && member && revoked.as_deref() != Some("true") { Reply::Allowed(job) } else { Reply::Refused })
}

/// Inside the send's own transaction: the right the early check found must still hold, and is now locked.
#[logged]
pub(super) async fn recheck(client: &impl tokio_postgres::GenericClient, org: i64, agent: i64, out: &Outgoing, job: &str, to: &str) -> Result<()> {
    match reply_right_tx(client, org, agent, out).await? {
        Reply::Allowed(j) if j == job => Ok(()),
        _ => Err(reply_refusal(to)),
    }
}

/// The refusal for a failed D10 check.
#[nolog]
pub(super) fn reply_refusal(peer: &str) -> anyhow::Error {
    anyhow::Error::new(crate::domain::UserError::Forbidden(format!(
        "you may reply to {peer} only about outside mail a project queue handed you: name it with reply_to, and in ACK mode reply before you ack it (this one is acked / no longer yours / you are no longer in its project)")))
}

/// The result of a G3 follow-up that did not become a new job.
pub(crate) struct FollowedUp {
    /// the holder it was sent to (None: bundled with a pending job)
    pub holder: Option<i64>,
    pub note: String,
}

/// Is `job` still `holder`'s to answer for: in a live project the holder is a member of, claimed by it, un-ACKed
/// in ACK mode, and not revoked (R5)?
#[logged]
async fn job_open(client: &impl tokio_postgres::GenericClient, org: i64, holder: i64, job: &str) -> Result<bool> {
    let Some(j) = client
        .query_opt(
            "SELECT j.state, j.extra->'claimed', j.extra->>'revoked',
                    EXISTS (WITH RECURSIVE up(id, parent_id) AS (
                              SELECT a.id, a.parent_id FROM ot.agents a WHERE a.id = $3
                              UNION
                              SELECT a.id, a.parent_id FROM ot.agents a JOIN up ON a.id = up.parent_id)
                            SELECT 1 FROM up WHERE up.id = j.recipient_agent_id) AS member
               FROM ot.mail j JOIN ot.agents p ON p.id = j.recipient_agent_id AND p.kind = 'project' AND p.state = 'live'
              WHERE j.org_id=$1 AND j.uid=$2 FOR SHARE OF j",
            &[&org, &job, &holder],
        )
        .await?
    else {
        return Ok(false);
    };
    let (state, claim, revoked, member): (String, Option<Value>, Option<String>, bool) = (j.get(0), j.get(1), j.get(2), j.get(3));
    let claim = claim.unwrap_or(Value::Null);
    let held = state == "read" && claim["by_id"].as_i64() == Some(holder);
    let open = claim["ack"] != true || claim["acked_at"].is_null();
    Ok(held && open && member && revoked.as_deref() != Some("true"))
}

/// G1/G2 (relay spec 2b): the one reply route a project job gives. Returns the stamp for the reply (`{job, project}`)
/// when `out` is
/// * G1: the holder W of a job answering the job's exact sender S, naming W's copy (S may be the user; `target` is None
///   for "user"), or
/// * G2: S answering W's earlier job reply M (it carries `extra.job_reply`), naming M, to M's sender W.
/// A retired S or W is refused as an unknown name. It never grants anything and never runs before the normal rules.
#[logged]
pub(crate) async fn job_route(client: &impl tokio_postgres::GenericClient, org: i64, agent: i64, out: &Outgoing, target: Option<i64>) -> Result<Option<Value>> {
    if out.replies.len() > 1 {
        return Ok(None);
    }
    let Some(id) = out.reply_to.as_ref().and_then(|q| q["id"].as_str()).or_else(|| out.replies.first().and_then(|q| q["id"].as_str())) else {
        return Ok(None);
    };
    let Some(m) = client
        .query_opt("SELECT sender, sender_agent_id, extra FROM ot.mail WHERE org_id=$1 AND uid=$2 AND recipient_agent_id=$3", &[&org, &id, &agent])
        .await?
    else {
        return Ok(None);
    };
    let (sender, sender_agent, extra): (String, Option<i64>, Value) = (m.get(0), m.get(1), m.get(2));
    let to = bare(&out.to);
    let live = |who: i64| async move {
        let r = client.query_opt("SELECT state FROM ot.agents WHERE id=$1 AND org_id=$2", &[&who, &org]).await?;
        Ok::<bool, anyhow::Error>(r.is_some_and(|r| r.get::<_, String>(0) == "live"))
    };
    // G1: W's copy of a project job -> the job's sender
    let via = &extra["via_project"];
    if let Some(job) = via["job"].as_str().or_else(|| via["mail"].as_str()) {
        let Some(j) = client.query_opt("SELECT sender, sender_agent_id FROM ot.mail WHERE org_id=$1 AND uid=$2", &[&org, &job]).await? else {
            return Ok(None);
        };
        let (jsender, jagent): (String, Option<i64>) = (j.get(0), j.get(1));
        let aimed = match (bare(&jsender), jagent) {
            ("user", None) => target.is_none() && to == "user",
            (_, Some(sid)) if target.is_some() => {
                if target == Some(sid) && !live(sid).await? {
                    crate::refuse!(NotFound, "no live agent named {to}; nothing was sent");
                }
                target == Some(sid)
            }
            _ => false,
        };
        if aimed && job_open(client, org, agent, job).await? {
            return Ok(Some(json!({ "job": job, "project": via["name"] })));
        }
    }
    // G2: S answers W's job reply
    if let (Some(jr), Some(w), Some(t)) = (extra.get("job_reply"), sender_agent, target) {
        if t == w && bare(&sender) == to {
            if let Some(job) = jr["job"].as_str() {
                if !live(w).await? {
                    crate::refuse!(NotFound, "no live agent named {to}; nothing was sent");
                }
                if job_open(client, org, w, job).await? {
                    return Ok(Some(jr.clone()));
                }
            }
        }
    }
    Ok(None)
}

/// The job `job` in project `project` as `sender`'s own mail there: its state and `extra`. None: not a job a follow-up can
/// belong to (someone else's mail, outside mail, revoked, or bundled with another job).
#[logged]
async fn own_job(tx: &Transaction<'_>, org: i64, project: i64, sender: Option<i64>, job: &str, lock: bool) -> Result<Option<(String, Value)>> {
    let sql = format!(
        "SELECT state, extra FROM ot.mail
          WHERE org_id=$1 AND uid=$2 AND sender_agent_id IS NOT DISTINCT FROM $3 AND ($3::bigint IS NOT NULL OR sender='@user')
            AND recipient_agent_id=$4 AND NOT (extra ? 'bundled_with') AND NOT (extra ? 'org_inbox')
            AND coalesce(extra->>'revoked', '') <> 'true'{}",
        if lock { " FOR UPDATE" } else { "" }
    );
    Ok(tx.query_opt(&sql, &[&org, &job, &sender, &project]).await?.map(|r| (r.get(0), r.get(1))))
}

/// The agent that holds a job (its `state` and `extra`) it hasn't finished, in ACK mode.
#[nolog]
fn open_holder(state: &str, extra: &Value) -> Option<i64> {
    let claim = &extra["claimed"];
    claim["by_id"].as_i64().filter(|_| state == "read" && claim["ack"] == true && claim["acked_at"].is_null())
}

/// Who gets `sender`'s mail to `project` that answers `job`, as `follow_up_plain` will decide: the project whose agents
/// get it, and the one agent there that holds the job and gets it alone. Reads only.
#[logged]
pub(crate) async fn receiving(tx: &Transaction<'_>, org: i64, project: i64, name: &str, sender: Option<i64>, job: &str) -> Result<(i64, String, Option<i64>)> {
    let (mut at, mut at_name, mut job) = (project, name.to_string(), job.to_string());
    while let Some((state, extra)) = own_job(tx, org, at, sender, &job, false).await? {
        if let Some((q, qname)) = relayed_to(tx, &extra).await? {
            job = extra["relayed_to"]["job"].as_str().unwrap_or_default().to_string();
            (at, at_name) = (q, qname);
            continue;
        }
        let holder = open_holder(&state, &extra);
        if state == "pending" || holder.is_some() { return Ok((at, at_name, holder)); }
        break;
    }
    // no follow-up: a new job where it was sent
    Ok((project, name.to_string(), None))
}

/// G3 (relay spec 2b): `sender` mails project `project` naming its OWN earlier mail there. While that job waits the
/// follow-up is bundled with it; while a holder has it un-ACKed (ACK mode) it goes straight to the holder, stamped so G1
/// holds; otherwise None (a new job, as before). Runs in the send's transaction; the caller commits.
/// `sender` None is the USER naming their own mail to the project (USER 2026-11-23 mb52269db6058): the same three
/// outcomes. A job the user's own desk listener holds has no agent holder, so its follow-up is a new job.
#[logged]
pub(crate) async fn follow_up_plain(tx: &Transaction<'_>, org: i64, project: &crate::domain::projects::Project, out: &Outgoing, mail_uid: &str,
                                    sender: Option<i64>, generation: Option<i32>, job: &str) -> Result<Option<FollowedUp>> {
    // decided under the project row lock, as the queue's hand-out does, so a hand-out or an ACK cannot interleave
    tx.query_opt("SELECT 1 FROM ot.agents WHERE id=$1 AND kind='project' FOR NO KEY UPDATE", &[&project.id]).await?;
    // `receiving` answers the same question for the check of attached files: keep the two alike
    let Some((state, extra)) = own_job(tx, org, project.id, sender, job, true).await? else { return Ok(None) };
    // R9/GR6: a relayed job's follow-up follows the child into the relaying project, the sender's own mail there
    if let Some((q, qname)) = relayed_to(tx, &extra).await? {
        let child = extra["relayed_to"]["job"].as_str().unwrap_or_default().to_string();
        let qp = crate::domain::projects::Project { id: q, name: qname, state: "live".into() };
        return Box::pin(follow_up_plain(tx, org, &qp, out, mail_uid, sender, generation, &child)).await;
    }
    let name = out.from.name();
    if state == "pending" {
        tx.execute(
            "INSERT INTO ot.mail (uid, org_id, sender, sender_agent_id, sender_generation, recipient_kind, recipient_agent_id, recipient_name, kind,
                                  notice, body, attachments, reply_to, ev, state, read_at, replies, extra)
             VALUES ($1,$2,$3,$4,$5,'agent',$6,$7,$8,$9,$10,$11,$12,$13,'read',now(),$14,jsonb_build_object('bundled_with',$15::text))",
            &[&mail_uid, &org, &name, &sender, &generation, &project.id, &project.name, &out.kind, &out.notice, &out.body,
              &Value::Array(out.attachments.clone()), &out.reply_to, &out.ev, &Value::Array(out.replies.clone()), &job],
        )
        .await?;
        return Ok(Some(FollowedUp { holder: None, note: format!("Bundled with your pending job in project {}; its holder gets both together.", project.name) }));
    }
    if let Some(h) = open_holder(&state, &extra) {
        let hname: String = tx.query_one("SELECT name FROM ot.agents WHERE id=$1", &[&h]).await?.get(0);
        let via = json!({ "via_project": { "id": project.id, "name": project.name, "mail": job, "job": job, "ack": false, "followup": true } });
        tx.execute(
            "INSERT INTO ot.mail (uid, org_id, sender, sender_agent_id, sender_generation, recipient_kind, recipient_agent_id, recipient_name, kind,
                                  notice, body, attachments, reply_to, ev, state, replies, extra)
             VALUES ($1,$2,$3,$4,$5,'agent',$6,$7,$8,$9,$10,$11,$12,$13,'pending',$14,$15)",
            &[&mail_uid, &org, &name, &sender, &generation, &h, &hname, &out.kind, &out.notice, &out.body,
              &Value::Array(out.attachments.clone()), &out.reply_to, &out.ev, &Value::Array(out.replies.clone()), &via],
        )
        .await?;
        return Ok(Some(FollowedUp { holder: Some(h), note: format!("Delivered to {hname}, who holds your job in project {}.", project.name) }));
    }
    Ok(None)
}
