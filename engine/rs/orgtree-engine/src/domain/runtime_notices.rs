//! Retained runtime cards. These messages report a settled outcome; they do
//! not change retry, freeze or process ownership decisions.
use std::sync::Arc;
use anyhow::Result;
use serde_json::{json, Value};
use crate::engine::Engine;
use super::mail::{self, From, Outgoing};

/// `tell` false: a failure in a run already reported; its event still fires.
#[logged]
pub async fn end_turn(engine: &Arc<Engine>, org_id: i64, agent_id: i64, error: Option<&str>, freeze: Option<&Value>, door: Option<&str>, tell: bool) -> Result<()> {
    if error.is_none() && freeze.is_none() { return Ok(()) }
    if freeze.is_none() {crate::runtime::watchdogs::events::emit(engine,crate::runtime::watchdogs::events::event("turn.stalled",crate::runtime::watchdogs::events::Scope::Agent(org_id,agent_id),json!({"agent_id":agent_id})));}
    if !tell { return Ok(()) }
    let c=engine.db.get().await?;
    let r=c.query_one("SELECT a.name,a.generation,p.name,a.account,a.session_id,o.slug FROM ot.agents a JOIN ot.orgs o ON o.id=a.org_id LEFT JOIN ot.agents p ON p.id=ot.live_superior_of(a.id) WHERE a.id=$1 AND a.org_id=$2", &[&agent_id,&org_id]).await?;
    drop(c);
    let name:String=r.get(0);
    let parent:Option<String>=r.get(2);
    let org:String=r.get(5);
    let audience=if parent.is_some(){"superior"}else{"user"};
    let target=parent.as_deref().unwrap_or("user");
    let object=crate::events::node_ref(&org,&name,r.get::<_,i32>(1) as i64);
    let (variant,fields,body)=if let Some(f)=freeze {
        let lane=r.get::<_,Option<String>>(3).unwrap_or_else(||"primary".into());
        ("runtime.report_limited",json!({"report":name,"report_name":name,"audience":audience,"lane":lane,"reset_at":f["until"],"err":f["error"]}),format!("{name} reached its usage limit and is held until {}.",f["until"].as_str().unwrap_or("its reset")))
    } else {
        let err=error.unwrap_or("");
        ("runtime.report_stalled",json!({"report":name,"report_name":name,"audience":audience,"cause":"terminal","attempts":null,"classified":null,"door":door,"err":err}),format!("{name}'s turn ended with an error: {err}"))
    };
    let mut out=Outgoing::new(From::System,target,&body);
    out.kind="status".into();
    out.ev=Some(crate::events::typed(variant,"@system",object,fields));
    mail::send(engine,org_id,out).await?;
    Ok(())
}

/// Deterministic `client_op` for an Antigravity hung-tool automatic resume wake,
/// used to reconcile uncertain send results against `ot.mail` and to bind the
/// recovery turn back to its original turn's single resume allowance.
#[nolog]
pub fn agy_tool_hang_resume_client_op(agent_id: i64, origin_turn_id: i64) -> String {
    format!("agy-tool-hang-resume:{agent_id}:{origin_turn_id}")
}

/// Extract the original `turn_id` from an Antigravity hung-tool automatic
/// resume `client_op` belonging to `agent_id`, or `None` for any non-recovery mail.
#[nolog]
pub fn parse_agy_tool_hang_resume_origin(client_op: &str, agent_id: i64) -> Option<i64> {
    let prefix = format!("agy-tool-hang-resume:{agent_id}:");
    client_op.strip_prefix(&prefix)?.parse::<i64>().ok().filter(|id| *id > 0)
}

/// An Antigravity turn hit the in-flight tool ceiling and was stopped cleanly:
/// queue one fresh turn naming the hung tool so the seat can check state and
/// retry or continue without looping.
#[logged]
pub async fn agy_tool_hang_resume(
    engine: &Arc<Engine>,
    org_id: i64,
    agent_id: i64,
    turn_id: i64,
    tool: &str,
    since_iso: &str,
    waited_s: u64,
) -> Result<String> {
    let client = engine.db.get().await?;
    let name: String = client.query_one("SELECT name FROM ot.agents WHERE id = $1", &[&agent_id]).await?.get(0);
    drop(client);
    let text = format!(
        "Your previous turn was stopped because tool `{tool}` hung (stuck in tool {tool} since {since_iso}; no output for {waited_s}s) and the Antigravity process was shut down.\n\n\
         Whatever ran before `{tool}` was not undone, and `{tool}` itself may or may not have completed on disk or in Orgtree before hanging. Check the actual state before retrying, then retry or continue where you left off. If any bounded tool hangs again on this resumed turn, Orgtree will stop and report instead of starting a third turn."
    );
    let mut out = Outgoing::new(From::System, &name, &text);
    out.kind = "system".into();
    out.notice = false;
    out.client_op = Some(agy_tool_hang_resume_client_op(agent_id, turn_id));
    Ok(mail::send(engine, org_id, out).await?.uid)
}

/// Reconcile an uncertain `agy_tool_hang_resume` failure: if the wake mail
/// actually committed in `ot.mail`, ensure the agent is woken and return `Ok(true)`.
#[logged]
pub async fn agy_tool_hang_resume_reconcile(
    engine: &Arc<Engine>,
    org_id: i64,
    agent_id: i64,
    turn_id: i64,
) -> Result<bool> {
    let op = agy_tool_hang_resume_client_op(agent_id, turn_id);
    let client = engine.db.get().await?;
    let found = client
        .query_opt(
            "SELECT uid FROM ot.mail WHERE org_id = $1 AND recipient_agent_id = $2 AND client_op = $3 LIMIT 1",
            &[&org_id, &agent_id, &op],
        )
        .await?
        .is_some();
    drop(client);
    if found {
        crate::runtime::wake(engine, org_id, agent_id);
    }
    Ok(found)
}

