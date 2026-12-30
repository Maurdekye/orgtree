//! The agent runtime: one task (actor) per agent that is doing something.
//! It owns that agent's live state and its provider CLI, takes turns from the
//! scheduler, and publishes its runtime overlay to the org feed. Everything
//! reaches it through its channel; nothing outside reads its state except
//! through the snapshot it publishes.

pub mod actor;
pub mod acp;
pub mod acp_scope;
pub mod agy;
pub mod agy_acp;
pub mod agy_thinking;
pub(crate) mod attached_image;
pub(crate) mod attached_sound;
pub(crate) mod shared_files;
pub mod claude;
pub mod claude_thinking;
pub mod codex;
pub mod codex_thinking;
pub mod context_reset;
pub mod context_inspect;
pub mod elicitation;
pub mod native_questions;
pub mod convo;
pub mod envelope;
pub mod event_text;
pub mod freeze;
pub mod global_instructions;
pub mod history;
pub mod helper_transcript;
pub mod live_helpers;
pub mod identity;
pub mod incomplete_response;
pub mod interrupt;
pub mod keepalive;
pub mod live_usage;
pub mod manual_mail;
pub mod muse;
pub mod muse_thinking;
pub mod next_turn;
pub mod opencode;
pub mod opencode_check;
pub mod opencode_launches;
pub mod opencode_mail;
#[cfg(test)]
mod opencode_thinking_tests;
pub mod prompt;
pub mod prompt_sections;
pub mod rate_limit;
#[cfg(test)]
mod agy_read_tests;
#[cfg(test)]
mod mail_overflow_tests;
#[cfg(test)]
mod message_log_tests;
pub mod recovery;
pub mod reminders;
pub mod sched;
pub mod session_host;
pub mod session_watch;
pub mod state_history;
pub mod startup;
pub mod tasks;
pub mod tool_policy;
pub mod toolwriting;
pub mod shell_output;
pub mod token_counts;
pub mod usage_reset;
pub mod watchdogs;

use std::collections::HashMap;
use std::sync::Arc;

use arc_swap::ArcSwap;
use serde_json::{json, Value};
use tokio::sync::{mpsc, oneshot};

use crate::engine::Engine;

/// Who is calling an agent tool (implicit in the process the call came from).
#[derive(Clone, Debug)]
pub struct Caller {
    pub org_id: i64,
    pub org_slug: String,
    pub agent_id: i64,
    pub name: String,
}

