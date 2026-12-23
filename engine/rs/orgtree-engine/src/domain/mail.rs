//! Mail: storing a message, deciding who may write to whom, waking the
//! recipient. One short transaction per send; the recipient's actor is told
//! after the commit and claims the mail itself.

use std::sync::Arc;

use anyhow::Result;
use serde_json::{json, Value};

use crate::domain::UserError;
use crate::engine::Engine;
use crate::changes::{self, Change};
use crate::refuse;
use crate::util::{gist, uid};

/// Agent unread means queued or claimed but not yet acknowledged by the CLI.
/// Human inbox read state is deliberately separate.
pub const UNREAD_STATES: &str = "('pending','delivering')";

/// Metadata peeked from a pending `ot.mail` row before running a synchronous
/// pre-delivery hub read claim (never reads `body`).
#[derive(Clone, Debug)]
pub(crate) struct PendingHubCandidate {
    pub id: i64,
    pub net_id: Option<String>,
    pub net_hub: Option<String>,
    pub already_claimed: bool,
}

/// Partition of peeked pending mail after synchronous pre-delivery hub read claims.
#[derive(Clone, Debug, Default)]
pub(crate) struct HubClaimBatch {
    /// Row ids approved to enter delivery/read.
    pub approved_ids: Vec<i64>,
    /// Subset of `approved_ids` with a hub claim or durable per-holder retry (`extra.hub_read_claimed = true`).
    pub hub_claimed_ids: Vec<i64>,
    /// Subset of `approved_ids` delivered under the 3 s hub-unreachable availability fallback.
    pub unreachable_ids: Vec<i64>,
    /// Excluded this pass. Includes uncertain siblings of a cancelled route,
    /// which remain pending for the next claim instead of being withdrawn.
    pub cancelled_ids: Vec<i64>,
}

/// Synchronously claim hub read receipts for pending hub-originated mail BEFORE
/// marking rows `delivering`/`read` or copying bodies into a turn or tool result
/// (@coordinator-opus ruling m5e1d2e5e2994).
///
/// Must NEVER be called while holding a PostgreSQL transaction or row lock.
#[logged]
pub(crate) async fn prepare_hub_read_claims(
    engine: &Engine,
    org_id: i64,
    candidates: &[PendingHubCandidate],
) -> Result<HubClaimBatch> {
    let to_claim: Vec<(String, String)> = candidates
        .iter()
        .filter(|c| !c.already_claimed)
        .filter_map(|c| Some((c.net_id.clone()?, c.net_hub.clone()?)))
        .collect();
    let (outcomes, tracked) = crate::net::receiver::claim_batch(engine, org_id, to_claim).await?;

    let mut batch = HubClaimBatch::default();
    let mut cancelled_pairs: Vec<(String, String)> = Vec::new();
    for c in candidates {
        match (&c.net_id, &c.net_hub) {
            (Some(mid), Some(hub)) => {
                if let Some(&survives) = tracked.get(mid) {
                    if survives {
                        batch.approved_ids.push(c.id);
                        // The child ledger owns any outstanding receipts.
                        batch.hub_claimed_ids.push(c.id);
                    } else {
                        // Exclude this pass only. An uncertain surviving copy
                        // remains pending until a later claim can settle it.
                        batch.cancelled_ids.push(c.id);
                    }
                } else if c.already_claimed {
                    batch.approved_ids.push(c.id);
                    batch.hub_claimed_ids.push(c.id);
                } else {
                    match outcomes.get(&(mid.clone(), hub.clone())).copied() {
                        Some(crate::net::cancels::ClaimOutcome::Cancelled) => {
                            batch.cancelled_ids.push(c.id);
                            let pair = (mid.clone(), hub.clone());
                            if !cancelled_pairs.contains(&pair) {
                                cancelled_pairs.push(pair);
                            }
                        }
                        Some(crate::net::cancels::ClaimOutcome::Claimed) => {
                            batch.approved_ids.push(c.id);
                            batch.hub_claimed_ids.push(c.id);
                        }
                        Some(crate::net::cancels::ClaimOutcome::Unreachable) => {
                            batch.approved_ids.push(c.id);
                            batch.unreachable_ids.push(c.id);
                        }
                        Some(crate::net::cancels::ClaimOutcome::NotFound) | None => {
                            if crate::net::cancels::has_local_cancel_news(engine, org_id, hub, mid).await {
                                batch.cancelled_ids.push(c.id);
                                let pair = (mid.clone(), hub.clone());
                                if !cancelled_pairs.contains(&pair) {
                                    cancelled_pairs.push(pair);
                                }
                            } else {
                                batch.approved_ids.push(c.id);
                            }
                        }
                    }
                }
            }
            _ => {
                batch.approved_ids.push(c.id);
            }
        }
    }

    for (mid, hub) in cancelled_pairs {
        if let Err(e) = crate::domain::orginbox::cancel_inbound(engine, org_id, &hub, &mid).await {
            tracing::warn!(
                org_id,
                hub = %hub,
                net_id = %mid,
                error = %format!("{e:#}"),
                "cancelled inbound mail could not be withdrawn locally after hub read claim refusal"
            );
        }
    }

    Ok(batch)
}

/// Explicit content reads consume only the caller's own pending received rows.
/// Previews never call this. Positive read receipts use the ordinary custody path
/// (or were already sent synchronously via `prepare_hub_read_claims`).
#[logged]
pub async fn read_held(engine: &Engine, client: &tokio_postgres::Client, agent: i64, uids: &[String]) -> Result<Vec<String>> {
    let rows=client.query("UPDATE ot.mail SET state='read',read_at=now(),delivered_at=coalesce(delivered_at,now()),extra=extra || '{\"manual_read\":true}'::jsonb WHERE recipient_agent_id=$1 AND uid=ANY($2) AND state='pending' RETURNING uid,kind,org_id,net_id,net_hub,sender_agent_id,COALESCE(extra->>'hub_read_claimed'='true',false) AS hub_read_claimed",&[&agent,&uids]).await?;
    let consumed=consumed(engine,&rows);
    if let Some(row)=rows.first() {
        let mut ch=vec![Change::Mailbox(agent),Change::UserMail];
        for r in &rows {if let Some(id)=r.get::<_,Option<i64>>(5) {ch.push(Change::Mailbox(id));}}
        changes::notify_id(engine,row.get(2),ch);
        crate::runtime::watchdogs::events::mail_delivered(engine,row.get(2),agent,consumed);
    }
    Ok(rows.iter().map(|r|r.get(0)).collect())
}

/// A positive provider/hook acknowledgement settles only this exact delivery.
#[logged]
pub async fn acknowledge(engine: &Engine, client: &tokio_postgres::Client, agent: i64, turn: i64, ids: &[i64]) -> Result<Vec<(String,String)>> {
    let rows = client.query(
        "UPDATE ot.mail SET state = 'delivered', delivered_at = coalesce(delivered_at, now()), extra = extra - 'context_retry_original'
          WHERE recipient_agent_id = $1 AND turn_id = $2 AND id = ANY($3) AND state = 'delivering'
          RETURNING uid,kind,org_id,net_id,net_hub,sender='@user',COALESCE(extra->>'hub_read_claimed'='true',false) AS hub_read_claimed",
        &[&agent, &turn, &ids],
    ).await?;
    let _ = crate::domain::reactions::acknowledge_notices(client, turn).await;
    tell_sender(engine, &rows);
    Ok(consumed(engine, &rows))
}

/// A successful turn completion settles all remaining claimed mail.
#[logged]
pub async fn acknowledge_turn(engine: &Engine, client: &tokio_postgres::Client, turn: i64) -> Result<Vec<(String,String)>> {
    let rows = client.query(
        "UPDATE ot.mail SET state = 'delivered', delivered_at = coalesce(delivered_at, now()), extra = extra - 'context_retry_original'
          WHERE turn_id = $1 AND state = 'delivering'
            AND NOT EXISTS(SELECT 1 FROM ot.opencode_mail_batches b WHERE ot.mail.id=ANY(b.mail_ids))
          RETURNING uid,kind,org_id,net_id,net_hub,sender='@user',COALESCE(extra->>'hub_read_claimed'='true',false) AS hub_read_claimed", &[&turn],
    ).await?;
    let _ = crate::domain::reactions::acknowledge_notices(client, turn).await;
    tell_sender(engine, &rows);
    Ok(consumed(engine, &rows))
}

/// The user's own mail is among the rows a delivery just settled (their sixth column): the user's
/// sent list is read again, so its row says `delivered` without a reload (the chats' check mark).
/// An agent's mailbox change alone never refreshed the user's lists.
#[nolog]
fn tell_sender(engine: &Engine, rows: &[tokio_postgres::Row]) {
    if let Some(row) = rows.iter().find(|r| r.try_get::<_, bool>(5).unwrap_or(false)) {
        changes::notify_id(engine, row.get(2), vec![Change::UserMail]);
    }
}