/// Deterministic `client_op` for an Antigravity mid-turn `INVALID_ARGUMENT (400)`
/// automatic resume wake, used to reconcile uncertain send results against
/// `ot.mail` and to bind the recovery turn back to its original turn's single
/// resume allowance.
#[nolog]
pub fn agy_400_resume_client_op(agent_id: i64, origin_turn_id: i64) -> String {
    format!("agy-400-resume:{agent_id}:{origin_turn_id}")
}

/// Extract the original `turn_id` from an Antigravity mid-turn 400 automatic
/// resume `client_op` belonging to `agent_id`, or `None` for any non-recovery mail.
#[nolog]
pub fn parse_agy_400_resume_origin(client_op: &str, agent_id: i64) -> Option<i64> {
    let prefix = format!("agy-400-resume:{agent_id}:");
    client_op.strip_prefix(&prefix)?.parse::<i64>().ok().filter(|id| *id > 0)
}

/// What the automatic resume after an Antigravity API error tells the agent.
/// A 400 names the abort before the last step's tools ran and advises flat
/// evidence calls; a 404 (an entity the request named was gone) says only
/// that the turn stopped part-way.
#[nolog]
pub fn agy_resume_text(error: &str) -> &'static str {
    if crate::runtime::agy::is_agy_not_found_404(error) {
        return "Your previous turn stopped part-way with the Antigravity API error NOT_FOUND (code 404): Requested entity was not found. The Antigravity process was restarted on this same conversation.\n\n\
        Earlier completed steps were not undone; check state if unsure and continue where you left off. If this resumed turn hits another such error, Orgtree will stop and report it instead of resuming again.";
    }
    "Your previous turn aborted mid-stream with INVALID_ARGUMENT (code 400) before the last step's tool calls ran, and the Antigravity process was restarted on this same conversation.\n\n\
        Earlier completed steps were not undone; check state if unsure and continue where you left off. When recording docket evidence, use flat orgtree_work(action=\"evidence\", slug, kind, ref, note) calls (one per item) rather than a batch `items` array. If this resumed turn hits another 400, Orgtree will stop and report it instead of resuming again."
}

/// An Antigravity turn aborted mid-stream with `INVALID_ARGUMENT (code 400)`
/// or `NOT_FOUND (code 404)`: queue one fresh turn on the same conversation
/// that says so (`agy_resume_text`).
#[logged]
pub async fn agy_400_resume(
    engine: &Arc<Engine>,
    org_id: i64,
    agent_id: i64,
    origin_turn_id: i64,
    error: &str,
) -> Result<String> {
    let client = engine.db.get().await?;
    let name: String = client.query_one("SELECT name FROM ot.agents WHERE id = $1", &[&agent_id]).await?.get(0);
    drop(client);
    let mut out = Outgoing::new(From::System, &name, agy_resume_text(error));
    out.kind = "system".into();
    out.notice = false;
    out.client_op = Some(agy_400_resume_client_op(agent_id, origin_turn_id));
    Ok(mail::send(engine, org_id, out).await?.uid)
}

/// Reconcile an uncertain `agy_400_resume` failure: if the wake mail actually
/// committed in `ot.mail`, ensure the agent is woken and return `Ok(true)`.
#[logged]
pub async fn agy_400_resume_reconcile(
    engine: &Arc<Engine>,
    org_id: i64,
    agent_id: i64,
    origin_turn_id: i64,
) -> Result<bool> {
    let op = agy_400_resume_client_op(agent_id, origin_turn_id);
    let client = engine.db.get().await?;
    let found = client
        .query_opt(
            "SELECT uid FROM ot.mail WHERE org_id = $1 AND recipient_agent_id = $2 AND client_op = $3 LIMIT 1",
            &[&org_id, &agent_id, &op],
        )
        .await?
        .is_some();
    drop(client);
    if found {
        crate::runtime::wake(engine, org_id, agent_id);
    }
    Ok(found)
}