pub enum AgentMsg {
    /// waking mail (or anything else that may need a turn)
    Wake,
    /// passive notice committed: nudge an already-running turn (respecting DND)
    /// without starting a turn or touching an idle actor
    Notice,
    /// an automatic wake (checkup, docket reminder): start a turn only if the
    /// agent is idle; replies whether it asked for one
    WakeIdle(oneshot::Sender<bool>),
    /// the working cache keeper: keep this reported-working Claude agent's
    /// prompt cache warm with a disposable read, if it is due
    CacheKeepalive,
    /// the scheduler granted this agent a turn slot
    Slot(sched::Slot),
    /// a language model server is loading the turn's model before its CLI starts
    /// (Some: what the desk shows; langserver::warm_plan)
    Loading(Option<String>),
    /// the language model server could not load the turn's model: the turn fails
    /// with the server's own words instead of hanging
    WarmFailed(sched::Slot, String),
    Interrupt(oneshot::Sender<Value>),
    /// orgtree_session: where the agent's CLI runs now and where its next
    /// turn's will; `pref` is the preference it just saved, `use_id` the
    /// session it picked for its next turn (0: Session 0)
    Session { pref: Option<crate::runtime::session_host::Pref>, use_id: Option<u32>, reply: oneshot::Sender<Value> },
    /// orgtree_interrupt on itself: end the running turn; `restart` wakes one
    /// new turn at once when it has ended
    InterruptFromAgent { caller: Caller, restart: bool, queued: bool, reply: oneshot::Sender<Value> },
    /// AGY's private, process-bound held invocation callback.
    InterruptBoundary { process: uuid::Uuid, reply: oneshot::Sender<Value> },
    Halt(oneshot::Sender<Value>),
    Unhalt(oneshot::Sender<Value>),
    /// a durable state fact changed outside the actor (a status report, a
    /// freeze set or released): re-derive the effective state at this
    /// instant and record the change in the agent's history; optional raw
    /// status (`working`/`done`/`blocked`/`idle`) is recorded on the running turn
    StateNote(chrono::DateTime<chrono::Utc>, Option<String>),
    /// a slash command typed on the desk (`/compact`, ...), sent to the CLI as is
    Command(String, oneshot::Sender<Value>),
    /// Native compact requested by an agent, with authority rechecked at admission.
    CompactFromAgent { caller: Caller, reply: oneshot::Sender<Value> },
    /// effort saved (the level the agent resolved to before the save): a
    /// running Claude turn is sent the level it resolves to now
    Effort(String, oneshot::Sender<Value>),
    /// start/stop the parked CLI process
    Process { action: String, reply: oneshot::Sender<Value> },
    /// scope/model/account/charter changed: the next turn needs a fresh process
    Reconfigured,
    /// the default Antigravity sign-in moved to another account, checked at
    /// this credential stamp: an Antigravity process launched on the default
    /// sign-in under an older stamp is replaced like a reconfiguration
    AgyLoginChanged(crate::providers::agy_auth::Stamp),
    /// a switch or account was queued because a turn is on record: an idle
    /// agent applies it now (decision 62)
    ApplyQueued,
    /// a line from the Claude CLI
    Claude(uuid::Uuid, Value),
    /// a JSON-RPC notification/response from the Codex app-server
    Codex(uuid::Uuid, Value),
    /// a stream-json event from the Antigravity CLI
    Agy(uuid::Uuid, Value),
    /// a typed session event from the Antigravity ACP driver (`agy acp`)
    AgyAcp(uuid::Uuid, agy_acp::SessionEvent),
    /// an MSP notification from the Muse Code host
    Muse(uuid::Uuid, Value),
    /// An attributed ACP session update or prompt completion.
    Acp(uuid::Uuid, Value),
    /// the PostToolUse hook: return waiting mail as additional context
    Hook { process: uuid::Uuid, input: Value, reply: oneshot::Sender<Value> },
    /// Private owned-plugin channel. Identity-only request; no text in Debug.
    OpenCodeMail { owner: uuid::Uuid, input: opencode_mail::Request, reply: oneshot::Sender<Value> },
    ProcExited { process: uuid::Uuid, reason: String },
    /// the live tail and runtime for a chat read
    Live(oneshot::Sender<actor::LiveView>),
    /// Self-only read; never schedules a turn or applies pending configuration.
    NextTurn(oneshot::Sender<anyhow::Result<Value>>),
    /// orgtree_context_inspect: the attributed starting context of the next
    /// launch. A read: never schedules a turn or applies pending configuration.
    Context { last_sent: bool, reply: oneshot::Sender<anyhow::Result<Value>> },
    /// retire/delete/shutdown: end everything and stop
    Stop(oneshot::Sender<()>),
    /// the machine-wide idle-process cap wants this agent's parked CLI closed
    CloseIdle,
    /// an `orgtree_*` tool's card (mail, file, document, docket item) for
    /// the chip of this tool_use id
    ToolCard(String, Value),
    /// warming: start the CLI ahead of the next turn (quietly; replies
    /// whether a CLI is running afterwards)
    Warm(oneshot::Sender<bool>),
    /// a CLI launched off the loop (`Actor::launch_idle`) is ready or failed:
    /// its result waits in the launch's own channel, under this sequence
    Launched(u64),
    /// a sign-in helper started hosting: an idle CLI parked in Session 0
    /// moves there (`rehost_all`); replies whether it moved. The place it
    /// holds among the moves allowed at once is freed when the move is done.
    Rehost(oneshot::Sender<bool>, tokio::sync::OwnedSemaphorePermit),
}

// Like prompt::Mail, the mailbox is opaque to Debug fallback in #[logged].
// Nested provider/tool JSON must never bypass the JSON credential redactor.
impl std::fmt::Debug for AgentMsg {
    #[nolog]
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let kind = match self {
            Self::Wake => "Wake",
            Self::Notice => "Notice",
            Self::WakeIdle(..) => "WakeIdle",
            Self::CacheKeepalive => "CacheKeepalive",
            Self::Slot(..) => "Slot",
            Self::Loading(..) => "Loading",
            Self::WarmFailed(..) => "WarmFailed",
            Self::Interrupt(..) => "Interrupt",
            Self::Session { .. } => "Session",
            Self::InterruptFromAgent { .. } => "InterruptFromAgent",
            Self::InterruptBoundary { .. } => "InterruptBoundary",
            Self::Halt(..) => "Halt",
            Self::Unhalt(..) => "Unhalt",
            Self::StateNote(..) => "StateNote",
            Self::Command(..) => "Command",
            Self::CompactFromAgent { .. } => "CompactFromAgent",
            Self::Effort(..) => "Effort",
            Self::Process { .. } => "Process",
            Self::Reconfigured => "Reconfigured",
            Self::AgyLoginChanged(..) => "AgyLoginChanged",
            Self::ApplyQueued => "ApplyQueued",
            Self::Claude(..) => "Claude",
            Self::Codex(..) => "Codex",
            Self::Agy(..) => "Agy",
            Self::AgyAcp(..) => "AgyAcp",
            Self::Muse(..) => "Muse",
            Self::Acp(..) => "Acp",
            Self::Hook { .. } => "Hook",
            Self::OpenCodeMail { .. } => "OpenCodeMail",
            Self::ProcExited { .. } => "ProcExited",
            Self::Live(..) => "Live",
            Self::NextTurn(..) => "NextTurn",
            Self::Context { .. } => "Context",
            Self::Stop(..) => "Stop",
            Self::CloseIdle => "CloseIdle",
            Self::ToolCard(..) => "ToolCard",
            Self::Warm(..) => "Warm",
            Self::Launched(..) => "Launched",
            Self::Rehost(..) => "Rehost",
        };
        f.debug_tuple(kind).finish_non_exhaustive()
    }
}