/// Only rows returned by a committed positive delivery transition get receipts.
/// Rows whose read receipt was already claimed synchronously on the hub
/// (`extra.hub_read_claimed = true`) skip redundant `note_read` queuing.
#[logged]
pub(crate) fn consumed(engine: &Engine, rows: &[tokio_postgres::Row]) -> Vec<(String,String)> {
    for row in rows {
        let already_claimed = row.try_get::<_, bool>("hub_read_claimed").unwrap_or(false);
        if !already_claimed {
            if let (Some(mid), Some(hub)) = (row.get::<_, Option<String>>(3), row.get::<_, Option<String>>(4)) {
                crate::net::note_read(engine, row.get(2), &[(mid, hub)]);
            }
        }
    }
    rows.iter()
        .filter_map(|r| {
            let uid: String = r.get(0);
            (!uid.is_empty()).then(|| (uid, r.get(1)))
        })
        .collect()
}

/// Startup-only repair of old unsettled deliveries. A turn timestamp alone
/// cannot prove a later hook handoff was consumed: require this message in a
/// durable conversation receipt from that turn. Unproven rows go back to mail.
#[logged]
pub async fn recover_deliveries(engine: &Engine, client: &tokio_postgres::Client) -> Result<()> {
    crate::runtime::opencode_mail::recover_all(engine,client,None,false).await?;
    let _ = crate::domain::reactions::recover_claimed_notices(engine).await;
    loop {
        let ids: Vec<i64> = client.query(
            "SELECT id FROM ot.mail WHERE state = 'delivering' ORDER BY id LIMIT 256", &[],
        ).await?.into_iter().map(|r| r.get(0)).collect();
        if ids.is_empty() { return Ok(()) }
        settle_claimed(engine, client, &ids).await?;
    }
}

/// The same repair for the turns of one agent that were cut while the
/// engine ran on (a retire mid-turn, a turn on record that no running turn
/// owns; decision 62): the mail they claimed is settled as a restart would.
#[logged]
pub async fn recover_turns(engine: &Engine, client: &tokio_postgres::Client, turns: &[i64]) -> Result<()> {
    if turns.is_empty() { return Ok(()) }
    // Actor-owned cleanup reconciles after joining its child. This generic path
    // has no child ownership proof, so any residue uses bounded marked fallback.
    crate::runtime::opencode_mail::recover_all(engine,client,Some(turns),false).await?;
    let _ = crate::domain::reactions::recover_claimed_notices_for_turns(engine, turns).await;
    loop {
        let ids: Vec<i64> = client.query(
            "SELECT id FROM ot.mail WHERE turn_id = ANY($1) AND state = 'delivering' ORDER BY id LIMIT 256", &[&turns],
        ).await?.into_iter().map(|r| r.get(0)).collect();
        if ids.is_empty() { return Ok(()) }
        settle_claimed(engine, client, &ids).await?;
    }
}

/// The receipt is looked up by the mail's own id (index `convo_mail_receipts`), and only then held against the agent and
/// the turn: OFFSET 0 keeps PostgreSQL from reading the agent's whole transcript for each mail instead, which took
/// 9.8 s of a start for 5 mails (2026-12-23).
const SETTLE_PROVEN: &str = "UPDATE ot.mail m SET state = 'delivered', delivered_at = coalesce(m.delivered_at, now()), extra = m.extra - 'context_retry_original'
          FROM ot.turns t WHERE m.id = ANY($1) AND m.turn_id = t.id AND m.state = 'delivering'
            AND t.agent_id = m.recipient_agent_id AND t.sent_at IS NOT NULL
            AND EXISTS (SELECT 1 FROM (SELECT r.agent_id, r.at, r.body FROM ot.convo r
                WHERE r.body->>'role' = 'user' AND (r.body->'mail_ids') ? m.uid OFFSET 0) c
              WHERE c.agent_id = m.recipient_agent_id AND c.at >= t.started_at
              AND jsonb_typeof(c.body->'mail_ids') = 'array')
          RETURNING m.uid,m.kind,m.org_id,m.net_id,m.net_hub,COALESCE(m.extra->>'hub_read_claimed'='true',false) AS hub_read_claimed";
const SETTLE_REST: &str = "UPDATE ot.mail SET state = 'pending', turn_id = NULL
          WHERE id = ANY($1) AND state = 'delivering'";

/// Claimed mail a durable conversation receipt proves consumed is delivered;
/// the rest goes back to the mailbox.
#[logged]
async fn settle_claimed(engine: &Engine, client: &tokio_postgres::Client, ids: &[i64]) -> Result<()> {
    let proven = client.query(SETTLE_PROVEN, &[&ids]).await?;
    consumed(engine, &proven);
    client.execute(SETTLE_REST, &[&ids]).await?;
    Ok(())
}

#[cfg(test)]
mod settle_tests {
    /// A synthetic database only (`mail_overflow_fixture`), never an ambient one.
    #[tokio::test]
    #[ignore = "requires isolated mail_overflow_fixture cluster; never an ambient DB"]
    async fn claimed_mail_is_delivered_only_with_its_own_receipt() {
        let url = std::env::var("ORGTREE_MAIL_OVERFLOW_TEST_URL").expect("explicit synthetic fixture URL");
        let cfg: tokio_postgres::Config = url.parse().unwrap();
        assert_eq!((cfg.get_dbname(), cfg.get_user()), (Some("mail_overflow_fixture"), Some("mail_overflow_fixture")));
        let (client, connection) = cfg.connect(tokio_postgres::NoTls).await.unwrap();
        let connection = tokio::spawn(async move { connection.await.unwrap(); });
        // agent 1's turn 1 was sent at 10:00; its turn 2 was never sent; agent 2 has a turn 3
        client.batch_execute(r#"DROP SCHEMA IF EXISTS ot CASCADE; CREATE SCHEMA ot;
            CREATE TABLE ot.turns(id bigint PRIMARY KEY, agent_id bigint, started_at timestamptz, sent_at timestamptz);
            INSERT INTO ot.turns VALUES (1,1,'2026-01-01 10:00Z','2026-01-01 10:01Z'),(2,1,'2026-01-01 10:00Z',NULL),(3,2,'2026-01-01 10:00Z','2026-01-01 10:01Z');
            CREATE TABLE ot.convo(agent_id bigint, seq bigint, at timestamptz, body jsonb, PRIMARY KEY(agent_id,seq));
            CREATE INDEX convo_mail_receipts ON ot.convo USING gin ((body->'mail_ids')) WHERE body->>'role' = 'user';
            INSERT INTO ot.convo VALUES
              (1,1,'2026-01-01 09:00Z','{"role":"user","mail_ids":["earlier","both"]}'),
              (1,2,'2026-01-01 10:02Z','{"role":"user","mail_ids":["arrived","second","unsent"]}'),
              (1,3,'2026-01-01 10:03Z','{"role":"user","mail_ids":["both"]}'),
              (1,4,'2026-01-01 10:03Z','{"role":"assistant","mail_ids":["said"]}'),
              (1,5,'2026-01-01 10:03Z','{"role":"user","mail_ids":{"object":1}}'),
              (1,6,'2026-01-01 10:03Z','{"role":"user","text":"nothing"}'),
              (2,1,'2026-01-01 10:02Z','{"role":"user","mail_ids":["other"]}');
            CREATE TABLE ot.mail(id bigint PRIMARY KEY, uid text, kind text DEFAULT 'message', org_id bigint DEFAULT 1, net_id text, net_hub text,
              recipient_agent_id bigint, turn_id bigint, state text DEFAULT 'delivering', delivered_at timestamptz, extra jsonb DEFAULT '{"context_retry_original":1}');
            INSERT INTO ot.mail(id,uid,recipient_agent_id,turn_id) VALUES (1,'arrived',1,1),(2,'second',1,1),(3,'both',1,1),
              (4,'never',1,1),(5,'earlier',1,1),(6,'said',1,1),(7,'object',1,1),(8,'other',1,1),(9,'unsent',1,2),(10,'other',2,3),(11,'arrived',2,1),(12,'arrived',1,1);
            UPDATE ot.mail SET state='read' WHERE id=12;"#).await.unwrap();
        let ids: Vec<i64> = (1..=12).collect();
        let mut proven: Vec<String> = client.query(super::SETTLE_PROVEN, &[&ids]).await.unwrap().iter().map(|r| r.get(0)).collect();
        proven.sort();
        assert_eq!(proven, ["arrived", "both", "other", "second"]);
        assert_eq!(client.execute(super::SETTLE_REST, &[&ids]).await.unwrap(), 7);
        let states: Vec<(i64, String, Option<i64>)> = client.query("SELECT id, state, turn_id FROM ot.mail ORDER BY id", &[]).await.unwrap()
            .iter().map(|r| (r.get(0), r.get(1), r.get(2))).collect();
        for (id, state, turn) in states {
            let want = match id { 1 | 2 | 3 | 10 => "delivered", 12 => "read", _ => "pending" };
            assert_eq!(state, want, "mail {id}");
            assert_eq!(turn.is_none(), want == "pending", "mail {id}");
        }
        client.batch_execute("DROP SCHEMA ot CASCADE").await.unwrap();
        drop(client); connection.await.unwrap();
    }
}

#[derive(Clone, Debug, serde::Serialize)]
pub enum From {
    User,
    System,
    Agent { id: i64, name: String, generation: i32 },
    Extern(String),
    /// a watchdog mailing its owner (the mail is from the dog's name); `key`
    /// is the desktop's handle for the dog, where the mail's spark starts
    Watchdog { key: String, name: String },
}

#[logged]
impl From {
    pub fn name(&self) -> String {
        match self {
            From::User => "@user".into(),
            From::System => "@system".into(),
            From::Agent { name, .. } => name.clone(),
            From::Extern(a) => a.clone(),
            From::Watchdog { name, .. } => name.clone(),
        }
    }