/// A turn that failed before its provider ran (3.x `_turn_abandoned` from the
/// terminal belt). Nothing retries it: a launch that cannot start would fail
/// the same way again. So the agent gets its own copy, which waits for its
/// next turn without waking it, and its superior (the user at the top level)
/// is told and can act. `tell` false: a failure in a run already reported;
/// its event still fires.
#[logged]
pub async fn launch_failed(engine: &Arc<Engine>, org_id: i64, agent_id: i64, door: &str, err: &str, tell: bool) -> Result<()> {
    crate::runtime::watchdogs::events::emit(engine,crate::runtime::watchdogs::events::event("turn.stalled",crate::runtime::watchdogs::events::Scope::Agent(org_id,agent_id),json!({"agent_id":agent_id})));
    if !tell { return Ok(()) }
    let c=engine.db.get().await?;
    let r=c.query_one("SELECT a.name,a.generation,p.name,o.slug,a.session_id FROM ot.agents a JOIN ot.orgs o ON o.id=a.org_id LEFT JOIN ot.agents p ON p.id=ot.live_superior_of(a.id) WHERE a.id=$1 AND a.org_id=$2", &[&agent_id,&org_id]).await?;
    drop(c);
    let name:String=r.get(0);
    let parent:Option<String>=r.get(2);
    let org:String=r.get(3);
    let session=json!({"kind":"session","org":org,"node":name,"session_id":r.get::<_,Option<String>>(4).unwrap_or_default()});
    // never a wake: the mail the failed turn held is back in the mailbox, so a
    // wake would retry the launch at once (3.x: the failing agent is never driven)
    let mut own=Outgoing::new(From::System,&name,&format!("Your turn could not start: {err}"));
    own.kind="system".into();
    own.notice=true;
    own.wake=false;
    own.ev=Some(crate::events::typed("runtime.turn_failed_terminal","@system",session,json!({"door":door,"err":err})));
    mail::send(engine,org_id,own).await?;
    let audience=if parent.is_some(){"superior"}else{"user"};
    let mut out=Outgoing::new(From::System,parent.as_deref().unwrap_or("user"),&format!("{name}'s turn could not start: {err}"));
    out.kind="status".into();
    out.ev=Some(crate::events::typed("runtime.report_stalled","@system",crate::events::node_ref(&org,&name,r.get::<_,i32>(1) as i64),
        json!({"report":name,"report_name":name,"audience":audience,"cause":"terminal","attempts":null,"classified":null,"door":door,"err":err})));
    mail::send(engine,org_id,out).await?;
    Ok(())
}

#[logged]
pub fn build_ref(engine: &Engine) -> Value {
    let commit=option_env!("ORGTREE_BUILD_COMMIT").unwrap_or("rust-engine");
    json!({"kind":"build","commit":commit,"short":commit.chars().take(7).collect::<String>(),
        "dirty":false,"pid":engine.boot.pid,"provenance":"unknown"})
}

#[logged]
pub async fn restarted(engine: &Arc<Engine>, org_id:i64, agent_id:i64, interrupted:bool, rights:Option<&str>) -> Result<()> {
    let text="The engine restarted while you were working. Continue where you left off.";
    let (variant,fields,body)=if interrupted {
        ("context.drive_restart_interrupted",json!({"text":text,"summary":"The engine stopped during the preceding turn."}),text.to_string())
    } else {
        ("runtime.restart_notice",json!({"prev_pid":null,"started_at":crate::util::iso(engine.boot.started_at),"branch":option_env!("ORGTREE_BUILD_BRANCH"),"version":env!("CARGO_PKG_VERSION")}),restart_body(env!("CARGO_PKG_VERSION"), option_env!("ORGTREE_BUILD_COMMIT").unwrap_or("unknown"), engine.boot.pid, &crate::util::iso(engine.boot.started_at), engine_session(engine), rights))
    };
    let ev=crate::events::typed(variant,"@system",build_ref(engine),fields);
    mail::system_event(engine,org_id,agent_id,&body,!interrupted,Some(ev)).await
}

/// The agent moved between Windows Session 0 and the operator's signed-in
/// session at the turn now starting (docket
/// option-to-run-the-background-engine-in-the-user-s; the user, 2026-10-16: a
/// system message both ways, like the restart notice). A plain system notice,
/// which the actor claims into that turn; its uid.
#[logged]
pub async fn session_moved(engine: &Arc<Engine>, org_id: i64, agent_id: i64, signed_in: bool) -> Result<String> {
    let client = engine.db.get().await?;
    let name: String = client.query_one("SELECT name FROM ot.agents WHERE id = $1", &[&agent_id]).await?.get(0);
    drop(client);
    let mut out = Outgoing::new(From::System, &name, if signed_in { SESSION_UPGRADE } else { SESSION_DOWNGRADE });
    out.kind = "system".into();
    out.notice = true;
    Ok(mail::send(engine, org_id, out).await?.uid)
}

pub const SESSION_UPGRADE: &str = "[ORGTREE SESSION NOTICE]\nYou now run in the user's signed-in Windows session, with access to their desktop and apps. The change took effect at this turn. orgtree_session tells you where you run at any time.";
pub const SESSION_DOWNGRADE: &str = "[ORGTREE SESSION NOTICE]\nYou now run in Windows Session 0: desktop access is lost, because the user signed out or Orgtree's sign-in helper stopped. You cannot see or use their desktop and apps until they sign in again. The change took effect at this turn. orgtree_session tells you where you run at any time.";

/// A turn whose CLI ran in the operator's signed-in session stopped when that
/// session ended: the agent is woken to continue at once, in a turn placed by
/// the turn-start rule (Session 0, or another of the user's sessions that
/// still has a helper), where a session notice joins it when it moved.
#[logged]
pub async fn session_ended(engine: &Arc<Engine>, org_id: i64, agent_id: i64) -> Result<()> {
    let text = "The user's Windows session ended while you were working, so your turn stopped. Continue where you left off.";
    mail::system_event(engine, org_id, agent_id, text, false, None).await
}

/// The agent ended its turn itself with orgtree_interrupt and asked for a new
/// one (`restart`; the user, 2026-10-16 12:05Z): this wakes that turn at once.
#[logged]
pub async fn restart_asked(engine: &Arc<Engine>, org_id: i64, agent_id: i64, superior: Option<&str>) -> Result<()> {
    let text = superior.map(|by|format!("@{by} requested a restart with orgtree_interrupt. Your previous turn ended and this new turn follows normal placement rules. Continue where you left off."))
        .unwrap_or_else(||"You ended your previous turn yourself with orgtree_interrupt and asked for a new one, so this turn started at once. Continue where you left off.".into());
    mail::system_event(engine, org_id, agent_id, &text, false, None).await
}