/// A message to an agent's actor and the request that sent it (the actor
/// handles it as a new request caused by that one).
pub struct Envelope {
    pub msg: AgentMsg,
    pub cause: Option<String>,
}

pub type AgentTx = mpsc::UnboundedSender<Envelope>;

/// The default Antigravity sign-in moved to a different account. A running
/// agy keeps the login it started with and saves its refreshed token over the
/// shared credential, which put the old account back 6.5 minutes after the
/// user signed in as another (measured 2026-10-27). Every agent replaces an
/// Antigravity process launched on the default sign-in before `stamp`: an
/// idle one now, a busy one after its turn (user 2026-10-27 mb2fa30fd31fd,
/// "Yes, restart them"). The next turn starts on the new login.
#[nolog] // runs under the sign-in check; names no account
pub fn agy_login_changed(engine: &Engine, stamp: crate::providers::agy_auth::Stamp) {
    let agents = engine.agents.map.pin();
    let told = agents.values().filter(|h| h.send(AgentMsg::AgyLoginChanged(stamp))).count();
    tracing::info!(agents = told, "Antigravity sign-in moved to another account: replacing processes on the old login");
}

/// A stream can close before the OS reports the exit. Bound the wait and
/// distinguish that uncertainty from an actual process exit code.
#[logged]
pub async fn exit_status(child: &mut Option<tokio::process::Child>, pid: u32,
                         process: uuid::Uuid, reason: &str) -> String {
    let status = match child.as_mut() {
        Some(child) => wait_exit(child, pid, process, reason, std::time::Duration::from_secs(1)).await,
        None => "exit status unavailable (process already reaped)".to_string(),
    };
    status
}

#[logged]
pub async fn wait_exit(child: &mut tokio::process::Child, pid: u32,
                       process: uuid::Uuid, reason: &str, timeout: std::time::Duration) -> String {
    let status = match tokio::time::timeout(timeout, child.wait()).await {
        Ok(Ok(status)) => format!("{status}"),
        Ok(Err(error)) => format!("exit status unavailable: {error}"),
        Err(_) => "exit status unavailable: process has not exited".to_string(),
    };
    tracing::info!(pid, %process, reason, %status, "CLI exit observation");
    status
}

/// End a Codex process without cutting it off mid-call: the CALLER HAS
/// ALREADY CLOSED ITS STDIN, it gets `grace` to exit by itself, and only then
/// are its job and the process terminated. Forcing codex.exe down while it
/// has an RPC call in flight to lsass crashes lsass with RPCRT4
/// 10.0.26100.9444 and reboots Windows (docket
/// urgent-orgtree-s-hard-killing-of-codex-processes). Either outcome is
/// written to the durable kill record (`crate::codex_kills`); `who` names
/// the agent or subsystem, `reason` why it is being ended.
#[logged]
pub async fn stop_gracefully(child: &mut tokio::process::Child, job: Option<&crate::winproc::ChildJob>, who: &str,
                             reason: &str, grace: std::time::Duration) -> String {
    let pid = child.id().unwrap_or(0);
    let started = std::time::Instant::now();
    if let Ok(Ok(status)) = tokio::time::timeout(grace, child.wait()).await {
        crate::codex_kills::graceful(pid, who, reason, started.elapsed().as_millis() as u64);
        return format!("{status}");
    }
    crate::codex_kills::force(pid, job.is_some(), who, reason, true, started.elapsed().as_millis() as u64);
    if let Some(j) = job {
        j.terminate();
    }
    let _ = child.start_kill();
    match tokio::time::timeout(std::time::Duration::from_secs(1), child.wait()).await {
        Ok(Ok(status)) => format!("{status}"),
        Ok(Err(error)) => format!("exit status unavailable: {error}"),
        Err(_) => "exit status unavailable: process has not exited".to_string(),
    }
}