    /// Where a mail spark starts on the canvas.
    pub fn spark(&self) -> String {
        match self {
            From::Watchdog { key, .. } => format!("dog:{key}"),
            From::Extern(_) => "org_inbox".into(),
            other => other.name(),
        }
    }
}

#[derive(Debug, serde::Serialize)]
pub struct Outgoing {
    pub tags: Vec<String>,
    pub from: From,
    pub to: String,
    pub body: String,
    pub kind: String,
    pub notice: bool,
    pub urgent: bool,
    pub urgent_reason: Option<String>,
    pub attachments: Vec<Value>,
    pub reply_to: Option<Value>,
    pub replies: Vec<Value>,
    pub client_op: Option<String>,
    pub ev: Option<Value>,
    /// Receipt identity supplied only by the inbound hub transport.
    pub net_id: Option<String>,
    pub net_hub: Option<String>,
    /// Automatic notices and project broadcasts use existing rights without
    /// granting a personal reply audience; user ancestor forwarding is separate.
    pub grant_reply_audience: bool,
    /// Independent sender instruction; never infer it from an internal no-grant send.
    pub one_time: bool,
    /// false: store the mail and leave the recipient's wake to the caller
    /// (an automatic reminder wakes an idle agent only, `runtime::wake_idle`)
    pub wake: bool,
    /// G1: stamped on a job-scoped reply (`{job, project}`) so its recipient may answer back (G2).
    pub job_reply: Option<Value>,
    /// A new message the user typed in their chats (the DM panel): stored as
    /// `extra.surface = "dm"`, read back for the agent's wrapper line.
    pub dm_panel: bool,
    /// Written on the agent's desk (USER 2026-11-25 m05cea69c12e9): stored as
    /// `extra.surface = "desk"`, read back for the agent's wrapper line.
    pub desk: bool,
    /// One copy of the user's megaphone send to a project (`http/nodes.rs`
    /// `megaphone_mark`): stored as `extra.megaphone`, so the user's chats can
    /// show the send once in the project's chat (USER 2026-11-23 mb52269db6058).
    pub megaphone: Option<Value>,
    /// The messages the user forwarded with this mail (`domain/forward.rs`):
    /// stored as `extra.forward`, `{note, items}`, for the desktop. The body
    /// already holds the same content as the text an agent reads.
    pub forward: Option<Value>,
    /// The hub thread a message to an `@net:` contact goes out in (`domain/hub_threads.rs`; USER 2026-12-03
    /// m3bdf028e3871): None is the answered mail's thread, or the main conversation.
    pub thread: Option<String>,
    /// Structured Hubchat question-card answers (`net_cards::CardAnswer`; USER 2026-12-14 `md9a6749b878c` + `m771222695ed3`).
    pub answers: Vec<crate::net::cards::CardAnswer>,
    /// Recordings and pictures shared by path with a local agent (`runtime/shared_files.rs`): stored as
    /// `extra.shared_files`, read when the mail is delivered.
    pub shared_files: Vec<Value>,
    /// Every file shared by path with a local agent; not stored. `mail_files` refuses the mail when the receiving agent
    /// can't access one of them (USER 2026-12-23 ma40910232566).
    pub shared_paths: Vec<std::path::PathBuf>,
}

#[logged]
impl Outgoing {
    pub fn new(from: From, to: &str, body: &str) -> Self {
        Outgoing {
            tags: Vec::new(),
            from,
            to: to.to_string(),
            body: body.to_string(),
            kind: "message".into(),
            notice: false,
            urgent: false,
            urgent_reason: None,
            attachments: Vec::new(),
            reply_to: None,
            replies: Vec::new(),
            client_op: None,
            ev: None,
            net_id: None,
            net_hub: None,
            grant_reply_audience: true,
            one_time: false,
            wake: true,
            job_reply: None,
            dm_panel: false,
            desk: false,
            megaphone: None,
            forward: None,
            thread: None,
            answers: Vec::new(),
            shared_files: Vec::new(),
            shared_paths: Vec::new(),
        }
    }

    #[nolog]
    pub fn set_one_time(&mut self, one_time: bool) {
        self.one_time = one_time;
        if one_time { self.grant_reply_audience = false; }
    }