/// A freeze was released. By hand: the agent's thaw notice (lifecycle operation `unstick`). By its timer:
/// no notice, the wake mail says it (`limit_reset` is the org-wide
/// weekly-Fable halt's notice, as in 3.x).
#[logged]
pub async fn released(engine:&Arc<Engine>,org_id:i64,agent_id:i64,automatic:bool)->Result<()> {
    let mut ids=Vec::new();
    if !automatic {
        let mut c=engine.db.get().await?;
        let tx=c.transaction().await?;
        ids=super::lifecycle::record(&tx,org_id,"unstick","@system",Some(agent_id),&json!({})).await?;
        tx.commit().await?;
    }
    crate::runtime::watchdogs::events::emit(engine,crate::runtime::watchdogs::events::event("agent.unfrozen",crate::runtime::watchdogs::events::Scope::Agent(org_id,agent_id),json!({"agent_id":agent_id})));
    crate::changes::notify_id(engine,org_id,ids.iter().copied().map(crate::changes::Change::Mailbox).collect());
    crate::runtime::notify_running_many(engine, ids);
    Ok(())
}

/// Outside mail nobody can read now: no live holder, or (`waiting_for`) only holders and top-level agents that are halted or frozen.
#[logged]
pub async fn external_unroutable(engine:&Arc<Engine>,org_id:i64,org:&str,peer:&str,body:&str,waiting_for:&[String])->Result<()> {
    let text=if waiting_for.is_empty() {
        format!("Mail from {peer} is in {org}'s org mailbox, but no live agent holds it.")
    } else {
        format!("Mail from {peer} is in {org}'s org mailbox, but no agent who could take it can run now (halted or frozen); it waits for {}.",waiting_for.join(", "))
    };
    let mut c = engine.db.get().await?;
    let tx = c.transaction().await?;
    let settings: Value = tx.query_one("SELECT settings FROM ot.orgs WHERE id=$1 FOR UPDATE", &[&org_id]).await?.get(0);
    if !super::orginbox::enabled(&settings) { return Ok(()); }
    let ev=crate::events::typed("runtime.external_unroutable","@system",json!({"kind":"org","org":org}),json!({"peer":peer,"excerpt":crate::util::gist(body,300)}));
    tx.execute("INSERT INTO ot.mail(uid,org_id,sender,recipient_kind,recipient_name,kind,body,ev,state) VALUES($1,$2,'@system','user','@user','message',$3,$4,'pending')",
        &[&crate::util::uid("m"),&org_id,&text,&ev]).await?;
    tx.commit().await?;
    crate::changes::notify_id(engine,org_id,vec![crate::changes::Change::UserMail]);
    Ok(())
}

#[logged]
pub async fn compacted(engine:&Arc<Engine>,org_id:i64,agent_id:i64,automatic:bool)->Result<()> {
    let mut c=engine.db.get().await?;
    let tx=c.transaction().await?;
    let session:Option<String>=tx.query_one("SELECT session_id FROM ot.agents WHERE id=$1", &[&agent_id]).await?.get(0);
    let ids=super::lifecycle::record(&tx,org_id,"compacted","@system",Some(agent_id),&json!({"session":session.unwrap_or_default(),"auto":automatic})).await?;
    tx.commit().await?;
    drop(c);
    crate::changes::notify_id(engine,org_id,ids.iter().copied().map(crate::changes::Change::Mailbox).collect());
    crate::runtime::notify_running_many(engine, ids);
    Ok(())
}

/// Passive runtime notice sent once when an Antigravity ACP launch falls back
/// to `stream-json`. Never wakes the recipient.
#[logged]
pub async fn agy_acp_fallback(engine: &Arc<Engine>, org_id: i64, agent_id: i64, reason: &str) -> Result<()> {
    let c = engine.db.get().await?;
    let r = c.query_one(
        "SELECT a.name, a.generation, p.name, o.slug FROM ot.agents a JOIN ot.orgs o ON o.id=a.org_id LEFT JOIN ot.agents p ON p.id=ot.live_superior_of(a.id) WHERE a.id=$1 AND a.org_id=$2",
        &[&agent_id, &org_id],
    ).await?;
    drop(c);
    let name: String = r.get(0);
    let parent: Option<String> = r.get(2);
    let org: String = r.get(3);
    let target = parent.as_deref().unwrap_or("user");
    let body = format!("{name} fell back from Antigravity ACP to stream-json: {reason}");
    let mut out = Outgoing::new(From::System, target, &body);
    out.kind = "status".into();
    out.notice = true;
    out.ev = Some(crate::events::typed(
        "runtime.agy_acp_fallback",
        "@system",
        crate::events::node_ref(&org, &name, r.get::<_, i32>(1) as i64),
        json!({ "node": name, "reason": reason }),
    ));
    mail::send(engine, org_id, out).await?;
    Ok(())
}