pub trait Post {
    fn post(&self, msg: AgentMsg) -> bool;
}

impl Post for AgentTx {
    fn post(&self, msg: AgentMsg) -> bool {
        // the CLI's stream lines run under their turn's request
        let cause = if matches!(msg, AgentMsg::Claude(_, _) | AgentMsg::Codex(_, _) | AgentMsg::Agy(_, _) | AgentMsg::AgyAcp(_, _) | AgentMsg::Muse(_, _) | AgentMsg::Acp(_, _)) { None } else { crate::trace::current_rq() };
        self.send(Envelope { msg, cause }).is_ok()
    }
}

pub struct AgentHandle {
    pub id: i64,
    pub org_id: i64,
    pub tx: AgentTx,
    /// the overlay values the actor last published (read lock-free)
    pub view: ArcSwap<Value>,
    /// Bounded helper details, read on demand; never copied into the org feed.
    pub helpers: ArcSwap<Value>,
}

#[logged]
impl AgentHandle {
    pub fn send(&self, msg: AgentMsg) -> bool {
        self.tx.post(msg)
    }
}

#[derive(Default)]
pub struct AgentRegistry {
    pub map: papaya::HashMap<i64, Arc<AgentHandle>>,
}

#[logged]
impl AgentRegistry {
    pub fn get(&self, id: i64) -> Option<Arc<AgentHandle>> {
        self.map.pin().get(&id).cloned()
    }
    pub fn count(&self) -> usize {
        self.map.pin().len()
    }
    pub fn remove_if(&self, id: i64, handle: &Arc<AgentHandle>) -> bool {
        let map = self.map.pin();
        if map.get(&id).map(|h| Arc::ptr_eq(h, handle)).unwrap_or(false) {
            map.remove(&id);
            return true;
        }
        false
    }
    /// An actor ended: take its handle out and, if it was in a turn, tell `agents.active` listeners (the count must drop).
    pub fn retire(&self, engine: &Engine, id: i64, handle: &Arc<AgentHandle>) {
        if self.remove_if(id, handle) && handle.view.load()["busy"] == true {
            crate::runtime::watchdogs::events::emit(engine, crate::runtime::watchdogs::events::event("agents.active", crate::runtime::watchdogs::events::Scope::Org(handle.org_id), serde_json::json!({})));
        }
    }
}

/// The agent's actor, started on demand.
#[logged]
pub fn actor(engine: &Arc<Engine>, org_id: i64, agent_id: i64) -> Arc<AgentHandle> {
    if let Some(h) = engine.agents.get(agent_id) {
        if !h.tx.is_closed() {
            return h;
        }
    }
    let (tx, rx) = mpsc::unbounded_channel();
    let handle = Arc::new(AgentHandle { id: agent_id, org_id, tx, view: ArcSwap::from_pointee(Value::Null), helpers: ArcSwap::from_pointee(json!({"count":0,"items":[],"truncated":false})) });
    let map = engine.agents.map.pin();
    // another caller may have raced us: keep whichever is in the map
    let winner = map
        .compute(agent_id, |existing| match existing {
            Some((_, h)) if !h.tx.is_closed() => papaya::Operation::Abort(h.clone()),
            _ => papaya::Operation::Insert(handle.clone()),
        });
    match winner {
        papaya::Compute::Aborted(h) => h,
        _ => {
            actor::spawn(engine.clone(), handle.clone(), rx);
            handle
        }
    }
}

/// Wake an agent: start its actor if needed and tell it mail is waiting.
#[logged]
pub fn wake(engine: &Arc<Engine>, org_id: i64, agent_id: i64) {
    actor(engine, org_id, agent_id).send(AgentMsg::Wake);
}

/// Nudge an already-loaded actor so a running turn picks up newly committed
/// passive notices promptly (respecting DND), without spawning an actor or
/// starting a turn when idle (USER 2026-12-15 m6f3c687247a9).
#[logged]
pub fn notify_running(engine: &Engine, agent_id: i64) {
    if let Some(h) = engine.agents.get(agent_id) {
        h.send(AgentMsg::Notice);
    }
}

/// Deduplicated `notify_running` for a set of passive-notice recipients.
#[logged]
pub fn notify_running_many(engine: &Engine, ids: impl IntoIterator<Item = i64>) {
    let mut seen = std::collections::HashSet::new();
    for id in ids {
        if seen.insert(id) {
            notify_running(engine, id);
        }
    }
}

/// Tell an agent's actor that a state fact it does not own changed at
/// `at`, so its state history records the transition. The actor remains
/// the only writer of its conversation rows; a note that changes nothing
/// records nothing.
#[logged]
pub fn state_note(engine: &Arc<Engine>, org_id: i64, agent_id: i64, at: chrono::DateTime<chrono::Utc>) {
    actor(engine, org_id, agent_id).send(AgentMsg::StateNote(at, None));
}