    #[nolog]
    fn delivery_extra(&self) -> Value {
        let mut extra = json!({});
        if self.one_time { extra["one_time"] = json!(true); }
        if let Some(j) = &self.job_reply { extra["job_reply"] = j.clone(); }
        if self.dm_panel { extra["surface"] = json!("dm"); }
        else if self.desk { extra["surface"] = json!("desk"); }
        if let Some(m) = &self.megaphone { extra["megaphone"] = m.clone(); }
        if let Some(f) = &self.forward { extra["forward"] = f.clone(); }
        if !self.shared_files.is_empty() { extra["shared_files"] = json!(self.shared_files); }
        extra
    }
}

/// Internal one-time delivery has no user or outside header/transport contract.
#[logged]
pub(crate) fn one_time_recipient(one_time: bool, to: &str) -> Result<()> {
    let to = to.trim().trim_start_matches('@');
    if one_time && (to == "user" || to.starts_with("org:") || to.starts_with("net:")) {
        refuse!(BadRequest, "one_time supports same-org agents and projects only; user and outside recipients are not supported");
    }
    Ok(())
}

/// How a stored kind is shown (envelope headers, inbox lists): retired kinds
/// (`request` per USER 2026-12-13 m5e6b3eefa5b3, `decision` and `status` per
/// USER 2026-10-15) read as `message`. Stored rows are never rewritten; this is
/// display only, and no behaviour keys on it.
pub fn shown_kind(kind: &str) -> &str {
    match kind {
        "request" | "decision" | "status" => "message",
        k => k,
    }
}

#[derive(Debug, serde::Serialize)]
pub struct Sent {
    pub dnd_held: bool,
    pub transfer_ids: Vec<String>,
    pub uid: String,
    pub to: String,
    pub recipient_state: String,
    pub delivery: String,
    pub deferred: bool,
}

/// Whether the sender starts a new deliberate failure-reporting episode.
#[nolog]
fn wake_resets_fail_run(from: &From) -> bool {
    matches!(from, From::User | From::Agent { .. } | From::Extern(_))
}

#[cfg(test)]
#[path = "mail_stall_alert_tests.rs"]
mod stall_alert_tests;

#[cfg(test)]
#[path = "mail_delivered_tests.rs"]
mod delivered_tests;

/// Store one message and wake its recipient.
#[logged]
pub async fn send(engine: &Arc<Engine>, org_id: i64, out: Outgoing) -> Result<Sent> {
    send_with_notices(engine,org_id,out,&mut super::runtime_notices::ForwardedUserNotices::default()).await
}

/// Fan-out callers share one request-local batch. Recipient authority and
/// delivery transactions remain independent; no global or historical dedup.
#[logged]
pub(crate) async fn send_with_notices(engine: &Arc<Engine>, org_id: i64, mut out: Outgoing,
    notices: &mut super::runtime_notices::ForwardedUserNotices) -> Result<Sent> {
    out.tags=super::mail_tags::normalize(Some(&json!(out.tags)))?;
    super::mail_tags::recipient(&out.to,&out.tags)?;
    if matches!(out.from, From::Extern(_)) {
        crate::refuse!(Forbidden, "outside mail must publish through the org mailbox");
    }
    let org = engine.orgs.by_id(org_id).ok_or_else(|| anyhow::Error::new(UserError::NotFound("organization".into())))?;
    if out.body.contains('\0') { out.body.retain(|c| c != '\0'); }
    if let Some(text) = &mut out.urgent_reason { if text.contains('\0') { text.retain(|c| c != '\0'); } }
    for v in &mut out.attachments { crate::util::pg_json_mut(v); }
    for v in &mut out.replies { crate::util::pg_json_mut(v); }
    if let Some(v) = &mut out.forward { crate::util::pg_json_mut(v); }
    if !out.replies.is_empty() {
        if out.replies.len() > super::replies::MAX_REPLIES || out.replies.iter().any(|q| !q.is_object()) { refuse!(BadRequest, "a reply needs at most 50 qualified targets"); }
        super::replies::dedupe(&mut out.replies);
        out.reply_to = out.replies.first().cloned();
    }
    super::selections::bounds(&super::replies::snapshots(out.reply_to.as_ref(), Some(&json!(out.replies))))?;
    if super::replies::snapshots(out.reply_to.as_ref(), Some(&json!(out.replies))).iter().any(|q| q.get("selection").is_some())
        && ["org:","net:"].iter().any(|prefix| out.to.trim_start_matches('@').starts_with(prefix)) {
        refuse!(BadRequest, "selection replies currently support internal recipients only; external transport has no selection contract");
    }
    for v in [&mut out.reply_to, &mut out.ev].into_iter().flatten() { crate::util::pg_json_mut(v); }
    let explicit_event = out.ev.is_some();
    if !explicit_event {
        out.ev = Some(crate::events::ordinary(&out.from.name(), &out.kind, out.notice, &out.body));
    }
    let to = out.to.trim().trim_start_matches('@').to_string();
    one_time_recipient(out.one_time, &to)?;
    if out.body.trim().is_empty() && out.attachments.is_empty() && out.answers.is_empty() {
        refuse!(BadRequest, "a message needs a body");
    }
    if to.starts_with("org:") || to.starts_with("net:") || out.to.starts_with("@org:") || out.to.starts_with("@net:") {
        if out.urgent {refuse!(BadRequest,"urgent is only for the user or an agent currently in Do Not Disturb");}
        return crate::util::boxed(|| crate::domain::orginbox::send_extern(engine, org_id, &out)).await;
    }
    if !out.answers.is_empty() {
        refuse!(BadRequest, "answers are only for Hubchat question cards from a @net: contact");
    }
    let mut client = engine.db.get().await?;
    if !explicit_event {
        if let Some(reply) = &out.reply_to {
            if let Some(ev) = reply_event(&client, org_id, &org.slug, &out.from.name(), &out.body, reply).await? {
                out.ev = Some(ev);
            }
        }
    }
    let mail_uid = uid("m");
    let sender_name = out.from.name();
    let (sender_agent, sender_gen) = match &out.from {
        From::Agent { id, generation, .. } => (Some(*id), Some(*generation)),
        _ => (None, None),
    };
    let mut user_routed = false;
    if to == "user" {
        if let From::Agent { id, name, .. } = &out.from {
            // a project is transparent for reporting: an agent with no AGENT
            // above it (one under a top-level project too) is top-level
            let row = client.query_one("SELECT ot.superior_of($1)", &[id]).await?;
            let top: bool = row.get::<_, Option<i64>>(0).is_none();
            if !top {
                user_routed = false;
                let aud = client
                    .query_opt(
                        "SELECT 1 FROM ot.effective_audiences WHERE org_id = $1 AND grantee = $2 AND grantor = '@user'
                           AND revoked_at IS NULL AND NOT paused",
                        &[&org_id, name],
                    )
                    .await?;
                if aud.is_none() {
                    if super::orginbox::jobs::job_route(&**client, org_id, *id, &out, None).await?.is_none() {
                        refuse!(
                            Forbidden,
                            "only top-level agents and agents holding a user audience may write to the user; send it to your superior"
                        );
                    }
                    user_routed = true;
                    #[cfg(test)] route_gate().await;
                }
            }
        }
        let tx=client.transaction().await?;
        // U2: the job route found above must still hold inside this transaction, with the job row locked FOR SHARE
        if let (true, From::Agent { id, name, .. }) = (user_routed, &out.from) {
            if super::orginbox::jobs::job_route(&*tx, org_id, *id, &out, None).await?.is_none() {
                refuse!(Forbidden, "only top-level agents and agents holding a user audience may write to the user; send it to your superior ({name}'s job changed)");
            }
        }
        let inserted=tx
            .query_one(
                "INSERT INTO ot.mail (uid, org_id, sender, sender_agent_id, sender_generation, recipient_kind, recipient_name,
                                      kind, notice, body, attachments, reply_to, ev, urgent, urgent_reason, client_op, state, replies)
                 VALUES ($1, $2, $3, $4, $5, 'user', '@user', $6, $7, $8, $9, $10, $11, $12, $13, $14, 'pending', $15) RETURNING id",
                &[
                    &mail_uid, &org_id, &sender_name, &sender_agent, &sender_gen, &out.kind, &out.notice, &out.body,
                    &Value::Array(out.attachments.clone()), &out.reply_to, &out.ev, &out.urgent, &out.urgent_reason,
                    &out.client_op, &Value::Array(out.replies.clone()),
                ],
            )
            .await?;
        super::mail_tags::attach(&tx,org_id,inserted.get(0),&out.tags).await?;
        super::mention_navigation::record_mail(&*tx,org.id,&mail_uid,&out.body,out.urgent_reason.as_deref()).await?;
        let headless_agent_mail = if matches!(out.from, From::Agent { .. }) {
            let raw: Value = tx
                .query_one("SELECT settings FROM ot.orgs WHERE id = $1", &[&org_id])
                .await?
                .get(0);
            crate::feed::groups::org_headless(&raw, engine.cfg.standalone)
        } else {
            false
        };
        tx.commit().await?;
        let mut ch = vec![Change::UserMail, Change::Spark { from: sender_name.clone(), to: "@user".into() }];
        if let Some(a) = sender_agent {
            ch.push(Change::Mailbox(a));
        }
        changes::notify(engine, &org, ch);
        let delivery = if headless_agent_mail {
            "stored — but this org runs HEADLESS: no user is present and no reply is coming. Treat this as a record, not a question."
        } else {
            "delivered to your inbox"
        };
        return Ok(Sent { dnd_held: false, transfer_ids: Vec::new(), uid: mail_uid, to: "user".into(), recipient_state: "live".into(), delivery: delivery.into(), deferred: false });
    }
    // an agent
    let target = client
        .query_opt(
            "SELECT id, state, parent_id, halt IS NOT NULL, kind FROM ot.agents
              WHERE org_id = $1 AND name = $2 AND state <> 'deleted'",
            &[&org_id, &to],
        )
        .await?;
    let Some(target) = target else {
        if let Some(address) = bare_external(engine, out.to.trim())? {
            one_time_recipient(out.one_time, &address)?;
            if out.urgent {refuse!(BadRequest,"urgent is only for the user or an agent currently in Do Not Disturb");}
            drop(client);
            out.to = address;
            return crate::util::boxed(|| crate::domain::orginbox::send_extern(engine, org_id, &out)).await;
        }
        refuse!(NotFound, "no agent named {to} in this organization; nothing was sent");
    };
    // a hub thread is a conversation with a mail hub contact: mail inside the org lies in none (USER 2026-12-03
    // m3bdf028e3871)
    if out.thread.as_deref().is_some_and(|t| !t.trim().is_empty()) {
        refuse!(BadRequest, "thread is only for mail to a mail hub contact (@net:<address>); nothing was sent");
    }
    let target_id: i64 = target.get(0);
    let state: String = target.get(1);
    let halted: bool = target.get(3);
    if target.get::<_, String>(4) == crate::domain::projects::KIND {
        if out.urgent {refuse!(BadRequest,"projects cannot be in Do Not Disturb; urgent needs an agent recipient");}
        let project = crate::domain::projects::Project { id: target_id, name: to.clone(), state };
        // heap-owned, as send_extern: every caller of `send` keeps its future small
        return Box::pin(send_project(engine, &org, client, out, project, mail_uid, notices)).await;
    }
    if state == "unrecoverable" {
        refuse!(Conflict, "{to} cannot be reached (its session is lost); nothing was sent");
    }
    let mut routed: Option<anyhow::Error> = None;
    if let From::Agent { id, name, .. } = &out.from {
        let authorized = authorize(&**client, org_id, *id, name, target_id, &to, out.grant_reply_audience).await;
        if authorized.is_ok() {
            // a reply the normal rules already allow is still a job reply (G1 conditions 1-4): stamp it so the sender may
            // answer back through G2. This decides nothing; the stamp only records the fact.
            if let Some(stamp) = super::orginbox::jobs::job_route(&**client, org_id, *id, &out, Some(target_id)).await? {
                if out.job_reply.is_none() { out.job_reply = Some(stamp); }
            }
        }
        if let Err(refusal) = authorized {
            // G1/G2: the normal rules first, then the one route a job gives its holder and sender
            match super::orginbox::jobs::job_route(&**client, org_id, *id, &out, Some(target_id)).await? {
                Some(stamp) => { if out.job_reply.is_none() { out.job_reply = Some(stamp); } routed = Some(refusal); #[cfg(test)] route_gate().await; }
                None => return Err(refusal),
            }
        }
    }
    // after the reach rules, so a refusal about folders tells only someone who may write to this agent
    if !out.shared_paths.is_empty() {
        drop(client);
        crate::util::boxed(|| super::mail_files::require_access(engine, &org, sender_agent, super::mail_files::To::Agent { id: target_id, name: &to }, &out.shared_paths)).await?;
        client = engine.db.get().await?;
    }
    let tx = client.transaction().await?;
    // the route was found before this transaction: it must still hold now, with the job row locked FOR SHARE, so an
    // ACK, reclaim or move between the early check and this insert cannot slip through
    if let (Some(refusal), From::Agent { id, .. }) = (routed, &out.from) {
        if super::orginbox::jobs::job_route(&*tx, org_id, *id, &out, Some(target_id)).await?.is_none() { return Err(refusal); }
    }
    let dnd_active:bool=tx.query_one("SELECT ot.agent_dnd($1)",&[&target_id]).await?.get(0);
    super::dnd::validate_urgent(out.urgent,out.urgent_reason.as_deref(),matches!(&out.from, From::User),dnd_active)?;
    let dnd_held=dnd_active && !out.urgent;
    let (contact_changes,forwarded) = if direct_user_contact(&out.from, out.ev.as_ref()) {
        super::runtime_notices::deep_reach_batch_tx(&*tx,org_id,target_id,&out.body,false,out.grant_reply_audience,notices).await?
    } else { (Vec::new(),Vec::new()) };
    tx
        .execute(
            "INSERT INTO ot.mail (uid, org_id, sender, sender_agent_id, sender_generation, recipient_kind, recipient_agent_id,
                                  recipient_name, kind, notice, body, attachments, reply_to, ev, urgent, urgent_reason, client_op, state, net_id, net_hub, replies, extra, via)
             VALUES ($1, $2, $3, $4, $5, 'agent', $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, 'pending', $17, $18, $19, $20, $21)",
            &[
                &mail_uid, &org_id, &sender_name, &sender_agent, &sender_gen, &target_id, &to, &out.kind, &out.notice,
                &out.body, &Value::Array(out.attachments.clone()), &out.reply_to, &out.ev, &out.urgent,
                &out.urgent_reason, &out.client_op, &out.net_id, &out.net_hub, &Value::Array(out.replies.clone()), &out.delivery_extra(),
                &crate::caller::via_of(&sender_name),
            ],
        )
        .await?;
    super::mention_navigation::record_mail(&*tx,org.id,&mail_uid,&out.body,out.urgent_reason.as_deref()).await?;
    tx.commit().await?;
    let forwarded_notify = forwarded.clone();
    notices.committed(forwarded);
    drop(client);
    let mut ch = vec![Change::Mailbox(target_id), Change::Spark { from: out.from.spark(), to: to.clone() }];
    if !matches!(out.from,From::Watchdog{..}) {ch.push(Change::EngineEvent(crate::runtime::watchdogs::events::event("mail.waiting",crate::runtime::watchdogs::events::Scope::Agent(org_id,target_id),json!({"agent_id":target_id,"mail_id":mail_uid}))));}
    if let Some(a) = sender_agent {
        ch.push(Change::Mailbox(a));
    }
    if matches!(out.from, From::User) {
        ch.push(Change::UserMail);

    }
    ch.extend(contact_changes);
    changes::notify(engine, &org, ch);
    crate::runtime::notify_running_many(engine, forwarded_notify);
    let (delivery, deferred) = if state != "live" {
        (
            format!("{to} is retired: the message is stored and is delivered if and when {to} is rehired. Nothing schedules a rehire, so send it to a live agent if it matters now."),
            true,
        )
    } else if halted {
        (format!("{to} is halted: the message is queued and nothing will read it until {to} is unhalted."), true)
    } else if dnd_held {
        ("Held (do not disturb): queued durably until the running turn ends.".into(),false)
    } else if out.notice {
        (format!("Stored as a notice: {to} reads it at its next turn, which this notice does not start."), false)
    } else {
        if out.wake {
            if wake_resets_fail_run(&out.from) {
                if let Err(error) = crate::runtime::recovery::forget_hard_fail(engine, target_id).await {
                    tracing::warn!(agent=target_id, error=%format!("{error:#}"), "deliberate mail wake could not reset stalled report");
                }
            }
            crate::runtime::wake(engine, org_id, target_id);
        }
        (format!("Delivered to {to}'s mailbox; it starts or joins {to}'s turn."), false)
    };
    if out.wake && !dnd_held && (!out.notice || state == "live") {
        // a running agent also receives notices at its next tool boundary
        if let Some(h) = engine.agents.get(target_id) {
            h.send(crate::runtime::AgentMsg::Wake);
        }
    }
    Ok(Sent { dnd_held, transfer_ids: Vec::new(), uid: mail_uid, to, recipient_state: state, delivery, deferred })
}