/// Passive runtime notice sent at most once per process when `agy acp` emits
/// content/tool updates while no Orgtree turn is running.
#[logged]
pub async fn agy_acp_unsolicited(engine: &Arc<Engine>, org_id: i64, agent_id: i64, kind: &str) -> Result<()> {
    let c = engine.db.get().await?;
    let r = c.query_one(
        "SELECT a.name, a.generation, p.name, o.slug FROM ot.agents a JOIN ot.orgs o ON o.id=a.org_id LEFT JOIN ot.agents p ON p.id=ot.live_superior_of(a.id) WHERE a.id=$1 AND a.org_id=$2",
        &[&agent_id, &org_id],
    ).await?;
    drop(c);
    let name: String = r.get(0);
    let parent: Option<String> = r.get(2);
    let org: String = r.get(3);
    let target = parent.as_deref().unwrap_or("user");
    let body = format!("{name}'s Antigravity ACP process sent unsolicited {kind} updates while no turn was running.");
    let mut out = Outgoing::new(From::System, target, &body);
    out.kind = "status".into();
    out.notice = true;
    out.ev = Some(crate::events::typed(
        "runtime.agy_acp_unsolicited",
        "@system",
        crate::events::node_ref(&org, &name, r.get::<_, i32>(1) as i64),
        json!({ "node": name, "kind": kind }),
    ));
    mail::send(engine, org_id, out).await?;
    Ok(())
}

/// One logical user send. Only committed deliveries consume an ancestor notice;
/// a new send starts fresh even when its body and recipients are identical.
#[derive(Default, Debug)]
pub(crate) struct ForwardedUserNotices(std::collections::HashSet<i64>);

impl ForwardedUserNotices {
    #[nolog]
    fn pending(&self, ancestors: impl IntoIterator<Item=i64>) -> Vec<i64> {
        let mut seen = std::collections::HashSet::new();
        ancestors.into_iter().filter(|id| !self.0.contains(id) && seen.insert(*id)).collect()
    }

    /// Call immediately after admission commits, before any fallible dispatch.
    #[nolog]
    pub(crate) fn committed(&mut self, ancestors: Vec<i64>) {
        self.0.extend(ancestors);
    }
}

/// Direct contact grants reply access and informs the superior chain atomically.
#[logged]
pub async fn deep_reach(engine:&Arc<Engine>,org_id:i64,agent_id:i64,text:&str,command:bool)->Result<()> {
    let mut c=engine.db.get().await?;
    let tx=c.transaction().await?;
    let changed=deep_reach_tx(&*tx,org_id,agent_id,text,command).await?;
    tx.commit().await?;
    drop(c);
    let notify_ids: Vec<i64> = changed
        .iter()
        .filter_map(|c| match c {
            crate::changes::Change::Mailbox(id) => Some(*id),
            _ => None,
        })
        .collect();
    crate::changes::notify_id(engine,org_id,changed);
    crate::runtime::notify_running_many(engine, notify_ids);
    Ok(())
}

/// Caller commits before publishing these changes; mail admission uses this same transaction.
#[logged]
pub(super) async fn deep_reach_tx(
    c:&impl tokio_postgres::GenericClient,org_id:i64,agent_id:i64,text:&str,command:bool,
)->Result<Vec<crate::changes::Change>> {
    Ok(deep_reach_batch_tx(c,org_id,agent_id,text,command,true,&ForwardedUserNotices::default()).await?.0)
}

/// Projects share agent forwarding, but retain their separate post-delivery
/// project audience grant. The caller records returned ancestors only on commit.
/// Project broadcast copies disable personal contact grants, never forwarding.
#[logged]
pub(super) async fn deep_reach_batch_tx(
    c:&impl tokio_postgres::GenericClient,org_id:i64,agent_id:i64,text:&str,command:bool,
    grant_contact:bool,notices:&ForwardedUserNotices,
)->Result<(Vec<crate::changes::Change>,Vec<i64>)> {
    use crate::changes::Change;
    // Same per-org serialization as explicit grants, compatible with FK key-share reads.
    c.query_one("SELECT id FROM ot.orgs WHERE id=$1 FOR NO KEY UPDATE", &[&org_id]).await?;
    let r=c.query_one("SELECT a.name,a.generation,o.slug,ot.superior_of(a.id),a.kind FROM ot.agents a JOIN ot.orgs o ON o.id=a.org_id WHERE a.id=$1 AND a.org_id=$2", &[&agent_id,&org_id]).await?;
    if r.get::<_,Option<i64>>(3).is_none() { return Ok((Vec::new(),Vec::new())); }
    let name:String=r.get(0);
    let org:String=r.get(2);
    let mut changed=Vec::new();
    let fresh=grant_contact && r.get::<_,String>(4)=="agent" && c.query_opt(USER_CONTACT_AUDIENCE_SQL, &[&org_id,&name]).await?.is_none();
    if fresh {
        let reason=if command {"user ran a command directly"} else {"user messaged directly"};
        c.execute("INSERT INTO ot.audiences(org_id,grantee,grantor,reason) VALUES($1,$2,'@user',$3)", &[&org_id,&name,&reason]).await?;
        c.execute("INSERT INTO ot.events(org_id,op,actor,subject_agent_id,detail) VALUES($1,'audience_grant','@user',$2,$3)", &[&org_id,&agent_id,&json!({"grantee":name,"grantor":"@user"})]).await?;
        super::audiences::grant_notice_tx(c,org_id,&org,agent_id,&name,r.get::<_,i32>(1) as i64,"@user","@user").await?;
        changed.extend([Change::Audiences,Change::Events,Change::Agent(agent_id),Change::Mailbox(agent_id)]);
        changed.push(Change::EngineEvent(crate::runtime::watchdogs::events::event("audience.granted",crate::runtime::watchdogs::events::Scope::NamedAgent(org_id,name.clone()),json!({"agent":name,"grantor":"@user"}))));
    }
    let rows=c.query("WITH RECURSIVE up(id,superior_id,depth) AS (SELECT id,ot.superior_of(id),0 FROM ot.agents WHERE id=$1 AND org_id=$2 UNION ALL SELECT a.id,a.superior_id,u.depth+1 FROM ot.agent_reporting a JOIN up u ON a.id=u.superior_id WHERE u.depth<1024 AND a.org_id=$2) SELECT DISTINCT a.id,a.name FROM up JOIN ot.agents a ON a.id=up.id WHERE depth>0 AND a.state='live' AND a.kind='agent'", &[&agent_id,&org_id]).await?;
    let forwarded=notices.pending(rows.iter().map(|r| r.get::<_,i64>(0)));
    for row in rows {
        let id:i64=row.get(0);
        if !forwarded.contains(&id) { continue; }
        let target:String=row.get(1);
        let ev=crate::events::typed("context.deep_reach","@user",crate::events::node_ref(&org,&name,r.get::<_,i32>(1) as i64),
            json!({"node":name,"gist":crate::util::gist(text,300),"kind":if command{"command"}else{"message"}}));
        c.execute("INSERT INTO ot.mail(uid,org_id,sender,recipient_kind,recipient_agent_id,recipient_name,kind,notice,body,ev,state) VALUES($1,$2,'@system','agent',$3,$4,'notice',true,$5,$6,'pending')", &[&crate::util::uid("m"),&org_id,&id,&target,&format!("The user contacted {name} directly."),&crate::util::pg_json(&ev).as_ref()]).await?;
        changed.push(Change::Mailbox(id));
    }
    Ok((changed,forwarded))
}