/// Like `state_note`, carrying the raw `orgtree_status` value reported during
/// the running turn (`working`, `done`, `blocked`, or `idle`).
#[logged]
pub fn status_note(engine: &Arc<Engine>, org_id: i64, agent_id: i64, status: &str, at: chrono::DateTime<chrono::Utc>) {
    actor(engine, org_id, agent_id).send(AgentMsg::StateNote(at, Some(status.to_string())));
}

/// A queued switch or account: the agent applies it at once unless it is
/// running a turn, whose end applies it (decision 62).
#[logged]
pub fn apply_queued(engine: &Arc<Engine>, org_id: i64, agent_id: i64) {
    actor(engine, org_id, agent_id).send(AgentMsg::ApplyQueued);
}

/// 3.x `send_message(idle_only=True)`: an automatic wake starts a turn only
/// for an idle agent that can run one (live, not halted, frozen or stopped,
/// with waking mail); it never joins a running turn or queues behind one.
/// True when the agent asked for a turn slot; on false the caller withdraws
/// its mail.
#[logged]
pub async fn wake_idle(engine: &Arc<Engine>, org_id: i64, agent_id: i64) -> bool {
    let (tx, rx) = oneshot::channel();
    actor(engine, org_id, agent_id).send(AgentMsg::WakeIdle(tx));
    matches!(tokio::time::timeout(std::time::Duration::from_secs(30), rx).await, Ok(Ok(true)))
}

/// After a saved effort change (3.x `send_live_effort`), with the levels the
/// agent resolved to before and after the save: `effort_delivery` as 3.x
/// gave it, `{delivery: sent | unchanged | next_turn, effort, reason?}`. An
/// unchanged level sends nothing. An agent without an actor has no process,
/// so its next turn starts with the new level and none is started for this.
#[logged]
pub async fn deliver_effort(engine: &Arc<Engine>, agent_id: i64, previous: &str, level: &str) -> Value {
    if previous == level {
        return json!({ "delivery": "unchanged", "effort": level });
    }
    let next = |reason: &str| json!({ "delivery": "next_turn", "effort": level, "reason": reason });
    let Some(h) = engine.agents.get(agent_id) else { return next("no turn is running") };
    let (tx, rx) = oneshot::channel();
    if !h.send(AgentMsg::Effort(previous.to_string(), tx)) {
        return next("no turn is running");
    }
    await_effort_reply(rx, EFFORT_REPLY_WITHIN, || next("the agent is busy; the level applies as soon as it is free")).await
}

/// How long a settings Save waits for the actor's Effort reply. The actor handles one message at a time and a CLI
/// replacement or warm-up (7-12 s measured on 4.5.3-alpha.3) holds the queue, so the Save would sit behind every
/// earlier one. The message stays queued and the level is applied when the actor reaches it; the Save only stops waiting.
const EFFORT_REPLY_WITHIN: std::time::Duration = std::time::Duration::from_secs(2);

#[nolog]
async fn await_effort_reply(rx: oneshot::Receiver<Value>, limit: std::time::Duration, late: impl FnOnce() -> Value) -> Value {
    match tokio::time::timeout(limit, rx).await {
        Ok(Ok(v)) => v,
        _ => late(),
    }
}

#[cfg(test)]
mod effort_reply_tests {
    use super::*;
    use std::time::{Duration, Instant};

    /// A stalled actor (the queue held by a CLI replacement) must not hold the Save: the late answer comes at the limit.
    #[tokio::test]
    async fn a_stalled_actor_does_not_hold_the_reply_past_the_limit() {
        let (tx, rx) = oneshot::channel::<Value>();
        let t = Instant::now();
        let v = await_effort_reply(rx, Duration::from_millis(150), || json!({ "delivery": "next_turn" })).await;
        assert_eq!(v["delivery"], "next_turn");
        assert!(t.elapsed() < Duration::from_secs(2), "took {:?}", t.elapsed());
        drop(tx);
    }

    /// An actor that answers in time keeps its own answer.
    #[tokio::test]
    async fn a_prompt_answer_is_passed_through() {
        let (tx, rx) = oneshot::channel::<Value>();
        tx.send(json!({ "delivery": "sent" })).unwrap();
        let v = await_effort_reply(rx, Duration::from_secs(5), || json!({ "delivery": "next_turn" })).await;
        assert_eq!(v["delivery"], "sent");
    }

    /// The Save's limit is short: well under the 30 s the call waited before.
    #[test]
    fn the_limit_is_short() {
        assert!(EFFORT_REPLY_WITHIN <= Duration::from_secs(3));
    }
}