/// Mail to a project node (docs/rust-engine/PROJECT-NODES.md): it waits in
/// the project's mailbox, wakes nobody, and the fair project mail queue hands
/// it to one watcher (`projects::dispatch`). Agents write to it only when they
/// reach it (above or below it, user 2026-10-16 16:11Z); the user always.
#[logged]
async fn send_project(engine: &Arc<Engine>, org: &crate::orgs::OrgHandle, mut client: deadpool_postgres::Object,
                      out: Outgoing, project: crate::domain::projects::Project, mail_uid: String,
                      notices: &mut super::runtime_notices::ForwardedUserNotices) -> Result<Sent> {
    let (sender_agent, sender_gen) = match &out.from {
        From::Agent { id, generation, name } => {
            // a worker acking a job it holds through a dog whose create-time grant names this project
            // (watchdog on behalf W6) needs neither reach nor an audience for that one reply
            let ack_via_grant = match out.reply_to.as_ref().and_then(|q| q["id"].as_str()).or_else(|| out.replies.first().and_then(|q| q["id"].as_str())) {
                Some(reply) => client.query_opt(
                    "SELECT 1 FROM ot.mail c JOIN ot.mail j ON j.uid = c.extra->'via_project'->>'mail' AND j.recipient_agent_id = $3
                       JOIN ot.watchdogs w ON w.owner_agent_id = $1 AND w.kind = 'fair_queue' AND w.uid = j.extra->'claimed'->>'dog'
                        AND (w.memo->'reach_grant'->>'project')::bigint = $3
                      WHERE c.uid = $2 AND c.recipient_agent_id = $1 LIMIT 1", &[id, &reply, &project.id]).await?.is_some(),
                None => false,
            };
            if !ack_via_grant && !crate::domain::projects::reaches(&**client, *id, project.id).await?
                && !super::audiences::effective_holds(&**client, org.id, name, &project.name).await? {
                refuse!(Forbidden, "you need project reach or an audience with {} to write to its mailbox", project.name);
            }
            (Some(*id), Some(*generation))
        }
        From::User => (None, None),
        // a project watchdog in queue form (project-watchdogs F5): engine-originated, one job per fire
        From::Watchdog { .. } => (None, None),
        _ => refuse!(Forbidden, "project {} takes mail only from the user and the agents above or below it", project.name),
    };
    if project.state != "live" {
        refuse!(Conflict, "project {} is retired: nothing was sent", project.name);
    }
    if !out.shared_paths.is_empty() {
        let reply = out.reply_to.as_ref().and_then(|q| q["id"].as_str()).or_else(|| out.replies.first().and_then(|q| q["id"].as_str()));
        // the reply that finishes a job is only a record in the project's mailbox: no agent receives it, so nobody is checked
        let (mut finishes, mut at) = (false, (project.id, project.name.clone(), None));
        if let Some(r) = reply {
            let tx = client.transaction().await?;
            if let Some(a) = sender_agent { finishes = crate::domain::projects::ack_of(&*tx, project.id, a, r).await?.is_some(); }
            // a follow-up goes where `follow_up_plain` below sends it: to the job's holder alone, or into the project it was relayed to
            if !finishes { at = super::orginbox::jobs::receiving(&tx, org.id, project.id, &project.name, sender_agent, r).await?; }
            tx.rollback().await?;
        }
        if !finishes {
            let to = super::mail_files::To::Project { id: at.0, project: &at.1, name: &project.name, holder: at.2 };
            drop(client);
            crate::util::boxed(|| super::mail_files::require_access(engine, org, sender_agent, to, &out.shared_paths)).await?;
            client = engine.db.get().await?;
        }
    }
    let tx = client.transaction().await?;
    // ack mode: an agent's reply to mail the project handed it is its ack
    // (user 2026-10-18 08:01Z), kept as a read record and never queued
    let replied = out.reply_to.as_ref().and_then(|q| q["id"].as_str())
        .or_else(|| out.replies.first().and_then(|q| q["id"].as_str())).map(str::to_string);
    // the user's follow-up in a project thread follows the same rule (USER 2026-11-23 mb52269db6058)
    let follows = sender_agent.is_some() || matches!(out.from, From::User);
    if let (true, Some(r)) = (follows, &replied) {
        if let Some(done) = super::orginbox::jobs::follow_up_plain(&tx, org.id, &project, &out, &mail_uid, sender_agent, sender_gen, r).await? {
            tx.commit().await?;
            drop(client);
            let mut changed = vec![Change::Mailbox(project.id), Change::Mailbox(done.holder.unwrap_or(project.id))];
            if let Some(a) = sender_agent { changed.push(Change::Mailbox(a)); }
            changes::notify(engine, org, changed);
            if let Some(h) = done.holder { if out.wake { crate::runtime::wake(engine, org.id, h); } }
            return Ok(Sent { dnd_held: false, transfer_ids: Vec::new(), uid: mail_uid, to: project.name.clone(), recipient_state: "live".into(),
                delivery: done.note, deferred: false });
        }
    }
    let acked = match (sender_agent, &replied) {
        (Some(a), Some(r)) => crate::domain::projects::ack_of(&*tx, project.id, a, r).await?,
        _ => None,
    };
    if let Some((orig_row, orig_uid, claimed)) = &acked {
        tx.execute(
            "INSERT INTO ot.mail (uid, org_id, sender, sender_agent_id, sender_generation, recipient_kind, recipient_agent_id,
                                  recipient_name, kind, notice, body, attachments, reply_to, ev, urgent, urgent_reason, client_op,
                                  state, read_at, delivered_at, replies, extra)
             VALUES ($1, $2, $3, $4, $5, 'agent', $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, 'read', now(), now(), $17,
                     jsonb_build_object('ack_of', $18::text) || $19::jsonb)",
            &[
                &mail_uid, &org.id, &out.from.name(), &sender_agent, &sender_gen, &project.id, &project.name, &out.kind, &out.notice,
                &out.body, &Value::Array(out.attachments.clone()), &out.reply_to, &out.ev, &out.urgent, &out.urgent_reason,
                &out.client_op, &Value::Array(out.replies.clone()), orig_uid, &out.delivery_extra(),
            ],
        )
        .await?;
        tx.execute(
            &format!("UPDATE ot.mail SET extra = {}
              WHERE id = $1", crate::domain::projects::closed_attempt(
                "jsonb_set(jsonb_set(extra, '{claimed,acked_at}', to_jsonb(now())), '{claimed,ack_mail}', to_jsonb($2::text))", "'acked'", "'acked'")),
            &[orig_row, &mail_uid],
        )
        .await?;
        // the desk's Recently Finished, and its listener's next wait starts now
        let attempt: i64 = tx.query_one("SELECT coalesce((extra->>'attempts')::bigint, 0) FROM ot.mail WHERE id = $1", &[orig_row]).await?.get(0);
        crate::domain::projects::record_ending(&*tx, org.id, project.id, orig_uid, claimed, sender_agent,
            &out.from.name(), "acked", None, attempt, Some(mail_uid.as_str())).await?;
        crate::domain::projects::free_listener(&*tx, sender_agent, claimed).await?;
        // R5: the job this one was relayed from is done too (a no-op for any other job)
        crate::domain::projects::settle_relayed(&*tx, org.id, orig_uid).await?;
        super::mention_navigation::record_mail(&*tx,org.id,&mail_uid,&out.body,out.urgent_reason.as_deref()).await?;
        tx.commit().await?;
        drop(client);
        let me = match &out.from { From::Agent { name, .. } => name.clone(), _ => String::new() };
        changes::notify(engine, org, vec![Change::Mailbox(project.id), Change::Mailbox(sender_agent.unwrap_or_default()),
            Change::Spark { from: out.from.spark(), to: project.name.clone() }]);
        let handed = crate::domain::projects::dispatch(engine, org.id, project.id).await?;
        crate::domain::projects::dispatch_relayed_parent(engine, org.id, &orig_uid).await;
        let next = handed.iter().find(|h| h.watcher == me).map(|h| h.copy.clone());
        let delivery = match next {
            Some(c) => format!("Ack recorded for {} in project {}'s mailbox; it handed you the next mail, {c}.", replied.unwrap_or_default(), project.name),
            None => format!("Ack recorded for {} in project {}'s mailbox; no mail is waiting for you now.", replied.unwrap_or_default(), project.name),
        };
        return Ok(Sent { dnd_held: false, transfer_ids: Vec::new(), uid: mail_uid, to: project.name, recipient_state: "live".into(), delivery, deferred: false });
    }
    let (contact_changes,forwarded) = if direct_user_contact(&out.from, out.ev.as_ref()) {
        super::runtime_notices::deep_reach_batch_tx(&*tx,org.id,project.id,&out.body,false,out.grant_reply_audience,notices).await?
    } else { (Vec::new(),Vec::new()) };
    tx.execute(
        "INSERT INTO ot.mail (uid, org_id, sender, sender_agent_id, sender_generation, recipient_kind, recipient_agent_id,
                              recipient_name, kind, notice, body, attachments, reply_to, ev, urgent, urgent_reason, client_op, state, replies, extra, via)
         VALUES ($1, $2, $3, $4, $5, 'agent', $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, 'pending', $17, $18, $19)",
        &[
            &mail_uid, &org.id, &out.from.name(), &sender_agent, &sender_gen, &project.id, &project.name, &out.kind, &out.notice,
            &out.body, &Value::Array(out.attachments.clone()), &out.reply_to, &out.ev, &out.urgent, &out.urgent_reason,
            &out.client_op, &Value::Array(out.replies.clone()), &out.delivery_extra(), &crate::caller::via_of(&out.from.name()),
        ],
    )
    .await?;
    super::mention_navigation::record_mail(&*tx,org.id,&mail_uid,&out.body,out.urgent_reason.as_deref()).await?;
    // a watchdog's job nudges only when the queue went from empty to one waiting job (counted with the insert)
    let first_waiting = matches!(out.from, From::Watchdog { .. })
        && tx.query_one("SELECT count(*) FROM ot.mail WHERE recipient_agent_id = $1 AND state = 'pending'", &[&project.id]).await?.get::<_, i64>(0) == 1;
    tx.commit().await?;
    let forwarded_notify = forwarded.clone();
    notices.committed(forwarded);
    drop(client);
    let mut ch = vec![
        Change::Mailbox(project.id),
        Change::Spark { from: out.from.spark(), to: project.name.clone() },
        Change::EngineEvent(crate::runtime::watchdogs::events::event("mail.waiting",
            crate::runtime::watchdogs::events::Scope::Agent(org.id, project.id), json!({"agent_id": project.id, "mail_id": mail_uid}))),
    ];
    if let Some(a) = sender_agent {
        ch.push(Change::Mailbox(a));
    }
    if matches!(out.from, From::User) {
        ch.push(Change::UserMail);
    }
    ch.extend(contact_changes);
    changes::notify(engine, org, ch);
    crate::runtime::notify_running_many(engine, forwarded_notify);
    let handed = crate::domain::projects::dispatch(engine, org.id, project.id).await?;
    let delivery = match handed.iter().find(|h| h.mail == mail_uid) {
        Some(h) => format!(
            "Delivered to project {}'s mailbox; its fair queue handed it to {} (fair_queue watchdog {}), who now has it as ordinary mail from you.",
            project.name, h.watcher, h.dog),
        None if matches!(out.from, From::User) => Box::pin(nudge_project(engine, org.id, &project, None)).await?,
        None if first_waiting => {
            let handle = match &out.from { From::Watchdog { key, .. } => key.clone(), _ => String::new() };
            Box::pin(nudge_project(engine, org.id, &project, Some(&handle))).await?
        }
        None => {
            // who could take it and why not: every listener busy, halted or paused is not "nobody watches"
            let client = engine.db.get().await?;
            let st = crate::domain::projects::queue_state(&**client, org.id, project.id, Some(&mail_uid)).await?;
            crate::domain::projects::sent_note(&project.name, &st)
        }
    };
    Ok(Sent { dnd_held: false, transfer_ids: Vec::new(), uid: mail_uid, to: project.name, recipient_state: "live".into(), delivery, deferred: false })
}