const USER_CONTACT_AUDIENCE_SQL: &str = "SELECT 1 FROM ot.effective_audiences WHERE org_id=$1 AND grantee=$2 AND grantor='@user' AND revoked_at IS NULL AND NOT paused LIMIT 1";

#[cfg(test)]
mod project_user_contact_tests {
    use super::*;
    use rusqlite::{Connection, OptionalExtension};

    fn fixture() -> Connection {
        let db=Connection::open_in_memory().unwrap();
        db.execute_batch("ATTACH DATABASE ':memory:' AS ot;
            CREATE TABLE ot.agents(id INTEGER PRIMARY KEY,org_id INTEGER,name TEXT,parent_id INTEGER,kind TEXT,state TEXT);
            CREATE TABLE ot.audiences(id INTEGER PRIMARY KEY,org_id INTEGER,grantee TEXT,grantor TEXT,granted_at TEXT,reason TEXT,revoked_at TEXT,paused BOOLEAN DEFAULT false);
            INSERT INTO ot.agents VALUES(1,1,'project',NULL,'project','live'),(2,1,'member',1,'agent','live'),
                (3,1,'nested',1,'project','live'),(4,1,'nested-member',3,'agent','live');
            INSERT INTO ot.audiences(id,org_id,grantee,grantor) VALUES(1,1,'project','@user');").unwrap();
        db.execute_batch(&include_str!("../../migrations/0030_project_audiences.sql").replace("::text", "")).unwrap();
        db
    }

    fn has_contact_access(db:&Connection, who:&str) -> bool {
        db.query_row(USER_CONTACT_AUDIENCE_SQL,(1,who),|r|r.get::<_,i32>(0)).optional().unwrap().is_some()
    }

    #[test]
    fn direct_mail_sees_inherited_user_access() {
        let db=fixture();
        assert!(has_contact_access(&db,"member"),"inherited access must suppress a new explicit contact grant");
        assert_eq!(db.query_row("SELECT count(*) FROM ot.audiences WHERE grantee='member'",[],|r|r.get::<_,i64>(0)).unwrap(),0);
    }

    #[test]
    fn direct_mail_can_grant_after_project_access_is_removed() {
        let db=fixture();
        db.execute("UPDATE ot.audiences SET revoked_at='now' WHERE grantee='project'",[]).unwrap();
        assert!(!has_contact_access(&db,"member"));
        db.execute("INSERT INTO ot.audiences(id,org_id,grantee,grantor) VALUES(2,1,'member','@user')",[]).unwrap();
        assert!(has_contact_access(&db,"member"));
    }

    #[test]
    fn manual_explicit_grant_remains_independent_of_project_access() {
        let db=fixture();
        db.execute("INSERT INTO ot.audiences(id,org_id,grantee,grantor) VALUES(2,1,'member','@user')",[]).unwrap();
        db.execute("UPDATE ot.audiences SET paused=true WHERE grantee='project'",[]).unwrap();
        assert!(has_contact_access(&db,"member"));
        assert!(!has_contact_access(&db,"nested-member"));
    }

    #[test]
    fn contact_gate_is_shared_by_agent_and_project_admission() {
        let source=include_str!("mail.rs");
        assert_eq!(source.matches("out.grant_reply_audience,notices").count(),2,
            "broadcast copies must retain ancestor notices while disabling only the grant");
    }

    #[test]
    fn user_tools_and_runtime_guidance_use_effective_audience() {
        for (name,source) in [
            ("mail",include_str!("mail.rs")),("ask",include_str!("asks.rs")),
            ("present",include_str!("docs.rs")),("envelope",include_str!("../runtime/envelope.rs"))] {
            assert!(source.contains("ot.effective_audiences"),"{name} must accept inherited access");
        }
    }
}

#[cfg(test)]
mod forwarding_tests {
    use super::*;

    #[test]
    fn three_recipients_share_one_notice_per_ancestor() {
        let mut notices=ForwardedUserNotices::default();
        let mut emitted=Vec::<i64>::new();
        for chain in [[10,1],[11,1],[12,1]] {
            let pending=notices.pending(chain);
            emitted.extend(pending.iter().copied());
            notices.committed(pending);
        }
        assert_eq!(emitted,vec![10,1,11,12]);
    }