/// Warming stops starting CLIs below this much free commit memory: a machine
/// out of commit memory takes the engine down with it.
const WARM_MIN_FREE: u64 = 6 * 1024 * 1024 * 1024;
/// CLIs started at once while warming
const WARM_AT_ONCE: usize = 3;

#[logged]
fn warming_allowed(engine: &Engine) -> bool {
    engine.settings.keep_warm() && (std::env::var("ORGTREE_ENGINE_SAFE_START").as_deref() != Ok("1") || crate::rig::warms())
}

#[logged]
fn memory_for_warming() -> bool {
    crate::winproc::free_commit_bytes().map(|b| b >= WARM_MIN_FREE).unwrap_or(true)
}

/// Warm one agent's CLI (a new hire, a rehire): when warming is on.
#[logged]
pub fn warm(engine: &Arc<Engine>, org_id: i64, agent_id: i64) {
    if !warming_allowed(engine) || !memory_for_warming() {
        return;
    }
    let (tx, _rx) = oneshot::channel();
    actor(engine, org_id, agent_id).send(AgentMsg::Warm(tx));
}

/// Warming (App settings › Runtime › keep agent processes warm, as in 3.x):
/// every live agent that could take a turn gets its CLI started, the most
/// recently active first, a few at a time, up to the idle cap, and only
/// while the machine has commit memory to spare. Runs at engine start and
/// when warming is turned on.
#[logged]
pub fn warm_all(engine: &Arc<Engine>) {
    if !warming_allowed(engine) {
        return;
    }
    let engine = engine.clone();
    let span = tracing::Span::current();
    tokio::spawn(tracing::Instrument::instrument(async move {
        let rows: anyhow::Result<Vec<(i64, i64, String)>> = async {
            let client = engine.db.get().await?;
            let rows = client
                .query(
                    "SELECT a.org_id, a.id, a.name FROM ot.agents a JOIN ot.orgs o ON o.id = a.org_id
                      WHERE a.state = 'live' AND a.kind = 'agent' AND a.halt IS NULL AND a.frozen IS NULL
                        AND o.killswitch IS NULL AND o.state <> 'trashed'
                      ORDER BY (SELECT max(t.started_at) FROM ot.turns t WHERE t.agent_id = a.id) DESC NULLS LAST, a.id
                      LIMIT $1",
                    &[&(sched::MAX_PARKED as i64)],
                )
                .await?;
            Ok(rows.iter().map(|r| (r.get::<_, i64>(0), r.get::<_, i64>(1), r.get::<_, String>(2))).collect())
        }
        .await;
        let rows = match rows {
            Ok(r) => r,
            Err(e) => {
                tracing::warn!(error = %format!("{e:#}"), "warming: the agents could not be read");
                return;
            }
        };
        let mut warmed = 0usize;
        for chunk in rows.chunks(WARM_AT_ONCE) {
            if engine.shutdown.is_cancelled() || !warming_allowed(&engine) {
                return;
            }
            if !memory_for_warming() {
                tracing::warn!(warmed, "warming stopped: the machine is low on commit memory");
                return;
            }
            let mut waits = Vec::new();
            for (org_id, agent_id, name) in chunk {
                let span = crate::trace::request_from(&crate::trace::agent_client(*agent_id, name), crate::trace::current_rq().as_deref());
                let _entered = span.enter();
                let (tx, rx) = oneshot::channel();
                if actor(&engine, *org_id, *agent_id).send(AgentMsg::Warm(tx)) {
                    waits.push(rx);
                }
            }
            for w in waits {
                if let Ok(Ok(true)) = tokio::time::timeout(std::time::Duration::from_secs(90), w).await {
                    warmed += 1;
                }
            }
        }
        tracing::info!(warmed, candidates = rows.len(), "warming done");
    }, span));
}

/// The places for the moves of idle Session 0 CLIs, shared by every sweep.
static REHOSTING: std::sync::LazyLock<Places> = std::sync::LazyLock::new(|| Places::new(WARM_AT_ONCE));