/// Outside mail queued in a project nobody watches: the same nudge a user post gets (spec D8).
#[logged]
pub(crate) async fn nudge_unwatched(engine: &Arc<Engine>, org_id: i64, project: i64, name: &str) {
    let p = crate::domain::projects::Project { id: project, name: name.to_string(), state: "live".into() };
    if let Err(error) = Box::pin(nudge_project(engine, org_id, &p, None)).await {
        tracing::warn!(org_id, project, %error, "outside job nudge skipped");
    }
}

/// The user wrote to a project and no watcher took it (user 2026-10-18
/// 07:46Z): when nobody watches the project at all, wake one agent directly
/// under it (`projects::nudge_target`) and ask it to arm a fair_queue dog,
/// unless Runtime settings turn that off (07:47Z);
/// with nobody to ask, say that nobody can pick the mail up. Returns the
/// send's delivery note.
#[logged]
async fn nudge_project(engine: &Arc<Engine>, org_id: i64, project: &crate::domain::projects::Project, dog: Option<&str>) -> Result<String> {
    use crate::domain::projects::{unwatched_note, Nudge};
    let client = engine.db.get().await?;
    if crate::domain::projects::watched(&**client, org_id, project.id).await? {
        let st = crate::domain::projects::queue_state(&**client, org_id, project.id, None).await?;
        // the user's post is the newest waiting mail: its place is the queue's length
        let waiting: i64 = client
            .query_one("SELECT count(*) FROM ot.mail WHERE recipient_agent_id = $1 AND state = 'pending'", &[&project.id])
            .await?
            .get(0);
        return Ok(crate::domain::projects::wait_note(&project.name, &crate::domain::projects::QueueState { position: Some(waiting).filter(|n| *n > 0), ..st }));
    }
    let paused = crate::domain::projects::queue_state(&**client, org_id, project.id, None).await?;
    if paused.paused > 0 {
        // a listener exists but its dog is paused: nobody is missing, so nobody is asked to arm one
        return Ok(crate::domain::projects::wait_note(&project.name, &paused));
    }
    if !engine.settings.project_listener_wake() {
        return Ok(unwatched_note(&project.name, &Nudge::Off));
    }
    let Some((_, name)) = crate::domain::projects::nudge_target(engine, &**client, project.id).await? else {
        return Ok(unwatched_note(&project.name, &Nudge::Nobody));
    };
    drop(client);
    let body = match dog {
        // a project watchdog's job (queue form): its own wording, nudged once per empty-to-waiting transition
        Some(handle) => {
            let uid = handle.split_once('/').map(|x| x.1).unwrap_or(handle);
            format!("Watchdog @{handle} (\"{uid}\") queued a job in project {p}'s mailbox, and no agent watches project {p} with a fair_queue watchdog, so its jobs wait. \
                Arm one now (orgtree_watchdog create kind=fair_queue target={p}), or change the dog's form with orgtree_watchdog configure id={handle} project_delivery=...",
                p = project.name)
        }
        None => format!(
            "The user wrote to project {p}'s mailbox, and no agent watches project {p} with a fair_queue watchdog, so nobody will receive it. \
             Arm one now: orgtree_watchdog action=create kind=fair_queue target={p}. Arming it hands you the waiting mail.",
            p = project.name),
    };
    let mut nudge = Outgoing::new(From::System, &name, &body);
    nudge.grant_reply_audience = false;
    Box::pin(send(engine, org_id, nudge)).await?;
    Ok(unwatched_note(&project.name, &Nudge::Woke(name)))
}