    #[test]
    fn project_and_member_copies_share_ancestor_notices() {
        let mut notices=ForwardedUserNotices::default();
        notices.committed(notices.pending([7,1]));
        assert_eq!(notices.pending([7,1]),Vec::<i64>::new());
        assert_eq!(notices.pending([8,7,1]),vec![8]);
    }

    #[test]
    fn failed_admission_does_not_consume_a_notice() {
        let mut notices=ForwardedUserNotices::default();
        let rolled_back=notices.pending([7,1]);
        assert_eq!(notices.pending([7,1]),rolled_back);
        let successful=notices.pending([8,1]);
        notices.committed(successful);
        assert_eq!(notices.pending([7,1]),vec![7]);
    }

    #[test]
    fn each_independent_send_starts_fresh() {
        let mut first=ForwardedUserNotices::default();
        first.committed(first.pending([7,1]));
        assert_eq!(ForwardedUserNotices::default().pending([7,1]),vec![7,1]);
    }

    #[test]
    fn duplicate_ancestry_within_one_admission_is_collapsed() {
        assert_eq!(ForwardedUserNotices::default().pending([1,7,1,7]),vec![1,7]);
    }

    #[test]
    fn top_level_has_no_ancestor_notice() {
        assert!(ForwardedUserNotices::default().pending([]).is_empty());
    }
}

/// The Windows session this engine process runs in (0 for the boot task's
/// Session 0). A rig run's forced Session 0 answer applies here too, so its
/// stand-in engines report the session they stand for.
#[nolog]
pub(crate) fn engine_session(engine: &Engine) -> Option<u32> {
    if crate::runtime::codex::session0() { return Some(0); }
    engine.credentials.state.load().process_session
}

/// What the restart notice says about administrator rights (decision 94,
/// invariant 7): the setting, and the rights the engine and its sign-in
/// helper were measured with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Rights {
    /// "Run as admin" (HKLM `RunAsAdministrator`)
    pub setting: bool,
    /// the engine's own token (`host::elevated`)
    pub engine: bool,
    pub helper: HelperRights,
}

/// The sign-in helper when the restart notice is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HelperRights {
    /// a helper hosts, with the rights it measured at its registration
    Hosting(bool),
    /// none hosts, and the last one refused (`412 [rights]`) measured these
    Refused(bool),
    /// the user is signed out, so no helper runs
    SignedOut,
    /// signed in (or not read yet), and no helper hosted within the startup grace
    Missing,
}

/// The restart notice's line about administrator rights: the setting, then
/// what was measured, never the setting alone (the user 2026-10-22 11:22Z).
/// "Elevated" is `token_rights`' reading, which counts Windows' own (Task
/// Manager's "Elevated" column).
#[nolog]
pub(crate) fn admin_line(r: &Rights) -> String {
    let is = |on: bool| if on { "is elevated" } else { "is not elevated" };
    let engine = format!("the engine in Session 0 {}", is(r.engine));
    let measured = match r.helper {
        HelperRights::Hosting(helper) if helper == r.engine => if r.engine {
            "the engine in Session 0 and the sign-in helper are both elevated".to_string()
        } else {
            "neither the engine in Session 0 nor the sign-in helper is elevated".to_string()
        },
        HelperRights::Hosting(helper) => format!("{engine}, but the sign-in helper {}", is(helper)),
        HelperRights::Refused(helper) => format!("{engine}; a sign-in helper that {} was refused, so none hosts", is(helper)),
        HelperRights::SignedOut => format!("{engine}; no sign-in helper runs while the user is signed out"),
        HelperRights::Missing => format!("{engine}; no sign-in helper had connected {} s after the engine started",
            crate::runtime::session_host::SETTLE_MS / 1000),
    };
    let setting = if r.setting { "on" } else { "off" };
    let mismatch = if r.engine != r.setting { " The engine's rights do not match the setting." } else { "" };
    format!("Administrator rights (Run as admin: {setting}), measured: {measured}.{mismatch}")
}

/// The rights for `admin_line`, measured now: said by an engine in Session 0
/// on Windows only, where it hosts agents through its sign-in helper.
#[nolog]
fn engine_rights(engine: &Engine) -> Option<Rights> {
    (cfg!(windows) && engine_session(engine) == Some(0)).then(|| {
        let bridge = &engine.credential_bridge;
        let helper = if let Some(helper) = bridge.hosting_rights() {
            HelperRights::Hosting(helper)
        } else if bridge.user_signed_in() == Some(false) {
            HelperRights::SignedOut
        } else if let Some(helper) = bridge.refused_rights() {
            HelperRights::Refused(helper)
        } else {
            HelperRights::Missing
        };
        Rights { setting: crate::host::run_as_administrator(), engine: crate::host::elevated(), helper }
    })
}

/// The restart notice's rights line for this engine now (None: it says
/// nothing about rights).
#[nolog]
pub(crate) fn rights_line(engine: &Engine) -> Option<String> {
    engine_rights(engine).map(|r| admin_line(&r))
}