/// A sign-in helper started hosting (also the first time after the engine's
/// start): every idle CLI parked in Session 0 closes and is warmed again in
/// the signed-in session (`Actor::rehost`; the user, 2026-10-22 14:21Z: "Move
/// them at sign-in"), only while the machine has commit memory to spare, as
/// warming starts them. At most `WARM_AT_ONCE` moves run at once, engine-wide:
/// each takes a place (`REHOSTING`) before it is sent, and its actor holds it
/// until the move is done, also past this sweep's wait for its answer, and
/// whichever sweep sent it. Only while warming is on: with it off a parked
/// CLI closes on its own, and the next turn starts where it runs.
#[logged]
pub fn rehost_all(engine: &Arc<Engine>) {
    if !warming_allowed(engine) {
        return;
    }
    let engine = engine.clone();
    let span = tracing::Span::current();
    tokio::spawn(tracing::Instrument::instrument(async move {
        let handles: Vec<Arc<AgentHandle>> = engine.agents.map.pin().iter().map(|(_, h)| h.clone()).collect();
        let mut answers = Vec::new();
        for h in &handles {
            let place = REHOSTING.take().await;
            if engine.shutdown.is_cancelled() || !warming_allowed(&engine) {
                return;
            }
            if !memory_for_warming() {
                tracing::warn!(sent = answers.len(), "moving idle CLIs out of Session 0 stopped: the machine is low on commit memory");
                return;
            }
            let (tx, rx) = oneshot::channel();
            if h.send(AgentMsg::Rehost(tx, place)) {
                answers.push(rx);
            }
        }
        // for the log only: a move still running holds its place regardless
        let answered = tokio::time::timeout(std::time::Duration::from_secs(90), futures::future::join_all(answers)).await;
        let moved = answered.map(|a| a.into_iter().filter(|r| matches!(r, Ok(true))).count()).ok();
        tracing::info!(moved, checked = handles.len(), "idle CLIs in Session 0 moved to the signed-in session");
    }, span));
}

/// Places for the moves of idle Session 0 CLIs (`rehost_all`): at most so
/// many run at once, engine-wide, whichever sweep sent them, and a move holds
/// its place until it is done.
#[derive(Debug)]
pub(crate) struct Places(Arc<tokio::sync::Semaphore>);

#[logged]
impl Places {
    pub(crate) fn new(at_once: usize) -> Self {
        Places(Arc::new(tokio::sync::Semaphore::new(at_once)))
    }

    /// A place, once one is free: held until the permit is dropped.
    pub(crate) async fn take(&self) -> tokio::sync::OwnedSemaphorePermit {
        self.0.clone().acquire_owned().await.expect("the places are never closed")
    }
}

/// Warming turned off: close every parked CLI (running turns keep theirs).
#[logged]
pub fn cool_all(engine: &Engine) {
    for (_, h) in engine.agents.map.pin().iter() {
        h.send(AgentMsg::CloseIdle);
    }
}

/// Agents running a turn right now, per org.
#[logged]
pub fn working_by_org(engine: &Engine) -> HashMap<i64, i64> {
    engine.orgs.all().into_iter().map(|o| (o.id, o.working.load(std::sync::atomic::Ordering::SeqCst))).collect()
}

/// The passive restart notice for every live agent, once it can say the
/// rights measured for the engine and its sign-in helper.
#[logged]
async fn restart_notices(engine: &Arc<Engine>) {
    #[cfg(windows)]
    {
        if let Some(r) = crate::token_rights::own() {
            tracing::info!(windows = r.windows, administrators = r.administrators, label = format!("{:#x}", r.label), elevated = r.elevated(),
                run_as_admin = crate::host::run_as_administrator(), "the engine's administrator rights, measured");
        }
    }
    if !crate::domain::runtime_notices::wait_for_rights(engine).await {
        return;
    }
    let rights=crate::domain::runtime_notices::rights_line(engine);
    if let Some(line)=&rights {
        tracing::info!(line=%line,"the restart notice's administrator rights");
    }
    let Ok(client) = engine.db.get().await else { return };
    let mut after=0_i64;
    loop {
        let rows=match client.query("SELECT id,org_id FROM ot.agents WHERE state='live' AND kind='agent' AND id>$1 AND org_id IN (SELECT id FROM ot.orgs WHERE state='active') ORDER BY id LIMIT 200", &[&after]).await {
            Ok(rows)=>rows, Err(e)=>{ tracing::warn!(error=%e,"restart notice page failed"); break; }
        };
        if rows.is_empty(){break;}
        for row in rows {
            after=row.get(0);
            if let Err(e)=crate::domain::runtime_notices::restarted(engine,row.get(1),after,false,rights.as_deref()).await {
                tracing::warn!(agent=after,error=%format!("{e:#}"),"restart notice could not be sent");
            }
        }
    }
}