/// A relay put a job into `project`'s queue and nobody there could take it: the nudge a watchdog's queued job gets (spec F5).
#[logged]
pub(crate) async fn nudge_relayed(engine: &Arc<Engine>, org_id: i64, project: &crate::domain::projects::Project) -> Result<String> {
    nudge_project(engine, org_id, project, Some(&format!("{}/relay", project.name))).await
}

/// A bare recipient is resolved only when no internal agent has that name.
#[logged]
fn bare_external(engine: &Engine, to: &str) -> Result<Option<String>> {
    if to.starts_with('@') || to.is_empty() { return Ok(None); }
    crate::net::resolve_bare(to, engine.orgs.get(to).is_some(), &crate::net::remote_peers(engine))
}

/// Attachment staging needs the transport before choosing its file policy.
/// Resolve once to an explicit address, then send through the ordinary gate.
#[logged]
pub async fn attachment_recipient(engine: &Engine, org_id: i64, to: &str) -> Result<String> {
    let to = to.trim();
    if to.starts_with('@') || to == "user" || to.starts_with("org:") || to.starts_with("net:") { return Ok(to.into()); }
    let client = engine.db.get().await?;
    let internal = client.query_opt("SELECT 1 FROM ot.agents WHERE org_id=$1 AND name=$2 AND state <> 'deleted'", &[&org_id, &to]).await?.is_some();
    drop(client);
    if internal { return Ok(to.into()); }
    Ok(bare_external(engine, to)?.unwrap_or_else(|| to.into()))
}

/// Linked replies use stored identity/metadata, never body-prefix recognition.
#[logged]
async fn reply_event(client: &tokio_postgres::Client, org_id: i64, org: &str, who: &str, body: &str, reply: &Value) -> Result<Option<Value>> {
    let id = reply["id"].as_str().unwrap_or("");
    match reply["kind"].as_str().unwrap_or("") {
        "document" => {
            // a presentation's slug or its old id (migration 0073); the event names the slug
            let r = client.query_opt("SELECT node_name, title, slug FROM ot.documents WHERE org_id=$1 AND id=ot.document_ref($1, $2)", &[&org_id, &id]).await?;
            Ok(r.map(|r| crate::events::typed("reply.document", who,
                json!({ "kind":"document", "org":org, "id":r.get::<_, String>(2), "node":r.get::<_, String>(0), "title":r.get::<_, String>(1) }),
                json!({ "body":body }))))
        }
        "mail" => {
            let r = client.query_opt("SELECT sender, created_at, body, recipient_kind, recipient_name, extra FROM ot.mail WHERE ((ot.mail.sender NOT LIKE '@org:%' AND ot.mail.sender NOT LIKE '@net:%' AND COALESCE(ot.mail.ev->>'variant','') <> 'runtime.external_unroutable' AND ot.mail.extra->>'transfer_failure' IS NULL) OR NOT EXISTS (SELECT 1 FROM ot.orgs inbox_org WHERE inbox_org.id=ot.mail.org_id AND inbox_org.settings->'org_inbox_enabled'='false'::jsonb)) AND org_id=$1 AND uid=$2", &[&org_id,&id]).await?;
            Ok(r.map(|r| {
                let sender: String = r.get(0);
                let at = crate::util::iso(r.get(1));
                let kind: String = r.get(3);
                let target: String = r.get(4);
                crate::events::typed("reply.mail", who,
                    json!({ "kind":"mail", "org":org, "id":id, "sender":sender, "at":at,
                            "box":if kind == "agent" { "node" } else { "user" }, "node":if kind == "agent" { Some(target) } else { None } }),
                    json!({ "body":body, "quote":{ "from":sender, "at":at,
                        "gist":gist(&super::forward::gist_source(&r.get::<_,String>(2), &r.get::<_,Option<Value>>(5).unwrap_or(Value::Null)),600) } }))
            }))
        }
        _ => Ok(None),
    }
}

/// The message an agent answers (`orgtree_message` `reply_to`): mail it
/// received or sent (the id that ends its FROM line; orgtree_inbox lists
/// them), or an outside message it sent from the org mailbox (the id
/// orgtree_message reported). The quote is what the recipient sees above the
/// reply; `net_id` is what a reply over the mail hub carries.
#[logged]
pub async fn agent_reply_quote(engine: &Engine, org_id: i64, agent_id: i64, agent: &str, reference: &str) -> Result<Value> {
    let id = reference.trim().trim_start_matches("@mail:").trim();
    if id.is_empty() {
        refuse!(BadRequest, "reply_to needs the id of the message you are answering");
    }
    let client = engine.db.get().await?;
    let r = client
        .query_opt(
            "SELECT uid, sender, created_at, body, recipient_kind, recipient_name, net_id, extra FROM ot.mail
              WHERE ((ot.mail.sender NOT LIKE '@org:%' AND ot.mail.sender NOT LIKE '@net:%' AND COALESCE(ot.mail.ev->>'variant','') <> 'runtime.external_unroutable' AND ot.mail.extra->>'transfer_failure' IS NULL) OR NOT EXISTS (SELECT 1 FROM ot.orgs inbox_org WHERE inbox_org.id=ot.mail.org_id AND inbox_org.settings->'org_inbox_enabled'='false'::jsonb)) AND org_id = $1 AND uid = $2 AND (recipient_agent_id = $3 OR sender_agent_id = $3)",
            &[&org_id, &id, &agent_id],
        )
        .await?;
    if let Some(r) = r {
        let mut q = json!({ "kind": "mail", "id": r.get::<_, String>(0), "from": r.get::<_, String>(1),
                            "at": crate::util::iso(r.get(2)),
                            "gist": gist(&super::forward::gist_source(&r.get::<_, String>(3), &r.get::<_, Option<Value>>(7).unwrap_or(Value::Null)), 600) });
        if r.get::<_, String>(4) == "user" {
            q["box"] = json!("user");
        } else {
            q["box"] = json!("node");
            q["node"] = json!(r.get::<_, String>(5));
        }
        if let Some(n) = r.get::<_, Option<String>>(6) {
            q["net_id"] = json!(n);
        }
        return Ok(q);
    }
    if let Some(q) = crate::domain::orginbox::sent_quote(&client, org_id, id, agent).await? {
        return Ok(q);
    }
    refuse!(NotFound, "reply_to: no message {id} among the mail you received or sent (the id ends its FROM line; orgtree_inbox lists them)");
}