/// Until the restart notice can say what the sign-in helper measured: a
/// helper hosts, the user is signed out, or the 60 s after the engine's start
/// have passed. That is the wait a turn start makes for an agent without a
/// Session 0 choice (`session_host::turn_waits_for_helper`). At once where the
/// notice says nothing about rights. False: the engine is shutting down.
#[nolog]
pub(crate) async fn wait_for_rights(engine: &Arc<Engine>) -> bool {
    use crate::runtime::session_host::{turn_waits_for_helper, Settle};
    if !(cfg!(windows) && engine_session(engine) == Some(0)) {
        return true;
    }
    let bridge = &engine.credential_bridge;
    let start_ms = engine.boot.started_at.timestamp_millis();
    loop {
        let reading = Settle {
            skip: false,
            standalone: engine.cfg.standalone,
            hosting: !bridge.placement_hosting().is_empty(),
            signed_in: bridge.user_signed_in(),
            now_ms: chrono::Utc::now().timestamp_millis(),
            start_ms,
            last_hosting_ms: bridge.last_hosting_ms(),
        };
        if !turn_waits_for_helper(&reading) {
            return true;
        }
        tokio::select! {
            _ = engine.shutdown.cancelled() => return false,
            _ = tokio::time::sleep(std::time::Duration::from_millis(250)) => {}
        }
    }
}

// Extracted unchanged rendering; the regression below requires engine session
// provenance before any agent turn/hosting decision is available.
#[nolog]
fn restart_body(version: &str, commit: &str, pid: u32, started: &str, session: Option<u32>, note: Option<&str>) -> String {
    let where_ = match session {
        Some(0) => "Session 0".into(),
        Some(id) => format!("Windows session {id}"),
        None => "unknown or not applicable".into(),
    };
    format!("[ORGTREE RESTART NOTICE]\nOrgtree {version} restarted. Commit: {commit}. PID: {pid}. Started at: {started}.\nEngine session at start: {where_}.\n{}This is an informational notice; it does not start a turn.", note.map(|n| format!("{n}\n")).unwrap_or_default())
}

#[cfg(test)]
mod restart_session_tests {
    use super::*;
    /// The measured rights of the engine and of its sign-in helper, and the
    /// setting, never the setting alone (the user 2026-10-22 11:22Z): alpha.33
    /// said "off ... alike" while Task Manager showed its engine elevated.
    #[test]
    fn the_restart_notice_reports_the_measured_rights_of_the_engine_and_its_helper() {
        let off = |engine, helper| admin_line(&Rights { setting: false, engine, helper });
        let on = |engine, helper| admin_line(&Rights { setting: true, engine, helper });
        assert_eq!(off(false, HelperRights::Hosting(false)),
            "Administrator rights (Run as admin: off), measured: neither the engine in Session 0 nor the sign-in helper is elevated.");
        assert_eq!(on(true, HelperRights::Hosting(true)),
            "Administrator rights (Run as admin: on), measured: the engine in Session 0 and the sign-in helper are both elevated.");
        assert_eq!(off(false, HelperRights::SignedOut),
            "Administrator rights (Run as admin: off), measured: the engine in Session 0 is not elevated; no sign-in helper runs while the user is signed out.");
        assert_eq!(on(true, HelperRights::Missing),
            "Administrator rights (Run as admin: on), measured: the engine in Session 0 is elevated; no sign-in helper had connected 60 s after the engine started.");
        assert_eq!(off(false, HelperRights::Refused(true)),
            "Administrator rights (Run as admin: off), measured: the engine in Session 0 is not elevated; a sign-in helper that is elevated was refused, so none hosts.");
        assert_eq!(on(true, HelperRights::Hosting(false)),
            "Administrator rights (Run as admin: on), measured: the engine in Session 0 is elevated, but the sign-in helper is not elevated.");
        // alpha.33 as Windows measures it: the setting off, its engine elevated
        assert_eq!(off(true, HelperRights::Refused(false)),
            "Administrator rights (Run as admin: off), measured: the engine in Session 0 is elevated; a sign-in helper that is not elevated was refused, so none hosts. \
             The engine's rights do not match the setting.");
    }
    #[test]
    fn engine_zero_is_reported_even_when_agents_can_be_hosted() {
        assert!(restart_body("4.4", "test", 42, "now", Some(0), None).contains("Engine session at start: Session 0."));
    }
    #[test]
    fn nonzero_engine_session_keeps_its_actual_id() {
        assert!(restart_body("4.4", "test", 42, "now", Some(7), None).contains("Engine session at start: Windows session 7."));
    }
    #[test]
    fn unknown_engine_session_is_not_claimed_signed_in() {
        let body=restart_body("4.4", "test", 42, "now", None, None);
        assert!(body.contains("Engine session at start: unknown or not applicable."));
        assert!(!body.contains("signed-in session"));
    }
    #[test]
    fn restart_identity_and_passive_delivery_are_preserved() {
        let body=restart_body("4.4", "abc123", 42, "UTC-time", Some(0), None);
        assert!(body.contains("Commit: abc123. PID: 42. Started at: UTC-time."));
        assert!(body.contains("informational notice; it does not start a turn"));
    }
    #[test]
    fn the_rights_line_comes_before_the_informational_line() {
        let note = admin_line(&Rights { setting: true, engine: true, helper: HelperRights::Hosting(true) });
        let body = restart_body("4.4", "abc123", 42, "now", Some(0), Some(&note));
        let lines: Vec<&str> = body.lines().collect();
        assert_eq!(lines.len(), 5, "{body}");
        assert_eq!(lines[2], "Engine session at start: Session 0.");
        assert_eq!(lines[3], note);
        assert!(lines[4].starts_with("This is an informational notice"));
        assert_eq!(restart_body("4.4", "abc123", 42, "now", Some(0), None).lines().count(), 4, "no note, no line");
    }
}