/// Resume agents that were mid-turn when the last engine stopped, and wake
/// agents with waiting mail.
#[logged]
pub async fn recover(engine: &Arc<Engine>) {
    if std::env::var("ORGTREE_ENGINE_SAFE_START").as_deref() == Ok("1") && !crate::rig::recovers() {
        tracing::warn!("safe start: no agent is woken automatically");
        return;
    }
    let Ok(client) = engine.db.get().await else { return };
    // Also repairs old mid-turn receipts left counted as unread. Run before
    // waking actors, and never discard an unconsumed later handoff merely
    // because its owning turn's opening prompt was sent.
    if let Err(err) = crate::domain::mail::recover_deliveries(engine, &client).await {
        tracing::error!(error = %format!("{err:#}"), "mail recovery failed; automatic admission stays stopped");
        return;
    }
    let _ = client
        .execute(
            "UPDATE ot.turns SET ended_at = now(), killed = true, error = coalesce(error, 'the engine stopped during this turn')
              WHERE ended_at IS NULL",
            &[],
        )
        .await;
    let interrupted = client
        .query(
            "UPDATE ot.agents SET inflight_at = NULL WHERE inflight_at IS NOT NULL AND state = 'live'
                AND org_id IN (SELECT id FROM ot.orgs WHERE state = 'active')
             RETURNING id, org_id, name",
            &[],
        )
        .await
        .unwrap_or_default();
    for r in &interrupted {
        let (id, org): (i64, i64) = (r.get(0), r.get(1));
        // The turn the engine cut keeps its project slot leases and un-acked jobs: they stay the
        // agent's across the restart, and the wake below lets it carry on (USER 2026-10-27 22:04:54Z
        // ma9d6ca993753 "also make engine restarts not free slots"; domain/holdings.rs). A holder
        // that never comes back is still covered by the Ack timeout and the state-derived releases.
        if let Err(e)=crate::domain::runtime_notices::restarted(engine,org,id,true,None).await {
            tracing::warn!(agent=id,error=%format!("{e:#}"),"restart wake could not be sent");
        }
    }
    // A passive build notice also reaches idle seats, without waking them. On a
    // Session 0 engine it says the rights measured for the engine and its
    // sign-in helper, so it waits for the helper as a turn start does (the user
    // 2026-10-22 11:22Z); a turn that starts first gets it at its next turn.
    let notices=engine.clone();
    tokio::spawn(async move { restart_notices(&notices).await });
    freeze::recover(engine).await;
    let waiting = client
        .query(
            "SELECT DISTINCT m.recipient_agent_id, a.org_id, a.name FROM ot.mail m JOIN ot.agents a ON a.id = m.recipient_agent_id
              WHERE ((m.sender NOT LIKE '@org:%' AND m.sender NOT LIKE '@net:%' AND COALESCE(m.ev->>'variant','') <> 'runtime.external_unroutable' AND m.extra->>'transfer_failure' IS NULL) OR NOT EXISTS (SELECT 1 FROM ot.orgs inbox_org WHERE inbox_org.id=m.org_id AND inbox_org.settings->'org_inbox_enabled'='false'::jsonb)) AND m.state = 'pending' AND (NOT m.notice OR m.extra->>'dnd_released'='true') AND a.state = 'live' AND a.kind = 'agent' AND a.halt IS NULL",
            &[],
        )
        .await
        .unwrap_or_default();
    for r in &waiting {
        let name: String = r.get(2);
        let span = crate::trace::request_from(&crate::trace::agent_client(r.get(0), &name), crate::trace::current_rq().as_deref());
        let _entered = span.enter();
        wake(engine, r.get(1), r.get(0));
    }
}

/// Stop admitting turns and end the running ones (their mail returns to the
/// queue; they resume on the next start).
#[logged]
pub async fn shutdown(engine: &Arc<Engine>) {
    let handles: Vec<Arc<AgentHandle>> = engine.agents.map.pin().values().cloned().collect();
    let mut waits = Vec::new();
    for h in handles {
        let (tx, rx) = oneshot::channel();
        if h.send(AgentMsg::Stop(tx)) {
            waits.push(rx);
        }
    }
    let _ = tokio::time::timeout(std::time::Duration::from_secs(8), futures::future::join_all(waits)).await;
}

#[cfg(test)]
mod rehost_place_tests {
    use super::Places;
    use std::sync::Arc;
    use std::time::Duration;

    #[tokio::test]
    async fn at_most_three_moves_hold_a_place_whichever_sweep_sent_them() {
        let places = Arc::new(Places::new(3));
        // three moves, as one sweep dispatches them: each holds its place until done
        let mut held = vec![places.take().await, places.take().await, places.take().await];
        // a fourth waits for one of them, from the same sweep
        assert!(tokio::time::timeout(Duration::from_millis(200), places.take()).await.is_err(), "a fourth move must wait for a place");
        // or from another sweep
        let other = places.clone();
        let waiting = tokio::spawn(async move { other.take().await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(!waiting.is_finished(), "another sweep's move waits too");
        // a move that ends gives its place to the one waiting
        held.pop();
        let next = tokio::time::timeout(Duration::from_secs(2), waiting).await;
        assert!(matches!(next, Ok(Ok(_))), "a freed place admits the waiting move");
    }
}