/// Mail reach, including the direct parent's optional sibling gate.
#[logged]
pub(crate) async fn authorize(
    client: &impl tokio_postgres::GenericClient, org_id: i64,
    from_id: i64, from_name: &str, to_id: i64, to_name: &str, grant_reply_audience: bool,
) -> Result<()> {
    if from_id == to_id { refuse!(BadRequest, "you cannot write to yourself"); }
    let rel = client.query_one(
        "WITH RECURSIVE up(id,parent_id,org_id) AS (
           SELECT id,parent_id,org_id FROM ot.agents WHERE id=$2
           UNION SELECT a.id,a.parent_id,a.org_id FROM ot.agents a JOIN up ON a.id=up.parent_id
             WHERE a.org_id=up.org_id AND a.id<>$2)
         SELECT ot.superior_of($1),ot.superior_of($2),
           EXISTS(SELECT 1 FROM up WHERE id=$1 AND id<>$2), f.parent_id,t.parent_id,p.name,p.scope
         FROM ot.agents f JOIN ot.agents t ON t.id=$2
         LEFT JOIN ot.agents p ON p.id=f.parent_id WHERE f.id=$1", &[&from_id,&to_id]).await?;
    let from_superior: Option<i64> = rel.get(0);
    let to_superior: Option<i64> = rel.get(1);
    let ancestor: bool = rel.get(2);
    if ancestor {
        if grant_reply_audience && to_superior != Some(from_id) {
            client.execute(
                "INSERT INTO ot.audiences(org_id,grantee,grantor,reason)
                 SELECT $1,$2,$3,'reply to a message from a distant superior'
                 WHERE NOT EXISTS(SELECT 1 FROM ot.audiences WHERE org_id=$1 AND grantee=$2 AND grantor=$3 AND revoked_at IS NULL)",
                &[&org_id,&to_name,&from_name]).await?;
        }
        return Ok(());
    }
    let parent_name: Option<String> = rel.get(5);
    let parent_scope: Option<Value> = rel.get(6);
    let relation = super::peer_mail::Relation { from:from_id,to:to_id,from_parent:rel.get(3),to_parent:rel.get(4),
        from_superior,ancestor:false,
        enabled:super::peer_mail::enabled(parent_scope.as_ref().unwrap_or(&Value::Null)) };
    let parent_name = parent_name.as_deref().unwrap_or("your parent");
    if super::peer_mail::check(relation,false,parent_name).is_ok() { return Ok(()); }
    let audience = super::peer_mail::audience_allows(client,org_id,from_name,to_name).await?;
    super::peer_mail::check(relation,audience,parent_name)
}

/// Test hook: a send that found its job route pauses here (reports `reached`, waits for `proceed`) so a test can ACK
/// the job between the early check and the send's own transaction. Armed once, taken by the next send.
#[cfg(test)]
pub(crate) static ROUTE_GATE: std::sync::Mutex<Option<(Arc<tokio::sync::Notify>, Arc<tokio::sync::Notify>)>> = std::sync::Mutex::new(None);

#[cfg(test)]
#[nolog]
async fn route_gate() {
    let gate = ROUTE_GATE.lock().unwrap().take();
    if let Some((reached, proceed)) = gate {
        reached.notify_one();
        proceed.notified().await;
    }
}

/// A wake-up from the engine itself (crash recovery, watchdogs, freezes ending).
#[logged]
pub async fn system_wake(engine: &Arc<Engine>, org_id: i64, agent_id: i64, text: &str) -> Result<()> {
    system_event(engine, org_id, agent_id, text, false, None).await
}

/// A typed engine message; passive notices never independently admit a turn.
#[logged]
pub async fn system_event(engine: &Arc<Engine>, org_id: i64, agent_id: i64, text: &str, notice: bool, ev: Option<Value>) -> Result<()> {
    let client = engine.db.get().await?;
    let name: String = client.query_one("SELECT name FROM ot.agents WHERE id = $1", &[&agent_id]).await?.get(0);
    drop(client);
    let mut out = Outgoing::new(From::System, &name, text);
    out.kind = "system".into();
    out.notice = notice;
    out.ev = ev;
    send(engine, org_id, out).await?;
    Ok(())
}

/// The one-line summary a mail spark or notification carries.
#[logged]
pub fn summary(body: &str) -> String {
    gist(body, 160)
}

/// First-task messages have their own handoff card, including the actual seat.
#[logged]
pub async fn kickoff_event(engine: &Engine, org_id: i64, org: &str, node: &str, by: &str, reason: &str, body: &str) -> Result<Value> {
    let client=engine.db.get().await?;
    let row=client.query_one("SELECT generation,tier,grant_credits::float8 FROM ot.agents WHERE org_id=$1 AND name=$2", &[&org_id,&node]).await?;
    Ok(crate::events::typed("lifecycle.kickoff",by,crate::events::node_ref(org,node,row.get::<_,i32>(0) as i64),
        json!({"body":body,"hired_by":by,"reason":reason,"tier":row.get::<_,String>(1),"grant":row.get::<_,f64>(2)})))
}

// Classification only: do not separately log an event's private body.
#[nolog]
fn direct_user_contact(from: &From, event: Option<&Value>) -> bool {
    let variant = event.and_then(|e| e["variant"].as_str()).unwrap_or("");
    matches!(from, From::User) && (variant.starts_with("ordinary.") || variant.starts_with("reply."))
}

#[cfg(test)]
mod direct_contact_tests {
    use super::*;

    // Admission wiring checks supplement the pure batching-policy tests without a live DB.
    #[test]
    fn project_user_mail_uses_the_same_forwarding_transaction() {
        let source = include_str!("mail.rs");
        let project = source.split("async fn send_project(").nth(1).unwrap()
            .split("async fn nudge_project(").next().unwrap();
        assert!(project.contains("deep_reach_batch_tx"), "project admission must forward the user message atomically");
        assert!(project.contains("notices.committed"), "project forwarding must record only committed ancestors");
    }

    #[test]
    fn user_broadcast_shares_forwarding_state_across_recipients() {
        let source = include_str!("../http/nodes.rs");
        let broadcast = source.split("pub async fn broadcast(").nth(1).unwrap()
            .split("async fn project_audience(").next().unwrap();
        assert!(broadcast.contains("ForwardedUserNotices::default()"), "broadcast needs one forwarding batch");
        assert!(broadcast.contains("send_with_notices"), "broadcast recipients must share committed forwarding state");
    }

    #[test]
    fn user_message_and_reply_are_contacts() {
        for variant in ["ordinary.message", "ordinary.notice", "reply.mail", "reply.document"] {
            assert!(direct_user_contact(&From::User, Some(&json!({"variant":variant}))));
        }
    }

    #[test]
    fn automatic_and_external_senders_cannot_create_user_access() {
        for from in [From::System, From::Extern("@org:elsewhere".into()),
            From::Agent{id:1,name:"sender".into(),generation:1}] {
            assert!(!direct_user_contact(&from, Some(&json!({"variant":"ordinary.message"}))));
        }
    }

    #[test]
    fn user_typed_lifecycle_is_not_direct_contact() {
        assert!(!direct_user_contact(&From::User, Some(&json!({"variant":"lifecycle.hired"}))));
        assert!(!direct_user_contact(&From::User, None));
    }
}

#[cfg(test)]
mod dm_panel_extra_tests {
    use super::{From, Outgoing};
    use serde_json::json;

    #[test]
    fn a_dm_panel_message_stores_its_surface_and_ordinary_mail_stores_none() {
        let mut out = Outgoing::new(From::User, "worker", "hello");
        assert_eq!(out.delivery_extra(), json!({}), "ordinary mail keeps an empty extra");
        out.dm_panel = true;
        assert_eq!(out.delivery_extra(), json!({ "surface": "dm" }));
    }

    #[test]
    fn a_desk_message_stores_its_surface() {
        let mut out = Outgoing::new(From::User, "worker", "hello");
        out.desk = true;
        assert_eq!(out.delivery_extra(), json!({ "surface": "desk" }));
    }

    /// USER 2026-11-29 mb59e62f8fe56: a forward keeps its messages in structured form for the desktop.
    #[test]
    fn a_forward_stores_its_messages() {
        let mut out = Outgoing::new(From::User, "worker", "the frame, the quote and the note");
        let forward = json!({ "note": "see this", "items": [{ "id": "m1", "from": "alpha", "text": "hello" }] });
        out.forward = Some(forward.clone());
        out.dm_panel = true;
        assert_eq!(out.delivery_extra(), json!({ "surface": "dm", "forward": forward }));
    }

    #[test]
    fn a_megaphone_copy_stores_its_project_mark() {
        let mut out = Outgoing::new(From::User, "member", "hello all");
        let mark = json!({ "id": 7, "name": "crew", "send": "g1", "to": 3 });
        out.megaphone = Some(mark.clone());
        assert_eq!(out.delivery_extra(), json!({ "megaphone": mark }));
    }
}
