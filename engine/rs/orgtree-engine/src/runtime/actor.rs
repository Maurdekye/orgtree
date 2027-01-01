//! One agent's actor: its turns, its CLI process, its live state. Everything
//! about a running agent is owned here and changed only by messages on its
//! channel; the rest of the engine reads the snapshot it publishes.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{anyhow, Result};
use chrono::{DateTime, Utc};
use serde_json::{json, Map, Value};
use tokio::sync::mpsc;
use tokio::time::sleep_until;

use crate::domain::scope;
use crate::engine::Engine;
use crate::changes::Change;
use crate::orgs::OrgHandle;
use crate::providers::catalog;
use crate::runtime::claude::{self, ClaudeProc, SpawnSpec};
use crate::runtime::codex::{self as codexrt, CodexProc, CodexSpec};
use crate::runtime::agy::{self as agyrt, AgyProc, AgySpec};
use crate::runtime::agy_acp::{self as agy_acprt, AgyAcpProc};
use crate::runtime::muse::{self as musert, MuseProc, MuseSpec};
use crate::runtime::opencode::{self as opencodert, OpenCodeProc};
use crate::harnesses::Waiting;
use crate::runtime::opencode_check;
use crate::runtime::acp_scope;
use crate::runtime::convo::{self, ConvoWriter};
use crate::runtime::prompt::{self, Mail};
use crate::runtime::sched::Slot;
use crate::runtime::startup;
use super::state_history::{self, AgentState};
use super::token_counts::{self, Harness, Sample};
use crate::runtime::{freeze, keepalive, recovery, tasks, AgentHandle, AgentMsg, AgentTx, Caller, Envelope, Post};
use crate::util::{boxed, gist, iso, now_iso};

/// What `/chat` needs from a running actor.
#[derive(Clone, Default, Debug)]
pub struct LiveView {
    pub busy: bool,
    /// when the running turn was admitted (`turn_started_at`): every call of
    /// that turn starts after it, so the desk times only those live
    pub turn_started_at: Option<String>,
    pub turn_activity: bool,
    pub draft_epoch: String,
    pub init: Value,
    pub last_error: Option<String>,
    pub transient: Vec<Value>,
    pub mcp_waiting: bool,
    pub mcp_state: Option<String>,
    pub mcp_reason: Option<String>,
    pub context: Option<super::live_usage::Snapshot>,
    pub tool_tokens: Vec<Value>,
    pub shell_output: Value,
}

const KEEP_ALIVE: Duration = Duration::from_secs(600);
const ACTOR_IDLE_EXIT: Duration = Duration::from_secs(60);
const MCP_WAIT: Duration = Duration::from_secs(30);
/// The language model server lane's own Claude config folder and Codex home
/// (under `<data>\profiles`): no login lives there, so none can reach a server.
const LANGSERVER_CLAUDE_CONFIG: &str = "langserver-claude";
const LANGSERVER_CODEX_HOME: &str = crate::langserver::CODEX_HOME_DIR;

#[logged]
pub fn spawn(engine: Arc<Engine>, handle: Arc<AgentHandle>, rx: mpsc::UnboundedReceiver<Envelope>) {
    let cause = crate::trace::current_rq();
    let origin = tracing::Span::current();
    tokio::spawn(tracing::Instrument::instrument(async move {
        let id = handle.id;
        // Read the existing startup row before entering the actor's named request.
        // No second identity query, and no connection is kept by the running actor.
        let loaded: Result<_> = async {
            let client = engine.db.get().await?;
            let row = client
                .query_one(
                    "SELECT name, coalesce((extra->>'cost_seen')::float8, 0), tier, extra->'cache_receipt', kind FROM ot.agents WHERE id = $1",
                    &[&handle.id],
                )
                .await?;
            Ok((client, row))
        }.await;
        match loaded {
            // a project node runs no turns, whatever asked for its actor
            // (docs/rust-engine/PROJECT-NODES.md): its queued messages drop
            // with the channel, and their reply senders with them
            Ok((_, row)) if row.get::<_, String>(4) == crate::domain::projects::KIND => {
                tracing::info!(agent = id, "a project node has no actor; the request is dropped");
                engine.agents.retire(&engine, id, &handle);
            }
            Ok((client, row)) => {
                let name: String = row.get(0);
                let span = crate::trace::request_from(&crate::trace::agent_client(id, &name), cause.as_deref());
                tracing::Instrument::instrument(async {
                    match Actor::new(engine.clone(), handle.clone(), Startup { connection: client, row }).await {
                        Ok(actor) => actor.run(rx).await,
                        Err(e) => tracing::warn!(agent = id, error = %format!("{e:#}"), "agent actor could not start"),
                    }
                    engine.agents.retire(&engine, id, &handle);
                }, span).await;
            }
            Err(e) => {
                tracing::warn!(agent = id, error = %format!("{e:#}"), "agent identity could not be read");
                engine.agents.retire(&engine, id, &handle);
            }
        }
    }, origin));
}

/// Everything about the agent a turn needs, read fresh before each spawn.
#[derive(Clone)]
struct Ctx {
    org_name: String,
    org_slug: String,
    killswitch: bool,
    headless: bool,
    name: String,
    title: String,
    tier: String,
    model: String,
    provider: String,
    /// Why this seat cannot start: the model list doesn't hold its tier.
    tier_error: Option<String>,
    account: Option<String>,
    api_key: Option<String>,
    effective: Value,
    charter: Option<String>,
    /// the superior's team charter (what binds this agent's team)
    team_charter: Option<String>,
    /// this agent's own team charter (what it gives its team)
    own_team_charter: Option<String>,
    /// ancestors' team charters, root first: (name, charter)
    cascade: Vec<(String, String)>,
    /// the superior's name (None: top-level)
    superior: Option<String>,
    /// holds the org-mailbox audience
    extern_holder: bool,
    /// holds a weak link to the org mailbox
    extern_weak: bool,
    /// is the binder of one or more hub threads (`ot.hub_thread_links`; a pending link does not count yet)
    thread_binder: bool,
    /// holds a weak link to one or more hub threads
    thread_weak: bool,
    /// has a feed thread with one or more feeds (`ot.hub_feed_links`)
    feed_thread: bool,
    org_md: Option<String>,
    /// the instructions for all orgs, as published now (nonblank only)
    app_md: Option<String>,
    /// the org's shared notes folder (`Config::org_notes_dir`) and its
    /// AGENTS.md as read now; a CLI is given the text when it starts
    org_notes_dir: PathBuf,
    org_notes: Option<String>,
    /// each team workspace's AGENTS.md as read now, nearest first: (file, label, text)
    team_notes: Vec<(PathBuf, String, Option<String>)>,
    session_id: Option<String>,
    session_provider: Option<String>,
    /// its preference over the user's sessions (scope `session`)
    session_pref: crate::runtime::session_host::Pref,
    generation: i32,
    state: String,
    halted: bool,
    frozen: bool,
    top_level: bool,
    scratch: PathBuf,
    effort: String,
    fallback: bool,
    /// an OpenRouter or language model server seat's harness (the one its
    /// session runs on: its stamp, else the one it should run on)
    harness: Option<String>,
    /// an OpenRouter or language model server seat: its stamp
    /// (`extra.harness`) and the harness it should run on (its pin, else
    /// its key's or its server's: `openrouter::seat_harness`,
    /// `langserver::seat_harness`); `start_turn` moves it across when they differ
    harness_stamp: Option<String>,
    harness_want: Option<String>,
    /// whether it chose its own harness (`extra.harness_pin`)
    harness_pinned: bool,
    /// the org's compaction threshold, a fraction of the context window:
    /// the CLI compacts the session when its context passes it
    compact_at: f64,
    /// "reset a session before a known-cold turn" (agent override, else the
    /// org's): the context occupancy above which it applies
    cold_reset: Option<f64>,
    occupancy: Option<i32>,
    context_window: Option<i32>,
    context_measured: bool,
    limit_locked: bool,
    /// the earlier session could not be carried over: why (the next turn
    /// starts with a handoff note)
    handoff_due: Option<String>,
    /// Antigravity per-seat extra fields (currently `antigravity_transport` override).
    agy_extra: Value,
}

/// How a gateway seat reaches its endpoint: OpenRouter, or one of the
/// user's language model servers (`local`). The key never prints.
struct OrRoute {
    key: String,
    codex: bool,
    reasoning: bool,
    local: Option<crate::langserver::Route>,
}

impl std::fmt::Debug for OrRoute {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "OrRoute {{ key: *****, codex: {}, reasoning: {}, local: {:?} }}", self.codex, self.reasoning, self.local)
    }
}

impl std::fmt::Debug for Ctx {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Ctx")
            .field("name", &self.name)
            .field("org", &self.org_slug)
            .field("tier", &self.tier)
            .field("model", &self.model)
            .field("provider", &self.provider)
            .field("account", &self.account)
            .field("api_key", &self.api_key.as_ref().map(|_| "*****"))
            .field("state", &self.state)
            .field("halted", &self.halted)
            .field("frozen", &self.frozen)
            .field("killswitch", &self.killswitch)
            .field("session_id", &self.session_id)
            .field("generation", &self.generation)
            .field("effort", &self.effort)
            .field("fallback", &self.fallback)
            .field("harness", &self.harness)
            .field("harness_want", &self.harness_want)
            .field("harness_pinned", &self.harness_pinned)
            .field("scratch", &self.scratch)
            .field("effective", &self.effective)
            .finish()
    }
}

/// The launch of a CLI process for an agent, before anything is written.
struct Plan {
    skills: crate::providers::skills::Registry,
    identity: String,
    settings: Value,
    mcp: Value,
    disallowed: Vec<String>,
    allowed: Vec<String>,
    add_dirs: Vec<String>,
    external: Vec<String>,
    print: Fingerprint,
    /// the refreshable parts of the appended system prompt (runtime/prompt_sections.rs)
    sections: Vec<super::prompt_sections::Section>,
    /// the org's shared notes block, the end of `identity`
    notes: String,
    /// where the standing notes begin in `identity`: everything before is
    /// engine-written rules (a lane with a per-file limit splits there)
    rules_len: usize,
}

/// What a CLI was launched for. A turn takes a CLI launched off the loop
/// only for the same settings, so it never runs with an old effort or scope.
#[derive(Clone, PartialEq)]
struct LaunchKey {
    print: Fingerprint,
    want: Option<u32>,
    effort: String,
    session: Option<String>,
    provider: String,
    tier: String,
}

/// What installing a started Claude CLI needs from its launch (`install_claude`).
struct Fit {
    session: Option<String>,
    provider: String,
    generation: i32,
    resume: Option<String>,
    effort: Option<String>,
    print: Fingerprint,
    sections: Vec<super::prompt_sections::Section>,
    notes: String,
    external: Vec<String>,
}

type Launched = Result<(Fit, ClaudeProc, crate::providers::skills::retention::Lease)>;

/// The previous CLI closing off the loop (`detach_proc`): a CLI started for
/// the same agent waits for it, so two of its CLIs never share the session.
type Closing = futures::future::Shared<futures::future::BoxFuture<'static, ()>>;

/// A Claude CLI starting off the actor's loop after a settings change
/// (`launch_idle`): not this agent's until it is installed.
struct Launch {
    seq: u64,
    process: uuid::Uuid,
    key: LaunchKey,
    rx: tokio::sync::oneshot::Receiver<Launched>,
}

/// A plan as the log shows it: granted MCP servers by name only (their
/// configuration can hold environment, headers and arguments that are
/// credentials), never their values.
impl std::fmt::Debug for Plan {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let servers: Vec<&String> = self.mcp["mcpServers"].as_object().map(|m| m.keys().collect()).unwrap_or_default();
        f.debug_struct("Plan")
            .field("identity", &self.identity.len())
            .field("settings", &self.settings)
            .field("mcp_servers", &servers)
            .field("disallowed", &self.disallowed)
            .field("allowed", &self.allowed)
            .field("add_dirs", &self.add_dirs)
            .field("external", &self.external)
            .field("print", &self.print)
            .field("notes", &self.notes.len())
            .field("rules_len", &self.rules_len)
            .finish()
    }
}

/// A running prompt-cache keepalive (`keepalive.rs`): a forked CLI making one
/// disposable read of the agent's session prefix.
struct Keepalive {
    proc: ClaudeProc,
    _skills: crate::providers::skills::retention::Lease,
    process: uuid::Uuid,
    /// the session it forked
    session: String,
    /// the fork the CLI made, once it says (its transcript is removed after)
    fork: Option<String>,
    started: Instant,
    started_at: DateTime<Utc>,
    /// the CLI's folder of session transcripts for this agent
    sessions_dir: PathBuf,
    account: Option<String>,
    account_lane: Option<String>,
    provider: String,
    tier: String,
    model: String,
    apikey: bool,
    print: Fingerprint,
    result: Option<Value>,
    _slot: tokio::sync::OwnedSemaphorePermit,
}

/// How a keepalive ended.
enum KeepaliveEnd {
    /// its CLI answered (well or not)
    Done,
    /// real work needed the agent (not a failure: no backoff)
    Cancelled,
    Failed(&'static str),
}

/// Antigravity: one tool call of the running turn that has not reached a
/// terminal step state (`DONE`/`ERROR`/`CANCELLED`/`CANCELED`).
#[derive(Debug, Clone)]
struct AgyActiveTool {
    id: String,
    name: String,
    started: Instant,
    started_at: DateTime<Utc>,
}

/// Muse: one tool call of the running turn that has not settled.
#[derive(Debug, Clone)]
struct MuseTool {
    name: String,
    /// Muse moved it to the background: the turn no longer waits on it
    background: bool,
    /// when Orgtree asked the host to stop it, and the silence limit (s) it passed
    stop_asked: Option<(Instant, u64)>,
}

/// Muse: a tool call Muse moved to the background. It can outlive its turn,
/// so it is followed by the actor until its item settles or its host ends.
#[derive(Debug, Clone)]
struct MuseBg {
    /// the transcript row its chip is drawn in
    seq: i64,
    name: String,
    /// the chip's argument (the command)
    arg: String,
}

/// Claude: a background task of the agent's CLI (a command run in the
/// background, a background subagent) whose call's chip is known. It can
/// outlive its turn, so it is followed by the actor until the CLI reports its
/// end or the CLI ends.
#[derive(Debug, Clone)]
struct ClaudeBg {
    /// the transcript row its chip is drawn in
    seq: i64,
    /// the call's tool-use id: its chip's id
    tool: String,
    name: String,
    /// the chip's label
    arg: String,
    /// a shell command: what it printed is in the CLI's `.output` file
    shell: bool,
}

/// How often at most the cancels of turns a CLI or Muse host started by
/// itself are warned about: a Muse host holding a background result for an
/// idle agent starts one again at once after each cancel (measured on Muse
/// 1.4.6: every ~55 ms, 332 times in 19 s); Claude Code starts one per
/// notification and does not retry it (2.1.292).
const OWN_TURN_WARN_EVERY: Duration = Duration::from_secs(60);

/// How long after a turn ends a turn the CLI or Muse host starts by itself
/// shows that a background result which settled during that turn was not
/// taken by it (its last model step had begun): each starts one at once when
/// it holds a result and no turn runs (measured: Muse 15-40 ms after the
/// result, Claude Code 40-110 ms).
const BG_GRACE: Duration = Duration::from_secs(3);

/// A turn whose CLI ran in the user's signed-in session and ended with it
/// (docket option-to-run-the-background-engine-in-the-user-s): the error that
/// gives a turn with no output its mail back, and the transcript's row.
const SESSION_ENDED: &str = "the user's Windows session ended";
const SESSION_ENDED_ROW: &str = "The user's Windows session ended during this turn, which stopped there; a new turn continues it.";
/// How long a hosted CLI's exit waits for its sign-in helper to go too:
/// Windows can end the CLI a moment before the helper at sign-out.
const SESSION_GONE_WAIT: Duration = Duration::from_secs(2);

/// Whether a CLI's exit may be the user's Windows session ending under a turn
/// (if its sign-in helper is gone too), which a new turn then continues at
/// once wherever the turn-start rule places it: only a CLI a helper started,
/// during a turn that nobody ended on purpose (the user, 2026-10-16 11:03Z:
/// no resume after an interrupt, halt or retirement).
#[logged]
fn may_be_session_end(hosted: bool, in_turn: bool, deliberate: bool) -> bool {
    hosted && in_turn && !deliberate
}

/// Whether the sign-in helper that started a CLI (`host`) has gone, given
/// the live helpers (`live`: session, then the helper's pid and process
/// creation stamp): its own lease, so a CLI whose session ended counts while
/// another of the user's sessions stays hosted (rig-sol-b, 2026-10-16), and a
/// later helper in its session is not the one that started it.
#[logged]
fn helper_gone(host: crate::runtime::session_host::Host, live: &[(u32, (u32, u64))]) -> bool {
    !live.iter().any(|&(session, helper)| session == host.session && helper == host.helper)
}

/// Where an agent's last turn ran (`ot.agents.extra->>'session'`).
const SIGNED_IN: &str = "signed-in";
const SESSION0: &str = "session0";
/// How long a turn start waits for the sign-in helper after the engine's
/// start or a helper's loss, and the session watch's startup grace
/// (startup-transient fix, user 2026-10-20; replaces ruling D's 15 seconds).
pub(crate) const SESSION_SETTLE: Duration = Duration::from_millis(crate::runtime::session_host::SETTLE_MS as u64);

/// What waits for the sign-in helper (`Actor::session_settle`), for its log line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Settling {
    /// a turn's start
    Turn,
    /// warming, ahead of the next turn
    Warm,
    /// a start by hand, from the desk's process mark
    ByHand,
}

mod agy_acp;
mod interrupt_control;

/// In-flight mid-turn steering payload shared by Antigravity stream-json and ACP.
#[derive(Clone)]
pub(super) struct AgySteer {
    pub id: String,
    pub mail_ids: Vec<i64>,
    pub raw: Vec<Value>,
    pub tokens: Value,
    pub reaction_ids: Vec<i64>,
    pub reaction_rows: Vec<Value>,
}

/// Prepared mid-turn batch: claimed `ot.mail` rows plus claimed passive
/// `ot.mail_reaction_notices` rows rendered together in one envelope.
pub(super) struct MidturnBatch {
    pub raw: Vec<Value>,
    pub batch: prompt::Batch,
    pub reaction_ids: Vec<i64>,
    pub reaction_rows: Vec<Value>,
}

#[nolog]
pub(super) fn steer_handoff_id(turn_id: i64, mail_ids: &[i64], reaction_ids: &[i64]) -> String {
    if let Some(first) = mail_ids.first() {
        format!("t{turn_id}-m{first}")
    } else if let Some(first) = reaction_ids.first() {
        format!("t{turn_id}-r{first}")
    } else {
        format!("t{turn_id}-n0")
    }
}

/// One finished text or thought block of an ACP turn, kept until its row is saved.
#[derive(Clone)]
struct AcpBlock {
    id: String,
    row: Value,
    /// The input it answers (`agy_input_epoch`): mail during the turn starts a new one.
    epoch: u64,
}

struct Turn {
    id: i64,
    started: Instant,
    admitted_at: DateTime<Utc>,
    serving_account: Option<String>,
    account_lane: Option<String>,
    serving_provider: String,
    serving_tier: String,
    /// Speed override acknowledged for this admitted turn; commands/unknown routes have no evidence.
    fast_mode: Option<bool>,
    limit_signal: bool,
    last_event: Instant,
    /// API message id → (convo seq, the row as built so far)
    rows: HashMap<String, (i64, Value)>,
    /// tool_use_id → API message id
    tools: HashMap<String, String>,
    interrupted: bool,
    killed: bool,
    /// the CLI produced something for this turn (so it holds the prompt)
    activity: bool,
    /// Exact opening batch, settled when this turn first shows CLI activity.
    /// Never include an Antigravity handoff the hook has not consumed.
    opening_mail: Vec<i64>,
    /// Opening text sizes only, for a later provider length refusal.
    input_shape: Option<(usize, usize, usize)>,
    alert_turn: Option<crate::runtime::watchdogs::events::AlertTurn>,
    usage: Value,
    context_live: super::live_usage::Coalesced,
    token_metrics: token_counts::State,
    shell_output: super::shell_output::State,
    model: Option<String>,
    draft: String,
    draft_key: Option<String>,
    stream_message: String,
    acp_text: Option<String>,
    /// The open text block of an ACP turn (Antigravity or OpenCode), live only:
    /// `(raw_message_id, row_key, body, char_count)`. Committed once per block
    /// boundary rather than on every streamed `agent_message_chunk`.
    acp_open_text: Option<(Option<String>, String, String, usize)>,
    /// Antigravity ACP: the exact text of the most recent `agent_message_chunk`
    /// if no thought chunk, tool call, plan, or new input followed it.
    acp_last_text_chunk: Option<String>,
    acp_text_seq: u64,
    /// Finished blocks whose transcript row is not saved yet, oldest first.
    acp_unsaved: Vec<AcpBlock>,
    acp_thought: Option<(Option<String>, String, String)>,
    thinking: String,
    partial_serial: u64,
    draft_order: Option<u64>,
    thinking_order: Option<u64>,
    tool_writing: super::toolwriting::ToolWriting,
    claude_thinking: super::claude_thinking::Timing,
    codex_thinking: super::codex_thinking::Timing,
    compact: bool,
    /// A successful native compaction this turn invalidates its earlier peak.
    cli_compacted: bool,
    /// The real size after the last CLI compaction this turn (reported `post_tokens`, or a later call's total).
    post_compact_size: Option<i32>,
    /// the request this turn's CLI stream is logged under
    span: tracing::Span,
    /// cards `orgtree_*` tools attached to their chips, by tool_use_id
    cards: HashMap<String, Value>,
    /// Trusted inbox content reads, separate from the public tool chip fields.
    manual_reads: HashMap<String, Vec<Value>>,
    /// Codex/Muse: this turn's id on the thread (session)
    codex_turn: Option<String>,
    /// Codex: the thread's token total before this turn
    usage_base: Option<Value>,
    /// Codex/Muse: the assistant row tool chips attach to
    codex_row: Option<String>,
    /// Codex: the last error the server reported (it ends with `turn/completed`)
    codex_error: Option<String>,
    /// Codex and Antigravity: this turn was given a recording as sound (Antigravity: by its last delivery)
    sound: bool,
    /// Codex: that error's `codexErrorInfo` and `additionalDetails` (`{"info", "details"}`), for the 429 verdict
    codex_error_extra: Value,
    /// Muse: the turn's typed failure (kind, the host's retry judgment)
    muse_error: Option<(String, bool)>,
    /// Muse: a typed quota refusal's reset (`error.quota.resetsAtMs`)
    muse_quota: Option<DateTime<Utc>>,
    /// Structured reset evidence belongs only to the turn that received it.
    rate_limit: Option<Value>,
    /// Codex: the CLI runs this turn on the `persistent` effort (Astra 6.3): `turn_limits`
    persistent: bool,
    /// Muse: the kind of each open item, by item id (deltas name only the id)
    muse_items: HashMap<String, String>,
    muse_thinking: super::muse_thinking::Timing,
    /// Muse: the turn's tool calls in flight, by item id (MSP: a tool
    /// call's item id is its task id)
    muse_tools: HashMap<String, MuseTool>,
    acp_items: HashMap<String, Value>,
    acp: bool,
    agy_acp: bool,
    agy_acp_usage: agy_acprt::AgyAcpUsage,
    /// Antigravity ACP: single in-flight mid-turn steering batch awaiting Rule 2 receipt.
    agy_acp_steer: Option<AgySteer>,
    /// Antigravity ACP: deadline after `session/cancel` to escalate to `stop_gracefully`.
    agy_acp_cancel_due: Option<Instant>,
    /// Antigravity ACP: effort level sent mid-turn (takes effect from the next turn).
    agy_acp_applied_effort: Option<String>,
    /// OpenCode: thinking text arrived although Off was sent, and that was looked after this turn.
    thinking_off_seen: bool,
    /// One persisted runner-startup diagnostic and steer attempt per turn.
    codex_runner_hint: bool,
    /// approvals declined during the turn
    denials: Vec<Value>,
    /// Antigravity: response text so far, by step
    agy_text: HashMap<i64, String>,
    /// A durable step receipt can suppress result fallback after a replay even
    /// when this actor did not receive that step's original text deltas.
    agy_response_seen: bool,
    /// Antigravity: mid-turn mail handed to the steer hook and not yet emitted.
    agy_steer: Option<AgySteer>,
    /// Antigravity: active in-flight tool calls for the bounded tool ceiling
    /// and `"stuck in tool <name> since <T>"` stall diagnostics
    agy_active_tools: Vec<AgyActiveTool>,
    /// Antigravity: `(tool_name, started_at, waited_s)` when stopped while
    /// stuck inside a tool call
    agy_stuck_tool: Option<(String, DateTime<Utc>, u64)>,
    /// Antigravity: true on the first in-flight tool hang when one automatic
    /// resumed turn is queued instead of emitting a terminal stall report
    agy_hung_auto_resume: bool,
    /// Antigravity: when this turn was started by a hung-tool automatic resume
    /// wake, the original turn ID whose single resume allowance it shares.
    /// `None` for any fresh/non-recovery turn (which keys by its own `id`).
    agy_hang_origin_turn: Option<i64>,
    /// Antigravity: when this turn was started by a mid-turn 400 automatic
    /// resume wake, the original turn ID whose single resume allowance it
    /// shares. `None` for any fresh/non-recovery turn (which keys by its own `id`).
    agy_400_origin_turn: Option<i64>,
    /// Antigravity: true when automatic hung-tool resume failed to reserve or
    /// queue its wake, so the terminal `REPORT STALLED` bypasses `hard_fail_run`
    /// consecutive-failure deduplication.
    agy_force_stall_notice: bool,
    /// Latest `orgtree_status` value reported during this turn (`working`/`done`/`blocked`/`idle`),
    /// retained for stall-door diagnostics across the whole turn.
    status_reported: Option<(String, DateTime<Utc>)>,
    /// Antigravity: monotonically increasing epoch for delivered inputs in this
    /// turn (0 = opening prompt, +1 per delivered follow-up steer).
    agy_input_epoch: u64,
    /// Antigravity: timestamp of the latest delivered follow-up steer input in
    /// this turn, used to ensure status reports from an earlier input can never
    /// satisfy soft end-of-turn for a later delivered input.
    agy_input_delivered_at: Option<DateTime<Utc>>,
    /// Antigravity: latest `orgtree_status` `(status, at)` reported AFTER the
    /// latest delivered input (original prompt or last delivered follow-up steer).
    agy_status_for_input: Option<(String, DateTime<Utc>)>,
    /// Antigravity: input epoch in which each `agent_response` step index first
    /// appeared, so a response begun before follow-up delivery can never count
    /// as the final answer for a later delivered input.
    agy_response_epoch: HashMap<i64, u64>,
    /// Antigravity: `agent_response` step indices that started (`state != "DONE"`)
    /// and have not yet completed `DONE`.
    agy_open_responses: std::collections::HashSet<i64>,
    /// Antigravity: true once a completed non-empty final assistant answer begun
    /// in the current input epoch landed with no subsequent non-status tool call
    /// or open/empty response step.
    agy_final_text_after_tools: bool,
    /// the CLI exited before this turn's result (died in flight, P34)
    exited: bool,
    /// its CLI ran in the user's session and ended with it (`on_exit`): the
    /// turn stops cleanly and a new turn continues it, no failure
    session_ended: bool,
    /// the agent ended this turn itself and asked for a new one at once
    /// (orgtree_interrupt on itself with `restart`)
    restart: bool,
    restart_by: Option<String>,
    queued_interrupt: Option<interrupt_control::Request>,
    interrupt_progress: super::interrupt::Progress,
    /// Codex/Antigravity: the mail this turn was given, without the envelope;
    /// a usage-limit freeze keeps it for the wake (3.x `resume_texts`)
    replay: String,
    /// First `@user` mention emitted in this turn: `(convo_seq, blurb)`.
    user_mention: Option<(i64, String)>,
}

#[logged]
impl Turn {
    #[nolog]
    fn observe_claude_text(&mut self, ev: &Value) {
        match ev["type"].as_str() {
            Some("message_start") => {
                self.stream_message=ev["message"]["id"].as_str().unwrap_or("").to_string();
            }
            Some("content_block_start") if ev["content_block"]["type"]=="text" => {
                self.draft_key=(!self.stream_message.is_empty()).then(||super::incomplete_response::key("claude",&self.stream_message));
                self.draft.clear();self.draft_order=None;
            }
            Some("content_block_delta") if ev["delta"]["type"]=="text_delta" => {
                let text=ev["delta"]["text"].as_str().unwrap_or("");
                if self.draft.len()<64_000 {self.draft.push_str(text);}
            }
            _=>{}
        }
    }

    #[nolog]
    fn incomplete_response(&self, at: &str) -> Option<Value> {
        let key=self.draft_key.clone().unwrap_or_else(||super::incomplete_response::key("turn",&self.id.to_string()));
        super::incomplete_response::row(&self.draft,&key,self.interrupted||self.killed,at)
    }

    /// `update` belongs to another thought than the open one.
    #[nolog]
    fn acp_thought_ends(&self, update: &Value) -> bool {
        let raw = update["messageId"].as_str();
        self.acp_thought.as_ref().is_some_and(|(prev, _, _)| raw.is_some() && prev.is_some() && raw != prev.as_deref())
    }

    #[nolog]
    fn observe_acp_thought(&mut self, update: &Value) -> (Option<(String, String)>, Vec<(&'static str, Value)>) {
        let Some(text) = update["content"]["text"].as_str().filter(|s| !s.is_empty()) else {
            return (None, Vec::new());
        };
        self.activity = true;
        let raw_id = update["messageId"].as_str().map(str::to_string);
        let flushed = if self.acp_thought_ends(update) {
            self.take_acp_thought()
        } else {
            None
        };
        let mut frames = Vec::with_capacity(2);
        let entry = self.acp_thought.get_or_insert_with(|| {
            self.thinking.clear();
            self.thinking_order = None;
            frames.push(("thinking_start", json!({})));
            let base = raw_id.clone().unwrap_or_else(|| format!("acp-{}-thinking", self.id));
            let row_id = if self.rows.contains_key(&base) {
                format!("{base}-{}", self.rows.len() + 1)
            } else {
                base
            };
            (raw_id.clone(), row_id, String::new())
        });
        if entry.0.is_none() && raw_id.is_some() {
            entry.0 = raw_id;
        }
        entry.2 = convo::clip(&format!("{}{text}", entry.2), 20_000).0;
        if self.thinking.len() < 16_000 {
            self.thinking.push_str(text);
        }
        frames.push(("thinking", json!({ "text": text })));
        (flushed, frames)
    }

    #[nolog]
    fn take_acp_thought(&mut self) -> Option<(String, String)> {
        let (_, id, body) = self.acp_thought.take()?;
        self.thinking.clear();
        self.thinking_order = None;
        Some((id, body))
    }

    #[nolog]
    pub(super) fn acp_text_ends(&self, raw_id: Option<&str>) -> bool {
        let raw = raw_id.filter(|s| !s.is_empty());
        self.acp_open_text
            .as_ref()
            .is_some_and(|(prev_raw, _, _, _)| {
                raw.is_some() && prev_raw.is_some() && raw != prev_raw.as_deref()
            })
    }

    #[nolog]
    pub(super) fn acp_text_body(&self) -> Option<&str> {
        self.acp_open_text.as_ref().map(|(_, _, body, _)| body.as_str())
    }

    /// Buffer one streamed ACP `agent_message_chunk` into live draft
    /// state without writing to `ot.convo`. Callers flush first when
    /// `acp_text_ends` is true so `draft_clear: true` lands before a
    /// new block opens.
    #[nolog]
    pub(super) fn observe_acp_text(&mut self, update: &Value) -> Option<String> {
        const MAX_CHARS: usize = 64_000;
        let text = update["content"]["text"].as_str().filter(|s| !s.is_empty())?;
        self.activity = true;
        self.agy_response_seen = true;
        self.acp_last_text_chunk = Some(text.to_string());
        let is_cli_error_chunk = agyrt::agy_acp_error_chunk(text).is_some();
        let raw_id = update["messageId"]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        if self.acp_open_text.is_none() {
            self.acp_text_seq = self.acp_text_seq.saturating_add(1);
            let harness = if self.acp { "acp" } else { "agy-acp" };
            let row_key = format!("{harness}-{}-text-{}", self.id, self.acp_text_seq);
            self.acp_text = None;
            self.draft.clear();
            self.draft_order = None;
            self.draft_key = Some(super::incomplete_response::key(harness, &row_key));
            self.acp_open_text = Some((raw_id.clone(), row_key, String::new(), 0));
        }
        if let Some((prev_raw, _, body, chars)) = self.acp_open_text.as_mut() {
            if prev_raw.is_none() && raw_id.is_some() {
                *prev_raw = raw_id;
            }
            let room = MAX_CHARS.saturating_sub(*chars);
            if room > 0 {
                let add_chars = text.chars().count();
                if add_chars <= room {
                    body.push_str(text);
                    self.draft.push_str(text);
                    *chars += add_chars;
                } else {
                    let clipped: String = text.chars().take(room).collect();
                    body.push_str(&clipped);
                    self.draft.push_str(&clipped);
                    *chars += room;
                }
            }
            if !body.trim().is_empty() && !is_cli_error_chunk {
                self.agy_final_text_after_tools = true;
            }
        }
        Some(text.to_string())
    }

    /// Close the open thought and the open text block: from here on each is a row of its own,
    /// which a failed save cannot lose or join with the next block. False when nothing was open.
    #[nolog]
    pub(super) fn close_acp_blocks(&mut self) -> bool {
        let thought = self.take_acp_thought();
        let text = self.take_acp_text();
        let closed = thought.is_some() || text.is_some();
        if let Some((id, body)) = thought {
            self.queue_acp_thought(id, body);
        }
        if let Some((id, body)) = text.filter(|(_, body)| !body.trim().is_empty()) {
            self.acp_unsaved.push(AcpBlock {
                row: json!({ "role": "assistant", "text": body, "tools": [], "ts": now_iso(), "assistant_id": id }),
                id,
                epoch: self.agy_input_epoch,
            });
        }
        closed
    }

    #[nolog]
    pub(super) fn queue_acp_thought(&mut self, mut id: String, body: String) {
        if self.rows.contains_key(&id) || self.acp_unsaved.iter().any(|b| b.id == id) {
            id = format!("{id}-{}", self.rows.len() + self.acp_unsaved.len() + 1);
        }
        self.acp_unsaved.push(AcpBlock {
            row: json!({ "role": "assistant", "text": "", "tools": [], "ts": now_iso(), "assistant_id": id, "thinking": body }),
            id,
            epoch: self.agy_input_epoch,
        });
    }

    /// The oldest unsaved block is now row `seq`. True for text, false for a thought.
    #[nolog]
    pub(super) fn acp_block_saved(&mut self, seq: i64) -> bool {
        let AcpBlock { id, row, epoch } = self.acp_unsaved.remove(0);
        let text = row.get("thinking").is_none();
        self.rows.insert(id.clone(), (seq, row));
        // a block saved only after the next mail answers the earlier input
        if epoch == self.agy_input_epoch {
            self.codex_row = Some(id.clone());
            if text {
                self.acp_text = Some(id);
            }
        }
        text
    }

    #[nolog]
    pub(super) fn take_acp_text(&mut self) -> Option<(String, String)> {
        let (_, row_key, body, _) = self.acp_open_text.take()?;
        self.draft.clear();
        self.draft_order = None;
        self.draft_key = None;
        Some((row_key, body))
    }

    fn new(id: i64, compact: bool) -> Turn {
        Turn {
            id,
            started: Instant::now(),
            admitted_at: Utc::now(),
            serving_account: None,
            account_lane: None,
            serving_provider: String::new(),
            serving_tier: String::new(),
            fast_mode: None,
            limit_signal: false,
            last_event: Instant::now(),
            rows: HashMap::new(),
            tools: HashMap::new(),
            interrupted: false,
            killed: false,
            activity: false,
            opening_mail: Vec::new(),
            input_shape: None,
            alert_turn: None,
            usage: Value::Null,
            context_live: Default::default(),
            token_metrics: Default::default(),
            shell_output: Default::default(),
            model: None,
            draft: String::new(),
            draft_key: None,
            stream_message: String::new(),
            acp_text: None,
            acp_open_text: None,
            acp_last_text_chunk: None,
            acp_text_seq: 0,
            acp_unsaved: Vec::new(),
            acp_thought: None,
            thinking: String::new(),
            partial_serial: 0,
            draft_order: None,
            thinking_order: None,
            tool_writing: super::toolwriting::ToolWriting::default(),
            claude_thinking: Default::default(),
            codex_thinking: Default::default(),
            compact,
            cli_compacted: false,
            post_compact_size: None,
            cards: HashMap::new(),
            manual_reads: HashMap::new(),
            span: tracing::Span::none(),
            codex_turn: None,
            usage_base: None,
            codex_row: None,
            codex_error: None,
            codex_error_extra: Value::Null,
            sound: false,
            muse_error: None,
            muse_quota: None,
            rate_limit: None,
            persistent: false,
            muse_items: HashMap::new(),
            muse_thinking: Default::default(),
            muse_tools: HashMap::new(),
            acp_items: HashMap::new(),
            acp: false,
            agy_acp: false,
            agy_acp_usage: agy_acprt::AgyAcpUsage::default(),
            agy_acp_steer: None,
            agy_acp_cancel_due: None,
            agy_acp_applied_effort: None,
            thinking_off_seen: false,
            codex_runner_hint: false,
            denials: Vec::new(),
            agy_text: HashMap::new(),
            agy_response_seen: false,
            agy_steer: None,
            agy_active_tools: Vec::new(),
            agy_stuck_tool: None,
            agy_hung_auto_resume: false,
            agy_hang_origin_turn: None,
            agy_400_origin_turn: None,
            agy_force_stall_notice: false,
            status_reported: None,
            agy_input_epoch: 0,
            agy_input_delivered_at: None,
            agy_status_for_input: None,
            agy_response_epoch: HashMap::new(),
            agy_open_responses: std::collections::HashSet::new(),
            agy_final_text_after_tools: false,
            exited: false,
            session_ended: false,
            restart: false,
            restart_by: None,
            queued_interrupt: None,
            interrupt_progress: super::interrupt::Progress::default(),
            replay: String::new(),
            user_mention: None,
        }
    }
    /// Shared by the live Claude stream and deterministic stream-path tests.
    #[nolog]
    fn agy_on_input_delivered(&mut self, delivered_at: DateTime<Utc>) {
        self.agy_input_epoch = self.agy_input_epoch.saturating_add(1);
        self.agy_input_delivered_at = Some(match self.agy_input_delivered_at {
            Some(prev) => prev.max(delivered_at),
            None => delivered_at,
        });
        if self.agy_status_for_input.as_ref().is_some_and(|(_, at)| *at < delivered_at) {
            self.agy_status_for_input = None;
        }
        self.agy_final_text_after_tools = false;
        self.agy_open_responses.clear();
        self.agy_text.clear();
        self.acp_open_text = None;
        self.acp_last_text_chunk = None;
        self.draft.clear();
        self.draft_order = None;
        self.draft_key = None;
    }

    #[nolog]
    fn agy_on_status(&mut self, status: String, at: DateTime<Utc>) {
        if self.agy_input_delivered_at.is_none_or(|delivered| at >= delivered) {
            self.agy_status_for_input = Some((status.clone(), at));
        }
        self.status_reported = Some((status, at));
    }

    #[nolog]
    fn agy_on_response_started(&mut self, idx: i64) {
        self.agy_response_epoch.entry(idx).or_insert(self.agy_input_epoch);
        self.agy_final_text_after_tools = false;
        self.agy_open_responses.insert(idx);
    }

    #[nolog]
    fn agy_on_response_done(&mut self, idx: i64, has_nonempty_text: bool) {
        let epoch = *self.agy_response_epoch.entry(idx).or_insert(self.agy_input_epoch);
        self.agy_open_responses.remove(&idx);
        // Text buffered before delivery or a response that started before
        // delivery can never count as the final answer to a newer input.
        if epoch != self.agy_input_epoch {
            return;
        }
        if has_nonempty_text {
            self.agy_final_text_after_tools = self.agy_open_responses.is_empty() && self.agy_text.is_empty();
        } else {
            self.agy_final_text_after_tools = false;
        }
    }

    #[nolog]
    fn agy_on_tool_step(&mut self, tool_name: &str) {
        // `orgtree_status` itself does not invalidate a completed final answer
        // (both `done -> answer -> error` and `answer -> done -> error` soft-end);
        // any non-status tool call after the answer clears completion.
        if agyrt::display_tool_name(tool_name) != "orgtree_status" {
            self.agy_final_text_after_tools = false;
        }
    }

    #[nolog]
    fn observe_claude_thought(&mut self, ev: &Value, now: Instant) {
        self.claude_thinking.observe(ev, now);
        if ev["type"] == "content_block_start"
            && matches!(ev["content_block"]["type"].as_str(), Some("thinking" | "redacted_thinking")) {
            self.thinking.clear();
            self.thinking_order = None;
        }
    }

    #[nolog]
    fn append_claude_thought(&mut self, row: &mut Value, block: &Value, mid: &str, now: Instant) {
        let measured = self.claude_thinking.take(mid, now);
        let secs = super::claude_thinking::reported_seconds(block).or(measured);
        let before = row["content_blocks"].as_array().map_or(0, Vec::len);
        let prior_secs = row["content_blocks"].as_array().and_then(|b| b.last()).and_then(|b| b["think_secs"].as_f64());
        let mut appended = false;
        match block["type"].as_str() {
            Some("thinking") => {
                let cur = row.get("thinking").and_then(Value::as_str).unwrap_or("").to_string();
                let add = block["thinking"].as_str().unwrap_or("");
                if add.is_empty() {
                    row["thinking_sealed"] = json!(true);
                } else {
                    let joined = if cur.is_empty() { add.to_string() } else { format!("{cur}\n\n{add}") };
                    row["thinking"] = json!(convo::clip(&joined, 20_000).0);
                }
                let room = 20_000usize.saturating_sub(cur.chars().count() + if cur.is_empty() { 0 } else { 2 });
                let shown = convo::clip(add, room).0;
                if !shown.is_empty() || add.is_empty() {
                    let start = cur.encode_utf16().count() + if cur.is_empty() { 0 } else { 2 };
                    convo::append_display_block(row, json!({"kind":"thinking", "start":start, "end":start + shown.encode_utf16().count(), "sealed":add.is_empty()}));
                    appended = true;
                }
                self.thinking.clear();
                self.thinking_order = None;
            }
            Some("redacted_thinking") => {
                row["thinking_sealed"] = json!(true);
                convo::append_display_block(row, json!({"kind":"thinking", "sealed":true}));
                appended = true;
                self.thinking.clear();
                self.thinking_order = None;
            }
            _ => {}
        }
        if let Some(blocks) = row["content_blocks"].as_array_mut() {
            if appended {
                // Keep existing consecutive-thought grouping. Every native block
                // in a merged disclosure must have a real measurement.
                let measured = if blocks.len() > before { secs } else { prior_secs.zip(secs).map(|(a,b)| a+b) };
                if let Some(last) = blocks.last_mut().and_then(Value::as_object_mut) {
                    if let Some(secs) = measured { last.insert("think_secs".into(), json!(secs)); }
                    else { last.remove("think_secs"); }
                }
            }
            let mut thoughts = blocks.iter().filter(|b| b["kind"] == "thinking");
            let first = thoughts.next().and_then(|b| b.get("think_secs")).cloned();
            // Legacy readers can use the row-level value only when unambiguous.
            let single = thoughts.next().is_none();
            if let Some(secs) = first.filter(|_| single) { row["think_secs"] = secs; }
            else if let Some(row) = row.as_object_mut() { row.remove("think_secs"); }
        }
    }
}

/// The agent's CLI process: Claude Code, the Codex app-server, Antigravity
/// or the Muse Code host.
enum Proc {
    Claude(ClaudeProc),
    Codex(CodexProc),
    Agy(AgyProc),
    AgyAcp(AgyAcpProc),
    Muse(MuseProc),
    Acp(OpenCodeProc),
}

#[logged]
impl Proc {
    /// An Antigravity process launched on the default sign-in under another
    /// credential stamp than `stamp` (a profile login has its own credential).
    #[nolog]
    fn agy_before(&self, stamp: crate::providers::agy_auth::Stamp) -> bool {
        matches!(self, Proc::Agy(a) if a.primary && a.auth_stamp != stamp)
            || matches!(self, Proc::AgyAcp(a) if a.primary && a.auth_stamp != stamp)
    }

    #[nolog]
    fn process(&self) -> uuid::Uuid {
        match self {
            Proc::Claude(p) => p.process,
            Proc::Codex(p) => p.process,
            Proc::Agy(p) => p.process,
            Proc::AgyAcp(p) => p.process,
            Proc::Muse(p) => p.process,
            Proc::Acp(p) => p.process,
        }
    }

    async fn exit_status(&mut self, reason: &str) -> String {
        match self {
            Proc::Claude(p) => p.exit_status(reason).await,
            Proc::Codex(p) => p.exit_status(reason).await,
            Proc::Agy(p) => p.exit_status(reason).await,
            Proc::AgyAcp(p) => p.exit_status(reason).await,
            Proc::Muse(p) => p.exit_status(reason).await,
            Proc::Acp(p) => p.exit_status(reason).await,
        }
    }

    #[nolog]
    fn alive(&mut self) -> bool {
        match self {
            Proc::Claude(p) => p.alive(),
            Proc::Codex(p) => p.alive(),
            Proc::Agy(p) => p.alive(),
            Proc::AgyAcp(p) => p.alive(),
            Proc::Muse(p) => p.alive(),
            Proc::Acp(p) => p.alive(),
        }
    }

    #[nolog]
    fn pid(&self) -> u32 {
        match self {
            Proc::Claude(p) => p.pid,
            Proc::Codex(p) => p.pid,
            Proc::Agy(p) => p.pid,
            Proc::AgyAcp(p) => p.pid,
            Proc::Muse(p) => p.pid,
            Proc::Acp(p) => p.pid,
        }
    }

    /// The user's session the sign-in helper started it in.
    #[nolog]
    fn hosted_in(&self) -> Option<u32> {
        match self {
            Proc::Claude(p) => p.hosted_in(),
            Proc::Codex(p) => p.hosted_in(),
            Proc::Agy(p) => p.hosted_in(),
            Proc::AgyAcp(p) => p.hosted_in(),
            Proc::Muse(p) => p.hosted_in(),
            Proc::Acp(p) => p.hosted_in(),
        }
    }

    /// The sign-in helper that started it.
    #[nolog]
    fn host(&self) -> Option<crate::runtime::session_host::Host> {
        match self {
            Proc::Claude(p) => p.host(),
            Proc::Codex(p) => p.host(),
            Proc::Agy(p) => p.host(),
            Proc::AgyAcp(p) => p.host(),
            Proc::Muse(p) => p.host(),
            Proc::Acp(p) => p.host(),
        }
    }

    /// Started by the sign-in helper in the operator's signed-in session.
    #[nolog]
    fn hosted(&self) -> bool {
        match self {
            Proc::Claude(p) => p.hosted(),
            Proc::Codex(p) => p.hosted(),
            Proc::Agy(p) => p.hosted(),
            Proc::AgyAcp(p) => p.hosted(),
            Proc::Muse(p) => p.hosted(),
            Proc::Acp(p) => p.hosted(),
        }
    }

    /// Ask the running turn to stop (`codex_turn`: the Codex or Muse turn id).
    fn interrupt(&self, codex_turn: Option<&str>) -> bool {
        match (self, codex_turn) {
            (Proc::Claude(p), _) => p.interrupt(),
            (Proc::Codex(p), Some(t)) => p.interrupt(t),
            (Proc::Muse(p), Some(t)) => p.interrupt(t),
            (Proc::Codex(_) | Proc::Muse(_), None) => false,
            (Proc::Agy(p), _) => p.interrupt(),
            (Proc::AgyAcp(p), _) => p.interrupt(),
            (Proc::Acp(p), _) => p.interrupt(),
        }
    }

    /// A live effort change (Claude only; Codex and Muse take it at the next turn).
    fn set_effort(&self, level: &str) -> bool {
        match self {
            Proc::Claude(p) => p.set_effort(level),
            Proc::Codex(_) | Proc::Agy(_) | Proc::AgyAcp(_) | Proc::Muse(_) | Proc::Acp(_) => false,
        }
    }

    async fn close(&mut self) {
        match self {
            Proc::Claude(p) => p.close().await,
            Proc::Codex(p) => p.close().await,
            Proc::Agy(p) => p.close().await,
            Proc::AgyAcp(p) => p.close().await,
            Proc::Muse(p) => p.close().await,
            Proc::Acp(p) => p.close().await,
        }
    }

    async fn close_with_reason(&mut self, reason: &str) {
        match self {
            Proc::Agy(p) => p.close_with_reason(reason).await,
            Proc::AgyAcp(p) => p.close_with_reason(reason).await,
            other => other.close().await,
        }
    }

    async fn kill(&mut self) {
        match self {
            Proc::Claude(p) => p.kill().await,
            Proc::Codex(p) => p.kill().await,
            Proc::Agy(p) => p.kill().await,
            Proc::AgyAcp(p) => p.kill().await,
            Proc::Muse(p) => p.kill().await,
            Proc::Acp(p) => p.close().await,
        }
    }

    #[nolog]
    fn is_acp(&self) -> bool { matches!(self, Proc::Acp(_)) }

    #[nolog]
    fn is_codex(&self) -> bool {
        matches!(self, Proc::Codex(_))
    }

    #[nolog]
    fn is_agy(&self) -> bool {
        matches!(self, Proc::Agy(_) | Proc::AgyAcp(_))
    }

    #[nolog]
    fn is_agy_acp(&self) -> bool {
        matches!(self, Proc::AgyAcp(_))
    }

    #[nolog]
    fn is_muse(&self) -> bool {
        matches!(self, Proc::Muse(_))
    }
}

#[derive(Clone, Debug)]
struct Fingerprint {
    parts: Vec<(&'static str, String)>,
    instructions: Option<super::next_turn::Instructions>,
    compact_at: Option<f64>,
    /// the digest of the org's shared notes the launch delivers (None: a
    /// fingerprint saved before it existed). Never part of equality: a warm
    /// CLI keeps the copy it started with (coordinator ruling (b),
    /// 2026-10-13); the forecast compares it when a CLI would start.
    org_notes: Option<String>,
}

/// Equal when a warm CLI may serve the launch: every part but the org's
/// shared notes.
impl PartialEq for Fingerprint {
    fn eq(&self, other: &Fingerprint) -> bool {
        self.parts == other.parts
    }
}

/// The fingerprint's parts, in `plan`'s order. `startup` is the digest of the
/// instruction files the CLI reads when it starts (runtime/startup.rs). A
/// fingerprint saved before it existed reads as unknown, never as changed.
const PRINT_PARTS: [&str; 7] = ["system_prompt", "tools", "model", "permission_mode", "folders", "account", "startup"];
/// The org's shared notes, kept beside the parts (`Fingerprint::org_notes`).
const ORG_NOTES_PART: &str = "org_notes";
/// An idle agent re-reads its startup files this often, so an edit shows in
/// its forecast and its parked CLI is replaced before the next turn.
const STARTUP_RECHECK: Duration = Duration::from_secs(20);
/// OpenCode starts in a row without an answer in time that keep an agent's mail
/// waiting; the next one is reported as a failed start.
const SLOW_STARTS: u32 = 3;
/// A refused admission retries after a quarter second, doubling to a minute
/// while refusals repeat: never at once, so none can spin (decision 62).
const ADMIT_RETRY_FIRST: Duration = Duration::from_millis(250);
const ADMIT_RETRY_MAX: Duration = Duration::from_secs(60);

#[nolog] // private launch metadata: never serialize it to a trace
impl Fingerprint {
    fn to_json(&self) -> Value {
        let notes = self.org_notes.iter().map(|v| json!([ORG_NOTES_PART, v]));
        let files = self.instructions.iter().map(|v| json!(["instruction_files", v]));
        let compact = self.compact_at.iter().map(|v| json!(["compact_at", v]));
        json!(self.parts.iter().map(|(k, v)| json!([k, v])).chain(notes).chain(files).chain(compact).collect::<Vec<_>>())
    }

    fn from_json(v: &Value) -> Option<Fingerprint> {
        let all = v.as_array()?;
        let is_notes = |p: &&Value| p.get(0).and_then(Value::as_str) == Some(ORG_NOTES_PART);
        let org_notes = all.iter().find(is_notes).and_then(|p| p.get(1)?.as_str().map(str::to_string));
        let parts = all
            .iter()
            .filter(|p| !is_notes(p) && !matches!(p.get(0).and_then(Value::as_str), Some("instruction_files" | "compact_at")))
            .map(|p| {
                let name = p.get(0)?.as_str()?;
                let k = PRINT_PARTS.iter().find(|n| **n == name)?;
                Some((*k, p.get(1)?.as_str()?.to_string()))
            })
            .collect::<Option<Vec<_>>>()?;
        let instructions = all.iter().find(|p| p.get(0).and_then(Value::as_str) == Some("instruction_files"))
            .and_then(|p| serde_json::from_value(p[1].clone()).ok());
        let compact_at = all.iter().find(|p| p.get(0).and_then(Value::as_str) == Some("compact_at")).and_then(|p| p[1].as_f64());
        (parts.len() == PRINT_PARTS.len()).then_some(Fingerprint { parts, org_notes, instructions, compact_at })
    }

    /// Equal but for the system prompt's TEXT. A resumed Claude session cannot
    /// reload that text (the CLI restores the one it started with), so a warm
    /// CLI serves the launch and the changed sections ride the next turn
    /// (runtime/prompt_sections.rs). Every other part still decides a respawn.
    fn same_but_prompt_text(&self, other: &Fingerprint) -> bool {
        self.parts.len() == other.parts.len()
            && self.parts.iter().zip(other.parts.iter()).all(|(a, b)| a.0 == "system_prompt" || a == b)
    }

    /// Equal except for `model` (used for idle in-place Antigravity ACP model switches).
    fn same_but_model(&self, other: &Fingerprint) -> bool {
        self.parts.len() == other.parts.len()
            && self.parts.iter().zip(other.parts.iter()).all(|(a, b)| a.0 == "model" || a == b)
    }

    fn part(&self, name: &str) -> Option<&str> {
        self.parts.iter().find(|(k, _)| *k == name).map(|(_, v)| v.as_str())
    }

    fn changed(&self, other: &Fingerprint) -> Vec<String> {
        self.parts
            .iter()
            .zip(other.parts.iter())
            .filter(|(a, b)| a.1 != b.1)
            .map(|(a, _)| a.0.to_string())
            .collect()
    }
}

/// A fingerprint part's digest. Not logged: its input is the launch's own
/// material, the granted MCP servers' configuration (environment, headers,
/// arguments that can be credentials) included; the digest is what is kept.
#[nolog]
fn hash(s: &str) -> String {
    // one definition: orgtree_context_inspect matches a session snapshot against this digest
    super::context_inspect::hash12(s)
}

/// Launch, idle recheck and forecast must compare the same startup namespace.
#[nolog]
fn shared_startup_digest(startup_digest: &str, skills: &crate::providers::skills::Registry) -> String {
    hash(&format!("{}|skills:{}", startup_digest, skills.digest))
}


/// The Claude CLI's launch (`Actor::claude_spec`), free of the actor so a
/// replacement's runs off the loop (`start_launch`).
#[logged]
async fn claude_spec_for(engine: &Arc<Engine>, id: i64, org_id: i64, ctx: &Ctx, route: Option<&OrRoute>, plan: &Plan, keepalive: bool) -> Result<(SpawnSpec, Option<String>)> {
    plan.skills.materialize(&engine.cfg.path(""))?;
    let view = engine.accounts.view();
    // an OpenRouter seat bills the stored key: no account, no subscription
    let account = if route.is_some() { None } else { ctx.account.as_deref().and_then(|a| view.get(a).cloned()) };
    let apikey = account.as_ref().map(|a| a.is_apikey()).unwrap_or(false);
    // discovery runs in the background after start; do not race it
    let exe = match engine.providers.claude_path() {
        Some(p) => p,
        None => tokio::task::spawn_blocking(crate::providers::locate_claude)
            .await
            .ok()
            .flatten()
            .map(|(p, _)| p)
            .ok_or_else(|| anyhow!("Claude Code is not installed on this machine"))?,
    };
    std::fs::create_dir_all(&ctx.scratch)?;
    let (identity_file, settings_file, mcp_file) =
        claude::write_launch_files(&ctx.scratch, &plan.identity, &{
            let mut settings = plan.settings.clone();
            if ctx.provider == catalog::CLAUDE && crate::providers::fast_mode::claude_model_in(&engine.catalog, &ctx.model) {
                settings["fastMode"] = json!(ctx.effective["fast_mode"].as_bool().unwrap_or(false));
            }
            settings
        }, &plan.mcp)?;
    // Essential-traffic mode (decision 53): agents share the user's global
    // CLI, so none of them checks for or applies an update mid-run. It also
    // turns off the CLI's server-side feature flags. Those are read from the
    // account's cache instead, the flags the user's own CLI runs with.
    let mut env: Vec<(String, String)> = vec![
        ("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC".into(), "1".into()),
        ("CLAUDE_CODE_GB_DISK_CACHE_WHEN_TELEMETRY_OFF".into(), "1".into()),
        ("ORGTREE_AGENT".into(), ctx.name.clone()),
        // 3.x's name for it: hooks and tools that run inside a CLI tell an
        // orgtree agent by it (the mail hub's SessionStart hook stands down)
        ("ORGTREE_NODE".into(), ctx.name.clone()),
        ("ORGTREE_ORG".into(), ctx.org_slug.clone()),
        // the org's compaction threshold (Org settings › Basic)
        ("CLAUDE_AUTOCOMPACT_PCT_OVERRIDE".into(), format!("{}", (ctx.compact_at * 100.0).round() as i64)),
    ];
    // The identity promises Bash and PowerShell with the terminal switch
    // on. With the feature flags off, the CLI offers PowerShell beside Git
    // Bash only when asked. A keepalive asks too: its tool list must match.
    if ctx.effective["tools"].get("bash").and_then(Value::as_bool).unwrap_or(true) {
        env.push(("CLAUDE_CODE_USE_POWERSHELL_TOOL".into(), "1".into()));
    }
    // a keepalive runs no tool, so it needs no git/GitHub credentials
    if !keepalive {
        env.extend(engine.credential_bridge.environment(engine,id,org_id,ctx.generation));
    }
    let mut env_remove: Vec<String> = vec![
        "ORGTREE_V2_TOKEN".into(),
        "ORGTREE_DATA".into(),
        "ELECTRON_RUN_AS_NODE".into(),
        "ANTHROPIC_API_KEY".into(),
        "ANTHROPIC_AUTH_TOKEN".into(),
        "ANTHROPIC_BASE_URL".into(),
        "CLAUDE_CONFIG_DIR".into(),
        "CLAUDECODE".into(),
        "CLAUDE_CODE_ENTRYPOINT".into(),
    ];
    let local = route.and_then(|r| r.local.as_ref());
    let config_dir = if let Some(_l) = local {
        // its own config folder: no saved login to send to the server, and
        // no user settings whose `env` block would override this launch's
        let dir = engine.cfg.path("profiles").join(LANGSERVER_CLAUDE_CONFIG);
        std::fs::create_dir_all(&dir)?;
        Some(dir.to_string_lossy().to_string())
    } else if route.is_some() {
        None
    } else {
        ctx.account.as_deref().and_then(|acc| view.get(acc).filter(|a| !a.is_apikey()).and_then(|a| a.config_dir.clone()))
    };
    if let Some(l) = local {
        env.extend(crate::langserver::claude_env(l));
        env_remove.extend(crate::langserver::CLAUDE_ENV_REMOVE.iter().map(|v| v.to_string()));
    } else if let Some(r) = &route {
        // OpenRouter's Claude Code recipe: the Anthropic-compatible base, the key
        // as the auth token, ANTHROPIC_API_KEY empty (a set key wins over the
        // token), and every model the CLI could reach for pinned to the hired one
        env.push(("ANTHROPIC_BASE_URL".into(), crate::openrouter::ANTHROPIC_BASE.into()));
        env.push(("ANTHROPIC_AUTH_TOKEN".into(), r.key.clone()));
        env.push(("ANTHROPIC_API_KEY".into(), String::new()));
        for var in [
            "ANTHROPIC_DEFAULT_FABLE_MODEL",
            "ANTHROPIC_DEFAULT_OPUS_MODEL",
            "ANTHROPIC_DEFAULT_SONNET_MODEL",
            "ANTHROPIC_DEFAULT_HAIKU_MODEL",
            "CLAUDE_CODE_SUBAGENT_MODEL",
        ] {
            env.push((var.into(), ctx.model.clone()));
        }
    }
    if apikey {
        let key = ctx.api_key.clone().ok_or_else(|| anyhow!("the API-key account has no key stored"))?;
        if key.starts_with("sk-ant-oat") {
            env.push(("CLAUDE_CODE_OAUTH_TOKEN".into(), key));
        } else {
            env.push(("ANTHROPIC_API_KEY".into(), key));
            env_remove.retain(|k| k != "ANTHROPIC_API_KEY");
        }
    }
    if let Some(dir) = &config_dir {
        env.push(("CLAUDE_CONFIG_DIR".into(), dir.clone()));
        env_remove.retain(|k| k != "CLAUDE_CONFIG_DIR");
    }
    // resume the session where this CLI will look for it
    let mut resume = ctx
        .session_id
        .clone()
        .filter(|_| ctx.session_provider.as_deref().map(|p| p == ctx.provider).unwrap_or(true));
    if let Some(sid) = resume.clone() {
        let others: Vec<String> = view.all().into_iter().filter_map(|a| a.config_dir.clone()).collect();
        if !claude::ensure_session(&ctx.scratch, &sid, config_dir.as_deref(), &others) {
            tracing::warn!(agent = %ctx.name, session = %sid, "session transcript not found; starting a new session");
            resume = None;
        }
    }
    // Launch-time effort applies to every Claude harness tier, including
    // Haiku and OpenRouter; live_effort only controls mid-turn changes.
    // Claude Code's own name for the saved level (`launch_effort`: a level
    // another harness names maps to the nearest one Claude Code takes)
    let effort = Some(crate::providers::launch_effort(&engine, &ctx.tier, &ctx.model, &ctx.effort).0).filter(|e| !e.is_empty());
    let spec = SpawnSpec {
        exe,
        cwd: ctx.scratch.clone(),
        model: ctx.model.clone(),
        permission_mode: ctx.effective["permission_mode"].as_str().unwrap_or("acceptEdits").to_string(),
        effort: effort.clone(),
        identity_file,
        settings_file,
        mcp_file,
        disallowed: plan.disallowed.clone(),
        allowed: plan.allowed.clone(),
        add_dirs: plan.add_dirs.iter().filter(|d| std::path::Path::new(d).exists()).cloned().collect(),
        resume: resume.clone(),
        new_session: uuid::Uuid::new_v4().to_string(),
        env,
        env_remove,
        keepalive,
        // a subscription sign-in of Anthropic's own: its `initialize` answer is that login's model list
        models_login: (route.is_none() && !apikey && ctx.provider == catalog::CLAUDE)
            .then(|| crate::providers::claude_login_key(account.as_ref())),
        // a cache read stays here; ensure_proc places the agent's own CLI
        host: None,
    };
    Ok((spec, config_dir))
}

#[nolog]
fn skill_folders(ctx: &Ctx) -> Vec<PathBuf> {
    skill_roots(&ctx.scratch, &ctx.effective)
}

/// The folders whose skill trees join an agent's registry: its own and every
/// folder it holds, but never a report's working folder held from above
/// (docket superiors-can-read-and-attach-their-descendants-w, review 2026-12-10).
#[nolog]
pub(crate) fn skill_roots(scratch: &std::path::Path, effective: &Value) -> Vec<PathBuf> {
    let mut folders = vec![scratch.to_path_buf()];
    folders.extend(effective["add_dirs"].as_array().into_iter().flatten()
        .filter(|d| !scope::is_report_folder(d))
        .filter_map(|d| d["path"].as_str()).map(PathBuf::from));
    folders
}

/// Use the actual receiving CLI, including custom-provider harness routes.
#[nolog]
fn skill_lane(ctx: &Ctx) -> prompt::Lane {
    if ctx.harness.as_deref() == Some("opencode") { prompt::Lane::OpenCode }
    else if ctx.provider == catalog::OPENAI || ctx.harness.as_deref() == Some("codex-cli") { prompt::Lane::Codex }
    else if ctx.provider == catalog::GOOGLE { prompt::Lane::Antigravity }
    else if ctx.provider == catalog::MUSE { prompt::Lane::Muse }
    else { prompt::Lane::Claude }
}

#[derive(Default)]
struct McpState {
    waiting: bool,
    state: Option<String>,
    reason: Option<String>,
    count: Option<i64>,
    last_turn_count: Option<i64>,
}

struct Actor {
    engine: Arc<Engine>,
    handle: Arc<AgentHandle>,
    org: Arc<OrgHandle>,
    id: i64,
    org_id: i64,
    name: String,
    tx: AgentTx,
    /// `agent:<id>/<name>`: this agent as a log client
    client: String,
    /// the request stray CLI output is logged under (outside any turn)
    span: tracing::Span,
    proc: Option<Proc>,
    proc_skills: Option<crate::providers::skills::retention::Lease>,
    proc_print: Option<Fingerprint>,
    /// the org's shared notes block the running CLI started with: a
    /// keepalive reads that CLI's prefix, not the file as it is now
    proc_notes: Option<String>,
    /// the startup files of the last forecast, and when they were last re-read
    startup_seen: Option<(startup::Inputs, Vec<PathBuf>, prompt::Lane, String)>,
    startup_checked: Instant,
    proc_effort: Option<String>,
    pending_effort: Option<String>,
    parked: bool,
    slot: Option<Slot>,
    waiting_since: Option<DateTime<Utc>>,
    /// a language model server loading this turn's model before its CLI starts (the desk's words)
    loading: Option<String>,
    /// the task that waits for the slot and loads the model first, while one may be loading
    warm_task: Option<tokio::task::AbortHandle>,
    /// a replacement CLI starting off the loop (`launch_idle`), not yet this agent's
    launch: Option<Launch>,
    launch_seq: u64,
    /// the launching CLI's lines, hooks and exit, held until it is installed or dropped
    launch_held: Vec<Envelope>,
    /// the replaced CLI, closing off the loop (`detach_proc`)
    closing: Option<Closing>,
    /// held messages handed back: the loop takes them before its mailbox
    replay: std::collections::VecDeque<Envelope>,
    /// Bounded diagnostic IDs only; the durable mailbox owns the messages.
    followup_mail: Vec<String>,
    turn: Option<Turn>,
    last_interrupt: Value,
    convo: ConvoWriter,
    /// the agent state last recorded in this agent's history, and when it began
    state_hist: state_history::Tracker,
    init: Value,
    last_error: Option<String>,
    /// The last start was held until the user signs in to Windows: what to
    /// tell them. No error; the mail waits and the sign-in wakes the agent.
    sign_in_wait: Option<String>,
    /// the harness the mail waits for, which did not answer in time
    harness_wait: Option<Waiting>,
    /// this agent's starts in a row that got no answer in time
    slow_starts: u32,
    idle_since: Instant,
    keep_until: Option<Instant>,
    /// this actor's incarnation, the first half of `draft_epoch`
    born: String,
    /// `text` frames emitted (streamed text became durable), second half
    text_frames: u64,
    stopping: bool,
    mcp: McpState,
    forecast: Value,
    /// the fingerprint the last completed turn ran with
    sent_print: Option<Fingerprint>,
    /// (when, ttl seconds) of the last turn that read or wrote the cache
    receipt: Option<(DateTime<Utc>, i64)>,
    reconfigured: bool,
    /// Antigravity: true when `AgentMsg::AgyLoginChanged` invalidated the
    /// currently parked/running default-login process. Forbids in-place ACP
    /// reconfigure/reuse so the old-login process is always closed and replaced.
    agy_login_stale: bool,
    /// why the CLI placement last chosen runs in Session 0 (None: it does
    /// not), for the Session 0 badge (`session_notes`)
    placed_why: Option<crate::runtime::session_host::Why>,
    /// the seat counted as unsandboxed when its CLI's placement was last
    /// chosen (`session_host::wanted`), for `session_view`
    bypass_seat: bool,
    /// its preference over the user's sessions, as last loaded or saved
    session_pref: crate::runtime::session_host::Pref,
    /// the session it picked for its next turn (orgtree_session `use`; 0:
    /// Session 0), taken when that turn chooses where its CLI runs
    use_session: Option<u32>,
    /// the Codex launch's (may_write, permission mode, sandbox, hosted by the
    /// sign-in helper), chosen once per launch so its prompt matches its mode
    codex_seat: Option<(bool, String, codexrt::Sandbox, Option<u32>)>,
    activity: Option<(String, Option<String>)>,
    /// the CLI's running session cost at the last result (its counter is cumulative)
    cost_seen: f64,
    /// Antigravity: the private folder its steer hook reads mid-turn mail from
    agy_steer_dir: Option<PathBuf>,
    /// Antigravity ACP: consecutive failed ACP startup counter (latches on stream-json at 3).
    agy_acp_fail_run: u32,
    /// Antigravity ACP: last fallback reason surfaced in desk status.
    agy_acp_fallback_reason: Option<String>,
    /// Antigravity ACP: ensures at most one runtime fallback notice per fallback episode.
    agy_acp_fallback_noticed: bool,
    /// Antigravity ACP: last observed (per-seat override, global setting) pair; toggling either clears the latch.
    agy_acp_last_transport_pref: Option<(Option<String>, &'static str)>,
    /// the usage board last sent in full: (session, material key, its number)
    board_sent: Option<Value>,
    provider: String,
    /// Codex: the thread's latest cumulative token counts
    codex_total: Option<Value>,
    /// the CLI's subagents and background tasks (P33/P39)
    tasks: crate::runtime::tasks::Tasks,
    live_helpers: super::live_helpers::Helpers,
    /// Private first-level helper output; never part of the parent's feed.
    helpers: std::collections::BTreeMap<(i64, String), super::helper_transcript::Transcript>,
    helper_due: Option<Instant>,
    /// Muse: the calls Muse moved to the background, by item id, until their
    /// item settles or their host ends
    muse_bg: HashMap<String, MuseBg>,
    /// Claude: background tasks whose chips are followed, by task id, until
    /// the CLI reports their end or the CLI ends
    claude_bg: HashMap<String, ClaudeBg>,
    /// turns the CLI or Muse host started by itself that Orgtree cancelled
    /// since the last warning about them, and when that warning was
    own_cancels: (u32, Option<Instant>),
    /// a background result reached the CLI while no turn ran: the CLI gives
    /// it to the next turn on this process, which is therefore kept for it
    bg_unread: bool,
    /// Claude: wake notes for results that reached an idle CLI, held back
    /// until the turn the CLI starts by itself for them is cancelled (so the
    /// agent's own turn never races it), or until `bg_wake_due` if none comes
    bg_wake: Vec<String>,
    bg_wake_due: Option<Instant>,
    /// Claude: the lines now arriving belong to a turn the CLI started by
    /// itself, cancelled here, until its result or the next turn's start
    claude_own: bool,
    /// A provider compaction in progress: its desk row's seq and body. Set
    /// only by a harness-reported start, never invented.
    compact_open: Option<(i64, Value)>,
    /// Codex: the compaction item closed the row, so `thread/compacted` adds none
    compact_settled: bool,
    /// wake notes for background results that settled while a turn ran: that
    /// turn took them, unless the CLI starts a turn of its own within
    /// `BG_GRACE` of its end (`bg_grace`), which shows it did not
    bg_in_turn: Vec<String>,
    bg_grace: Option<Instant>,
    /// the process is kept open only for its background work (warming off, or
    /// warming switched off or the idle cap asked it to close): not parked,
    /// so the idle cap neither counts nor evicts it (user 2026-10-14, gap 11)
    held: bool,
    /// waking mail arrived while a turn ran: when (the unread-mail check, P36)
    steer_since: Option<Instant>,
    /// mail whose sender was already told it waits unread (this turn)
    late_told: std::collections::HashSet<i64>,
    /// the running prompt-cache keepalive, if any
    keepalive: Option<Keepalive>,
    /// admissions refused in a row for a configuration change, and when the
    /// next try is due (decision 62)
    admit_refusals: u32,
    /// Mail the last start held back because its sender took it back. Asking for it again at once would only hold
    /// it back again: a row still there goes when the hub tells the next connection of it.
    held_mail: std::collections::HashSet<i64>,
    admit_retry: Option<Instant>,
    /// the message tool call being written, watched for its `metadata`
    /// (typing in Hubchat, `net::typing`)
    typing_probe: Option<TypingProbe>,
    /// the message call to the user being written now (`writing_to_user`, the user's chats)
    to_user: crate::net::typing::ToUser,
}

/// A message tool call's arguments as they stream in, until its `metadata`
/// is whole (typing in Hubchat, 2026-10-13).
struct TypingProbe {
    /// the content block's index in its message
    index: i64,
    /// the call's tool-use id
    call: String,
    buf: String,
    /// done reading: `metadata` seen (or not first, or too long)
    done: bool,
    /// typing was asked for: its block's end stops it
    started: bool,
}

// Opaque to the logging macro: connection internals are never log arguments.
struct Startup {
    connection: deadpool_postgres::Object,
    row: tokio_postgres::Row,
}

/// The instant each durable fact says its state began (a freeze record
/// without an `at`, and an idle that did not end a turn, have none).
struct StateStamps {
    halt_at: Option<DateTime<Utc>>,
    frozen_at: Option<DateTime<Utc>>,
    blocked_at: Option<DateTime<Utc>>,
    inflight_at: Option<DateTime<Utc>>,
}

#[logged]
impl StateStamps {
    #[nolog]
    fn for_state(&self, state: AgentState) -> Option<DateTime<Utc>> {
        match state {
            AgentState::Halted => self.halt_at,
            AgentState::Frozen => self.frozen_at,
            AgentState::Blocked => self.blocked_at,
            AgentState::Active => self.inflight_at,
            AgentState::Idle => None,
        }
    }
}

const STATE_FACTS_SQL: &str =
    "SELECT state, kind, halt, frozen, limit_locked, inflight_at, last_status FROM ot.agents WHERE id = $1";

#[logged]
impl Actor {
    async fn new(engine: Arc<Engine>, handle: Arc<AgentHandle>, startup: Startup) -> Result<Actor> {
        let Startup { connection: client, row } = startup;
        let org = engine.orgs.by_id(handle.org_id).ok_or_else(|| anyhow!("organization not open"))?;
        let convo = ConvoWriter::load(&client, handle.id).await?;
        let state_hist = Self::state_seed(&client, handle.id).await;
        drop(client);
        let tier: String = row.get(2);
        let name: String = row.get(0);
        // the last turn's cache receipt and prompt fingerprint, kept across restarts
        let stored: Option<Value> = row.get(3);
        let receipt = stored.as_ref().and_then(|r| {
            Some((r["at"].as_str().and_then(crate::util::parse_ts)?, r["ttl"].as_i64()?))
        });
        let sent_print = stored.as_ref().and_then(|r| Fingerprint::from_json(&r["print"]));
        let client = crate::trace::agent_client(handle.id, &name);
        let provider = engine.catalog.provider_of(&tier).to_string();
        Ok(Actor {
            span: crate::trace::request(&client),
            client,
            tx: handle.tx.clone(),
            id: handle.id,
            org_id: handle.org_id,
            born: format!("{}.{}", engine.boot.id, crate::util::random_hex(3)),
            engine,
            handle,
            org,
            name,
            proc: None,
            proc_print: None,
            proc_notes: None,
            proc_skills: None,
            startup_seen: None,
            startup_checked: Instant::now(),
            proc_effort: None,
            pending_effort: None,
            parked: false,
            slot: None,
            waiting_since: None,
            loading: None,
            warm_task: None,
            launch: None,
            closing: None,
            launch_seq: 0,
            launch_held: Vec::new(),
            replay: std::collections::VecDeque::new(),
            followup_mail: Vec::new(),
            turn: None,
            last_interrupt: Value::Null,
            convo,
            state_hist,
            init: Value::Null,
            last_error: None,
            sign_in_wait: None,
            harness_wait: None,
            slow_starts: 0,
            idle_since: Instant::now(),
            keep_until: None,
            text_frames: 0,
            stopping: false,
            mcp: McpState::default(),
            forecast: Value::Null,
            sent_print,
            receipt,
            reconfigured: false,
            agy_login_stale: false,
            placed_why: None,
            bypass_seat: false,
            session_pref: crate::runtime::session_host::Pref::SignedIn,
            use_session: None,
            codex_seat: None,
            activity: None,
            cost_seen: row.get(1),
            agy_steer_dir: None,
            agy_acp_fail_run: 0,
            agy_acp_fallback_reason: None,
            agy_acp_fallback_noticed: false,
            agy_acp_last_transport_pref: None,
            board_sent: None,
            provider,
            codex_total: None,
            tasks: Default::default(),
            helpers: Default::default(),
            live_helpers: Default::default(),
            helper_due: None,
            muse_bg: HashMap::new(),
            claude_bg: HashMap::new(),
            own_cancels: (0, None),
            bg_unread: false,
            bg_wake: Vec::new(),
            bg_wake_due: None,
            claude_own: false,
            compact_open: None,
            compact_settled: false,
            bg_in_turn: Vec::new(),
            bg_grace: None,
            held: false,
            steer_since: None,
            late_told: Default::default(),
            keepalive: None,
            admit_refusals: 0,
            held_mail: Default::default(),
            admit_retry: None,
            typing_probe: None,
            to_user: Default::default(),
        })
    }

    /// The facts a state-history reading is taken from, and their stamps.
    #[nolog]
    fn state_facts(row: &tokio_postgres::Row, turn_running: bool) -> (state_history::Facts, StateStamps) {
        let halt: Option<Value> = row.get(2);
        let frozen: Option<Value> = row.get(3);
        let inflight_at: Option<DateTime<Utc>> = row.get(5);
        let last_status: Option<Value> = row.get(6);
        let stamp = |v: &Option<Value>| v.as_ref().and_then(|v| v["at"].as_str()).and_then(crate::util::parse_ts);
        let stamps = StateStamps {
            halt_at: stamp(&halt),
            frozen_at: stamp(&frozen),
            blocked_at: stamp(&last_status),
            inflight_at,
        };
        let facts = state_history::Facts {
            live: row.get::<_, String>(0) == "live" && row.get::<_, String>(1) == "agent",
            halted: halt.is_some(),
            frozen,
            limit_locked: row.get(4),
            active: turn_running || inflight_at.is_some(),
            reported: last_status.as_ref().and_then(|v| v["status"].as_str().map(str::to_string)),
        };
        (facts, stamps)
    }

    /// Where recording resumes from when an actor starts: the newest state
    /// row when the history has one; on an agent with none (it predates
    /// state history), the durable facts' own state and stamp, so the
    /// first row it ever gets still ends a span of about the right length.
    /// A failed read starts from nothing rather than blocking the actor.
    async fn state_seed(client: &tokio_postgres::Client, agent_id: i64) -> state_history::Tracker {
        if let Ok(Some(row)) = client.query_opt(
            "SELECT body->>'state', body->>'ts' FROM ot.convo WHERE agent_id = $1 AND body->>'kind' = 'state' ORDER BY seq DESC LIMIT 1",
            &[&agent_id]).await {
            if let Some(state) = row.get::<_, Option<String>>(0).and_then(|s| AgentState::parse(&s)) {
                return state_history::Tracker::seeded(state,
                    row.get::<_, Option<String>>(1).and_then(|t| crate::util::parse_ts(&t)));
            }
        }
        let Ok(Some(row)) = client.query_opt(STATE_FACTS_SQL, &[&agent_id]).await else {
            return state_history::Tracker::default();
        };
        let (facts, stamps) = Self::state_facts(&row, false);
        let Some(cur) = state_history::effective(&facts) else {
            return state_history::Tracker::default();
        };
        let since = match cur {
            AgentState::Idle => client.query_opt(
                "SELECT max(ended_at) FROM ot.turns WHERE agent_id = $1", &[&agent_id]).await
                .ok().flatten().and_then(|r| r.get::<_, Option<DateTime<Utc>>>(0)),
            other => stamps.for_state(other),
        };
        state_history::Tracker::seeded(cur, since)
    }

    /// Record this agent's state change in its history, if the effective
    /// state changed. `at` is when the change happened; None reconciles
    /// against the facts' own stamps (an actor starting again). The actor
    /// is the only writer of the row, so changes made outside it arrive
    /// as `AgentMsg::StateNote` and land here. A failure is logged and the
    /// recorded state stays behind, so a later note still writes the row.
    async fn note_state(&mut self, at: Option<DateTime<Utc>>) {
        if let Err(e) = self.note_state_inner(at).await {
            tracing::warn!(agent = %self.name, error = %format!("{e:#}"), "the state change could not be recorded in the agent's history");
        }
    }

    async fn note_state_inner(&mut self, at: Option<DateTime<Utc>>) -> Result<()> {
        let client = self.engine.db.get().await?;
        let Some(row) = client.query_opt(STATE_FACTS_SQL, &[&self.id]).await? else { return Ok(()) };
        let (facts, stamps) = Self::state_facts(&row, self.turn.is_some());
        let Some(next) = state_history::effective(&facts) else { return Ok(()) };
        if self.state_hist.state == Some(next) {
            return Ok(());
        }
        // rows stay in time order: a stamp older than the recorded state's
        // own start (a fact that changed again before its note was read)
        // begins the new state no earlier than that start
        let at = at.or_else(|| stamps.for_state(next)).unwrap_or_else(Utc::now);
        let at = match self.state_hist.since {
            Some(since) if at < since => since,
            _ => at,
        };
        let mut tracker = self.state_hist.clone();
        let Some(t) = tracker.transition(next, at) else { return Ok(()) };
        self.convo.append(&client, state_history::row(&t)).await?;
        self.state_hist = tracker;
        self.changed(vec![Change::History(self.id)]);
        Ok(())
    }

    async fn run(mut self, mut rx: mpsc::UnboundedReceiver<Envelope>) {
        boxed(|| self.update_forecast()).await;
        self.publish();
        // a state change nobody could record while no actor ran is caught here
        self.note_state(None).await;
        loop {
            let deadline = self.next_deadline();
            let next = match self.replay.pop_front() {
                Some(env) => Some(Some(env)),
                None => tokio::select! {
                    msg = rx.recv() => Some(msg),
                    _ = sleep_until(deadline) => None,
                },
            };
            match next {
                Some(msg) => {
                    let Some(env) = msg else { break };
                    if self.holds(&env) {
                        self.launch_held.push(env);
                        continue;
                    }
                    let res = match env.msg {
                        // a keepalive's CLI is not the agent's: its lines end the keepalive
                        AgentMsg::Claude(process, v) if self.keepalive.as_ref().map(|k| k.process) == Some(process) => {
                            let span = self.span.clone();
                            tracing::Instrument::instrument(boxed(|| self.on_keepalive_event(v)), span).await;
                            Ok(())
                        }
                        // the CLI's stream runs under its turn's request
                        AgentMsg::Claude(process, v) => {
                            if !self.owns_process(process) { continue; }
                            let span = self.turn.as_ref().map(|t| t.span.clone()).unwrap_or_else(|| self.span.clone());
                            tracing::Instrument::instrument(boxed(|| self.handle_msg(AgentMsg::Claude(process, v))), span).await
                        }
                        AgentMsg::Codex(process, v) => {
                            if !self.owns_process(process) { continue; }
                            let span = self.turn.as_ref().map(|t| t.span.clone()).unwrap_or_else(|| self.span.clone());
                            tracing::Instrument::instrument(boxed(|| self.handle_msg(AgentMsg::Codex(process, v))), span).await
                        }
                        AgentMsg::Agy(process, v) => {
                            if !self.owns_process(process) { continue; }
                            let span = self.turn.as_ref().map(|t| t.span.clone()).unwrap_or_else(|| self.span.clone());
                            tracing::Instrument::instrument(boxed(|| self.handle_msg(AgentMsg::Agy(process, v))), span).await
                        }
                        AgentMsg::AgyAcp(process, ev) => {
                            if !self.owns_process(process) { continue; }
                            let span = self.turn.as_ref().map(|t| t.span.clone()).unwrap_or_else(|| self.span.clone());
                            tracing::Instrument::instrument(boxed(|| self.handle_msg(AgentMsg::AgyAcp(process, ev))), span).await
                        }
                        AgentMsg::Acp(process, v) => {
                            if !self.owns_process(process) { continue; }
                            let span = self.turn.as_ref().map(|t| t.span.clone()).unwrap_or_else(|| self.span.clone());
                            tracing::Instrument::instrument(boxed(|| self.handle_msg(AgentMsg::Acp(process, v))), span).await
                        }
                        AgentMsg::Muse(process, v) => {
                            if !self.owns_process(process) { continue; }
                            let span = self.turn.as_ref().map(|t| t.span.clone()).unwrap_or_else(|| self.span.clone());
                            tracing::Instrument::instrument(boxed(|| self.handle_msg(AgentMsg::Muse(process, v))), span).await
                        }
                        // every other message is a request of its own, caused by its sender's
                        other => {
                            let span = crate::trace::request_from(&self.client, env.cause.as_deref());
                            tracing::Instrument::instrument(boxed(|| self.handle_msg(other)), span).await
                        }
                    };
                    if let Err(e) = res {
                        tracing::warn!(agent = %self.name, error = %format!("{e:#}"), "agent actor error");
                        self.last_error = Some(format!("{e:#}"));
                        self.publish();
                    }
                }
                None => {
                    let span = crate::trace::request(&self.client);
                    if let Err(e) = tracing::Instrument::instrument(boxed(|| self.on_timer()), span).await {
                        tracing::warn!(agent = %self.name, error = %format!("{e:#}"), "agent timer error");
                    }
                }
            }
            if let Err(e) = self.acknowledge_opening().await {
                tracing::warn!(agent = %self.name, error = %format!("{e:#}"), "opening mail acknowledgement will retry");
            }
            self.observe_live_context();
            if self.stopping {
                break;
            }
            // never with work queued: a closed queue drops what it holds
            if self.dormant() && self.idle_since.elapsed() > ACTOR_IDLE_EXIT && self.replay.is_empty() && rx.is_empty() {
                break;
            }
        }
        rx.close();
        if !self.stopping {
            // a message sent just before the close goes to the agent's next
            // actor (`actor` starts one for a closed queue), not nowhere
            let late: Vec<Envelope> = std::iter::from_fn(|| rx.try_recv().ok()).collect();
            if !late.is_empty() {
                tracing::info!(agent = %self.name, count = late.len(), "actor idle exit: queued messages go to the next actor");
                let next = super::actor(&self.engine, self.org_id, self.id);
                for env in late {
                    let _ = next.tx.send(env);
                }
            }
        }
        self.drop_launch();
        boxed(|| self.close_proc()).await;
        if !self.stopping {
            self.publish_idle();
        }
    }

    #[nolog]
    fn dormant(&self) -> bool {
        // a replacement CLI starting off the loop is this actor's to install
        // (alpha.4: the idle exit right after a reconfigure cancelled it)
        self.turn.is_none() && self.proc.is_none() && self.slot.is_none() && self.waiting_since.is_none() && self.keepalive.is_none()
            && self.launch.is_none()
            && self.admit_retry.is_none()
    }

    /// One acknowledgement at the first positive activity boundary, not at
    /// admission. A launch that fails before producing anything stays replayable.
    #[nolog] // checked on every stream event; the rare DB acknowledgement logs
    async fn acknowledge_opening(&mut self) -> Result<()> {
        let Some(t) = self.turn.as_ref().filter(|t| t.activity && !t.opening_mail.is_empty()) else { return Ok(()) };
        let client = self.engine.db.get().await?;
        let delivered = crate::domain::mail::acknowledge(&self.engine, &client, self.id, t.id, &t.opening_mail).await?;
        crate::runtime::watchdogs::events::mail_delivered(&self.engine,self.org_id,self.id,delivered);
        if let Some(t) = self.turn.as_mut() { t.opening_mail.clear(); }
        self.changed(vec![Change::Mailbox(self.id)]);
        Ok(())
    }

    #[nolog]
    fn next_deadline(&self) -> tokio::time::Instant {
        let now = Instant::now();
        let mut d = now + Duration::from_secs(30);
        if let Some(at) = self.helper_due { d = d.min(at); }
        if let Some(k) = self.keep_until {
            d = d.min(k);
        }
        if let Some(t) = &self.turn {
            for at in [t.context_live.due, t.token_metrics.due, t.shell_output.due, t.agy_acp_cancel_due].into_iter().flatten() { d = d.min(at); }
            let (idle_limit, total) = turn_limits(self.engine.settings.turn_idle_s(), self.engine.settings.turn_timeout_s(), t.persistent);
            let idle_limit = idle_limit.min(86_400 * 365);
            if idle_limit > 0 {
                d = d.min(t.last_event + Duration::from_secs(idle_limit));
            }
            if t.serving_provider == catalog::GOOGLE {
                for tool in &t.agy_active_tools {
                    if let Some(ceil) = agyrt::bounded_tool_ceiling_s(&tool.name, idle_limit) {
                        d = d.min(tool.started + Duration::from_secs(ceil));
                    }
                }
            }
            let total = total.min(86_400 * 365);
            if total > 0 {
                d = d.min(t.started + Duration::from_secs(total));
            }
        }
        if let (Some(_), Some(s)) = (&self.turn, self.steer_since) {
            d = d.min(s + recovery::steer_late_after());
        }
        if let Some(k) = &self.keepalive {
            d = d.min(k.started + Duration::from_secs(keepalive::TIMEOUT_S));
        }
        // an absolute time, so a steady stream of other messages cannot keep
        // pushing the idle startup-file check back (decision 61)
        if self.turn.is_none() && self.keepalive.is_none() && self.startup_seen.is_some() {
            d = d.min(self.startup_checked + STARTUP_RECHECK);
        }
        if let Some(at) = self.admit_retry {
            d = d.min(at);
        }
        for at in [self.bg_wake_due, self.bg_grace].into_iter().flatten() {
            d = d.min(at);
        }
        if self.dormant() {
            d = d.min(self.idle_since + ACTOR_IDLE_EXIT + Duration::from_millis(50));
        }
        tokio::time::Instant::from_std(d.max(now))
    }

    #[nolog]
    async fn on_timer(&mut self) -> Result<()> {
        if self.turn.as_mut().is_some_and(|t| t.shell_output.flush(Instant::now())) {
            let output=self.turn.as_ref().map(|t|t.shell_output.frame(&iso(t.admitted_at))).unwrap_or(Value::Null);
            self.org.emit_agent(self.id,json!({"type":"node_stream","node":self.name,"kind":"shell_output","text":"","shell_output":output}));
            self.publish();
        }
        if self.turn.as_mut().is_some_and(|t| t.context_live.flush(Instant::now())) { self.publish(); }
        if self.turn.as_ref().is_some_and(|t| t.token_metrics.due.is_some_and(|at| at <= Instant::now())) {
            self.flush_output_counts().await;
        }
        if self.helper_due.is_some_and(|at| Instant::now() >= at) {
            self.flush_helpers().await;
        }
        if self.keepalive.as_ref().is_some_and(|k| k.started.elapsed() >= Duration::from_secs(keepalive::TIMEOUT_S)) {
            self.end_keepalive(KeepaliveEnd::Failed("the keepalive timed out (its CLI was killed)")).await;
        }
        // an idle agent's startup files (decision 61): after an edit its
        // forecast says so and its parked CLI is replaced now, resuming the
        // same session. A running turn is never touched; its next turn
        // respawns through the fingerprint instead.
        if self.turn.is_none() && self.keepalive.is_none() && self.startup_checked.elapsed() >= STARTUP_RECHECK {
            self.startup_checked = Instant::now();
            if let Some((inputs, folders, lane, seen)) = self.startup_seen.clone() {
                let skills = crate::providers::skills::for_agent(&self.engine.providers.skills_registry(), &folders).for_startup(lane, &inputs);
                let now = shared_startup_digest(&startup::digest(&inputs), &skills);
                // stale against what the parked CLI was LAUNCHED with, which
                // an edit during the last turn leaves behind the forecast's
                let stale = self.proc.is_some() && self.proc_print.as_ref().and_then(|p| p.part("startup")) != Some(now.as_str());
                if now != seen || stale {
                    self.reconfigured |= stale;
                    self.update_forecast().await;
                    // a process kept open for its background work is not
                    // replaced for an edit, which would end that work: the
                    // next turn still starts a fresh one (decision 61), and it
                    // closes once the work is over
                    if !self.held {
                        self.replace_idle_process().await;
                    }
                    self.publish();
                }
            }
        }
        if let Some(k) = self.keep_until {
            if Instant::now() >= k && self.turn.is_none() {
                self.keep_until = None;
                self.close_proc().await;
                self.update_forecast().await;
                self.publish();
            }
        }
        if self.bg_wake_due.is_some_and(|due| Instant::now() >= due) {
            // the CLI started no turn of its own for these results: wake the agent anyway
            self.send_held_wakes().await;
        }
        if self.bg_grace.is_some_and(|g| Instant::now() >= g) {
            // no turn of the CLI's own followed: the turn they settled in took them
            self.bg_grace = None;
            self.bg_in_turn.clear();
            self.release_held().await;
        }
        if self.turn.as_ref().is_some_and(|t| t.agy_acp_cancel_due.is_some_and(|at| Instant::now() >= at)) {
            self.agy_acp_cancel_timeout().await?;
        }
        let agy_tool_hung = self.turn.as_ref().and_then(|t| {
            if t.serving_provider != catalog::GOOGLE {
                return None;
            }
            let idle_limit = self.engine.settings.turn_idle_s();
            t.agy_active_tools.iter().find_map(|tool| {
                let ceil = agyrt::bounded_tool_ceiling_s(&tool.name, idle_limit)?;
                let waited = tool.started.elapsed().as_secs();
                (waited >= ceil).then(|| (tool.name.clone(), tool.started_at, waited))
            })
        });
        let (silent, over) = self.turn.as_ref().map_or((false, false), |t| {
            // a model the login's own list lacks is offered anyway (Hydrogen): its silence ends soon
            let (idle_limit, total) = turn_limits(self.engine.settings.turn_idle_s(), self.engine.settings.turn_timeout_s(), t.persistent);
            let idle_limit = match idle_limit {
                limit if self.agy_model_listed(t) == Some(false) => agyrt::unlisted_idle_s(limit),
                limit => limit,
            };
            (idle_limit > 0 && t.last_event.elapsed() >= Duration::from_secs(idle_limit),
             total > 0 && t.started.elapsed() >= Duration::from_secs(total))
        });
        // a Muse turn whose silence is a tool call's: that call ends alone and
        // the turn goes on (user 2026-10-13); the total ceiling still ends it
        let silent = silent && (over || !self.stop_silent_muse_tools().await);
        let expired = if silent {
            Some("the turn produced nothing for too long and was stopped")
        } else if over {
            Some("the turn ran past its time limit and was stopped")
        } else {
            None
        };
        if self.turn.is_some()
            && self.steer_since.map(|s| s.elapsed() >= recovery::steer_late_after()).unwrap_or(false)
        {
            self.steer_late().await;
        }
        if let Some((tool_name, since, waited)) = agy_tool_hung {
            let since_iso = iso(since);
            let turn_id = self.turn.as_ref().map(|t| t.id).unwrap_or(0);
            let origin_turn_id = self.turn.as_ref()
                .and_then(|t| t.agy_hang_origin_turn)
                .unwrap_or(turn_id);
            let door_str = format!("stuck in tool {tool_name} since {since_iso}");
            let close_reason = format!("Antigravity {door_str}");
            if let Some(t) = self.turn.as_mut() {
                t.killed = true;
                t.agy_stuck_tool = Some((tool_name.clone(), since, waited));
                t.agy_hung_auto_resume = false;
                t.agy_force_stall_notice = false;
            }
            self.close_proc_with_reason(&close_reason).await;
            let plan = recovery::plan_agy_tool_hang_resume(
                self.stopping,
                || recovery::agy_tool_hang_reserve(&self.engine, self.id, origin_turn_id, &tool_name),
                || crate::domain::runtime_notices::agy_tool_hang_resume(
                    &self.engine, self.org_id, self.id, origin_turn_id, &tool_name, &since_iso, waited,
                ),
                || crate::domain::runtime_notices::agy_tool_hang_resume_reconcile(
                    &self.engine, self.org_id, self.id, origin_turn_id,
                ),
            ).await;
            let auto_resume = matches!(plan, recovery::AgyHangResumePlan::Resumed);
            let force_stall_notice = matches!(plan, recovery::AgyHangResumePlan::Failed(_));
            if let Some(t) = self.turn.as_mut() {
                t.agy_hung_auto_resume = auto_resume;
                t.agy_force_stall_notice = force_stall_notice;
            }
            let why = match &plan {
                recovery::AgyHangResumePlan::Resumed => {
                    format!("{door_str}: tool produced no output for {waited}s and was stopped; queued one automatic resume")
                }
                recovery::AgyHangResumePlan::AlreadyUsed => {
                    format!("{door_str}: tool hung again after automatic resume (no output for {waited}s; stopping without a third attempt)")
                }
                recovery::AgyHangResumePlan::Stopping => {
                    format!("{door_str}: tool produced no output for {waited}s and was stopped")
                }
                recovery::AgyHangResumePlan::Failed(reason) => {
                    tracing::warn!(agent = %self.name, tool = %tool_name, %reason, "hung-tool automatic resume failed; reporting stall to superior");
                    format!("{door_str}: tool produced no output for {waited}s and was stopped; automatic resume failed ({reason})")
                }
            };
            tracing::warn!(agent = %self.name, tool = %tool_name, since = %since_iso, waited, auto_resume, "ending turn");
            self.end_turn(Some(why), Value::Null).await?;
        } else if let Some(why) = expired {
            let agy_active = self.turn.as_ref()
                .filter(|t| t.serving_provider == catalog::GOOGLE)
                .and_then(|t| t.agy_active_tools.first())
                .map(|a| (a.name.clone(), a.started_at, a.started.elapsed().as_secs()));
            let is_agy = self.turn.as_ref().is_some_and(|t| t.serving_provider == catalog::GOOGLE);
            let why = if let Some((ref tool_name, since, waited)) = agy_active {
                format!("stuck in tool {tool_name} since {}: {why} (no output for {waited}s)", iso(since))
            } else {
                why.to_string()
            };
            tracing::warn!(agent = %self.name, %why, "ending turn");
            if let Some(t) = self.turn.as_mut() {
                t.killed = true;
                t.agy_stuck_tool = agy_active;
            }
            if is_agy {
                let reason = format!("Antigravity turn timeout: {}", gist(&why, 120));
                self.close_proc_with_reason(&reason).await;
            } else {
                self.kill_proc().await;
            }
            self.end_turn(Some(why), Value::Null).await?;
        }
        if self.admit_retry.is_some_and(|at| Instant::now() >= at) {
            self.admit_retry = None;
            self.on_wake().await?;
        }
        Ok(())
    }

    /// What the user's own Antigravity login lists about this turn's Gemini model: None for other providers,
    /// Claude through Antigravity, a registered account's own login, and while no list is confirmed.
    #[nolog]
    fn agy_model_listed(&self, t: &Turn) -> Option<bool> {
        if t.serving_provider != catalog::GOOGLE || self.engine.catalog.antigravity_claude(&t.serving_tier)
            || t.serving_account.as_deref().is_some_and(|a| a != "primary") {
            return None;
        }
        crate::providers::agy_lists(&self.engine, &self.engine.catalog.tier(&t.serving_tier)?.model)
    }

    /// The turn went silent. When it is a Muse turn waiting on tool calls,
    /// the silence is theirs: each call in flight is stopped by itself (MSP
    /// `task/stop`: its item settles `cancelled` and the model gets that
    /// result), a note naming the limit going into the turn first
    /// (`turn/steer`, measured on Muse 1.4.6 to reach the model with the
    /// call's result), and the silence clock restarts. False, so the turn
    /// ends as before, when the silence is the model's (no call in flight,
    /// or only work Muse moved to the background) or a call Orgtree already
    /// stopped is still in flight a whole limit later.
    async fn stop_silent_muse_tools(&mut self) -> bool {
        let limit = self.engine.settings.turn_idle_s();
        let (turn_id, calls, names) = {
            let Some(t) = self.turn.as_ref() else { return false };
            let Some(turn_id) = t.codex_turn.clone() else { return false };
            let Some(calls) = muse_silent_calls(&t.muse_tools) else {
                if t.muse_tools.values().any(|c| !c.background && c.stop_asked.is_some()) {
                    tracing::warn!(agent = %self.name, "a Muse tool call Orgtree stopped is still running a whole silence limit later; ending the turn");
                }
                return false;
            };
            let names: Vec<String> = calls.iter().map(|id| t.muse_tools[id].name.clone()).collect();
            (turn_id, calls, names)
        };
        let Some(Proc::Muse(m)) = self.proc.as_ref() else { return false };
        tracing::warn!(agent = %self.name, tools = ?names, limit_s = limit, "stopping Muse tool calls that passed the silence limit; the turn goes on");
        if let Err(e) = m.steer_within(&turn_id, &muse_silence_note(&names, limit), Duration::from_secs(10)).await {
            tracing::warn!(agent = %self.name, error = %format!("{e:#}"), "the silence note did not reach the Muse turn");
        }
        for id in &calls {
            if let Err(e) = m.stop_task(id).await {
                tracing::warn!(agent = %self.name, task = %id, error = %format!("{e:#}"), "the Muse host did not take the stop");
            }
        }
        let now = Instant::now();
        if let Some(t) = self.turn.as_mut() {
            for id in &calls {
                if let Some(c) = t.muse_tools.get_mut(id) {
                    c.stop_asked = Some((now, limit));
                }
            }
            t.last_event = now;
        }
        true
    }

    async fn handle_msg(&mut self, msg: AgentMsg) -> Result<()> {
        match msg {
            AgentMsg::Wake => {
                if self.turn.is_some() && self.steer_since.is_none() {
                    self.steer_since = Some(Instant::now());
                }
                boxed(|| self.on_wake()).await?
            }
            AgentMsg::Notice => {
                if self.turn.is_some() && !self.stopping {
                    boxed(|| self.on_notice()).await?;
                }
            }
            AgentMsg::WakeIdle(reply) => {
                let idle = !self.stopping && self.turn.is_none() && self.waiting_since.is_none() && self.slot.is_none()
                    && self.keepalive.is_none();
                if idle {
                    boxed(|| self.on_wake()).await?;
                }
                let _ = reply.send(idle && self.waiting_since.is_some());
            }
            AgentMsg::CacheKeepalive => boxed(|| self.start_keepalive()).await?,
            AgentMsg::Slot(slot) => boxed(|| self.on_slot(slot)).await?,
            AgentMsg::Loading(what) => {
                self.loading = what;
                self.publish();
            }
            AgentMsg::WarmFailed(slot, why) => boxed(|| self.on_warm_failed(slot, why)).await?,
            AgentMsg::Claude(process, v) => {
                if self.owns_process(process) { self.track_claude_interrupt(&v); boxed(|| self.on_claude(v)).await?; }
            }
            AgentMsg::Codex(process, v) => {
                if self.owns_process(process) {
                    let id=self.turn.as_ref().and_then(|t|t.codex_turn.clone());
                    let boundary=self.track_interrupt(super::interrupt::codex(&v,id.as_deref()));
                    boxed(|| self.on_codex(v)).await?;
                    if boundary {self.apply_queued_interrupt();}
                }
            }
            AgentMsg::Agy(process, v) => {
                if self.owns_process(process) { self.track_agy_interrupt(&v); boxed(|| self.on_agy(v)).await?; }
            }
            AgentMsg::AgyAcp(process, ev) => {
                if self.owns_process(process) {
                    let id = self.turn.as_ref().and_then(|t| t.codex_turn.clone());
                    let boundary = self.track_interrupt(super::interrupt::agy_acp(&ev, id.as_deref()));
                    boxed(|| self.on_agy_acp(ev)).await?;
                    if boundary { self.apply_queued_interrupt(); }
                }
            }
            AgentMsg::Acp(process, v) => {
                if self.owns_process(process) {
                    let id=self.turn.as_ref().and_then(|t|t.codex_turn.clone());
                    let boundary=self.track_interrupt(super::interrupt::acp(&v,id.as_deref()));
                    boxed(|| self.on_acp(v)).await?;
                    if boundary {self.apply_queued_interrupt();}
                }
            }
            AgentMsg::Muse(process, v) => {
                if self.owns_process(process) {
                    let id=self.turn.as_ref().and_then(|t|t.codex_turn.clone());
                    let boundary=self.track_interrupt(super::interrupt::muse(&v,id.as_deref()));
                    boxed(|| self.on_muse(v)).await?;
                    if boundary {self.apply_queued_interrupt();}
                }
            }
            AgentMsg::Hook { process, input, reply } => {
                if !self.owns_process(process) {let _=reply.send(json!({}));return Ok(());}
                if input["hook_event_name"]=="PostToolUse" {
                    self.track_interrupt(input["tool_use_id"].as_str().map(|id|(id,true)));
                    if self.held_interrupt() {let _=reply.send(json!({}));return Ok(());}
                }
                let out = match boxed(|| self.on_hook(&input)).await {
                    Ok(v) => v,
                    Err(e) => {
                        tracing::warn!(agent = %self.name, error = %format!("{e:#}"), "mail hook failed");
                        json!({})
                    }
                };
                let _ = reply.send(out);
            }
            AgentMsg::OpenCodeMail {owner,input,reply} => {
                let out=boxed(|| self.on_opencode_mail(owner,input)).await.unwrap_or_else(|_| {
                    tracing::warn!(agent=self.id,"OpenCode mail hook unavailable; custody retained");
                    json!({"protocol":1,"batch":null,"acknowledged":false})
                });
                let _=reply.send(out);
            }
            AgentMsg::ProcExited { process, reason } => boxed(|| self.on_exit(process, &reason)).await?,
            AgentMsg::Session { pref, use_id, reply } => {
                if let Some(p) = pref {
                    self.session_pref = p;
                }
                if use_id.is_some() {
                    self.use_session = use_id;
                }
                let _ = reply.send(self.session_view());
            }
            AgentMsg::InterruptFromAgent { caller, restart, queued, reply } => {
                if reply.is_closed() {return Ok(());}
                let out=boxed(||self.interrupt_from_agent(&caller,restart,queued)).await
                    .unwrap_or_else(|e|json!({"interrupted":false,"reason":format!("{e:#}")}));
                let _=reply.send(out);
            }
            AgentMsg::InterruptBoundary { process, reply } => {
                let applied=self.owns_process(process) && self.held_interrupt();
                let _=reply.send(json!({"interrupted":applied}));
            }
            AgentMsg::Interrupt(reply) => {
                let r = if self.turn.is_some() {
                    if let Some(t) = self.turn.as_mut() {
                        t.interrupted = true;
                        t.shell_output.clear();
                    }
                    let codex_turn = self.turn.as_ref().and_then(|t| t.codex_turn.clone());
                    let sent = self.proc.as_ref().map(|p| p.interrupt(codex_turn.as_deref())).unwrap_or(false);
                    if sent {
                        if self.proc.as_ref().is_some_and(Proc::is_agy_acp) {
                            if let Some(t) = self.turn.as_mut() {
                                t.agy_acp_cancel_due = Some(Instant::now() + agy_acprt::cancel_grace());
                            }
                        }
                        json!({ "interrupted": true })
                    } else {
                        json!({ "interrupted": false, "reason": "the process could not be reached" })
                    }
                } else {
                    json!({ "interrupted": false, "reason": "no turn is running" })
                };
                let _ = reply.send(r);
            }
            AgentMsg::StateNote(at, status) => {
                if let (Some(t), Some(st)) = (self.turn.as_mut(), status) {
                    t.agy_on_status(st, at);
                }
                self.note_state(Some(at)).await;
            }
            AgentMsg::Halt(reply) => {
                boxed(|| self.cancel_keepalive()).await;
                let r = boxed(|| self.halt()).await?;
                let _ = reply.send(r);
            }
            AgentMsg::Unhalt(reply) => {
                let client = self.engine.db.get().await?;
                client
                    .execute("UPDATE ot.agents SET halt = NULL, row_version = row_version + 1 WHERE id = $1", &[&self.id])
                    .await?;
                drop(client);
                self.note_state(Some(Utc::now())).await;
                self.changed(vec![Change::Agent(self.id)]);
                crate::runtime::watchdogs::events::emit(&self.engine,crate::runtime::watchdogs::events::event("agent.unhalted",crate::runtime::watchdogs::events::Scope::Agent(self.org_id,self.id),json!({"agent_id":self.id})));
                let _ = reply.send(json!({ "unhalted": true, "status": "idle" }));
                boxed(|| self.on_wake()).await?;
            }
            AgentMsg::Command(text, reply) => {
                boxed(|| self.cancel_keepalive()).await;
                let r = match boxed(|| self.command(&text, crate::domain::compaction::CommandOrigin::User)).await {
                    Ok(v) => v,
                    Err(e) => json!({ "started": false, "reason": format!("{e:#}") }),
                };
                let _ = reply.send(r);
            }
            AgentMsg::CompactFromAgent { caller, reply } => {
                if reply.is_closed() { return Ok(()); }
                // Recheck the tool scope and strict descendant relation in the actor's
                // queue, before cancelling keepalive or asking the native harness.
                let r = match boxed(|| self.compact_from_agent(&caller)).await {
                    Ok(v) => v,
                    Err(e) => json!({ "started": false, "reason": format!("{e:#}") }),
                };
                let _ = reply.send(r);
            }
            AgentMsg::Effort(previous, reply) => {
                let r = boxed(|| self.effort_saved(&previous)).await;
                // the saver waits on this reply (the settings Save closes on it): answer FIRST, then replace the idle
                // CLI that no longer matches the level (close + re-warm, seconds), so a Save is never held for it
                let id = self.id;
                answer_then(reply, r, async {
                    tracing::info!(agent = id, "effort saved: replacing a CLI that no longer matches, after the reply");
                    boxed(|| self.replace_idle_process()).await;
                }).await;
                boxed(|| self.update_forecast()).await;
                self.publish();
            }
            AgentMsg::Launched(seq) => boxed(|| self.on_launched(seq)).await?,
            AgentMsg::Process { action, reply } => {
                boxed(|| self.cancel_keepalive()).await;
                let r = boxed(|| self.process_control(&action)).await;
                boxed(|| self.update_forecast()).await;
                self.publish();
                let _ = reply.send(r);
            }
            AgentMsg::Reconfigured => {
                // a text-only change (app-wide instructions, org.md, a charter) keeps a
                // warm Claude CLI: the changed sections ride its next turn; an idle
                // model-only change on Antigravity ACP applies in place on the same PID.
                if !self.try_agy_acp_inplace_reconfigure().await && !self.text_only_change().await {
                    self.reconfigured = self.proc.is_some();
                    boxed(|| self.replace_idle_process()).await;
                }
                boxed(|| self.update_forecast()).await;
                self.publish();
            }
            AgentMsg::AgyLoginChanged(stamp) => {
                // the old login's process must not stay warm (it can write
                // that login back): replace it now when idle, after the turn
                // when busy; background work keeps it until that work is over
                if self.proc.as_ref().is_some_and(|p| p.agy_before(stamp)) {
                    self.reconfigured = true;
                    self.agy_login_stale = true;
                    if !self.held {
                        boxed(|| self.replace_idle_process()).await;
                    }
                    boxed(|| self.update_forecast()).await;
                    self.publish();
                }
            }
            AgentMsg::ApplyQueued => {
                // a running turn's end applies it; an idle agent takes it now
                if !self.stopping && self.turn.is_none() {
                    boxed(|| self.apply_pending_config()).await?;
                }
            }
            AgentMsg::Live(reply) => {
                let _ = reply.send(self.live_view());
            }
            AgentMsg::NextTurn(reply) => {
                let _ = reply.send(boxed(|| self.next_turn()).await);
            }
            AgentMsg::Context { last_sent, reply } => {
                let _ = reply.send(boxed(|| self.starting_context(last_sent)).await);
            }
            AgentMsg::Stop(reply) => {
                // engine shutdown: a running turn's mail stays claimed and
                // inflight_at stays set, so the next start resumes it. A seat
                // stopped while the engine runs on (retire, dissolve, delete)
                // settles its cut turn now, as 3.x did before archiving: no
                // turn may stay on record for a seat that runs none (decision 62)
                self.stopping = true;
                self.cancel_warm();
                if self.waiting_since.take().is_some() {
                    self.engine.sched.cancel(self.id);
                }
                boxed(|| self.cancel_keepalive()).await;
                boxed(|| self.kill_proc()).await;
                if self.retain_incomplete().await.is_err() {tracing::warn!(agent=self.id,"unfinished response could not be saved during shutdown");}
                if let Some(t) = self.take_turn() {
                    if !self.engine.is_stopping() {
                        self.settle_cut_turn(t.id).await;
                    }
                }
                self.slot = None;
                self.publish_idle();
                let _ = reply.send(());
            }
            AgentMsg::ToolCard(tool_use_id, card) => {
                if let Some(t) = self.turn.as_mut() {
                    convo::record_tool_card(&mut t.cards, &mut t.manual_reads, tool_use_id, card);
                }
            }
            AgentMsg::Warm(reply) => {
                let warm = boxed(|| self.warm()).await;
                let _ = reply.send(warm);
            }
            AgentMsg::Rehost(reply, place) => {
                let moved = boxed(|| self.rehost()).await;
                // the next move may start now
                drop(place);
                let _ = reply.send(moved);
            }
            AgentMsg::CloseIdle if self.turn.is_none() && self.proc.is_some() && self.bg_pending() => {
                // warming switched off, or the idle cap evicting it: its
                // background work keeps it open, outside the cap, until it is over
                self.hold();
            }
            AgentMsg::CloseIdle => {
                if self.turn.is_none() && self.proc.is_some() {
                    crate::runtime::watchdogs::events::emit(&self.engine,crate::runtime::watchdogs::events::event("cli.evicted",crate::runtime::watchdogs::events::Scope::Agent(self.org_id,self.id),json!({"agent_id":self.id})));
                    self.keep_until = None;
                    boxed(|| self.close_proc()).await;
                    boxed(|| self.update_forecast()).await;
                    self.publish();
                }
            }
        }
        Ok(())
    }

    async fn tier(&self) -> String {
        match self.engine.db.get().await {
            Ok(c) => c
                .query_one("SELECT tier FROM ot.agents WHERE id = $1", &[&self.id])
                .await
                .map(|r| r.get(0))
                .unwrap_or_default(),
            Err(_) => String::new(),
        }
    }

    /// Warming: start the CLI before the agent's next turn and park it. Quiet
    /// when the agent cannot run now (halted, frozen, its provider or account
    /// off): its next turn says why, as before. It starts where that turn
    /// would run it (`start_ahead`), so the warming that follows an engine's
    /// restart starts no CLI in Session 0 while the helper is on its way back.
    async fn warm(&mut self) -> bool {
        if self.launch.is_some() {
            // a replacement is starting off the loop (`launch_idle`)
            return true;
        }
        if self.proc.is_some() || self.turn.is_some() || self.stopping {
            return self.proc.is_some();
        }
        let ctx = match self.load_ctx().await {
            Ok(c) => c,
            Err(_) => return false,
        };
        if ctx.state != "live" || ctx.halted || ctx.frozen || ctx.killswitch {
            return false;
        }
        match self.start_ahead(&ctx, Settling::Warm).await {
            Ok(()) => {
                self.park();
                self.publish();
                true
            }
            Err(e) => {
                tracing::info!(agent = %self.name, reason = %format!("{e:#}"), "not warmed");
                false
            }
        }
    }

    /// Start the CLI ahead of the agent's next turn, where that turn would run
    /// it (warming, and a start by hand from the desk's process mark): it
    /// waits for the sign-in helper as a turn start does (`session_settle`,
    /// invariants 3 and 5), and the next turn's on-demand pick (`use`) stays
    /// that turn's to take. The CLI starts where the pick puts it.
    async fn start_ahead(&mut self, ctx: &Ctx, what: Settling) -> Result<()> {
        self.session_settle(&ctx.session_pref, what).await;
        if self.engine.shutdown.is_cancelled() {
            return Err(anyhow!("the engine is stopping"));
        }
        let pick = self.use_session;
        let started = self.ensure_proc(ctx).await;
        self.use_session = pick;
        started
    }

    /// A sign-in helper started hosting (the user, 2026-10-22 14:21Z: "Move
    /// them at sign-in"): an idle CLI parked in Session 0 closes and is warmed
    /// again where this agent's next turn would start it. Idle: no turn, no
    /// background work, and Session 0 is not the agent's own choice (its
    /// preference or the next turn's `use` 0), nor where its preference puts
    /// it among the sessions a helper hosts. Replies whether it moved.
    async fn rehost(&mut self) -> bool {
        if self.turn.is_some() || self.stopping || self.held || self.bg_pending() || !codexrt::session0() {
            return false;
        }
        // a CLI this engine started itself, in Session 0
        let Some(p) = self.proc.as_ref() else { return false };
        if p.hosted_in().is_some() {
            return false;
        }
        let ctx = match self.load_ctx().await {
            Ok(c) => c,
            Err(_) => return false,
        };
        if ctx.state != "live" || ctx.halted || ctx.frozen || ctx.killswitch {
            return false;
        }
        let bypass = ctx.effective["permission_mode"].as_str() == Some("bypassPermissions");
        let Some(session) = crate::runtime::session_host::wanted(&self.engine, bypass, &ctx.session_pref, self.use_session) else {
            return false;
        };
        tracing::info!(agent = %self.name, session, "its idle CLI in Session 0 closes, to be warmed again in the signed-in session");
        self.keep_until = None;
        boxed(|| self.close_proc()).await;
        self.publish();
        boxed(|| self.warm()).await
    }

    /// A saved effort change (3.x `send_live_effort`; `previous` is the level
    /// the agent resolved to before the save). A Claude CLI, running or idle,
    /// is sent `apply_flag_settings {effortLevel}` with the level it resolves
    /// to now, always explicit (a cleared level is sent what it falls back
    /// to): its next model call uses it and the CLI is kept, never restarted
    /// for effort (USER 2026-10-31 18:57:37Z md24d899ff1a4 "changing thinking
    /// effort on a claude model should not require a rsstart of the cli").
    /// A CLI that cannot be reached is replaced instead. Everything else
    /// takes it from the next turn on a fresh process: Codex keeps the level
    /// it started with (an idle one is replaced right after the reply, as a
    /// reconfiguration is: the Effort handler does it once the saver has its answer).
    async fn effort_saved(&mut self, previous: &str) -> Value {
        let ctx = match self.load_ctx().await {
            Ok(ctx) => ctx,
            Err(e) => return json!({ "delivery": "next_turn", "effort": previous, "reason": format!("{e:#}") }),
        };
        let level = ctx.effort.clone();
        if level == previous {
            return json!({ "delivery": "unchanged", "effort": level });
        }
        if let Some(reply) = self.agy_acp_effort_saved(&ctx, &level).await {
            return reply;
        }
        // Muse takes the level with each turn it starts: its host keeps
        // running and the next turn carries the new level (the level the
        // model's catalog row lists, else its default: never a neighbour)
        if let Some(model) = self.proc.as_ref().and_then(|p| match p { Proc::Muse(m) => Some(m.model.clone()), _ => None }) {
            let row = self.engine.providers.muse_model(&model);
            let (sent, mapped) = catalog::muse_effort(&level, row.as_ref().map(|r| r.variants.as_slice()), row.as_ref().and_then(|r| r.default_effort.as_deref()));
            if let Some(Proc::Muse(m)) = self.proc.as_mut() {
                m.effort = Some(sent.clone()).filter(|e| !e.is_empty());
            }
            self.proc_effort = Some(level.clone());
            let mut out = json!({ "delivery": "next_turn", "effort": level, "reason": "Muse takes an effort change at its next turn" });
            if mapped {
                out["sent_as"] = json!(sent);
            }
            return out;
        }
        let next = |reason: &str| json!({ "delivery": "next_turn", "effort": level, "reason": reason });
        let live = self.engine.catalog.tier(&ctx.tier).map(|t| t.live_effort).unwrap_or(false);
        if ctx.provider == catalog::CLAUDE && live {
            let sent = crate::providers::launch_effort(&self.engine, &ctx.tier, &ctx.model, &level).0;
            let running = self.turn.is_some();
            let exited = match self.proc.as_mut() { Some(Proc::Claude(p)) => !p.alive(), _ => false };
            let reached = match self.proc.as_ref() {
                None => Err("no turn is running"),
                Some(Proc::Claude(_)) if exited => Err("the CLI process has exited"),
                Some(Proc::Claude(p)) if running => p.set_effort(&sent).then_some(()).ok_or("the running process could not be reached"),
                Some(Proc::Claude(p)) => match p.apply_effort(&sent).await {
                    Ok(()) => Ok(()),
                    Err(e) => {
                        tracing::info!(agent = %self.name, reason = %format!("{e:#}"), "the idle CLI did not take the effort level: it is replaced");
                        Err("the idle CLI could not be reached")
                    }
                },
                Some(_) => Err("only Claude turns take an effort change mid-turn"),
            };
            return match reached {
                Ok(()) => {
                    tracing::info!(agent = %self.name, effort = %level, running, "effort applied to the CLI in place");
                    self.proc_effort = Some(level.clone());
                    json!({ "delivery": "sent", "effort": level })
                }
                Err(reason) => {
                    if self.proc.is_some() {
                        self.reconfigured = true;
                    }
                    next(reason)
                }
            };
        }
        if self.proc.is_some() && self.proc_effort.as_deref() != Some(level.as_str()) {
            self.reconfigured = true;
        }
        if ctx.provider != catalog::CLAUDE {
            next("only Claude turns take an effort change mid-turn")
        } else {
            next(&format!("{} has no effort level to change", ctx.tier))
        }
    }

    /// Reconfiguration waits for a busy turn, but never for the next mail.
    /// A local CLI replacement does not erase a provider cache receipt.
    /// The replacement starts off the loop (`launch_idle`), so the agent's
    /// mail, turns and controls never wait for it.
    /// Whether the running Claude CLI differs from what would launch now in the
    /// system prompt's text alone (and nothing else is pending).
    async fn text_only_change(&self) -> bool {
        if self.reconfigured || self.launch.is_some() || self.turn.is_some() { return false; }
        let (Some(Proc::Claude(_)), Some(running)) = (self.proc.as_ref(), self.proc_print.as_ref()) else { return false };
        let Ok(ctx) = self.load_ctx().await else { return false };
        if !Self::claude_lane(&ctx, None) { return false }
        let plan = self.plan(&ctx);
        running != &plan.print && running.same_but_prompt_text(&plan.print)
    }

    async fn replace_idle_process(&mut self) {
        if self.turn.is_some() || self.stopping {
            return;
        }
        if self.launch.is_some() {
            // a change while the replacement starts: a launch for other
            // settings gives way to one for these
            self.launch_idle().await;
            self.publish();
            return;
        }
        if !self.reconfigured || self.proc.is_none() {
            return;
        }
        if !self.agy_login_stale && self.try_agy_acp_inplace_reconfigure().await {
            self.park();
            return;
        }
        self.keep_until = None;
        // the old CLI closes off the loop; the replacement starts after it
        self.detach_proc().await;
        self.reconfigured = false;
        self.publish();
        if super::warming_allowed(&self.engine) && super::memory_for_warming() {
            self.launch_idle().await;
            self.publish();
        }
    }

    fn launch_key(ctx: &Ctx, plan: &Plan, want: Option<u32>) -> LaunchKey {
        LaunchKey {
            print: plan.print.clone(),
            want,
            effort: ctx.effort.clone(),
            session: ctx.session_id.clone(),
            provider: ctx.provider.clone(),
            tier: ctx.tier.clone(),
        }
    }

    /// Whether this agent's CLI is Claude Code (where `ensure_proc` ends).
    fn claude_lane(ctx: &Ctx, route: Option<&OrRoute>) -> bool {
        ctx.harness.as_deref() != Some("opencode")
            && ctx.provider != catalog::OPENAI
            && !route.map(|r| r.codex).unwrap_or(false)
            && ctx.provider != catalog::GOOGLE
            && ctx.provider != catalog::MUSE
            && (ctx.provider == catalog::CLAUDE || route.is_some())
    }

    /// Warm the replacement CLI off the loop (user 2026-10-31 m405acb968af7,
    /// "Yes, in 4.5.3"): the launch is planned here; its slow part (the
    /// skills snapshot and its lease, the process and its handshake) runs in
    /// a task, and the agent keeps taking mail, turns and controls meanwhile.
    /// A launch under way for other settings is dropped for this one. Claude
    /// Code only: another CLI starts cold at the next turn, with the new
    /// settings. Replies whether a launch is under way.
    async fn launch_idle(&mut self) -> bool {
        match self.start_launch().await {
            Ok(started) => started,
            Err(e) => {
                self.drop_launch();
                tracing::info!(agent = %self.name, reason = %format!("{e:#}"), "not warmed");
                false
            }
        }
    }

    async fn start_launch(&mut self) -> Result<bool> {
        if self.proc.is_some() || self.turn.is_some() || self.stopping {
            return Ok(false);
        }
        let ctx = self.load_ctx().await?;
        if ctx.state != "live" || ctx.halted || ctx.frozen || ctx.killswitch {
            self.drop_launch();
            return Ok(false);
        }
        if let Some(why) = &ctx.tier_error {
            return Err(anyhow!("{why}"));
        }
        self.session_settle(&ctx.session_pref, Settling::Warm).await;
        if self.engine.shutdown.is_cancelled() {
            return Err(anyhow!("the engine is stopping"));
        }
        let route = if ctx.provider == catalog::OPENROUTER {
            Some(self.openrouter_route(&ctx).await?)
        } else if ctx.provider == catalog::LANGSERVER {
            Some(self.langserver_route(&ctx).await?)
        } else {
            None
        };
        self.account_gate(&ctx, route.as_ref())?;
        if !Self::claude_lane(&ctx, route.as_ref()) {
            self.drop_launch();
            return Ok(false);
        }
        if route.is_none() && !self.engine.settings.provider_enabled(catalog::CLAUDE) {
            return Err(anyhow!("Claude is turned off in App settings"));
        }
        let plan = self.plan(&ctx);
        // the next turn's on-demand pick (`use`) stays that turn's to take
        let pick = self.use_session;
        let want = self.want_hosted(&ctx);
        self.use_session = pick;
        let key = Self::launch_key(&ctx, &plan, want);
        if self.launch.as_ref().is_some_and(|l| l.key == key) {
            return Ok(true);
        }
        self.drop_launch();
        self.reconfigured = false;
        self.convo.set_skill_registry(&plan.skills, &self.engine.cfg.data_root);
        let mut paths = skill_folders(&ctx);
        let caller = Caller { org_id: self.org_id, org_slug: ctx.org_slug.clone(), agent_id: self.id, name: ctx.name.clone() };
        self.launch_seq += 1;
        let (seq, process) = (self.launch_seq, uuid::Uuid::new_v4());
        let (done, rx) = tokio::sync::oneshot::channel::<Launched>();
        let (engine, tx, skills, data) = (self.engine.clone(), self.tx.clone(), plan.skills.clone(), self.engine.cfg.data_root.clone());
        let (previous, generation) = (ctx.session_id.clone(), ctx.generation);
        let (id, org_id, closing) = (self.id, self.org_id, self.closing.clone());
        tracing::info!(agent = %self.name, seq, %process, "launching the replacement CLI off the loop");
        // everything slow runs in the task (alpha.4 measured the loop held
        // 1.5-2.1 s by the old CLI's close and claude_spec): the old CLI's
        // close first, then the spec (its session check reads what that CLI
        // wrote), the skills snapshot and its lease, the process and its handshake
        tokio::spawn(tracing::Instrument::instrument(async move {
            let result: Launched = async {
                if let Some(c) = closing {
                    c.await;
                }
                let (mut spec, _) = claude_spec_for(&engine, id, org_id, &ctx, route.as_ref(), &plan, false).await?;
                spec.host = want;
                let fit = Fit {
                    session: ctx.session_id.clone(),
                    provider: ctx.provider.clone(),
                    generation: ctx.generation,
                    resume: spec.resume.clone(),
                    effort: spec.effort.clone(),
                    print: plan.print,
                    sections: plan.sections,
                    notes: plan.notes,
                    external: plan.external,
                };
                let snapshot = tokio::task::spawn_blocking(move || skills.materialize(&data)).await??;
                paths.push(snapshot);
                let lease = crate::providers::skills::retention::hold(&engine, paths, previous, generation).await?;
                let proc = ClaudeProc::spawn_as(engine.clone(), spec, caller, tx.clone(), process).await?;
                Ok((fit, proc, lease))
            }
            .await;
            // nobody takes it any more (a newer launch, a stop): it closes here
            if let Err(Ok((_, mut proc, _))) = done.send(result) {
                proc.close().await;
            }
            let _ = tx.post(AgentMsg::Launched(seq));
        }, tracing::Span::current()));
        self.launch = Some(Launch { seq, process, key, rx });
        Ok(true)
    }

    /// Drop a launch nobody will take (other settings, a stop): a CLI it
    /// already started closes gracefully off the loop, one still starting
    /// closes in its own task; the lines it sent go back to the loop, where
    /// they belong to no process of this agent.
    fn drop_launch(&mut self) {
        if let Some(mut l) = self.launch.take() {
            l.rx.close();
            if let Ok(Ok((_, mut proc, _))) = l.rx.try_recv() {
                tokio::spawn(async move { proc.close().await });
            }
        }
        self.replay.extend(self.launch_held.drain(..));
    }

    /// The launched CLI, if it was launched for `key`: the admitted turn
    /// waits for it here, which is never later than starting one now would
    /// be. None: start one now (a launch for other settings is dropped).
    async fn take_launch(&mut self, key: &LaunchKey) -> Option<(Fit, ClaudeProc, crate::providers::skills::retention::Lease)> {
        if !self.launch.as_ref().is_some_and(|l| &l.key == key) {
            self.drop_launch();
            return None;
        }
        let Launch { rx, .. } = self.launch.take()?;
        match rx.await {
            Ok(Ok((fit, proc, lease))) => Some((fit, proc, lease)),
            Ok(Err(e)) => {
                tracing::info!(agent = %self.name, reason = %format!("{e:#}"), "the launched CLI did not start: starting one now");
                self.replay.extend(self.launch_held.drain(..));
                None
            }
            Err(_) => {
                self.replay.extend(self.launch_held.drain(..));
                None
            }
        }
    }

    /// A launch's task is done. Idle, with the settings it was launched for:
    /// the CLI is installed and parked. Settings changed meanwhile: it closes
    /// and a launch for the new ones starts. Taken by a turn, or dropped:
    /// nothing to do.
    async fn on_launched(&mut self, seq: u64) -> Result<()> {
        if self.launch.as_ref().map(|l| l.seq) != Some(seq) {
            return Ok(());
        }
        if self.proc.is_some() || self.turn.is_some() || self.stopping {
            self.drop_launch();
            self.publish();
            return Ok(());
        }
        let ctx = match self.load_ctx().await {
            Ok(ctx) => ctx,
            Err(e) => {
                self.drop_launch();
                self.publish();
                return Err(e);
            }
        };
        let plan = self.plan(&ctx);
        let bypass = ctx.effective["permission_mode"].as_str() == Some("bypassPermissions");
        let want = crate::runtime::session_host::wanted(&self.engine, bypass, &ctx.session_pref, self.use_session);
        let key = Self::launch_key(&ctx, &plan, want);
        if self.launch.as_ref().is_some_and(|l| l.key != key) {
            tracing::info!(agent = %self.name, seq, "the settings changed while the CLI started: launching again");
            self.drop_launch();
            self.launch_idle().await;
            self.publish();
            return Ok(());
        }
        let Some(Launch { mut rx, .. }) = self.launch.take() else { return Ok(()) };
        match rx.try_recv() {
            Ok(Ok((fit, proc, lease))) => {
                self.install_claude(fit, proc, lease).await?;
                self.park();
            }
            Ok(Err(e)) => {
                tracing::info!(agent = %self.name, reason = %format!("{e:#}"), "not warmed");
                self.replay.extend(self.launch_held.drain(..));
            }
            Err(_) => self.replay.extend(self.launch_held.drain(..)),
        }
        self.publish();
        Ok(())
    }

    /// The launching CLI's lines, hooks and exit wait until it is this
    /// agent's (or dropped), in the order they came.
    fn holds(&self, env: &Envelope) -> bool {
        let Some(l) = self.launch.as_ref() else { return false };
        match &env.msg {
            AgentMsg::Claude(p, _)
            | AgentMsg::Hook { process: p, .. }
            | AgentMsg::ProcExited { process: p, .. }
            | AgentMsg::InterruptBoundary { process: p, .. } => *p == l.process,
            _ => false,
        }
    }

    async fn process_control(&mut self, action: &str) -> Value {
        let had = self.proc.is_some();
        if action == "stop" {
            if self.turn.is_some() {
                return json!({ "ok": false, "action": "stop", "paused": false, "proc_warm": false, "proc_live": true,
                               "error": "a turn is running; interrupt it first" });
            }
            self.keep_until = None;
            self.drop_launch();
            self.close_proc().await;
            return json!({ "ok": true, "action": "stop", "already": !had, "paused": false, "proc_warm": false,
                           "proc_live": false, "killed": had });
        }
        if !had {
            let started = match self.load_ctx().await {
                Ok(ctx) => self.start_ahead(&ctx, Settling::ByHand).await,
                Err(e) => Err(e),
            };
            if let Err(e) = started {
                // a harness that is slow to answer is a wait, not the agent's error
                if !e.is::<Waiting>() {
                    self.last_error = Some(format!("{e:#}"));
                }
                return json!({ "ok": false, "action": "start", "paused": false, "proc_warm": false,
                               "proc_live": false, "error": format!("{e:#}") });
            }
            self.park();
        }
        json!({ "ok": true, "action": "start", "already": had, "paused": false,
                "proc_warm": self.proc.is_some() && self.turn.is_none(), "proc_live": self.proc.is_some() })
    }

    // ------------------------------------------------------------ turns

    async fn on_wake(&mut self) -> Result<()> {
        // Gate BEFORE choosing a harness: held mail must never reach an
        // interrupt-style handoff (Antigravity included).
        if self.turn.is_some() && !self.stopping {
            let client=self.engine.db.get().await?;
            let row=client.query_one("SELECT ot.agent_dnd($1), EXISTS (SELECT 1 FROM ot.mail WHERE recipient_agent_id=$1 AND state='pending' AND urgent)",&[&self.id]).await?;
            if !crate::domain::dnd::may_steer(row.get(0),row.get(1)) { return Ok(()); }
        }
        self.idle_since = Instant::now();
        if self.turn.is_some() && !self.stopping && self.proc.as_ref().map(|p| p.is_codex() || p.is_muse()).unwrap_or(false) {
            // Codex and Muse take mid-turn mail at once (`turn/steer` on the exact turn)
            return self.steer_codex().await;
        }
        if self.turn.is_some() && !self.stopping && self.proc.as_ref().map(|p| p.is_agy_acp()).unwrap_or(false) {
            // Antigravity ACP takes mid-turn mail natively via a second session/prompt
            return self.steer_agy_acp().await;
        }
        if self.turn.is_some() && !self.stopping && self.proc.as_ref().map(|p| p.is_agy()).unwrap_or(false) {
            // Antigravity stream-json takes it at the next invocation boundary (its steer hook)
            return self.steer_agy().await;
        }
        if self.stopping || self.turn.is_some() || self.waiting_since.is_some() || self.slot.is_some() {
            // mail for a running Claude turn is handed over at the next tool boundary
            return Ok(());
        }
        if self.admit_retry.is_some() {
            // a refused admission tries again on its own timer (decision 62)
            return Ok(());
        }
        self.apply_pending_config().await?;
        let client = self.engine.db.get().await?;
        let row = client
            .query_one(
                "SELECT a.state, a.halt IS NOT NULL, a.frozen IS NOT NULL, o.killswitch IS NOT NULL,
                        EXISTS (SELECT 1 FROM ot.mail m WHERE ((m.sender NOT LIKE '@org:%' AND m.sender NOT LIKE '@net:%' AND COALESCE(m.ev->>'variant','') <> 'runtime.external_unroutable' AND m.extra->>'transfer_failure' IS NULL) OR NOT EXISTS (SELECT 1 FROM ot.orgs inbox_org WHERE inbox_org.id=m.org_id AND inbox_org.settings->'org_inbox_enabled'='false'::jsonb)) AND m.recipient_agent_id = a.id AND m.state = 'pending' AND (NOT m.notice OR m.extra->>'input_budget_deferred'='true' OR m.extra->>'dnd_released'='true')), a.frozen,
                        a.tier
                   FROM ot.agents a JOIN ot.orgs o ON o.id = a.org_id WHERE a.id = $1",
                &[&self.id],
            )
            .await?;
        drop(client);
        let state: String = row.get(0);
        let (halted, frozen, killswitch, waking): (bool, bool, bool, bool) = (row.get(1), row.get(2), row.get(3), row.get(4));
        if frozen {
            let rec: Value = row.get(5);
            let wake = freeze::wake_at(&rec);
            let auto_resume = freeze::auto_resume_on(&self.engine, self.org_id).await?;
            tracing::info!(agent = self.id, state = %state, halted, killswitch, waking, auto_resume,
                reset_due = wake.map(|t| t <= Utc::now()).unwrap_or(false),
                wake_at = ?wake, "wake blocked: agent is frozen; automatic timer or manual thaw must release it");
        }
        if state != "live" || halted || frozen || killswitch || !waking {
            return Ok(());
        }
        self.waiting_since = Some(Utc::now());
        // a language model server seat also needs room under its server's agents-at-once cap
        let tier: String = row.get(6);
        let lane = if catalog::is_langserver(&tier) {
            crate::langserver::route_of(&self.engine, &tier).map(|(s, _)| crate::langserver::lane_of(&s))
        } else {
            None
        };
        let rx = self.engine.sched.want(self.org_id, self.id, lane);
        let tx = self.tx.clone();
        // an Ollama model is loaded before the CLI asks for it: Ollama loads
        // inside the first request and Claude Code gives up on its headers
        // after about 5 minutes (coordinator ruling 2026-10-10)
        let warm = if catalog::is_langserver(&tier) { crate::langserver::warm_plan(&self.engine, &tier).await } else { None };
        let warming = warm.is_some();
        let task = crate::trace::spawn(async move {
            if let Ok(slot) = rx.await {
                if let Some(w) = warm {
                    if crate::langserver::ollama_loaded(&w).await != Ok(true) {
                        let _ = tx.post(AgentMsg::Loading(Some(format!("loading model on {}", w.server))));
                        if let Err(why) = crate::langserver::ollama_load(&w).await {
                            let _ = tx.post(AgentMsg::WarmFailed(slot, why));
                            return;
                        }
                    }
                }
                // if the actor is gone the slot drops here and is freed
                let _ = tx.post(AgentMsg::Slot(slot));
            }
        });
        // a stop or halt aborts a load in flight (cancel_warm)
        self.warm_task = warming.then(|| task.abort_handle());
        self.publish();
        Ok(())
    }

    /// Passive notice committed while a turn may be running: check DND before
    /// choosing a harness and steer immediately when permitted, without ever
    /// starting a turn for an idle agent or arming `steer_since`.
    async fn on_notice(&mut self) -> Result<()> {
        if self.turn.is_none() || self.stopping {
            return Ok(());
        }
        let client = self.engine.db.get().await?;
        let row = client
            .query_one(
                "SELECT ot.agent_dnd($1), EXISTS (SELECT 1 FROM ot.mail WHERE recipient_agent_id=$1 AND state='pending' AND urgent)",
                &[&self.id],
            )
            .await?;
        drop(client);
        if !crate::domain::dnd::may_steer(row.get(0), row.get(1)) {
            return Ok(());
        }
        self.idle_since = Instant::now();
        if self.proc.as_ref().map(|p| p.is_codex() || p.is_muse()).unwrap_or(false) {
            return self.steer_codex().await;
        }
        if self.proc.as_ref().map(|p| p.is_agy_acp()).unwrap_or(false) {
            return self.steer_agy_acp().await;
        }
        if self.proc.as_ref().map(|p| p.is_agy()).unwrap_or(false) {
            return self.steer_agy().await;
        }
        // Claude Code (PostToolUse) and OpenCode 2.0.28 (execute.after) pull
        // pending notices at their next tool boundary.
        Ok(())
    }

    /// Abort a warm-up load in flight (the agent stops or halts): its request
    /// is dropped, so the connection closes and Ollama gives the load up the
    /// way it does for any client that has gone; the slot the task held is
    /// freed with it.
    fn cancel_warm(&mut self) {
        if let Some(task) = self.warm_task.take() {
            task.abort();
        }
        self.loading = None;
    }

    /// The language model server could not load the turn's model: the slot goes
    /// back, and the turn fails the way a CLI that never started does (its
    /// mail stays in the mailbox; the agent and its superior are told).
    async fn on_warm_failed(&mut self, slot: Slot, why: String) -> Result<()> {
        drop(slot);
        self.loading = None;
        self.warm_task = None;
        if self.waiting_since.take().is_none() || self.turn.is_some() || self.stopping {
            self.publish();
            return Ok(());
        }
        self.last_error = Some(why.clone());
        tracing::warn!(agent = %self.name, error = %why, "turn could not start: its model did not load");
        if let Ok(client) = self.engine.db.get().await {
            let _ = client
                .execute("UPDATE ot.agents SET last_error = $2, row_version = row_version + 1 WHERE id = $1", &[&self.id, &self.last_error])
                .await;
        }
        self.launch_failed(&why).await;
        self.publish();
        self.changed(vec![Change::Agent(self.id)]);
        Ok(())
    }

    async fn on_slot(&mut self, slot: Slot) -> Result<()> {
        self.loading = None;
        self.warm_task = None;
        if self.waiting_since.take().is_none() || self.turn.is_some() || self.stopping {
            drop(slot);
            self.publish();
            return Ok(());
        }
        self.slot = Some(slot);
        // Admission is complete before slow process replacement/initialization.
        self.publish();
        match boxed(|| self.start_turn()).await {
            Ok(true) => {}
            Ok(false) => {
                self.slot = None;
                self.publish();
            }
            Err(e) => {
                self.slot = None;
                self.last_error = Some(format!("{e:#}"));
                tracing::warn!(agent = %self.name, error = %format!("{e:#}"), "turn could not start");
                if let Ok(client) = self.engine.db.get().await {
                    let _ = client
                        .execute(
                            "UPDATE ot.agents SET last_error = $2, row_version = row_version + 1 WHERE id = $1",
                            &[&self.id, &self.last_error],
                        )
                        .await;
                }
                self.launch_failed(&format!("{e:#}")).await;
                self.publish();
                self.changed(vec![Change::Agent(self.id)]);
            }
        }
        Ok(())
    }

    /// 3.x's terminal belt (SH-4, user ruling 2026-09-12) for a turn that
    /// failed before its provider ran: its mail is back in the mailbox and
    /// nothing retries it, so the agent and its superior are told once per
    /// run of failures (`hard_fail_run`, cleared by a completed turn or a
    /// deliberate wake (recovery::forget_hard_fail)). A
    /// freeze, halt, limit lock, killswitch, a seat that is not live and an
    /// engine shutdown own the stopped state and are never announced.
    async fn launch_failed(&self, err: &str) {
        if self.stopping || self.engine.is_stopping() {
            return;
        }
        let Ok(client) = self.engine.db.get().await else { return };
        let owned = client
            .query_opt(
                "SELECT a.state <> 'live' OR a.halt IS NOT NULL OR a.frozen IS NOT NULL OR a.limit_locked OR o.killswitch IS NOT NULL
                   FROM ot.agents a JOIN ot.orgs o ON o.id = a.org_id WHERE a.id = $1",
                &[&self.id],
            )
            .await;
        drop(client);
        if !matches!(owned, Ok(Some(ref r)) if !r.get::<_, bool>(0)) {
            return;
        }
        let run = recovery::bump(&self.engine, self.id, "hard_fail_run").await.unwrap_or(1);
        // launch failures have no timer retry. Each actual re-drive by a new
        // wake must report a length refusal; generic failures stay once/run.
        let length = prompt::input_length_refusal(err);
        let tell = run == 1 || length;
        let detail = if length { format!("{err}; failed attempt {run}. Waiting mail retained; no automatic retry.") } else { err.to_string() };
        let door = "the turn could not start: its CLI did not start or did not take the turn";
        if let Err(e) = crate::domain::runtime_notices::launch_failed(&self.engine, self.org_id, self.id, door, &detail, tell).await {
            tracing::warn!(agent = self.id, error = %format!("{e:#}"), "the failed launch could not be reported");
        }
    }

    async fn load_ctx(&self) -> Result<Ctx> {
        let client = self.engine.db.get().await?;
        let r = client
            .query_one(
                "SELECT a.name, a.title, a.tier, a.account, a.scope, a.charter, a.session_id, a.provider, a.generation,
                        a.state, a.halt IS NOT NULL, a.frozen IS NOT NULL, ot.superior_of(a.id), a.scratch_dir,
                        p.team_charter, o.name, o.slug, o.settings, o.killswitch IS NOT NULL,
                        (SELECT s.secret FROM ot.account_secrets s JOIN ot.accounts ac ON ac.id = s.account_id
                          WHERE ac.id = a.account AND ac.kind = 'apikey'
                            AND coalesce(ac.origin_org, '') IN ('', o.slug)),
                        a.extra->>'harness', a.extra->>'handoff_due',
                        a.team_charter, p.name,
                        EXISTS (SELECT 1 FROM ot.audiences au WHERE au.org_id = a.org_id AND au.grantee = a.name
                                   AND au.grantor = '@extern' AND au.revoked_at IS NULL),
                        a.occupancy, a.context_window, a.occupancy_est, a.compacted_unrun, a.limit_locked,
                        coalesce((a.extra->>'harness_pin')::boolean, false), a.extra->>'harness_pin_to',
                        EXISTS (SELECT 1 FROM ot.audiences au WHERE au.org_id = a.org_id AND au.grantee = a.name
                                   AND au.grantor = '@extern-weak' AND au.revoked_at IS NULL),
                        EXISTS (SELECT 1 FROM ot.hub_thread_links l WHERE l.node_id = a.id AND l.role = 'primary' AND l.ended_at IS NULL AND NOT l.pending),
                        EXISTS (SELECT 1 FROM ot.hub_thread_links l WHERE l.node_id = a.id AND l.role = 'weak' AND l.ended_at IS NULL AND NOT l.pending),
                        a.extra->'antigravity_transport',
                        EXISTS (SELECT 1 FROM ot.hub_feed_links l WHERE l.agent_id = a.id AND l.ended_at IS NULL)
                   FROM ot.agents a JOIN ot.orgs o ON o.id = a.org_id
                   -- the superior is the nearest AGENT above: a project is
                   -- transparent for reporting (docs/rust-engine/PROJECT-NODES.md)
                   LEFT JOIN ot.agents p ON p.id = ot.superior_of(a.id)
                  WHERE a.id = $1",
                &[&self.id],
            )
            .await?;
        let chain = client
            .query(
                "WITH RECURSIVE chain(id, parent_id, scope, org_id) AS (
                   SELECT id, parent_id, scope, org_id FROM ot.agents WHERE id = $1
                   UNION SELECT a.id, a.parent_id, a.scope, a.org_id FROM ot.agents a JOIN chain c ON a.id=c.parent_id AND a.org_id=c.org_id),
                 levels(id, depth) AS (
                   SELECT $1::bigint,0 WHERE EXISTS (SELECT 1 FROM chain c WHERE NOT EXISTS (SELECT 1 FROM chain p WHERE p.id=c.parent_id))
                   UNION ALL SELECT p.id,l.depth+1 FROM levels l JOIN chain c ON c.id=l.id JOIN chain p ON p.id=c.parent_id)
                 SELECT c.scope,l.depth,a.name,a.team_charter,a.kind,a.charter FROM chain c JOIN levels l ON l.id=c.id
                   JOIN ot.agents a ON a.id=c.id ORDER BY l.depth DESC",
                &[&self.id],
            )
            .await?;
        if chain.is_empty() { crate::refuse!(Conflict,"agent ancestry contains a cycle; cannot build launch scope"); }
        drop(client);
        let org_settings: Value = r.get(17);
        let headless = crate::feed::groups::org_headless(&org_settings, self.engine.cfg.standalone);
        let settings = crate::feed::groups::effective_settings_for(&org_settings, &self.engine.settings.defaults(), self.engine.cfg.standalone);
        let mut eff = scope::org_ceiling(&settings["dirs"]);
        for s in &chain {
            if s.get::<_, &str>(4)!="project" { eff = scope::clamp(&s.get::<_, Value>(0), &eff); }
        }
        let configured = scope::normalize(&r.get::<_, Value>(4));
        let tier: String = r.get(2);
        let pinned_version = configured.get("model_version").and_then(Value::as_str);
        self.engine.catalog.log_missing_version(&format!("{}/{}", r.get::<_, String>(16), r.get::<_, String>(0)), &tier, pinned_version);
        let (model, tier_error) = match self.engine.catalog.resolve_launch_model(&tier, pinned_version) {
            Ok(Some(m)) => (m, None),
            Ok(None) => (String::new(), None),
            Err(why) => (String::new(), Some(why)),
        };
        // a tier found by name (Titanium) runs the id the account's agy list gives
        let account: Option<String> = r.get(3);
        let model = if tier_error.is_none() {
            crate::providers::agy_run_model(&self.engine, &tier, model, account.as_deref())
        } else {
            model
        };
        // an OpenRouter tier runs its favorite's model id
        let openrouter = catalog::is_openrouter(&tier);
        let model = if openrouter {
            crate::openrouter::favorite(&self.engine, &tier).and_then(|f| f["model"].as_str().map(str::to_string)).unwrap_or(model)
        } else {
            model
        };
        // a language model server tier runs its server's model id, on its server's harness
        let local = if catalog::is_langserver(&tier) { crate::langserver::route_of(&self.engine, &tier) } else { None };
        let model = match &local {
            Some((_, m)) => m["id"].as_str().map(str::to_string).unwrap_or(model),
            None => model,
        };
        // an OpenRouter or language model server seat runs on a harness it
        // chose (its pin) or the one it follows (its key's, its server's);
        // `start_turn` moves it at the boundary when that differs from the
        // harness its session runs on (the stamp)
        let chooses = openrouter || local.is_some();
        let harness_stamp: Option<String> = if chooses { r.get(20) } else { None };
        let harness_pinned = chooses && r.get::<_, bool>(30);
        let pin = crate::harnesses::pin_target(harness_pinned, r.get::<_, Option<String>>(31).as_deref(), harness_stamp.as_deref());
        let harness_want = if openrouter {
            Some(crate::openrouter::seat_harness(&self.engine, r.get::<_, Option<String>>(3).as_deref(), pin.as_deref()))
        } else {
            local.as_ref().map(|(s, _)| crate::langserver::seat_harness(s, pin.as_deref()))
        };
        let harness = harness_stamp.clone().or_else(|| harness_want.clone());
        let local_window = local.as_ref().map(|(_, m)| crate::langserver::context_of(m) as i32);
        // a model of the user's own server, or an OpenRouter one on OpenCode, takes only the agent's own level
        let effort = crate::providers::seat_effort(&tier, harness_want.as_deref().or(harness.as_deref()), &configured, &settings);
        // a tier found by name keeps to the levels its listed id carries (a saved max runs as the nearest listed)
        let effort = if tier_error.is_none() && self.engine.catalog.agy_named(&tier).is_some() && !effort.is_empty() {
            crate::providers::launch_effort(&self.engine, &tier, &model, &effort).0
        } else {
            effort
        };
        let fallback = configured
            .get("account_fallback")
            .and_then(Value::as_bool)
            .unwrap_or_else(|| settings["account_fallback_default"].as_bool().unwrap_or(false));
        let compact_at = crate::feed::groups::compact_frac(&settings["compact_at"]);
        let cold_reset = crate::domain::tree::cheap_compact(&configured, &settings).1;
        let slug: String = r.get(16);
        let name: String = r.get(0);
        let scratch = r
            .get::<_, Option<String>>(13)
            .map(PathBuf::from)
            .unwrap_or_else(|| self.engine.cfg.scratch_root(&slug).join(&name));
        if r.get::<_, &str>(9) == "live" {
            crate::temp_folders::make(&self.engine.cfg.data_root, &scratch);
        }
        let org_md = std::fs::read_to_string(self.engine.cfg.workspace_dir(&slug).join("org.md")).ok();
        let app_md = Some(self.engine.app_instructions.get().text.clone()).filter(|t| !t.trim().is_empty());
        // every agent of the org holds its shared notes folder, without a stored grant
        let org_notes_dir = self.engine.cfg.org_notes_dir(&slug);
        let eff = scope::with_org_notes(&eff, &org_notes_dir.to_string_lossy());
        // and the workspace of every subtree it is inside, read from the tree now
        let teams = crate::domain::teams::held(&self.engine, &slug, self.id).await?;
        // and the folders of the projects below it, which it reaches from above
        // heap-owned: the debug actor future sits near the stack limit (AGENTS.md, round 434)
        let below = Box::pin(crate::domain::teams::projects_below(&self.engine, &slug, self.id)).await?;
        let eff = scope::with_team_workspaces(&eff, &teams);
        let eff = scope::with_team_workspaces(&eff, &below);
        // and every report's working folder, read and write (docket
        // superiors-can-read-and-attach-their-descendants-w); a hire, retire or
        // move below changes the folder list, so the warm CLI is replaced at
        // the next turn, with its session resumed
        let reports = Box::pin(crate::domain::teams::reports(&self.engine, &slug, self.id)).await?;
        let (eff, left_out) = scope::with_reports(&eff, &reports, scope::REPORT_DIRS_BUDGET);
        if left_out > 0 {
            tracing::warn!(agent = %name, reports = reports.len(), left_out,
                "reports' folders past the command-line budget are left out of the native folder list; read_scratch and attachments still reach them");
        }
        // Initialize before reading notes into the launch snapshot, including
        // workspaces reached from above. Missing files are backfilled on use.
        let org_root = self.engine.cfg.scratch_root(&slug);
        for dir in std::iter::once(&org_notes_dir).chain(teams.iter().chain(&below).map(|t| &t.dir)) {
            if let Err(error) = crate::shared_notes::ensure(&self.engine.cfg.data_root, &org_root, dir) {
                tracing::warn!(agent = %name, error = %error, path = %dir.display(), "shared notes could not be initialized");
            }
        }
        let team_notes: Vec<(PathBuf, String, Option<String>)> = teams.iter().map(|t| {
            let file = t.dir.join(crate::config::ORG_NOTES_FILE);
            let label = if t.own { "your own team".to_string() }
                else if t.project { format!("project {}", t.root) }
                else { format!("{}'s team", t.root) };
            let text = std::fs::read_to_string(&file).ok();
            (file, label, text)
        }).collect();
        let org_notes = std::fs::read_to_string(org_notes_dir.join(crate::config::ORG_NOTES_FILE)).ok();
        // §15 cascade: every ancestor's team charter binds its subtree, root first.
        // A project ancestor's description is its team charter (user
        // 2026-10-17 19:14Z), so nested projects each add theirs.
        let cascade: Vec<(String, String)> = chain
            .iter()
            .filter(|c| c.get::<_, i32>(1) > 0)
            .filter_map(|c| {
                let name: String = c.get(2);
                if c.get::<_, String>(4) == crate::domain::projects::KIND {
                    c.get::<_, Option<String>>(5).filter(|t| !t.trim().is_empty()).map(|t| (format!("project {name}"), t))
                } else {
                    c.get::<_, Option<String>>(3).filter(|t| !t.trim().is_empty()).map(|t| (format!("your superior {name}"), t))
                }
            })
            .collect();
        let provider = if self.engine.catalog.tier(&tier).is_some() || openrouter || local.is_some() {
            self.engine.catalog.provider_of(&tier).to_string()
        } else {
            r.get::<_, Option<String>>(7).unwrap_or_default()
        };
        Ok(Ctx {
            name,
            title: r.get(1),
            provider,
            tier,
            model,
            tier_error,
            account,
            api_key: r.get(19),
            effective: eff,
            charter: r.get(5),
            session_id: r.get(6),
            session_pref: crate::runtime::session_host::parse_pref(&configured["session"]).unwrap_or(crate::runtime::session_host::Pref::SignedIn),
            session_provider: r.get(7),
            generation: r.get(8),
            state: r.get(9),
            halted: r.get(10),
            frozen: r.get(11),
            top_level: r.get::<_, Option<i64>>(12).is_none(),
            scratch,
            team_charter: r.get(14),
            org_name: r.get(15),
            org_slug: slug,
            killswitch: r.get(18),
            headless,
            org_md,
            app_md,
            org_notes_dir,
            org_notes,
            team_notes,
            effort,
            fallback,
            harness,
            harness_stamp,
            harness_want,
            harness_pinned,
            compact_at,
            cold_reset,
            occupancy: r.get(25),
            // a language model server model's window is the one the CLI is told (its setting can change any time)
            context_window: local_window
                .or_else(|| r.get::<_, Option<i32>>(26))
                .or_else(|| self.engine.catalog.tier(&r.get::<_, String>(2)).and_then(|t| t.context).map(|c| c as i32)),
            context_measured: !r.get::<_, bool>(27) && !r.get::<_, bool>(28),
            limit_locked: r.get(29),
            handoff_due: r.get(21),
            own_team_charter: r.get(22),
            superior: r.get(23),
            extern_holder: r.get(24),
            extern_weak: r.get(32), thread_binder: r.get(33), thread_weak: r.get(34), feed_thread: r.get(36),
            cascade,
            agy_extra: match r.get::<_, Option<Value>>(35) {
                Some(v) if !v.is_null() => json!({ "antigravity_transport": v }),
                _ => json!({}),
            },
        })
    }

    /// What an OpenRouter seat needs before it can launch: the lane on, its
    /// model known, the key stored, and the harness it was hired on.
    async fn openrouter_route(&self, ctx: &Ctx) -> Result<OrRoute> {
        if !self.engine.settings.provider_enabled(catalog::OPENROUTER) {
            return Err(anyhow!("OpenRouter is turned off in App settings"));
        }
        let fav = crate::openrouter::favorite(&self.engine, &ctx.tier)
            .ok_or_else(|| anyhow!("{} is not an OpenRouter model this app knows; switch this agent to another tier", ctx.tier))?;
        // the seat's own key: the key it is bound to, else the first key
        let id = crate::openrouter::seat_key(&self.engine, ctx.account.as_deref());
        let lane = id.clone();
        if let Some(a) = self.engine.accounts.view().get(&id) {
            if !a.enabled {
                return Err(anyhow!("the OpenRouter key {lane} is inactive (App settings › Providers); activate it or move this agent to another key"));
            }
        }
        if !crate::org_accounts::allowed(Some(&ctx.org_slug), &lane) {
            return Err(anyhow!("{lane} is not used by this org (Org settings › Accounts); the agent moves at its next turn"));
        }
        let key = crate::openrouter::key_of(&self.engine, &id).await.ok_or_else(|| {
            if id.is_empty() {
                anyhow!("this agent runs on an OpenRouter tier and no OpenRouter API key is set (App settings › Providers › OpenRouter)")
            } else {
                anyhow!("this agent's OpenRouter key {lane} is no longer stored; move it to another OpenRouter key (App settings › Providers › OpenRouter)")
            }
        })?;
        // a harness no longer installed refuses, saying so: never a silent
        // switch to another (user 2026-10-13)
        for h in [ctx.harness_want.as_deref(), ctx.harness.as_deref()].into_iter().flatten() {
            if !crate::harnesses::installed(&self.engine, h) {
                return Err(anyhow!("{} (this agent's OpenRouter harness: its own is chosen in its Model tab, its key's in App settings › Providers › OpenRouter)",
                    crate::harnesses::unavailable(&self.engine, h)));
            }
        }
        let codex = ctx.harness.as_deref() == Some("codex-cli");
        Ok(OrRoute { key, codex, reasoning: fav["reasoning"].as_bool().unwrap_or(false), local: None })
    }

    /// What a language model server seat needs before it can launch: the lane on,
    /// its server and model still configured, the server enabled.
    async fn langserver_route(&self, ctx: &Ctx) -> Result<OrRoute> {
        // the harness it should run on, not installed here, is not crossed to
        // at the boundary: the launch refuses, saying so (never a silent stay
        // on another; user 2026-10-13)
        if let Some(w) = ctx.harness_want.as_deref()
            .filter(|w| ctx.harness.as_deref() != Some(*w) && !crate::harnesses::installed(&self.engine, w)) {
            let whose = if ctx.harness_pinned { "this agent's own harness; choose another in its Model tab" } else { "its language model server's harness" };
            return Err(anyhow!("{} ({whose})", crate::harnesses::unavailable(&self.engine, w)));
        }
        // the seat's harness: its own, else its server's (user 2026-10-29)
        let harness = ctx.harness.as_deref().unwrap_or("claude-code");
        let r = crate::langserver::route(&self.engine, &ctx.tier, harness).await?;
        // Claude Code and Codex send no effort to a server; OpenCode sends the agent's own (`opencode::thinking`)
        Ok(OrRoute { key: r.key.clone(), codex: r.codex, reasoning: false, local: Some(r) })
    }

    /// The system prompt for this launch (runtime::identity) as (engine rules,
    /// standing notes). Reads the
    /// agent's own and its granted folders' AGENTS.md and legacy CLAUDE.md; no side effects.
    #[nolog] // snapshot and return value contain private instruction text
    fn identity(&self, ctx: &Ctx, external: &[String], own_notes: &startup::Notes, folder_notes: &startup::Notes, bare: bool) -> (Vec<prompt::Segment>, Vec<prompt::Segment>) {
        let lane = skill_lane(ctx);
        let tools = &ctx.effective["tools"];
        let pm = ctx.effective["permission_mode"].as_str().unwrap_or("acceptEdits");
        let may_write = tools.get("edit").and_then(Value::as_bool).unwrap_or(true) && pm != "plan";
        let sb = if lane == prompt::Lane::Codex { self.codex_seat(may_write, pm).0 } else { codexrt::sandbox(may_write, pm, false) };
        // a read-only seat without the OS sandbox is held by the approval policy instead
        let sandbox = if sb.approval == "untrusted" { "untrusted" } else { sb.mode };
        let skills = crate::rig::home_dir().map(|h| h.join(".claude").join("skills").to_string_lossy().to_string()).unwrap_or_default();
        prompt::identity_segments(&prompt::Identity {
            name: &ctx.name,
            title: &ctx.title,
            org_name: &ctx.org_name,
            org_slug: &ctx.org_slug,
            scratch: &ctx.scratch.to_string_lossy(),
            // `bare`: the rules alone, without the parts that have their own section
            charter: if bare { None } else { ctx.charter.as_deref() },
            team_charter: if bare { None } else { ctx.own_team_charter.as_deref() },
            cascade: if bare { &[] } else { &ctx.cascade },
            superior: ctx.superior.as_deref(),
            org_md: if bare { None } else { ctx.org_md.as_deref() },
            app_md: if bare { None } else { ctx.app_md.as_deref() },
            lane,
            scope: &ctx.effective,
            codex_sandbox: if lane == prompt::Lane::Codex { Some(sandbox) } else { None },
            mcp_servers: external,
            extern_holder: ctx.extern_holder,
            extern_weak: ctx.extern_weak, thread_binder: ctx.thread_binder, thread_weak: ctx.thread_weak, feed_thread: ctx.feed_thread,
            folder_notes,
            own_notes,
            skills_dir: &skills,
            builtin_skills: prompt::builtin_skills_lane(lane),
            suggest_agent_feedback: self.engine.settings.suggest_agent_feedback(),
            headless: ctx.headless,
        })
    }

    /// Everything a launch needs, computed without side effects (the cache
    /// forecast compares these without starting anything).
    fn plan(&self, ctx: &Ctx) -> Plan {
        self.plan_into(ctx, None)
    }

    /// `plan`, also writing the system prompt's attributed segments to `out`
    /// in prompt order (orgtree_context_inspect): joined they are `identity`.
    fn plan_into(&self, ctx: &Ctx, out: Option<&mut Vec<prompt::Segment>>) -> Plan {

        let tools = &ctx.effective["tools"];
        let on = |k: &str| tools.get(k).and_then(Value::as_bool).unwrap_or(true);
        let disallowed = super::tool_policy::claude_disallowed(tools);
        let mut servers = Map::new();
        // Per-card hints keep common tools eager and permit rare native tool search.
        servers.insert("orgtree".into(), crate::tools::defs::sdk_server());
        let granted: Vec<String> = tools["mcp"]
            .as_array()
            .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
            .unwrap_or_default();
        let mut external = Vec::new();
        if !granted.is_empty() {
            let registry = crate::providers::mcp::for_agents(&self.engine, false);
            for (name, cfg) in registry.servers.iter() {
                if name != "orgtree" && granted.iter().any(|g| g == "*" || g == name) {
                    servers.insert(name.clone(), cfg.clone());
                    external.push(name.clone());
                }
            }
        }
        let inputs = self.startup_inputs(ctx);
        let startup = startup::snapshot(&inputs);
        let folders: Vec<PathBuf> = ctx.effective["add_dirs"].as_array().into_iter().flatten()
            .filter(|d| !scope::is_shared(d))
            .filter_map(|d| d["path"].as_str()).map(PathBuf::from).collect();
        let (own_notes, folder_notes) = startup.standing_notes(&ctx.scratch, &folders);
        let (rule_segs, standing_segs) = self.identity(ctx, &external, &own_notes, &folder_notes, false);
        let (rules, standing) = (prompt::joined(&rule_segs), prompt::joined(&standing_segs));
        let bare_rules = prompt::joined(&self.identity(ctx, &external, &own_notes, &folder_notes, true).0);
        let rules_len = rules.len();
        let base = rules + &standing;
        let mut instructions = startup.instructions.clone();
        for (path, text) in &own_notes { instructions.text(std::path::Path::new(path), "own_scratch", text); }
        for (path, text) in &folder_notes { instructions.text(std::path::Path::new(path), "granted_folder", text); }
        if let Some(text) = &ctx.org_md {
            instructions.text(&self.engine.cfg.workspace_dir(&ctx.org_slug).join("org.md"), "org_notes", text);
        }
        // no file to look for: always listed, so clearing the block reads as a change
        instructions.text(std::path::Path::new(crate::app_instructions::SOURCE), "app_instructions",
            ctx.app_md.as_deref().unwrap_or(""));
        if let Some(text) = &ctx.org_notes {
            instructions.text(&ctx.org_notes_dir.join(crate::config::ORG_NOTES_FILE), "shared_scratch", text);
        }
        for (path, _, text) in &ctx.team_notes {
            if let Some(text) = text { instructions.text(path, "team_scratch", text); }
        }
        let skills = crate::providers::skills::for_agent(&self.engine.providers.skills_registry(), &skill_folders(ctx)).for_startup(skill_lane(ctx), &inputs);
        // the org's shared notes as read now, last in the prompt. A CLI keeps
        // the copy it started with: the text stays out of the system prompt
        // part, so another agent's edit never respawns a warm CLI
        // (coordinator ruling (b), 2026-10-13)
        // each team workspace's notes come first, nearest team first (user
        // 2026-10-14 13:55Z), and share that delivery and that digest
        let notes_file = ctx.org_notes_dir.join(crate::config::ORG_NOTES_FILE);
        let team_notes: String = ctx.team_notes.iter()
            .map(|(file, label, text)| prompt::team_notes(&file.to_string_lossy(), label, text.as_deref())).collect();
        let notes = format!("{team_notes}{}", prompt::org_notes(&notes_file.to_string_lossy(), ctx.org_notes.as_deref()));
        let identity = format!("{base}{}{notes}", startup.global_notes);
        if let Some(out) = out {
            out.extend(rule_segs);
            out.extend(standing_segs);
            out.push(prompt::Segment::new(super::identity::ORGTREE, super::identity::K_MIRRORED, "personal global instructions shared across harnesses")
                .with(startup.global_notes.clone()));
            for (file, label, text) in &ctx.team_notes {
                let kind = if label.starts_with("project ") { super::identity::K_PROJECT_NOTES } else { super::identity::K_TEAM_NOTES };
                out.push(prompt::Segment::new(super::identity::ORG, kind, format!("{} ({label})", file.display()))
                    .with(prompt::team_notes(&file.to_string_lossy(), label, text.as_deref()))
                    .cut(text.as_deref().map(|t| t.trim().chars().count()).unwrap_or(0), super::identity::NOTES_MAX));
            }
            out.push(prompt::Segment::new(super::identity::ORG, super::identity::K_ORG_NOTES, notes_file.display().to_string())
                .with(prompt::org_notes(&notes_file.to_string_lossy(), ctx.org_notes.as_deref()))
                .cut(ctx.org_notes.as_deref().map(|t| t.trim().chars().count()).unwrap_or(0), super::identity::NOTES_MAX));
            out.retain(|s| !s.text.is_empty());
        }
        let mcp = json!({ "mcpServers": servers });
        let mut allowed: Vec<String> = servers.keys().map(|k| format!("mcp__{k}")).collect();
        if on("bash") {
            allowed.extend(["Bash".into(), "PowerShell".into()]);
        }
        if on("web") {
            allowed.extend(["WebSearch".into(), "WebFetch".into()]);
        }
        if on("bash") || on("subagents") {
            allowed.push("TaskStop".into());
        }
        let mut add_dirs: Vec<String> = Vec::new();
        let mut deny: Vec<String> = Vec::new();
        let shared_skills = skills.snapshot_path(&self.engine.cfg.path(""));
        add_dirs.push(shared_skills.to_string_lossy().into_owned());
        for tool in ["Edit", "Write", "NotebookEdit", "MultiEdit"] {
            deny.push(format!("{tool}(//{}/**)", shared_skills.to_string_lossy().replace('\\', "/").trim_start_matches('/')));
        }
        // a report's folder holding .claude/skills stays out: Claude Code would
        // load those skills as this agent's own (scope::claude_dirs)
        let (claude_folders, skill_left_out) = scope::claude_dirs(&ctx.effective);
        if skill_left_out > 0 {
            tracing::info!(agent = %ctx.name, skill_left_out,
                "reports' folders holding .claude/skills are left out of Claude Code's folder list; read_scratch and attachments still reach them");
        }
        for d in claude_folders {
            let Some(p) = d["path"].as_str() else { continue };
            add_dirs.push(p.to_string());
            if d["mode"] == "ro" {
                let fp = p.replace('\\', "/");
                for t in ["Edit", "Write", "NotebookEdit", "MultiEdit"] {
                    deny.push(format!("{t}(//{}/**)", fp.trim_start_matches('/')));
                }
            }
        }
        let settings = if deny.is_empty() { json!({}) } else { json!({ "permissions": { "deny": deny } }) };
        let tools_print = format!("{}|{}|{}|{}|{}", disallowed.join(","), allowed.join(","), mcp,
            crate::domain::tool_groups::normalize(tools), json!(crate::tools::defs::scoped(tools)));
        let dirs_print = format!("{}|{}", add_dirs.join(";"), settings);
        let print = Fingerprint {
            instructions: Some(instructions),
            compact_at: Some(ctx.compact_at),
            parts: vec![
                ("system_prompt", hash(&base)),
                ("tools", hash(&tools_print)),
                ("model", ctx.model.clone()),
                ("permission_mode", ctx.effective["permission_mode"].as_str().unwrap_or("").to_string()),
                ("folders", hash(&dirs_print)),
                ("account", self.account_print(ctx)),
                ("startup", shared_startup_digest(&startup.digest, &skills)),
            ],
            org_notes: Some(hash(&notes)),
        };
        use super::prompt_sections::Section;
        let team = ctx.own_team_charter.iter().map(|t| format!("Your team charter: {}
", t.trim()))
            .chain(ctx.cascade.iter().map(|(who, t)| format!("Standing charter from {who}: {}
", t.trim()))).collect::<String>();
        let sections = vec![
            Section { key: "rules", label: "Orgtree system rules", text: bare_rules },
            Section { key: "charter", label: "Your charter", text: ctx.charter.clone().unwrap_or_default() },
            Section { key: "team_charter", label: "Team and standing charters", text: team },
            Section { key: "app_instructions", label: "Instructions for all orgs (app-wide)", text: ctx.app_md.clone().unwrap_or_default() },
            Section { key: "org_md", label: "Organization notes (org.md)", text: ctx.org_md.clone().unwrap_or_default() },
            Section { key: "standing_notes", label: "Standing notes (AGENTS.md / CLAUDE.md of your folders and the global ones)", text: format!("{standing}{}", startup.global_notes) },
        ];
        Plan { skills, identity, settings, mcp, disallowed, allowed, add_dirs, external, print, sections, notes, rules_len }
    }

    /// The fingerprint's account part: the seat's binding, and once the
    /// secret of the registry row it bills was replaced, that replacement's
    /// generation (`#credential-N`, never the secret), so a warm CLI started
    /// on the old secret is replaced at the next turn boundary. A row never
    /// replaced prints as before.
    fn account_print(&self, ctx: &Ctx) -> String {
        let bound = ctx.account.clone().unwrap_or_default();
        let billed = if ctx.provider == catalog::OPENROUTER {
            Some(crate::openrouter::seat_key(&self.engine, ctx.account.as_deref()))
        } else {
            ctx.account.clone()
        };
        let generation = billed.and_then(|id| self.engine.accounts.view().get(&id).map(|a| a.credential)).unwrap_or(0);
        if generation > 0 { format!("{bound}#credential-{generation}") } else { bound }
    }

    /// Where this launch's CLI finds its startup instruction files: the same
    /// cwd and homes `claude_spec` and `ensure_codex` start it with.
    fn startup_inputs(&self, ctx: &Ctx) -> startup::Inputs {
        startup::with_globals(self.native_startup_inputs(ctx))
    }

    fn native_startup_inputs(&self, ctx: &Ctx) -> startup::Inputs {
        if ctx.harness.as_deref() == Some("opencode") { return startup::Inputs::None; }
        let codex = ctx.provider == catalog::OPENAI || ctx.harness.as_deref() == Some("codex-cli");
        if codex {
            let apikey = ctx.account.as_deref().and_then(|a| self.engine.accounts.view().get(a).map(|a| a.is_apikey())).unwrap_or(false);
            let home = if ctx.provider == catalog::OPENROUTER {
                self.engine.cfg.path("profiles").join("openrouter-codex")
            } else if ctx.provider == catalog::LANGSERVER {
                self.engine.cfg.path("profiles").join(LANGSERVER_CODEX_HOME)
            } else if apikey {
                self.engine.cfg.path("profiles").join(format!("openai-key-{}", ctx.account.clone().unwrap_or_default()))
            } else {
                self.config_dir_of(ctx.account.as_deref()).map(PathBuf::from).unwrap_or_else(codexrt::default_home)
            };
            return startup::Inputs::Codex { cwd: ctx.scratch.clone(), home };
        }
        if ctx.provider == catalog::GOOGLE {
            // a registered account's AGY runs with its folder as its home
            let home = match self.agy_login(ctx) {
                crate::providers::agy_auth::Login::Profile { home, .. } => home,
                crate::providers::agy_auth::Login::Primary => crate::rig::home_dir().unwrap_or_else(|| PathBuf::from(".")),
            };
            return startup::Inputs::Agy { home, cwd: ctx.scratch.clone() };
        }
        if ctx.provider == catalog::MUSE {
            // Match muse_account_env without creating profile directories or
            // reading a key. Ambient logins preserve the inherited XDG root.
            let view = self.engine.accounts.view();
            let profile = ctx.account.as_deref().and_then(|id| view.get(id)).and_then(|account| {
                if account.is_apikey() { Some(crate::providers::muse_key_root(&self.engine, &account.id)) }
                else { account.config_dir.as_ref().map(PathBuf::from) }
            });
            let config = profile.map(|root| root.join("config/muse")).unwrap_or_else(|| {
                super::global_instructions::Roots::current().map(|roots| roots.config.join("muse"))
                    .unwrap_or_else(|| PathBuf::from(".config/muse"))
            });
            return startup::Inputs::Muse { cwd: ctx.scratch.clone(), config };
        }
        let config = if ctx.provider == catalog::OPENROUTER {
            None
        } else if ctx.provider == catalog::LANGSERVER {
            Some(self.engine.cfg.path("profiles").join(LANGSERVER_CLAUDE_CONFIG).to_string_lossy().to_string())
        } else {
            self.config_dir_of(ctx.account.as_deref())
        };
        let add_dirs = scope::claude_dirs(&ctx.effective).0.iter()
            .filter_map(|d| d["path"].as_str()).map(PathBuf::from).collect();
        startup::Inputs::Claude {
            cwd: ctx.scratch.clone(),
            config: config.map(PathBuf::from).unwrap_or_else(claude::default_config_dir),
            home: crate::rig::home_dir().unwrap_or_else(|| PathBuf::from(".")),
            add_dirs,
        }
    }

    /// Resolve only a login this launcher actually uses. OpenRouter routes bill
    /// their own key; Antigravity uses its ambient sign-in or a registered
    /// account's own folder (`agy_auth::login_of`; an API-key row is neither).
    fn serving_account_of(&self, ctx: &Ctx) -> Option<String> {
        if ctx.provider == catalog::OPENROUTER { return None; }
        let view = self.engine.accounts.view();
        let account = view.get(ctx.account.as_deref()?)?;
        let agy_own = ctx.provider == catalog::GOOGLE
            && (account.ambient || crate::providers::agy_auth::login_of(&view, Some(&account.id)) != crate::providers::agy_auth::Login::Primary);
        if account.provider != ctx.provider || (ctx.provider == catalog::GOOGLE && !agy_own) {
            return None;
        }
        Some(account.id.clone())
    }

    /// The Antigravity sign-in this seat's next process runs on: a registered
    /// account's own folder, or the user's own sign-in.
    fn agy_login(&self, ctx: &Ctx) -> crate::providers::agy_auth::Login {
        crate::providers::agy_auth::login_of(&self.engine.accounts.view(), ctx.account.as_deref())
    }

    fn config_dir_of(&self, account: Option<&str>) -> Option<String> {
        let acc = account?;
        let view = self.engine.accounts.view();
        let a = view.get(acc)?;
        if a.is_apikey() {
            None
        } else {
            a.config_dir.clone()
        }
    }

    /// An inactive account (App settings › Providers) serves no new turn:
    /// the agent's mail waits, and a running turn finishes.
    /// Pre-turn usage-limit refusals are intentionally omitted: every provider
    /// tries its turn and freezes on a real provider refusal.
    fn account_gate(&self, ctx: &Ctx, route: Option<&OrRoute>) -> Result<()> {
        if let Some(why) = &ctx.tier_error {
            return Err(anyhow!("{why}"));
        }
        // an OpenRouter seat bills the stored key, not an account
        if route.is_some() {
            return Ok(());
        }
        if self.engine.catalog.antigravity_claude(&ctx.tier) && !self.engine.settings.antigravity_claude_enabled() {
            return Err(anyhow!("Claude models through Antigravity are turned off in App settings > Runtime"));
        }
        let agy_login = self.agy_login(ctx);
        let view = self.engine.accounts.view();
        let acc = ctx.account.as_deref().and_then(|a| view.get(a));
        if ctx.provider == catalog::GOOGLE {
            // Inconclusive metadata reaches ensure_agy's bounded full check;
            // known auth refusals still stop before any subprocess can start.
            if let Some(failure) = crate::providers::agy_auth::blocked_for(&self.engine, &agy_login).filter(|e| !e.transient()) {
                return Err(anyhow!(failure));
            }
        }
        // a legacy org key never serves another org's turn (3.x parity F02)
        if let Some(a) = acc.filter(|a| !a.available_origin(&ctx.org_slug)) {
            return Err(anyhow!(
                "the account {} is an org key restricted to another organization; move this agent to another account",
                a.id
            ));
        }
        if let Some(lane) = crate::org_accounts::barred(&self.engine, &ctx.org_slug, &ctx.tier, ctx.account.as_deref()) {
            return Err(anyhow!("{lane} is not used by this org (Org settings › Accounts); the agent moves at its next turn"));
        }
        if crate::accounts::active(&self.engine, &ctx.provider, acc) {
            return Ok(());
        }
        match acc {
            Some(a) if !crate::accounts::is_ambient(a) => Err(anyhow!(
                "the account {} is inactive (App settings › Providers); activate it or move this agent to another account",
                a.id
            )),
            _ => Err(anyhow!(
                "the signed-in {} subscription is inactive (App settings › Providers); activate it or move this agent to another account",
                catalog::provider_label(&ctx.provider)
            )),
        }
    }

    /// The session an import placed for this agent, while it has not been gone on with here.
    #[nolog]
    async fn carried_session(&self) -> Option<String> {
        let client = self.engine.db.get().await.ok()?;
        client.query_opt("SELECT extra->'ported'->>'carried_session' FROM ot.agents WHERE id = $1", &[&self.id]).await.ok().flatten().and_then(|row| row.get(0))
    }

    /// The carried session was gone on with, or (`lost`) could not be: either way it is no
    /// longer one that was never tried, and a lost one leaves the handoff note due.
    #[nolog]
    async fn settle_carried_session(&self, lost: Option<&str>) {
        if let Ok(client) = self.engine.db.get().await {
            let _ = client.execute("UPDATE ot.agents SET extra = extra #- '{ported,carried_session}' WHERE id = $1 AND extra->'ported' ? 'carried_session'", &[&self.id]).await;
        }
        if let Some(why) = lost {
            self.flag_handoff(why).await;
        }
    }

    /// The earlier session is gone: the next turn starts with a handoff note.
    async fn flag_handoff(&self, why: &str) {
        if let Ok(client) = self.engine.db.get().await {
            let _ = client
                .execute(
                    "UPDATE ot.agents SET extra = jsonb_set(extra, '{handoff_due}', to_jsonb($2::text))
                      WHERE id = $1 AND NOT (extra ? 'handoff_due')
                        AND EXISTS (SELECT 1 FROM ot.convo c WHERE c.agent_id = $1)",
                    &[&self.id, &why],
                )
                .await;
        }
    }

    /// A due handoff (a provider switch, a session that could not be
    /// resumed): save the desk history to the agent's folder and return the
    /// note this turn starts with.
    async fn take_handoff(&mut self, ctx: &Ctx) -> Result<Option<String>> {
        let client = self.engine.db.get().await?;
        let why: Option<String> = client
            .query_one("SELECT extra->>'handoff_due' FROM ot.agents WHERE id = $1", &[&self.id])
            .await?
            .get(0);
        let Some(why) = why.or_else(|| ctx.handoff_due.clone()) else { return Ok(None) };
        let saved = match convo::save_history(&client, self.id, &ctx.scratch).await {
            Ok(p) => Some(p),
            Err(e) => {
                tracing::warn!(agent = %self.name, error = %format!("{e:#}"), "the earlier conversation could not be saved");
                None
            }
        };
        let note = convo::handoff_note(&client, self.id, &why, saved.as_deref()).await?;
        client
            .execute("UPDATE ot.agents SET extra = extra - 'handoff_due' - 'mooted_ask' WHERE id = $1", &[&self.id])
            .await?;
        tracing::info!(agent = %self.name, why = %why, "handoff note for a fresh session");
        Ok(Some(note))
    }

    /// Move an OpenRouter or language model server seat onto the harness it
    /// should run on (`want`: its own choice, or what it follows changed),
    /// inside `start_turn`'s admission transaction (its row locked), before
    /// any mail is claimed. A seat never stamped is only stamped. A seat with
    /// a session ends it: the next turn starts a fresh session with a summary
    /// (the whole conversation saved in its folder), a new provider cache
    /// namespace, as a model switch across harnesses does.
    async fn cross_harness(&mut self, tx: deadpool_postgres::Transaction<'_>, ctx: &Ctx, want: &str) -> Result<()> {
        let Some(was) = ctx.harness_stamp.clone() else {
            tx.execute("UPDATE ot.agents SET extra = coalesce(extra, '{}'::jsonb) || jsonb_build_object('harness', $2::text) WHERE id = $1",
                &[&self.id, &want]).await?;
            crate::harnesses::clear_off_elsewhere(&self.engine, &*tx, Some(self.id)).await?;
            tx.commit().await?;
            return Ok(());
        };
        let why = crate::harnesses::switch_why(&ctx.provider, ctx.harness_pinned, want, &was);
        let session = ctx.session_id.clone();
        tx.execute(
            "UPDATE ot.agents SET session_id = NULL, occupancy = NULL, occupancy_est = true,
                    extra = CASE WHEN $3 THEN jsonb_set(coalesce(extra, '{}'::jsonb) - 'cache_receipt', '{handoff_due}', to_jsonb($4::text))
                                 ELSE coalesce(extra, '{}'::jsonb) END || jsonb_build_object('harness', $2::text),
                    row_version = row_version + 1
              WHERE id = $1",
            &[&self.id, &want, &session.is_some(), &why],
        )
        .await?;
        // the levels are the new harness's from here on
        crate::harnesses::clear_off_elsewhere(&self.engine, &*tx, Some(self.id)).await?;
        if session.is_some() {
            tx.execute(
                "UPDATE ot.agent_sessions SET ended_at = now(), end_reason = 'harness switch' WHERE agent_id = $1 AND ended_at IS NULL",
                &[&self.id],
            )
            .await?;
            crate::domain::asks::moot_for_fresh_session(&tx, self.id,
                "the asking session was replaced by a harness switch; the fresh session never posed it").await?;
        }
        tx.commit().await?;
        tracing::info!(agent = %self.name, from = %was, to = %want, pinned = ctx.harness_pinned, fresh_session = session.is_some(),
            "harness switch at the turn boundary");
        if session.is_some() {
            let client = self.engine.db.get().await?;
            let row = json!({ "role": "system", "kind": "compact", "ts": now_iso(), "tokens": token_counts::not_counted(token_counts::SUMMARY_NEXT),
                              "text": format!("Harness switch: {why}, so the agent continues on a fresh session with a summary") });
            self.convo.append(&client, row).await?;
        }
        self.receipt = None;
        self.sent_print = None;
        self.close_proc().await;
        self.reconfigured = true;
        self.changed(vec![Change::Agent(self.id), Change::Asks, Change::Docket]);
        Ok(())
    }

    /// "Reset a session before a known-cold turn" (cheap compact; Org
    /// settings › Policies, or the agent's ⚙): when the prompt cache is known
    /// to be cold and the context is fuller than the setting's occupancy, the
    /// turn starts a fresh session seeded with a digest instead of re-reading
    /// the whole old one at full price. An unknown forecast never resets.
    /// Returns the note the turn's prompt starts with.
    async fn cold_reset(&mut self, ctx: &mut Ctx) -> Result<Option<String>> {
        let Some(session) = ctx.session_id.clone() else { return Ok(None) };
        if self.forecast_for(ctx)["precompact_action"] != "will_compact" {
            return Ok(None);
        }
        // load_ctx just sampled these facts for this admission; use the same
        // measured-context gate as the desk's forecast.
        let used = ctx.occupancy.unwrap_or_default();
        let window = ctx.context_window.unwrap_or_default();
        let client = self.engine.db.get().await?;
        // the whole conversation stays readable in the agent's folder (sign-off I2)
        let saved = match convo::save_history(&client, self.id, &ctx.scratch).await {
            Ok(p) => Some(p),
            Err(e) => {
                tracing::warn!(agent = %self.name, error = %format!("{e:#}"), "the earlier conversation could not be saved");
                None
            }
        };
        let note = convo::handoff_note(
            &client,
            self.id,
            "the prompt cache had expired, so your context was compacted before this turn",
            saved.as_deref(),
        )
        .await?;
        client
            .execute(
                "UPDATE ot.agents SET session_id = NULL, occupancy = NULL, occupancy_est = true,
                        extra = extra - 'cache_receipt', row_version = row_version + 1
                  WHERE id = $1",
                &[&self.id],
            )
            .await?;
        client
            .execute(
                "UPDATE ot.agent_sessions SET ended_at = now(), end_reason = 'cheap compact (cold cache)'
                  WHERE agent_id = $1 AND session_id = $2",
                &[&self.id, &session],
            )
            .await?;
        let row = json!({ "role": "system", "kind": "compact", "ts": now_iso(), "tokens": token_counts::not_counted(token_counts::SUMMARY_NEXT),
                          "text": "Context compacted before this turn: the prompt cache had expired, so the agent continues on a fresh session with a summary" });
        self.convo.append(&client, row).await?;
        drop(client);
        tracing::info!(agent = %self.name, used, window, "cheap compact before a cold-cache turn");
        ctx.session_id = None;
        ctx.occupancy = None;
        ctx.context_measured = false;
        self.receipt = None;
        self.sent_print = None;
        self.forecast = self.forecast_for(ctx);
        self.publish();
        self.changed(vec![Change::Agent(self.id)]);
        self.close_proc().await;
        self.reconfigured = true;
        Ok(Some(note))
    }

    /// The 3.x after-turn threshold split, plus an admission backstop. All
    /// decisions read current facts under the agent row lock. Clearing both
    /// the session and its measurement prevents a second cut at admission.
    async fn size_reset(&mut self, stage: &str, cli_compacted: bool) -> Result<bool> {
        let mut client=self.engine.db.get().await?;
        let tx=client.transaction().await?;
        let r=tx.query_one("SELECT a.session_id,a.occupancy,a.context_window,a.occupancy_est OR a.compacted_unrun,a.state,a.extra->>'bearer_state',a.last_status->>'status',o.settings->'compact_at',a.halt IS NOT NULL OR a.frozen IS NOT NULL OR o.killswitch IS NOT NULL,a.tier FROM ot.agents a JOIN ot.orgs o ON o.id=a.org_id WHERE a.id=$1 FOR UPDATE OF a", &[&self.id]).await?;
        let session:Option<String>=r.get(0);
        let used:Option<i32>=r.get(1);
        let window:Option<i32>=r.get(2);
        let org_threshold=crate::feed::groups::compact_frac(&r.get::<_,Option<Value>>(7).unwrap_or(Value::Null));
        let tier:String=r.get(9);
        let provider=self.engine.catalog.tier(&tier).map(|t|t.provider).unwrap_or("");
        let threshold=super::context_reset::size_threshold(provider,window,org_threshold);
        let state:String=r.get(4);
        let status:Option<String>=r.get(6);
        let skip=super::context_reset::size_gate(used,window,!r.get::<_,bool>(3),threshold,
            session.is_some(),state=="live"&&!r.get::<_,bool>(8),r.get::<_,Option<String>>(5).is_some(),
            stage=="after_turn"&&status.as_deref()==Some("working"),cli_compacted);
        if let Some(reason)=skip {
            tracing::info!(agent=self.id,stage,reason,?used,?window,threshold,?status,"context size compaction skipped");
            tx.rollback().await?; return Ok(false);
        }
        let why=if stage=="admission" {"your measured context reached the compaction threshold before this turn"}
            else {"your measured context reached the compaction threshold after the previous turn"};
        let reason=if stage=="admission" {"context size (admission)"} else {"context size (after turn)"};
        tx.execute("UPDATE ot.agents SET session_id=NULL,occupancy=NULL,occupancy_est=true,compacted_unrun=true,extra=jsonb_set(extra-'cache_receipt','{handoff_due}',to_jsonb($2::text)),row_version=row_version+1 WHERE id=$1", &[&self.id,&why]).await?;
        tx.execute("UPDATE ot.agent_sessions SET ended_at=now(),end_reason=$3 WHERE agent_id=$1 AND session_id=$2 AND ended_at IS NULL", &[&self.id,&session,&reason]).await?;
        tx.commit().await?;
        let row=json!({"role":"system","kind":"compact","ts":now_iso(),"tokens":token_counts::not_counted(token_counts::SUMMARY_NEXT),"text":format!("Context compacted: {why}; continuing in a fresh session with a summary.")});
        self.convo.append(&client,row).await?;
        drop(client);
        self.receipt=None;
        self.sent_print=None;
        self.close_proc().await;
        self.reconfigured=true;
        self.changed(vec![Change::Agent(self.id),Change::History(self.id)]);
        tracing::info!(agent=self.id,stage,?used,?window,threshold,"context size compaction completed");
        Ok(true)
    }

    /// The language model server's window filled and the CLI could not compact the
    /// conversation: as a cheap compact does, the agent goes on in a fresh
    /// session that starts with a handoff note (the whole conversation saved
    /// in its folder), and a system message wakes it to carry on. `run`: the
    /// how-manieth fresh session in a row; only the first one tells it and
    /// its superior with the fresh-session notice (once, not at every retry).
    async fn fresh_after_full(&mut self, run: i64) -> Result<()> {
        let mut client = self.engine.db.get().await?;
        let tx = client.transaction().await?;
        let session: Option<String> =
            tx.query_one("SELECT session_id FROM ot.agents WHERE id = $1", &[&self.id]).await?.get(0);
        tx.execute(
            "UPDATE ot.agents SET session_id = NULL, occupancy = NULL, occupancy_est = true, compacted_unrun = true,
                    extra = jsonb_set(extra - 'cache_receipt', '{handoff_due}', to_jsonb($2::text)),
                    row_version = row_version + 1
              WHERE id = $1",
            &[&self.id, &"your context window filled up and your CLI could not compact the conversation"],
        )
        .await?;
        if let Some(s) = &session {
            tx.execute(
                "UPDATE ot.agent_sessions SET ended_at = now(), end_reason = 'context full (fresh session)'
                  WHERE agent_id = $1 AND session_id = $2 AND ended_at IS NULL",
                &[&self.id, s],
            )
            .await?;
        }
        let told = if run == 1 {
            crate::domain::lifecycle::record(&tx, self.org_id, "cheap_compact", "@system", Some(self.id),
                &json!({ "old_session": session.clone().unwrap_or_default(),
                         "why": "its context window filled up and its CLI could not compact the conversation" }))
            .await?
        } else {
            Vec::new()
        };
        tx.commit().await?;
        let row = json!({ "role": "system", "kind": "compact", "ts": now_iso(), "tokens": token_counts::not_counted(token_counts::SUMMARY_NEXT),
                          "text": "The context window filled up and the CLI could not compact the conversation: the agent goes on in a fresh session with a summary" });
        self.convo.append(&client, row).await?;
        drop(client);
        crate::changes::notify_id(&self.engine, self.org_id, told.iter().copied().map(Change::Mailbox).collect());
        crate::runtime::notify_running_many(&self.engine, told);
        tracing::info!(agent = %self.name, old_session = ?session, "fresh session: the context filled and the CLI could not compact it");
        self.receipt = None;
        self.sent_print = None;
        self.reconfigured = true;
        crate::domain::mail::system_event(&self.engine, self.org_id, self.id,
            "Your context window filled up and your CLI could not compact the conversation, so you now run on a fresh \
             session: the note above has what you were working on. Carry on where you left off.",
            false, None)
        .await
    }

    #[nolog]
    async fn skill_use(&mut self, ctx: &Ctx, plan: &Plan) -> Result<crate::providers::skills::retention::Lease> {
        let snapshot = plan.skills.materialize(&self.engine.cfg.data_root)?;
        self.convo.set_skill_registry(&plan.skills, &self.engine.cfg.data_root);
        let mut paths = skill_folders(ctx);
        paths.push(snapshot);
        crate::providers::skills::retention::hold(&self.engine, paths, ctx.session_id.clone(), ctx.generation).await
    }

    /// The Claude CLI launch for this agent's next turn: binary, launch
    /// files, environment and session. `keepalive`: the same launch as a
    /// disposable prompt-cache read (`SpawnSpec::keepalive`). Also returns the
    /// config folder the CLI keeps its sessions under (None: the default).
    async fn claude_spec(&self, ctx: &Ctx, route: Option<&OrRoute>, plan: &Plan, keepalive: bool) -> Result<(SpawnSpec, Option<String>)> {
        // a CLI replaced off the loop finishes closing before another starts
        if let Some(c) = self.closing.clone() {
            c.await;
        }
        claude_spec_for(&self.engine, self.id, self.org_id, ctx, route, plan, keepalive).await
    }

    async fn ensure_proc(&mut self, ctx: &Ctx) -> Result<()> {
        if let Some(why) = &ctx.tier_error {
            return Err(anyhow!("{why}"));
        }
        // The S4U boot warning comes from the cached credential context
        // (probed at start and on session change), never a probe per spawn.
        let route = if ctx.provider == catalog::OPENROUTER {
            Some(self.openrouter_route(ctx).await?)
        } else if ctx.provider == catalog::LANGSERVER {
            Some(self.langserver_route(ctx).await?)
        } else {
            None
        };
        self.account_gate(ctx, route.as_ref())?;
        if ctx.harness.as_deref() == Some("opencode") {
            let route = route.as_ref().ok_or_else(|| anyhow!("OpenCode requires an OpenRouter or language model server lane"))?;
            return boxed(|| self.ensure_acp(ctx, route)).await;
        }
        if ctx.provider == catalog::OPENAI || route.as_ref().map(|r| r.codex).unwrap_or(false) {
            return boxed(|| self.ensure_codex(ctx, route.as_ref())).await;
        }
        if ctx.provider == catalog::GOOGLE {
            return boxed(|| self.ensure_agy(ctx)).await;
        }
        if ctx.provider == catalog::MUSE {
            return boxed(|| self.ensure_muse(ctx)).await;
        }
        if ctx.provider != catalog::CLAUDE && route.is_none() {
            return Err(anyhow!("{} agents cannot run on this engine build yet", catalog::provider_label(&ctx.provider)));
        }
        if route.is_none() && !self.engine.settings.provider_enabled(catalog::CLAUDE) {
            return Err(anyhow!("Claude is turned off in App settings"));
        }
        let plan = self.plan(ctx);
        let want = self.want_hosted(ctx);
        let reuse = match self.proc.as_mut() {
            Some(p) => {
                !p.is_codex() && !p.is_agy() && !p.is_muse() && !p.is_acp() && self.proc_print.as_ref().is_some_and(|pp| pp.same_but_prompt_text(&plan.print)) && !self.reconfigured && p.alive()
                    && p.hosted_in() == want
            }
            None => false,
        };
        if reuse {
            return Ok(());
        }
        boxed(|| self.close_proc()).await;
        self.reconfigured = false;
        // a CLI launched off the loop for these settings: this turn takes it
        if let Some((fit, proc, lease)) = self.take_launch(&Self::launch_key(ctx, &plan, want)).await {
            return self.install_claude(fit, proc, lease).await;
        }
        let skill_use = self.skill_use(ctx, &plan).await?;
        let (mut spec, _) = self.claude_spec(ctx, route.as_ref(), &plan, false).await?;
        spec.host = want;
        let fit = Fit {
            session: ctx.session_id.clone(),
            provider: ctx.provider.clone(),
            generation: ctx.generation,
            resume: spec.resume.clone(),
            effort: spec.effort.clone(),
            print: plan.print,
            sections: plan.sections,
            notes: plan.notes,
            external: plan.external,
        };
        let caller = Caller { org_id: self.org_id, org_slug: ctx.org_slug.clone(), agent_id: self.id, name: ctx.name.clone() };
        let proc = boxed(|| ClaudeProc::spawn(self.engine.clone(), spec, caller, self.tx.clone())).await?;
        self.install_claude(fit, proc, skill_use).await
    }

    /// A started Claude CLI becomes this agent's: its session is recorded,
    /// its skills held, its launch remembered; lines it sent while it was
    /// launched off the loop are handed back first.
    async fn install_claude(&mut self, fit: Fit, proc: ClaudeProc, skill_use: crate::providers::skills::retention::Lease) -> Result<()> {
        let session_id = proc.session_id.clone();
        if fit.session.is_some() && fit.resume.as_deref() != Some(session_id.as_str()) {
            self.flag_handoff("its previous session could not be resumed").await;
        }
        if fit.resume.as_deref() != Some(session_id.as_str()) {
            // a new session: its cost counter starts at zero
            self.cost_seen = 0.0;
            let client = self.engine.db.get().await?;
            client
                .execute(
                    "UPDATE ot.agents SET session_id = $2, provider = $3,
                            extra = jsonb_set(extra, '{cost_seen}', '0'::jsonb) WHERE id = $1",
                    &[&self.id, &session_id, &fit.provider],
                )
                .await?;
            client
                .execute(
                    "INSERT INTO ot.agent_sessions (agent_id, generation, provider, session_id) VALUES ($1, $2, $3, $4)",
                    &[&self.id, &fit.generation, &fit.provider, &session_id],
                )
                .await?;
            // this session starts with the text just launched: record it, so later
            // changes are delivered as a turn block (runtime/prompt_sections.rs)
            let held = super::prompt_sections::record(&session_id, &fit.sections);
            if let Err(e) = crate::runtime::envelope::commit(&self.engine, self.id, &json!({ "prompt_sections": held })).await {
                tracing::info!(agent = %self.name, error = %format!("{e:#}"), "prompt section digests not stored");
            }
        }
        self.engine.credential_bridge.bind(self.id,proc.pid);
        crate::providers::skills::retention::remember(&self.engine, self.id, &skill_use, Some(&session_id)).await;
        self.proc_skills = Some(skill_use);
        crate::providers::skills::retention::schedule(&self.engine);
        self.proc = Some(Proc::Claude(proc));
        self.proc_print = Some(fit.print);
        self.proc_notes = Some(fit.notes);
        self.proc_effort = fit.effort;
        self.provider = fit.provider;
        self.replay.extend(self.launch_held.drain(..));
        self.mcp = McpState { last_turn_count: self.mcp.last_turn_count, ..McpState::default() };
        if !fit.external.is_empty() {
            self.mcp.waiting = true;
            self.mcp.state = Some("connecting".into());
            self.mcp.reason = Some(format!("connecting to {}", fit.external.join(", ")));
        }
        self.publish();
        if !fit.external.is_empty() && self.engine.settings.wait_for_mcp_tools() {
            self.wait_for_mcp(&fit.external).await;
        }
        Ok(())
    }

    /// Where this agent's next CLI starts (`session_host::wanted`): in the
    /// operator's signed-in session while the sign-in helper hosts, else here
    /// in Session 0. A warm CLI elsewhere is replaced at this turn's start,
    /// never during a turn; one that still holds background work stays where
    /// it is, since replacing it would end that work, and moves at a later turn.
    /// (Codex decides in `codex_seat`, with its sandbox.)
    fn want_hosted(&mut self, ctx: &Ctx) -> Option<u32> {
        let bypass = ctx.effective["permission_mode"].as_str() == Some("bypassPermissions");
        self.bypass_seat = bypass;
        self.session_pref = ctx.session_pref.clone();
        let use_id = self.use_session.take();
        let want = crate::runtime::session_host::wanted(&self.engine, bypass, &self.session_pref, use_id);
        let (placed, held) = match self.proc.as_ref() {
            Some(p) if self.bg_pending() && p.hosted_in() != want => (p.hosted_in(), true),
            _ => (want, false),
        };
        self.placed_why = self.why_session0(placed, use_id, held);
        placed
    }

    /// Why a CLI placed in `placed` runs in Session 0, for the Session 0
    /// badge: None when it does not (or the engine is not in Session 0).
    fn why_session0(&self, placed: Option<u32>, use_id: Option<u32>, held: bool) -> Option<crate::runtime::session_host::Why> {
        use crate::runtime::session_host as sh;
        if placed.is_some() || !codexrt::session0() {
            return None;
        }
        let sessions = sh::host_sessions(&self.engine);
        let own_choice = use_id == Some(0)
            || self.session_pref == sh::Pref::Session0
            || (!sessions.is_empty() && sh::choose(&sessions, &self.session_pref, use_id).is_none());
        Some(sh::why_session0(self.engine.credential_bridge.user_signed_in(), own_choice, held))
    }

    /// Where this agent's CLI runs now and where its next turn's will, for
    /// orgtree_session (docket let-agents-query-machine-sign-in-state-and-which):
    /// the choice `want_hosted` and `codex_seat` would make if that turn
    /// started now. `this_turn` is null while no CLI runs.
    fn session_view(&self) -> Value {
        let s0 = codexrt::session0();
        let place = |hosted: Option<u32>| if hosted.is_some() || !s0 { SIGNED_IN } else { SESSION0 };
        let own = crate::runtime::session_host::engine_session();
        let want = crate::runtime::session_host::wanted(&self.engine, self.bypass_seat, &self.session_pref, self.use_session);
        let current = self.proc.as_ref().map(|p| p.hosted_in());
        // a CLI holding background work stays where it is (not Codex's)
        let held = self.proc.as_ref().is_some_and(|p| !p.is_codex() && self.bg_pending() && p.hosted_in() != want);
        let next = if held { current.flatten() } else { want };
        json!({
            "this_turn": current.map(place),
            "this_session": current.map(|c| c.unwrap_or(own)),
            "next_turn": place(next),
            "next_session": next.unwrap_or(own),
            "held_by_background_work": held,
            "preference": crate::runtime::session_host::pref_value(&self.session_pref),
            "use": self.use_session,
        })
    }

    /// Whether the sign-in helper that started the CLI (`host`) is gone,
    /// given `SESSION_GONE_WAIT` to go: that helper, not the last one.
    async fn session_gone(&self, host: Option<crate::runtime::session_host::Host>) -> bool {
        let Some(host) = host else { return false };
        let until = Instant::now() + SESSION_GONE_WAIT;
        loop {
            if helper_gone(host, &self.engine.credential_bridge.helpers()) {
                return true;
            }
            if Instant::now() >= until {
                return false;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    /// Where the agent's last turn ran (`SIGNED_IN`, `SESSION0`) and why
    /// Session 0 (`session_host::Why::code`), if it ran one.
    async fn last_placement(&self) -> (Option<String>, Option<String>) {
        let Ok(client) = self.engine.db.get().await else { return (None, None) };
        match client.query_one("SELECT extra->>'session', extra->>'session_reason' FROM ot.agents WHERE id = $1", &[&self.id]).await {
            Ok(row) => (row.get(0), row.get(1)),
            Err(_) => (None, None),
        }
    }

    /// Every turn start waits for the sign-in helper while the user is signed
    /// in and none hosts (decision 94, invariants 3 and 5), at most
    /// `SESSION_SETTLE` after the engine's start or after a helper last
    /// hosted, so a restart, an update or a helper's own restart is no move out
    /// of the signed-in session and back. Signed out, or by the agent's own
    /// Session 0 choice, the turn starts at once. A turn that waited the grace
    /// out starts in Session 0, logged once per stretch without a helper.
    /// Warming waits the same way (`warm`).
    async fn session_settle(&mut self, pref: &crate::runtime::session_host::Pref, what: Settling) {
        use crate::runtime::session_host::{falls_back_for_want_of_helper, turn_waits_for_helper, Pref, Settle};
        if !codexrt::session0() {
            return;
        }
        let skip = self.use_session == Some(0) || (self.use_session.is_none() && *pref == Pref::Session0);
        let start_ms = self.engine.boot.started_at.timestamp_millis();
        let bridge = &self.engine.credential_bridge;
        let standalone = self.engine.cfg.standalone;
        let reading = || Settle {
            skip,
            standalone,
            hosting: !bridge.placement_hosting().is_empty(),
            signed_in: bridge.user_signed_in(),
            now_ms: Utc::now().timestamp_millis(),
            start_ms,
            last_hosting_ms: bridge.last_hosting_ms(),
        };
        let waited = Instant::now();
        let mut last = reading();
        if turn_waits_for_helper(&last) {
            loop {
                tokio::select! {
                    _ = self.engine.shutdown.cancelled() => return,
                    _ = tokio::time::sleep(Duration::from_millis(250)) => {}
                }
                last = reading();
                if !turn_waits_for_helper(&last) {
                    break;
                }
            }
            if last.hosting {
                let waited_ms = waited.elapsed().as_millis() as u64;
                match what {
                    Settling::Turn => tracing::info!(agent = %self.name, waited_ms, "the turn waited for the sign-in helper, which connected"),
                    Settling::Warm => tracing::info!(agent = %self.name, waited_ms, "warming waited for the sign-in helper, which connected"),
                    Settling::ByHand => tracing::info!(agent = %self.name, waited_ms, "the CLI started by hand waited for the sign-in helper, which connected"),
                }
                return;
            }
        }
        // Session 0 for want of a helper while the user is signed in: the
        // grace ran out during this turn's wait or before the turn arrived
        // (rig-sol-b's finding on a1f6c43). Logged once per stretch.
        if falls_back_for_want_of_helper(&last) && bridge.first_fallback() {
            tracing::warn!(seconds = SESSION_SETTLE.as_secs(), waited_ms = waited.elapsed().as_millis() as u64,
                "the sign-in helper did not connect in time while the user is signed in; turns start in Session 0 until it does");
        }
    }

    /// Where this turn's CLI runs, against where the agent's last turn ran
    /// (persisted, so a restart that comes back in the same session is no
    /// move). The restart notice says where the engine itself runs ("Engine
    /// session at start", decision 93), not this turn. A real move between
    /// Session 0 and the operator's signed-in session is told in this turn,
    /// both ways (the user, 2026-10-16 09:37Z, 09:37:53Z and 09:37:58Z). An
    /// engine not in Session 0 runs every CLI in the signed-in session.
    async fn session_notes(&mut self) {
        let Some(hosted) = self.proc.as_ref().map(|p| p.hosted()) else { return };
        let now = if hosted || !codexrt::session0() { SIGNED_IN } else { SESSION0 };
        // and why Session 0, for the Session 0 badge (tree `session_placement`)
        let reason = (now == SESSION0).then(|| {
            self.placed_why
                .unwrap_or_else(|| crate::runtime::session_host::why_session0(self.engine.credential_bridge.user_signed_in(), false, false))
                .code()
        });
        let (before, before_reason) = self.last_placement().await;
        if before.as_deref() == Some(now) && before_reason.as_deref() == reason {
            return;
        }
        if let Ok(client) = self.engine.db.get().await {
            let _ = client
                .execute("UPDATE ot.agents SET extra = coalesce(extra, '{}'::jsonb)
                            || jsonb_build_object('session', $2::text, 'session_reason', $3::text, 'session_at', $4::text) WHERE id = $1",
                    &[&self.id, &now, &reason, &now_iso()])
                .await;
        }
        self.org.feed.invalidate([crate::feed::Key::Agent(self.id)]);
        if before.as_deref() == Some(now) {
            return;
        }
        // an agent's first turn ever is no move
        if before.is_none() {
            return;
        }
        tracing::info!(agent = %self.name, from = before.as_deref().unwrap_or(""), to = now, "the agent moved between sessions at this turn");
        if let Err(e) = crate::domain::runtime_notices::session_moved(&self.engine, self.org_id, self.id, now == SIGNED_IN).await {
            tracing::warn!(agent = %self.name, error = %format!("{e:#}"), "the session notice could not be sent");
        }
    }

    /// Start (or keep) the agent's Codex app-server on its thread.
    /// The Codex seat's sandbox and whether the sign-in helper hosts it: the
    /// one chosen for this launch while its inputs hold, else a fresh choice.
    fn codex_seat(&self, may_write: bool, pm: &str) -> (codexrt::Sandbox, Option<u32>) {
        match &self.codex_seat {
            Some((w, p, sb, hosted)) if *w == may_write && p == pm => (*sb, *hosted),
            _ => codexrt::seat_sandbox(&self.engine, may_write, pm, &self.session_pref, None),
        }
    }

    async fn ensure_codex(&mut self, ctx: &Ctx, route: Option<&OrRoute>) -> Result<()> {
        if route.is_none() && !self.engine.settings.provider_enabled(catalog::OPENAI) {
            return Err(anyhow!("OpenAI is turned off in App settings"));
        }
        // decided once, before the prompt is built: a changed placement (the
        // helper came or went) relaunches the Codex where the turn runs it
        let hosted = {
            let pm = ctx.effective["permission_mode"].as_str().unwrap_or("acceptEdits");
            let may_write = ctx.effective["tools"].get("edit").and_then(Value::as_bool).unwrap_or(true) && pm != "plan";
            self.session_pref = ctx.session_pref.clone();
            let use_id = self.use_session.take();
            let (sb, hosted) = codexrt::seat_sandbox(&self.engine, may_write, pm, &self.session_pref, use_id);
            self.placed_why = self.why_session0(hosted, use_id, false);
            self.codex_seat = Some((may_write, pm.to_string(), sb, hosted));
            self.bypass_seat = codexrt::sandbox(may_write, pm, false).mode == "danger-full-access";
            hosted
        };
        let plan = self.plan(ctx);
        // where it runs as well as its prompt, as for every other harness: a
        // full-access seat's sandbox, and so its prompt, is the same in both
        // sessions, and its Codex parked in Session 0 ran the turns there
        // while the helper hosted (alpha.34, 2026-10-22; invariant 3)
        let reuse = match self.proc.as_mut() {
            Some(p) => p.is_codex() && self.proc_print.as_ref() == Some(&plan.print) && !self.reconfigured && p.alive() && p.hosted_in() == hosted,
            None => false,
        };
        if reuse {
            return Ok(());
        }
        boxed(|| self.close_proc()).await;
        self.reconfigured = false;
        let skill_use = self.skill_use(ctx, &plan).await?;
        let view = self.engine.accounts.view();
        let account = if route.is_some() { None } else { ctx.account.as_deref().and_then(|a| view.get(a).cloned()) };
        let apikey = account.as_ref().map(|a| a.is_apikey()).unwrap_or(false);
        let exe = match self.engine.providers.codex_path() {
            Some(p) => p,
            None => tokio::task::spawn_blocking(crate::providers::locate_codex)
                .await
                .ok()
                .flatten()
                .map(|(p, _)| p)
                .ok_or_else(|| anyhow!("the Codex CLI is not installed on this machine"))?,
        };
        std::fs::create_dir_all(&ctx.scratch)?;
        // a key account runs in its own empty home, so the ambient login never bills it
        let local = route.and_then(|r| r.local.as_ref());
        let (codex_home, api_key) = if route.is_some() {
            // its own home: the host login never holds OpenRouter (or
            // language model server) threads, and no login is ever sent to a server
            let home = self.engine.cfg.path("profiles").join(if local.is_some() { LANGSERVER_CODEX_HOME } else { "openrouter-codex" });
            std::fs::create_dir_all(&home)?;
            (Some(home.to_string_lossy().to_string()), None)
        } else if apikey {
            let key = ctx.api_key.clone().ok_or_else(|| anyhow!("the API-key account has no key stored"))?;
            let id = ctx.account.clone().unwrap_or_default();
            let home = self.engine.cfg.path("profiles").join(format!("openai-key-{id}"));
            std::fs::create_dir_all(&home)?;
            (Some(home.to_string_lossy().to_string()), Some(key))
        } else {
            (self.config_dir_of(ctx.account.as_deref()), None)
        };
        let tools = &ctx.effective["tools"];
        let on = |k: &str| tools.get(k).and_then(Value::as_bool).unwrap_or(true);
        let pm = ctx.effective["permission_mode"].as_str().unwrap_or("acceptEdits");
        let may_write = on("edit") && pm != "plan";
        let (sandbox, hosted) = self.codex_seat(may_write, pm);
        // a hosted seat falls back to Session 0 if the helper cannot start it
        let host = hosted.map(|session| (codexrt::sandbox(may_write, pm, true), session));
        let servers = plan.mcp["mcpServers"].as_object().cloned().unwrap_or_default();
        let external: serde_json::Map<String, Value> = servers.into_iter().filter(|(k, _)| k != "orgtree").collect();
        let (mut config, _attached) = codexrt::mcp_overrides(&external);
        if let Some(l) = local {
            // the server's model catalog (checked against this Codex), its
            // window and the org's compaction threshold come with it
            let catalog = match (crate::langserver::server(&self.engine, &l.server), codex_home.as_deref()) {
                (Some(s), Some(home)) => crate::langserver::codex_catalog_file(&exe, std::path::Path::new(home), &s).await,
                _ => None,
            };
            let mut gateway = crate::langserver::codex_overrides(l, ctx.compact_at, catalog.as_deref());
            gateway.append(&mut config);
            config = gateway;
        } else if route.is_some() {
            let mut gateway = crate::openrouter::codex_overrides(&ctx.model);
            gateway.append(&mut config);
            config = gateway;
        }
        // a workspace-write sandbox confines writes to the working folder: the
        // reports' folders, read and write, become further writable roots
        // (reads are not confined); a grant's folders are unchanged
        let report_roots: Vec<String> = ctx.effective["add_dirs"].as_array().into_iter().flatten()
            .filter(|d| scope::is_report_folder(d) && d["mode"] == "rw")
            .filter_map(|d| d["path"].as_str().map(str::to_string)).collect();
        if let Some(roots) = codexrt::writable_roots_override(&report_roots) {
            config.push("-c".into());
            config.push(roots);
        }
        // the org's compaction threshold (Org settings › Basic), in tokens
        let window = self.engine.catalog.tier(&ctx.tier).and_then(|t| t.context).map(|c| c as f64).or_else(|| {
            crate::openrouter::favorite(&self.engine, &ctx.tier).and_then(|f| f["context"].as_f64()).filter(|c| *c > 0.0)
        });
        if let Some(w) = window.filter(|_| local.is_none()) {
            config.push("-c".into());
            config.push(format!("model_auto_compact_token_limit={}", (w * ctx.compact_at) as i64));
        }
        let resume = ctx
            .session_id
            .clone()
            .filter(|_| ctx.session_provider.as_deref() == Some(ctx.provider.as_str()));
        // the thread may live under another account's Codex home
        if let Some(tid) = &resume {
            let mut others: Vec<std::path::PathBuf> =
                view.all().into_iter().filter(|a| a.provider == catalog::OPENAI).filter_map(|a| a.config_dir.clone()).map(Into::into).collect();
            if let Ok(entries) = std::fs::read_dir(self.engine.cfg.path("profiles")) {
                others.extend(entries.flatten().map(|e| e.path()).filter(|p| p.join("sessions").is_dir()));
            }
            let home = codex_home.clone();
            let tid = tid.clone();
            // and a resume keeps the tools the thread STARTED with unless its
            // rollout carries today's (sync_rollout_tools)
            let cards = codexrt::dynamic_tools(tools);
            let _ = tokio::task::spawn_blocking(move || {
                if codexrt::ensure_rollout(&tid, home.as_deref(), &others) {
                    codexrt::sync_rollout_tools(&tid, home.as_deref(), &cards);
                }
            }).await;
        }
        let bridge_env=self.engine.credential_bridge.environment(&self.engine,self.id,self.org_id,ctx.generation);
        config.extend(crate::credential_bridge::codex_overrides(&bridge_env));
        config.extend(super::tool_policy::codex_overrides(tools));
        let spec = CodexSpec {
            skills_root: plan.skills.materialize(&self.engine.cfg.data_root)?.join("skills"),
            exe,
            cwd: ctx.scratch.clone(),
            codex_home,
            api_key,
            model: ctx.model.clone(),
            // a gateway model that takes no reasoning gets no effort
            // the Codex model's own name for the saved level (its model/list levels)
            effort: Some(codexrt::codex_effort(&if route.is_none() {
                crate::providers::launch_effort(&self.engine, &ctx.tier, &ctx.model, &ctx.effort).0
            } else {
                ctx.effort.clone()
            }))
            .filter(|effort| !effort.is_empty())
            .filter(|_| route.map(|r| r.reasoning).unwrap_or(true)),
            sandbox,
            instructions: plan.identity.clone(),
            dynamic_tools: codexrt::dynamic_tools(tools),
            config,
            resume: resume.clone(),
            may_write,
            may_shell: on("bash"),
            may_subagents: on("subagents"),
            host,
            env: {
                let mut env = vec![("ORGTREE_AGENT".into(), ctx.name.clone()), ("ORGTREE_NODE".into(), ctx.name.clone()),
                                   ("ORGTREE_ORG".into(), ctx.org_slug.clone())];
                env.extend(bridge_env);
                if let Some(r) = route {
                    let var = if r.local.is_some() { crate::langserver::KEY_ENV } else { crate::openrouter::KEY_ENV };
                    env.push((var.into(), r.key.clone()));
                }
                env
            },
        };
        let caller = Caller { org_id: self.org_id, org_slug: ctx.org_slug.clone(), agent_id: self.id, name: ctx.name.clone() };
        let mut proc = boxed(|| CodexProc::spawn(self.engine.clone(), spec, caller, self.tx.clone())).await?;
        let session_id = proc.session_id.clone();
        if resume.is_some() && resume.as_deref() != Some(session_id.as_str()) {
            self.flag_handoff("its previous Codex thread could not be resumed").await;
        }
        if resume.as_deref() != Some(session_id.as_str()) {
            // a new thread counts from zero: its first turn is every call it
            // made, not only the last (the guess for a resumed thread whose
            // earlier total is unknown, e.g. after an engine restart)
            self.codex_total = Some(json!({}));
            let recorded: Result<()> = async {
                let client = self.engine.db.get().await?;
                client
                    .execute("UPDATE ot.agents SET session_id = $2, provider = $3 WHERE id = $1", &[&self.id, &session_id, &ctx.provider])
                    .await?;
                client
                    .execute(
                        "INSERT INTO ot.agent_sessions (agent_id, generation, provider, session_id) VALUES ($1, $2, $3, $4)",
                        &[&self.id, &ctx.generation, &ctx.provider, &session_id],
                    )
                    .await?;
                Ok(())
            }
            .await;
            if let Err(e) = recorded {
                // ended gracefully, never by dropping it
                proc.close().await;
                return Err(e);
            }
        }
        self.engine.credential_bridge.bind(self.id,proc.pid);
        crate::providers::skills::retention::remember(&self.engine, self.id, &skill_use, Some(&session_id)).await;
        self.proc_skills = Some(skill_use);
        crate::providers::skills::retention::schedule(&self.engine);
        self.proc = Some(Proc::Codex(proc));
        self.proc_print = Some(plan.print);
        self.proc_notes = Some(plan.notes);
        self.proc_effort = Some(ctx.effort.clone());
        self.provider = ctx.provider.clone();
        self.mcp = McpState { last_turn_count: self.mcp.last_turn_count, ..McpState::default() };
        self.publish();
        Ok(())
    }

    /// Start (or keep) the agent's Antigravity process on its conversation.
    async fn ensure_agy(&mut self, ctx: &Ctx) -> Result<()> {
        if !self.engine.settings.provider_enabled(catalog::GOOGLE) {
            return Err(anyhow!("Antigravity is turned off in App settings"));
        }
        let login = self.agy_login(ctx);
        if let Some(failure) = crate::providers::agy_auth::blocked_for(&self.engine, &login).filter(|e| !e.transient()) {
            self.close_proc().await;
            return Err(anyhow!(failure));
        }
        let exe = match self.engine.providers.agy_path() {
            Some(p) => p,
            None => tokio::task::spawn_blocking(crate::providers::locate_agy).await.ok().flatten()
                .map(|(p, _)| p).ok_or_else(|| anyhow!("the Antigravity CLI is not installed on this machine"))?,
        };
        let stamp = match crate::providers::agy_auth::launch_preflight_for(&self.engine, &exe, &login).await {
            Ok(stamp) => stamp,
            Err(e) => { self.close_proc().await; return Err(e.into()); }
        };
        let mut plan = self.plan(ctx);
        let want = self.want_hosted(ctx);
        let want_transport = agy_acprt::effective_transport(&self.engine, &ctx.tier, &ctx.agy_extra);
        self.sync_agy_acp_transport_pref(ctx);
        if want_transport == "acp" && self.agy_acp_fail_run < 3 {
            match self.ensure_agy_acp(ctx, &exe, &login, stamp, want, &mut plan).await {
                Ok(()) => {
                    self.agy_acp_fail_run = 0;
                    self.agy_acp_fallback_reason = None;
                    self.agy_acp_fallback_noticed = false;
                    return Ok(());
                }
                Err(agy_acprt::SpawnError::Fatal(e)) => return Err(e),
                Err(agy_acprt::SpawnError::Fallback(reason)) => {
                    self.agy_acp_fail_run = self.agy_acp_fail_run.saturating_add(1);
                    let full_reason = if self.agy_acp_fail_run >= 3 {
                        format!("{reason} (latched on stream-json after {} failed ACP starts)", self.agy_acp_fail_run)
                    } else {
                        reason
                    };
                    self.agy_acp_fallback_reason = Some(full_reason.clone());
                    tracing::warn!(
                        agent = %self.name,
                        fail_run = self.agy_acp_fail_run,
                        reason = %full_reason,
                        "Antigravity ACP launch fell back to stream-json"
                    );
                    if !self.agy_acp_fallback_noticed {
                        self.agy_acp_fallback_noticed = true;
                        if let Err(e) = crate::domain::runtime_notices::agy_acp_fallback(
                            &self.engine, self.org_id, self.id, &full_reason,
                        ).await {
                            tracing::warn!(agent = %self.name, error = %format!("{e:#}"), "could not send Antigravity ACP fallback notice");
                        }
                    }
                }
            }
        }
        let reuse = match self.proc.as_mut() {
            Some(p) => {
                matches!(&*p, Proc::Agy(a) if a.auth_stamp == stamp)
                    && self.proc_print.as_ref() == Some(&plan.print)
                    && self.proc_effort.as_deref() == Some(ctx.effort.as_str())
                    && !self.reconfigured
                    && p.alive()
                    && p.hosted_in() == want
            }
            None => false,
        };
        if reuse {
            return Ok(());
        }
        self.close_proc().await;
        self.reconfigured = false;
        std::fs::create_dir_all(&ctx.scratch)?;
        if agyrt::migrate_generated_identity(&ctx.scratch)? {
            // Removing a native legacy file changes startup, not the identity.
            // Capture the post-migration manifest before saving proc_print.
            plan = self.plan(ctx);
        }
        let skill_use = self.skill_use(ctx, &plan).await?;
        let tools = &ctx.effective["tools"];
        let on = |k: &str| tools.get(k).and_then(Value::as_bool).unwrap_or(true);
        let pm = ctx.effective["permission_mode"].as_str().unwrap_or("acceptEdits");
        let servers = plan.mcp["mcpServers"].as_object().cloned().unwrap_or_default();
        let granted: serde_json::Map<String, Value> = servers.into_iter().filter(|(k, _)| k != "orgtree").collect();
        let conversation = ctx
            .session_id
            .clone()
            .filter(|_| ctx.session_provider.as_deref() == Some(catalog::GOOGLE));
        let spec = AgySpec {
            exe,
            cwd: ctx.scratch.clone(),
            model: self.engine.catalog.antigravity_model(&ctx.tier, &ctx.model, &ctx.effort),
            effort: Some(self.engine.catalog.antigravity_effort(&ctx.tier, &ctx.effort).to_string()),
            conversation,
            identity: plan.identity.clone(),
            notes_from: plan.rules_len,
            servers: granted,
            bash: on("bash"),
            edit: on("edit") && pm != "plan",
            web: on("web"),
            subagents: on("subagents"),
            env: { let mut env = self.engine.credential_bridge.environment(&self.engine,self.id,self.org_id,ctx.generation); env.extend(vec![
                ("ORGTREE_AGENT".into(), ctx.name.clone()),
                ("ORGTREE_NODE".into(), ctx.name.clone()),
                ("ORGTREE_ORG".into(), ctx.org_slug.clone()),
                ("ORGTREE_AGY_STEER_DIR".into(), agyrt::steer_dir(&ctx.scratch).to_string_lossy().to_string()),
            ]); env },
            turn_timeout_s: self.engine.settings.turn_timeout_s(),
            host: want,
            login,
        };
        self.agy_steer_dir = Some(agyrt::steer_dir(&ctx.scratch));
        plan.skills.workspace(&ctx.scratch)?;
        let caller = Caller { org_id: self.org_id, org_slug: ctx.org_slug.clone(), agent_id: self.id, name: ctx.name.clone() };
        let proc = AgyProc::spawn(self.engine.clone(), spec, caller, self.tx.clone()).await?;
        self.engine.credential_bridge.bind(self.id,proc.pid);
        crate::providers::skills::retention::remember(&self.engine, self.id, &skill_use, ctx.session_id.as_deref()).await;
        self.proc_skills = Some(skill_use);
        crate::providers::skills::retention::schedule(&self.engine);
        self.proc = Some(Proc::Agy(proc));
        self.agy_login_stale = false;
        self.proc_print = Some(plan.print);
        self.proc_notes = Some(plan.notes);
        self.proc_effort = Some(ctx.effort.clone());
        self.provider = ctx.provider.clone();
        self.mcp = McpState { last_turn_count: self.mcp.last_turn_count, ..McpState::default() };
        self.publish();
        Ok(())
    }

    /// Start (or keep) the agent's Muse host on its session. The model must
    /// be a row of the signed-in account's own catalog (a bundled row offers
    /// nothing, user 2026-10-12); the level goes with each turn, the nearest
    /// one the model lists at or below the saved level when it does not list
    /// the saved one (catalog::launch_effort).
    #[nolog]
    async fn ensure_acp(&mut self, ctx: &Ctx, route: &OrRoute) -> Result<()> {
        let plan = self.plan(ctx);
        let want = self.want_hosted(ctx);
        if self.proc.as_mut().is_some_and(|p| p.is_acp() && p.alive() && p.hosted_in() == want)
            && self.proc_print.as_ref() == Some(&plan.print) && self.proc_effort.as_deref() == Some(ctx.effort.as_str())
            && !self.reconfigured { return Ok(()); }
        self.close_proc().await;
        self.reconfigured = false;
        if opencode_check::held(&self.engine.providers.state.load()) {
            opencode_check::recheck(&self.engine);
            return Err(Waiting::OPENCODE.into());
        }
        let skill_use = self.skill_use(ctx, &plan).await?;
        let exe = opencodert::located(&self.engine.providers.state.load())
            .ok_or_else(|| anyhow!("{}", crate::harnesses::unavailable(&self.engine, "opencode")))?;
        let started = exe.clone();
        std::fs::create_dir_all(&ctx.scratch)?;
        let tools = &ctx.effective["tools"];
        let on = |k: &str| tools.get(k).and_then(Value::as_bool).unwrap_or(true);
        let pm = ctx.effective["permission_mode"].as_str().unwrap_or("acceptEdits");
        let may_write = on("edit") && pm != "plan";
        let skills_snapshot = plan.skills.materialize(&self.engine.cfg.data_root)?;
        let skills_root = skills_snapshot.join("skills");
        let mut read = vec![ctx.scratch.clone(), skills_snapshot];
        let mut write = if may_write { vec![ctx.scratch.clone()] } else { vec![] };
        for dir in ctx.effective["add_dirs"].as_array().into_iter().flatten() {
            let Some(path) = dir["path"].as_str().map(PathBuf::from) else { continue };
            read.push(path.clone());
            if may_write && dir["mode"] != "ro" { write.push(path); }
        }
        let granted = plan.mcp["mcpServers"].as_object().cloned().unwrap_or_default();
        let policy = acp_scope::Policy { cwd:ctx.scratch.clone(),read,write,may_write,
            may_shell:on("bash"),may_web:on("web"),bypass:pm=="bypassPermissions",
            mcp_tools:crate::tools::defs::scoped(tools).iter().filter_map(|d| d["name"].as_str().map(|n| format!("orgtree_{n}"))).collect(),
            mcp_prefixes:granted.keys().filter(|k| k.as_str()!="orgtree").map(|k| format!("{}_",opencodert::server_alias(k))).collect() };
        let context = route.local.as_ref().map(|r| r.context as u64)
            .or_else(|| crate::openrouter::favorite(&self.engine,&ctx.tier).and_then(|f| f["context"].as_u64())).unwrap_or(65536).max(1024);
        let to = match &route.local {
            Some(r) => opencodert::Target::Server(crate::langserver::server(&self.engine, &r.server)
                .and_then(|s| s["preset"].as_str().map(str::to_string)).unwrap_or_default()),
            // a model OpenRouter lists without reasoning gets none, as on Codex
            None => opencodert::Target::OpenRouter { reasoning: route.reasoning },
        };
        let thinking = opencodert::thinking(&to, &ctx.effort);
        if ctx.effort != "none" { self.forget_thinking_off_note().await; }
        let spec = opencodert::Spec { exe,cwd:ctx.scratch.clone(),thinking,
            skills_roots: vec![skills_root],
            skill_names: plan.skills.names(),
            profile:crate::portable::sessions::opencode_profile(&self.engine,self.org_id,self.id,ctx.generation),
            base_url:route.local.as_ref().map(|r| r.base_url.clone()).unwrap_or_else(|| "https://openrouter.ai/api/v1".into()),
            key:route.key.clone(),model:ctx.model.clone(),context,output:(context/4).min(8192),
            identity:plan.identity.clone(),policy,servers:granted,who:format!("{} / {}",ctx.org_slug,ctx.name),host:want };
        let resume = ctx.session_id.clone().filter(|_| ctx.session_provider.as_deref()==Some(ctx.provider.as_str()));
        let actor = self.tx.clone();
        let emit = Arc::new(move |process, event| {
            match event {
                opencodert::SessionEvent::Update { turn,value } => { actor.post(AgentMsg::Acp(process,json!({"turn":turn,"update":value["params"]["update"]}))); },
                opencodert::SessionEvent::Finished { turn,result } => {
                    let message = match result {
                        Ok(result) => json!({"turn":turn,"result":result}),
                        Err(e) => json!({"turn":turn,"error":e.to_string(),"thinking_refused":e.is::<super::acp::ThinkingRefused>()}),
                    };
                    actor.post(AgentMsg::Acp(process,message));
                },
                opencodert::SessionEvent::Ended(reason) => { actor.post(AgentMsg::ProcExited {process,reason}); },
            }
        });
        let caller = Caller {org_id:self.org_id,org_slug:ctx.org_slug.clone(),agent_id:self.id,name:ctx.name.clone()};
        // a session an import placed here, not gone on with yet: the one whose failed load starts a new one
        let carried = match &resume {
            Some(id) => self.carried_session().await.as_deref()==Some(id.as_str()),
            None => false,
        };
        let mut proc = match OpenCodeProc::spawn(spec,self.engine.clone(),caller,resume.clone(),carried,emit).await {
            Ok(proc) => proc,
            // no answer in time is not a failed turn: the mail waits until a check gets one. An OpenCode
            // that answers the checks but never this agent is reported after a few tries.
            Err(e) if super::acp::TimedOut::on(&e, "initialize") && self.slow_starts < SLOW_STARTS => {
                self.slow_starts += 1;
                opencode_check::launch_timed_out(&self.engine, &started);
                return Err(Waiting::OPENCODE.into());
            }
            Err(e) => { self.slow_starts = 0; return Err(e); }
        };
        self.slow_starts = 0;
        if carried { self.settle_carried_session(proc.lost_session.then_some("its carried OpenCode session could not be loaded here")).await; }
        if resume.as_deref()!=Some(proc.session_id.as_str()) {
            let recorded: Result<()> = async {
                let client = self.engine.db.get().await?;
                client.execute("UPDATE ot.agents SET session_id=$2, provider=$3 WHERE id=$1",&[&self.id,&proc.session_id,&ctx.provider]).await?;
                client.execute("INSERT INTO ot.agent_sessions (agent_id,generation,provider,session_id) VALUES ($1,$2,$3,$4)",
                    &[&self.id,&ctx.generation,&ctx.provider,&proc.session_id]).await?;
                Ok(())
            }.await;
            if let Err(e)=recorded { proc.close().await;return Err(e); }
        }
        self.init=json!({"model":ctx.model,"session":proc.session_id,"harness":"opencode","protocol":"ACP1",
            "mcp_handshake_observed":proc.mcp_observed,"mid_turn_mail":if proc.mail_available() {"tool_boundary"} else {"queued"},
            "effort":if ctx.effort.is_empty() { "nothing sent" } else { ctx.effort.as_str() },"cost":"unknown; provider usage authoritative"});
        self.mcp=McpState { state:Some(if proc.mcp_observed {"handshake_observed"} else {"unobserved"}.into()),
            reason:Some("OpenCode registers tools asynchronously; handshake plus catalog settle is not a catalog acknowledgement".into()),
            last_turn_count:self.mcp.last_turn_count,..McpState::default() };
        crate::providers::skills::retention::remember(&self.engine, self.id, &skill_use, Some(&proc.session_id)).await;
        self.proc_skills = Some(skill_use);
        crate::providers::skills::retention::schedule(&self.engine);
        self.proc=Some(Proc::Acp(proc));self.proc_print=Some(plan.print);self.proc_notes=Some(plan.notes);
        self.proc_effort=Some(ctx.effort.clone());self.provider=ctx.provider.clone();self.publish();Ok(())
    }

    /// Thinking text arrived although the agent's level is Off: its chat says so once, until another level is used.
    /// The database is asked once a turn, not for every piece of a thought.
    async fn note_thinking_off_ignored(&mut self) -> Result<()> {
        if self.sent_thinking_level().as_deref()!=Some("none") {return Ok(())}
        match self.turn.as_mut() {
            Some(turn) if !turn.thinking_off_seen => turn.thinking_off_seen=true,
            _ => return Ok(()),
        }
        let client=self.engine.db.get().await?;
        let first=client.execute("UPDATE ot.agents SET extra=coalesce(extra,'{}'::jsonb)||'{\"thinking_off_noted\":true}'::jsonb
            WHERE id=$1 AND NOT coalesce(extra,'{}'::jsonb) ? 'thinking_off_noted'",&[&self.id]).await?==1;
        if first {
            let row=json!({"role":"system","kind":"session","ts":now_iso(),"tokens":token_counts::not_counted(token_counts::NOT_SENT),
                "text":opencodert::OFF_IGNORED});
            self.convo.append(&client,row).await?;
        }
        Ok(())
    }

    /// The level the running OpenCode really sends; None when it sends none (nothing picked, or a model without reasoning).
    #[nolog]
    fn sent_thinking_level(&self) -> Option<String> {
        match &self.proc {
            Some(Proc::Acp(p)) if p.thinking_sent => self.proc_effort.clone(),
            _ => None,
        }
    }

    async fn forget_thinking_off_note(&self) {
        let forgotten=async {
            let client=self.engine.db.get().await?;
            client.execute("UPDATE ot.agents SET extra=extra-'thinking_off_noted' WHERE id=$1 AND extra ? 'thinking_off_noted'",&[&self.id]).await?;
            Ok::<_,anyhow::Error>(())
        }.await;
        if let Err(e)=forgotten {tracing::warn!(agent=self.id,error=%format!("{e:#}"),"the note about thinking that stays on could not be cleared");}
    }

    async fn on_acp(&mut self, event: Value) -> Result<()> {
        let Some(turn)=self.turn.as_mut() else {return Ok(())};
        if event["turn"].as_str()!=turn.codex_turn.as_deref() {return Ok(())}
        turn.last_event=Instant::now();
        if let Some(result)=event.get("result") {
            let mut usage=super::acp::usage(result);
            for key in ["context_used","context_window"] { usage[key]=turn.usage[key].clone(); }
            turn.usage=usage;
            let error=match result["stopReason"].as_str() {
                Some("end_turn")=>None,
                Some("cancelled") if turn.interrupted=>None,
                Some(reason)=>Some(format!("OpenCode ACP turn stopped: {reason}")),
                None=>Some("OpenCode ACP prompt returned no stop reason".into()),
            };
            // text still open at any other end is unfinished: `retain_acp` saves it as partial
            if result["stopReason"]=="end_turn" {self.finish_acp_blocks().await;}
            return self.end_turn(error,json!({"acp":true})).await;
        }
        if let Some(error)=event["error"].as_str() {
            let level=self.sent_thinking_level().unwrap_or_default();
            let said=if event["thinking_refused"]==true {opencodert::refused_text(&level)} else {None};
            return self.end_turn(Some(said.unwrap_or_else(||error.to_string())),json!({"acp":true})).await;
        }
        let update=&event["update"];
        match update["sessionUpdate"].as_str().unwrap_or("") {
            "agent_thought_chunk" => {
                self.on_acp_thought(update).await;
                boxed(||self.note_thinking_off_ignored()).await?;
            },
            "agent_message_chunk" => self.on_acp_text(update).await,
            "tool_call" | "tool_call_update" => {
                let Some(id)=update["toolCallId"].as_str() else {return Ok(())};
                // only a new tool ends the text before it: one still running can report in mid-sentence
                if !turn.acp_items.contains_key(id) {self.finish_acp_blocks().await;}
                let Some(turn)=self.turn.as_mut() else {return Ok(())};
                turn.activity=true;
                if turn.acp_items.len()>=512 && !turn.acp_items.contains_key(id) {return Err(anyhow!("ACP turn tool count exceeds limit"));}
                let item=turn.acp_items.entry(id.into()).or_insert_with(|| json!({}));
                if let Some(fields)=update.as_object() { for (k,v) in fields {item[k]=v.clone();} }
                let live_output=update["content"].as_array().map(|a|a.iter().filter_map(|v|v.pointer("/content/text").and_then(Value::as_str)).collect::<Vec<_>>().join("\n"));
                // Count the original snapshot before transcript preview clipping.
                if update["content"].is_array() {
                    let content=item["content"].as_array().expect("array update");
                    let texts:Vec<_>=content.iter().filter_map(|v|v.pointer("/content/text").and_then(Value::as_str)).collect();
                    if !texts.is_empty() || content.is_empty() {
                        turn.token_metrics.output(id,&texts.join("\n"),false,Instant::now());
                    }
                }
                // Transcript previews must not retain frame-sized inputs for
                // hundreds of tools. This affects display only; approvals saw
                // the original complete payload on the transport task.
                for field in ["rawInput","rawOutput","content"] {
                    if item[field].to_string().len()>64_000 {
                        item[field]=if field=="content" { json!([{"type":"content","content":{"type":"text","text":"[tool output exceeds transcript preview limit]"}}]) }
                            else { json!({"truncated":true,"preview":convo::clip(&item[field].to_string(),4000).0}) };
                    }
                }
                let name=item["name"].as_str().or(item["title"].as_str()).unwrap_or("tool");
                let name=name.strip_prefix("orgtree_").map(|n|format!("mcp__orgtree__{n}")).unwrap_or_else(||name.to_string());
                let status=item["status"].as_str().unwrap_or("in_progress");
                let done=matches!(status,"completed"|"failed");
                let output=item["content"].as_array().map(|a|a.iter().filter_map(|v|v.pointer("/content/text").and_then(Value::as_str)).collect::<Vec<_>>().join("\n")).unwrap_or_default();
                let display=json!({"itemId":id,"callId":id,"kind":"toolCall","tool":name,"args":item["rawInput"].to_string(),
                    "visibleOutput":output,"status":if done {status} else {"inProgress"}});
                // ACP reuses tool rendering only; it supplies no Muse clock.
                self.on_muse_item(&json!({"item":display}),done,false).await?;
                // Genuine ACP content is a replacement snapshot; input/status alone is not output.
                if !done {if let Some(output)=live_output {self.observe_shell_output(id,&output,false);}}
            },
            "usage_update" => {
                if !turn.usage.is_object() {turn.usage=json!({});}
                turn.usage["context_used"]=update["used"].clone();turn.usage["context_window"]=update["size"].clone();
                // cost.amount=0 for custom providers is not a price receipt.
            },
            "plan" => {
                self.finish_acp_blocks().await;
                let plan:Vec<Value>=update["entries"].as_array().into_iter().flatten().map(|e|json!({"step":e["content"],"status":e["status"]})).collect();
                self.on_codex_plan(&json!({"plan":plan})).await?;
            },
            _=>{},
        }
        Ok(())
    }

    async fn ensure_muse(&mut self, ctx: &Ctx) -> Result<()> {
        if !self.engine.settings.provider_enabled(catalog::MUSE) {
            return Err(anyhow!("Muse is turned off in App settings"));
        }
        // The catalog is read by discovery at startup. A turn that arrives
        // before that read has landed waits for it (measured on the real
        // Muse 1.4.6, 2026-10-13: a turn 250 ms ahead of discovery was
        // refused as "not offered" and never retried), and when discovery
        // has no catalog Muse is read once more here.
        let deadline = Instant::now() + Duration::from_secs(60);
        while !self.engine.providers.state.load().probed && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        // A registered login (a profile, or an API key) is asked for its own
        // catalog: entitlement is never borrowed from the user's own login.
        let account = ctx.account.as_deref().and_then(|a| self.engine.accounts.view().get(a).cloned()).filter(|a| a.provider == catalog::MUSE);
        let row = match &account {
            Some(a) => crate::providers::muse_model_for(&self.engine, Some(a), ctx.api_key.as_deref(), &ctx.model)
                .await
                .map_err(|e| match format!("{e:#}") {
                    why if crate::providers::muse_models::timed_out(&why) => Waiting::MUSE.into(),
                    why => anyhow!("the Muse account {} could not be read ({why}); the mail waits in the mailbox for the next turn", a.id),
                })?
                .ok_or_else(|| anyhow!(
                    "the Muse account {} does not offer {} ({}); move this agent to a Muse tier or account that offers it",
                    a.id, ctx.tier, ctx.model
                ))?,
            None => {
                if self.engine.providers.state.load().muse_probe.as_ref().is_none_or(|d| d.probe.catalog.is_none()) {
                    // one read for every agent that asks at the same time
                    crate::providers::refresh_status(&self.engine, crate::providers::status_refresh::Scope::Muse).await;
                }
                self.engine.providers.muse_model(&ctx.model).ok_or_else(|| {
                    let st = self.engine.providers.state.load();
                    match (st.muse_probe.as_ref().and_then(|d| d.probe.catalog.as_ref()), st.muse_error.as_deref()) {
                        (Some(_), _) => anyhow!(
                            "the signed-in Muse account's catalog does not offer {} ({}); move this agent to a Muse tier it offers",
                            ctx.tier, ctx.model
                        ),
                        (None, Some(e)) if crate::providers::muse_models::timed_out(e) => Waiting::MUSE.into(),
                        (None, Some(e)) => anyhow!("Muse's model catalog could not be read ({e}); the mail waits in the mailbox for the next turn"),
                        (None, None) => anyhow!("Muse's model catalog has not been read yet; the mail waits in the mailbox for the next turn"),
                    }
                })?
            }
        };
        let (effort, mapped) = catalog::muse_effort(&ctx.effort, Some(&row.variants), row.default_effort.as_deref());
        let effort = Some(effort).filter(|e| !e.is_empty());
        if mapped {
            tracing::info!(agent = %self.name, model = %ctx.model, saved = %ctx.effort, sent = ?effort,
                "this Muse model does not list the saved effort; the nearest level it lists is sent");
        }
        let plan = self.plan(ctx);
        let want = self.want_hosted(ctx);
        let reuse = match self.proc.as_mut() {
            Some(p) => p.is_muse() && self.proc_print.as_ref() == Some(&plan.print) && !self.reconfigured && p.alive() && p.hosted_in() == want,
            None => false,
        };
        if reuse {
            if let Some(Proc::Muse(p)) = self.proc.as_mut() {
                p.effort = effort.clone();
            }
            self.proc_effort = Some(ctx.effort.clone());
            return Ok(());
        }
        self.close_proc().await;
        self.reconfigured = false;
        let skill_use = self.skill_use(ctx, &plan).await?;
        let exe = match self.engine.providers.muse_path() {
            Some(p) => p,
            None => tokio::task::spawn_blocking(crate::providers::locate_muse)
                .await
                .ok()
                .flatten()
                .map(|(p, _)| p)
                .ok_or_else(|| anyhow!("Muse Code is not installed on this machine"))?,
        };
        std::fs::create_dir_all(&ctx.scratch)?;
        let tools = &ctx.effective["tools"];
        let on = |k: &str| tools.get(k).and_then(Value::as_bool).unwrap_or(true);
        let pm = ctx.effective["permission_mode"].as_str().unwrap_or("acceptEdits");
        let may_write = on("edit") && pm != "plan";
        let servers = plan.mcp["mcpServers"].as_object().cloned().unwrap_or_default();
        let granted: serde_json::Map<String, Value> = servers.into_iter().filter(|(k, _)| k != "orgtree").collect();
        // read/write grants are further workspace roots; a read-only grant
        // never is (Muse gives every root the same write access)
        let (mut roots, mut read_only) = (Vec::new(), Vec::new());
        for d in ctx.effective["add_dirs"].as_array().cloned().unwrap_or_default() {
            let Some(p) = d["path"].as_str().map(PathBuf::from).filter(|p| p.is_dir()) else { continue };
            if d["mode"] == "ro" || !may_write {
                read_only.push(p);
            } else {
                roots.push(p);
            }
        }
        let resume = ctx.session_id.clone().filter(|_| ctx.session_provider.as_deref() == Some(catalog::MUSE));
        let mut env = vec![("ORGTREE_AGENT".into(), ctx.name.clone()), ("ORGTREE_NODE".into(), ctx.name.clone()),
                           ("ORGTREE_ORG".into(), ctx.org_slug.clone())];
        env.extend(self.engine.credential_bridge.environment(&self.engine, self.id, self.org_id, ctx.generation));
        // a registered login runs in its own roots: a profile's, or a key
        // account's own (Muse reads the key from META_API_KEY there and never
        // sees the user's own sign-in or sessions)
        if let Some(a) = &account {
            env.extend(crate::providers::muse_account_env(&self.engine, a, ctx.api_key.as_deref())?);
        }
        let spec = MuseSpec {
            exe,
            cwd: ctx.scratch.clone(),
            roots,
            read_only,
            model: ctx.model.clone(),
            effort,
            developer_prompt: plan.identity.clone(),
            seat: musert::seat(may_write, pm),
            may_write,
            may_shell: on("bash") && may_write,
            sandbox: musert::os_sandbox(codexrt::session0(), may_write, pm),
            host: want,
            may_web: on("web"),
            may_subagents: on("subagents"),
            native_questions: tools["orgtree_disabled"] == true,
            servers: granted,
            resume: resume.clone(),
            env,
        };
        let caller = Caller { org_id: self.org_id, org_slug: ctx.org_slug.clone(), agent_id: self.id, name: ctx.name.clone() };
        plan.skills.workspace(&ctx.scratch)?;
        let mut proc = MuseProc::spawn(self.engine.clone(), spec, caller, self.tx.clone()).await?;
        proc.metered = account.as_ref().is_some_and(|a| a.is_apikey());
        proc.login_root = account.as_ref().filter(|a| !a.is_apikey()).and_then(|a| a.config_dir.clone());
        let session_id = proc.session_id.clone();
        if resume.is_some() && resume.as_deref() != Some(session_id.as_str()) {
            self.flag_handoff("its previous Muse session could not be resumed").await;
        }
        if resume.as_deref() != Some(session_id.as_str()) {
            let recorded: Result<()> = async {
                let client = self.engine.db.get().await?;
                client
                    .execute("UPDATE ot.agents SET session_id = $2, provider = $3 WHERE id = $1", &[&self.id, &session_id, &ctx.provider])
                    .await?;
                client
                    .execute(
                        "INSERT INTO ot.agent_sessions (agent_id, generation, provider, session_id) VALUES ($1, $2, $3, $4)",
                        &[&self.id, &ctx.generation, &ctx.provider, &session_id],
                    )
                    .await?;
                Ok(())
            }
            .await;
            if let Err(e) = recorded {
                // ended gracefully, never by dropping it
                proc.close().await;
                return Err(e);
            }
        }
        self.engine.credential_bridge.bind(self.id, proc.pid);
        self.init = json!({ "model": proc.model, "session": proc.session_id, "schema_fingerprint": proc.schema_fingerprint,
                            "identity_by_file": proc.prompt_by_file });
        crate::providers::skills::retention::remember(&self.engine, self.id, &skill_use, Some(&session_id)).await;
        self.proc_skills = Some(skill_use);
        crate::providers::skills::retention::schedule(&self.engine);
        self.proc = Some(Proc::Muse(proc));
        self.proc_print = Some(plan.print);
        self.proc_notes = Some(plan.notes);
        self.proc_effort = Some(ctx.effort.clone());
        self.provider = ctx.provider.clone();
        self.mcp = McpState { last_turn_count: self.mcp.last_turn_count, ..McpState::default() };
        self.publish();
        Ok(())
    }

    /// Called only after the containing tool row has been persisted.
    #[nolog]
    async fn settle_manual_mail(&mut self, calls:&[&str]) -> Result<()> {
        // Only the engine dispatcher can populate these private receipts.
        let opened:Vec<Value>=self.turn.as_ref().map(|t|calls.iter()
            .flat_map(|id|t.manual_reads.get(*id).into_iter().flatten().cloned()).collect()).unwrap_or_default();
        if opened.is_empty() {return Ok(());}
        let client=self.engine.db.get().await?;
        let raw=super::manual_mail::unseen(&client,self.id,self.org_id,&opened).await?;
        if !raw.is_empty() {
            let mut row=mail_row(&raw,None);
            row["manual_read"]=json!(true);
            // The agent read it with orgtree_inbox; that result carries its tokens.
            row["tokens"]=token_counts::not_counted("counted in the orgtree_inbox result that returned it");
            let seq=self.convo.append(&client,row.clone()).await?;
            row["seq"]=json!(seq);row["row_id"]=json!(format!("r{seq}"));row["event_id"]=json!(format!("e{seq}"));
            if let Some(t)=self.turn.as_mut(){t.codex_row=None;}
            self.changed(vec![Change::Mailbox(self.id)]);
            self.stream("steered",json!({"committed_row":row}));
        }
        if let Some(t)=self.turn.as_mut(){for id in calls {t.manual_reads.remove(*id);}}
        Ok(())
    }

    #[nolog] // pure per-delivery helper
    fn mail_input_budget(&self) -> usize {
        match self.proc.as_ref() {
            Some(Proc::Codex(_)) => prompt::CODEX_INPUT_BYTES,
            // Claude stream-json, Agy, Muse and OpenCode ACP (including
            // OpenRouter/local routes): conservative, not token-window claims.
            _ => prompt::OTHER_INPUT_BYTES,
        }
    }

    #[nolog]
    fn pending_hub_candidates(rows: &[Value]) -> Vec<crate::domain::mail::PendingHubCandidate> {
        rows.iter()
            .filter_map(|m| {
                let id = m["id"].as_i64()?;
                let net_id = m["net_id"].as_str().map(str::to_string)?;
                let net_hub = m["net_hub"].as_str().map(str::to_string)?;
                let already_claimed = m["extra"]["hub_read_claimed"] == true;
                Some(crate::domain::mail::PendingHubCandidate {
                    id,
                    net_id: Some(net_id),
                    net_hub: Some(net_hub),
                    already_claimed,
                })
            })
            .collect()
    }

    /// Select, validate, hub-claim, and persist an OpenCode tool-boundary mail
    /// batch. Budget selection and frame validation happen BEFORE synchronous
    /// hub read claims so deferred or invalid rows never stamp `read_at`.
    #[nolog]
    async fn claim_opencode_batch(&mut self, turn_id: i64, session: &str) -> Result<Option<super::opencode_mail::Batch>> {
        use super::opencode_mail as mail;
        let (mut raw, rx_preview) = {
            let client = self.engine.db.get().await?;
            if let Some(batch) = mail::load(&client, self.id).await? {
                if batch.turn != turn_id || batch.session != session {
                    return Ok(None);
                }
                return Ok(Some(batch));
            }
            let dnd: bool = client.query_one("SELECT ot.agent_dnd($1)", &[&self.id]).await?.get(0);
            let raw = mail::claim(&client, self.id, turn_id).await?;
            let rx_preview = if !dnd {
                crate::domain::reactions::preview_notices_with_ids(&**client, self.org_id, self.id).await?
            } else {
                Default::default()
            };
            (raw, rx_preview)
        };
        let mut claimed_ids: std::collections::HashSet<i64> = std::collections::HashSet::new();
        while !raw.is_empty() || !rx_preview.ids.is_empty() {
            let mut given = raw.clone();
            crate::runtime::shared_files::add(&self.engine, self.org_id, self.id, &mut given).await;
            let mails: Vec<Mail> = given.iter().map(mail_of).collect();
            let rels = if mails.is_empty() { HashMap::new() } else { self.rels_of(&mails).await };
            let formatted = if rx_preview.notice_lines.is_empty() {
                prompt::batch(&mails, "", &rels, None, 128_000, true)?
            } else {
                prompt::batch_with_notices(&mails, "", &rels, None, &rx_preview.notice_lines, 128_000, true)?
            };
            let take = formatted.mail.len();
            if take == 0 && rx_preview.notice_lines.is_empty() {
                return Ok(None);
            }
            mail::validate_batch_with_reactions(session, &formatted.text, &raw[..take], &rx_preview.ids)?;
            let selected_candidates = Self::pending_hub_candidates(&raw[..take]);
            if !selected_candidates.is_empty() {
                let claim_batch = crate::domain::mail::prepare_hub_read_claims(&self.engine, self.org_id, &selected_candidates).await?;
                claimed_ids.extend(claim_batch.hub_claimed_ids.iter().copied());
                if !claim_batch.cancelled_ids.is_empty() {
                    if !claim_batch.hub_claimed_ids.is_empty() {
                        let client = self.engine.db.get().await?;
                        client.execute(
                            "UPDATE ot.mail SET extra = extra || '{\"hub_read_claimed\":true}'::jsonb
                              WHERE recipient_agent_id = $1 AND id = ANY($2) AND state = 'pending'",
                            &[&self.id, &claim_batch.hub_claimed_ids],
                        ).await?;
                        for m in &mut raw {
                            if m["id"].as_i64().is_some_and(|id| claimed_ids.contains(&id)) {
                                if let Some(obj) = m["extra"].as_object_mut() {
                                    obj.insert("hub_read_claimed".into(), json!(true));
                                }
                            }
                        }
                    }
                    let cancelled: std::collections::HashSet<i64> = claim_batch.cancelled_ids.into_iter().collect();
                    raw.retain(|m| m["id"].as_i64().is_none_or(|id| !cancelled.contains(&id)));
                    continue;
                }
            }
            let hub_claimed_ids: Vec<i64> = raw[..take]
                .iter()
                .filter_map(|m| m["id"].as_i64())
                .filter(|id| claimed_ids.contains(id))
                .collect();
            let deferred: Vec<i64> = raw[take..].iter().filter_map(|m| m["id"].as_i64()).collect();
            let client = self.engine.db.get().await?;
            if !deferred.is_empty() {
                client.execute(
                    "UPDATE ot.mail SET extra = extra || '{\"input_budget_deferred\":true}'::jsonb
                      WHERE recipient_agent_id = $1 AND id = ANY($2) AND state = 'pending'",
                    &[&self.id, &deferred],
                ).await?;
            }
            raw.truncate(take);
            let mut row = mail_row_with_reactions(&raw, &rx_preview.transcript_rows, Some("Admitted through the OpenCode tool-boundary mail hook."));
            row["tokens"] = self.sent_tokens(&formatted.text, formatted.own.clone(), formatted.extras.clone()).await;
            let batch = mail::persist_with_claims_and_reactions(&client, self.id, turn_id, session, &formatted.text, &raw, &rx_preview.ids, &row, &hub_claimed_ids).await?;
            if let Some(guard) = super::watchdogs::events::alert_turn(&self.engine, self.org_id, self.id, &self.name, &raw) {
                if let Some(t) = self.turn.as_mut() {
                    t.alert_turn = Some(guard);
                }
            }
            return Ok(Some(batch));
        }
        Ok(None)
    }

    /// Actor-scoped private requests cannot name an agent or change their owner,
    /// turn or native session. Formatting uses the same envelope/budget rules as
    /// ordinary delivery, bounded below the plugin transport's byte ceiling.
    #[nolog]
    async fn on_opencode_mail(&mut self, owner: uuid::Uuid, input: super::opencode_mail::Request) -> Result<Value> {
        use super::opencode_mail::{self as mail, Request};
        let empty=||json!({"protocol":1,"batch":null,"acknowledged":false});
        let Some(turn)=self.turn.as_ref() else {return Ok(empty())};
        if turn.interrupted || turn.killed || self.stopping {return Ok(empty())}
        let turn_id=turn.id;
        let Some(Proc::Acp(proc))=self.proc.as_ref() else {return Ok(empty())};
        if proc.mail_owner!=owner || !proc.mail_available() {return Ok(empty())}
        let session=match &input {Request::Claim{session}|Request::Ack{session,..}=>session};
        if session!=&proc.session_id {return Ok(empty())}
        match input {
            Request::Ack{session,id}=>{
                // what the agent said before this mail goes above it
                self.finish_acp_blocks().await;
                let client=self.engine.db.get().await?;
                let receipts=mail::acknowledge(&client,self.id,&session,&id).await?;
                self.opencode_receipts(&receipts);
                // A repeated ack need not create another receipt. The provider
                // already admitted this identity; the next claim is authoritative.
                Ok(json!({"protocol":1,"acknowledged":true}))
            },
            Request::Claim{session}=>{
                let Some(batch)=self.claim_opencode_batch(turn_id,&session).await? else {return Ok(empty())};
                Ok(json!({"protocol":1,"batch":{"id":batch.id,"sessionID":batch.session,"text":batch.text}}))
            },
        }
    }

    #[nolog]
    fn opencode_receipts(&mut self, rows: &[tokio_postgres::Row]) {
        if let Some(row)=rows.first() {
            let committed=self.convo.mail_committed(row);
            if let Some(t)=self.turn.as_mut(){t.activity=true;}
            let delivered=crate::domain::mail::consumed(&self.engine,rows);
            super::watchdogs::events::mail_delivered(&self.engine,self.org_id,self.id,delivered);
            self.changed(vec![Change::Mailbox(self.id)]);
            // the user's own mail among them: the user's sent list says so at once (the chats' check)
            if rows.iter().any(|r| r.try_get::<_,bool>(8).unwrap_or(false)) { self.changed(vec![Change::UserMail]); }
            self.stream("steered",json!({"committed_row":committed}));
        }
    }

    /// The owning process has been joined before native history is inspected.
    #[nolog]
    async fn settle_opencode_mail(&mut self) -> Result<()> {
        let client=self.engine.db.get().await?;
        let rows=super::opencode_mail::recover_agent(&self.engine,&client,self.id,true).await?;
        self.opencode_receipts(&rows);
        Ok(())
    }

    /// A failed cleanup must not strand custody behind an ended turn. Retry at
    /// both boundaries, before another turn can claim ordinary mail. Propagate
    /// database failures so admission waits instead of crossing that boundary.
    #[nolog]
    async fn settle_pending_opencode_mail(&mut self) -> Result<()> {
        let client=self.engine.db.get().await?;
        if super::opencode_mail::load(&client,self.id).await?.is_none() {return Ok(())}
        drop(client);
        if self.proc.as_ref().is_some_and(Proc::is_acp) {
            self.close_proc().await;
        }
        self.settle_opencode_mail().await
    }

    /// Select the budget-fitting ordered prefix of pending mid-turn mail plus
    /// any pending passive reaction notices (when not on DND), synchronously
    /// claim hub read receipts ONLY for that selected mail prefix (never for
    /// input-budget-deferred rows), transition ONLY those rows to `delivering`,
    /// claim those reaction notices for `turn_id`, and mark any deferred tail
    /// `input_budget_deferred`. Optional `max_rows` caps carriers per handoff
    /// (`Some(32)` for Antigravity ACP; rows beyond the cap stay `pending`
    /// without `input_budget_deferred` and chain after receipt).
    #[nolog]
    async fn prepare_midturn_batch(
        &self,
        turn_id: i64,
        max_rows: Option<usize>,
    ) -> Result<Option<MidturnBatch>> {
        let (mut raw, rx_preview) = {
            let client = self.engine.db.get().await?;
            let dnd: bool = client.query_one("SELECT ot.agent_dnd($1)", &[&self.id]).await?.get(0);
            let peeked = client
                .query(
                    "SELECT id, to_jsonb(ot.mail.*)
                       FROM ot.mail
                      WHERE ((ot.mail.sender NOT LIKE '@org:%' AND ot.mail.sender NOT LIKE '@net:%' AND COALESCE(ot.mail.ev->>'variant','') <> 'runtime.external_unroutable' AND ot.mail.extra->>'transfer_failure' IS NULL)
                             OR NOT EXISTS (SELECT 1 FROM ot.orgs inbox_org WHERE inbox_org.id=ot.mail.org_id AND inbox_org.settings->'org_inbox_enabled'='false'::jsonb))
                        AND recipient_agent_id = $1 AND state = 'pending' AND (urgent OR NOT ot.agent_dnd($1))
                      ORDER BY id",
                    &[&self.id],
                )
                .await?;
            let raw: Vec<Value> = peeked.into_iter().map(|r| r.get(1)).collect();
            let rx_preview = if !dnd {
                crate::domain::reactions::preview_notices_with_ids(&**client, self.org_id, self.id).await?
            } else {
                Default::default()
            };
            (raw, rx_preview)
        };
        let senses = self.senses();
        let mut claimed_ids: std::collections::HashSet<i64> = std::collections::HashSet::new();
        while !raw.is_empty() || !rx_preview.ids.is_empty() {
            let window = match max_rows {
                Some(cap) if raw.len() > cap => &raw[..cap],
                _ => &raw[..],
            };
            let mut given = window.to_vec();
            crate::runtime::shared_files::add(&self.engine, self.org_id, self.id, &mut given).await;
            crate::runtime::attached_sound::give(&mut given, senses, true);
            let mails: Vec<Mail> = given.iter().map(mail_of).collect();
            let rels = if mails.is_empty() { HashMap::new() } else { self.rels_of(&mails).await };
            let budget = self.mail_input_budget();
            let batch = prompt::batch_with_notices(&mails, "", &rels, None, &rx_preview.notice_lines, budget, true)?;
            let take = batch.mail.len();
            if take == 0 && rx_preview.notice_lines.is_empty() {
                return Ok(None);
            }
            let selected_raw = &window[..take];
            let selected_ids: Vec<i64> = selected_raw.iter().filter_map(|m| m["id"].as_i64()).collect();
            let deferred_ids: Vec<i64> = if take < window.len() {
                raw[take..].iter().filter_map(|m| m["id"].as_i64()).collect()
            } else {
                Vec::new()
            };
            let candidates = Self::pending_hub_candidates(selected_raw);
            if !candidates.is_empty() {
                let claim_batch = crate::domain::mail::prepare_hub_read_claims(&self.engine, self.org_id, &candidates).await?;
                claimed_ids.extend(claim_batch.hub_claimed_ids.iter().copied());
                if !claim_batch.cancelled_ids.is_empty() {
                    if !claim_batch.hub_claimed_ids.is_empty() {
                        let client = self.engine.db.get().await?;
                        client.execute(
                            "UPDATE ot.mail SET extra = extra || '{\"hub_read_claimed\":true}'::jsonb
                              WHERE recipient_agent_id = $1 AND id = ANY($2) AND state = 'pending'",
                            &[&self.id, &claim_batch.hub_claimed_ids],
                        ).await?;
                        for m in &mut raw {
                            if m["id"].as_i64().is_some_and(|id| claimed_ids.contains(&id)) {
                                if let Some(obj) = m["extra"].as_object_mut() {
                                    obj.insert("hub_read_claimed".into(), json!(true));
                                }
                            }
                        }
                    }
                    let cancelled: std::collections::HashSet<i64> = claim_batch.cancelled_ids.into_iter().collect();
                    raw.retain(|m| m["id"].as_i64().is_none_or(|id| !cancelled.contains(&id)));
                    continue;
                }
            }
            let hub_claimed_ids: Vec<i64> = selected_ids.iter().copied().filter(|id| claimed_ids.contains(id)).collect();
            let mut client = self.engine.db.get().await?;
            let tx = client.transaction().await?;
            let claimed = if selected_ids.is_empty() {
                Vec::new()
            } else {
                tx.query(
                    "UPDATE ot.mail
                        SET state = 'delivering',
                            turn_id = $2,
                            extra = CASE WHEN id = ANY($4) THEN extra || '{\"hub_read_claimed\":true}'::jsonb ELSE extra END
                      WHERE id IN (
                            SELECT id FROM ot.mail
                             WHERE ((ot.mail.sender NOT LIKE '@org:%' AND ot.mail.sender NOT LIKE '@net:%' AND COALESCE(ot.mail.ev->>'variant','') <> 'runtime.external_unroutable' AND ot.mail.extra->>'transfer_failure' IS NULL)
                                    OR NOT EXISTS (SELECT 1 FROM ot.orgs inbox_org WHERE inbox_org.id=ot.mail.org_id AND inbox_org.settings->'org_inbox_enabled'='false'::jsonb))
                               AND recipient_agent_id = $1 AND state = 'pending' AND (urgent OR NOT ot.agent_dnd($1))
                               AND id = ANY($3)
                             ORDER BY id FOR UPDATE SKIP LOCKED
                        )
                      RETURNING id, to_jsonb(ot.mail.*)",
                    &[&self.id, &turn_id, &selected_ids, &hub_claimed_ids],
                )
                .await?
            };
            if !deferred_ids.is_empty() {
                tx.execute(
                    "UPDATE ot.mail SET extra = extra || '{\"input_budget_deferred\":true}'::jsonb
                      WHERE recipient_agent_id = $1 AND id = ANY($2) AND state = 'pending'",
                    &[&self.id, &deferred_ids],
                ).await?;
                tracing::info!(
                    agent = self.id, turn = turn_id, selected = take, deferred = deferred_ids.len(),
                    budget_bytes = budget, candidate_bytes = batch.candidate_bytes,
                    selected_bytes = batch.text.len(),
                    "mail input budget deferred the remaining ordered batch"
                );
            }
            let claimed_rx = if rx_preview.ids.is_empty() {
                Default::default()
            } else {
                crate::domain::reactions::claim_midturn_notices(&*tx, self.org_id, self.id, turn_id, &rx_preview.ids).await?
            };
            tx.commit().await?;
            drop(client);
            let mut rows: Vec<(i64, Value)> = claimed.iter().map(|r| (r.get(0), r.get(1))).collect();
            rows.sort_by_key(|(id, _)| *id);
            if rows.is_empty() && claimed_rx.ids.is_empty() {
                return Ok(None);
            }
            let mut claimed_raw: Vec<Value> = rows.into_iter().map(|(_, m)| m).collect();
            crate::runtime::shared_files::add(&self.engine, self.org_id, self.id, &mut claimed_raw).await;
            crate::runtime::attached_sound::give(&mut claimed_raw, senses, true);
            if claimed_raw.len() == selected_ids.len() && claimed_rx.ids == rx_preview.ids {
                return Ok(Some(MidturnBatch {
                    raw: claimed_raw,
                    batch,
                    reaction_ids: claimed_rx.ids,
                    reaction_rows: claimed_rx.transcript_rows,
                }));
            }
            let mails: Vec<Mail> = claimed_raw.iter().map(mail_of).collect();
            let rels = if mails.is_empty() { HashMap::new() } else { self.rels_of(&mails).await };
            let final_batch = prompt::batch_with_notices(&mails, "", &rels, None, &claimed_rx.notice_lines, budget, true)?;
            return Ok(Some(MidturnBatch {
                raw: claimed_raw,
                batch: final_batch,
                reaction_ids: claimed_rx.ids,
                reaction_rows: claimed_rx.transcript_rows,
            }));
        }
        Ok(None)
    }

    /// What this agent's running program and model take besides words. Sound: a Codex model whose provider lists it,
    /// and every Gemini model on Antigravity's ACP (USER 2026-12-22 m71febbd40bb4; Antigravity doesn't say). Muse:
    /// whether a running turn takes pictures is not known.
    #[nolog]
    fn senses(&self) -> crate::runtime::attached_sound::Senses {
        use crate::runtime::attached_sound::Senses;
        match self.proc.as_ref() {
            Some(Proc::Codex(p)) => Senses { pictures_mid_turn: true, sound: self.engine.providers.state.load().codex_hears.contains(&p.model) },
            Some(Proc::AgyAcp(p)) => Senses { pictures_mid_turn: p.caps.image, sound: p.caps.audio && p.model.starts_with("gemini") },
            _ => Senses::default(),
        }
    }

    /// Child-module entry point (`actor/agy_acp.rs`) for `prepare_midturn_batch`.
    #[nolog]
    pub(super) async fn prepare_midturn_batch_capped(
        &self,
        turn_id: i64,
        max_rows: Option<usize>,
    ) -> Result<Option<MidturnBatch>> {
        self.prepare_midturn_batch(turn_id, max_rows).await
    }

    /// Select the budget-fitting oldest prefix of pending mail for an opening
    /// turn AFTER provider admission (`ensure_proc`), synchronously claim hub
    /// read receipts ONLY for that selected prefix (never for over-budget
    /// deferred rows, and never claiming piggybacking notices if the only
    /// waking hub row was cancelled), transition ONLY the selected rows to
    /// `delivering`, and mark any deferred tail `input_budget_deferred`.
    #[nolog]
    async fn prepare_opening_batch(
        &mut self,
        turn_id: i64,
        context: &str,
        handoff: Option<&str>,
        extra_notices: &[(String, String)],
        budget: usize,
    ) -> Result<Option<(Vec<Value>, prompt::Batch)>> {
        let senses = self.senses();
        let is_waking = |m: &Value| {
            !m["notice"].as_bool().unwrap_or(false)
                || m["extra"]["input_budget_deferred"] == true
                || m["extra"]["dnd_released"] == true
        };
        let mut raw: Vec<Value> = {
            let client = self.engine.db.get().await?;
            // Read pending eligible rows in exact `ORDER BY id` order (no `delivering`, no hub claim yet).
            let peeked = client
                .query(
                    "WITH oldest AS (SELECT id FROM ot.mail WHERE ((ot.mail.sender NOT LIKE '@org:%' AND ot.mail.sender NOT LIKE '@net:%' AND COALESCE(ot.mail.ev->>'variant','') <> 'runtime.external_unroutable' AND ot.mail.extra->>'transfer_failure' IS NULL) OR NOT EXISTS (SELECT 1 FROM ot.orgs inbox_org WHERE inbox_org.id=ot.mail.org_id AND inbox_org.settings->'org_inbox_enabled'='false'::jsonb)) AND recipient_agent_id = $1 AND state = 'pending' ORDER BY id)
                     SELECT m.id, to_jsonb(m.*) FROM ot.mail m WHERE m.id IN (SELECT id FROM oldest) ORDER BY m.id",
                    &[&self.id],
                )
                .await?;
            peeked.into_iter().map(|r| r.get(1)).collect()
        };
        let mut claimed_ids: std::collections::HashSet<i64> = std::collections::HashSet::new();
        self.held_mail.clear();
        while !raw.is_empty() {
            if !raw.iter().any(is_waking) {
                return Ok(None);
            }
            let mut given = raw.clone();
            crate::runtime::shared_files::add(&self.engine, self.org_id, self.id, &mut given).await;
            crate::runtime::attached_sound::give(&mut given, senses, false);
            let mails: Vec<Mail> = given.iter().map(mail_of).collect();
            let rels = self.rels_of(&mails).await;
            let batch = prompt::batch_with_notices(&mails, context, &rels, handoff, extra_notices, budget, false)?;
            let take = batch.mail.len();
            if take == 0 {
                return Ok(None);
            }
            let selected_raw = &raw[..take];
            let selected_ids: Vec<i64> = selected_raw.iter().filter_map(|m| m["id"].as_i64()).collect();
            let deferred_ids: Vec<i64> = raw[take..].iter().filter_map(|m| m["id"].as_i64()).collect();

            // If the ONLY waking rows in `raw` are hub rows inside `selected_raw` AND
            // `selected_raw` also contains non-waking hub notices, claim the waking hub
            // rows first so a cancelled waking row never causes piggybacking notices to
            // be stamped `read_at` on an aborted turn.
            let has_other_wake = raw.iter().any(|m| is_waking(m) && (m["net_id"].is_null() || m["net_hub"].is_null()))
                || raw[take..].iter().any(is_waking);
            let waking_selected: Vec<Value> = selected_raw.iter().filter(|m| is_waking(m)).cloned().collect();
            let notice_selected: Vec<Value> = selected_raw.iter().filter(|m| !is_waking(m)).cloned().collect();
            let mut cancelled: std::collections::HashSet<i64> = std::collections::HashSet::new();
            let mut newly_claimed: Vec<i64> = Vec::new();
            if !has_other_wake && !waking_selected.is_empty() && !notice_selected.is_empty() {
                let waking_candidates = Self::pending_hub_candidates(&waking_selected);
                if !waking_candidates.is_empty() {
                    let wb = crate::domain::mail::prepare_hub_read_claims(&self.engine, self.org_id, &waking_candidates).await?;
                    newly_claimed.extend(wb.hub_claimed_ids.iter().copied());
                    claimed_ids.extend(wb.hub_claimed_ids.iter().copied());
                    cancelled.extend(wb.cancelled_ids.iter().copied());
                }
                if cancelled.is_empty() {
                    let notice_candidates = Self::pending_hub_candidates(&notice_selected);
                    if !notice_candidates.is_empty() {
                        let nb = crate::domain::mail::prepare_hub_read_claims(&self.engine, self.org_id, &notice_candidates).await?;
                        newly_claimed.extend(nb.hub_claimed_ids.iter().copied());
                        claimed_ids.extend(nb.hub_claimed_ids.iter().copied());
                        cancelled.extend(nb.cancelled_ids.iter().copied());
                    }
                }
            } else {
                let candidates = Self::pending_hub_candidates(selected_raw);
                if !candidates.is_empty() {
                    let claim_batch = crate::domain::mail::prepare_hub_read_claims(&self.engine, self.org_id, &candidates).await?;
                    newly_claimed.extend(claim_batch.hub_claimed_ids.iter().copied());
                    claimed_ids.extend(claim_batch.hub_claimed_ids.iter().copied());
                    cancelled.extend(claim_batch.cancelled_ids.iter().copied());
                }
            }
            if !cancelled.is_empty() {
                if !newly_claimed.is_empty() {
                    let client = self.engine.db.get().await?;
                    client.execute(
                        "UPDATE ot.mail SET extra = extra || '{\"hub_read_claimed\":true}'::jsonb
                          WHERE recipient_agent_id = $1 AND id = ANY($2) AND state = 'pending'",
                        &[&self.id, &newly_claimed],
                    ).await?;
                    for m in &mut raw {
                        if m["id"].as_i64().is_some_and(|id| claimed_ids.contains(&id)) {
                            if let Some(obj) = m["extra"].as_object_mut() {
                                obj.insert("hub_read_claimed".into(), json!(true));
                            }
                        }
                    }
                }
                raw.retain(|m| m["id"].as_i64().is_none_or(|id| !cancelled.contains(&id)));
                self.held_mail.extend(cancelled);
                continue;
            }

            let hub_claimed_ids: Vec<i64> = selected_ids.iter().copied().filter(|id| claimed_ids.contains(id)).collect();
            let client = self.engine.db.get().await?;
            let claimed = client
                .query(
                    "UPDATE ot.mail
                        SET state = 'delivering',
                            turn_id = $2,
                            extra = CASE WHEN id = ANY($4) THEN extra || '{\"hub_read_claimed\":true}'::jsonb ELSE extra END
                      WHERE id IN (
                            SELECT id FROM ot.mail
                             WHERE ((ot.mail.sender NOT LIKE '@org:%' AND ot.mail.sender NOT LIKE '@net:%' AND COALESCE(ot.mail.ev->>'variant','') <> 'runtime.external_unroutable' AND ot.mail.extra->>'transfer_failure' IS NULL)
                                    OR NOT EXISTS (SELECT 1 FROM ot.orgs inbox_org WHERE inbox_org.id=ot.mail.org_id AND inbox_org.settings->'org_inbox_enabled'='false'::jsonb))
                               AND recipient_agent_id = $1 AND state = 'pending' AND id = ANY($3)
                             ORDER BY id FOR UPDATE SKIP LOCKED
                        )
                      RETURNING id, to_jsonb(ot.mail.*)",
                    &[&self.id, &turn_id, &selected_ids, &hub_claimed_ids],
                )
                .await?;
            if !deferred_ids.is_empty() {
                client.execute(
                    "UPDATE ot.mail SET extra = extra || '{\"input_budget_deferred\":true}'::jsonb
                      WHERE recipient_agent_id = $1 AND id = ANY($2) AND state = 'pending'",
                    &[&self.id, &deferred_ids],
                ).await?;
                tracing::info!(
                    agent = self.id, turn = turn_id, selected = take, deferred = deferred_ids.len(),
                    budget_bytes = budget, candidate_bytes = batch.candidate_bytes,
                    selected_bytes = batch.text.len(),
                    "mail input budget deferred the remaining ordered batch"
                );
            }
            let mut rows: Vec<(i64, Value)> = claimed.iter().map(|r| (r.get(0), r.get(1))).collect();
            rows.sort_by_key(|(id, _)| *id);
            if rows.is_empty() {
                return Ok(None);
            }
            let mut claimed_raw: Vec<Value> = rows.into_iter().map(|(_, m)| m).collect();
            crate::runtime::shared_files::add(&self.engine, self.org_id, self.id, &mut claimed_raw).await;
            crate::runtime::attached_sound::give(&mut claimed_raw, senses, false);
            if claimed_raw.len() == selected_ids.len() {
                return Ok(Some((claimed_raw, batch)));
            }
            let mails: Vec<Mail> = claimed_raw.iter().map(mail_of).collect();
            let rels = self.rels_of(&mails).await;
            let final_batch = prompt::batch_with_notices(&mails, context, &rels, handoff, extra_notices, budget, false)?;
            return Ok(Some((claimed_raw, final_batch)));
        }
        Ok(None)
    }

    /// A start found nothing to give. Mail that came meanwhile starts the next one at once; what this one held
    /// back doesn't, because asking again now would only hold it back again.
    #[nolog]
    async fn wake_for_the_rest(&self) {
        let held: Vec<i64> = self.held_mail.iter().copied().collect();
        if let Ok(c2) = self.engine.db.get().await {
            if let Ok(r) = c2.query_one(
                "SELECT EXISTS (SELECT 1 FROM ot.mail
                  WHERE ((ot.mail.sender NOT LIKE '@org:%' AND ot.mail.sender NOT LIKE '@net:%' AND COALESCE(ot.mail.ev->>'variant','') <> 'runtime.external_unroutable' AND ot.mail.extra->>'transfer_failure' IS NULL)
                         OR NOT EXISTS (SELECT 1 FROM ot.orgs inbox_org WHERE inbox_org.id=ot.mail.org_id AND inbox_org.settings->'org_inbox_enabled'='false'::jsonb))
                    AND recipient_agent_id = $1 AND state = 'pending' AND id <> ALL($2)
                    AND (NOT notice OR extra->>'input_budget_deferred'='true' OR extra->>'dnd_released'='true'))",
                &[&self.id, &held],
            ).await {
                if r.get::<_, bool>(0) {
                    let _ = self.tx.post(AgentMsg::Wake);
                }
            }
        }
    }

    /// Mail that arrived during a Codex or Muse turn goes straight in
    /// (`turn/steer`, naming the exact running turn); if the turn does not
    /// take it, it waits for the next turn.
    async fn steer_codex(&mut self) -> Result<()> {
        let Some((turn_id, Some(codex_turn))) = self.turn.as_ref().map(|t| (t.id, t.codex_turn.clone())) else { return Ok(()) };
        if !matches!(self.proc, Some(Proc::Codex(_)) | Some(Proc::Muse(_))) {
            return Ok(());
        }
        let Some(MidturnBatch { raw, batch, reaction_ids, reaction_rows }) = self.prepare_midturn_batch(turn_id, None).await? else {
            return Ok(());
        };
        let ids: Vec<i64> = raw.iter().filter_map(|m| m["id"].as_i64()).collect();
        if let Some(guard)=crate::runtime::watchdogs::events::alert_turn(&self.engine,self.org_id,self.id,&self.name,&raw) {
            if let Some(t)=self.turn.as_mut(){t.alert_turn=Some(guard);}
        }
        let tokens = self.sent_tokens(&batch.text, batch.own.clone(), batch.extras.clone()).await;
        let mut media = codex_images(&given_pictures(&batch.mail));
        let sounds = codex_sounds(&batch.mail);
        if let (Some(t), false) = (self.turn.as_mut(), sounds.is_empty()) { t.sound = true; }
        media.extend(sounds);
        let text = batch.text;
        let steered = match &self.proc {
            Some(Proc::Codex(p)) => p.steer(&codex_turn, &text, media).await,
            Some(Proc::Muse(p)) => p.steer(&codex_turn, &text).await,
            _ => Err(anyhow!("no Codex or Muse process")),
        };
        if let Err(e) = steered {
            tracing::info!(agent = %self.name, error = %format!("{e:#}"), "the turn did not take the mail; it waits for the next turn");
            if !ids.is_empty() {
                let client = self.engine.db.get().await?;
                client
                    .execute("UPDATE ot.mail SET state = 'pending', turn_id = NULL WHERE id = ANY($1) AND state = 'delivering'", &[&ids])
                    .await?;
            }
            if !reaction_ids.is_empty() {
                let _ = crate::domain::reactions::release_claimed_notice_ids(&self.engine, turn_id, &reaction_ids).await;
            }
            return Ok(());
        }
        // A successful steer is positive custody even if the model has not
        // emitted its next output yet. An error must not redeliver this batch.
        if let Some(t) = self.turn.as_mut() { t.activity = true; }
        let client = self.engine.db.get().await?;
        let mut row = mail_row_with_reactions(&raw, &reaction_rows, Some("Delivered into the running turn."));
        row["tokens"] = tokens;
        let seq = self.convo.append(&client, row.clone()).await?;
        if !ids.is_empty() {
            let delivered = crate::domain::mail::acknowledge(&self.engine, &client, self.id, turn_id, &ids).await?;
            crate::runtime::watchdogs::events::mail_delivered(&self.engine,self.org_id,self.id,delivered);
        }
        if !reaction_ids.is_empty() {
            let _ = crate::domain::reactions::acknowledge_notice_ids(&**client, turn_id, &reaction_ids).await;
        }
        drop(client);
        let mut committed = row;
        committed["seq"] = json!(seq);
        committed["row_id"] = json!(format!("r{seq}"));
        committed["event_id"] = json!(format!("e{seq}"));
        self.changed(vec![Change::Mailbox(self.id)]);
        self.stream("steered", json!({ "committed_row": committed }));
        self.continue_released_mail().await?;
        Ok(())
    }

    /// Mid-turn mail for a running Antigravity turn: claim it into the turn and
    /// leave it for the steer hook, which hands it to the CLI at the next
    /// invocation boundary. One handoff at a time.
    async fn steer_agy(&mut self) -> Result<()> {
        let Some(turn_id) = self.turn.as_ref().filter(|t| t.agy_steer.is_none()).map(|t| t.id) else { return Ok(()) };
        let Some(dir) = self.agy_steer_dir.clone() else { return Ok(()) };
        let Some(MidturnBatch { raw, batch, reaction_ids, reaction_rows }) = self.prepare_midturn_batch(turn_id, None).await? else {
            return Ok(());
        };
        let ids: Vec<i64> = raw.iter().filter_map(|m| m["id"].as_i64()).collect();
        if let Some(guard)=crate::runtime::watchdogs::events::alert_turn(&self.engine,self.org_id,self.id,&self.name,&raw) {
            if let Some(t)=self.turn.as_mut(){t.alert_turn=Some(guard);}
        }
        let tokens = self.sent_tokens(&batch.text, batch.own.clone(), batch.extras.clone()).await;
        let id = steer_handoff_id(turn_id, &ids, &reaction_ids);
        let body = json!({ "id": id, "text": batch.text }).to_string();
        let tmp = dir.join("pending.tmp");
        let written = std::fs::create_dir_all(&dir)
            .and_then(|_| std::fs::write(&tmp, body.as_bytes()))
            .and_then(|_| std::fs::rename(&tmp, dir.join("pending.json")));
        if let Err(e) = written {
            tracing::info!(agent = %self.name, error = %e, "mid-turn mail could not be handed over; it waits for the next turn");
            if !ids.is_empty() {
                let client = self.engine.db.get().await?;
                client
                    .execute("UPDATE ot.mail SET state = 'pending', turn_id = NULL WHERE id = ANY($1) AND state = 'delivering'", &[&ids])
                    .await?;
            }
            if !reaction_ids.is_empty() {
                let _ = crate::domain::reactions::release_claimed_notice_ids(&self.engine, turn_id, &reaction_ids).await;
            }
            return Ok(());
        }
        if let Some(t) = self.turn.as_mut() {
            t.agy_steer = Some(AgySteer { id, mail_ids: ids, raw, tokens, reaction_ids, reaction_rows });
        }
        Ok(())
    }

    /// The steer hook emitted this turn's handoff: show the mail on the desk
    /// as delivered into the running turn. True when it committed.
    async fn commit_agy_steer(&mut self) -> Result<bool> {
        let (Some(dir), Some(id)) = (self.agy_steer_dir.clone(), self.turn.as_ref().and_then(|t| t.agy_steer.as_ref().map(|s| s.id.clone())))
        else {
            return Ok(false);
        };
        let receipt = dir.join("emitted.json");
        let emitted: Option<Value> = std::fs::read(&receipt).ok().and_then(|b| serde_json::from_slice(&b).ok());
        if emitted.as_ref().and_then(|v| v["id"].as_str()) != Some(id.as_str()) {
            return Ok(false);
        }
        let _ = std::fs::remove_file(&receipt);
        let delivered_at = emitted
            .as_ref()
            .and_then(|v| v["at"].as_str())
            .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
            .map(|dt| dt.with_timezone(&Utc))
            .unwrap_or_else(Utc::now);
        let Some(turn_id) = self.turn.as_ref().map(|t| t.id) else { return Ok(false) };
        let Some(steer) = self.turn.as_mut().and_then(|t| t.agy_steer.take()) else { return Ok(false) };
        if let Some(t) = self.turn.as_mut() {
            t.activity = true;
            t.agy_on_input_delivered(delivered_at);
        }
        let client = self.engine.db.get().await?;
        let mut row = mail_row_with_reactions(&steer.raw, &steer.reaction_rows, Some("Delivered into the running turn."));
        row["tokens"] = steer.tokens;
        let seq = self.convo.append(&client, row.clone()).await?;
        if !steer.mail_ids.is_empty() {
            let delivered = crate::domain::mail::acknowledge(&self.engine, &client, self.id, turn_id, &steer.mail_ids).await?;
            crate::runtime::watchdogs::events::mail_delivered(&self.engine,self.org_id,self.id,delivered);
        }
        if !steer.reaction_ids.is_empty() {
            let _ = crate::domain::reactions::acknowledge_notice_ids(&**client, turn_id, &steer.reaction_ids).await;
        }
        drop(client);
        // New tools belong after this mail. Keep tools/rows intact so a tool
        // already in flight still completes on its original assistant row.
        if let Some(t) = self.turn.as_mut() { t.codex_row = None; }
        let mut committed = row;
        committed["seq"] = json!(seq);
        committed["row_id"] = json!(format!("r{seq}"));
        committed["event_id"] = json!(format!("e{seq}"));
        self.changed(vec![Change::Mailbox(self.id)]);
        self.stream("steered", json!({ "committed_row": committed }));
        // The handed-off batch settled; clear the unread-mail timer so
        // steer_late does not fire spuriously 10 min later.
        self.steer_since = None;
        self.continue_released_mail().await?;
        Ok(true)
    }

    /// A successful native handoff can leave a size-budget tail. Continue a
    /// released DnD batch at the next native handoff rather than turn end.
    /// Failed handoffs never loop here; all mail retains ordinary custody.
    async fn continue_released_mail(&self) -> Result<()> {
        let client=self.engine.db.get().await?;
        let waiting:bool=client.query_one("SELECT EXISTS (SELECT 1 FROM ot.mail WHERE recipient_agent_id=$1 AND state='pending' AND extra->>'dnd_released'='true' AND extra->>'input_budget_deferred'='true')",&[&self.id]).await?.get(0);
        if waiting { let _=self.tx.post(AgentMsg::Wake); }
        Ok(())
    }

    /// The turn is ending: a handoff the hook emitted is delivered; one it
    /// never took goes back to waiting for the next turn. Returns `true` when
    /// an unconsumed steer handoff had to be returned to `pending`.
    async fn settle_agy_steer(&mut self) -> Result<bool> {
        if !self.turn.as_ref().map(|t| t.agy_steer.is_some()).unwrap_or(false) {
            return Ok(false);
        }
        if self.commit_agy_steer().await? {
            return Ok(false);
        }
        let Some(dir) = self.agy_steer_dir.clone() else { return Ok(true) };
        if std::fs::remove_file(dir.join("pending.json")).is_err() {
            // the hook may be emitting it right now
            tokio::time::sleep(Duration::from_millis(300)).await;
            if self.commit_agy_steer().await? {
                return Ok(false);
            }
        }
        if let Some((turn_id, mail_ids, reaction_ids)) = self.turn.as_ref().and_then(|t| t.agy_steer.as_ref().map(|s| (t.id, s.mail_ids.clone(), s.reaction_ids.clone()))) {
            if !mail_ids.is_empty() {
                let client = self.engine.db.get().await?;
                client
                    .execute("UPDATE ot.mail SET state = 'pending', turn_id = NULL WHERE id = ANY($1) AND state = 'delivering'", &[&mail_ids])
                    .await?;
            }
            if !reaction_ids.is_empty() {
                crate::domain::reactions::release_claimed_notice_ids(&self.engine, turn_id, &reaction_ids).await?;
            }
            // Retain custody if the database failed, so end_turn can exclude
            // this unconsumed handoff from its delivered batch.
            if let Some(t) = self.turn.as_mut() { t.agy_steer = None; }
            return Ok(true);
        }
        Ok(false)
    }

    /// Hold a fresh process's first prompt until its MCP servers connect or
    /// fail (bounded).
    async fn wait_for_mcp(&mut self, servers: &[String]) {
        let deadline = Instant::now() + MCP_WAIT;
        loop {
            let Some(Proc::Claude(p)) = &self.proc else { return };
            let status = p.mcp_status().await;
            let pending: Vec<String> = status
                .as_ref()
                .and_then(|s| {
                    s.pointer("/response/mcpServers").or_else(|| s.get("mcpServers")).and_then(Value::as_array).cloned()
                })
                .map(|a| {
                    a.iter()
                        .filter(|s| s["status"].as_str() == Some("pending"))
                        .filter_map(|s| s["name"].as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_else(|| servers.to_vec());
            if pending.is_empty() {
                self.mcp.waiting = false;
                self.mcp.state = Some("ready".into());
                self.mcp.reason = None;
                self.publish();
                return;
            }
            if Instant::now() >= deadline {
                self.mcp.waiting = false;
                self.mcp.state = Some("timeout".into());
                self.mcp.reason = Some(format!("{} did not connect in time", pending.join(", ")));
                self.publish();
                return;
            }
            self.mcp.reason = Some(format!("waiting for {}", pending.join(", ")));
            self.publish();
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    }

    fn park(&mut self) {
        if !self.parked && self.proc.is_some() && self.turn.is_none() {
            self.parked = true;
            self.engine.sched.parked(self.id);
        }
        // warming on (as in 3.x): a parked CLI stays until the idle cap or a
        // stop; off: a CLI started by hand stays 10 minutes
        self.keep_until = if self.engine.settings.keep_warm() { None } else { Some(Instant::now() + KEEP_ALIVE) };
    }

    fn unpark(&mut self) {
        if self.parked {
            self.parked = false;
            self.engine.sched.unparked(self.id);
        }
    }

    async fn close_proc(&mut self) {
        self.close_proc_as(false).await
    }

    /// Graceful-first close with an explicit reason for durable kill records
    /// (used when stopping a hung Antigravity process).
    async fn close_proc_with_reason(&mut self, reason: &str) {
        self.engine.credential_bridge.revoke(self.id);
        self.unpark();
        if let Some(mut p) = self.proc.take() {
            let opencode = p.is_acp();
            p.close_with_reason(reason).await;
            if opencode && self.settle_opencode_mail().await.is_err() {
                tracing::warn!(agent=self.id,"OpenCode mail recovery pending; custody retained");
            }
        }
        self.proc_skills = None;
        self.proc_print = None;
        self.proc_notes = None;
        self.agy_login_stale = false;
        self.bg_reset();
        self.claude_own = false;
        self.orphans("the CLI was closed");
        self.claude_lost("the CLI was closed").await;
        self.muse_lost("the host was closed").await;
    }

    /// `close_proc`, but an idle Claude CLI being replaced closes off the
    /// loop (alpha.4 measured 151-570 ms on it): it is no longer this
    /// agent's at once, and the next Claude CLI's spec waits for it
    /// (`closing`). Other CLIs close here, as before.
    async fn detach_proc(&mut self) {
        self.close_proc_as(true).await
    }

    async fn close_proc_as(&mut self, detach: bool) {
        self.engine.credential_bridge.revoke(self.id);
        self.unpark();
        match self.proc.take() {
            Some(Proc::Claude(mut p)) if detach => {
                let before = self.closing.take();
                let done: Closing = futures::FutureExt::shared(futures::FutureExt::boxed(async move {
                    if let Some(c) = before {
                        c.await;
                    }
                    p.close().await;
                }));
                tokio::spawn(done.clone());
                self.closing = Some(done);
            }
            Some(mut p) => {
                let opencode=p.is_acp();
                p.close().await;
                if opencode && self.settle_opencode_mail().await.is_err() {
                    tracing::warn!(agent=self.id,"OpenCode mail recovery pending; custody retained");
                }
            }
            None => {}
        }
        self.proc_skills = None;
        self.proc_print = None;
        self.proc_notes = None;
        self.agy_login_stale = false;
        self.bg_reset();
        self.claude_own = false;
        self.orphans("the CLI was closed");
        self.claude_lost("the CLI was closed").await;
        self.muse_lost("the host was closed").await;
    }

    async fn kill_proc(&mut self) {
        self.drop_launch();
        if let Some(t)=self.turn.as_mut() {t.shell_output.clear();}
        self.engine.credential_bridge.revoke(self.id);
        self.unpark();
        if let Some(mut p) = self.proc.take() {
            let opencode=p.is_acp();
            p.kill().await;
            if opencode && self.settle_opencode_mail().await.is_err() {
                tracing::warn!(agent=self.id,"OpenCode mail recovery pending; custody retained");
            }
        }
        self.proc_skills = None;
        self.proc_print = None;
        self.proc_notes = None;
        self.agy_login_stale = false;
        self.bg_reset();
        self.claude_own = false;
        self.orphans("the CLI was stopped");
        self.claude_lost("the CLI was stopped").await;
        self.muse_lost("the host was stopped").await;
    }

    /// The CLI is gone: background tasks it still held died with it. Tell
    /// the agent once (3.x `_bg_orphaned`); the counts drop to zero.
    fn orphans(&mut self, reason: &str) {
        self.live_helpers.clear();
        self.publish();
        let orphans = self.tasks.orphaned();
        if orphans.is_empty() {
            return;
        }
        let session = self.init["session_id"].as_str().map(str::to_string);
        let (engine, org_id, id, reason) = (self.engine.clone(), self.org_id, self.id, reason.to_string());
        let span = tracing::Span::current();
        tokio::spawn(tracing::Instrument::instrument(async move {
            let rows = tokio::task::spawn_blocking(move || tasks::orphan_rows(session.as_deref(), &orphans))
                .await
                .unwrap_or_default();
            recovery::subagent_died(&engine, org_id, id, rows, &reason).await;
        }, span));
        self.publish();
    }

    /// Waking mail has waited unread while this turn runs: tell each sender
    /// once, passively (3.x steer-late; 10 min since 2026-10-10). Re-arms for younger mail.
    async fn steer_late(&mut self) {
        self.steer_since = None;
        let Some(admitted) = self.turn.as_ref().map(|t| t.admitted_at) else { return };
        let rows = match async {
            let client = self.engine.db.get().await?;
            Ok::<_, anyhow::Error>(client
                .query(
                    "SELECT m.id, m.uid, s.name, m.created_at, extract(epoch FROM now() - m.created_at)::float8
                       FROM ot.mail m JOIN ot.agents s ON s.id = m.sender_agent_id AND s.state = 'live'
                      WHERE m.recipient_agent_id = $1 AND m.state = 'pending' AND NOT m.notice
                        AND m.created_at >= $2
                      ORDER BY m.id LIMIT 50",
                    &[&self.id, &admitted],
                )
                .await?)
        }.await {
            Ok(r) => r,
            Err(e) => {
                tracing::warn!(agent = %self.name, error = %format!("{e:#}"), "unread mail could not be read");
                return;
            }
        };
        let late = recovery::steer_late_after();
        for r in rows {
            let id: i64 = r.get(0);
            let waited: f64 = r.get(4);
            if self.late_told.contains(&id) {
                continue;
            }
            if waited < late.as_secs_f64() {
                // re-arm: the oldest younger mail comes due at its own threshold
                let since = Instant::now().checked_sub(Duration::from_secs_f64(waited.max(0.0))).unwrap_or_else(Instant::now);
                self.steer_since = Some(self.steer_since.map_or(since, |s| s.min(since)));
                continue;
            }
            self.late_told.insert(id);
            let (uid, sender, at): (String, String, DateTime<Utc>) = (r.get(1), r.get(2), r.get(3));
            recovery::delivery_unread(&self.engine, self.org_id, &self.org.slug, &sender, &self.name, &uid,
                                      &crate::util::iso(at), waited).await;
        }
    }

    fn begin_turn(&mut self, mut turn: Turn) {
        self.unpark();
        // the CLI gives this turn the background results it holds
        self.bg_reset();
        self.steer_since = None;
        self.late_told.clear();
        turn.span = crate::trace::request_from(&self.client, crate::trace::current_rq().as_deref());
        self.pending_effort = None;
        self.turn = Some(turn);
        self.keep_until = None;
        self.org.turn_delta(&self.engine, 1);
        crate::runtime::watchdogs::activity(&self.engine, self.id, "turn_started");
    }

    fn take_turn(&mut self) -> Option<Turn> {
        if let Some(q)=self.turn.as_mut().and_then(|t|t.queued_interrupt.take()) {
            self.record_interrupt("cancelled",false,&q.by,q.boundary,Some("the turn was stopped before its queued boundary"));
        }
        let t = self.turn.take();
        self.live_helpers.finish_turn();
        self.stream("tool_writing", json!({}));
        self.pending_effort = None;
        self.steer_since = None;
        self.late_told.clear();
        // Cleanup may fail in the database; a finished turn must never retain a slot.
        self.slot = None;
        if t.is_some() {
            self.org.turn_delta(&self.engine, -1);
        }
        t
    }

    /// Whether at least one waking pending message is currently waiting for
    /// this agent (same predicate as `on_wake` and `start_turn`).
    async fn has_waking_mail(&self) -> Result<bool> {
        let client = self.engine.db.get().await?;
        let waking: bool = client
            .query_one(
                "SELECT EXISTS (SELECT 1 FROM ot.mail
                  WHERE ((ot.mail.sender NOT LIKE '@org:%' AND ot.mail.sender NOT LIKE '@net:%' AND COALESCE(ot.mail.ev->>'variant','') <> 'runtime.external_unroutable' AND ot.mail.extra->>'transfer_failure' IS NULL)
                         OR NOT EXISTS (SELECT 1 FROM ot.orgs inbox_org WHERE inbox_org.id=ot.mail.org_id AND inbox_org.settings->'org_inbox_enabled'='false'::jsonb))
                    AND recipient_agent_id = $1 AND state = 'pending'
                    AND (NOT notice OR extra->>'input_budget_deferred'='true' OR extra->>'dnd_released'='true'))",
                &[&self.id],
            )
            .await?
            .get(0);
        Ok(waking)
    }

    /// Claim waiting mail, make sure the CLI runs, send the opening message.
    async fn start_turn(&mut self) -> Result<bool> {
        // real work comes first (3.x `_cancel_working_cache`)
        boxed(|| self.cancel_keepalive()).await;
        boxed(|| self.settle_pending_opencode_mail()).await?;
        let admitted_at = Utc::now();
        self.sign_in_wait = None;
        self.harness_wait = None;
        let mut ctx = boxed(|| self.load_ctx()).await?;
        if ctx.state != "live" || ctx.halted || ctx.frozen || ctx.killswitch {
            return Ok(false);
        }
        // Auth refusal is an admission hold, not a failed inference turn.
        // Check before opening the mail-claim transaction; external sign-in
        // wakes this pending mail through the usage loop.
        if ctx.provider == catalog::GOOGLE {
            let login = self.agy_login(&ctx);
            let blocked = crate::providers::agy_auth::blocked_for(&self.engine, &login);
            let failure = if blocked.is_some_and(|e| !e.transient()) {
                blocked
            } else if let Some(exe) = self.engine.providers.agy_path() {
                crate::providers::agy_auth::launch_preflight_for(&self.engine, &exe, &login).await.err()
            } else { blocked };
            if let Some(e) = failure {
                if e.waits_for_sign_in() {
                    self.sign_in_wait = Some(e.to_string());
                } else {
                    self.last_error = Some(e.to_string());
                    crate::providers::agy_auth::note_unhealthy(&self.engine, &login);
                    if e.is_auth_hold()
                        && !self.stopping
                        && !self.engine.is_stopping()
                        && boxed(|| self.has_waking_mail()).await.unwrap_or(false)
                    {
                        recovery::parked(&self.engine, self.org_id, self.id, "google_auth", &e.to_string()).await;
                    }
                    crate::providers::agy_auth::wake_if_newly_held_except(&self.engine, &login, Some(self.id)).await;
                }
                boxed(|| self.close_proc()).await;
                return Ok(false);
            }
            if let Err(e) = recovery::clear_google_parked_agent(&self.engine, self.id).await {
                tracing::warn!(agent = self.id, error = %format!("{e:#}"), "could not clear Google parked run");
            }
        }
        // OpenCode did not answer in time: the mail waits unclaimed, and the
        // check that gets an answer wakes this agent. A running one goes on.
        if ctx.harness_want.as_deref().or(ctx.harness.as_deref()) == Some("opencode")
            && opencode_check::held(&self.engine.providers.state.load())
            && !self.proc.as_mut().is_some_and(|p| p.is_acp() && p.alive()) {
            opencode_check::recheck(&self.engine);
            self.harness_wait = Some(Waiting::OPENCODE);
            return Ok(false);
        }
        // a lane the org switched off serves no new turn: the agent moves to
        // one it allows (or freezes, saying none is left) before any mail is
        // claimed, and admission is tried again (the account list, user 2026-10-10)
        if let Some(lane) = crate::org_accounts::barred(&self.engine, &ctx.org_slug, &ctx.tier, ctx.account.as_deref()) {
            boxed(|| crate::org_accounts::leave(&self.engine, self.org_id, &ctx.org_slug, self.id, &ctx.tier, ctx.account.as_deref(), &lane)).await;
            self.reconfigured = self.proc.is_some();
            self.retry_admission();
            return Ok(false);
        }
        let mut client = self.engine.db.get().await?;
        let tx = client.transaction().await?;
        // Serialize configuration changes with admission, not with CLI work.
        // A switch that won this row lock must be loaded before claiming mail;
        // one that loses sees the committed inflight turn and queues its intent.
        // Account removal uses this same lock and may reset an idle session
        // without changing tier; reload that session before admitting its mail.
        let current = tx.query_one(
            "SELECT tier, account, state, halt IS NOT NULL, frozen IS NOT NULL,
                    pending_switch IS NOT NULL OR pending_account IS NOT NULL, session_id
               FROM ot.agents WHERE id = $1 FOR UPDATE", &[&self.id]).await?;
        if current.get::<_, String>(2) != "live" || current.get::<_, bool>(3) || current.get::<_, bool>(4) {
            tx.rollback().await?;
            return Ok(false);
        }
        if current.get::<_, String>(0) != ctx.tier || current.get::<_, Option<String>>(1) != ctx.account
            || current.get::<_, bool>(5) || current.get::<_, Option<String>>(6) != ctx.session_id {
            let queued = current.get::<_, bool>(5);
            tx.rollback().await?;
            drop(client);
            self.reconfigured = self.proc.is_some();
            // this is the boundary: a queued switch or account applies before
            // any mail is claimed, and admission is tried again on a timer,
            // never at once, so a refusal that persists cannot spin (decision 62)
            if queued {
                if let Err(e) = boxed(|| self.apply_pending_config()).await {
                    tracing::warn!(agent = %self.name, error = %format!("{e:#}"), "the queued configuration could not be applied; admission retries");
                }
            }
            self.retry_admission();
            return Ok(false);
        }
        // an OpenRouter or language model server seat whose harness should
        // change (its own choice in its Model tab, its key's or its server's
        // harness changed, or it moved to a key on another harness) moves across here,
        // at the boundary, never mid-turn: neither CLI resumes the other's
        // session, so it goes on in a fresh one that starts with a summary
        // (a harness not installed here is not crossed to: the launch refuses, saying so)
        if let Some(want) = ctx.harness_want.clone().filter(|w| ctx.harness_stamp.as_deref() != Some(w.as_str()))
            .filter(|w| ctx.harness_stamp.is_none() || crate::harnesses::installed(&self.engine, w)) {
            boxed(|| self.cross_harness(tx, &ctx, &want)).await?;
            drop(client);
            self.retry_admission();
            return Ok(false);
        }
        // Confirm at least one waking pending message exists BEFORE reserving
        // the turn, WITHOUT marking `ot.mail` `delivering` or claiming hub
        // reads yet: hub read claims run only AFTER `ensure_proc` succeeds and
        // `prompt::batch_with_notices` selects the exact opening prefix.
        let waking: bool = tx.query_one(
            "SELECT EXISTS (SELECT 1 FROM ot.mail
              WHERE ((ot.mail.sender NOT LIKE '@org:%' AND ot.mail.sender NOT LIKE '@net:%' AND COALESCE(ot.mail.ev->>'variant','') <> 'runtime.external_unroutable' AND ot.mail.extra->>'transfer_failure' IS NULL)
                     OR NOT EXISTS (SELECT 1 FROM ot.orgs inbox_org WHERE inbox_org.id=ot.mail.org_id AND inbox_org.settings->'org_inbox_enabled'='false'::jsonb))
                AND recipient_agent_id = $1 AND state = 'pending'
                AND (NOT notice OR extra->>'input_budget_deferred'='true' OR extra->>'dnd_released'='true'))",
            &[&self.id],
        ).await?.get(0);
        if !waking {
            tx.rollback().await?;
            return Ok(false);
        }
        let account_lane = crate::agent_usage_history::canonical_lane(&self.engine, &ctx.provider, &ctx.tier, ctx.account.as_deref());
        let turn_id: i64 = tx
            .query_one(
                "INSERT INTO ot.turns (agent_id, started_at, account, api_key, model, provider, tier, account_lane, kind)
                 VALUES ($1, now(), $2, $3, $4, $5, $6, $7, 'turn') RETURNING id",
                &[&self.id, &ctx.account, &ctx.api_key.is_some(), &ctx.model, &ctx.provider, &ctx.tier, &account_lane],
            )
            .await?
            .get(0);
        let reaction_notices = crate::domain::reactions::claim_notices_for_turn(&tx, self.org_id, self.id, turn_id).await?;
        tx.execute(
            "UPDATE ot.turns SET do_not_disturb=(SELECT dnd_next_turn FROM ot.agents WHERE id=$1) WHERE id=$2",
            &[&self.id,&turn_id],
        ).await?;
        tx.execute(
            "UPDATE ot.agents SET inflight_at = now(), last_error = NULL, dnd_next_turn=false, row_version = row_version + 1 WHERE id = $1",
            &[&self.id],
        )
        .await?;
        tx.commit().await?;
        drop(client);
        let size_reset=match boxed(|| self.size_reset("admission", false)).await {
            Ok(reset)=>reset,
            Err(error)=>{self.return_mail(turn_id,true).await;return Err(error);}
        };
        if size_reset {
            ctx.session_id=None;
            ctx.occupancy=None;
            ctx.context_measured=false;
            ctx.handoff_due=Some("your measured context reached the compaction threshold before this turn".into());
        }
        let reset_note = match boxed(|| self.cold_reset(&mut ctx)).await {
            Ok(note) => note,
            Err(e) => {
                tracing::warn!(agent = %self.name, error = %format!("{e:#}"), "the cold-cache reset failed; resuming the session");
                None
            }
        };
        self.session_settle(&ctx.session_pref, Settling::Turn).await;
        // Placement selection consumes an on-demand session choice. An
        // admission hold must retain that choice for the original unsent turn.
        let use_session = self.use_session;
        if let Err(e) = boxed(|| self.ensure_proc(&ctx)).await {
            self.return_mail(turn_id, true).await;
            if e.is::<crate::runtime::session_host::PlacementPending>() {
                self.use_session = use_session;
                self.retry_admission();
                return Ok(false);
            }
            if let Some(wait) = e.downcast_ref::<Waiting>() {
                self.use_session = use_session;
                if *wait == Waiting::MUSE {
                    // no check of its own wakes a Muse agent: its next start asks again
                    let pause = opencode_check::pause(self.slow_starts as usize);
                    self.admit_retry = Some(Instant::now() + Duration::from_secs(pause).min(ADMIT_RETRY_MAX));
                    self.slow_starts = self.slow_starts.saturating_add(1);
                }
                self.harness_wait = Some(wait.clone());
                return Ok(false);
            }
            return Err(e);
        }
        self.admit_refusals = 0;
        self.slow_starts = 0;
        boxed(|| self.session_notes()).await;
        let handoff = match self.take_handoff(&ctx).await {
            Ok(n) => n,
            Err(e) => {
                tracing::warn!(agent = %self.name, error = %format!("{e:#}"), "the handoff note could not be built");
                None
            }
        };
        let (context, envelope_record, board_record, sections_update) = self.turn_context(&ctx).await;
        let budget = self.mail_input_budget();
        let composed = async {
            // Only generated org state + usage can be persisted here; not the
            // identity, credentials, attachments or arbitrary handoff history.
            let context = prompt::context_reference(&ctx.scratch, &context, budget / 4)?;
            // changed standing text is sent in full, outside the spill-to-file budget (coordinator ruling)
            let context = match &sections_update { Some((block, _)) => format!("{block}\n\n{context}"), None => context };
            let handoff = reset_note.or(handoff).map(|h| prompt::handoff_reference(&h, budget / 4));
            self.prepare_opening_batch(turn_id, &context, handoff.as_deref(), &reaction_notices.notice_lines, budget).await
        }.await;
        let (raw, batch) = match composed {
            Ok(Some(b)) => b,
            Ok(None) => {
                self.return_mail(turn_id, true).await;
                self.wake_for_the_rest().await;
                return Ok(false);
            }
            Err(e) => { self.return_mail(turn_id, true).await; return Err(e); }
        };
        let alert_turn = crate::runtime::watchdogs::events::alert_turn(&self.engine,self.org_id,self.id,&self.name,&raw);
        let tokens = self.sent_tokens(&batch.text, batch.own.clone(), batch.extras.clone()).await;
        let mails = batch.mail;
        let sound = given_sound(&raw);
        let text = batch.text;
        let followup: Vec<String> = mails.iter().filter(|m| self.followup_mail.contains(&m.uid))
            .map(|m| m.uid.clone()).collect();
        let rels = self.rels_of(&mails).await;
        // the lanes whose usage-limit freeze replays the request (3.x freeze_provider_limit)
        let replay = match self.proc.as_ref() {
            Some(Proc::Codex(_)) | Some(Proc::Agy(_)) | Some(Proc::AgyAcp(_)) | Some(Proc::Muse(_)) => freeze::replay_tail(&prompt::replay_text(&mails, &rels)),
            _ => String::new(),
        };
        let mut codex_turn: Option<String> = None;
        let mut refused: Option<String> = None;
        let fast = ctx.effective["fast_mode"].as_bool().unwrap_or(false);
        let service_tier = if ctx.provider == catalog::OPENAI {
            crate::providers::fast_mode::codex_tier(&self.engine.providers.state.load(), &ctx.model, fast)
        } else { None };
        let sent = match self.proc.as_ref() {
            Some(Proc::Claude(p)) => {
                if ctx.provider == catalog::CLAUDE && crate::providers::fast_mode::claude_model_in(&self.engine.catalog, &ctx.model) {
                    match Box::pin(p.set_fast_mode(fast)).await {
                        Ok(()) => p.send_user(&text, images_for(&mails)),
                        Err(e) => { refused = Some(e.to_string()); false },
                    }
                } else { p.send_user(&text, images_for(&mails)) }
            },
            Some(Proc::Agy(p)) => p.send_user(&text),
            Some(Proc::AgyAcp(p)) => match p.start_turn(&text, { let mut media = agy_acp::acp_images_for(&mails); media.extend(agy_acp::acp_sounds_for(&mails)); media }) {
                Ok(id) => { codex_turn = Some(id); true },
                Err(e) => { refused = Some(format!("{e:#}")); false },
            },
            Some(Proc::Codex(p)) => match p.start_turn(&text, { let mut media = codex_images(&mails); media.extend(codex_sounds(&mails)); media }, service_tier.as_deref()).await {
                Ok(t) => {
                    codex_turn = Some(t);
                    true
                }
                Err(e) => {
                    tracing::warn!(agent = %self.name, length_refusal = prompt::input_length_refusal(&format!("{e:#}")), input_bytes=text.len(), "turn/start failed");
                    refused = Some(format!("{e:#}"));
                    false
                }
            },
            Some(Proc::Acp(p)) => match p.start_turn(&text) {
                Ok(id) => { codex_turn = Some(id); true },
                Err(e) => { refused = Some(e.to_string()); false },
            },
            Some(Proc::Muse(p)) => match p.start_turn(&text, musert::images(&attached_pictures(&mails))).await {
                Ok((t, disposition)) => {
                    if disposition != "started" {
                        // the host was busy with a turn Orgtree did not start: ours waits behind it
                        tracing::info!(agent = %self.name, turn = %t, disposition = %disposition, "the Muse turn was queued");
                    }
                    codex_turn = Some(t);
                    true
                }
                Err(e) => {
                    tracing::warn!(agent = %self.name, length_refusal = prompt::input_length_refusal(&format!("{e:#}")), input_bytes=text.len(), "Muse turn/start failed");
                    refused = Some(format!("{e:#}"));
                    false
                }
            },
            None => false,
        };
        if !sent {
            self.return_mail(turn_id, true).await;
            boxed(|| self.close_proc()).await;
            let why = refused.map(|r| {
                if prompt::input_length_refusal(&r) {
                    format!(": Input exceeds maximum length; input {} UTF-8 bytes / {} characters; Orgtree budget {budget} bytes; mail {} items",
                        text.len(), text.chars().count(), mails.len())
                } else { format!(": {r}") }
            }).unwrap_or_default();
            return Err(anyhow!("the {} process did not accept the turn{why}", catalog::provider_label(&ctx.provider)));
        }
        // A rejected turn must not advance either envelope baseline.
        self.board_sent = board_record.clone();
        let mut accepted = serde_json::Map::new();
        if let Some(r) = envelope_record { accepted.insert("org_state".into(), r); }
        if let Some((_, r)) = sections_update { accepted.insert("prompt_sections".into(), r); }
        if let Some(r) = board_record { accepted.insert("usage".into(), r); }
        if !accepted.is_empty() {
            // D-223: the agent now holds this snapshot; later turns may point at it
            if let Err(e) = crate::runtime::envelope::commit(&self.engine, self.id, &Value::Object(accepted)).await {
                tracing::info!(agent = %self.name, error = %format!("{e:#}"), "envelope record not stored");
            }
        }
        let mut turn = Turn::new(turn_id, false);
        turn.sound = sound;
        turn.alert_turn = alert_turn;
        turn.input_shape = Some((text.len(), text.chars().count(), budget));
        turn.opening_mail = raw.iter().filter_map(|m| m["id"].as_i64()).collect();
        turn.agy_hang_origin_turn = raw.iter()
            .filter_map(|m| m["client_op"].as_str())
            .find_map(|op| crate::domain::runtime_notices::parse_agy_tool_hang_resume_origin(op, self.id));
        turn.agy_400_origin_turn = raw.iter()
            .filter_map(|m| m["client_op"].as_str())
            .find_map(|op| crate::domain::runtime_notices::parse_agy_400_resume_origin(op, self.id));
        turn.admitted_at = admitted_at;
        turn.serving_account = self.serving_account_of(&ctx);
        turn.account_lane = crate::agent_usage_history::canonical_lane(&self.engine, &ctx.provider, &ctx.tier, ctx.account.as_deref());
        turn.serving_provider = ctx.provider.clone();
        turn.serving_tier = ctx.tier.clone();
        // Capture only after the native turn send succeeds. Scope can change
        // during this turn without changing the speed actually sent to it.
        turn.persistent = matches!(self.proc.as_ref(), Some(Proc::Codex(p)) if p.effort.as_deref() == Some("persistent"));
        turn.fast_mode = match self.proc.as_ref() {
            Some(Proc::Codex(_)) if service_tier.is_some() => Some(fast),
            Some(Proc::Claude(_)) if ctx.provider == catalog::CLAUDE
                && crate::providers::fast_mode::claude_model_in(&self.engine.catalog, &ctx.model) => Some(fast),
            _ => None,
        };
        turn.codex_turn = codex_turn;
        turn.acp = self.proc.as_ref().is_some_and(Proc::is_acp);
        turn.agy_acp = self.proc.as_ref().is_some_and(Proc::is_agy_acp);
        turn.usage_base = self.codex_total.clone();
        turn.replay = replay;
        self.begin_turn(turn);
        if !followup.is_empty() {
            tracing::info!(agent = self.id, turn = turn_id, mail_ids = ?followup,
                "started follow-up turn for undelivered mid-turn mail");
            self.followup_mail.retain(|id| !followup.contains(id));
        }
        self.last_error = None;
        self.activity = Some(("thinking".into(), None));
        self.sent_print = self.proc_print.clone();
        if let Err(error) = self.save_next_turn_baseline().await {
            tracing::warn!(agent=self.id, %error, "next-turn launch baseline could not be recorded");
        }
        self.note_state(Some(admitted_at)).await;
        let client = self.engine.db.get().await?;
        client.execute("UPDATE ot.turns SET sent_at = now() WHERE id = $1", &[&turn_id]).await?;
        // For any hub mail delivered under the 3 s hub-outage availability fallback,
        // begin background read-receipt retries immediately instead of waiting for turn end.
        let outage_reads: Vec<(String, String)> = raw
            .iter()
            .filter(|m| m["extra"]["hub_read_claimed"] != true)
            .filter_map(|m| Some((m["net_id"].as_str()?.to_string(), m["net_hub"].as_str()?.to_string())))
            .collect();
        if !outage_reads.is_empty() {
            crate::net::note_read(&self.engine, self.org_id, &outage_reads);
        }
        let mut row = mail_row_with_reactions(&raw, &reaction_notices.transcript_rows, None);
        row["tokens"] = tokens;
        self.convo.append(&client, row).await?;
        drop(client);
        self.publish();
        self.changed(vec![Change::Mailbox(self.id)]);
        self.stream("text", json!({}));
        Ok(true)
    }

    /// Prepare, but do not install, a usage snapshot until send succeeds.
    fn usage_block(&self, ctx: &Ctx, sid: &str, persisted: Option<&Value>) -> crate::runtime::envelope::OrgState {
        crate::usage::turn_snapshot(&self.engine, &ctx.provider, ctx.account.as_deref(), &ctx.tier, &ctx.org_slug,
            sid, self.board_sent.as_ref().or(persisted).unwrap_or(&Value::Null))
    }

    /// The per-turn envelope before the mail (3.x layout, D-181): the
    /// `[ORG STATE]` block, then the provider-usage board. Fast-changing facts
    /// stay out of the system prompt so the provider's cache survives hires
    /// and status changes. Returns the text and the D-223 record to store once
    /// the turn was sent.
    async fn turn_context(&self, ctx: &Ctx) -> (String, Option<Value>, Option<Value>, Option<(String, Value)>) {
        let (mut s, record, persisted) = match crate::runtime::envelope::org_state(&self.engine, self.id).await {
            Ok(st) => (st.text, st.record, st.prior_usage),
            Err(e) => {
                tracing::warn!(agent = %self.name, error = %format!("{e:#}"), "org state block failed");
                (format!("[Orgtree] {} · you are {}", now_iso(), ctx.name), None, None)
            }
        };
        let sid = record.as_ref().and_then(|r| r["sid"].as_str()).or(ctx.session_id.as_deref()).unwrap_or("");
        let usage = self.usage_block(ctx, sid, persisted.as_ref());
        if !usage.text.is_empty() {
            s.push_str("\n\n");
            s.push_str(&usage.text);
        }
        (s, record, usage.record, self.sections_update(ctx).await)
    }

    /// The changed standing-text sections a Claude session has not been told
    /// about (runtime/prompt_sections.rs); None for every other lane, which
    /// read their prompt afresh when they start.
    async fn sections_update(&self, ctx: &Ctx) -> Option<(String, Value)> {
        let Some(Proc::Claude(p)) = self.proc.as_ref() else { return None };
        let sid = p.session_id.clone();
        let prior: Option<Value> = match self.engine.db.get().await {
            Ok(client) => client.query_opt("SELECT extra->'envelope'->'prompt_sections' FROM ot.agents WHERE id=$1", &[&self.id]).await
                .ok().flatten().and_then(|r| r.get::<_, Option<Value>>(0)).filter(|v| !v.is_null()),
            Err(_) => return None,
        };
        super::prompt_sections::update(&self.plan(ctx).sections, prior.as_ref(), &sid)
    }

    /// How each sender stands to this agent, for the `[MAIL]` headers.
    async fn rels_of(&self, mails: &[Mail]) -> std::collections::HashMap<String, String> {
        let senders: Vec<String> = mails.iter().map(|m| m.sender.clone()).collect();
        let mut rels = crate::runtime::envelope::relationships(&self.engine, self.id, &senders).await.unwrap_or_default();
        if let Err(e) = crate::runtime::envelope::add_feed_notes(&self.engine, mails, &mut rels).await {
            tracing::warn!(agent = self.id, error = %format!("{e:#}"), "feed mentions in outside mail could not be checked");
        }
        rels
    }

    /// Give a failed turn's mail back (`requeue`) or settle it as delivered.
    async fn return_mail(&self, turn_id: i64, requeue: bool) {
        if let Ok(client) = self.engine.db.get().await {
            if requeue {
                let _ = client
                    .execute(
                        "UPDATE ot.mail SET state = 'pending', turn_id = NULL WHERE turn_id = $1 AND state = 'delivering'",
                        &[&turn_id],
                    )
                    .await;
                drop(client);
                let _ = crate::domain::reactions::release_claimed_notices(&self.engine, turn_id).await;
                if let Ok(client) = self.engine.db.get().await {
                    let _ = client.execute("DELETE FROM ot.turns WHERE id = $1 AND sent_at IS NULL", &[&turn_id]).await;
                    let _ = client
                        .execute("UPDATE ot.agents SET inflight_at = NULL, row_version = row_version + 1 WHERE id = $1", &[&self.id])
                        .await;
                }
            } else {
                let _ = crate::domain::mail::acknowledge_turn(&self.engine, &client, turn_id).await;
                let _ = client
                    .execute("UPDATE ot.agents SET inflight_at = NULL, row_version = row_version + 1 WHERE id = $1", &[&self.id])
                    .await;
            }
        }
        self.changed(vec![Change::Mailbox(self.id)]);
    }

    /// Mid-turn mail after a tool call (the PostToolUse hook).
    async fn on_hook(&mut self, _input: &Value) -> Result<Value> {
        let Some(turn_id) = self.turn.as_ref().map(|t| t.id) else { return Ok(json!({})) };
        let Some(MidturnBatch { raw, batch, reaction_ids, reaction_rows }) = self.prepare_midturn_batch(turn_id, None).await? else {
            return Ok(json!({}));
        };
        let client = self.engine.db.get().await?;
        if let Some(guard)=crate::runtime::watchdogs::events::alert_turn(&self.engine,self.org_id,self.id,&self.name,&raw) {
            if let Some(t)=self.turn.as_mut(){t.alert_turn=Some(guard);}
        }
        let tokens = self.sent_tokens(&batch.text, batch.own.clone(), batch.extras.clone()).await;
        let text = batch.text;
        if let Some(t) = self.turn.as_mut() { t.activity = true; }
        let mut row = mail_row_with_reactions(&raw, &reaction_rows, Some("Delivered after a tool call."));
        row["tokens"] = tokens;
        let seq = self.convo.append(&client, row.clone()).await?;
        let ids: Vec<i64> = raw.iter().filter_map(|m| m["id"].as_i64()).collect();
        if !ids.is_empty() {
            let delivered = crate::domain::mail::acknowledge(&self.engine, &client, self.id, turn_id, &ids).await?;
            crate::runtime::watchdogs::events::mail_delivered(&self.engine,self.org_id,self.id,delivered);
        }
        if !reaction_ids.is_empty() {
            let _ = crate::domain::reactions::acknowledge_notice_ids(&**client, turn_id, &reaction_ids).await;
        }
        drop(client);
        let mut committed = row;
        committed["seq"] = json!(seq);
        committed["row_id"] = json!(format!("r{seq}"));
        committed["event_id"] = json!(format!("e{seq}"));
        self.changed(vec![Change::Mailbox(self.id)]);
        self.stream("steered", json!({ "committed_row": committed }));
        Ok(json!({ "hookSpecificOutput": { "hookEventName": "PostToolUse", "additionalContext": text } }))
    }

    /// Announce what this actor changed (see `changes`).
    fn changed(&self, ch: Vec<Change>) {
        // Mailbox bookkeeping must not re-publish watchdog alert delivery as mail.changed.
        let ch=ch.into_iter().map(|c|match c {Change::Mailbox(id)=>Change::MailboxQuiet(id),other=>other}).collect();
        crate::changes::notify(&self.engine, &self.org, ch);
    }

    #[nolog]
    fn stream(&mut self, kind: &str, extra: Value) {
        // Install completed rows and retire their partials in one renderer
        // update, before the next phase can appear. Durable rows carry only the
        // sanitized committed body; writing previews are bounded and ephemeral.
        let mut frame = json!({ "type": "node_stream", "node": self.name, "kind": kind, "text": "" });
        if self.turn.as_ref().is_none_or(|t|t.interrupted||t.killed) {frame["shell_output_clear"]=json!(true);}
        // One ordinal per partial, shared by token frames and HTTP snapshots.
        // Arrival through either transport must not change the display order.
        if matches!(kind, "delta" | "thinking" | "thinking_start") {
            if let Some(t) = self.turn.as_mut() {
                let slot = if kind == "delta" { &mut t.draft_order } else { &mut t.thinking_order };
                if slot.is_none() {
                    t.partial_serial += 1;
                    *slot = Some(t.partial_serial);
                }
                frame["stream_order"] = json!(*slot);
            }
        }
        if !matches!(kind, "delta" | "thinking") {
            frame["convo_rows"] = json!(self.convo.take_pending());
            frame["tool_writing"] = json!(self.turn.as_ref().map(|t| t.tool_writing.active(t.id)).unwrap_or_default());
            frame["draft_clear"] = json!(self.turn.as_ref().is_none_or(|t| t.draft.is_empty()));
            frame["thinking_clear"] = json!(kind != "thinking_start" && self.turn.as_ref().is_none_or(|t| t.thinking.is_empty()));
        }
        if let (Some(f), Some(e)) = (frame.as_object_mut(), extra.as_object()) {
            for (k, v) in e {
                f.insert(k.clone(), v.clone());
            }
        }
        crate::rig::stream_probe("actor", &self.name, &frame);
        self.org.emit_agent(self.id, frame);
    }

    /// A durable row with text landed: tell watching desks, move the epoch,
    /// and record at most one `@user` attention mention per turn.
    #[nolog]
    async fn text_landed(&mut self) {
        let already = self.turn.as_ref().and_then(|t| t.user_mention.clone());
        if let (Some((seq, blurb)), Some(turn_id)) = (
            self.convo.pending_user_mention(already.as_ref()),
            self.turn.as_ref().map(|t| t.id),
        ) {
            let mention_id = format!("um-{turn_id}-{seq}");
            let um = json!({
                "id": mention_id,
                "turn_id": turn_id,
                "seq": seq,
                "event_id": format!("e{seq}"),
                "blurb": blurb,
                "at": now_iso(),
            });
            if let Some(t) = self.turn.as_mut() {
                t.user_mention = Some((seq, blurb));
            }
            if let Ok(client) = self.engine.db.get().await {
                let res = if already.is_some() {
                    client
                        .execute(
                            "UPDATE ot.agents
                                SET extra = jsonb_set(coalesce(extra, '{}'::jsonb), '{user_mention}', $2::jsonb, true),
                                    row_version = row_version + 1
                              WHERE id = $1 AND extra->'user_mention'->>'id' = $3",
                            &[&self.id, &um, &mention_id],
                        )
                        .await
                } else {
                    client
                        .execute(
                            "UPDATE ot.agents
                                SET extra = jsonb_set(coalesce(extra, '{}'::jsonb), '{user_mention}', $2::jsonb, true),
                                    row_version = row_version + 1
                              WHERE id = $1",
                            &[&self.id, &um],
                        )
                        .await
                };
                drop(client);
                if res.is_ok_and(|n| n > 0) {
                    self.changed(vec![Change::Agent(self.id)]);
                }
            }
        }
        self.text_frames += 1;
        self.stream("text", json!({}));
    }

    #[nolog]
    async fn on_claude(&mut self, v: Value) -> Result<()> {
        if let Some(t) = self.turn.as_mut() {
            t.last_event = Instant::now();
        }
        if v.get("parent_tool_use_id").is_none_or(|p|p.is_null())
            && matches!(v["type"].as_str(),Some("assistant"|"user"|"system"|"result")) {
            let before=self.live_helpers.view();
            self.live_helpers.claude(&v,&now_iso());
            if before!=self.live_helpers.view() {self.publish();}
        }
        let counts = self.tasks.counts();
        let mut reported = None;
        if let Some(stopped) = self.tasks.observe(&v) {
            reported = Some(stopped.task_id.clone());
            let (engine, org_id, id) = (self.engine.clone(), self.org_id, self.id);
            let span = tracing::Span::current();
            tokio::spawn(tracing::Instrument::instrument(async move {
                recovery::task_stopped(&engine, org_id, id, stopped).await;
            }, span));
        }
        let sub = v.get("parent_tool_use_id").map(|p| !p.is_null()).unwrap_or(false);
        if sub {
            // Only a root call already known to this parent turn can own a
            // transcript. Grandchild calls cannot create another view.
            if let Some(tool) = v["parent_tool_use_id"].as_str() {
                let key = self.turn.as_ref().and_then(|t| t.tools.get(tool).and_then(|mid| t.rows.get(mid)))
                    .map(|(seq, _)| (*seq, tool.to_string()));
                if let Some(transcript) = key.and_then(|key| self.helpers.get_mut(&key)) {
                    transcript.observe(&v);
                    if transcript.dirty && self.helper_due.is_none() {
                        self.helper_due = Some(Instant::now() + super::helper_transcript::FLUSH_EVERY);
                    }
                }
            }
            return Ok(());
        }
        if !sub && v["type"] == "system" {
            match v["subtype"].as_str() {
                Some("task_started") => self.follow_claude_background(&v),
                Some("task_notification") => self.on_claude_late(&v, reported.as_deref()).await,
                _ => {}
            }
        }
        if self.tasks.counts() != counts {
            self.publish();
            // a process kept open for its background tasks closes when they are over
            self.release_held().await;
        }
        match v["type"].as_str() {
            Some("system") => match v["subtype"].as_str() {
                Some("init") => {
                    // a query starts: one the CLI started by itself before it is over
                    self.claude_own = false;
                    self.on_init(&v);
                    // a conditional Claude seat (Mythos) runs the model it asked for, or the turn ends saying
                    // so: the CLI can move a refused model to its tier's default by itself
                    if !sub && self.turn.is_some() {
                        let asked = match &self.proc {
                            Some(Proc::Claude(p)) => p.model.clone(),
                            _ => String::new(),
                        };
                        if let Some(why) = crate::providers::claude_models::substituted_in(&self.engine.catalog, &asked, v["model"].as_str().unwrap_or("")) {
                            self.kill_proc().await;
                            self.end_turn(Some(why), Value::Null).await?;
                            return Ok(());
                        }
                    }
                    if !sub && self.turn.is_none() {
                        // a turn the CLI started by itself, to hand the model a
                        // background task's notification (an idle CLI prints
                        // nothing before its input: measured on 2.1.292). The
                        // interrupt ends it before its model call; the
                        // notification stays in the session for the next turn.
                        if let Some(Proc::Claude(p)) = &self.proc {
                            if !p.interrupt() {
                                tracing::warn!(agent = %self.name, "the CLI could not be reached to cancel a turn it started by itself");
                            }
                        }
                        self.claude_own = true;
                        let session = v["session_id"].as_str().unwrap_or("").to_string();
                        self.own_turn_cancelled("Claude Code CLI", &session).await;
                    }
                }
                Some("status") => match v["status"].as_str() {
                    Some("compacting") => self.compact_start().await?,
                    None if v["compact_result"] == "failed" => self.compact_close("failed", Value::Null).await?,
                    _ => {}
                },
                Some("compact_boundary") => {
                    crate::domain::runtime_notices::compacted(&self.engine,self.org_id,self.id,!self.turn.as_ref().map(|t|t.compact).unwrap_or(false)).await?;
                    let pre = v.pointer("/compact_metadata/pre_tokens").cloned().unwrap_or(Value::Null);
                    self.compact_close("done", pre).await?;
                    if let Some(turn) = self.turn.as_mut().filter(|t| !t.compact) {
                        // the last boundary wins; none reported leaves no size (the estimate stays)
                        turn.post_compact_size = super::context_reset::post_compaction_size(&v);
                    }
                }
                _ => {}
            },
            Some("rate_limit_event") => {
                if let Some(turn) = self.turn.as_mut() {
                    turn.rate_limit = v.get("rate_limit_info").cloned();
                    turn.limit_signal |= crate::account_marks::limit_signal(&v["rate_limit_info"]);
                }
            }
            // the lines of a turn the CLI started by itself are no turn's of the agent
            Some("stream_event" | "assistant" | "user") if self.claude_own => {}
            Some("stream_event") if !sub => self.on_stream_event(&v["event"]),
            Some("assistant") if !sub => self.on_assistant(&v).await?,
            Some("user") if !sub => { self.finish_claude_metrics().await?; self.on_tool_results(&v).await?; },
            Some("result") if self.claude_own => {
                self.claude_own = false;
                tracing::info!(agent = %self.name, subtype = ?v["subtype"], "the turn the CLI started by itself ended");
            }
            Some("result") if self.turn.is_some() => { self.finish_claude_metrics().await?; self.on_result(&v).await?; },
            Some("result") => {
                tracing::info!(agent = %self.name, subtype = ?v["subtype"], "a result outside any turn; ignored");
            }
            _ => {}
        }
        Ok(())
    }

    /// One app-server notification (Codex's stream).
    #[nolog]
    async fn on_codex(&mut self, v: Value) -> Result<()> {
        if let Some(t) = self.turn.as_mut() {
            t.last_event = Instant::now();
        }
        let method = v["method"].as_str().unwrap_or("").to_string();
        let p = &v["params"];
        match method.as_str() {
            "thread/tokenUsage/updated" => {
                if self.turn.as_ref().is_some_and(|t| p["turnId"].as_str().zip(t.codex_turn.as_deref()).is_some_and(|(a,b)| a!=b)) { return Ok(()); }
                let tu = p["tokenUsage"].clone();
                self.codex_total = Some(tu["total"].clone());
                if let Some(t) = self.turn.as_mut() {
                    t.usage = tu;
                }
                if p["turnId"].as_str().is_some_and(|id| self.turn.as_ref().and_then(|t|t.codex_turn.as_deref())==Some(id)) {
                    self.finish_usage_receipt(p.pointer("/tokenUsage/last/reasoningOutputTokens").and_then(Value::as_u64),
                        p.pointer("/tokenUsage/last/outputTokens").and_then(Value::as_u64)).await?;
                }
            }
            "item/commandExecution/outputDelta" => {
                if let Some(update)=self.turn.as_ref().and_then(|t|t.codex_turn.as_deref()).and_then(|turn|super::shell_output::codex(&v,turn)) {
                    self.observe_output(update.id,update.text,update.append);
                }
            }
            "account/rateLimits/updated" => {
                if let Some(turn) = self.turn.as_mut() {
                    turn.rate_limit = Some(p["rateLimits"].clone());
                    turn.limit_signal |= crate::account_marks::limit_signal(&p["rateLimits"]);
                }
            },
            "item/agentMessage/delta" => {
                let text = p["delta"].as_str().unwrap_or("");
                if let Some(t) = self.turn.as_mut() {
                    t.activity = true;
                    if let Some(id)=p["itemId"].as_str().filter(|s|!s.is_empty()) { t.draft_key=Some(super::incomplete_response::key("codex",id)); }
                    if t.draft.len() < 64_000 {
                        t.draft.push_str(text);
                    }
                }
                self.stream("delta", json!({ "text": text }));
                self.set_activity("writing", None);
            }
            "item/reasoning/summaryTextDelta" | "item/reasoning/textDelta" => {
                let text = p["delta"].as_str().unwrap_or("");
                if let Some(t) = self.turn.as_mut() {
                    t.activity = true;
                    if t.thinking.len() < 16_000 {
                        t.thinking.push_str(text);
                    }
                }
                self.stream("thinking", json!({ "text": text }));
            }
            "item/started" if p["item"]["type"] == "contextCompaction" => self.compact_start().await?,
            "item/completed" if p["item"]["type"] == "contextCompaction" => {
                self.compact_settled = self.compact_open.is_some();
                if self.compact_settled {
                    self.compact_close("done", Value::Null).await?;
                }
            }
            "item/started" => self.on_codex_item(p, false).await?,
            "item/completed" => self.on_codex_item(p, true).await?,
            "turn/plan/updated" => self.on_codex_plan(p).await?,
            "model/rerouted" => {
                if let Some(t) = self.turn.as_mut() {
                    t.model = p["toModel"].as_str().map(str::to_string);
                }
            }
            "error" => {
                if !p["willRetry"].as_bool().unwrap_or(false) {
                    if let Some(t) = self.turn.as_mut() {
                        t.codex_error = p.pointer("/error/message").and_then(Value::as_str).map(|s| gist(s, 600));
                        t.codex_error_extra = json!({ "info": p.pointer("/error/codexErrorInfo"), "details": p.pointer("/error/additionalDetails") });
                    }
                }
            }
            "orgtree/denied" => {
                if let Some(t) = self.turn.as_mut() {
                    t.denials.push(p.clone());
                }
            }
            "thread/compacted" => {
                crate::domain::runtime_notices::compacted(&self.engine,self.org_id,self.id,true).await?;
                // the compaction item may already have closed its row
                if !std::mem::take(&mut self.compact_settled) {
                    self.compact_close("done", Value::Null).await?;
                }
            }
            "turn/completed" => {
                let turn = &p["turn"];
                // only this turn's completion ends it
                let ours = self.turn.as_ref().and_then(|t| t.codex_turn.clone()).unwrap_or_default();
                if !ours.is_empty() && turn["id"].as_str().map(|id| id != ours).unwrap_or(false) {
                    return Ok(());
                }
                let interrupted = self.turn.as_ref().map(|t| t.interrupted).unwrap_or(false);
                let error = match turn["status"].as_str().unwrap_or("completed") {
                    "failed" => Some(
                        turn.pointer("/error/message")
                            .and_then(Value::as_str)
                            .map(|s| gist(s, 600))
                            .or_else(|| self.turn.as_ref().and_then(|t| t.codex_error.clone()))
                            .unwrap_or_else(|| "the Codex turn failed".into()),
                    ),
                    "interrupted" if !interrupted => Some("the Codex turn was interrupted".into()),
                    _ => None,
                };
                // the typed error rides with the result: the message alone cannot tell a request-rate 429 from a usage wall
                let stored = self.turn.as_ref().map(|t| t.codex_error_extra.clone()).unwrap_or(Value::Null);
                let typed = |key: &str| turn.pointer(&format!("/error/{key}")).filter(|v| !v.is_null()).cloned();
                let extra = json!({
                    "info": typed("codexErrorInfo").unwrap_or_else(|| stored["info"].clone()),
                    "details": typed("additionalDetails").unwrap_or_else(|| stored["details"].clone()),
                });
                self.end_turn(error, json!({ "codex": true, "codex_error": extra })).await?;
            }
            _ => {}
        }
        Ok(())
    }

    /// One Muse host notification (its session's stream, MSP v1). Only the
    /// running turn's items and usage count, and the settling of a call Muse
    /// moved to the background in an earlier turn; a turn Orgtree did not
    /// start (a scheduled or automatic one, or the one Muse starts to hand
    /// over a background result) is cancelled, because Orgtree admits turns.
    #[nolog]
    async fn on_muse(&mut self, v: Value) -> Result<()> {
        if let Some(t) = self.turn.as_mut() {
            t.last_event = Instant::now();
        }
        let method = v["method"].as_str().unwrap_or("").to_string();
        let p = &v["params"];
        let ours = self.turn.as_ref().and_then(|t| t.codex_turn.clone());
        let of_ours = |turn: &Value| turn.as_str().is_some_and(|id| Some(id) == ours.as_deref());
        match method.as_str() {
            "turn/started" => {
                if let Some(id) = p["turnId"].as_str().filter(|id| Some(*id) != ours.as_deref()) {
                    // a host holding a background result for an idle agent starts
                    // one again at once after each cancel
                    // The protocol reader already cancelled it, ahead of
                    // this mailbox's admission/prompt/database work.
                    self.own_turn_cancelled("Muse host", id).await;
                }
            }
            "item/started" | "item/updated" | "item/completed" => {
                let item = &p["item"];
                let done = method == "item/completed" || item["status"].as_str().is_some_and(|s| s != "inProgress");
                // a compaction may run outside any turn (`/compact`)
                if item["kind"] == "compaction" && item["status"] == "inProgress" {
                    self.compact_start().await?;
                } else if item["kind"] == "compaction" {
                    self.on_muse_compaction(item).await?;
                } else if of_ours(&item["turnId"]) {
                    self.on_muse_item(p, done, method=="item/started").await?;
                } else if done && item["kind"]=="agentMessage" {
                    self.complete_retained("muse",item["itemId"].as_str().unwrap_or(""),&[item["text"].as_str().unwrap_or("").to_string()]).await?;
                } else if done && item["itemId"].as_str().is_some_and(|i| self.muse_bg.contains_key(i)) {
                    self.on_muse_late(item).await?;
                }
            }
            "item/delta" => {
                let id = p["itemId"].as_str().unwrap_or("");
                let kind = self.turn.as_ref().and_then(|t| t.muse_items.get(id).cloned()).unwrap_or_default();
                let text = p["delta"].as_str().unwrap_or("");
                let field = p["field"].as_str().unwrap_or("text");
                match (kind.as_str(), field) {
                    ("agentMessage", "text") => {
                        if let Some(t) = self.turn.as_mut() {
                            t.activity = true;
                            t.draft_key=(!id.is_empty()).then(||super::incomplete_response::key("muse",id));
                            if t.draft.len() < 64_000 {
                                t.draft.push_str(text);
                            }
                        }
                        self.stream("delta", json!({ "text": text }));
                        self.set_activity("writing", None);
                    }
                    ("reasoning", f) if f == "text" || f.starts_with("summary.") => {
                        if let Some(t) = self.turn.as_mut() {
                            t.activity = true;
                            if t.thinking.len() < 16_000 {
                                t.thinking.push_str(text);
                            }
                        }
                        self.stream("thinking", json!({ "text": text }));
                    }
                    ("toolCall", "visibleOutput" | "output") => {
                        if let Some(update)=ours.as_deref().and_then(|turn|super::shell_output::muse(&v,turn)) {
                            self.observe_output(update.id,update.text,update.append);
                        }
                    },
                    _ => {}
                }
            }
            "session/tokenUsage" if of_ours(&p["turnId"]) => {
                // one model completion of this turn: summed per turn. Muse's
                // `inputTokens` holds the cached part (measured on 1.4.6);
                // `promptTokens` is the counted-once prompt, the occupancy
                let u = &p["usage"];
                let n = |v: &Value, k: &str| v.get(k).and_then(Value::as_i64).unwrap_or(0);
                if let Some(t) = self.turn.as_mut() {
                    let prompt = p["promptTokens"].as_i64().unwrap_or_else(|| n(u, "inputTokens"));
                    let cached = u.get("cacheReadTokens").and_then(Value::as_i64).unwrap_or_else(|| n(u, "cachedTokens")).min(prompt);
                    let acc = &mut t.usage;
                    if !acc.is_object() {
                        *acc = json!({ "input": 0, "cache_read": 0, "cache_write": 0, "output": 0, "requests": 0 });
                    }
                    acc["input"] = json!(n(acc, "input") + (prompt - cached).max(0));
                    acc["cache_read"] = json!(n(acc, "cache_read") + cached);
                    acc["cache_write"] = json!(n(acc, "cache_write") + n(u, "cacheWriteTokens"));
                    acc["output"] = json!(n(acc, "output") + n(u, "outputTokens"));
                    if let Some(prompt)=p["promptTokens"].as_i64().or_else(||u["inputTokens"].as_i64()).filter(|n|*n>=0) {
                        acc["last_prompt"] = json!(prompt);
                    }
                    acc["requests"] = json!(n(acc, "requests") + 1);
                    if let Some(m) = p["modelId"].as_str() {
                        t.model = Some(m.to_string());
                    }
                }
                self.finish_usage_receipt(u["reasoningTokens"].as_u64(),u["outputTokens"].as_u64()).await?;
            }
            "session/contextUsage" => {
                if let Some(t) = self.turn.as_mut() {
                    if !t.usage.is_object() {t.usage=json!({});}
                    t.usage["context_used"] = p["usedTokens"].clone();
                    t.usage["context_window"] = p["windowTokens"].clone();
                }
            }
            "usage/changed" => {
                // the login the host runs on (an API key has no usage windows)
                let (model, root) = match &self.proc {
                    Some(Proc::Muse(m)) if !m.metered => (m.model.clone(), m.login_root.clone()),
                    _ => return Ok(()),
                };
                if crate::usage::muse_observed(&self.engine, root.as_deref(), p, Some(&model)).await && root.is_none() {
                    crate::usage::muse_publish(&self.engine);
                }
            }
            "session/todoListChanged" => {
                let plan: Vec<Value> = p["items"].as_array().cloned().unwrap_or_default().iter().map(|i| {
                    json!({ "step": i["text"], "status": i["status"] })
                }).collect();
                // a list a tool call wrote (`sourceTool`: write_todos) goes onto
                // that call's chip; any other onto the plan chip Codex's plan
                // updates draw
                let source = p["sourceTool"].as_str().unwrap_or("");
                if source.is_empty() || !self.muse_todos_on_call(source, &plan).await? {
                    self.on_codex_plan(&json!({ "plan": plan })).await?;
                }
            }
            "session/modelChanged" => {
                let pinned = match &self.proc {
                    Some(Proc::Muse(m)) => m.model.clone(),
                    _ => String::new(),
                };
                if let Some(m) = p["modelId"].as_str().filter(|m| !pinned.is_empty() && *m != pinned) {
                    // the seat's model is asserted, not assumed: a session that moved
                    // off it is not used again
                    tracing::warn!(agent = %self.name, model = m, pinned = %pinned, "the Muse session changed model; its host is replaced");
                    self.reconfigured = true;
                }
            }
            "session/modelRouteUnserved" => {
                tracing::warn!(agent = %self.name, model = ?p["modelId"], "Muse can no longer serve this session's model");
                self.last_error = Some(format!("Muse can no longer serve {}", p["modelId"].as_str().unwrap_or("this model")));
                self.reconfigured = true;
            }
            "turn/retryScheduled" if of_ours(&p["turnId"]) => {
                tracing::info!(agent = %self.name, attempt = ?p["attempt"], max = ?p["maxAttempts"], delay_ms = ?p["retryDelayMs"],
                    kind = ?p["errorKind"], reason = ?p["reason"], "Muse retries a model request");
            }
            "turn/foregroundCompleted" if of_ours(&p["turnId"]) => {
                // reminder agents are switched off for Orgtree hosts; one holding
                // the turn open anyway is recorded, not waited on silently
                tracing::warn!(agent = %self.name, blocking = ?p["blockingAgents"], "background reminder checks hold the Muse turn open");
            }
            "orgtree/denied" => {
                if let Some(t) = self.turn.as_mut() {
                    t.denials.push(p.clone());
                }
            }
            "turn/completed" if of_ours(&p["turnId"]) => {
                let interrupted = self.turn.as_ref().map(|t| t.interrupted).unwrap_or(false);
                let e = &p["error"];
                if let Some(t) = self.turn.as_mut() {
                    if e.is_object() {
                        t.muse_error = Some((e["kind"].as_str().unwrap_or("").to_string(), e["retryable"].as_bool().unwrap_or(false)));
                        t.muse_quota = e.pointer("/quota/resetsAtMs").and_then(Value::as_i64).and_then(DateTime::from_timestamp_millis);
                    }
                    // the turn's own aggregate, when the host reports one
                    if let Some(u) = p.get("usage").filter(|u| u.is_object()) {
                        let n = |k: &str| u.get(k).and_then(Value::as_i64).unwrap_or(0);
                        let cached = u.get("cacheReadTokens").and_then(Value::as_i64).unwrap_or_else(|| n("cachedTokens")).min(n("inputTokens"));
                        let last = t.usage["last_prompt"].clone();
                        let mut agg = json!({ "input": (n("inputTokens") - cached).max(0), "cache_read": cached,
                                              "cache_write": n("cacheWriteTokens"), "output": n("outputTokens"), "last_prompt": last });
                        for k in ["context_used", "context_window", "children"] {
                            if !t.usage[k].is_null() {
                                agg[k] = t.usage[k].clone();
                            }
                        }
                        t.usage = agg;
                    }
                }
                let error = match p["terminal"].as_str().unwrap_or("completed") {
                    "completed" => None,
                    "cancelled" if interrupted => None,
                    "cancelled" => Some("the Muse turn was cancelled".to_string()),
                    "failed" => Some(
                        e["message"].as_str().or(p["reason"].as_str()).map(|s| gist(s, 600))
                            .unwrap_or_else(|| "the Muse turn failed".into()),
                    ),
                    other => Some(format!("the Muse turn ended {other}")),
                };
                self.end_turn(error, json!({ "muse": true, "duration_ms": p["durationMs"] })).await?;
            }
            _ => {}
        }
        Ok(())
    }

    /// A Muse item of the running turn started, changed or settled: text
    /// rows, thoughts, tool chips, and the child runs a session starts (a
    /// subagent the scope does not allow is stopped at once; a reminder
    /// child is recorded, its usage kept apart from the turn's).
    #[nolog]
    async fn on_muse_item(&mut self, params: &Value, done: bool, started: bool) -> Result<()> {
        let item=&params["item"];
        if item["kind"]=="subagent" {
            self.live_helpers.muse(item,done,&now_iso());self.publish();
        }
        if done && item["kind"]=="agentMessage"
            && self.complete_retained("muse",item["itemId"].as_str().unwrap_or(""),&[item["text"].as_str().unwrap_or("").to_string()]).await?.is_some() { return Ok(()); }
        if self.turn.is_none() {
            return Ok(());
        }
        let kind = item["kind"].as_str().unwrap_or("").to_string();
        let id = item["itemId"].as_str().unwrap_or("").to_string();
        // Only the actual native start may begin a clock. An in-progress
        // item/updated is not a start; observe ends before diagnostic/DB waits.
        let think_secs=if kind=="reasoning" {
            match (self.turn.as_mut(),self.proc.as_ref()) {
                (Some(t),Some(Proc::Muse(p)))=>t.codex_turn.as_deref().and_then(|turn|t.muse_thinking.observe(params,started,done,&p.session_id,turn,Instant::now())),
                _=>None,
            }
        } else {None};
        // a settled tool call Orgtree stopped: the silence limit it passed
        let mut stopped_after: Option<u64> = None;
        if let Some(t) = self.turn.as_mut() {
            t.activity = true;
            if done {
                t.muse_items.remove(&id);
            } else {
                t.muse_items.insert(id.clone(), kind.clone());
            }
            if kind == "toolCall" {
                stopped_after = muse_track_tool(&mut t.muse_tools, &id, item, done).and_then(|c| c.stop_asked).map(|(_, limit)| limit);
            }
            if kind=="reasoning" {t.token_metrics.receipt.thought(&id,done);}
            if kind=="agentMessage" && done {t.token_metrics.receipt.text_of(&id,item["text"].as_str().unwrap_or(""));}
            if !done && kind=="toolCall" && !t.tools.contains_key(&id) {t.token_metrics.receipt.calls=true;}
        }
        if let Some(limit) = stopped_after {
            tracing::info!(agent = %self.name, item = %id, tool = ?item["tool"], status = ?item["status"], limit_s = limit,
                "a Muse tool call Orgtree stopped at the silence limit has settled");
        }
        match kind.as_str() {
            "userMessage" | "hookRun" | "sideChat" | "compaction" => {}
            "agentMessage" => {
                if !done {
                    if let Some(t) = self.turn.as_mut() {
                        t.draft.clear();
                        t.draft_key=(!id.is_empty()).then(||super::incomplete_response::key("muse",&id));
                        t.draft_order = None;
                    }
                    self.set_activity("writing", None);
                    return Ok(());
                }
                let text = item["text"].as_str().unwrap_or("").to_string();
                if text.trim().is_empty() {
                    return Ok(());
                }
                let row = json!({ "role": "assistant", "text": text, "tools": [], "ts": now_iso(), "assistant_id": id });
                let client = self.engine.db.get().await?;
                let seq = self.convo.append(&client, row.clone()).await?;
                drop(client);
                if let Some(t) = self.turn.as_mut() {
                    t.rows.insert(id.clone(), (seq, row));
                    t.codex_row = Some(id);
                    t.draft.clear();
                    t.draft_order = None;
                }
                self.text_landed().await;
            }
            "reasoning" => {
                if !done {
                    if !started {return Ok(());}
                    if let Some(t) = self.turn.as_mut() {
                        t.thinking.clear();
                        t.thinking_order = None;
                    }
                    self.stream("thinking_start", json!({}));
                    self.set_activity("thinking", None);
                    return Ok(());
                }
                let parts: Vec<String> = item["summary"].as_array()
                    .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
                    .filter(|v: &Vec<String>| !v.is_empty())
                    .or_else(|| item["text"].as_str().map(|s| vec![s.to_string()]))
                    .unwrap_or_default();
                let body = parts.join("\n");
                let previous=self.turn.as_ref().and_then(|t|t.rows.get(&id).cloned());
                let row=super::muse_thinking::row(&id,convo::clip(&body,20_000).0,previous.as_ref().map(|(_,r)|r.clone()),&now_iso(),think_secs);
                let client = self.engine.db.get().await?;
                let seq=if let Some((seq,_))=previous {self.convo.update(&client,seq,row.clone()).await?;seq}
                    else {self.convo.append(&client,row.clone()).await?};
                drop(client);
                if let Some(t) = self.turn.as_mut() {
                    t.rows.insert(id.clone(), (seq, row));
                    t.codex_row = Some(id);
                    t.thinking.clear();
                    t.thinking_order = None;
                }
                self.stream("thought", json!({}));
            }
            _ => {
                if kind == "subagent" && !done {
                    let allowed = self.load_ctx().await.map(|c| c.effective["tools"].get("subagents").and_then(Value::as_bool).unwrap_or(true)).unwrap_or(false);
                    if !allowed {
                        if let (Some(Proc::Muse(m)), Some(sub)) = (&self.proc, item["subagentId"].as_str()) {
                            tracing::warn!(agent = %self.name, subagent = sub, "stopping a Muse subagent this agent's scope does not allow");
                            m.stop_subagent(sub, "this agent's scope does not allow subagents");
                        }
                    }
                }
                if kind == "reminderChild" || kind == "workflow" {
                    tracing::warn!(agent = %self.name, kind = %kind, status = ?item["status"], "Muse started a child run Orgtree switched off");
                }
                let (name, input) = muse_tool(item);
                let stored_read=done && item["status"]=="completed" && token_counts::is_file_read(&name)
                    && !self.turn.as_ref().is_some_and(|t|t.acp);
                // Fetch retained bytes before acquiring a database client.
                let read_sample=if stored_read {self.muse_read_sample(item).await} else {None};
                let client = self.engine.db.get().await?;
                let known = self.turn.as_ref().map(|t| t.tools.contains_key(&id)).unwrap_or(false);
                if !known {
                    crate::runtime::watchdogs::activity(&self.engine, self.id, &format!("tool_call {name}"));
                    let Some(key) = self.codex_row(&client, &id).await? else { return Ok(()) };
                    let update = {
                        let Some(t) = self.turn.as_mut() else { return Ok(()) };
                        let Some((seq, row)) = t.rows.get_mut(&key) else { return Ok(()) };
                        let chip = json!({ "id": id, "name": name, "arg": convo::tool_arg(&name, &input), "input": input,
                                           "started_at": now_iso(), "refs": convo::tool_refs(&name, &input, None) });
                        if let Some(tools) = row["tools"].as_array_mut() {
                            tools.push(chip);
                        }
                        t.tools.insert(id.clone(), key.clone());
                        (*seq, row.clone())
                    };
                    self.convo.update(&client, update.0, update.1).await?;
                    if !done {
                        drop(client);
                        if let Some(output)=item["visibleOutput"].as_str() {self.observe_output(&id,output,false);}
                        self.follow_muse_background(&id, &name, &input);
                        self.set_activity("tool", Some(name));
                        self.stream("tool", json!({ "id": id }));
                        return Ok(());
                    }
                }
                if !done {
                    self.update_active_input(&client, &id, &name, &input).await?;
                    if let Some(output)=item["visibleOutput"].as_str() {self.observe_output(&id,output,false);}
                    self.follow_muse_background(&id, &name, &input);
                    return Ok(());
                }
                if let Some(bg) = self.muse_bg.remove(&id) {
                    // it finished inside its own turn, which Muse gives the result
                    // to, unless the turn's last model step had begun (`bg_result`)
                    tracing::info!(agent = %self.name, item = %id, tool = %name, status = ?item["status"],
                        "a Muse call moved to the background settled within its turn");
                    self.bg_in_turn.push(muse_finished_note(&bg, item));
                    self.publish();
                }
                let (text, failed) = muse_result(item);
                let raw_output=token_counts::muse_output(item);
                let output_tokens=if stored_read {self.read_output_estimate(&id,read_sample).await}
                    else {self.output_estimate(&id,raw_output.as_deref()).await};
                let update = {
                    let Some(t) = self.turn.as_mut() else { return Ok(()) };
                    if let Some(u) = item.get("usage").filter(|u| u.is_object()) {
                        // a child's own usage: kept beside the turn's, never in it
                        let n = |k: &str| u.get(k).and_then(Value::as_i64).unwrap_or(0);
                        if !t.usage.is_object() {
                            t.usage = json!({});
                        }
                        let c = &mut t.usage["children"];
                        if !c.is_object() {
                            *c = json!({ "input": 0, "output": 0, "runs": 0 });
                        }
                        c["input"] = json!(c["input"].as_i64().unwrap_or(0) + n("inputTokens"));
                        c["output"] = json!(c["output"].as_i64().unwrap_or(0) + n("outputTokens"));
                        c["runs"] = json!(c["runs"].as_i64().unwrap_or(0) + 1);
                    }
                    let Some(key) = t.tools.get(&id).cloned() else { return Ok(()) };
                    let base_tool = name.rsplit("__").next().unwrap_or(&name);
                    let call_id = item["callId"].as_str().unwrap_or(&id);
                    if !failed { super::manual_mail::bind_fallback(&t.cards,&mut t.manual_reads,&[call_id,&id],&name,&input,&text); }
                    let card = convo::take_matching_tool_card(&mut t.cards, &[call_id, &id], base_tool, &input, &text, !failed);
                    let Some((seq, row)) = t.rows.get_mut(&key) else { return Ok(()) };
                    if let Some(chips) = row["tools"].as_array_mut() {
                        for chip in chips.iter_mut().filter(|c| c["id"].as_str() == Some(id.as_str())) {
                            muse_settle_chip(chip, item, &input, &text, failed);
                            token_counts::apply(chip,output_tokens.as_ref());
                            if let Some(limit) = stopped_after {
                                chip["error"] = json!(format!("stopped by Orgtree: no output for {} (the silence limit)", span_text(limit)));
                            }
                            convo::retain_failed_shell_output(chip, &text, failed, item["truncated"] == true);
                            if let Some(extra) = card.as_ref() {
                                convo::apply_tool_card(chip, extra);
                            }
                        }
                    }
                    (*seq, row.clone())
                };
                self.convo.update(&client, update.0, update.1).await?;
                drop(client);
                self.settle_manual_mail(&[&id,item["callId"].as_str().unwrap_or(&id)]).await?;
                self.set_activity("thinking", None);
                self.stream("tool", json!({}));
            }
        }
        Ok(())
    }

    /// A Muse compaction settled: the transcript and the agent's record say so.
    async fn on_muse_compaction(&mut self, item: &Value) -> Result<()> {
        let outcome = item["outcome"].as_str().unwrap_or("");
        if outcome != "compacted" {
            tracing::info!(agent = %self.name, outcome, reason = ?item["reason"], "Muse compaction did not compact");
            return self.compact_close("failed", Value::Null).await;
        }
        crate::domain::runtime_notices::compacted(&self.engine, self.org_id, self.id, true).await?;
        self.compact_close("done", Value::Null).await
    }

    /// The harness reported a compaction start: the desk gets one live row,
    /// timed from this receipt (the harness reports no earlier time).
    async fn compact_start(&mut self) -> Result<()> {
        if self.compact_open.is_some() {
            return Ok(());
        }
        self.compact_settled = false;
        let mut row = json!({ "role": "system", "text": "Compacting context", "ts": now_iso(), "kind": "compact", "tokens": token_counts::not_counted(token_counts::PROVIDER_SUMMARY),
                              "compact_state": "running", "compact_started_at": now_iso() });
        let client = self.engine.db.get().await?;
        let seq = self.convo.append(&client, row.clone()).await?;
        drop(client);
        row["seq"] = json!(seq);
        self.compact_open = Some((seq, row));
        self.text_landed().await;
        Ok(())
    }

    /// The compaction ended (`done`, `failed`) or was cut off (`interrupted`):
    /// the open row becomes the finished record. With no reported start there
    /// is no row to close, so a finished one is added without a duration.
    async fn compact_close(&mut self, state: &str, pre_tokens: Value) -> Result<()> {
        if state == "done" {
            if let Some(turn)=self.turn.as_mut() { turn.cli_compacted=true; }
        }
        let text = match state {
            "done" => "Context compacted",
            "failed" => "Context compaction failed",
            _ => "Context compaction interrupted",
        };
        let Some((seq, mut row)) = self.compact_open.take() else {
            if state != "done" {
                return Ok(());
            }
            let mut row = json!({ "role": "system", "text": text, "ts": now_iso(), "kind": "compact", "tokens": token_counts::not_counted(token_counts::PROVIDER_SUMMARY) });
            if !pre_tokens.is_null() {
                row["pre_tokens"] = pre_tokens;
            }
            let client = self.engine.db.get().await?;
            self.convo.append(&client, row).await?;
            drop(client);
            self.text_landed().await;
            return Ok(());
        };
        row["text"] = json!(text);
        row["compact_state"] = json!(state);
        // a cut-off compaction has no reported end, so none is written
        if state != "interrupted" {
            row["compact_ended_at"] = json!(now_iso());
        }
        if !pre_tokens.is_null() {
            row["pre_tokens"] = pre_tokens;
        }
        let client = self.engine.db.get().await?;
        self.convo.update(&client, seq, row).await?;
        drop(client);
        self.text_landed().await;
        Ok(())
    }

    /// A tool call of the running turn that Muse has moved to the background
    /// (it does that by itself to a shell command still running after about
    /// 10 s) is followed from now on beyond its turn: where its chip is, until
    /// its item settles or its host ends.
    #[nolog] // every unsettled tool item event
    fn follow_muse_background(&mut self, id: &str, name: &str, input: &Value) {
        if self.muse_bg.contains_key(id) {
            return;
        }
        let Some(t) = self.turn.as_ref() else { return };
        if !t.muse_tools.get(id).is_some_and(|c| c.background) {
            return;
        }
        let Some(seq) = t.tools.get(id).and_then(|key| t.rows.get(key)).map(|(seq, _)| *seq) else { return };
        tracing::info!(agent = %self.name, item = id, tool = name, "Muse moved a tool call to the background; it is followed past its turn");
        self.muse_bg.insert(id.to_string(), MuseBg { seq, name: name.to_string(), arg: convo::tool_arg(name, input) });
        self.publish();
    }

    /// A call Muse moved to the background settled after its turn ended.
    /// Muse gives the result to the session itself, once (measured on 1.4.6):
    /// into a turn running now, else into the next turn Orgtree admits (or
    /// into the history just before it, when one of the turns Muse starts
    /// to deliver it, each cancelled here, takes it first). Its chip gets
    /// the result in the row it was drawn in, and an idle agent is woken
    /// through its mailbox (`bg_result`), so admission decides when it runs.
    /// The message names the command and how it ended, never the output (no
    /// second copy).
    async fn on_muse_late(&mut self, item: &Value) -> Result<()> {
        let id = item["itemId"].as_str().unwrap_or("").to_string();
        let Some(bg) = self.muse_bg.remove(&id) else { return Ok(()) };
        let (text, failed) = muse_result(item);
        let (_, input) = muse_tool(item);
        let reason = item["failureReason"].as_str().filter(|r| !r.is_empty()).map(str::to_string);
        tracing::info!(agent = %self.name, item = %id, tool = %bg.name, status = ?item["status"], idle = self.idle_for_wake(),
            "a Muse call moved to the background settled after its turn");
        if let Err(e) = self
            .amend_chip(bg.seq, &id, |chip| {
                muse_settle_chip(chip, item, &input, &text, failed);
                if let (true, Some(r)) = (failed, &reason) {
                    chip["error"] = json!(gist(r, 500));
                }
                convo::retain_failed_shell_output(chip, &text, failed, item["truncated"] == true);
            })
            .await
        {
            tracing::warn!(agent = %self.name, item = %id, error = %format!("{e:#}"), "the late result could not be written to its chip");
        }
        self.bg_result(muse_finished_note(&bg, item), false).await;
        self.publish();
        Ok(())
    }

    /// A background result reached the CLI (a Muse item settling, Claude
    /// Code's task notification) and the CLI gives it to the model itself,
    /// once. A turn running now takes it, unless that turn's last model step
    /// had begun: then the CLI starts a turn of its own right after it ends
    /// (`own_turn_cancelled`), and only then is the agent woken for it. With
    /// no turn running the CLI keeps it for the next turn on this process,
    /// which is kept open for it (`bg_unread`), and an idle agent is woken
    /// through its mailbox with `note`, so admission decides when that turn
    /// runs. A turn already waiting for admission or a slot needs no note.
    /// `defer` (Claude Code): the note waits for the turn the CLI starts by
    /// itself 40-110 ms later to be cancelled; Muse's own turns carry ids, so
    /// its note goes at once.
    async fn bg_result(&mut self, note: String, defer: bool) {
        if self.turn.is_some() {
            self.bg_in_turn.push(note);
            return;
        }
        self.bg_unread = true;
        if !self.idle_for_wake() {
            return;
        }
        if defer {
            self.bg_wake.push(note);
            if self.bg_wake_due.is_none() {
                self.bg_wake_due = Some(Instant::now() + BG_GRACE);
            }
        } else {
            self.wake_for(&note).await;
        }
    }

    /// Send the wake notes held back for a turn the CLI starts by itself:
    /// it was cancelled, or none came in time. Only an agent still idle gets
    /// them; a turn on its way takes the results from the CLI anyway.
    async fn send_held_wakes(&mut self) {
        self.bg_wake_due = None;
        let notes = std::mem::take(&mut self.bg_wake);
        if notes.is_empty() || !self.idle_for_wake() {
            return;
        }
        for note in &notes {
            self.wake_for(note).await;
        }
    }

    /// The agent waits for nothing: no turn runs, none waits for admission or
    /// holds a slot, and the seat is not stopping.
    #[nolog]
    fn idle_for_wake(&self) -> bool {
        !self.stopping && self.turn.is_none() && self.waiting_since.is_none() && self.slot.is_none()
    }

    /// Wake the agent through its mailbox with a system message about its
    /// background work (admission decides when its turn runs).
    async fn wake_for(&self, note: &str) {
        if let Err(e) = crate::domain::mail::system_wake(&self.engine, self.org_id, self.id, note).await {
            tracing::warn!(agent = %self.name, error = %format!("{e:#}"), "could not wake the agent about its background work");
        }
    }

    /// The CLI or Muse host started a turn of its own, to hand the model a
    /// background result (Claude Code's task notification, Muse's inbox);
    /// the caller has cancelled it, as Orgtree admits turns. The result stays
    /// in the session for the next turn (measured: Claude Code 2.1.292 keeps
    /// the interrupted turn's notification, Muse 1.4.6 its inbox or the
    /// cancelled turn's history). Warned about at most once a minute, with
    /// the count. Results that settled during the turn that just ended were
    /// evidently not taken by it: the agent is woken for them now when idle,
    /// and the process is kept for the turn that takes them.
    async fn own_turn_cancelled(&mut self, harness: &str, turn: &str) {
        let (n, last) = &mut self.own_cancels;
        *n += 1;
        if last.is_none_or(|at| at.elapsed() >= OWN_TURN_WARN_EVERY) {
            tracing::warn!(agent = %self.name, turn, cancelled = *n,
                "cancelling turns the {harness} started by itself (Orgtree admits turns); count since the last such line");
            *n = 0;
            *last = Some(Instant::now());
        }
        if self.turn.is_some() {
            return;
        }
        self.send_held_wakes().await;
        if self.bg_in_turn.is_empty() || self.bg_grace.is_none_or(|g| Instant::now() > g) {
            return;
        }
        let notes = std::mem::take(&mut self.bg_in_turn);
        self.bg_grace = None;
        self.bg_unread = true;
        let idle = self.idle_for_wake();
        tracing::info!(agent = %self.name, results = notes.len(), idle,
            "background results that settled during the last turn were not taken by it");
        if idle {
            for note in &notes {
                self.wake_for(note).await;
            }
        }
    }

    /// Background work keeps the process open instead of closing it (user
    /// 2026-10-14, gap 11): with warming off at its turn's end, and when
    /// warming is switched off or the idle cap asks it to close. It is not
    /// parked, so the idle cap neither counts nor evicts it, and it closes
    /// once the work is over (`release_held`).
    fn hold(&mut self) {
        self.unpark();
        self.keep_until = None;
        if !self.held {
            self.held = true;
            tracing::info!(agent = %self.name, running = self.bg_running(), unread = self.bg_unread, settled_in_turn = self.bg_in_turn.len(),
                "the process stays open for its background work");
        }
        self.publish();
    }

    /// A process kept open for its background work closes once that work is
    /// over, as it would have at its turn's end: nothing runs in the
    /// background, the CLI owes no turn a result, and no result that settled
    /// during the last turn is still unaccounted for.
    async fn release_held(&mut self) {
        if !self.held || self.turn.is_some() || self.bg_pending() {
            return;
        }
        tracing::info!(agent = %self.name, "its background work is over; the process kept open for it closes");
        self.close_proc().await;
        self.update_forecast().await;
        self.publish();
    }

    /// Background tasks and commands running now: Claude Code's (its live set)
    /// and the calls Muse moved to the background.
    #[nolog]
    fn bg_running(&self) -> usize {
        self.tasks.counts().1 + self.muse_bg.len()
    }

    /// Background work the process still holds: something running, a result
    /// the CLI owes the next turn, or results that settled during the last
    /// turn while it is not yet clear that turn took them.
    #[nolog]
    fn bg_pending(&self) -> bool {
        self.bg_running() > 0 || self.bg_unread || !self.bg_in_turn.is_empty()
    }

    /// Nothing is held for background work or owed by the CLI any more: the
    /// process is gone, or a turn starts on it (the CLI gives that turn what
    /// it holds). Commands still running stay followed.
    #[nolog]
    fn bg_reset(&mut self) {
        self.held = false;
        self.bg_unread = false;
        self.bg_wake.clear();
        self.bg_wake_due = None;
        self.bg_in_turn.clear();
        self.bg_grace = None;
    }

    /// Change one tool chip of a transcript row and save the row: the running
    /// turn's own copy when the row is that turn's, else the stored row (an
    /// earlier turn's). Open desks get the row at once.
    async fn amend_chip(&mut self, seq: i64, id: &str, change: impl FnOnce(&mut Value)) -> Result<()> {
        let client = self.engine.db.get().await?;
        let held = self.turn.as_ref().and_then(|t| t.rows.values().find(|(s, _)| *s == seq)).map(|(_, row)| row.clone());
        let mut row = match &held {
            Some(row) => row.clone(),
            None => match client.query_opt("SELECT body FROM ot.convo WHERE agent_id = $1 AND seq = $2", &[&self.id, &seq]).await? {
                Some(r) => r.get(0),
                None => return Ok(()),
            },
        };
        let Some(chip) = row["tools"].as_array_mut().and_then(|chips| chips.iter_mut().find(|c| c["id"].as_str() == Some(id))) else {
            return Ok(());
        };
        change(chip);
        if held.is_some() {
            if let Some((_, r)) = self.turn.as_mut().and_then(|t| t.rows.values_mut().find(|(s, _)| *s == seq)) {
                *r = row.clone();
            }
        }
        self.convo.update(&client, seq, row).await?;
        drop(client);
        self.stream("tool", json!({}));
        Ok(())
    }

    /// The Muse host ended while calls it had moved to the background still
    /// ran. They ended with it: Muse ends a host's commands with the host,
    /// and a resumed session says nothing of them (measured on 1.4.6), so
    /// each chip says so and the agent is told once, with a waking message,
    /// unless the seat itself is going away (retired or deleted).
    async fn muse_lost(&mut self, reason: &str) {
        if self.muse_bg.is_empty() {
            return;
        }
        let mut lost: Vec<(String, MuseBg)> = self.muse_bg.drain().collect();
        lost.sort_by(|a, b| a.1.seq.cmp(&b.1.seq).then_with(|| a.0.cmp(&b.0)));
        tracing::warn!(agent = %self.name, calls = lost.len(), reason, "Muse calls moved to the background ended with their host");
        let why = format!("ended with its Muse host ({reason}) before it finished");
        for (id, bg) in &lost {
            let why = why.clone();
            if let Err(e) = self
                .amend_chip(bg.seq, id, move |chip| {
                    chip["error"] = json!(why);
                    chip["ended_at"] = json!(now_iso());
                })
                .await
            {
                tracing::warn!(agent = %self.name, item = %id, error = %format!("{e:#}"), "the lost background call's chip could not be written");
            }
        }
        // a seat stopping while the engine runs on is being retired or deleted
        if !self.stopping || self.engine.is_stopping() {
            let note = muse_lost_note(&lost, reason);
            if let Err(e) = crate::domain::mail::system_wake(&self.engine, self.org_id, self.id, &note).await {
                tracing::warn!(agent = %self.name, error = %format!("{e:#}"), "could not tell the agent its background commands ended with the host");
            }
        }
        self.publish();
    }

    /// Claude Code started a task (`task_started`): when it runs in the
    /// background and its call's chip is in the running turn, it is followed
    /// from now on, past its turn, until the CLI reports its end or ends.
    /// Foreground calls get a task id too (measured on 2.1.292) and are not.
    #[nolog] // every task start
    fn follow_claude_background(&mut self, v: &Value) {
        let (task, tool) = (v["task_id"].as_str().unwrap_or(""), v["tool_use_id"].as_str().unwrap_or(""));
        if task.is_empty() || tool.is_empty() || self.claude_bg.contains_key(task) {
            return;
        }
        let background = v["is_backgrounded"] == true || v["is_background"] == true
            || self.tasks.is_background(task) || self.tasks.asked_background(tool);
        if !background {
            return;
        }
        let Some(t) = self.turn.as_ref() else { return };
        let Some((seq, row)) = t.tools.get(tool).and_then(|mid| t.rows.get(mid)) else { return };
        let Some(chip) = row["tools"].as_array().and_then(|c| c.iter().find(|c| c["id"].as_str() == Some(tool))) else { return };
        let bg = ClaudeBg {
            seq: *seq,
            tool: tool.to_string(),
            name: chip["name"].as_str().unwrap_or("tool").to_string(),
            arg: chip["arg"].as_str().unwrap_or("").to_string(),
            shell: v["task_type"].as_str() == Some("local_bash"),
        };
        tracing::info!(agent = %self.name, task, tool = %bg.name, "a Claude Code task runs in the background; it is followed past its turn");
        self.claude_bg.insert(task.to_string(), bg);
    }

    /// A background task of the CLI ended (`task_notification`; measured on
    /// 2.1.292: `status` completed, failed, stopped or killed, a `summary`
    /// with the exit code, the `.output` file). The CLI hands the model only
    /// that notification, never the output, once: into a turn running now,
    /// else into a turn it starts by itself (cancelled here; the notification
    /// stays in the session for the next turn). A followed task's chip gets
    /// what the command printed, read from that file, or else the summary;
    /// the agent is woken for it as for Muse (`bg_result`), unless the
    /// stopped-task card (`reported`) already woke it.
    async fn on_claude_late(&mut self, v: &Value, reported: Option<&str>) {
        let task = v["task_id"].as_str().unwrap_or("").to_string();
        let status = v["status"].as_str().unwrap_or("").to_string();
        if task.is_empty() || status.is_empty() || status == "running" || !self.tasks.is_background(&task) {
            return;
        }
        let bg = self.claude_bg.remove(&task);
        let summary = v["summary"].as_str().unwrap_or("").to_string();
        tracing::info!(agent = %self.name, task = %task, status = %status, followed = bg.is_some(), in_turn = self.turn.is_some(),
            "a Claude Code background task ended");
        if let Some(bg) = &bg {
            let file = v["output_file"].as_str().unwrap_or("").to_string();
            let output = if bg.shell && !file.is_empty() {
                let id = task.clone();
                tokio::task::spawn_blocking(move || tasks::command_output(&file, &id)).await.ok().flatten()
            } else {
                None
            };
            let (text, more) = output.unwrap_or_else(|| (summary.clone(), false));
            let (st, sum) = (status.clone(), summary.clone());
            if let Err(e) = self.amend_chip(bg.seq, &bg.tool, move |chip| claude_settle_chip(chip, &text, more, &st, &sum)).await {
                tracing::warn!(agent = %self.name, task = %task, error = %format!("{e:#}"), "the background task's result could not be written to its chip");
            }
        }
        if reported != Some(task.as_str()) {
            self.bg_result(claude_finished_note(bg.as_ref(), v), true).await;
        }
        self.publish();
    }

    /// The CLI ended while background tasks whose chips are followed still
    /// ran: each chip says so. The agent's message about them is the orphan
    /// card (P33, `orphans`).
    async fn claude_lost(&mut self, reason: &str) {
        if self.claude_bg.is_empty() {
            return;
        }
        let mut lost: Vec<(String, ClaudeBg)> = self.claude_bg.drain().collect();
        lost.sort_by(|a, b| a.1.seq.cmp(&b.1.seq).then_with(|| a.0.cmp(&b.0)));
        tracing::warn!(agent = %self.name, tasks = lost.len(), reason, "Claude Code background tasks ended with their CLI");
        let why = format!("ended with its CLI ({reason}) before it finished");
        for (task, bg) in &lost {
            let why = why.clone();
            if let Err(e) = self
                .amend_chip(bg.seq, &bg.tool, move |chip| {
                    chip["error"] = json!(why);
                    chip["ended_at"] = json!(now_iso());
                })
                .await
            {
                tracing::warn!(agent = %self.name, task = %task, error = %format!("{e:#}"), "the lost background task's chip could not be written");
            }
        }
        self.publish();
    }

    /// One Antigravity stream-json event.
    #[nolog]
    async fn on_agy(&mut self, v: Value) -> Result<()> {
        if v.pointer("/result/error").and_then(Value::as_str) == Some("Antigravity sign-in required; background authentication stopped") {
            self.kill_proc().await;
        }
        if let Some(t) = self.turn.as_mut() {
            t.last_event = Instant::now();
        }
        // a handoff the steer hook emitted is delivered; more mail may wait
        if self.turn.as_ref().map(|t| t.agy_steer.is_some()).unwrap_or(false) && self.commit_agy_steer().await? {
            self.steer_agy().await?;
        }
        match v["event"].as_str() {
            Some("init") => {
                let cid = v["conversation_id"].as_str().unwrap_or("").to_string();
                let served = v.pointer("/init/model").and_then(Value::as_str).unwrap_or("").to_string();
                self.init = json!({ "model": served, "cwd": v.pointer("/init/cwd"),
                                    "tools": v.pointer("/init/tools").and_then(Value::as_array).map(|a| a.len()).unwrap_or(0) });
                let pinned = match &self.proc {
                    Some(Proc::Agy(p)) => p.model.clone(),
                    _ => String::new(),
                };
                if !served.is_empty() && !pinned.is_empty() && served != pinned {
                    // the model pin is asserted, not assumed
                    self.kill_proc().await;
                    self.end_turn(Some(format!("model pin refused: the session is serving {served}, not {pinned}")), json!({ "agy": true }))
                        .await?;
                    return Ok(());
                }
                if !cid.is_empty() {
                    // asked to go on with one conversation and answered with another: the CLI could not resume it
                    // and is on a new one. The agent is told with the handoff note, as on every other harness.
                    let asked = match self.proc.as_ref() { Some(Proc::Agy(p)) => p.conversation.clone(), _ => None };
                    if asked.as_deref().is_some_and(|asked| asked != cid) {
                        self.flag_handoff("its previous Antigravity conversation could not be resumed").await;
                    }
                    if let Some(Proc::Agy(p)) = self.proc.as_mut() { p.conversation = Some(cid.clone()); }
                    let client = self.engine.db.get().await?;
                    let generation: i32 = client.query_one("SELECT generation FROM ot.agents WHERE id = $1", &[&self.id]).await?.get(0);
                    let changed = client
                        .execute(
                            "UPDATE ot.agents SET session_id = $2, provider = $3 WHERE id = $1 AND session_id IS DISTINCT FROM $2",
                            &[&self.id, &cid, &catalog::GOOGLE],
                        )
                        .await?;
                    if changed > 0 {
                        client
                            .execute(
                                "INSERT INTO ot.agent_sessions (agent_id, generation, provider, session_id) VALUES ($1, $2, $3, $4)",
                                &[&self.id, &generation, &catalog::GOOGLE, &cid],
                            )
                            .await?;
                    }
                    drop(client);
                    if let Some(lease) = &self.proc_skills {
                        crate::providers::skills::retention::remember(&self.engine, self.id, lease, Some(&cid)).await;
                    }
                }
                self.publish();
            }
            Some("step_update") => self.on_agy_step(&v["step_update"]).await?,
            Some("result") => {
                let r = &v["result"];
                let interrupted = self.turn.as_ref().map(|t| t.interrupted).unwrap_or(false);
                let error = match r["status"].as_str().unwrap_or("SUCCESS") {
                    "SUCCESS" => None,
                    "CANCELED" | "CANCELLED" if interrupted => None,
                    other => Some(
                        r["error"]
                            .as_str()
                            .map(|e| gist(e, 600))
                            .or_else(|| r.pointer("/error/message").and_then(Value::as_str).map(|e| gist(e, 600)))
                            .unwrap_or_else(|| format!("the Antigravity turn ended {}", other.to_lowercase())),
                    ),
                };
                // a response that arrived only in the result still becomes a row
                let text = r["response"].as_str().unwrap_or("").to_string();
                // an API error the CLI left as the last answer is no clean finish
                let error = error.or_else(|| {
                    agyrt::agy_api_error_in_text(&text).map(|e| format!("Antigravity API error ended the turn: {e}"))
                });
                let wrote = self.turn.as_ref().map(|t| t.agy_response_seen || t.rows.keys().any(|k| k.starts_with("agy-resp-"))).unwrap_or(true);
                if !wrote && !text.trim().is_empty() {
                    let row = json!({ "role": "assistant", "text": text, "tools": [], "ts": now_iso(), "assistant_id": "agy-result" });
                    let client = self.engine.db.get().await?;
                    self.convo.append(&client, row).await?;
                    drop(client);
                    if let Some(t)=self.turn.as_mut() {
                        t.draft.clear();
                        t.draft_order=None;
                        if error.is_none() {
                            t.agy_final_text_after_tools = t.agy_open_responses.is_empty() && t.agy_text.is_empty();
                        }
                    }
                    self.text_landed().await;
                }
                self.end_turn(error, json!({ "agy": true })).await?;
            }
            _ => {}
        }
        Ok(())
    }

    /// An Antigravity step: response text, a tool call, or the user's input echoed.
    #[nolog]
    async fn on_agy_step(&mut self, step: &Value) -> Result<()> {
        if step["step_type"]=="agent_response" && (step["state"]=="DONE" || self.turn.is_none())
            && step["conversation_id"].as_str().is_some_and(|s|!s.is_empty()) && step["step_index"].as_i64().is_some_and(|n|n>=0) {
            let native=format!("{}:{}",step["conversation_id"].as_str().unwrap_or(""),step["step_index"].as_i64().unwrap_or(-1));
            let key=super::incomplete_response::key("agy",&native);
            let client=self.engine.db.get().await?;
            if let Some((seq,mut row))=self.convo.incomplete(&client,&key).await? {
                let done=step["state"]=="DONE";
                if let Some(text)=step["text"].as_str().filter(|_|done) {
                    if !super::incomplete_response::complete(&mut row,text) {return Ok(())}
                } else {super::incomplete_response::agy_delta(&mut row,step["text_delta"].as_str().unwrap_or(""),done);}
                self.convo.update(&client,seq,row).await.map_err(|_|anyhow!("unfinished AGY response save failed"))?;
                drop(client);self.stream("transcript",json!({}));return Ok(())
            }
        }
        if self.turn.is_none() {
            return Ok(());
        }
        let kind = step["step_type"].as_str().unwrap_or("");
        let state = step["state"].as_str().unwrap_or("");
        let idx = step["step_index"].as_i64().unwrap_or(-1);
        if let Some(t) = self.turn.as_mut() {
            t.activity = true;
        }
        match kind {
            "agent_response" => {
                if state != "DONE" {
                    if let Some(t) = self.turn.as_mut() {
                        t.agy_on_response_started(idx);
                    }
                }
                if let Some(d) = step["text_delta"].as_str().filter(|d| !d.is_empty()) {
                    if let Some(t) = self.turn.as_mut() {
                        t.draft_key=step["conversation_id"].as_str().filter(|s|!s.is_empty() && idx>=0).map(|session|super::incomplete_response::key("agy",&format!("{session}:{idx}")));
                        if t.draft.len() < 64_000 {
                            t.draft.push_str(d);
                        }
                        t.agy_text.entry(idx).or_default().push_str(d);
                    }
                    self.stream("delta", json!({ "text": d }));
                    self.set_activity("writing", None);
                }
                if state != "DONE" {
                    return Ok(());
                }
                // Persist thinking before the visible response, including the
                // common thinking-only response steps. No PG client is held
                // during the bounded read on a blocking worker.
                let completed = match self.proc.as_ref() {
                    Some(Proc::Agy(p)) => p.conversation.as_deref()
                        .and_then(|bound| crate::runtime::agy_thinking::completed(step,bound))
                        .map(|(session,index)|(session.to_string(),index,p.history_home.clone())),
                    _ => None,
                };
                if let Some((session,index,home)) = &completed {
                    let thinking = match crate::runtime::agy_thinking::stream_thinking(step) {
                        Some(native) => native,
                        None => {
                            let read = if let Some(home)=home.clone() {
                                let (session,index)=(session.clone(),*index);
                                tokio::task::spawn_blocking(move || crate::runtime::agy_thinking::read_history(&home,&session,index))
                                    .await.unwrap_or(Err(crate::runtime::agy_thinking::Skip::Unavailable))
                            } else { Err(crate::runtime::agy_thinking::Skip::Unavailable) };
                            match read {
                                Ok(text) => text,
                                Err(reason) => {
                                    if let Some(Proc::Agy(p))=self.proc.as_mut() {
                                        if !p.thinking_warned {
                                            p.thinking_warned=true;
                                            tracing::info!(agent=self.id,?reason,"AGY thinking history unavailable; continuing without history thinking");
                                        }
                                    }
                                    None
                                }
                            }
                        }
                    };
                    let response=self.turn.as_ref().and_then(|t|t.agy_text.get(index)).map(String::as_str).unwrap_or("");
                    let rows=crate::runtime::agy_thinking::rows(session,*index,thinking.as_deref(),response,&now_iso());
                    let mut client=self.engine.db.get().await?;
                    let (saved,response_seen)=Box::pin(self.convo.append_agy_step(&mut client,session,*index,rows)).await?;
                    drop(client);
                    if let Some(t)=self.turn.as_mut() { t.agy_response_seen|=response_seen; }
                    let Some(saved)=saved else {
                        if let Some(t)=self.turn.as_mut() {
                            t.agy_open_responses.remove(index);
                            t.agy_text.remove(index);
                            t.draft.clear();
                            t.draft_order=None;
                        }
                        return Ok(());
                    };
                    if let Some(t)=self.turn.as_mut() {
                        for (seq,row) in saved {
                            let key=row["assistant_id"].as_str().unwrap_or("").to_string();
                            t.rows.insert(key.clone(),(seq,row)); t.codex_row=Some(key);
                        }
                    }
                    self.stream("thought",json!({}));
                }
                let u = &step["usage"];
                let n = |k: &str| u[k].as_i64().unwrap_or(0);
                let (inp, cached, out) = (n("input_tokens"), n("cache_read_tokens"), n("output_tokens") + n("thinking_tokens"));
                let model = match &self.proc {
                    Some(Proc::Agy(p)) => p.model.clone(),
                    _ => String::new(),
                };
                let text = {
                    let Some(t) = self.turn.as_mut() else { return Ok(()) };
                    let acc = &mut t.usage;
                    if !acc.is_object() {
                        *acc = json!({ "input": 0, "cached": 0, "output": 0, "cost": 0.0 });
                    }
                    if u.is_object() {
                        acc["input"] = json!(acc["input"].as_i64().unwrap_or(0) + inp);
                        acc["cached"] = json!(acc["cached"].as_i64().unwrap_or(0) + cached);
                        acc["output"] = json!(acc["output"].as_i64().unwrap_or(0) + out);
                        if !self.engine.catalog.antigravity_claude(&t.serving_tier) {
                            acc["cost"] = json!(acc["cost"].as_f64().unwrap_or(0.0) + agyrt::request_cost_with(&self.engine.catalog, &model, inp, cached, out));
                        }
                        if let Some(input)=u["input_tokens"].as_i64().filter(|n|*n>=0) {
                            let cache=u.get("cache_read_tokens").map(Value::as_i64).unwrap_or(Some(0)).filter(|n|*n>=0);
                            if let Some(prompt)=cache.and_then(|cache|input.checked_add(cache)) {acc["last_prompt"]=json!(prompt);}
                        }
                    }
                    t.draft.clear();
                    t.draft_order = None;
                    t.agy_text.remove(&idx).unwrap_or_default()
                };
                if u["thinking_tokens"].as_u64()==Some(0) {
                    if let Some(output)=u["output_tokens"].as_u64() {token_counts::calibrate(Harness::Agy,text.clone(),output).await;}
                }
                if completed.is_some() {
                    let nonempty = !text.trim().is_empty();
                    if let Some(t) = self.turn.as_mut() { t.agy_on_response_done(idx, nonempty); }
                    if nonempty {
                        self.text_landed().await;
                    }
                    return Ok(());
                }
                if text.trim().is_empty() {
                    if let Some(t) = self.turn.as_mut() { t.agy_on_response_done(idx, false); }
                    return Ok(());
                }
                let key = format!("agy-resp-{idx}");
                let row = json!({ "role": "assistant", "text": text, "tools": [], "ts": now_iso(), "assistant_id": key });
                let client = self.engine.db.get().await?;
                let seq = self.convo.append(&client, row.clone()).await?;
                drop(client);
                if let Some(t) = self.turn.as_mut() {
                    t.rows.insert(key.clone(), (seq, row));
                    t.codex_row = Some(key);
                    t.agy_on_response_done(idx, true);
                }
                self.text_landed().await;
            }
            "tool" => {
                let id = format!("agy-step-{idx}");
                let info = &step["tool_info"];
                let raw_params = info.get("parameters").cloned().unwrap_or_else(|| json!({}));
                let prev_name: Option<String> = self.turn.as_ref().and_then(|t| {
                    t.agy_active_tools
                        .iter()
                        .find(|a| a.id == id)
                        .map(|a| a.name.clone())
                        .or_else(|| {
                            let key = t.tools.get(&id)?;
                            let (_, row) = t.rows.get(key)?;
                            row["tools"]
                                .as_array()?
                                .iter()
                                .find(|c| c["id"].as_str() == Some(id.as_str()))
                                .and_then(|c| c["name"].as_str())
                                .map(str::to_string)
                        })
                });
                let (name, input) = agyrt::resolve_agy_tool_call(step["tool_name"].as_str(), &raw_params, prev_name.as_deref());
                if let Some(t) = self.turn.as_mut() {
                    t.agy_on_tool_step(&name);
                }
                let raw_name_for_mail = step["tool_name"].as_str().unwrap_or(&name);
                let retained_read=state=="DONE" && token_counts::is_file_read(&name);
                // A completed tool whose stream carried no output text is counted from its exact
                // native step (any tool, not one row kind); a file read always is, never a summary.
                let native_fallback=state=="DONE" && !retained_read && token_counts::agy_output(info).is_none();
                let native_read=if retained_read || native_fallback {
                    let bound=self.proc.as_ref().and_then(|p|match p {
                        Proc::Agy(p)=>p.conversation.as_deref().filter(|s|step["conversation_id"].as_str()==Some(*s) && idx>=0)
                            .zip(p.history_home.as_ref()).map(|(s,h)|(s.to_string(),h.clone())),
                        _=>None,
                    });
                    if let Some((session,home))=bound {
                        tokio::task::spawn_blocking(move ||if retained_read {super::agy_thinking::read_tool_output(&home,&session,idx)}
                            else {super::agy_thinking::tool_output(&home,&session,idx)})
                            .await.ok().and_then(Result::ok).flatten()
                    } else {None}
                } else {None};
                let client = self.engine.db.get().await?;
                let tool_done = matches!(state, "DONE" | "ERROR" | "CANCELLED" | "CANCELED");
                let tool_failed = matches!(state, "ERROR" | "CANCELLED" | "CANCELED");
                let known = self.turn.as_ref().map(|t| t.tools.contains_key(&id)).unwrap_or(false);
                if !known {
                    crate::runtime::watchdogs::activity(&self.engine, self.id, &format!("tool_call {name}"));
                    let Some(key) = self.codex_row(&client, &id).await? else { return Ok(()) };
                    let update = {
                        let Some(t) = self.turn.as_mut() else { return Ok(()) };
                        let Some((seq, row)) = t.rows.get_mut(&key) else { return Ok(()) };
                        let started_at = Utc::now();
                        if let Some(tools) = row["tools"].as_array_mut() {
                            tools.push(json!({ "id": id, "name": name, "arg": convo::tool_arg(&name, &input), "input": input, "started_at": iso(started_at), "refs": convo::tool_refs(&name, &input, None) }));
                        }
                        t.tools.insert(id.clone(), key.clone());
                        if !tool_done {
                            t.agy_active_tools.push(AgyActiveTool {
                                id: id.clone(),
                                name: agyrt::display_tool_name(&name).to_string(),
                                started: Instant::now(),
                                started_at,
                            });
                        }
                        (*seq, row.clone())
                    };
                    self.convo.update(&client, update.0, update.1).await?;
                    self.set_activity("tool", Some(name.clone()));
                    self.stream("tool", json!({ "id": id }));
                }
                if known && !tool_done {
                    let renamed_chip = {
                        if let Some(t) = self.turn.as_mut() {
                            if let Some(active) = t.agy_active_tools.iter_mut().find(|a| a.id == id) {
                                active.name = agyrt::display_tool_name(&name).to_string();
                            }
                            if name != agyrt::UNNAMED_TOOL {
                                t.tools.get(&id).cloned().and_then(|key| {
                                    let (seq, row) = t.rows.get_mut(&key)?;
                                    let chip = row["tools"].as_array_mut()?.iter_mut().find(|c| c["id"].as_str() == Some(id.as_str()))?;
                                    if chip["name"].as_str() == Some(agyrt::UNNAMED_TOOL) {
                                        chip["name"] = json!(name);
                                        Some((*seq, row.clone()))
                                    } else {
                                        None
                                    }
                                })
                            } else {
                                None
                            }
                        } else {
                            None
                        }
                    };
                    if let Some((seq, row)) = renamed_chip {
                        self.convo.update(&client, seq, row).await?;
                        self.stream("tool", json!({ "id": id }));
                    }
                    self.update_active_input(&client, &id, &name, &input).await?;
                }
                if tool_done {
                    if let Some(t) = self.turn.as_mut() {
                        t.agy_active_tools.retain(|a| a.id != id);
                    }
                    let err = info.pointer("/error/message").and_then(Value::as_str).map(str::to_string);
                    let result = ["result", "output", "response"]
                        .iter()
                        .find_map(|k| info.get(*k).filter(|v| !v.is_null()))
                        .map(|v| v.as_str().map(str::to_string).unwrap_or_else(|| v.to_string()))
                        .or_else(|| err.clone())
                        .unwrap_or_else(|| state.to_lowercase());
                    let raw_output=if retained_read {native_read} else {token_counts::agy_output(info).or(native_read)};
                    let output_tokens=self.output_estimate(&id,raw_output.as_deref()).await;
                    let update = {
                        let Some(t) = self.turn.as_mut() else { return Ok(()) };
                        if let Some(e) = &err {
                            if e.starts_with(agyrt::HOOK_DENIED) {
                                t.denials.push(json!({ "tool": name, "arg": convo::tool_arg(&name, &input) }));
                            }
                        }
                        let Some(key) = t.tools.get(&id).cloned() else { return Ok(()) };
                        let base_tool = name.rsplit("__").next().unwrap_or(&name);
                        if state=="DONE" { super::manual_mail::bind_fallback(&t.cards,&mut t.manual_reads,&[&id],raw_name_for_mail,&raw_params,&result); }
                        let card = convo::take_matching_tool_card(&mut t.cards, &[&id], base_tool, &input, &result, state == "DONE");
                        let Some((seq, row)) = t.rows.get_mut(&key) else { return Ok(()) };
                        let (clipped, truncated) = convo::clip(&result, 4000);
                        if let Some(chips) = row["tools"].as_array_mut() {
                            for chip in chips.iter_mut().filter(|c| c["id"].as_str() == Some(id.as_str())) {
                                if info.get("parameters").is_some_and(|p| !p.is_null() && !p.as_object().is_some_and(|o| o.is_empty())) {
                                    chip["name"] = json!(name);
                                    chip["arg"] = json!(convo::tool_arg(&name, &input));
                                    chip["input"] = input.clone();
                                } else if chip["name"].as_str() == Some(agyrt::UNNAMED_TOOL) && name != agyrt::UNNAMED_TOOL {
                                    chip["name"] = json!(name);
                                }
                                chip["result"] = json!(clipped);
                                token_counts::apply(chip,output_tokens.as_ref());
                                chip["result_lines"] = json!(result.lines().count());
                                chip["ended_at"] = json!(now_iso());
                                let refs = convo::tool_refs(chip["name"].as_str().unwrap_or(""), &chip["input"], Some(&result));
                                chip["refs"] = refs;
                                if truncated {
                                    chip["truncated"] = json!(true);
                                }
                                if tool_failed {
                                    chip["error"] = json!(gist(&result, 500));
                                }
                                convo::retain_failed_shell_output(chip, &result, tool_failed, false);
                                if let Some(extra) = card.as_ref() {
                                    convo::apply_tool_card(chip, extra);
                                }
                            }
                        }
                        (*seq, row.clone())
                    };
                    self.convo.update(&client, update.0, update.1).await?;
                    self.settle_manual_mail(&[&id]).await?;
                    self.set_activity("thinking", None);
                    self.stream("tool", json!({}));
                }
                drop(client);
            }
            _ => {}
        }
        Ok(())
    }

    /// The row Codex tool chips attach to (a fresh one when there is none).
    #[nolog]
    async fn update_active_input(&mut self, client: &tokio_postgres::Client, id: &str, name: &str, input: &Value) -> Result<()> {
        if input.is_null() || input.as_object().is_some_and(|o| o.is_empty()) { return Ok(()); }
        let (unwrapped_name, unwrapped_input) = convo::unwrap_tool_call(name, input);
        let (name, input) = (unwrapped_name.as_str(), &unwrapped_input);
        let update = {
            let Some(t) = self.turn.as_mut() else { return Ok(()) };
            let Some(key) = t.tools.get(id) else { return Ok(()) };
            let Some((seq, row)) = t.rows.get_mut(key) else { return Ok(()) };
            let Some(chip) = row["tools"].as_array_mut().and_then(|a| a.iter_mut().find(|c| c["id"] == id)) else { return Ok(()) };
            // a call shown as the checklist chip keeps that name (`muse_todo_chip`)
            let checklist = chip["native_tool"] == name;
            if chip["input"] == *input && (chip["name"] == name || checklist) { return Ok(()); }
            if !checklist {
                chip["name"] = json!(name);
                chip["arg"] = json!(convo::tool_arg(name, input));
            }
            chip["input"] = input.clone();
            chip["refs"] = convo::tool_refs(name, input, None);
            (*seq, row.clone())
        };
        self.convo.update(client, update.0, update.1).await?;
        self.stream("tool", json!({ "id": id }));
        Ok(())
    }

    async fn codex_row(&mut self, client: &tokio_postgres::Client, key_hint: &str) -> Result<Option<String>> {
        let existing = self.turn.as_ref().and_then(|t| t.codex_row.clone()).filter(|k| {
            // A following tool must not be inserted above an earlier reply by
            // Msg's thought/tool/text layout. Start its own transcript row.
            self.turn.as_ref().and_then(|t| t.rows.get(k))
                .is_some_and(|(_, row)| row["text"].as_str().unwrap_or("").is_empty())
        });
        if existing.is_some() {
            return Ok(existing);
        }
        if self.turn.is_none() {
            return Ok(None);
        }
        let key = format!("row-{key_hint}");
        let row = json!({ "role": "assistant", "text": "", "tools": [], "ts": now_iso(), "assistant_id": key });
        let seq = self.convo.append(client, row.clone()).await?;
        if let Some(t) = self.turn.as_mut() {
            t.rows.insert(key.clone(), (seq, row));
            t.codex_row = Some(key.clone());
        }
        Ok(Some(key))
    }

    /// A Codex item started or completed: text rows, thoughts and tool chips.
    #[nolog]
    async fn on_codex_item(&mut self, params: &Value, completed: bool) -> Result<()> {
        let item=&params["item"];
        if item["type"]=="collabAgentToolCall"
            && self.turn.as_ref().and_then(|t|t.codex_turn.as_deref())==params["turnId"].as_str()
            && matches!(&self.proc,Some(Proc::Codex(p)) if params["threadId"].as_str()==Some(p.session_id.as_str())) {
            self.live_helpers.codex(item,&now_iso());self.publish();
        }
        if completed && matches!(item["type"].as_str(),Some("agentMessage"|"plan"))
            && self.complete_retained("codex",item["id"].as_str().unwrap_or(""),&[item["text"].as_str().unwrap_or("").to_string()]).await?.is_some() { return Ok(()); }
        if self.turn.is_none() {
            return Ok(());
        }
        let typ = item["type"].as_str().unwrap_or("");
        let id = item["id"].as_str().unwrap_or("").to_string();
        // Observe the boundary before runner diagnostics or database awaits.
        let think_secs=if typ=="reasoning" {
            match (self.turn.as_mut(),self.proc.as_ref()) {
                (Some(t),Some(Proc::Codex(p)))=>t.codex_turn.as_deref().and_then(|turn|t.codex_thinking.observe(params,completed,&p.session_id,turn,Instant::now())),
                _=>None,
            }
        } else {None};
        if let Some(t) = self.turn.as_mut() {
            t.activity = true;
        }
        if let Err(e) = self.hint_codex_runner(item, completed).await {
            tracing::warn!(agent = %self.name, error = %format!("{e:#}"), "Codex runner diagnostic could not be persisted");
        }
        if let Some(t)=self.turn.as_mut() {
            if typ=="reasoning" {t.token_metrics.receipt.thought(&id,completed);}
            if completed && matches!(typ,"agentMessage"|"plan") {t.token_metrics.receipt.text_of(&id,item["text"].as_str().unwrap_or(""));}
        }
        match typ {
            "userMessage" | "hookPrompt" | "contextCompaction" | "enteredReviewMode" | "exitedReviewMode" | "functionCallOutput" => {}
            "agentMessage" | "plan" => {
                if !completed {
                    if let Some(t) = self.turn.as_mut() {
                        t.draft.clear();
                        t.draft_key=(!id.is_empty()).then(||super::incomplete_response::key("codex",&id));
                        t.draft_order = None;
                    }
                    self.set_activity("writing", None);
                    return Ok(());
                }
                let text = item["text"].as_str().unwrap_or("").to_string();
                if text.trim().is_empty() {
                    return Ok(());
                }
                let row = json!({ "role": "assistant", "text": text, "tools": [], "ts": now_iso(), "assistant_id": id });
                let client = self.engine.db.get().await?;
                let seq = self.convo.append(&client, row.clone()).await?;
                drop(client);
                if let Some(t) = self.turn.as_mut() {
                    t.rows.insert(id.clone(), (seq, row));
                    t.codex_row = Some(id);
                    t.draft.clear();
                    t.draft_order = None;
                }
                self.text_landed().await;
            }
            "reasoning" => {
                if !completed {
                    if let Some(t) = self.turn.as_mut() {
                        t.thinking.clear();
                        t.thinking_order = None;
                    }
                    self.stream("thinking_start", json!({}));
                    self.set_activity("thinking", None);
                    return Ok(());
                }
                let previous=self.turn.as_ref().and_then(|t|t.rows.get(&id).cloned());
                let row=super::codex_thinking::timed_row(item,previous.as_ref().map(|(_,r)|r.clone()),&now_iso(),think_secs);
                let client = self.engine.db.get().await?;
                let seq=if let Some((seq,_))=previous {
                    self.convo.update(&client,seq,row.clone()).await?;seq
                } else {self.convo.append(&client,row.clone()).await?};
                drop(client);
                if let Some(t) = self.turn.as_mut() {
                    t.rows.insert(id.clone(), (seq, row));
                    t.codex_row = Some(id);
                    t.thinking.clear();
                    t.thinking_order = None;
                }
                self.stream("thought", json!({}));
            }
            _ => {
                let Some((name, input)) = codex_tool(item) else { return Ok(()) };
                if !completed {if let Some(t)=self.turn.as_mut() {t.token_metrics.receipt.calls=true;}}
                // Dynamic and MCP events already contain the full arguments.
                // Only normalized built-ins need the native call as a fallback.
                let input_source = if matches!(item["type"].as_str(), Some("dynamicToolCall" | "mcpToolCall")) {
                    None
                } else {
                    self.proc.as_ref().and_then(|p| match p {
                        Proc::Codex(p) => Some(p.input_source(&id)),
                        _ => None,
                    })
                };
                let client = self.engine.db.get().await?;
                if !completed {
                    crate::runtime::watchdogs::activity(&self.engine, self.id, &format!("tool_call {name}"));
                    let Some(key) = self.codex_row(&client, &id).await? else { return Ok(()) };
                    let update = {
                        let Some(t) = self.turn.as_mut() else { return Ok(()) };
                        let Some((seq, row)) = t.rows.get_mut(&key) else { return Ok(()) };
                        let chip = json!({ "id": id, "name": name, "arg": convo::tool_arg(&name, &input),
                            "input": input, "input_source": input_source, "started_at": now_iso(),
                            "refs": convo::tool_refs(&name, &input, None) });
                        if let Some(tools) = row["tools"].as_array_mut() {
                            tools.push(chip);
                        }
                        t.tools.insert(id.clone(), key.clone());
                        (*seq, row.clone())
                    };
                    self.convo.update(&client, update.0, update.1).await?;
                    drop(client);
                    self.set_activity("tool", Some(name));
                    self.stream("tool", json!({ "id": id }));
                    return Ok(());
                }
                let (text, failed) = codex_result(item);
                let raw_output=token_counts::codex_output(item);
                let output_tokens=self.output_estimate(&id,raw_output.as_deref()).await;
                let update = {
                    let Some(t) = self.turn.as_mut() else { return Ok(()) };
                    let Some(key) = t.tools.get(&id).cloned() else { return Ok(()) };
                    let base_tool = name.rsplit("__").next().unwrap_or(&name);
                    if !failed { super::manual_mail::bind_fallback(&t.cards,&mut t.manual_reads,&[&id],&name,&input,&text); }
                    let card = convo::take_matching_tool_card(&mut t.cards, &[&id], base_tool, &input, &text, !failed);
                    let Some((seq, row)) = t.rows.get_mut(&key) else { return Ok(()) };
                    let (clipped, truncated) = convo::clip(&text, 4000);
                    if let Some(chips) = row["tools"].as_array_mut() {
                        for chip in chips.iter_mut().filter(|c| c["id"].as_str() == Some(id.as_str())) {
                            chip["input"] = input.clone();
                            chip["input_source"] = json!(input_source);
                            chip["result"] = json!(clipped);
                            token_counts::apply(chip,output_tokens.as_ref());
                            chip["result_lines"] = json!(text.lines().count());
                            chip["ended_at"] = json!(now_iso());
                                let refs = convo::tool_refs(chip["name"].as_str().unwrap_or(""), &chip["input"], Some(&text));
                                chip["refs"] = refs;
                            if truncated {
                                chip["truncated"] = json!(true);
                            }
                            if failed {
                                chip["error"] = json!(gist(&text, 500));
                            }
                            convo::retain_failed_shell_output(chip, &text, failed, false);
                            if let Some(extra) = card.as_ref().and_then(|c| c.as_object()) {
                                if let Some(c) = chip.as_object_mut() {
                                    for (k, val) in extra {
                                        c.insert(k.clone(), val.clone());
                                    }
                                }
                            }
                        }
                    }
                    (*seq, row.clone())
                };
                self.convo.update(&client, update.0, update.1).await?;
                drop(client);
                self.settle_manual_mail(&[&id]).await?;
                self.set_activity("thinking", None);
                self.stream("tool", json!({}));
            }
        }
        Ok(())
    }

    /// A failed shell startup gets one diagnostic; commands are never replayed.
    async fn hint_codex_runner(&mut self, item: &Value, completed: bool) -> Result<()> {
        if !codexrt::runner_startup_failed(item, completed) {
            return Ok(());
        }
        let Some(t) = self.turn.as_mut().filter(|t| !t.codex_runner_hint) else { return Ok(()) };
        // Latch before any await, including failures: no duplicate/repeated steer.
        t.codex_runner_hint = true;
        let (turn_id, codex_turn) = (t.id, t.codex_turn.clone());

        let (can_retry, authority_known) = match self.load_ctx().await {
            Ok(ctx) => {
                let tools = &ctx.effective["tools"];
                let permission_mode = ctx.effective["permission_mode"].as_str().unwrap_or("");
                let allowed = ctx.state == "live" && !ctx.halted && !ctx.frozen && !ctx.killswitch
                    && tools["bash"].as_bool() == Some(true) && tools["edit"].as_bool() == Some(true)
                    && matches!(permission_mode, "default" | "acceptEdits" | "bypassPermissions");
                (allowed, true)
            }
            Err(e) => {
                tracing::warn!(agent = %self.name, error = %format!("{e:#}"), "Codex runner retry authority could not be read; no retry suggested");
                (false, false)
            }
        };
        let text = codexrt::runner_startup_hint(can_retry, authority_known);
        let mut row = json!({ "role": "system", "kind": "codex_runner_hint", "text": text, "tokens": token_counts::not_counted(token_counts::NOT_SENT),
                              "ts": now_iso(), "turn_id": turn_id, "failed_item_id": item["id"],
                              "retry_allowed": can_retry, "steer_status": "pending" });
        let client = self.engine.db.get().await?;
        let seq = self.convo.append(&client, row.clone()).await?;
        drop(client);
        row["seq"] = json!(seq);
        row["row_id"] = json!(format!("r{seq}"));
        row["event_id"] = json!(format!("e{seq}"));
        self.stream("steered", json!({ "committed_row": row }));

        // No database connection or transaction crosses the provider request.
        let delivered = match (&self.proc, codex_turn.as_deref()) {
            (Some(Proc::Codex(p)), Some(turn)) => p.steer(turn, text, Vec::new()).await,
            _ => Err(anyhow!("no running Codex turn")),
        };
        match delivered {
            Ok(()) => row["steer_status"] = json!("delivered"),
            Err(e) => {
                // A timeout can mean an accepted but unacknowledged steer; never retry it.
                row["steer_status"] = json!("unconfirmed");
                row["steer_error"] = json!(gist(&format!("{e:#}"), 500));
                tracing::info!(agent = %self.name, error = %format!("{e:#}"), "Codex runner hint delivery unconfirmed; diagnostic retained, no replay");
            }
        }
        let client = self.engine.db.get().await?;
        self.convo.update(&client, seq, row.clone()).await?;
        drop(client);
        self.stream("steered", json!({ "committed_row": row }));
        Ok(())
    }

    /// Codex's checklist (`turn/plan/updated`) as the desk's progress list.
    async fn on_codex_plan(&mut self, p: &Value) -> Result<()> {
        let Some(steps) = p["plan"].as_array() else { return Ok(()) };
        let todos = plan_todos(steps);
        let chip_id = format!("plan-{}", self.turn.as_ref().and_then(|t| t.codex_turn.clone()).unwrap_or_default());
        let client = self.engine.db.get().await?;
        let key = match self.turn.as_ref().and_then(|t| t.tools.get(&chip_id).cloned()) {
            Some(k) => k,
            None => match self.codex_row(&client, &chip_id).await? {
                Some(k) => k,
                None => return Ok(()),
            },
        };
        let update = {
            let Some(t) = self.turn.as_mut() else { return Ok(()) };
            let Some((seq, row)) = t.rows.get_mut(&key) else { return Ok(()) };
            let tools = row["tools"].as_array_mut();
            if let Some(tools) = tools {
                match tools.iter_mut().find(|c| c["id"].as_str() == Some(chip_id.as_str())) {
                    Some(c) => c["todos"] = json!(todos),
                    None => tools.push(json!({ "id": chip_id, "name": "TodoWrite", "arg": "todos", "todos": todos })),
                }
            }
            t.tools.insert(chip_id.clone(), key.clone());
            (*seq, row.clone())
        };
        self.convo.update(&client, update.0, update.1).await?;
        drop(client);
        self.stream("tool", json!({ "id": chip_id }));
        Ok(())
    }

    /// A todo list one of the running turn's calls wrote (Muse's
    /// `write_todos`, which `session/todoListChanged` names as `sourceTool`)
    /// goes onto that call's own chip, the newest of that tool, rather than
    /// onto a second chip beside it (measured 2026-10-14: the call's
    /// item/started, then the list, then its item/completed; two chips for one
    /// call before). False when the turn has no call of that tool.
    async fn muse_todos_on_call(&mut self, tool: &str, plan: &[Value]) -> Result<bool> {
        let todos = plan_todos(plan);
        let update = {
            let Some(t) = self.turn.as_mut() else { return Ok(false) };
            let Some((key, id)) = newest_call(&t.rows, &t.tools, tool) else { return Ok(false) };
            let Some((seq, row)) = t.rows.get_mut(&key) else { return Ok(false) };
            let Some(chip) = row["tools"].as_array_mut().and_then(|a| a.iter_mut().find(|c| c["id"] == id.as_str())) else { return Ok(false) };
            muse_todo_chip(chip, tool, &todos);
            (*seq, row.clone(), id)
        };
        let client = self.engine.db.get().await?;
        self.convo.update(&client, update.0, update.1).await?;
        drop(client);
        self.stream("tool", json!({ "id": update.2 }));
        Ok(true)
    }

    fn on_init(&mut self, v: &Value) {
        self.init = json!({
            "model": v["model"], "permissionMode": v["permissionMode"], "cwd": v["cwd"],
            "tools": v["tools"].as_array().map(|a| a.len()).unwrap_or(0),
            "mcp_servers": v["mcp_servers"],
        });
        self.mcp.count = v["tools"]
            .as_array()
            .map(|a| a.iter().filter(|t| t.as_str().map(|s| s.starts_with("mcp__")).unwrap_or(false)).count() as i64);
        let with_status = |want: &str| -> Vec<String> {
            v["mcp_servers"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter(|s| s["status"].as_str() == Some(want))
                        .filter_map(|s| s["name"].as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default()
        };
        let pending = with_status("pending");
        let failed = with_status("failed");
        self.mcp.waiting = !pending.is_empty();
        self.mcp.state = Some(if !pending.is_empty() {
            "connecting".into()
        } else if !failed.is_empty() {
            "degraded".into()
        } else {
            "ready".into()
        });
        self.mcp.reason = if !pending.is_empty() {
            Some(format!("waiting for {}", pending.join(", ")))
        } else if !failed.is_empty() {
            Some(format!("{} failed to connect", failed.join(", ")))
        } else {
            None
        };
        self.publish();
    }

    #[nolog]
    fn on_stream_event(&mut self, ev: &Value) {
        if let Some(t) = self.turn.as_mut() { t.observe_claude_text(ev); t.observe_claude_thought(ev, Instant::now()); }
        match ev["type"].as_str() {
            Some("message_start") => {
                if let Some(t)=self.turn.as_mut() {
                    if let (Some(id),Some(usage))=(ev["message"]["id"].as_str(),ev["message"].get("usage").filter(|v|v.is_object())) {
                        t.usage=usage.clone();
                        t.token_metrics.claude_stream=Some((id.into(),usage.clone()));
                    }
                }
            }
            Some("message_delta") => {
                if let Some(t)=self.turn.as_mut() {
                    let final_usage=if let Some((id,usage))=t.token_metrics.claude_stream.as_mut() {
                        for key in ["input_tokens","cache_read_input_tokens","cache_creation_input_tokens","output_tokens","output_tokens_details"] {
                            if let Some(value)=ev["usage"].get(key) {usage[key]=value.clone();}
                        }
                        t.usage=usage.clone();
                        Some((id.clone(),usage["output_tokens"].as_u64(),usage.pointer("/output_tokens_details/thinking_tokens").and_then(Value::as_u64)))
                    } else {None};
                    // the response's final output, after its blocks' assistant events (State::claude_output)
                    if let Some((id,output,thinking))=final_usage { t.token_metrics.claude_output(&id,output,thinking); }
                }
            }
            Some("content_block_start") => {
                let block = &ev["content_block"];
                match block["type"].as_str() {
                    Some("thinking") | Some("redacted_thinking") => {
                        self.stream("thinking_start", json!({}));
                        self.set_activity("thinking", None);
                    }
                    Some("tool_use") | Some("server_tool_use") => {
                        let name = block["name"].as_str().unwrap_or("tool").to_string();
                        if let (Some(t), Some(index), Some(id)) = (self.turn.as_mut(), ev["index"].as_u64(), block["id"].as_str()) {
                            t.partial_serial += 1;
                            t.tool_writing.start(index, id, &name, t.partial_serial);
                            t.tool_writing.seed(index, &block["input"]);
                        }
                        // a message tool call: watch its arguments for `metadata`
                        // (typing in Hubchat, `net::typing`)
                        self.typing_probe = matches!(name.as_str(), "mcp__orgtree__orgtree_message" | "mcp__orgtree__orgtree_send_notice")
                            .then(|| TypingProbe {
                                index: ev["index"].as_i64().unwrap_or(-1),
                                call: block["id"].as_str().unwrap_or("").to_string(),
                                buf: String::new(),
                                done: false,
                                started: false,
                            })
                            .filter(|p| !p.call.is_empty());
                        self.stream("tool_writing", json!({}));
                        self.set_activity("tool_writing", Some(name));
                    }
                    Some("text") => {
                        self.set_activity("writing", None);
                    }
                    _ => {}
                }
            }
            Some("content_block_stop") => {
                if let (Some(t), Some(index)) = (self.turn.as_mut(), ev["index"].as_u64()) {
                    t.tool_writing.stop(index);
                }
                self.stream("tool_writing", json!({}));
                // a watched message call's block ended: the call is written,
                // so its typing heartbeats stop (or never start)
                let index = ev["index"].as_i64().unwrap_or(-1);
                if self.typing_probe.as_ref().is_some_and(|p| p.index == index) {
                    if let Some(p) = self.typing_probe.take() {
                        if p.started {
                            crate::net::typing::stop(&self.engine, &p.call);
                        }
                        // the call to the user is written: the chats' dots go
                        if self.to_user.end(&p.call) {
                            self.publish();
                        }
                    }
                }
            }
            Some("content_block_delta") => {
                let d = &ev["delta"];
                match d["type"].as_str() {
                    Some("text_delta") => {
                        let text = d["text"].as_str().unwrap_or("");
                        self.stream("delta", json!({ "text": text }));
                    }
                    Some("thinking_delta") => {
                        let text = d["thinking"].as_str().unwrap_or("");
                        if let Some(t) = self.turn.as_mut() {
                            if t.thinking.len() < 16_000 {
                                t.thinking.push_str(text);
                            }
                        }
                        self.stream("thinking", json!({ "text": text }));
                    }
                    Some("input_json_delta") => {
                        let changed = if let (Some(t), Some(index)) = (self.turn.as_mut(), ev["index"].as_u64()) {
                            t.tool_writing.delta(index, d["partial_json"].as_str().unwrap_or(""))
                        } else { false };
                        if changed { self.stream("tool_writing", json!({})); }
                        // a watched message call: its `metadata`, once whole as
                        // the first argument, starts typing; anything else
                        // first (or too much) ends the watch, the send unaffected
                        let index = ev["index"].as_i64().unwrap_or(-1);
                        let mut to_user = None;
                        if let Some(p) = self.typing_probe.as_mut().filter(|p| p.index == index && !p.done) {
                            p.buf.push_str(d["partial_json"].as_str().unwrap_or(""));
                            match crate::net::typing::leading_metadata(&p.buf) {
                                crate::net::typing::Scan::Pending if p.buf.len() <= crate::net::typing::PROBE_MAX => {}
                                crate::net::typing::Scan::Ready(meta) => {
                                    p.done = true;
                                    p.started = true;
                                    p.buf = String::new();
                                    crate::net::typing::begin(&self.engine, self.org_id, self.id, &self.name, &p.call, &meta);
                                    if crate::net::typing::names_user(&meta) {
                                        to_user = Some(p.call.clone());
                                    }
                                }
                                _ => {
                                    p.done = true;
                                    p.buf = String::new();
                                }
                            }
                        }
                        // the call is to the user: the user's chats show the agent writing
                        if let Some(call) = to_user {
                            if self.to_user.begin(&call, Instant::now()) {
                                self.publish();
                            }
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
        if let Some(t) = self.turn.as_mut() {
            t.activity = true;
        }
    }

    #[nolog]
    fn set_activity(&mut self, phase: &str, tool: Option<String>) {
        let next = Some((phase.to_string(), tool));
        if self.activity != next {
            self.activity = next;
            self.publish();
        }
    }

    /// The count of exactly what was sent (user 2026-10-27 m10e4ca6d8934 "token counts in
    /// messages of all kinds", mafe020c4912b "and user messages"), each message's own count
    /// and the conditional parts sent with them (m7c48d80b13f4, m90b8a18987ea).
    #[nolog]
    async fn sent_tokens(&self, text: &str, own: Vec<(String, String)>, extras: Vec<(String, String)>) -> Value {
        token_counts::delivery_count(text, own, extras, self.metrics_harness()).await
            .unwrap_or_else(|| token_counts::not_counted("the token estimator is unavailable"))
    }
    #[nolog]
    fn metrics_harness(&self) -> Harness {
        match self.proc { Some(Proc::Codex(_))=>Harness::Codex, Some(Proc::Agy(_)) | Some(Proc::AgyAcp(_))=>Harness::Agy,
            Some(Proc::Muse(_))=>Harness::Muse, Some(Proc::Acp(_))=>Harness::Acp, _=>Harness::Claude }
    }

    #[nolog]
    fn observe_live_context(&mut self) {
        let codex=matches!(self.proc,Some(Proc::Codex(_)));
        if let Some(t)=self.turn.as_mut().filter(|t|!t.compact) {
            let snapshot=super::next_turn::live_context(&t.usage,&t.serving_provider,codex,t.acp)
                .filter(|(used,_)| *used<=i64::from(i32::MAX))
                .map(|(used,window)|super::live_usage::Snapshot {used,window});
            t.context_live.observe(snapshot,Instant::now());
        }
    }

    #[nolog]
    fn observe_output(&mut self, id: &str, text: &str, append: bool) {
        if let Some(t)=self.turn.as_mut().filter(|t|t.tools.contains_key(id)) {
            let muse_read=matches!(self.proc,Some(Proc::Muse(_))) && !t.acp && t.tools.get(id).and_then(|key|t.rows.get(key))
                .and_then(|(_,row)|row["tools"].as_array()).and_then(|tools|tools.iter().find(|c|c["id"].as_str()==Some(id)))
                .and_then(|tool|tool["name"].as_str()).is_some_and(token_counts::is_file_read);
            if !muse_read {t.token_metrics.output(id,text,append,Instant::now());}
        }
        self.observe_shell_output(id,text,append);
    }

    #[nolog]
    fn observe_shell_output(&mut self,id:&str,text:&str,append:bool) {
        let Some(t)=self.turn.as_mut().filter(|t|!t.interrupted&&!t.killed) else{return;};
        let shell=t.tools.get(id).and_then(|key|t.rows.get(key)).and_then(|(_,row)|row["tools"].as_array())
            .and_then(|tools|tools.iter().find(|tool|tool["id"].as_str()==Some(id)))
            .is_some_and(|tool|(super::shell_output::is_shell(tool["name"].as_str().unwrap_or("")) || (t.acp || t.agy_acp) && t.acp_items.get(id).is_some_and(|i|i["kind"]=="execute"))&&tool["ended_at"].is_null()&&tool["result"].is_null());
        if shell {t.shell_output.observe(id,text,append,Instant::now());}
    }

    #[nolog]
    async fn output_estimate(&mut self, id: &str, text: Option<&str>) -> Option<Value> {
        if let Some(t)=self.turn.as_mut(){t.shell_output.remove(id,Instant::now());}
        let harness=self.metrics_harness();
        let observed=self.turn.as_mut().and_then(|t|t.token_metrics.finish(id));
        let sample=if self.turn.as_ref().is_some_and(|t|t.acp) { observed? }
            else {text.map(|text| {let mut sample=Sample::default();sample.replace(text);sample}).or(observed)?};
        token_counts::estimate(sample,harness).await
    }

    #[nolog]
    async fn muse_read_sample(&self, item: &Value) -> Option<Sample> {
        let (reference,bytes)=token_counts::muse_read_request(item)?;
        let Some(Proc::Muse(p))=self.proc.as_ref() else {return None};
        let item_id=item["itemId"].as_str()?;
        let mut pages=Vec::new();
        for (offset,len) in token_counts::muse_read_ranges(bytes) {
            let page=p.request("item/readOutput",json!({"sessionId":p.session_id,"itemId":item_id,
                "outputRef":reference,"offsetBytes":offset,"lengthBytes":len}),Duration::from_secs(3)).await.ok()?;
            pages.push(page);
        }
        token_counts::muse_read_sample(bytes,&pages)
    }

    /// A failed retained read must not fall back to a short visible summary.
    #[nolog]
    async fn read_output_estimate(&mut self, id: &str, sample: Option<Sample>) -> Option<Value> {
        if let Some(t)=self.turn.as_mut(){t.shell_output.remove(id,Instant::now());t.token_metrics.finish(id);}
        token_counts::estimate(sample?,self.metrics_harness()).await
    }

    #[nolog]
    async fn flush_output_counts(&mut self) {
        let harness=self.metrics_harness();
        let work=self.turn.as_mut().map(|t|t.token_metrics.work()).unwrap_or_default();
        let mut changed=Vec::new();
        for (id,sample) in work {
            if let Some(mut count)=token_counts::estimate(sample,harness).await {
                count["id"]=json!(id);
                if let Some(t)=self.turn.as_mut() {
                    if t.token_metrics.counts.get(&id)!=Some(&count) {
                        t.token_metrics.counts.insert(id,count.clone()); changed.push(count);
                    }
                }
            }
        }
        if !changed.is_empty() {
            self.org.emit_agent(self.id,json!({"type":"node_stream","node":self.name,"kind":"tool_tokens","text":"",
                "tool_tokens":changed,"turn_started_at":self.turn.as_ref().map(|t|iso(t.admitted_at))}));
        }
    }

    /// Only one completed reasoning item may own a response-level receipt.
    #[nolog]
    async fn finish_usage_receipt(&mut self, reasoning: Option<u64>, output: Option<u64>) -> Result<()> {
        let harness=self.metrics_harness();
        let receipt=match self.turn.as_mut() {Some(t)=>std::mem::take(&mut t.token_metrics.receipt),None=>return Ok(())};
        let complete=receipt.complete_text(reasoning).map(str::to_string);
        if let (Some(text),Some(output))=(complete.clone(),output) {
            token_counts::calibrate(harness,text,output).await;
        }
        let mut updates=Vec::new();
        if let Some(t)=self.turn.as_mut() {
            if let Some((id,count))=receipt.unique_thought().zip(reasoning) {
                if let Some((seq,row))=t.rows.get_mut(id) { row["thinking_tokens"]=json!(count); updates.push((*seq,row.clone())); }
            }
            // A request that produced only this text: its reported output is exactly the
            // row's count (user 2026-10-27 m10e4ca6d8934).
            if let (Some(_),Some(output),Some(id))=(complete.as_ref(),output,receipt.text_id.as_deref()) {
                if let Some((seq,row))=t.rows.get_mut(id) { row["tokens"]=token_counts::reported(output,harness); updates.push((*seq,row.clone())); }
            }
        }
        if !updates.is_empty() {
            let client=self.engine.db.get().await?;
            for (seq,row) in updates { self.convo.update(&client,seq,row).await?; }
            drop(client);
            self.stream("token_counts",json!({}));
        }
        Ok(())
    }

    /// Every response and tool call of the turn carries a count (user 2026-10-27
    /// m10e4ca6d8934 "token counts in messages of all kinds"). A reported count
    /// stays; a thought alone carries its reported reasoning or says it was not
    /// reported; the rest are estimated once, here, from the actor's own copies, which
    /// still hold the tool inputs. Only the count fields go onto the stored rows, so
    /// nothing else a row gained is overwritten. Bounded by the turn's rows.
    #[nolog]
    async fn count_turn_rows(&mut self, turn: &Turn) -> Result<()> {
        let harness=self.metrics_harness();
        let mut counted:Vec<(i64,Option<Value>,Vec<(String,Value)>)>=Vec::new();
        for (seq,row) in turn.rows.values() {
            if *seq<=0 || row["role"]!="assistant" {continue}
            let mut calls=Vec::new();let mut chips=Vec::new();
            for chip in row["tools"].as_array().into_iter().flatten() {
                let Some(input)=chip.get("input").filter(|v|!v.is_null()) else {continue};
                let input=input.as_str().map(str::to_string).unwrap_or_else(||input.to_string());
                let name=chip["name"].as_str().unwrap_or("tool").to_string();
                if let (Some(id),None)=(chip["id"].as_str(),chip.get("input_tokens")) {
                    if let Some(c)=token_counts::row_count(&input,Vec::new(),harness).await {chips.push((id.to_string(),c["count"].clone()));}
                }
                calls.push((format!("{name} call"),input));
            }
            let text=row["text"].as_str().unwrap_or("");
            let thought=row["thinking"].as_str().is_some_and(|t|!t.is_empty()) || row["thinking_sealed"]==true;
            let tokens=if row.get("tokens").is_some() {None} else if text.is_empty() && calls.is_empty() {
                // A thought alone (Codex, Muse and Antigravity give each its own row): the
                // reasoning the provider reported for it, never an estimate of its summary.
                thought.then(||row["thinking_tokens"].as_u64().map_or_else(||token_counts::not_counted(token_counts::THINKING_UNREPORTED),|n|token_counts::reported(n,harness)))
            } else {
                let covers=match (text.is_empty(),calls.is_empty()) {(false,true)=>"text",(true,false)=>"tool calls",_=>"text and tool calls"};
                let mut parts=Vec::new();
                if !text.is_empty() {parts.push(("Text".to_string(),text.to_string()));}
                parts.extend(calls);
                let all=parts.iter().map(|(_,p)|p.as_str()).collect::<Vec<_>>().join("\n");
                token_counts::row_count(&all,parts,harness).await.map(|mut c|{c["covers"]=json!(covers);c})
            };
            if tokens.is_some() || !chips.is_empty() {counted.push((*seq,tokens,chips));}
        }
        if counted.is_empty() {return Ok(())}
        let client=self.engine.db.get().await?;
        for (seq,tokens,chips) in counted {
            let Some(stored)=client.query_opt("SELECT body FROM ot.convo WHERE agent_id=$1 AND seq=$2",&[&self.id,&seq]).await? else {continue};
            let mut body:Value=stored.get(0);
            if let Some(tokens)=tokens.filter(|_|body.get("tokens").is_none()) {body["tokens"]=tokens;}
            for chip in body["tools"].as_array_mut().into_iter().flatten() {
                if let Some((_,n))=chips.iter().find(|(id,_)|chip["id"].as_str()==Some(id.as_str())) {
                    if chip.get("input_tokens").is_none() {chip["input_tokens"]=n.clone();chip["input_tokens_estimated"]=json!(true);}
                }
            }
            self.convo.update(&client,seq,body).await?;
        }
        drop(client);
        self.stream("token_counts",json!({}));
        Ok(())
    }

    /// Claude splits one response across records; finalize only at a later boundary.
    #[nolog]
    async fn finish_claude_metrics(&mut self) -> Result<()> {
        let receipt=match self.turn.as_mut().and_then(|t|t.token_metrics.claude.take()) {Some(r)=>r,None=>return Ok(())};
        let update=if let Some(t)=self.turn.as_mut() {
            if t.token_metrics.claude_seen.len()>=1024 || !t.token_metrics.claude_seen.insert(receipt.id.clone()) { return Ok(()); }
            t.rows.get_mut(&receipt.id).map(|(seq,row)| {
                if receipt.thoughts==1 { if let Some(count)=receipt.thinking { row["thinking_tokens"]=json!(count); } }
                // One row is one response: its reported output is the row's count (user 2026-10-27 m10e4ca6d8934).
                if let Some(output)=receipt.output { row["tokens"]=token_counts::reported(output,Harness::Claude); }
                (*seq,row.clone())
            })
        } else {None};
        if let Some((seq,row))=update {
            if receipt.thoughts==0 && receipt.texts==1 && !receipt.calls && receipt.thinking==Some(0) {
                if let (Some(text),Some(output))=(row["text"].as_str(),receipt.output) {
                    token_counts::calibrate(Harness::Claude,text.into(),output).await;
                }
            }
            if row.get("thinking_tokens").is_some() || row.get("tokens").is_some() {
                let client=self.engine.db.get().await?;self.convo.update(&client,seq,row).await?;drop(client);
                self.stream("token_counts",json!({}));
            }
        }
        Ok(())
    }

    async fn on_assistant(&mut self, v: &Value) -> Result<()> {
        let mut message=v["message"].clone();
        let mid=message["id"].as_str().unwrap_or("").to_string();
        let texts:Vec<String>=message["content"].as_array().into_iter().flatten().filter(|b|b["type"]=="text").map(|b|b["text"].as_str().unwrap_or("").to_string()).collect();
        if let Some(index)=self.complete_retained("claude",&mid,&texts).await? {
            let mut at=0;
            if let Some(blocks)=message["content"].as_array_mut() { blocks.retain(|b|{if b["type"]!="text" {return true} let keep=at!=index;at+=1;keep}); }
            if message["content"].as_array().is_none_or(|a|a.is_empty()) {return Ok(())}
        }
        let msg=&message;
        if self.turn.as_ref().and_then(|t|t.token_metrics.claude.as_ref()).is_some_and(|r|r.id!=mid) {
            self.finish_claude_metrics().await?;
        }
        let mut wrote_text = false;
        let mut wrote_tool = None;
        let mut wrote_thought = false;
        let (seq, row) = {
            let Some(turn) = self.turn.as_mut() else { return Ok(()) };
            turn.activity = true;
            if let Some(u) = msg.get("usage").filter(|u| u.is_object()) {
                turn.usage = u.clone();
                let call = ["input_tokens", "cache_read_input_tokens", "cache_creation_input_tokens"]
                    .iter().map(|k| u.get(*k).and_then(Value::as_i64).unwrap_or(0)).sum::<i64>();
                super::context_reset::note_call_after_compaction(&mut turn.post_compact_size, turn.cli_compacted, i32::try_from(call).unwrap_or(0));
            }
            if let Some(m) = msg["model"].as_str() {
                turn.model = Some(m.to_string());
            }
            if !mid.is_empty() && !turn.token_metrics.claude_seen.contains(&mid) {
                let stream_usage=turn.token_metrics.claude_stream.as_ref().filter(|(id,_)|id==&mid).map(|(_,u)|u);
                let reported_output=msg.pointer("/usage/output_tokens").and_then(Value::as_u64)
                    .or_else(||stream_usage.and_then(|u|u["output_tokens"].as_u64()));
                let reported_thinking=msg.pointer("/usage/output_tokens_details/thinking_tokens").and_then(Value::as_u64)
                    .or_else(||stream_usage.and_then(|u|u.pointer("/output_tokens_details/thinking_tokens")).and_then(Value::as_u64));
                let receipt=turn.token_metrics.claude.get_or_insert_with(||token_counts::ClaudeReceipt {
                    id:mid.clone(),thoughts:0,texts:0,calls:false,output:None,thinking:None });
                for block in msg["content"].as_array().into_iter().flatten() {
                    match block["type"].as_str() {
                        Some("thinking"|"redacted_thinking")=>receipt.thoughts+=1,
                        Some("text")=>receipt.texts+=1,
                        _=>receipt.calls=true,
                    }
                }
                turn.token_metrics.claude_output(&mid,reported_output,reported_thinking);
            }
            let (seq, mut row) = turn.rows.get(&mid).cloned().unwrap_or((
                0,
                json!({ "role": "assistant", "text": "", "tools": [], "content_blocks": [], "ts": now_iso(),
                        "assistant_id": mid, "native_event_id": v["uuid"] }),
            ));
            for block in msg["content"].as_array().cloned().unwrap_or_default() {
                match block["type"].as_str() {
                    Some("text") => {
                        let cur = row["text"].as_str().unwrap_or("").to_string();
                        let add = block["text"].as_str().unwrap_or("");
                        row["text"] = json!(if cur.is_empty() { add.to_string() } else { format!("{cur}\n\n{add}") });
                        // UTF-16 offsets match JavaScript String.slice, including non-BMP text.
                        let start = cur.encode_utf16().count() + if cur.is_empty() { 0 } else { 2 };
                        convo::append_display_block(&mut row, json!({"kind":"text", "start":start, "end":start + add.encode_utf16().count()}));
                        turn.draft.clear();
                        turn.draft_order = None;
                        wrote_text = true;
                    }
                    Some("thinking") | Some("redacted_thinking") => {
                        turn.append_claude_thought(&mut row, &block, &mid, Instant::now());
                        wrote_thought = true;
                    }
                    Some("tool_use") | Some("server_tool_use") => {
                        let id = block["id"].as_str().unwrap_or("").to_string();
                        let name = block["name"].as_str().unwrap_or("tool").to_string();
                        if row["tools"].as_array().is_some_and(|tools| tools.iter().any(|tool| tool["id"].as_str() == Some(id.as_str()))) {
                            continue;
                        }
                        crate::runtime::watchdogs::activity(&self.engine, self.id, &format!("tool_call {name}"));
                        let input = block["input"].clone();
                        let mut chip = json!({ "id": id, "name": name, "arg": convo::tool_arg(&name, &input), "input": input, "started_at": now_iso(),
                            "refs": convo::tool_refs(&name, &input, None) });
                        if name == "Agent" || name == "Task" {
                            chip["helper_transcript"] = json!(true);
                        }
                        if let Some(secs) = turn.tool_writing.take(&id) {
                            chip["writing_secs"] = json!(secs);
                        }
                        if name == "TodoWrite" {
                            chip["todos"] = input["todos"].clone();
                        }
                        if let Some(tools) = row["tools"].as_array_mut() {
                            tools.push(chip);
                        }
                        // Keep native block order without duplicating tool inputs
                        // or results; the block resolves the current chip by id.
                        convo::append_display_block(&mut row, json!({"kind":"tool", "id":id}));
                        turn.tools.insert(id.clone(), mid.clone());
                        wrote_tool = Some(id);
                    }
                    _ => {}
                }
            }
            (seq, row)
        };
        let client = self.engine.db.get().await?;
        let seq = if seq == 0 {
            self.convo.append(&client, row.clone()).await?
        } else {
            self.convo.update(&client, seq, row.clone()).await?;
            seq
        };
        drop(client);
        for chip in row["tools"].as_array().into_iter().flatten().filter(|c| c["helper_transcript"] == true) {
            if let Some(id) = chip["id"].as_str() {
                self.live_helpers.link(id,seq);
                let key = (seq, id.to_string());
                if self.helpers.len() < super::helper_transcript::MAX_CALLS || self.helpers.contains_key(&key) {
                    let transcript = self.helpers.entry(key).or_default();
                    transcript.dirty = true;
                    self.helper_due.get_or_insert(Instant::now() + super::helper_transcript::FLUSH_EVERY);
                }
            }
        }
        if let Some(turn) = self.turn.as_mut() {
            turn.rows.insert(mid, (seq, row));
        }
        self.handle.helpers.store(Arc::new(self.live_helpers.view()));
        if wrote_text {
            self.text_landed().await;
        }
        if let Some(id) = wrote_tool {
            self.stream("tool", json!({ "id": id }));
        } else if wrote_thought && !wrote_text {
            self.stream("thought", json!({}));
        }
        Ok(())
    }

    async fn on_tool_results(&mut self, v: &Value) -> Result<()> {
        // Publish the last helper deltas before its parent call can become
        // terminal (and expanded readers stop their live refresh).
        self.flush_helpers().await;
        let mut output_counts=HashMap::new();
        for b in v.pointer("/message/content").and_then(Value::as_array).into_iter().flatten().filter(|b|b["type"]=="tool_result") {
            let Some(id)=b["tool_use_id"].as_str() else {continue};
            if !self.turn.as_ref().is_some_and(|t|t.tools.contains_key(id)) {continue;}
            let name=self.turn.as_ref().and_then(|t|t.tools.get(id).and_then(|key|t.rows.get(key)))
                .and_then(|(_,row)|row["tools"].as_array()).and_then(|tools|tools.iter().find(|c|c["id"].as_str()==Some(id)))
                .and_then(|chip|chip["name"].as_str()).unwrap_or("");
            let text=token_counts::claude_output(v,b,name);
            if let Some(count)=self.output_estimate(id,text.as_deref()).await {output_counts.insert(id.to_string(),count);}
        }
        let mut images: Vec<(String, Vec<(String, Vec<u8>)>)> = Vec::new();
        let updates: Vec<(i64, Value)> = {
            let Some(turn) = self.turn.as_mut() else { return Ok(()) };
            turn.activity = true;
            let blocks = v.pointer("/message/content").and_then(Value::as_array).cloned().unwrap_or_default();
            let mut touched: Vec<String> = Vec::new();
            for b in blocks {
                if b["type"] != "tool_result" {
                    continue;
                }
                let tid = b["tool_use_id"].as_str().unwrap_or("").to_string();
                let Some(mid) = turn.tools.get(&tid).cloned() else { continue };
                let Some((_, row)) = turn.rows.get_mut(&mid) else { continue };
                let (text, n_images) = convo::tool_result_text(&b["content"]);
                if n_images > 0 {
                    images.push((tid.clone(), convo::image_blocks(&b["content"])));
                }
                let images = n_images;
                let (clipped, truncated) = convo::clip(&text, 4000);
                if let Some(chips) = row["tools"].as_array_mut() {
                    for chip in chips.iter_mut().filter(|c| c["id"].as_str() == Some(tid.as_str())) {
                        chip["result"] = json!(clipped);
                        token_counts::apply(chip,output_counts.get(&tid));
                        chip["result_lines"] = json!(text.lines().count());
                            chip["ended_at"] = json!(now_iso());
                                let refs = convo::tool_refs(chip["name"].as_str().unwrap_or(""), &chip["input"], Some(&text));
                                chip["refs"] = refs;
                        if truncated {
                            chip["truncated"] = json!(true);
                        }
                        if images > 0 {
                            chip["images"] = json!(images);
                        }
                        // The agent's own interrupt: Claude Code records the
                        // still-open call as rejected, but the turn ended as asked.
                        let own_end = b["is_error"] == true && turn.interrupted
                            && convo::own_turn_end_text(chip["name"].as_str().unwrap_or(""), &chip["input"], &self.name,
                                turn.restart_by.as_deref() == Some(self.name.as_str()), turn.restart).map(|end| {
                                    chip["result"] = json!(end);
                                    chip["result_lines"] = json!(1);
                                }).is_some();
                        if b["is_error"].as_bool().unwrap_or(false) && !own_end {
                            chip["error"] = json!(gist(&text, 500));
                        }
                        convo::retain_failed_shell_output(chip, &text, b["is_error"] == true && !own_end, false);
                        if let Some(diff) = patch_of(v) {
                            chip["diff"] = diff;
                        }
                        if let Some(extra) = turn.cards.remove(&tid) {
                            convo::apply_tool_card(chip, &extra);
                        }
                    }
                }
                touched.push(mid);
            }
            touched.sort();
            touched.dedup();
            touched.iter().filter_map(|m| turn.rows.get(m).map(|(s, r)| (*s, r.clone()))).collect()
        };
        if updates.is_empty() {
            return Ok(());
        }
        let client = self.engine.db.get().await?;
        self.convo.update_batch(&client, updates).await;
        for (tid, list) in images {
            if let Err(e) = convo::store_images(&client, self.id, &tid, list).await {
                tracing::warn!(agent=self.id, error=%format!("{e:#}"), "tool images failed; continuing batch");
            }
        }
        drop(client);
        let calls:Vec<&str>=v.pointer("/message/content").and_then(Value::as_array).into_iter().flatten()
            .filter(|b|b["type"]=="tool_result").filter_map(|b|b["tool_use_id"].as_str()).collect();
        self.settle_manual_mail(&calls).await?;
        self.set_activity("thinking", None);
        self.stream("tool", json!({}));
        Ok(())
    }

    async fn on_result(&mut self, v: &Value) -> Result<()> {
        let is_error =
            v["is_error"].as_bool().unwrap_or(false) || v["subtype"].as_str().map(|s| s != "success").unwrap_or(false);
        let interrupted = self.turn.as_ref().map(|t| t.interrupted).unwrap_or(false);
        let error = if is_error && !interrupted {
            let text = v["result"].as_str().unwrap_or("");
            Some(if text.is_empty() {
                let errs =
                    v["errors"].as_array().map(|a| a.iter().filter_map(|e| e.as_str()).collect::<Vec<_>>().join("; "));
                errs.filter(|s| !s.is_empty()).unwrap_or_else(|| v["subtype"].as_str().unwrap_or("error").to_string())
            } else {
                gist(text, 600)
            })
        } else {
            None
        };
        self.end_turn(error, v.clone()).await
    }

    #[nolog]
    /// 3.x `_launch_working_cache_read` + `_working_cache_read`: one
    /// disposable read of a reported-working Claude agent's prompt prefix,
    /// when nothing else owns the agent, working checkups are off, and its
    /// lane's interval has passed since its last real request.
    async fn start_keepalive(&mut self) -> Result<()> {
        if self.stopping || self.turn.is_some() || self.waiting_since.is_some() || self.slot.is_some() || self.keepalive.is_some() {
            return Ok(());
        }
        if !keepalive::retry_due(self.id) {
            return Ok(());
        }
        if crate::runtime::reminders::switches(&self.engine).checkups || !self.engine.settings.provider_enabled(catalog::CLAUDE) {
            return Ok(());
        }
        let ctx = self.load_ctx().await?;
        if ctx.state != "live" || ctx.halted || ctx.frozen || ctx.killswitch || ctx.limit_locked || ctx.tier_error.is_some() || ctx.provider != catalog::CLAUDE {
            return Ok(());
        }
        let Some(session) = ctx.session_id.clone() else { return Ok(()) };
        let client = self.engine.db.get().await?;
        let row = client
            .query_one(
                "SELECT a.last_status->>'status' = 'working', a.extra->>'cache_keepalive_at',
                        (SELECT greatest(t.started_at, t.ended_at) FROM ot.turns t WHERE t.agent_id = a.id AND t.kind = 'turn' ORDER BY t.id DESC LIMIT 1),
                        EXISTS (SELECT 1 FROM ot.mail m WHERE ((m.sender NOT LIKE '@org:%' AND m.sender NOT LIKE '@net:%' AND COALESCE(m.ev->>'variant','') <> 'runtime.external_unroutable' AND m.extra->>'transfer_failure' IS NULL) OR NOT EXISTS (SELECT 1 FROM ot.orgs inbox_org WHERE inbox_org.id=m.org_id AND inbox_org.settings->'org_inbox_enabled'='false'::jsonb)) AND m.recipient_agent_id = a.id AND m.state = 'pending'
                                   AND m.ev->>'variant' LIKE 'reminder.%')
                   FROM ot.agents a WHERE a.id = $1",
                &[&self.id],
            )
            .await?;
        drop(client);
        // 3.x `_working_cache_due`: still working, and no automatic wake waits beside it
        if row.get::<_, Option<bool>>(0) != Some(true) || row.get::<_, bool>(3) {
            return Ok(());
        }
        let account = ctx.account.as_deref().and_then(|a| self.engine.accounts.view().get(a).cloned());
        let apikey = account.as_ref().map(|a| a.is_apikey()).unwrap_or(false);
        let interval = keepalive::interval(apikey);
        let Some(last) = keepalive::last_request(row.get::<_, Option<String>>(1).as_deref(), row.get(2)) else { return Ok(()) };
        if (Utc::now() - last).num_seconds() < interval {
            return Ok(());
        }
        let Ok(slot) = keepalive::slots().try_acquire_owned() else { return Ok(()) };
        let mut plan = self.plan(&ctx);
        // a warm CLI keeps the org's shared notes it started with, and its
        // next turn reads that prefix: keep THAT one warm
        if let Some(n) = self.proc_notes.as_ref().filter(|n| **n != plan.notes) {
            plan.identity = format!("{}{n}", &plan.identity[..plan.identity.len() - plan.notes.len()]);
            plan.print.org_notes = Some(hash(n));
            plan.notes = n.clone();
        }
        let skill_use = self.skill_use(&ctx, &plan).await?;
        let (spec, config_dir) = self.claude_spec(&ctx, None, &plan, true).await?;
        // a session with no transcript has no prefix to read
        if spec.resume.as_deref() != Some(session.as_str()) {
            return Ok(());
        }
        let sessions_dir = config_dir
            .map(PathBuf::from)
            .unwrap_or_else(claude::default_config_dir)
            .join("projects")
            .join(claude::project_dir(&ctx.scratch));
        let caller = Caller { org_id: self.org_id, org_slug: ctx.org_slug.clone(), agent_id: self.id, name: ctx.name.clone() };
        let proc = ClaudeProc::spawn(self.engine.clone(), spec, caller, self.tx.clone()).await?;
        let process = proc.process;
        let sent = proc.send_plain(keepalive::PROMPT);
        tracing::info!(agent = %self.name, %process, session = %session, apikey, "prompt-cache keepalive started");
        let keepalive_lane = crate::agent_usage_history::canonical_lane(&self.engine, &ctx.provider, &ctx.tier, ctx.account.as_deref());
        self.keepalive = Some(Keepalive {
            proc,
            _skills: skill_use,
            process,
            session,
            fork: None,
            started: Instant::now(),
            started_at: Utc::now(),
            sessions_dir,
            account: ctx.account.clone(),
            account_lane: keepalive_lane,
            provider: ctx.provider.clone(),
            tier: ctx.tier.clone(),
            model: ctx.model.clone(),
            apikey,
            print: plan.print,
            result: None,
            _slot: slot,
        });
        if !sent {
            self.end_keepalive(KeepaliveEnd::Failed("the keepalive CLI took no prompt")).await;
        }
        self.publish();
        Ok(())
    }

    /// A line from the keepalive's CLI: the fork's session id, then its result.
    async fn on_keepalive_event(&mut self, v: Value) {
        let Some(k) = self.keepalive.as_mut() else { return };
        if let Some(sid) = v["session_id"].as_str().filter(|s| !s.is_empty() && *s != k.session) {
            k.fork = Some(sid.to_string());
        }
        if v["type"].as_str() == Some("result") {
            k.result = Some(v);
            self.end_keepalive(KeepaliveEnd::Done).await;
        }
    }

    /// Real work comes first: a running keepalive is killed (3.x
    /// `_cancel_working_cache`), with no backoff.
    async fn cancel_keepalive(&mut self) {
        if self.keepalive.is_some() {
            tracing::info!(agent = %self.name, "prompt-cache keepalive cancelled: the agent has real work");
            self.end_keepalive(KeepaliveEnd::Cancelled).await;
        }
    }

    /// The keepalive is over (3.x `_working_cache_read`'s finally): its CLI is
    /// closed and its fork's transcript removed, so nothing of it stays in the
    /// agent's sessions; its cost is banked; a good read refreshes the cache
    /// receipt (the prefix is warm again); a failed one backs the next off.
    async fn end_keepalive(&mut self, end: KeepaliveEnd) {
        let Some(mut k) = self.keepalive.take() else { return };
        match end {
            KeepaliveEnd::Done => k.proc.close().await,
            _ => k.proc.kill().await,
        }
        if let Some(fork) = k.fork.as_deref() {
            let file = k.sessions_dir.join(format!("{fork}.jsonl"));
            if let Err(e) = std::fs::remove_file(&file) {
                if e.kind() != std::io::ErrorKind::NotFound {
                    tracing::warn!(agent = %self.name, file = %file.display(), error = %e, "the keepalive's fork transcript could not be removed");
                }
            }
        }
        let res = k.result.take().unwrap_or(Value::Null);
        let cost = res["total_cost_usd"].as_f64().filter(|c| c.is_finite() && *c >= 0.0).unwrap_or(0.0);
        let ok = matches!(end, KeepaliveEnd::Done) && !res["is_error"].as_bool().unwrap_or(false) && k.fork.is_some();
        if let Err(e) = self.bank_keepalive(&k, &res, cost, ok).await {
            tracing::warn!(agent = %self.name, error = %format!("{e:#}"), "the keepalive's cost or receipt was not recorded");
        }
        match (&end, ok) {
            (_, true) => {
                keepalive::clear_failure(self.id);
                tracing::info!(agent = %self.name, cost, "prompt-cache keepalive done");
            }
            (KeepaliveEnd::Cancelled, _) => {}
            (KeepaliveEnd::Failed(why), _) => self.keepalive_failed(why),
            (KeepaliveEnd::Done, _) => self.keepalive_failed("the read did not succeed"),
        }
        self.publish();
    }

    #[nolog]
    fn keepalive_failed(&self, why: &str) {
        let (failures, wait) = keepalive::note_failure(self.id);
        // advisory, deliberately not last_error: the agent itself is not broken
        tracing::warn!(agent = %self.name, why, failures, retry_in_s = wait.as_secs(), "prompt-cache keepalive skipped");
    }

    /// The keepalive's spend on the agent and its account; after a good read
    /// on the session it forked, the stamp the keeper counts from and the
    /// cache receipt the next turn's forecast reads.
    async fn bank_keepalive(&mut self, k: &Keepalive, res: &Value, cost: f64, ok: bool) -> Result<()> {
        let usage = &res["usage"];
        let n = |p: &str| usage.pointer(p).and_then(Value::as_i64).unwrap_or(0);
        let inp = n("/input_tokens");
        let cr = n("/cache_read_input_tokens");
        let cw = n("/cache_creation_input_tokens");
        let out_toks = n("/output_tokens");
        let keepalive_ms = res.get("duration_ms").and_then(Value::as_i64).unwrap_or(k.started.elapsed().as_millis() as i64);
        let ttl_opt: Option<i32> = if n("/cache_creation/ephemeral_1h_input_tokens") > 0 {
            Some(3600)
        } else if n("/cache_creation/ephemeral_5m_input_tokens") > 0 {
            Some(300)
        } else {
            None
        };
        let mut client = self.engine.db.get().await?;
        let tx = client.transaction().await?;
        if cost > 0.0 {
            tx.execute("UPDATE ot.agents SET cost_usd = cost_usd + $2::float8::numeric WHERE id = $1", &[&self.id, &cost]).await?;
            if let Some(acc) = &k.account {
                tx.execute(
                    "INSERT INTO ot.account_spend (account, usd_total, turns) VALUES ($1, $2::float8::numeric, 0)
                     ON CONFLICT (account) DO UPDATE SET usd_total = ot.account_spend.usd_total + EXCLUDED.usd_total, updated_at = now()",
                    &[acc, &cost],
                )
                .await?;
            }
        }
        // Q6: record completed prompt-cache keepalives as lightweight kind='keepalive' rows in ot.turns + hourly rollup.
        if ok || cost > 0.0 || (inp + cr + cw + out_toks) > 0 {
            let err_note: Option<&str> = (!ok).then_some("keepalive did not succeed");
            tx.execute(
                "INSERT INTO ot.turns (agent_id, started_at, ended_at, cost_usd, cost_source, estimated, toks,
                        input_tokens, cache_read, cache_write, cache_ttl_s, ms, denials, killed, error,
                        account, api_key, model, provider, tier, account_lane, kind)
                 VALUES ($1, $2, now(), $3::float8::numeric, 'cli', false, $4,
                         $5, $6, $7, $8, $9, 0, false, $10,
                         $11, $12, $13, $14, $15, $16, 'keepalive')",
                &[
                    &self.id, &k.started_at, &cost, &out_toks,
                    &inp, &cr, &cw, &ttl_opt, &keepalive_ms, &err_note,
                    &k.account, &k.apikey, &k.model, &k.provider, &k.tier, &k.account_lane,
                ],
            )
            .await?;
            let pool = crate::agent_usage_history::account_pool_in(&self.engine.catalog, &k.provider, &k.tier);
            crate::agent_usage_history::record_hourly_in_tx(
                &tx,
                k.account_lane.as_deref(),
                &pool,
                k.started_at,
                Some(cost),
                true,
                inp,
                cr,
                cw,
                out_toks,
                keepalive_ms,
            )
            .await?;
        }
        let stamped = if ok {
            tx.execute(
                "UPDATE ot.agents SET extra = jsonb_set(extra, '{cache_keepalive_at}', to_jsonb($3::text)) WHERE id = $1 AND session_id = $2",
                &[&self.id, &k.session, &iso(Utc::now())],
            )
            .await?
        } else {
            0
        };
        tx.commit().await?;
        drop(client);
        if !ok {
            return Ok(());
        }
        if stamped == 1 && n("/cache_read_input_tokens") + n("/cache_creation_input_tokens") > 0 {
            // a read refreshes the entry it hit, at the tier it was written with
            let ttl = if n("/cache_creation/ephemeral_1h_input_tokens") > 0 {
                3600
            } else if n("/cache_creation/ephemeral_5m_input_tokens") > 0 {
                300
            } else {
                self.receipt.map(|r| r.1).unwrap_or(if k.apikey { 300 } else { 3600 })
            };
            self.receipt = Some((Utc::now(), ttl));
            self.sent_print = Some(k.print.clone());
            self.save_receipt().await;
            self.update_forecast().await;
        }
        self.changed(vec![Change::Agent(self.id)]);
        Ok(())
    }

    fn owns_process(&self, process: uuid::Uuid) -> bool {
        self.proc.as_ref().map(Proc::process) == Some(process)
    }

    async fn on_exit(&mut self, process: uuid::Uuid, reason: &str) -> Result<()> {
        if self.keepalive.as_ref().map(|k| k.process) == Some(process) {
            tracing::info!(agent = %self.name, %process, reason, "the keepalive CLI exited before its result");
            self.end_keepalive(KeepaliveEnd::Failed("the keepalive CLI exited before its result")).await;
            return Ok(());
        }
        if !self.owns_process(process) {
            tracing::info!(agent = self.id, %process, reason, "ignored exit from replaced CLI");
            return Ok(());
        }
        if let Some(t)=self.turn.as_mut(){t.shell_output.clear();}
        // its message calls are not being written any more (typing in Hubchat)
        self.typing_probe = None;
        crate::net::typing::stop_agent(&self.engine, self.id);
        // nor is one to the user, however the process ended (killed mid-call too)
        if self.to_user.clear() {
            self.publish();
        }
        self.engine.credential_bridge.revoke(self.id);
        let status = self.proc.as_mut().unwrap().exit_status(reason).await;
        let host = self.proc.as_ref().and_then(|p| p.host());
        let pid = self.proc.as_ref().map(|p| p.pid()).unwrap_or(0);
        if self.proc.as_ref().is_some_and(|p| p.is_acp() || p.is_agy_acp()) {
            // ACP EOF alone is not proof that its native server has stopped.
            self.close_proc().await;
        }
        self.proc = None;
        self.agy_login_stale = false;
        self.proc_skills = None;
        self.proc_print = None;
        self.proc_notes = None;
        self.unpark();
        self.bg_reset();
        self.claude_own = false;
        if let Err(e) = self.compact_close("interrupted", Value::Null).await {
            tracing::warn!(agent = %self.name, error = %format!("{e:#}"), "an open compaction row could not be closed");
        }
        self.orphans(&format!("the CLI exited: {reason}"));
        self.claude_lost(&format!("the CLI exited: {reason}")).await;
        self.muse_lost(&format!("the host exited: {reason}")).await;
        // A CLI in the user's session ends with that session: the user signed
        // out of it, or its sign-in helper stopped (another session of the
        // user may stay hosted). That is no failure of the agent: the turn
        // stops cleanly, its mail is kept as for any CLI that died (given back
        // when the CLI had produced nothing), and a new turn continues it at
        // once, woken as after an engine restart mid-turn and placed by the
        // turn-start rule: in Session 0, or another session that still has a
        // helper (docket option-to-run-the-background-engine-in-the-user-s;
        // the user, 2026-10-16 11:03Z). Windows ended the CLI, not this engine:
        // the kill record says so, with its exit status.
        let deliberate = self.turn.as_ref().is_some_and(|t| t.interrupted || t.killed) || self.stopping;
        let session_ended = may_be_session_end(host.is_some(), self.turn.is_some(), deliberate) && self.session_gone(host).await;
        if let Some(t) = self.turn.as_mut() {
            t.exited = true;
            t.session_ended = session_ended;
        }
        if self.turn.is_some() {
            let quiet = self.turn.as_ref().map(|t| t.interrupted || t.killed).unwrap_or(false);
            let msg = if session_ended {
                crate::codex_kills::session_ended(pid, &self.name, &status);
                tracing::info!(agent = %self.name, %process, pid, "the user's Windows session ended during the turn; a new turn continues it");
                Some(SESSION_ENDED.to_string())
            } else if quiet {
                None
            } else {
                Some(format!("the {} process exited during the turn ({status}; {reason})", catalog::provider_label(&self.provider)))
            };
            self.end_turn(msg, Value::Null).await?;
            if session_ended {
                if let Err(e) = crate::domain::runtime_notices::session_ended(&self.engine, self.org_id, self.id).await {
                    tracing::warn!(agent = %self.name, error = %format!("{e:#}"), "the session-end wake could not be sent");
                }
            }
        } else {
            // the next turn starts a CLI: the forecast weighs what it will read (org notes)
            self.update_forecast().await;
        }
        self.publish();
        Ok(())
    }

    /// The last wall whose own countdown set a freeze (3.x `last_wall`): it
    /// outlives the release and a completed turn drops it (`clear_runs`).
    async fn last_wall(&self) -> Value {
        let Ok(client) = self.engine.db.get().await else { return Value::Null };
        client
            .query_one("SELECT extra->'last_wall' FROM ot.agents WHERE id = $1", &[&self.id])
            .await
            .ok()
            .and_then(|r| r.get::<_, Option<Value>>(0))
            .unwrap_or(Value::Null)
    }

    async fn remember_wall(&self, wall: &Value) {
        let Ok(client) = self.engine.db.get().await else { return };
        if let Err(e) = client
            .execute("UPDATE ot.agents SET extra = jsonb_set(extra, '{last_wall}', $2) WHERE id = $1", &[&self.id, wall])
            .await
        {
            tracing::warn!(agent = %self.name, error = %format!("{e:#}"), "the usage-limit wall could not be kept");
        }
    }

    /// Coalesce token deltas into at most one private write per second per
    /// helper (`FLUSH_EVERY`). SQL changes no feed revision or parent's tool inputs.
    #[nolog]
    async fn flush_helpers(&mut self) {
        self.helper_due = None;
        if !self.helpers.values().any(|t| t.dirty) { return; }
        let client = match self.engine.db.get().await {
            Ok(client) => client,
            Err(_) => { self.helper_due = Some(Instant::now() + Duration::from_secs(1)); return; }
        };
        for ((seq, tool), transcript) in &mut self.helpers {
            if !transcript.dirty { continue; }
            let snapshot = transcript.snapshot();
            match client.execute(
                "UPDATE ot.convo SET tool_inputs = jsonb_set(tool_inputs, ARRAY[$3::text, 'helper_transcript'], $4::jsonb, true) WHERE agent_id = $1 AND seq = $2 AND tool_inputs ? $3::text",
                &[&self.id, seq, tool, &snapshot],
            ).await {
                Ok(_) => transcript.dirty = false,
                Err(_) => {
                    tracing::warn!(agent=self.id, seq, "helper transcript save failed; retrying");
                    self.helper_due = Some(Instant::now() + Duration::from_secs(1));
                }
            }
        }
    }

    /// Persist before take_turn discards the transient accumulators. Thinking
    /// is intentionally untouched; a retained reply is ordinary visible text.
    #[nolog]
    async fn retain_incomplete(&mut self) -> Result<()> {
        let Some(t)=self.turn.as_ref() else {return Ok(())};
        if t.agy_acp || t.acp {return self.retain_acp().await;}
        let key=t.draft_key.clone().unwrap_or_else(||super::incomplete_response::key("turn",&t.id.to_string()));
        let partial=t.incomplete_response(&now_iso());
        let Some(row)=partial else {return Ok(())};
        let client=self.engine.db.get().await?;
        if self.convo.incomplete(&client,&key).await?.is_none() {
            self.convo.append(&client,row).await.map_err(|_|anyhow!("unfinished response save failed"))?;
        }
        drop(client);
        if let Some(t)=self.turn.as_mut() {t.draft.clear();t.draft_order=None;}
        self.text_landed().await;
        Ok(())
    }

    #[nolog]
    async fn complete_retained(&mut self, harness: &str, native: &str, texts: &[String]) -> Result<Option<usize>> {
        if native.is_empty() || texts.is_empty() {return Ok(None)}
        let client=self.engine.db.get().await?;
        let found=self.convo.complete_incomplete(&client,&super::incomplete_response::key(harness,native),texts).await?;
        drop(client);
        // A late completion can belong to an older turn. Publish its committed
        // replacement without retiring the current turn's unrelated draft.
        if found.is_some() {self.stream("transcript",json!({}));}
        Ok(found)
    }

    /// Close the turn: mail settled, ledger written, slot freed.
    async fn end_turn(&mut self, mut error: Option<String>, res: Value) -> Result<()> {
        let refusal_at = Utc::now();
        boxed(|| self.settle_pending_opencode_mail()).await?;
        self.flush_helpers().await;
        self.helpers.retain(|_, helper| helper.dirty);
        // Process exits and interrupts do not necessarily carry an `agy`
        // result. Settle the outstanding hook handoff on every exit path.
        let agy_steer_unconsumed = match self.settle_agy_steer().await {
            Ok(unconsumed) => unconsumed,
            Err(e) => {
                tracing::warn!(agent = %self.name, error = %format!("{e:#}"), "mid-turn mail could not be settled");
                true
            }
        };
        let agy_acp_steer_unconsumed = match self.settle_agy_acp_steer().await {
            Ok(unconsumed) => unconsumed,
            Err(e) => {
                tracing::warn!(agent = %self.name, error = %format!("{e:#}"), "Antigravity ACP mid-turn steer could not be settled");
                true
            }
        };
        // the turn's message calls are over (typing in Hubchat)
        self.typing_probe = None;
        crate::net::typing::stop_agent(&self.engine, self.id);
        if self.to_user.clear() {
            self.publish();
        }
        self.finish_queued_interrupt();
        if self.retain_incomplete().await.is_err() {tracing::warn!(agent=self.id,"unfinished response could not be saved at turn end");}
        let Some(turn) = self.take_turn() else { return Ok(()) };
        if let Err(e) = self.count_turn_rows(&turn).await {
            tracing::warn!(agent = %self.name, error = %format!("{e:#}"), "the turn's token counts could not be written");
        }
        // the agent ended this turn itself and asked for a new one: exactly
        // one, as a turn is taken once; a halt takes its turn without this
        if turn.restart && !self.stopping {
            tracing::info!(agent = %self.name, "a new turn starts at once, as the agent asked when it ended its turn");
            if let Err(e) = crate::domain::runtime_notices::restart_asked(&self.engine, self.org_id, self.id, turn.restart_by.as_deref().filter(|by|*by!=self.name)).await {
                tracing::warn!(agent = %self.name, error = %format!("{e:#}"), "the restart wake could not be sent");
                self.record_interrupt("restart_failed",false,turn.restart_by.as_deref().unwrap_or(&self.name.clone()),
                    self.interrupt_boundary_kind(),Some("the restart wake could not be sent"));
                self.last_interrupt["turn_id"]=json!(turn.id);
                self.publish();
            }
        }
        // a compaction the turn ended before the harness reported its end
        if let Err(e) = self.compact_close("interrupted", Value::Null).await {
            tracing::warn!(agent = %self.name, error = %format!("{e:#}"), "an open compaction row could not be closed");
        }
        crate::runtime::watchdogs::activity(&self.engine, self.id, "turn_done");
        // background results settled during this turn: a turn the CLI starts
        // by itself right after it shows it did not take them
        if !self.bg_in_turn.is_empty() {
            self.bg_grace = Some(Instant::now() + BG_GRACE);
        }
        let codex = res["codex"].as_bool().unwrap_or(false);
        // A terminal process error may carry no result object. The admitted
        // provider still determines the usage shape and quota pool.
        let agy = turn.serving_provider == catalog::GOOGLE || res["agy"].as_bool().unwrap_or(false);
        let muse = turn.serving_provider == catalog::MUSE || res["muse"].as_bool().unwrap_or(false);
        if error.is_none() && codex {
            error = turn.codex_error.clone().filter(|_| !turn.interrupted);
        }
        if error.as_deref().is_some_and(prompt::input_length_refusal) {
            error = Some(match turn.input_shape {
                Some((bytes, chars, budget)) => format!("Input exceeds maximum length: opening input {bytes} UTF-8 bytes / {chars} characters; Orgtree budget {budget} bytes. No automatic retry."),
                None => "Input exceeds maximum length: input sizes unavailable for this non-mail turn. No automatic retry.".into(),
            });
        }
        // an Antigravity model this account cannot run says so plainly (Hydrogen is offered whether or not the
        // account has it, user 2026-11-13 m6258781910ea); what happened stays in brackets
        if agy && !turn.interrupted {
            if let (Some(e), Some(t)) = (error.as_deref(), self.engine.catalog.tier(&turn.serving_tier).filter(|t| !self.engine.catalog.antigravity_claude(&t.tier))) {
                let display = catalog::display_name(t, None).unwrap_or_else(|| t.tier.clone());
                if let Some(plain) = agyrt::unavailable_model_error(&display, &t.model, self.agy_model_listed(&turn), e) {
                    error = Some(plain);
                }
            }
        }
        let n = |u: &Value, k: &str| u.get(k).and_then(Value::as_i64).unwrap_or(0);
        let (input, cache_read, cache_write, output, ttl, occupancy, cost) = if turn.acp {
            let u = &turn.usage;
            (n(u,"input_tokens"),n(u,"cache_read_input_tokens"),n(u,"cache_creation_input_tokens"),n(u,"output_tokens"),0,n(u,"context_used") as i32,0.0)
        } else if agy {
            let u = &turn.usage;
            (n(u, "input"), n(u, "cached"), n(u, "cache_write"), n(u, "output"), 300, n(u, "last_prompt") as i32, u["cost"].as_f64().unwrap_or(0.0))
        } else if muse {
            // Muse publishes neither prices nor a cache lifetime: the cost is
            // unknown (never zero) and so is the TTL. Child runs' usage is
            // kept apart (`children`), as Muse keeps it out of the session's.
            let u = &turn.usage;
            if u["children"].is_object() {
                tracing::info!(agent = %self.name, turn = turn.id, children = %u["children"], "Muse child runs' own usage (not in the turn's)");
            }
            (n(u, "input"), n(u, "cache_read"), n(u, "cache_write"), n(u, "output"), 0, n(u, "last_prompt") as i32, 0.0)
        } else if codex {
            // Codex counts tokens for the whole thread: this turn is the difference
            let total = &turn.usage["total"];
            let last = &turn.usage["last"];
            let base = turn.usage_base.clone().unwrap_or_else(|| {
                let mut b = json!({});
                for k in ["inputTokens", "cachedInputTokens", "outputTokens", "cacheWriteInputTokens"] {
                    b[k] = json!((n(total, k) - n(last, k)).max(0));
                }
                b
            });
            let d = |k: &str| (n(total, k) - n(&base, k)).max(0);
            let (inp, cached, out) = (d("inputTokens"), d("cachedInputTokens").min(d("inputTokens")), d("outputTokens"));
            let tier = self.tier().await;
            let cost = self.engine.catalog.tier(&tier)
                .and_then(|t| t.prices())
                .or_else(|| crate::openrouter::prices(&self.engine, &tier))
                .map(|(pi, pc, po)| ((inp - cached) as f64 * pi + cached as f64 * pc + out as f64 * po) / 1e6)
                .unwrap_or(0.0);
            let occ = if n(last, "inputTokens") > 0 { n(last, "inputTokens") } else { n(total, "inputTokens") };
            (inp - cached, cached, d("cacheWriteInputTokens"), out, 1800, occ as i32, cost)
        } else {
            let usage = if res.get("usage").map(|u| u.is_object()).unwrap_or(false) { res["usage"].clone() } else { turn.usage.clone() };
            let ttl: i32 =
                if usage.pointer("/cache_creation/ephemeral_1h_input_tokens").and_then(Value::as_i64).unwrap_or(0) > 0 { 3600 } else { 300 };
            // the last model call's input is how full the context is
            let occupancy = (n(&turn.usage, "input_tokens")
                + n(&turn.usage, "cache_read_input_tokens")
                + n(&turn.usage, "cache_creation_input_tokens")) as i32;
            // the CLI's cost counter runs for the whole session
            let total = res.get("total_cost_usd").and_then(Value::as_f64);
            let cost = match total {
                Some(t) if t >= self.cost_seen => t - self.cost_seen,
                Some(t) => t,
                None => 0.0,
            };
            if let Some(t) = total {
                self.cost_seen = t;
            }
            (
                n(&usage, "input_tokens"),
                n(&usage, "cache_read_input_tokens"),
                n(&usage, "cache_creation_input_tokens"),
                n(&usage, "output_tokens"),
                ttl,
                occupancy,
                cost,
            )
        };
        // Single source of truth for per-turn cost & provenance (including Q7a: OpenRouter on OpenCode ACP).
        let serving_provider: String = if turn.serving_provider.is_empty() { self.provider.clone() } else { turn.serving_provider.clone() };
        let openrouter = serving_provider == catalog::OPENROUTER;
        let langserver = serving_provider == catalog::LANGSERVER;
        let or_prices = if openrouter && !codex {
            let tier = if turn.serving_tier.is_empty() { self.tier().await } else { turn.serving_tier.clone() };
            crate::openrouter::prices(&self.engine, &tier)
        } else {
            None
        };
        let resolved_cost = crate::agent_usage_history::resolve_turn_cost_in(
            &self.engine.catalog,
            &serving_provider,
            &turn.serving_tier,
            turn.acp,
            codex,
            agy,
            muse,
            cost,
            input,
            cache_read,
            cache_write,
            output,
            or_prices,
        );
        let cost = resolved_cost.cost_usd;
        let ms = res.get("duration_ms").and_then(Value::as_i64).unwrap_or(turn.started.elapsed().as_millis() as i64);
        let mut denials: Vec<Value> = res
            .get("permission_denials")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .map(|d| {
                        let tool = d["tool_name"].as_str().unwrap_or("").to_string();
                        json!({ "tool": tool, "arg": convo::tool_arg(&tool, &d["tool_input"]) })
                    })
                    .collect()
            })
            .unwrap_or_default();
        denials.extend(turn.denials.iter().cloned());
        let session = res.get("session_id").and_then(Value::as_str).map(str::to_string);
        // A Codex 429 that is only the request rate ("exceeded retry limit, last status: 429 Too Many
        // Requests", measured 2026-10-28 10:04Z) is no usage wall: it is retried in minutes (rate_limit.rs)
        // unless a window of the account is known to be exhausted (user mb1ca1568502c).
        let rate = match error.as_deref() {
            Some(e) if codex && !turn.interrupted && !turn.killed && !turn.session_ended && !prompt::input_length_refusal(e) => {
                let window_full = turn.limit_signal
                    || crate::usage::freeze_reading(&self.engine, &turn.serving_provider, turn.serving_account.as_deref())
                        .is_some_and(|reading| super::usage_reset::cached_reset_in(&self.engine.catalog, &turn.serving_provider, &turn.serving_tier, None,
                            &reading, chrono::DateTime::<Utc>::MIN_UTC, Utc::now()).is_some());
                super::rate_limit::rate_limited(e, &res["codex_error"], window_full)
            }
            _ => None,
        };
        // a usage limit freezes the agent (or moves it to another account)
        // The prior wall may lengthen, but never shorten, this new refusal.
        let prior_wall = match &error {
            Some(_) => self.last_wall().await,
            None => Value::Null,
        };
        let mut reset = error.as_deref().filter(|_| rate.is_none())
            .and_then(|e| super::usage_reset::reported(e, turn.rate_limit.as_ref(), &prior_wall, refusal_at));
        if muse {
            // Typed Muse quota resets remain authoritative. Its generic errors
            // keep their previous recovery path when no reset was reported.
            reset = match (turn.muse_quota.filter(|_| error.is_some()), reset) {
                (Some(until), parsed) => Some(super::usage_reset::Reset {
                    until: parsed.filter(|r| r.parsed).map(|r| r.until.max(until)).unwrap_or(until), wall: None, parsed: true }),
                (None, parsed) => parsed.filter(|r| r.parsed),
            };
        }
        if let Some(r) = reset.as_mut() {
            if let Some(reading) = crate::usage::freeze_reading(&self.engine, &turn.serving_provider, turn.serving_account.as_deref()) {
                if let Some(cached) = super::usage_reset::cached_reset_in(&self.engine.catalog, &turn.serving_provider, &turn.serving_tier,
                    super::usage_reset::window(turn.rate_limit.as_ref()), &reading, refusal_at, Utc::now()) {
                    r.until = r.until.max(cached);
                }
            }
            tracing::info!(agent = %self.name, until = %iso(r.until), parsed = r.parsed, "usage limit reset");
        }
        let (limit, wall) = reset.map(|r| (Some(r.until), r.wall)).unwrap_or((None, None));
        let mut freeze_rec: Option<Value> = None;
        // an opted-in agent may move to another account; that search reads
        // usage and runs after this turn is settled, off the actor (3.x: the
        // background scheduler moves frozen agents)
        let mut fall_back: Option<(String, Option<String>, String)> = None;
        if let Some(until) = limit {
            let ctx = self.load_ctx().await?;
            if ctx.fallback {
                fall_back = Some((ctx.tier.clone(), ctx.account.clone(), ctx.org_slug.clone()));
            }
            let mut rec = json!({
                "at": now_iso(), "until": iso(until), "error": gist(error.as_deref().unwrap_or(""), 300),
                "limit": true, "provenance": "observed", "account": turn.serving_account,
            });
            // Codex/Antigravity: the refused request goes out again at the wake
            if !turn.replay.is_empty() {
                rec["resume_texts"] = json!([turn.replay]);
            }
            freeze_rec = Some(rec);
            if let Some(w) = &wall {
                self.remember_wall(w).await;
            }
            error = None;
        }
        // Antigravity: a trailing transport/stream error or post-final
        // INVALID_ARGUMENT (400) after the latest delivered input already
        // finished cleanly (fresh `orgtree_status` done/idle after that input +
        // completed final answer after last tool with zero open responses +
        // zero open tools + no pending steer) is a soft end-of-turn.
        let mut soft_trailing_err: Option<String> = None;
        if let Some(e) = error.as_deref() {
            let is_auth_or_ctx = prompt::input_length_refusal(e)
                || native_context_full(&turn.serving_provider, e)
                || matches!(recovery::classify(e, &res, openrouter || langserver, false), Some(recovery::Class::Auth));
            if !is_auth_or_ctx && agyrt::is_soft_trailing_end(
                agy,
                turn.killed || turn.interrupted || turn.session_ended,
                limit.is_some(),
                turn.agy_active_tools.len(),
                turn.agy_open_responses.len() + turn.agy_text.len(),
                agy_steer_unconsumed || agy_acp_steer_unconsumed || turn.agy_steer.is_some() || turn.agy_acp_steer.is_some(),
                turn.agy_status_for_input.as_ref().map(|(s, _)| s.as_str()),
                turn.agy_final_text_after_tools,
                e,
            ) {
                tracing::warn!(
                    agent = %self.name,
                    turn = turn.id,
                    error = %e,
                    status = ?turn.agy_status_for_input.as_ref().map(|(s, _)| s.as_str()),
                    "Antigravity trailing error after completed turn classified as soft end-of-turn"
                );
                soft_trailing_err = error.take();
            }
        }
        // P34/P35 (3.x): a transient failure retries behind a connection
        // freeze; a rejected credential or repeated balance refusals park the
        // agent with no reset time. Classified failures skip the generic
        // stalled card; their own alerts follow below.
        let mut classified = false;
        let mut exhausted: Option<(i64, String)> = None;
        let mut parked: Option<&'static str> = None;
        let mut rate_frozen = false;
        // a turn the end of the user's session stopped is no failure (on_exit)
        if let (Some(e), false) = (error.as_deref(), turn.interrupted || turn.killed || turn.session_ended || freeze_rec.is_some()) {
            let died = turn.exited && turn.activity && res.is_null();
            let account = turn.serving_account.as_deref();
            // Muse classifies its own failures: a sign-in it needs, or one it
            // judges retryable; anything else reads as the other lanes do
            let class = if prompt::input_length_refusal(e) { None } else if let Some(r) = rate.clone() { Some(recovery::Class::Rate(r)) } else { match turn.muse_error.as_ref().filter(|_| muse) {
                Some((kind, _)) if kind == "authRequired" => Some(recovery::Class::Auth),
                Some((kind, true)) => Some(recovery::Class::Net(format!("Muse reported a retryable {kind} failure"))),
                _ => recovery::classify(e, &res, openrouter || langserver, died)
                    .or_else(|| (agy && agyrt::looks_like_agy_connection_failure(e))
                        .then(|| recovery::Class::Net("network interruption".into()))),
            } };
            match class {
                Some(recovery::Class::Net(kind)) => {
                    classified = true;
                    let run = recovery::bump(&self.engine, self.id, "net_fail_run").await?;
                    if run <= recovery::NET_RETRY_MAX {
                        freeze_rec = Some(recovery::connection_freeze(run, &kind, e, account));
                    } else if run == recovery::NET_RETRY_MAX + 1 {
                        exhausted = Some((run - 1, kind));
                    }
                }
                Some(recovery::Class::Rate(r)) => {
                    classified = true;
                    let run = recovery::bump(&self.engine, self.id, "rate_limit_run").await?;
                    if run <= super::rate_limit::RATE_RETRY_MAX {
                        // the Codex thread holds the request already: it is given again only when the turn had done nothing
                        let replay = Some(turn.replay.as_str()).filter(|_| !turn.activity);
                        freeze_rec = Some(super::rate_limit::freeze(run, &r, e, account, self.id, replay));
                        rate_frozen = true;
                    } else if run == super::rate_limit::RATE_RETRY_MAX + 1 {
                        exhausted = Some((run - 1, super::rate_limit::RATE_KIND.to_string()));
                    }
                }
                Some(recovery::Class::Auth) => {
                    classified = true;
                    freeze_rec = Some(recovery::auth_freeze(e, account, &self.provider));
                    parked = Some("auth");
                    if openrouter {
                        // the panel's "connected" must not outlive the refusal
                        crate::openrouter::key_refused(&self.engine);
                    }
                }
                Some(recovery::Class::Balance) => {
                    classified = true;
                    let run = recovery::bump(&self.engine, self.id, "balance_probe_run").await?;
                    let (rec, park) = recovery::balance_freeze(run, e, account);
                    freeze_rec = Some(rec);
                    if park {
                        parked = Some("balance");
                    }
                }
                None => {}
            }
        }
        // A language model server's window filled and the CLI could not compact the
        // conversation (live 2026-10-11: "Prompt is too long · automatic
        // compaction failed: summarization produced empty response"): the
        // agent goes on in a fresh session seeded with a handoff note, a few
        // times in a row at most (a completed turn starts the count again).
        let mut fresh: Option<i64> = None;
        if let (Some(e), true) = (error.as_deref(), langserver && !classified && freeze_rec.is_none() && !turn.interrupted && !turn.killed) {
            if !prompt::input_length_refusal(e) && recovery::context_full(e) {
                let run = recovery::bump(&self.engine, self.id, "ctx_reset_run").await?;
                if run <= recovery::CTX_RESET_MAX {
                    fresh = Some(run);
                    classified = true;
                }
            }
        }
        let native_full=error.as_deref().is_some_and(|e|native_context_full(&turn.serving_provider,e));
        let native_retry=if let (Some(e),true)=(error.as_deref(),
            !langserver && matches!(turn.serving_provider.as_str(),catalog::CLAUDE|catalog::OPENAI|catalog::GOOGLE)
            && !classified && freeze_rec.is_none() && !turn.interrupted && !turn.killed && !turn.session_ended
            && !turn.compact && !self.stopping) {
            if native_context_full(&turn.serving_provider,e) {
                boxed(|| super::context_reset::retry(&self.engine,self.org_id,self.id,turn.id,e)).await?
            } else {false}
        } else {false};
        // a recording the provider refused: on without it, not into the same refusal every turn
        let sound_retry = match (error.as_deref(), turn.codex_turn.as_deref()) {
            (Some(e), Some(failed)) if matches!(turn.serving_provider.as_str(), catalog::OPENAI | catalog::GOOGLE) && !native_retry && !classified && freeze_rec.is_none()
                && !turn.interrupted && !turn.killed && !turn.session_ended && !turn.compact && !self.stopping
                && (if turn.agy_acp { crate::runtime::attached_sound::agy_refusal(e, turn.sound, acp_silent(&turn)) }
                    else { turn.serving_provider == catalog::OPENAI && crate::runtime::attached_sound::refusal(e, turn.sound) }) => {
                let fork = match &self.proc {
                    Some(Proc::Codex(p)) if turn.sound => p.fork_before(failed).await.map_err(|e| {
                        tracing::warn!(agent = %self.name, error = %format!("{e:#}"), "the conversation could not go on without the refused recording; starting fresh");
                    }).ok(),
                    _ => None,
                };
                boxed(|| super::context_reset::sound_refused(&self.engine, self.org_id, self.id, turn.id, e, fork.as_deref())).await?
            }
            _ => false,
        };
        // either way the turn is tried again, in another session
        let retried = native_retry || sound_retry;
        if retried { classified=true; self.receipt=None; self.sent_print=None; self.reconfigured=true; }
        // Antigravity: bounded one-time automatic resume on a mid-turn
        // INVALID_ARGUMENT (code 400) or NOT_FOUND (code 404), mirroring
        // `plan_agy_tool_hang_resume`.
        // Excludes `input_length_refusal` and `is_soft_trailing_end` (already
        // cleared `error` above), closes the errored agy process gracefully
        // (with a durable forced-kill record if it must be killed), holds
        // project queue items/slots during the resume, and escalates terminally
        // on a second 400. Other lanes are untouched.
        let mut agy_400_auto_resume = false;
        let mut agy_400_repeat_stop = false;
        let mut agy_400_force_stall_notice = false;
        if let (Some(e), true) = (
            error.as_deref(),
            agy && !classified
                && freeze_rec.is_none()
                && !turn.interrupted
                && !turn.killed
                && !turn.session_ended
                && !turn.compact
                && !native_full
                && soft_trailing_err.is_none(),
        ) {
            if agyrt::is_agy_resumable_api_error(e) {
                let orig_err = e.to_string();
                let origin_turn_id = turn.agy_400_origin_turn.unwrap_or(turn.id);
                self.close_proc_with_reason(if agyrt::is_agy_not_found_404(e) {
                    "Antigravity mid-turn NOT_FOUND (404)"
                } else {
                    "Antigravity mid-turn INVALID_ARGUMENT (400)"
                }).await;
                let plan = boxed(|| {
                    recovery::plan_agy_400_resume(
                        self.stopping,
                        || recovery::agy_400_reserve(&self.engine, self.id, origin_turn_id, &orig_err),
                        || crate::domain::runtime_notices::agy_400_resume(&self.engine, self.org_id, self.id, origin_turn_id, &orig_err),
                        || crate::domain::runtime_notices::agy_400_resume_reconcile(&self.engine, self.org_id, self.id, origin_turn_id),
                    )
                }).await;
                match plan {
                    recovery::AgyHangResumePlan::Resumed => {
                        agy_400_auto_resume = true;
                        error = Some(format!("{orig_err}; queued one automatic resume"));
                        tracing::warn!(
                            agent = %self.name,
                            turn = turn.id,
                            origin_turn = origin_turn_id,
                            "Antigravity mid-turn 400; queued one automatic resume"
                        );
                    }
                    recovery::AgyHangResumePlan::AlreadyUsed => {
                        agy_400_repeat_stop = true;
                        error = Some(format!("{orig_err} (repeated after automatic resume; stopping without a third attempt)"));
                        tracing::warn!(
                            agent = %self.name,
                            turn = turn.id,
                            origin_turn = origin_turn_id,
                            "Antigravity mid-turn 400 repeated after automatic resume; escalating terminally"
                        );
                    }
                    recovery::AgyHangResumePlan::Stopping => {}
                    recovery::AgyHangResumePlan::Failed(reason) => {
                        agy_400_force_stall_notice = true;
                        tracing::warn!(
                            agent = %self.name,
                            turn = turn.id,
                            %reason,
                            "Antigravity mid-turn 400 automatic resume failed; reporting stall to superior"
                        );
                        error = Some(format!("{orig_err}; automatic resume failed ({reason})"));
                    }
                }
            }
        }
        // the CLI holds the prompt once it produced anything: settle the mail
        // as delivered; a turn that never started gives its mail back. A Codex
        // thread holds it once turn/start was accepted (3.x), so a provider
        // that keeps failing never re-sends a growing batch.
        let succeeded = error.is_none() && limit.is_none() && !turn.limit_signal
            && !turn.interrupted && !turn.killed && !turn.compact && !res.is_null();
        let requeue = error.is_some() && !turn.activity
            && (turn.codex_turn.is_none() || turn.agy_acp || error.as_deref().is_some_and(prompt::input_length_refusal));
        let mut client = self.engine.db.get().await?;
        if let Some(steer) = &turn.agy_steer {
            // A failed hook settlement is not delivery. Return these rows
            // before the bulk settlement, preserving their original IDs/order.
            if !steer.mail_ids.is_empty() {
                client.execute(
                    "UPDATE ot.mail SET state = 'pending', turn_id = NULL
                      WHERE id = ANY($1) AND turn_id = $2 AND state = 'delivering'",
                    &[&steer.mail_ids, &turn.id],
                ).await?;
            }
            if !steer.reaction_ids.is_empty() {
                let _ = crate::domain::reactions::release_claimed_notice_ids(&self.engine, turn.id, &steer.reaction_ids).await;
            }
        }
        if let Some(steer) = &turn.agy_acp_steer {
            // A failed ACP steer settlement is ambiguous (Rule 4 / Q6): return
            // before bulk settlement with `agy_acp_ambiguous = true`.
            if !steer.mail_ids.is_empty() {
                client.execute(
                    "UPDATE ot.mail SET state = 'pending', turn_id = NULL,
                            extra = extra || '{\"agy_acp_ambiguous\":true}'::jsonb
                      WHERE id = ANY($1) AND turn_id = $2 AND state = 'delivering'",
                    &[&steer.mail_ids, &turn.id],
                ).await?;
            }
            if !steer.reaction_ids.is_empty() {
                let _ = crate::domain::reactions::release_claimed_notice_ids(&self.engine, turn.id, &steer.reaction_ids).await;
            }
        }
        // Read BEFORE returning a failed opening prompt. Only genuinely new
        // waiting mail may drive a retry after an error; otherwise a broken
        // provider would spin forever on the same requeued opening message.
        self.followup_mail = client.query(
            "SELECT uid FROM ot.mail WHERE ((ot.mail.sender NOT LIKE '@org:%' AND ot.mail.sender NOT LIKE '@net:%' AND COALESCE(ot.mail.ev->>'variant','') <> 'runtime.external_unroutable' AND ot.mail.extra->>'transfer_failure' IS NULL) OR NOT EXISTS (SELECT 1 FROM ot.orgs inbox_org WHERE inbox_org.id=ot.mail.org_id AND inbox_org.settings->'org_inbox_enabled'='false'::jsonb)) AND recipient_agent_id = $1 AND state = 'pending'
              AND (NOT notice OR extra->>'input_budget_deferred'='true' OR extra->>'dnd_released'='true') ORDER BY id LIMIT 64", &[&self.id],
        ).await?.into_iter().map(|r| r.get(0)).collect();
        if requeue {
            client
                .execute(
                    "UPDATE ot.mail SET state = 'pending', turn_id = NULL WHERE turn_id = $1 AND state = 'delivering'
                      AND NOT EXISTS(SELECT 1 FROM ot.opencode_mail_batches b WHERE ot.mail.id=ANY(b.mail_ids))",
                    &[&turn.id],
                )
                .await?;
        } else {
            let delivered = crate::domain::mail::acknowledge_turn(&self.engine, &client, turn.id).await?;
            crate::runtime::watchdogs::events::mail_delivered(&self.engine, self.org_id, self.id, delivered);
        }
        // Account captured at admission: a rebind during the turn cannot move
        // this turn's spend, refusal, or successful recovery to another account.
        // Commit the turn completion and per-thread `our_active_at` marks in ONE
        // PostgreSQL transaction so a restart or write failure cannot leave a
        // completed binder/worker/holder turn without its durable thread mark (#6).
        let account_now = turn.serving_account.clone();
        let turn_lane = turn.account_lane.clone().or_else(|| {
            crate::agent_usage_history::canonical_lane(&self.engine, &serving_provider, &turn.serving_tier, account_now.as_deref())
        });
        let tx = client.transaction().await?;
        let turn_times: Option<(chrono::DateTime<chrono::Utc>, chrono::DateTime<chrono::Utc>)> = tx
            .query_opt(
                "UPDATE ot.turns SET ended_at = now(), cost_usd = $2::float8::numeric, toks = $3, input_tokens = $4,
                        cache_read = $5, cache_write = $6, cache_ttl_s = $7, ms = $8, denials = $9, killed = $10,
                        error = $11, model = coalesce($12, model), cost_source = $13, estimated = estimated OR $14,
                        provider = coalesce(provider, $15), tier = coalesce(tier, $16), account_lane = coalesce(account_lane, $17)
                  WHERE id = $1
                 RETURNING started_at, ended_at",
                &[
                    &turn.id, &cost, &output, &input, &cache_read, &cache_write, &(!muse && !turn.acp).then_some(ttl), &ms, &(denials.len() as i32),
                    &turn.killed, &error, &turn.model, &resolved_cost.cost_source,
                    // priced from a guess, not a published price (Hydrogen): the spend badge says "est."
                    &resolved_cost.estimated,
                    &serving_provider, &turn.serving_tier, &turn_lane,
                ],
            )
            .await?
            .map(|r| (r.get(0), r.get(1)));
        let thread_bumped = if let Some((started_at, ended_at)) = turn_times {
            let pool = crate::agent_usage_history::account_pool_in(&self.engine.catalog, &serving_provider, &turn.serving_tier);
            let cost_known = resolved_cost.cost_source != "unknown";
            crate::agent_usage_history::record_hourly_in_tx(
                &tx,
                turn_lane.as_deref(),
                &pool,
                started_at,
                cost_known.then_some(cost),
                cost_known,
                input,
                cache_read,
                cache_write,
                output,
                ms,
            )
            .await?;
            let multi = tx
                .query_opt("SELECT settings FROM ot.orgs WHERE id = $1", &[&self.org_id])
                .await?
                .map(|r| crate::feed::groups::effective_settings(&r.get::<_, Value>(0), &self.engine.settings.defaults())["org_inbox_multi_holder"].as_bool().unwrap_or(false))
                .unwrap_or(false);
            crate::domain::hub_threads::record_turn_end(&*tx, self.org_id, self.id, turn.id, started_at, ended_at, multi).await?
        } else {
            false
        };
        tx.commit().await?;
        if thread_bumped {
            crate::net::kick(&self.engine);
        }
        let tier_now = self.tier_of(&client).await;
        // a language model server's model has the window its server gives it (App
        // settings › Providers), which the user can change: always the latest
        let window = self.engine.catalog.tier(&tier_now).and_then(|t| t.context).map(|c| c as i32).or_else(|| {
            langserver
                .then(|| crate::langserver::route_of(&self.engine, &tier_now))
                .flatten()
                .map(|(_, m)| crate::langserver::context_of(&m) as i32)
        });
        let size = super::context_reset::size_write(occupancy, turn.compact, turn.cli_compacted, turn.post_compact_size, retried);
        let (occupancy, measured) = (size.occupancy, size.measured);
        let session=session.filter(|_|!retried);
        client
            .execute(
                "UPDATE ot.agents SET cost_usd = cost_usd + $2::float8::numeric,
                        cost_unknown = cost_unknown OR $12,
                        occupancy = CASE WHEN $3 THEN $4 ELSE occupancy END,
                        occupancy_est = CASE WHEN $3 THEN false WHEN $9 THEN true ELSE occupancy_est END,
                        compacted_unrun = CASE WHEN $9 THEN true WHEN $3 THEN false ELSE compacted_unrun END,
                        context_window = CASE WHEN $13 AND $5::int IS NOT NULL THEN $5 ELSE coalesce(context_window, $5) END,
                        session_id = coalesce($6, session_id), inflight_at = NULL, last_denials = $7,
                        last_error = $8,
                        frozen = coalesce($10, frozen),
                        extra = jsonb_set(extra, '{cost_seen}', to_jsonb($11::float8)),
                        row_version = row_version + 1
                  WHERE id = $1",
                &[
                    &self.id, &cost, &measured, &occupancy, &window, &session, &json!(denials), &error, &size.estimate,
                    &freeze_rec, &self.cost_seen,
                    &resolved_cost.mark_agent_cost_unknown,
                    &langserver,
                ],
            )
            .await?;
        if let Some(acc) = &account_now {
            if cost > 0.0 {
                let _ = client
                    .execute(
                        "INSERT INTO ot.account_spend (account, usd_total, turns) VALUES ($1, $2::float8::numeric, 1)
                         ON CONFLICT (account) DO UPDATE SET usd_total = ot.account_spend.usd_total + EXCLUDED.usd_total,
                                turns = ot.account_spend.turns + 1, updated_at = now()",
                        &[acc, &cost],
                    )
                    .await;
            }
            if let Some(until) = limit {
                let win = super::usage_reset::window(turn.rate_limit.as_ref()).map(str::to_string);
                let pool = if agy {
                    format!("agy:{}", self.engine.catalog.antigravity_pool(&turn.serving_tier))
                } else if muse {
                    catalog::muse_pool(&turn.serving_tier)
                } else { "default".to_string() };
                let _ = client
                    .execute(
                        "INSERT INTO ot.account_marks (account, pool, until, provenance, win) VALUES ($1, $4, $2, 'observed', $3)
                         ON CONFLICT (account, pool) DO UPDATE SET until = EXCLUDED.until, win = EXCLUDED.win, at = now()",
                        &[acc, &until, &win, &pool],
                    )
                    .await;
            }
        }
        let agy_door: Option<String> = if agy && error.is_some() {
            let base = turn.agy_stuck_tool.as_ref()
                .map(|(name, since, _)| format!("stuck in tool {name} since {}", iso(*since)))
                .unwrap_or_else(|| "turn".to_string());
            let status_note = turn.status_reported.as_ref()
                .map(|(s, at)| format!("last status: {s} at {}", iso(*at)));
            Some(match status_note {
                Some(s) => format!("{base}; {s}"),
                None => base,
            })
        } else {
            None
        };
        if turn.session_ended {
            let row = json!({ "role": "system", "text": SESSION_ENDED_ROW, "ts": now_iso(), "kind": "session", "tokens": token_counts::not_counted(token_counts::NOT_SENT) });
            let _ = self.convo.append(&client, row).await;
        } else if let Some(e) = &soft_trailing_err {
            let row = json!({
                "role": "system",
                "text": format!("Trailing Antigravity error after completed turn (soft end-of-turn): {e}"),
                "ts": now_iso(),
                "kind": "session",
                "tokens": token_counts::not_counted(token_counts::NOT_SENT),
            });
            let _ = self.convo.append(&client, row).await;
        } else if retried {
            let why = if sound_retry { "The provider refused a recording given as sound. The agent goes on without it and gets the file instead.".into() }
                else { format!("Turn {} exceeded its context; one recovery attempt is queued.",turn.id) };
            let row=json!({"role":"system","kind":"error","ts":now_iso(),"tokens":token_counts::not_counted(token_counts::NOT_SENT),"text":why});
            let _=self.convo.append(&client,row).await;
        } else if let Some(e) = &error {
            let door_field = agy_door.as_deref().unwrap_or("turn");
            let ev = crate::events::typed("runtime.turn_failed_terminal", "@system",
                json!({"kind":"session","org":self.org.slug,"node":self.name,"session_id":session.clone().unwrap_or_default()}),
                json!({"door":door_field,"err":e}));
            let row = json!({ "role": "system", "text": format!("The turn ended with an error: {e}"), "ts": now_iso(), "kind": "error", "ev":ev, "tokens": token_counts::not_counted(token_counts::NOT_SENT) });
            let _ = self.convo.append(&client, row).await;
        }
        drop(client);
        self.note_state(Some(Utc::now())).await;
        if let Some(run) = fresh {
            if let Err(e) = self.fresh_after_full(run).await {
                tracing::warn!(agent = %self.name, error = %format!("{e:#}"), "no fresh session after the context filled");
            }
        }
        if !retried && (cache_read > 0 || cache_write > 0) {
            self.receipt = Some((Utc::now(), ttl as i64));
            self.save_receipt().await;
        }
        // Some harnesses name a new session only in their result. Complete
        // that initial namespace without replacing an already-recorded one.
        if let Err(error) = self.complete_next_turn_namespace().await {
            tracing::warn!(agent=self.id, %error, "next-turn session evidence could not be completed");
        }
        if !turn.interrupted && !turn.session_ended && !classified && !turn.agy_hung_auto_resume && !agy_400_auto_resume {
            // 3.x `hard_fail_run`: a run of terminal failures, a turn the idle
            // or time limit killed included, is told once; cleared by a completed
            // turn or a deliberate wake (recovery::forget_hard_fail).
            let tell = match (&error, &freeze_rec) {
                (Some(e), None) => recovery::bump(&self.engine, self.id, "hard_fail_run").await
                    .map(|run| run == 1 || turn.agy_force_stall_notice || agy_400_force_stall_notice || prompt::input_length_refusal(e))
                    .unwrap_or(true),
                _ => true,
            };
            if let Err(e) = crate::domain::runtime_notices::end_turn(&self.engine, self.org_id, self.id, error.as_deref(), freeze_rec.as_ref(), agy_door.as_deref(), tell).await {
                tracing::warn!(agent = self.id, error = %format!("{e:#}"), "typed turn outcome could not be sent");
            }
        }
        if succeeded {
            if let Err(e) = recovery::clear_runs(&self.engine, self.id).await {
                tracing::warn!(agent = self.id, error = %format!("{e:#}"), "failure runs could not be cleared");
            }
        }
        if let Some((run, kind)) = &exhausted {
            recovery::retry_exhausted(&self.engine, self.org_id, self.id, *run, error.as_deref().unwrap_or(""), kind).await;
        }
        if let Some(kind) = parked {
            recovery::parked(&self.engine, self.org_id, self.id, kind, error.as_deref().unwrap_or("")).await;
        }
        self.apply_pending_config().await?;
        if let Some(until)=limit {
            use crate::runtime::watchdogs::events as usage_events;
            let account=account_now.clone().unwrap_or_else(||crate::org_accounts::primary(&turn.serving_provider));
            let payload=json!({"agent_id":self.id,"account":account,
                "window":super::usage_reset::window(turn.rate_limit.as_ref()),"old_percent":null,"new_percent":null,
                "threshold_percent":null,"resets_at":iso(until),"observed_at":iso(Utc::now())});
            usage_events::emit(&self.engine,usage_events::event("usage.refused",usage_events::Scope::Agent(self.org_id,self.id),payload.clone()));
            if freeze_rec.is_some(){usage_events::emit(&self.engine,usage_events::event("usage.frozen",usage_events::Scope::Agent(self.org_id,self.id),payload));}
        }
        if (error.is_some() && !turn.session_ended) || limit.is_some() {
            crate::runtime::watchdogs::events::emit(&self.engine,crate::runtime::watchdogs::events::event(
                if limit.is_some(){"turn.limited"}else{"turn.failed"},
                crate::runtime::watchdogs::events::Scope::Agent(self.org_id,self.id),json!({"agent_id":self.id})));
        }
        self.last_error = if turn.session_ended { None } else { error.clone() };
        self.mcp.last_turn_count = self.mcp.count;
        self.slot = None;
        self.activity = None;
        self.idle_since = Instant::now();
        if succeeded {
            if let Some(account) = turn.serving_account.as_deref() {
                crate::account_marks::success(&self.engine, account, &turn.serving_provider, &turn.serving_tier, turn.admitted_at).await;
            }
        }
        if limit.is_some() {
            // the account changes or the agent sleeps: either way this process is done
            self.close_proc().await;
            let _ = self.engine.accounts.reload(&self.engine).await;
            crate::accounts::publish(&self.engine);
        } else if retried || soft_trailing_err.is_some() {
            self.close_proc().await;
        } else if self.reconfigured {
            self.replace_idle_process().await;
        } else if self.engine.settings.keep_warm() && self.proc.is_some() {
            self.park();
        } else if self.proc.is_some() && self.bg_pending() {
            // warming off: background work keeps the process open until it is over
            self.hold();
        } else {
            self.close_proc().await;
        }
        if succeeded {
            if let Err(error)=boxed(|| self.size_reset("after_turn",turn.cli_compacted)).await {
                tracing::warn!(agent=self.id,stage="after_turn",reason="reset_failed",%error,"context size compaction skipped");
            }
        } else {
            tracing::info!(agent=self.id,stage="after_turn",reason="turn_not_completed",native_retry,"context size compaction skipped");
        }
        self.update_forecast().await;
        self.publish();
        let mut ch = vec![
            Change::Mailbox(self.id),
            Change::History(self.id),
            Change::Credits,
            Change::Pulse { node: self.name.clone(), event: "turn_done", extra: None },
        ];
        if freeze_rec.is_some() {
            ch.push(Change::Pulse { node: self.name.clone(), event: "frozen", extra: None });
        }
        if cache_read > 0 || cache_write > 0 {
            // the record's stored forecast follows the new receipt
            ch.push(Change::Agent(self.id));
        }
        if let Ok(client)=self.engine.db.get().await {
            if let Err(error)=crate::domain::dnd::notify(&self.engine,&client,self.org_id,self.id).await {
                tracing::warn!(agent=self.id,%error,"DND release status could not be refreshed");
            }
        }
        self.changed(ch);
        // A turn that died (anything but a manual interrupt or the agent ending it
        // itself) gives back the project slots and un-acked jobs it held, at once;
        // its next turn is told what went (domain/holdings.rs; user 2026-10-27 16:18Z)
        let ending = crate::domain::holdings::Ending {
            interrupted: turn.interrupted, compact: turn.compact, session_ended: turn.session_ended,
            error: error.as_deref(), limited: limit.is_some(), frozen: freeze_rec.is_some(),
            rate_limited: rate_frozen, auto_resuming: agy_400_auto_resume,
        };
        if let Some(death) = crate::domain::holdings::died(&ending) {
            if let Err(e) = boxed(|| crate::domain::holdings::release_after_death(&self.engine, self.org_id, self.id, &self.name, &death)).await {
                tracing::warn!(agent = %self.name, error = %format!("{e:#}"), "giving back a dead turn's project holdings failed");
            }
        }
        // a listener's turn ended still holding an un-acked project job (ack mode): one reminder
        // turn right away (project setting, on by default); a failed, limited or frozen turn
        // and an interrupt are not "ended its turn"
        if !turn.interrupted && !turn.killed && !turn.compact && !turn.session_ended && error.is_none() && limit.is_none() && freeze_rec.is_none() {
            let (engine, org_id, id, name) = (self.engine.clone(), self.org_id, self.id, self.name.clone());
            tokio::spawn(async move {
                if let Err(e) = crate::domain::projects::remind_unfinished(&engine, org_id, id, &name).await {
                    tracing::warn!(agent = %name, error = %format!("{e:#}"), "the unfinished-job reminder could not be sent");
                }
            });
        }
        if let Some(rec) = &freeze_rec {
            freeze::schedule(&self.engine, self.org_id, self.id, &self.name, rec);
            if let Some((tier, account, org_slug)) = fall_back {
                let engine = self.engine.clone();
                let (org_id, id) = (self.org_id, self.id);
                // continue_on messages this actor; run it off the actor's own loop
                let span = crate::trace::request_from(&self.client, crate::trace::current_rq().as_deref());
                tokio::spawn(tracing::Instrument::instrument(async move {
                    freeze::fall_back(&engine, org_id, id, &tier, account.as_deref(), &org_slug).await;
                }, span));
            }
            return Ok(());
        }
        let agy_repeat_hang_stop = turn.agy_stuck_tool.is_some() && !turn.agy_hung_auto_resume;
        if retried || agy_400_auto_resume || error.is_none() || (!agy_repeat_hang_stop && !agy_400_repeat_stop && !native_full && !self.followup_mail.is_empty() && !error.as_deref().is_some_and(prompt::input_length_refusal)) {
            // All lanes share normal halt/freeze/killswitch and slot admission.
            // Confirmed boundary mail is no longer pending, so is not replayed.
            self.on_wake().await?;
        }
        Ok(())
    }

    async fn apply_pending_config(&mut self) -> Result<()> {
        use crate::domain::ops::{apply_pending, Boundary};
        let mut found = apply_pending(&self.engine, &self.org, self.id).await?;
        // a turn on record while this actor runs none is stale: close it,
        // then the queue applies (decision 62)
        if found == Boundary::Busy && self.turn.is_none() && self.close_stale_turns().await? {
            found = apply_pending(&self.engine, &self.org, self.id).await?;
        }
        if found == Boundary::Applied {
            self.reconfigured = self.proc.is_some();
        }
        Ok(())
    }

    /// This actor runs no turn, yet one is on record: a turn cut without
    /// settling (a retire before decision 62, a lost actor, a failed write).
    /// Close it as a restart would, so `busy` stops holding the queue back.
    /// True when anything was closed.
    async fn close_stale_turns(&mut self) -> Result<bool> {
        let client = self.engine.db.get().await?;
        let open: Vec<i64> = client
            .query("SELECT id FROM ot.turns WHERE agent_id = $1 AND ended_at IS NULL ORDER BY id LIMIT 16", &[&self.id])
            .await?
            .iter()
            .map(|r| r.get(0))
            .collect();
        if !open.is_empty() {boxed(|| self.settle_pending_opencode_mail()).await?;}
        crate::domain::mail::recover_turns(&self.engine, &client, &open).await?;
        let ended = client
            .execute(
                "UPDATE ot.turns SET ended_at = now(), killed = true,
                        error = coalesce(error, 'no running turn owned this record; its agent closed it')
                  WHERE id = ANY($1) AND ended_at IS NULL",
                &[&open],
            )
            .await?;
        let inflight = client
            .execute(
                "UPDATE ot.agents SET inflight_at = NULL, row_version = row_version + 1 WHERE id = $1 AND inflight_at IS NOT NULL",
                &[&self.id],
            )
            .await?;
        drop(client);
        if !open.is_empty() || inflight > 0 {
            tracing::warn!(agent = %self.name, turns = ?open, ended, inflight = inflight > 0, "a turn on record that no running turn owns: closing it");
            self.changed(vec![Change::Mailbox(self.id), Change::Agent(self.id)]);
        }
        Ok(ended > 0 || inflight > 0)
    }

    /// A turn cut because its seat stopped while the engine runs on (retire,
    /// dissolve, delete): its mail is settled as a restart would settle it
    /// and the record is closed as killed (decision 62).
    async fn settle_cut_turn(&self, turn: i64) {
        let Ok(client) = self.engine.db.get().await else { return };
        if let Err(e) = crate::domain::mail::recover_turns(&self.engine, &client, &[turn]).await {
            tracing::warn!(agent = %self.name, error = %format!("{e:#}"), "a cut turn's mail could not be settled");
        }
        let _ = client
            .execute(
                "UPDATE ot.turns SET ended_at = now(), killed = true,
                        error = coalesce(error, 'the turn was cut: its agent was retired or deleted')
                  WHERE id = $1 AND ended_at IS NULL",
                &[&turn],
            )
            .await;
        let _ = client
            .execute(
                "UPDATE ot.agents SET inflight_at = NULL, row_version = row_version + 1 WHERE id = $1 AND inflight_at IS NOT NULL",
                &[&self.id],
            )
            .await;
        drop(client);
        self.changed(vec![Change::Mailbox(self.id)]);
    }

    /// Admission was held for configuration or pending session placement: try again after
    /// ADMIT_RETRY_FIRST, doubling to ADMIT_RETRY_MAX while refusals repeat.
    fn retry_admission(&mut self) {
        let delay = ADMIT_RETRY_FIRST.saturating_mul(1 << self.admit_refusals.min(8)).min(ADMIT_RETRY_MAX);
        self.admit_refusals = self.admit_refusals.saturating_add(1);
        self.admit_retry = Some(Instant::now() + delay);
        if self.admit_refusals > 2 {
            tracing::warn!(agent = %self.name, refusals = self.admit_refusals, retry_ms = delay.as_millis() as u64,
                "admission keeps being held; retrying on a backoff");
        }
    }

    async fn tier_of(&self, client: &tokio_postgres::Client) -> String {
        client
            .query_one("SELECT tier FROM ot.agents WHERE id = $1", &[&self.id])
            .await
            .map(|r| r.get(0))
            .unwrap_or_default()
    }

    async fn halt(&mut self) -> Result<Value> {
        let at = now_iso();
        self.cancel_warm();
        if self.waiting_since.take().is_some() {
            self.engine.sched.cancel(self.id);
        }
        if let Some(t) = self.turn.as_mut() {
            t.interrupted = true;
            t.shell_output.clear();
            t.killed = true;
        }
        self.kill_proc().await;
        if let Err(e) = self.settle_agy_acp_steer().await {
            tracing::warn!(agent = %self.name, error = %format!("{e:#}"), "Antigravity ACP mid-turn steer could not be settled during halt");
        }
        if self.retain_incomplete().await.is_err() {tracing::warn!(agent=self.id,"unfinished response could not be saved during halt");}
        if let Some(t) = self.take_turn() {
            self.return_mail(t.id, !t.activity).await;
            if let Ok(client) = self.engine.db.get().await {
                let _ = client.execute("UPDATE ot.turns SET ended_at = now(), killed = true WHERE id = $1", &[&t.id]).await;
            }
            self.slot = None;
        }
        let client = self.engine.db.get().await?;
        client
            .execute(
                "UPDATE ot.agents SET halt = $2, inflight_at = NULL, row_version = row_version + 1 WHERE id = $1",
                &[&self.id, &json!({ "phase": "halted", "requested_at": at, "at": at, "by": "@user" })],
            )
            .await?;
        drop(client);
        self.note_state(Some(Utc::now())).await;
        self.activity = None;
        self.publish();
        self.changed(vec![
            Change::Mailbox(self.id),
            Change::Pulse { node: self.name.clone(), event: "turn_done", extra: None },
        ]);
        crate::runtime::watchdogs::events::emit(&self.engine,crate::runtime::watchdogs::events::event("agent.halted",crate::runtime::watchdogs::events::Scope::Agent(self.org_id,self.id),json!({"agent_id":self.id})));
        Ok(json!({ "halted": true, "settled": true, "status": "halted" }))
    }

    // Actor impl supplies #[logged] to each method; do not annotate twice.
    async fn compact_from_agent(&mut self, caller: &Caller) -> Result<Value> {
        crate::tools::compaction::authorize_id(&self.engine, caller, self.id).await?;
        let cap = crate::domain::compaction::node_capability(&self.engine, self.id).await?;
        if cap["supported"] != true { return Ok(cap); }
        self.cancel_keepalive().await;
        let result = self.command("/compact", crate::domain::compaction::CommandOrigin::Agent).await?;
        Ok(crate::domain::compaction::normal_compact_admission(&cap, result))
    }

    /// A slash command as its own turn, retaining its user or agent origin.
    async fn command(&mut self, text: &str, origin: crate::domain::compaction::CommandOrigin) -> Result<Value> {
        let result = self.command_inner(text).await?;
        if origin.establishes_user_contact() && result["started"].as_bool().unwrap_or(false) {
            // All admitted user commands, including compact on any supported harness.
            // Provider admission cannot join the DB transaction; the grant and notices do.
            if let Err(e) = crate::domain::runtime_notices::deep_reach(&self.engine,self.org_id,self.id,text,true).await {
                tracing::warn!(agent=self.id,error=%format!("{e:#}"),"command audience and notice could not be stored");
            }
        }
        Ok(result)
    }

    async fn command_inner(&mut self, text: &str) -> Result<Value> {
        let admitted_at = Utc::now();
        if self.turn.is_some() {
            return Ok(json!({ "started": false, "reason": "a turn is running; wait for it or interrupt it" }));
        }
        let compact = text.trim() == "/compact" || text.trim().starts_with("/compact ");
        let ctx = self.load_ctx().await?;
        if ctx.provider == catalog::MUSE {
            return self.muse_command(&ctx, compact).await;
        }
        if ctx.provider == catalog::GOOGLE {
            return self.agy_acp_command(&ctx, text, compact, admitted_at).await;
        }
        let claude_code = crate::domain::compaction::normal_compact_supported(&ctx.provider,ctx.harness.as_deref());
        if !claude_code {
            let reason=if compact {
                crate::domain::compaction::normal_compact_capability(&ctx.provider,ctx.harness.as_deref())["reason"].clone()
            } else {json!("slash commands are Claude Code's; compact this agent with cheap compact instead")};
            return Ok(json!({ "supported": false, "started": false, "reason": reason }));
        }
        if ctx.state != "live" || ctx.halted || ctx.killswitch {
            return Ok(json!({ "started": false, "reason": "this agent is not running (retired, halted or stopped)" }));
        }
        if compact && ctx.session_id.is_none() {
            return Ok(json!({ "started": false, "reason": "this agent has no conversation to compact yet" }));
        }
        self.ensure_proc(&ctx).await?;
        let sent = match self.proc.as_ref() {
            Some(Proc::Claude(p)) => p.send_user(text, Vec::new()),
            _ => false,
        };
        if !sent {
            return Ok(json!({ "started": false, "reason": "the process could not be reached" }));
        }
        let cmd_lane = crate::agent_usage_history::canonical_lane(&self.engine, &ctx.provider, &ctx.tier, ctx.account.as_deref());
        let client = self.engine.db.get().await?;
        let turn_id: i64 = client
            .query_one(
                "INSERT INTO ot.turns (agent_id, started_at, sent_at, account, model, provider, tier, account_lane, kind)
                 VALUES ($1, now(), now(), $2, $3, $4, $5, $6, 'turn') RETURNING id",
                &[&self.id, &ctx.account, &ctx.model, &ctx.provider, &ctx.tier, &cmd_lane],
            )
            .await?
            .get(0);
        drop(client);
        let mut turn = Turn::new(turn_id, compact);
        turn.admitted_at = admitted_at;
        turn.serving_account = self.serving_account_of(&ctx);
        turn.account_lane = cmd_lane;
        turn.serving_provider = ctx.provider.clone();
        turn.activity = true;
        turn.serving_tier = ctx.tier.clone();
        self.begin_turn(turn);
        self.note_state(Some(admitted_at)).await;
        self.activity = Some((if compact { "compacting" } else { "thinking" }.into(), None));
        if !compact {
            let client = self.engine.db.get().await?;
            let row = json!({ "role": "user", "text": text, "ts": now_iso(), "command": true, "tokens": token_counts::not_counted(token_counts::CLI_COMMAND) });
            self.convo.append(&client, row).await?;
        }
        self.publish();
        self.stream("text", json!({}));
        Ok(json!({ "started": true }))
    }

    /// A Muse agent's command: only `/compact`, which Muse runs on the session
    /// itself (`session/compact`, admission only; the compaction item reports
    /// its end). Other slash commands are Claude Code's.
    async fn muse_command(&mut self, ctx: &Ctx, compact: bool) -> Result<Value> {
        if !compact {
            return Ok(json!({ "started": false, "reason": "a Muse agent takes /compact only; other slash commands are Claude Code's" }));
        }
        if ctx.state != "live" || ctx.halted || ctx.killswitch {
            return Ok(json!({ "started": false, "reason": "this agent is not running (retired, halted or stopped)" }));
        }
        if ctx.session_id.is_none() {
            return Ok(json!({ "started": false, "reason": "this agent has no conversation to compact yet" }));
        }
        self.ensure_proc(ctx).await?;
        let admitted = match self.proc.as_ref() {
            Some(Proc::Muse(p)) => p.compact().await,
            _ => return Ok(json!({ "started": false, "reason": "the process could not be reached" })),
        };
        match admitted {
            Ok(_) => {
                self.park();
                self.publish();
                Ok(json!({ "started": true }))
            }
            Err(e) => Ok(json!({ "started": false, "reason": format!("Muse refused the compaction: {e:#}") })),
        }
    }

    // ------------------------------------------------------------ publish

    #[nolog]
    fn live_view(&self) -> LiveView {
        let mut transient = Vec::new();
        if let Some(t) = &self.turn {
            transient.extend(t.tool_writing.active(t.id));
            if !t.draft.is_empty() {
                transient.push(json!({ "event_id": format!("draft-{}", t.id), "role": "assistant", "kind": "draft", "text": t.draft, "stream_order": t.draft_order }));
            }
            if !t.thinking.is_empty() {
                transient.push(json!({ "event_id": format!("think-{}", t.id), "role": "assistant", "kind": "thinking", "text": t.thinking, "stream_order": t.thinking_order }));
            }
        }
        transient.sort_by_key(|row| row["stream_order"].as_u64().unwrap_or(0));
        LiveView {
            busy: self.turn.is_some(),
            turn_started_at: self.turn.as_ref().map(|t| iso(t.admitted_at)),
            turn_activity: self.turn.as_ref().map(|t| t.activity).unwrap_or(false),
            draft_epoch: format!("{}:{}", self.born, self.text_frames),
            init: self.init.clone(),
            last_error: self.last_error.clone(),
            transient,
            mcp_waiting: self.mcp.waiting,
            mcp_state: self.mcp.state.clone(),
            mcp_reason: self.mcp.reason.clone(),
            context: self.turn.as_ref().and_then(|t|t.context_live.published),
            tool_tokens: self.turn.as_ref().map(|t|t.token_metrics.counts.values().cloned().collect()).unwrap_or_default(),
            shell_output: self.turn.as_ref().map(|t|t.shell_output.frame(&iso(t.admitted_at))).unwrap_or(Value::Null),
        }
    }

    #[nolog]
    fn runtime_value(&self) -> Value {
        let busy = self.turn.is_some();
        let compacting = self.turn.as_ref().map(|t| t.compact).unwrap_or(false);
        let (phase, tool) = match (&self.activity, busy) {
            (Some((p, t)), true) => (p.clone(), t.clone()),
            (_, true) => ("thinking".to_string(), None),
            _ => ("idle".to_string(), None),
        };
        let mut activity = json!({ "phase": phase });
        if let Some(t) = tool {
            activity["tool"] = json!(t);
        }
        let queued_for_slot = self.waiting_since.filter(|_|
            self.engine.sched.held.load(std::sync::atomic::Ordering::SeqCst)
                >= self.engine.sched.limit.load(std::sync::atomic::Ordering::SeqCst)
        ).map(|since| {
            json!({ "since": since.timestamp(),
                    "limit": self.engine.sched.limit.load(std::sync::atomic::Ordering::SeqCst),
                    "waiting": self.engine.sched.waiting.load(std::sync::atomic::Ordering::SeqCst) })
        });
        let live = self.proc.is_some();
        let mut value = json!({
            "busy": busy,
            // admitted with a turn slot, the turn not begun: start_turn claims the
            // mail (inflight_at), waits for the helper, starts the CLI and builds the
            // ORG STATE before begin_turn; the chart must not read that as a dead turn
            "starting": !busy && self.slot.is_some(),
            "interrupt": self.last_interrupt,
            // the running turn's admission: a tool call that started before it
            // belongs to an earlier turn and is never timed live again
            "turn_started_at": self.turn.as_ref().map(|t| iso(t.admitted_at)),
            "effort_current": if busy { self.proc_effort.clone() } else { None },
            "pending_effort": if busy { self.pending_effort.clone() } else { None },
            "fast_mode_current": self.turn.as_ref().and_then(|t| t.fast_mode),
            "waiting": self.waiting_since.is_some(),
            "loading_model": self.loading,
            "queued_for_slot": queued_for_slot,
            "responding": busy,
            "phase": if compacting { json!("compacting") } else if busy { json!("responding") } else { Value::Null },
            "ran_as": Value::Null,
            "codex_route": Value::Null,
            "queued": 0,
            "proc_warm": live && !busy,
            "cache_keepalive": self.keepalive.is_some(),
            "proc_live": live,
            // kept open only for its background work (outside the idle cap)
            "proc_held": self.held,
            "proc_relaunch": self.reconfigured && live,
            "proc_relaunch_reason": if self.reconfigured && live { json!("settings changed; the next turn starts a fresh process") } else { Value::Null },
            "proc_paused": false,
            "proc_control_enabled": !busy,
            "proc_control_action": if live { "stop" } else { "start" },
            "proc_control_reason": if busy { json!("a turn is running") } else { Value::Null },
            "mcp_tool_count": self.mcp.count,
            "last_turn_mcp_tool_count": self.mcp.last_turn_count,
            "mcp_tool_count_provider": self.provider,
            "mcp_tool_count_source": if self.mcp.count.is_some() { json!("init") } else { Value::Null },
            "mcp_tool_count_reason": Value::Null,
            "mcp_readiness_waiting": self.mcp.waiting,
            "mcp_readiness_state": self.mcp.state,
            "mcp_readiness_reason": self.mcp.reason,
            "tasks": self.tasks.counts().0,
            "bg_tasks": self.tasks.counts().1 + self.muse_bg.len(),
            "helper_count": self.live_helpers.count(),
            "last_error": self.last_error,
            "sign_in_wait": self.sign_in_wait.as_ref().filter(|_| !crate::vault_gate::now(&self.engine).agents_may_read()),
            "harness_wait": self.harness_wait.as_ref()
                .filter(|w| **w != Waiting::OPENCODE || opencode_check::held(&self.engine.providers.state.load()))
                .map(|w| json!({ "harness": w.0, "why": w.to_string() })),
            "activity": activity,
            // a message call to the user is being written (Claude Code only; `net::typing::ToUser`)
            "writing_to_user": self.to_user.active(Instant::now()),
            "cache_forecast": self.forecast,
            "agy_transport": match self.proc.as_ref() {
                Some(Proc::AgyAcp(_)) => json!("acp"),
                Some(Proc::Agy(_)) => json!("stream-json"),
                _ => Value::Null,
            },
            "agy_transport_fallback_reason": self.agy_acp_fallback_reason,
        });
        if let Some(context)=self.turn.as_ref().and_then(|t|t.context_live.published) {
            value["occupancy"]=json!(context.used);
            value["occupancy_est"]=json!(false);
            value["context_live"]=json!(true);
            if let Some(window)=context.window { value["context_window"]=json!(window); }
        }
        value
    }

    #[nolog]
    fn publish(&self) {
        self.handle.helpers.store(Arc::new(self.live_helpers.view()));
        let v = self.runtime_value();
        let old=self.handle.view.swap(Arc::new(v.clone()));
        crate::runtime::watchdogs::events::runtime(&self.engine,self.org_id,self.id,&old,&v);
        // a turn of an agent in charge of an org mailbox started or ended: its org says it (last active)
        crate::net::presence::turn_edge(&self.engine,self.id,&old,&v);
        self.org.feed.runtime(self.id, v);
    }

    #[nolog]
    fn publish_idle(&self) {
        let mut v = Map::new();
        for (k, val) in crate::domain::tree::idle_runtime() {
            v.insert(k, val);
        }
        // a null would hide the forecast the agent's record computes
        v.remove("cache_forecast");
        if !self.forecast.is_null() {
            v.insert("cache_forecast".into(), self.forecast.clone());
        }
        v.insert("last_error".into(), json!(self.last_error));
        v.insert("interrupt".into(), self.last_interrupt.clone());
        v.insert("agy_transport_fallback_reason".into(), json!(self.agy_acp_fallback_reason));
        let v = Value::Object(v);
        let old=self.handle.view.swap(Arc::new(v.clone()));
        crate::runtime::watchdogs::events::runtime(&self.engine,self.org_id,self.id,&old,&v);
        crate::net::presence::turn_edge(&self.engine,self.id,&old,&v);
        self.org.feed.runtime(self.id, v);
    }

    /// Keep the cache receipt and the prompt fingerprint it was observed
    /// with: an idle agent's card and a restarted engine forecast from them.
    async fn save_receipt(&self) {
        let Some((at, ttl)) = self.receipt else { return };
        let rec = json!({ "at": iso(at), "ttl": ttl, "print": self.sent_print.as_ref().map(|p| p.to_json()) });
        if let Ok(client) = self.engine.db.get().await {
            let _ = client
                .execute("UPDATE ot.agents SET extra = jsonb_set(extra, '{cache_receipt}', $2) WHERE id = $1", &[&self.id, &rec])
                .await;
        }
    }

    #[nolog]
    fn sync_agy_acp_transport_pref(&mut self, ctx: &Ctx) {
        let per_agent = ctx
            .agy_extra
            .get("antigravity_transport")
            .and_then(Value::as_str)
            .filter(|s| matches!(*s, "acp" | "stream-json"))
            .map(str::to_string);
        let pref = (per_agent, self.engine.settings.antigravity_transport());
        if self.agy_acp_last_transport_pref.as_ref() != Some(&pref) {
            self.agy_acp_fail_run = 0;
            self.agy_acp_fallback_reason = None;
            self.agy_acp_fallback_noticed = false;
            self.agy_acp_last_transport_pref = Some(pref);
        }
    }

    /// Refresh next-turn presentation from current settings. This also covers
    /// agent retool and org-default edits, which arrive as Reconfigured.
    async fn update_forecast(&mut self) {
        self.forecast = match self.load_ctx().await {
            Ok(ctx) => {
                self.session_pref = ctx.session_pref.clone();
                if ctx.provider == catalog::GOOGLE {
                    self.sync_agy_acp_transport_pref(&ctx);
                }
                self.pending_effort = self.proc_effort.as_ref()
                    .filter(|current| self.turn.is_some() && *current != &ctx.effort)
                    .map(|_| ctx.effort.clone());
                let inputs = self.startup_inputs(&ctx);
                let folders = skill_folders(&ctx);
                let lane = skill_lane(&ctx);
                let skills = crate::providers::skills::for_agent(&self.engine.providers.skills_registry(), &folders).for_startup(lane, &inputs);
                let digest = shared_startup_digest(&startup::digest(&inputs), &skills);
                self.startup_seen = Some((inputs, folders, lane, digest));
                self.forecast_for(&ctx)
            },
            Err(_) => Value::Null,
        };
    }

    fn forecast_for(&self, ctx: &Ctx) -> Value {
        self.forecast_for_print(ctx, None)
    }

    /// Record the delivered prefix independently of positive cache receipts.
    /// No text/auth is stored, and a query never writes this baseline.
    #[nolog]
    async fn save_next_turn_baseline(&self) -> Result<()> {
        let Some(print) = &self.proc_print else { return Ok(()) };
        let client = self.engine.db.get().await?;
        client.execute(
            "UPDATE ot.agents SET extra = jsonb_set(coalesce(extra,'{}'::jsonb), '{next_turn_baseline}',
                jsonb_build_object('print',$2::jsonb,'provider',provider,'session',session_id,
                    'generation',generation,'harness',extra->>'harness')) WHERE id=$1",
            &[&self.id, &print.to_json()],
        ).await?;
        Ok(())
    }

    #[nolog]
    async fn complete_next_turn_namespace(&self) -> Result<()> {
        let client = self.engine.db.get().await?;
        client.execute(
            "UPDATE ot.agents SET extra=jsonb_set(extra,'{next_turn_baseline,session}',to_jsonb(session_id))
             WHERE id=$1 AND session_id IS NOT NULL
               AND extra->'next_turn_baseline'->'session'='null'::jsonb
               AND extra->'next_turn_baseline'->>'generation'=generation::text
               AND extra->'next_turn_baseline'->>'provider'=provider", &[&self.id],
        ).await?;
        Ok(())
    }

    /// orgtree_context_inspect (USER 2026-11-29 18:55:26Z m1774e8cba50e): what
    /// this seat starts with, segment by segment, each naming who supplies it.
    /// The system prompt comes from the same launch plan a real launch uses,
    /// so its segments join to that prompt (`exact`). `last_sent` adds what the
    /// running session holds: stored digests only (no text is kept), and for
    /// Claude the CLI's own session file. A read: no turn, process, mail claim
    /// or configuration is touched.
    #[nolog]
    async fn starting_context(&self, last_sent: bool) -> Result<Value> {
        use super::context_inspect::{self as ci, Item};
        use super::identity as idn;
        let ctx = self.load_ctx().await?;
        let mut segs = Vec::new();
        let plan = self.plan_into(&ctx, Some(&mut segs));
        let exact = prompt::joined(&segs) == plan.identity;
        let lane = skill_lane(&ctx);
        let harness = ctx.harness.clone().unwrap_or_else(|| match lane {
            prompt::Lane::Claude => "claude-code", prompt::Lane::Codex => "codex-cli", prompt::Lane::Antigravity => "antigravity",
            prompt::Lane::Muse => "muse", prompt::Lane::OpenCode => "opencode",
        }.to_string());
        let claude = lane == prompt::Lane::Claude;
        let mut items: Vec<Item> = Vec::new();

        // ---- system prompt: the harness's own, the files it reads, then Orgtree's appended prompt
        items.push(Item::hidden(ci::SYSTEM_PROMPT, ci::K_HARNESS_PROMPT, format!("{harness} built-in system prompt"),
            if claude { "Claude Code writes its own system prompt ahead of the one Orgtree appends; Orgtree does not see it at launch. view=last_sent shows the copy the running session holds (its prompt_snapshot), with Orgtree's block found by content." }
            else { "the harness's own instructions; Orgtree does not see them" }));
        if matches!(lane, prompt::Lane::Claude | prompt::Lane::Codex) {
            items.push(Item::hidden(ci::SYSTEM_PROMPT, ci::K_HARNESS_ENV, format!("{harness} environment block"),
                "the harness describes the working folder, platform, shell and date itself"));
        }
        let manifest = plan.print.instructions.as_ref().map(|m| m.files()).unwrap_or_default();
        for (path, _) in manifest.iter().filter(|(_, s)| s == "native_startup") {
            let memory = path.ends_with("MEMORY.md");
            let mut seg = prompt::Segment::new(idn::HARNESS, if memory { ci::K_HARNESS_MEMORY } else { ci::K_HARNESS_FILES }, path.clone());
            seg.delivered_by = idn::HARNESS;
            let item = match std::fs::read_to_string(path) {
                Ok(text) => Item::new(ci::SYSTEM_PROMPT, seg.with(text)).note(if memory {
                    "the harness reads it itself at start (at most the first 200 lines / 25 KiB); shown as the file reads now"
                } else { "the harness reads it itself at start; shown as the file reads now" }),
                Err(_) => { let mut i = Item::new(ci::SYSTEM_PROMPT, seg); i.visible = false; i.note("listed at launch but unreadable now") }
            };
            items.push(item);
        }
        if claude {
            items.push(Item::hidden(ci::SYSTEM_PROMPT, ci::K_HARNESS_HOOKS, "Claude Code hooks",
                "Orgtree's own PostToolUse hook only delivers mid-turn mail; output of any other configured hook is not visible to Orgtree"));
        }
        items.extend(segs.into_iter().map(|s| Item::new(ci::SYSTEM_PROMPT, s)));
        let skills = plan.skills.public();
        let names: Vec<String> = skills["skills"].as_array().into_iter().flatten()
            .map(|s| format!("{} ({})", s["name"].as_str().unwrap_or("?"),
                s["sources"].as_array().map(|a| a.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", ")).unwrap_or_default()))
            .collect();
        if !names.is_empty() {
            let mut item = Item::new(ci::SYSTEM_PROMPT, prompt::Segment::new(idn::ORGTREE, ci::K_SKILLS,
                format!("shared skills snapshot {}", plan.skills.digest)).with(names.join("\n")));
            item.seg.delivered_by = idn::HARNESS;
            item.visible = false;
            items.push(item.note("the skill names and sources Orgtree supplies; the harness lists them (with each skill's description) in its own words"));
        }
        items.push(Item::hidden(ci::SYSTEM_PROMPT, ci::K_HARNESS_SKILLS, format!("{harness} natively discovered skills"),
            "skills the harness finds in its own folders are listed by the harness; Orgtree does not see that listing"));

        // ---- tools: Orgtree's cards as served, then the harness's own
        for card in crate::tools::defs::scoped(&ctx.effective["tools"]) {
            let name = card["name"].as_str().unwrap_or("?").to_string();
            let text = serde_json::to_string_pretty(&card).unwrap_or_default();
            items.push(Item::new(ci::TOOLS, prompt::Segment::new(idn::ORGTREE, ci::K_ORGTREE_TOOLS, name).with(text))
                .note("the card as Orgtree serves it; the harness formats it for the model"));
        }
        items.push(Item::hidden(ci::TOOLS, ci::K_HARNESS_TOOLS, format!("{harness} native tools"), if claude {
            format!("descriptions are the harness's own. Orgtree allows: {}; disallows: {}", plan.allowed.join(", "), plan.disallowed.join(", "))
        } else { "the harness's own tools and descriptions; Orgtree does not see them".to_string() }));
        for server in &plan.external {
            items.push(Item::hidden(ci::TOOLS, ci::K_HARNESS_SKILLS, format!("MCP server {server}"),
                "its tools and instructions come from the server itself; Orgtree does not see them"));
        }

        // ---- envelope, as the next turn would get it (nothing is claimed or recorded)
        let (state, _, _, update) = self.turn_context(&ctx).await;
        items.push(Item::new(ci::ENVELOPE, prompt::Segment::new(idn::ORGTREE, ci::K_ENVELOPE, "ORG STATE and PROVIDER USAGE").with(state))
            .note("as the next turn would get it; within a session ORG STATE may be sent as a delta against the last full snapshot"));
        if let Some((block, _)) = update {
            items.push(Item::new(ci::ENVELOPE, prompt::Segment::new(idn::ORGTREE, ci::K_ENVELOPE, "SYSTEM PROMPT UPDATE (changed sections)").with(block)));
        }
        let (pending, rx_notices): (Vec<Value>, Vec<(String, String)>) = {
            let client = self.engine.db.get().await?;
            // admitted exactly as a turn admits it (org-mailbox isolation), read only
            let pending = ci::pending_preview(&client, self.id).await?;
            let rx = crate::domain::reactions::preview_notices(&**client, self.org_id, self.id).await?;
            (pending, rx)
        };
        let mails: Vec<Mail> = pending.iter().map(mail_of).collect();
        let (mut notices, rest) = super::envelope::split_notices(&mails, None);
        notices.extend(rx_notices);
        if !notices.is_empty() {
            items.push(Item::new(ci::ENVELOPE, prompt::Segment::new(idn::ORGTREE, ci::K_ENVELOPE,
                format!("ORG NOTICES ({} pending)", notices.len())).with(super::envelope::notices_block(&notices))));
        }
        if !rest.is_empty() {
            let owned: Vec<Mail> = rest.iter().map(|m| (*m).clone()).collect();
            let rels = self.rels_of(&owned).await;
            items.push(Item::new(ci::ENVELOPE, prompt::Segment::new(idn::ORGTREE, ci::K_ENVELOPE,
                format!("MAIL ({} pending, not claimed)", rest.len())).with(super::envelope::mail_block(&rest, &rels, true)))
                .note("waiting mail as the next turn would show it (first 50); this read claims nothing. Mail bodies are their senders' text"));
        }

        let mut out = json!({
            "harness": harness, "provider": ctx.provider, "model": ctx.model, "tier": ctx.tier,
            "session_id": ctx.session_id, "generation": ctx.generation, "exact": exact,
            "manifest": manifest.iter().map(|(p, s)| json!({"path": p, "source": s})).collect::<Vec<_>>(),
        });
        if last_sent {
            let (baseline, prior): (Value, Option<Value>) = {
                let client = self.engine.db.get().await?;
                let row = client.query_one("SELECT coalesce(extra->'next_turn_baseline','null'::jsonb), extra->'envelope'->'prompt_sections'
                    FROM ot.agents WHERE id=$1", &[&self.id]).await?;
                (row.get(0), row.get::<_, Option<Value>>(1).filter(|v| !v.is_null()))
            };
            let saved = Fingerprint::from_json(&baseline["print"]);
            let files = plan.print.instructions.as_ref()
                .map(|m| m.compare(saved.as_ref().and_then(|p| p.instructions.as_ref()))).unwrap_or_default();
            let changed = saved.as_ref().or(self.sent_print.as_ref()).map(|p| plan.print.changed(p));
            let sections = super::prompt_sections::statuses(&plan.sections, prior.as_ref(), ctx.session_id.as_deref());
            let mut sent: Vec<Item> = Vec::new();
            let mut snapshot = Value::Null;
            if let (true, Some(sid), startup::Inputs::Claude { cwd, config, .. }) = (claude, ctx.session_id.clone(), self.native_startup_inputs(&ctx)) {
                let path = config.join("projects").join(claude::project_dir(&cwd)).join(format!("{sid}.jsonl"));
                let at = path.clone();
                match tokio::task::spawn_blocking(move || ci::read_claude_session(&at, ci::SESSION_READ_MAX)).await? {
                    Ok(read) => {
                        if let Some(blocks) = &read.system_prompt {
                            let sent_digest = saved.as_ref().and_then(|p| p.parts.iter().find(|(k, _)| *k == "system_prompt").map(|(_, v)| v.clone()));
                            sent.extend(ci::snapshot_items(blocks, &plan.identity, sent_digest.as_deref()));
                        }
                        if let Some(env) = &read.last_envelope {
                            sent.push(ci::envelope_item(env));
                        }
                        snapshot = json!({"path": path, "found": read.system_prompt.is_some(), "snapshots": read.snapshots,
                            "read_bytes": read.read_bytes, "complete": read.complete});
                    }
                    Err(e) => snapshot = json!({"path": path, "found": false, "error": e.kind().to_string()}),
                }
            }
            out["last_sent"] = json!({
                "baseline_recorded": saved.is_some(),
                "changed_parts": changed,
                "files": files,
                "sections": sections,
                "claude_session": snapshot,
                "retained_text": if claude { "the Claude session file's prompt_snapshot and its last envelope; Orgtree itself keeps digests only" }
                    else { "none: Orgtree keeps digests only, and this harness keeps no prompt copy Orgtree reads" },
            });
            items = sent;
        }
        let ids = ci::ids(&items);
        out["totals"] = ci::totals(&items);
        out["duplicates"] = json!(ci::duplicates(&items, &ids));
        out["items"] = json!(items.iter().zip(&ids).map(|(i, id)| {
            let mut v = i.meta(id);
            v["text"] = json!(i.seg.text);
            v
        }).collect::<Vec<_>>());
        Ok(out)
    }

    /// One point-in-time read of this actor's current prefix and policy. No
    /// pending intent is consumed and no provider/process/session is touched.
    #[nolog]
    async fn next_turn(&self) -> Result<Value> {
        let mut ctx = self.load_ctx().await?;
        let (baseline, pending_switch, pending_account): (Value, Option<Value>, Option<Value>) = {
            let client = self.engine.db.get().await?;
            let row = client.query_one(
                "SELECT coalesce(extra->'next_turn_baseline','null'::jsonb), pending_switch, pending_account
                 FROM ot.agents WHERE id=$1 AND org_id=$2", &[&self.id, &self.org_id],
            ).await?;
            (row.get(0), row.get(1), row.get(2))
        };
        let current = self.plan(&ctx).print;
        let saved = Fingerprint::from_json(&baseline["print"]);
        // Legacy aggregate fingerprints can establish a known change, but
        // never fabricate which historical instruction file changed.
        let previous = saved.as_ref().or(self.sent_print.as_ref());
        let files = current.instructions.as_ref().map(|m| m.compare(saved.as_ref().and_then(|p| p.instructions.as_ref()))).unwrap_or_default();
        let mut reasons = previous.map(|p| current.changed(p)).unwrap_or_default();
        if Self::claude_lane(&ctx, None) { reasons.retain(|r| r != "system_prompt"); }   // delivered in the turn, no restart (prompt_sections.rs)
        let queued_switch = pending_switch.as_ref().is_some_and(|p| p["tier"].as_str().is_some_and(|t| t != ctx.tier));
        let queued_account = pending_account.as_ref().is_some_and(|p| p.get("account").is_some()
            && p["account"].as_str().filter(|a| *a != "primary" && !a.is_empty()) != ctx.account.as_deref());
        let starts = self.proc.is_none() || self.reconfigured || !reasons.is_empty() || queued_switch || queued_account
            || ctx.harness_stamp != ctx.harness_want;
        if starts && previous.is_some_and(|p| p.org_notes.is_some() && p.org_notes != current.org_notes) {
            reasons.push("org_notes".into());
        }
        let instruction_change = files.iter().any(|f| matches!(f["status"].as_str(), Some("changed" | "added" | "removed")));
        if starts && instruction_change { reasons.push("instruction_files".into()); }
        if queued_switch {
            reasons.push("pending_model_or_provider_switch".into());
        }
        if queued_account {
            reasons.push("pending_account_switch".into());
        }
        if ctx.harness_stamp != ctx.harness_want { reasons.push("pending_harness_switch".into()); }
        if !baseline.is_null() {
            if baseline["provider"].as_str() != ctx.session_provider.as_deref() { reasons.push("provider_namespace".into()); }
            if baseline["harness"].as_str() != ctx.harness_stamp.as_deref() { reasons.push("harness_namespace".into()); }
            if baseline["generation"].as_i64() != Some(i64::from(ctx.generation)) { reasons.push("session_generation".into()); }
            if baseline["session"].as_str().is_some() && baseline["session"].as_str() != ctx.session_id.as_deref() {
                reasons.push("session_namespace".into());
            }
        }
        reasons.sort(); reasons.dedup();
        let file_unknown = saved.as_ref().and_then(|p| p.instructions.as_ref()).is_none()
            || files.iter().any(|f| f["status"] == "unknown");
        let unknown = file_unknown || baseline["session"].as_str().is_none();
        let dirty = if !reasons.is_empty() { Some(true) } else if unknown { None } else { Some(false) };

        let codex = ctx.provider == catalog::OPENAI || ctx.harness.as_deref() == Some("codex-cli");
        if ctx.context_window.is_none() && ctx.provider == catalog::OPENROUTER {
            ctx.context_window = crate::openrouter::favorite(&self.engine, &ctx.tier)
                .and_then(|f| f["context"].as_i64()).and_then(|w| i32::try_from(w).ok());
        }
        let live = self.turn.as_ref().filter(|t| !t.compact).and_then(|t|
            super::next_turn::live_context(&t.usage, &t.serving_provider, codex, t.acp));
        if let Some((used, window)) = live {
            ctx.occupancy = i32::try_from(used).ok();
            ctx.context_window = window.and_then(|w| i32::try_from(w).ok()).or(ctx.context_window);
            ctx.context_measured = true;
        }
        let forecast = self.forecast_for_print(&ctx, Some(&current));
        let cheap = forecast["precompact_action"] == "will_compact";
        let crossing = pending_switch.as_ref().is_some_and(|p| p["crossing"] == true)
            || ctx.harness_stamp != ctx.harness_want
            || ctx.session_provider.as_deref().is_some_and(|p| p != ctx.provider)
            || ctx.session_id.is_none() && ctx.handoff_due.is_some();
        let native_supported = ctx.provider == catalog::CLAUDE || ctx.provider == catalog::OPENAI
            || ctx.provider == catalog::OPENROUTER && ctx.harness.as_deref() != Some("opencode");
        // Running processes retain the threshold they actually started with.
        let native_frac = if starts { Some(ctx.compact_at) } else { previous.and_then(|p| p.compact_at) };
        let ratio = ctx.occupancy.zip(ctx.context_window).filter(|(_, w)| *w > 0).map(|(n,w)| f64::from(n)/f64::from(w));
        let native_due = native_supported && ctx.context_measured && ratio.zip(native_frac).is_some_and(|(r,f)| r >= f);
        let compacting = self.compact_open.is_some() || self.turn.as_ref().is_some_and(|t| t.compact);
        let (will, kind, reason) = if compacting {
            (None, "in_progress", "a compaction is already running; the next boundary is not yet known")
        } else if crossing {
            (Some(true), "fresh_session", "a provider/harness crossing or recorded session reset requires a fresh session")
        } else if cheap {
            (Some(true), "cheap_compact", "the current admission policy selects a cheap compact")
        } else if native_due {
            (None, "harness", "observed context is at the configured threshold; the harness decides when to compact")
        } else if !native_supported {
            (None, "unknown", "this harness does not expose a predictable compaction boundary")
        } else if self.turn.is_some() || unknown || !ctx.context_measured || native_frac.is_none() {
            (None, "unknown", "current evidence cannot predict the final context or next admission")
        } else {
            (Some(false), "none", "no compaction is selected by the current evidence; later changes can alter this")
        };
        Ok(json!({
            "node":ctx.name,
            "cache": {"dirty":dirty,"reasons":reasons,"guaranteed_hit":false,
                "instruction_files":files,"instruction_baseline":if file_unknown {"unknown_or_incomplete"} else {"recorded"},
                "namespace_baseline":if baseline["session"].as_str().is_some() {"recorded"} else {"unknown"},
                "instruction_changes_at_next_session_start":instruction_change,
                "next_turn_starts_process":starts,
                "note":"Prefix and namespace compatibility only; dynamic turn envelopes and effort-only edits do not invalidate an unchanged prefix."},
            "compaction":{"will_compact":will,"kind":kind,"reason":reason,
                "occupancy":ctx.occupancy,"context_window":ctx.context_window,"measured":ctx.context_measured,
                "occupancy_source":if live.is_some() {"current_turn"} else {"last_completed_turn"},
                "cheap_compact_threshold":ctx.cold_reset,
                "harness_threshold":if native_supported {native_frac} else {None},
                "in_progress":compacting,
                "turn_running":self.turn.is_some(),"note":"A point-in-time forecast; the rest of this turn and later configuration can change it."}
        }))
    }

    fn forecast_for_print(&self, ctx: &Ctx, supplied: Option<&Fingerprint>) -> Value {
        let lane = match ctx.provider.as_str() {
            _ if ctx.harness.as_deref()==Some("opencode") => "opencode-acp",
            p if p == catalog::OPENAI => "codex",
            p if (p == catalog::OPENROUTER || p == catalog::LANGSERVER) && ctx.harness.as_deref() == Some("codex-cli") => "codex",
            p if p == catalog::GOOGLE => "antigravity",
            p if p == catalog::MUSE => "muse",
            _ => "claude",
        };
        let action = crate::domain::tree::cold_turn_action(
            ctx.cold_reset, ctx.occupancy.map(i64::from), ctx.context_window.map(i64::from),
            ctx.context_measured,
            ctx.state == "live" && !ctx.halted && !ctx.frozen && !ctx.killswitch && !ctx.limit_locked,
            ctx.session_id.is_some(),
        );
        let generation = format!("{}", ctx.generation);
        let receipt_at = self.receipt.map(|(t, _)| iso(t));
        let Some(sent) = &self.sent_print else {
            return json!({ "generation": generation, "state": "uncertain", "readiness": "unknown",
                           "readiness_cause": "no_completed_fingerprint", "reason": "no turn has completed since the engine started",
                           "source": "no_completed_fingerprint", "lane": lane, "last_receipt_at": receipt_at,
                           "ttl_seconds": null, "expires_at": null });
        };
        let planned;
        let now_print = match supplied {
            Some(print) => print,
            None => { planned = self.plan(ctx).print; &planned },
        };
        let mut changed = now_print.changed(sent);
        // a Claude session is told changed standing text in its next turn instead of restarting (prompt_sections.rs)
        if lane == "claude" { changed.retain(|c| c != "system_prompt"); }
        // the org's shared notes reach only a CLI that starts: a warm one
        // serving the next turn keeps its copy
        let starts = self.proc.is_none() || self.reconfigured || !changed.is_empty();
        if starts && now_print.org_notes.is_some() && sent.org_notes.is_some() && now_print.org_notes != sent.org_notes {
            changed.push(ORG_NOTES_PART.to_string());
        }
        if !changed.is_empty() {
            return json!({ "generation": generation, "state": "known_incompatible", "readiness": "not_ready",
                           "readiness_cause": "prefix_changed", "reason": "the prompt prefix changed since the last turn",
                           "source": "authoritative_receipt", "lane": lane, "changed_inputs": changed,
                           "last_receipt_at": receipt_at, "ttl_seconds": null, "expires_at": null,
                           "precompact_action": action });
        }
        // a language model server keeps its own prompt cache in its memory and says
        // nothing about it: no expiry to count down, nothing to reset for
        if ctx.provider == catalog::LANGSERVER {
            return json!({ "generation": generation, "state": "uncertain", "readiness": "unknown",
                           "readiness_cause": "unsupported_capability", "reason": "a language model server publishes no cache data",
                           "source": "unsupported_capability", "lane": lane, "last_receipt_at": receipt_at,
                           "ttl_seconds": null, "expires_at": null });
        }
        if ctx.harness.as_deref()==Some("opencode") {
            return json!({"generation":generation,"state":"uncertain","readiness":"unknown",
                "readiness_cause":"unsupported_capability","reason":"ACP custom providers do not report a verified cache lifetime",
                "source":"unsupported_capability","lane":lane,"last_receipt_at":receipt_at,"ttl_seconds":null,"expires_at":null});
        }
        let Some((at, ttl)) = self.receipt else {
            return json!({ "generation": generation, "state": "uncertain", "readiness": "not_ready",
                           "readiness_cause": "no_positive_receipt", "reason": "the last turn reported no cache use",
                           "source": "no_positive_receipt", "lane": lane, "last_receipt_at": null,
                           "ttl_seconds": null, "expires_at": null });
        };
        // Muse reports cache reads but no cache lifetime: an observed entry
        // with an unknown expiry, never a countdown made up here
        if ctx.provider == catalog::MUSE {
            return json!({ "generation": generation, "state": "uncertain", "readiness": "unknown",
                           "readiness_cause": "unsupported_capability",
                           "reason": "Muse reported cache reads but publishes no cache lifetime",
                           "source": "authoritative_receipt", "lane": lane, "last_receipt_at": iso(at),
                           "ttl_seconds": null, "expires_at": null });
        }
        let expires = at + chrono::Duration::seconds(ttl);
        if Utc::now() >= expires {
            return json!({ "generation": generation, "state": "expired_known_entry", "readiness": "not_ready",
                           "readiness_cause": "receipt_expired", "reason": "the cache entry has expired",
                           "source": "authoritative_receipt", "lane": lane, "last_receipt_at": iso(at),
                           "ttl_seconds": ttl, "expires_at": iso(expires), "precompact_action": action });
        }
        json!({ "generation": generation, "state": "compatible_observed", "readiness": "ready",
                "readiness_cause": "receipt_valid", "reason": "the cache entry was observed and has not expired",
                "source": "authoritative_receipt", "lane": lane, "last_receipt_at": iso(at), "ttl_seconds": ttl,
                "expires_at": iso(expires), "precompact_action": "not_applicable", "precompact_on_expiry": action })
    }
}

/// A claimed mail row (`to_jsonb(ot.mail)`) as the agent reads it.
#[nolog]
pub(crate) fn mail_of(m: &Value) -> Mail {
    Mail {
        uid: m["uid"].as_str().unwrap_or("").to_string(),
        sender: m["sender"].as_str().unwrap_or("").to_string(),
        kind: m["kind"].as_str().unwrap_or("message").to_string(),
        body: m["body"].as_str().unwrap_or("").to_string(),
        at: m["created_at"].as_str().and_then(crate::util::parse_ts).unwrap_or_else(Utc::now),
        attachments: m.get("attachments").cloned().unwrap_or(json!([])),
        notice: m["notice"].as_bool().unwrap_or(false),
        one_time: m["extra"]["one_time"].as_bool().unwrap_or(false),
        urgent: m["urgent"].as_bool().unwrap_or(false),
        reply_to: m.get("reply_to").cloned().unwrap_or(Value::Null),
        replies: crate::domain::replies::value(m.get("reply_to"),m.get("replies")),
        ev: m.get("ev").cloned().unwrap_or(Value::Null),
        via_project: m["extra"]["via_project"]["name"].as_str().map(str::to_string),
        via_project_ack: m["extra"]["via_project"]["ack"].as_bool() == Some(true),
        via_project_outside: m["extra"]["via_project"]["outside"].as_bool() == Some(true),
        uncertain_mid_turn: m["extra"]["opencode_ambiguous"].as_bool() == Some(true)
            || m["extra"]["agy_acp_ambiguous"].as_bool() == Some(true),
        dm_panel: m["extra"]["surface"].as_str() == Some("dm"),
        desk: m["extra"]["surface"].as_str() == Some("desk"),
        private_app: crate::trace::private_app_content(m),
        // Outside mail in a hub thread (USER 2026-12-03 m3bdf028e3871): the FROM line names the thread (a copy
        // carries it in `extra.hub_thread`, a job in `extra.org_inbox`), and a passive copy says why its reader
        // holds it.
        hub_thread: m["extra"]["hub_thread"]
            .as_str()
            .or_else(|| m["extra"]["org_inbox"]["hub_thread"].as_str())
            .filter(|t| crate::domain::hub_threads::valid_name(t))
            .map(str::to_string),
        thread_note: crate::domain::hub_threads::copy_note(&m["extra"]),
        effort_adjusted: m["extra"]["effort_adjusted"]["from"]
            .as_str()
            .zip(m["extra"]["effort_adjusted"]["to"].as_str())
            .map(|(f, t)| (f.to_string(), t.to_string())),
    }
}

/// The desk row for mail an agent was given: one mail segment.
#[nolog]
pub(super) fn mail_row(raw: &[Value], receipt: Option<&str>) -> Value {
    mail_row_with_reactions(raw, &[], receipt)
}

/// The desk row for mail plus any delivered passive reaction-change cards.
#[nolog]
pub(super) fn mail_row_with_reactions(raw: &[Value], reaction_rows: &[Value], receipt: Option<&str>) -> Value {
    // The fresh prompt still uses the complete raw mail. Only the human
    // transcript omits a previously authored segment at re-admission. Keep
    // mail_ids in this new receipt for conservative restart settlement.
    let repeated=|m: &&Value| m["extra"]["context_retry_original"].as_i64().is_some();
    let refs:Vec<Value>=raw.iter().filter(repeated).map(|m|json!({"id":m["uid"],"failed_turn":m["extra"]["context_retry_original"]})).collect();
    let mut rows: Vec<Value> = Vec::with_capacity(reaction_rows.len() + raw.len());
    rows.extend(reaction_rows.iter().cloned());
    rows.extend(
        raw.iter()
            .filter(|m|!repeated(m))
            .map(|m| {
                let mut e = crate::feed::compute::mail_entry(m);
                if let Some(o) = e.as_object_mut() {
                    o.remove("delivering");
                    // Passive delivery is independent of the typed message kind.
                    o.insert("notice".into(), json!(m["notice"].as_bool().unwrap_or(false)));
                }
                e
            }),
    );
    let mut text = reaction_rows
        .iter()
        .filter_map(|r| r["body"].as_str())
        .chain(raw.iter().filter(|m|!repeated(m)).map(|m| m["body"].as_str().unwrap_or("")))
        .collect::<Vec<_>>()
        .join("\n\n");
    let mut segments=Vec::new();
    if !refs.is_empty() {
        let ids=refs.iter().filter_map(|r|r["id"].as_str()).collect::<Vec<_>>().join(", ");
        let silenced=raw.iter().filter(repeated).any(|m|m["extra"]["no_sound"]==m["extra"]["context_retry_original"]);
        let reference=if silenced {format!("The provider refused the recording: mail {ids} was given again, with its file only. The message itself remains above.")}
            else {format!("Context-full recovery: re-admitted original mail {ids}. Its authored message remains above; its request is provided to the fresh session.")};
        segments.push(json!({"kind":"text","text":reference}));
        text=format!("{reference}\n\n{text}");
    }
    if !rows.is_empty() {segments.push(json!({"kind":"mail","rows":rows}));}
    let mut row = json!({
        "role": "user",
        "text": text,
        "ts": now_iso(),
        "segments": segments,
        "mail_ids": raw.iter().map(|m| m["uid"].clone()).collect::<Vec<_>>(),
    });
    if !refs.is_empty() {row["context_retry_refs"]=json!(refs);}
    if let Some(r) = receipt {
        row["steered"] = json!(true);
        row["receipt"] = json!(r);
    }
    row
}

/// A native lane's terminal context error, excluding transport input refusals.
#[nolog]
fn native_context_full(provider: &str, error: &str) -> bool {
    !prompt::input_length_refusal(error)
        && ((matches!(provider,catalog::CLAUDE|catalog::OPENAI) && recovery::context_full(error))
            || (provider==catalog::GOOGLE && recovery::agy_summary_stalled(error)))
}

#[cfg(test)]
mod context_retry_transcript_tests {
    use super::*;

    const SUMMARY: &str = "agent executor error: pre-invocation hook: context summarization: request failed: stream idle timeout (5m0s): context deadline exceeded";
    const STEP: &str = "API error (attempt 1): request failed: stream idle timeout (5m0s): context deadline exceeded";

    #[test]
    fn agy_summary_stall_is_native_retry_for_google_only() {
        assert!(native_context_full(catalog::GOOGLE, SUMMARY));
        for provider in [catalog::CLAUDE,catalog::OPENAI,catalog::LANGSERVER,catalog::OPENROUTER,catalog::MUSE] {
            assert!(!native_context_full(provider,SUMMARY), "{provider}");
        }
        assert!(!native_context_full(catalog::GOOGLE,STEP));
        assert!(!native_context_full(catalog::GOOGLE,"Prompt is too long"));
        for provider in [catalog::CLAUDE,catalog::OPENAI] {
            assert!(native_context_full(provider,"Prompt is too long"));
            assert!(!native_context_full(provider,"input too long: Prompt is too long"));
        }
        assert!(!native_context_full(catalog::GOOGLE,&format!("input too long: {SUMMARY}")));
    }

    /// Actual actor predicate plus retry transaction, without a CLI or the full end_turn loop.
    #[tokio::test]
    #[ignore = "requires isolated agy_summary_fixture role/database and owned temp ROOT"]
    async fn agy_summary_stall_commits_one_retry_and_plain_timeout_preserves_session() {
        let cfg:tokio_postgres::Config=std::env::var("ORGTREE_AGY_SUMMARY_TEST_URL")
            .expect("explicit synthetic fixture URL").parse().unwrap();
        assert_eq!(cfg.get_dbname(),Some("agy_summary_fixture"));
        assert_eq!(cfg.get_user(),Some("agy_summary_fixture"));
        assert!(cfg.get_hosts().iter().all(|h|matches!(h,tokio_postgres::config::Host::Tcp(host) if host=="127.0.0.1")));
        assert!(!cfg.get_hosts().is_empty());
        let root=std::path::PathBuf::from(std::env::var("ORGTREE_AGY_SUMMARY_TEST_ROOT").expect("owned synthetic root"));
        assert!(root.is_dir());
        let (client,connection)=cfg.connect(tokio_postgres::NoTls).await.unwrap();
        let connection=tokio::spawn(async move { connection.await.unwrap() });
        client.batch_execute("CREATE SCHEMA ot;
            CREATE TABLE ot.agents(id bigint PRIMARY KEY,name text,session_id text,state text DEFAULT 'live',generation int DEFAULT 1,provider text DEFAULT 'openai',
                extra jsonb DEFAULT '{}',occupancy int,occupancy_est bool,compacted_unrun bool,
                inflight_at timestamptz,row_version bigint DEFAULT 0);
            CREATE TABLE ot.turns(id bigint PRIMARY KEY,ended_at timestamptz,error text);
            CREATE TABLE ot.mail(id bigserial PRIMARY KEY,uid text UNIQUE,org_id bigint,sender text,
                recipient_kind text,recipient_agent_id bigint,recipient_name text,kind text DEFAULT 'message',
                notice bool DEFAULT false,body text,attachments jsonb DEFAULT '[]',ev jsonb DEFAULT '{}',
                state text,extra jsonb DEFAULT '{}',turn_id bigint);
            CREATE TABLE ot.agent_sessions(agent_id bigint,generation int,provider text,session_id text,ended_at timestamptz,end_reason text);
            CREATE TABLE ot.opencode_mail_batches(mail_ids bigint[]);
            INSERT INTO ot.agents(id,name,session_id,occupancy,occupancy_est,compacted_unrun)
                VALUES(1,'summary-seat','old-summary',270000,false,false),(2,'step-seat','old-step',270000,false,false);
            INSERT INTO ot.turns(id) VALUES(11),(12),(21);
            INSERT INTO ot.agent_sessions(agent_id,session_id) VALUES(1,'old-summary'),(2,'old-step');
            INSERT INTO ot.mail(uid,org_id,sender,recipient_agent_id,body,state,turn_id)
                VALUES('original-11',1,'@user',1,'synthetic request to continue','delivered',11);").await.unwrap();
        let mut engine=Engine::for_tests(root);
        let manager=deadpool_postgres::Manager::new(cfg,tokio_postgres::NoTls);
        Arc::get_mut(&mut engine).unwrap().db=deadpool_postgres::Pool::builder(manager)
            .max_size(1).runtime(deadpool_postgres::Runtime::Tokio1).build().unwrap();
        // Plain step timeout must not touch a session or allocate a recovery wake.
        if native_context_full(catalog::GOOGLE,STEP) {
            super::super::context_reset::retry(&engine,1,2,21,STEP).await.unwrap();
        }
        let step=client.query_one("SELECT session_id,extra FROM ot.agents WHERE id=2",&[]).await.unwrap();
        assert_eq!(step.get::<_,Option<String>>(0).as_deref(),Some("old-step"));
        assert!(step.get::<_,Value>(1).get("native_ctx_retry_run").is_none());
        let no_wake:i64=client.query_one("SELECT count(*) FROM ot.mail WHERE recipient_agent_id=2",&[]).await.unwrap().get(0);
        assert_eq!(no_wake,0);
        assert!(native_context_full(catalog::GOOGLE,SUMMARY),"actor must select AGY summary recovery");
        assert!(super::super::context_reset::retry(&engine,1,1,11,SUMMARY).await.unwrap());
        let row=client.query_one("SELECT session_id,extra,occupancy,occupancy_est,compacted_unrun FROM ot.agents WHERE id=1",&[]).await.unwrap();
        assert!(row.get::<_,Option<String>>(0).is_none());
        let extra:Value=row.get(1);
        assert_eq!(extra["native_ctx_retry_run"],1);
        assert!(extra["handoff_due"].as_str().is_some());
        assert!(row.get::<_,Option<i32>>(2).is_none());
        assert!(row.get::<_,bool>(3) && row.get::<_,bool>(4));
        let ended:bool=client.query_one("SELECT ended_at IS NOT NULL FROM ot.agent_sessions WHERE agent_id=1",&[]).await.unwrap().get(0);
        assert!(ended);
        assert!(super::super::context_reset::retry(&engine,1,1,11,SUMMARY).await.unwrap(),"same turn is idempotent");
        assert!(!super::super::context_reset::retry(&engine,1,1,12,SUMMARY).await.unwrap(),"second turn in this run cannot retry again");
        let wake=client.query_one("SELECT count(*),min(body) FROM ot.mail WHERE recipient_agent_id=1 AND extra ? 'context_retry_turn'",&[]).await.unwrap();
        assert_eq!(wake.get::<_,i64>(0),1);
        let body:String=wake.get(1);
        assert!(body.contains("fresh session") && body.contains("synthetic request to continue") && body.contains("original-11"));
        let untouched:bool=client.query_one("SELECT ended_at IS NULL FROM ot.turns WHERE id=12",&[]).await.unwrap().get(0);
        assert!(untouched);
        // A refused recording: on in the conversation without the failed turn, or a fresh one; once per turn.
        client.batch_execute("INSERT INTO ot.turns(id) VALUES(22),(23); INSERT INTO ot.mail(uid,org_id,sender,recipient_agent_id,body,state,turn_id,extra)
            VALUES('heard-1',1,'@user',2,'given earlier in the turn','delivered',22,'{}'),('heard-2',1,'@user',2,'not taken yet','delivering',22,'{\"kept\":1}');").await.unwrap();
        for _ in 0..2 { assert!(super::super::context_reset::sound_refused(&engine,1,2,22,"refused",Some("forked")).await.unwrap()); }
        let row=client.query_one("SELECT session_id,extra ? 'handoff_due',(SELECT count(*) FROM ot.agent_sessions WHERE agent_id=2),(SELECT end_reason FROM ot.agent_sessions WHERE session_id='old-step') FROM ot.agents WHERE id=2",&[]).await.unwrap();
        assert_eq!((row.get::<_,Option<String>>(0).as_deref(),row.get::<_,bool>(1),row.get::<_,i64>(2),row.get::<_,Option<String>>(3).as_deref()),(Some("forked"),false,2,Some("recording refused")));
        let back=client.query_one("SELECT state,turn_id IS NULL,extra FROM ot.mail WHERE uid='heard-2'",&[]).await.unwrap();
        assert_eq!((back.get::<_,String>(0),back.get::<_,bool>(1),back.get::<_,Value>(2)),("pending".into(),true,json!({"kept":1,"context_retry_original":22,"no_sound":22})));
        let wake=client.query_one("SELECT count(*),min(body) FROM ot.mail WHERE recipient_agent_id=2 AND extra ? 'sound_retry_turn'",&[]).await.unwrap();
        let body:String=wake.get(1);
        assert!(wake.get::<_,i64>(0)==1 && body.contains("given earlier in the turn") && !body.contains("not taken yet"),"{body}");
        assert!(super::super::context_reset::sound_refused(&engine,1,2,23,"refused",None).await.unwrap());
        let row=client.query_one("SELECT session_id,extra ? 'handoff_due' FROM ot.agents WHERE id=2",&[]).await.unwrap();
        assert!(row.get::<_,Option<String>>(0).is_none() && row.get::<_,bool>(1),"no conversation to go back to: a fresh one with a handoff");
        drop(engine);
        drop(client);
        connection.await.unwrap();
    }
    #[test]
    fn context_retry_keeps_a_receipt_without_copying_authored_mail() {
        let original=json!({"uid":"original","sender":"@user","body":"PRIVATE ORIGINAL BODY","extra":{"context_retry_original":7}});
        let wake=json!({"uid":"wake","sender":"@system","body":"Recovery event","extra":{}});
        let row=mail_row(&[original.clone(),wake],None);
        assert!(!row.to_string().contains("PRIVATE ORIGINAL BODY"));
        assert_eq!(row["mail_ids"],json!(["original","wake"]));
        assert_eq!(row["context_retry_refs"],json!([{"id":"original","failed_turn":7}]));
        assert_eq!(row["segments"][0]["kind"],"text");
        assert_eq!(row["segments"][1]["rows"][0]["id"],"wake");
        assert!(row["segments"][0]["text"].as_str().unwrap().starts_with("Context-full recovery"));
        let mut refused=original.clone();refused["extra"]["no_sound"]=json!(7);
        assert!(mail_row(&[refused.clone()],None)["segments"][0]["text"].as_str().unwrap().starts_with("The provider refused the recording"));
        refused["extra"]["context_retry_original"]=json!(8);
        assert!(mail_row(&[refused],None)["segments"][0]["text"].as_str().unwrap().starts_with("Context-full recovery"),"a later retry for another reason");
        // Normal authored mail is unchanged, and prompt composition retains
        // the original body despite the transcript-only reference.
        let mut normal=original.clone();normal["extra"]=json!({});
        assert!(mail_row(&[normal],None).to_string().contains("PRIVATE ORIGINAL BODY"));
        assert!(prompt::turn_text(&[mail_of(&original)],"",&Default::default(),None).contains("PRIVATE ORIGINAL BODY"));
    }

    #[test]
    fn reaction_change_cards_prepend_to_mail_segment_without_fake_ids() {
        let wake = json!({
            "uid": "m-wake-1",
            "sender": "@user",
            "kind": "message",
            "body": "Next assignment",
            "created_at": "2026-12-07T11:28:00Z",
            "notice": false,
            "extra": {}
        });
        let rx_change = json!({
            "from": "@user",
            "kind": "reaction",
            "body": "Changed reaction: 😂 😮, removed 👍",
            "at": "2026-12-07T11:27:52.000Z",
            "notice": false,
            "reply_to": {
                "kind": "mail",
                "box": "user",
                "id": "mb75b2b4f6ee0",
                "from": "coordinator-opus",
                "at": "2026-12-07T11:25:00.000Z",
                "gist": "Orgtree 4.10.0-alpha.1 built"
            },
            "replies": [{
                "kind": "mail",
                "box": "user",
                "id": "mb75b2b4f6ee0",
                "from": "coordinator-opus",
                "at": "2026-12-07T11:25:00.000Z",
                "gist": "Orgtree 4.10.0-alpha.1 built"
            }]
        });
        let row = mail_row_with_reactions(&[wake], std::slice::from_ref(&rx_change), None);
        assert_eq!(row["mail_ids"], json!(["m-wake-1"]), "synthetic reaction change cards must not enter mail_ids");
        assert_eq!(row["segments"][0]["kind"], "mail");
        let rows = row["segments"][0]["rows"].as_array().expect("mail segment rows");
        assert_eq!(rows.len(), 2, "reaction change card precedes waking mail: {rows:?}");
        assert_eq!(rows[0]["kind"], "reaction");
        assert_eq!(rows[0]["from"], "@user");
        assert_eq!(rows[0]["body"], "Changed reaction: 😂 😮, removed 👍");
        assert_eq!(rows[0]["notice"], false);
        assert!(rows[0].get("id").is_none(), "change card omits id so it cannot become a broken reply target");
        assert_eq!(rows[0]["reply_to"]["id"], "mb75b2b4f6ee0");
        assert_eq!(rows[1]["id"], "m-wake-1");
        assert!(row["text"].as_str().unwrap().contains("Changed reaction: 😂 😮, removed 👍"));
        assert!(row["text"].as_str().unwrap().contains("Next assignment"));
    }
}

#[logged]
fn images_for(mails: &[Mail]) -> Vec<Value> {
    use base64::Engine as _;
    let mut out = Vec::new();
    for (path, media) in attached_pictures(mails) {
        if let Ok(bytes) = std::fs::read(path) {
            if bytes.len() < 5 * 1024 * 1024 {
                out.push(json!({ "type": "image", "source": { "type": "base64", "media_type": media,
                    "data": base64::engine::general_purpose::STANDARD.encode(bytes) } }));
            }
        }
    }
    out
}

/// An Edit/Write chip's diff from the CLI's structured patch.
#[logged]
fn patch_of(v: &Value) -> Option<Value> {
    let patch = v.pointer("/tool_use_result/structuredPatch").and_then(Value::as_array)?;
    let mut plus = 0;
    let mut minus = 0;
    let mut lines = Vec::new();
    let mut truncated = false;
    for h in patch {
        for l in h["lines"].as_array().cloned().unwrap_or_default() {
            let s = l.as_str().unwrap_or("");
            if s.starts_with('+') {
                plus += 1;
            } else if s.starts_with('-') {
                minus += 1;
            }
            if lines.len() < 200 {
                lines.push(json!(s));
            } else {
                truncated = true;
            }
        }
    }
    let mut d = json!({ "plus": plus, "minus": minus, "lines": lines });
    if truncated {
        d["truncated"] = json!(true);
    }
    Some(d)
}

/// The attached pictures, as (path, media type) (Muse sends each one's bytes, `musert::images`).
#[nolog]
fn attached_pictures(mails: &[Mail]) -> Vec<(String, &'static str)> {
    mails.iter().flat_map(|m| crate::runtime::attached_image::pictures(&m.attachments)).collect()
}

/// Only the pictures marked for a running turn (`attached_sound::give`), each message with just those.
#[nolog]
fn given_pictures(mails: &[Mail]) -> Vec<Mail> {
    mails.iter().map(|m| {
        let mut m = m.clone();
        if let Some(list) = m.attachments.as_array_mut() { list.retain(|a| a["given"] == "picture"); }
        m
    }).collect()
}

/// Was anything in these messages given as sound?
#[nolog]
fn given_sound(raw: &[Value]) -> bool {
    raw.iter().any(|m| m["attachments"].as_array().is_some_and(|l| l.iter().any(|a| a["given"] == "sound")))
}

/// An Antigravity ACP turn that has answered nothing since its last delivery. The API's error may be its only text.
#[nolog]
fn acp_silent(turn: &Turn) -> bool {
    let text = turn.acp_text.as_deref().and_then(|id| turn.rows.get(id)).and_then(|(_, row)| row["text"].as_str()).unwrap_or("");
    turn.acp_unsaved.is_empty()
        && turn.codex_row.as_deref().is_none_or(|id| turn.acp_text.as_deref() == Some(id))
        && (text.trim().is_empty() || (text.trim().lines().count() == 1 && agyrt::agy_api_error_in_text(text).is_some()))
}

/// The recordings given as sound, as Codex input items.
#[nolog]
fn codex_sounds(mails: &[Mail]) -> Vec<Value> {
    mails.iter().flat_map(|m| crate::runtime::attached_sound::codex_items(&m.attachments)).collect()
}

/// Image attachments as Codex input items. Codex reads the file by its content, so a received `.part` is fine.
fn codex_images(mails: &[Mail]) -> Vec<Value> {
    attached_pictures(mails)
        .into_iter()
        .filter(|(path, _)| std::path::Path::new(path).is_file())
        .map(|(path, _)| json!({ "type": "localImage", "path": path }))
        .collect()
}

/// A Codex tool item as (chip name, argument object).
#[logged]
fn codex_tool(item: &Value) -> Option<(String, Value)> {
    let args = |v: &Value| v.as_str().and_then(|s| serde_json::from_str::<Value>(s).ok()).unwrap_or_else(|| v.clone());
    let s = |k: &str| item[k].as_str().unwrap_or("").to_string();
    Some(match item["type"].as_str()? {
        "dynamicToolCall" => (item["tool"].as_str().unwrap_or("tool").to_string(), args(&item["arguments"])),
        "mcpToolCall" => (format!("mcp__{}__{}", item["server"].as_str().unwrap_or("mcp"), item["tool"].as_str().unwrap_or("tool")), args(&item["arguments"])),
        "commandExecution" => {
            let input: Map<String, Value> = ["command", "cwd", "description", "timeout", "timeout_ms", "yield_time_ms"]
                .iter().filter_map(|k| item.get(*k).map(|v| ((*k).to_string(), v.clone()))).collect();
            ("exec_command".into(), Value::Object(input))
        },
        "fileChange" => {
            let paths: Vec<String> = item["changes"]
                .as_array()
                .map(|a| a.iter().filter_map(|c| c["path"].as_str().map(str::to_string)).collect())
                .unwrap_or_default();
            ("apply_patch".into(), json!({ "path": paths.join(", "), "changes": item["changes"] }))
        }
        "webSearch" => ("web_search".into(), json!({ "query": s("query"), "action": item["action"] })),
        "imageView" => ("view_image".into(), json!({ "path": s("path") })),
        "collabAgentToolCall" => (item["tool"].as_str().unwrap_or("collaboration").to_string(),
            json!({ "prompt": s("prompt"), "model": item["model"], "reasoningEffort": item["reasoningEffort"],
                "receiverThreadIds": item["receiverThreadIds"] })),
        "subAgentActivity" => ("collaboration".into(), json!({ "agent": s("agentPath"), "action": s("kind") })),
        "sleep" => ("wait".into(), json!({ "duration_ms": item["durationMs"] })),
        "imageGeneration" => ("image_generation".into(), json!({ "prompt": s("revisedPrompt") })),
        _ => return None,
    })
}

/// A completed Codex tool item's result text, and whether it failed.
fn codex_result(item: &Value) -> (String, bool) {
    let status = item["status"].as_str().unwrap_or("").to_lowercase();
    let failed = item["success"] == json!(false)
        || !item["error"].is_null()
        || ["fail", "error", "declin"].iter().any(|x| status.contains(x));
    match item["type"].as_str().unwrap_or("") {
        "commandExecution" => {
            let mut body = item["aggregatedOutput"].as_str().unwrap_or("").to_string();
            let code = item["exitCode"].as_i64();
            if let Some(c) = code {
                if !body.is_empty() {
                    body.push('\n');
                }
                body.push_str(&format!("exit code {c}"));
            }
            (body, failed || code.map(|c| c != 0).unwrap_or(false))
        }
        "dynamicToolCall" => {
            let text = item["contentItems"]
                .as_array()
                .map(|a| a.iter().filter_map(|c| c["text"].as_str()).collect::<Vec<_>>().join("\n"))
                .unwrap_or_default();
            (text, failed)
        }
        "fileChange" => {
            let paths: Vec<String> = item["changes"]
                .as_array()
                .map(|a| a.iter().filter_map(|c| c["path"].as_str().map(str::to_string)).collect())
                .unwrap_or_default();
            (format!("{}{}", item["status"].as_str().unwrap_or("completed"), if paths.is_empty() { String::new() } else { format!(": {}", paths.join(", ")) }), failed)
        }
        "webSearch" => (
            if item["results"].is_null() { item["query"].as_str().unwrap_or("").to_string() } else { gist(&item["results"].to_string(), 2000) },
            failed,
        ),
        "mcpToolCall" => {
            let r = if !item["result"].is_null() { &item["result"] } else { &item["error"] };
            let text = r["content"]
                .as_array()
                .map(|a| a.iter().filter_map(|c| c["text"].as_str()).collect::<Vec<_>>().join("\n"))
                .filter(|t| !t.is_empty())
                .unwrap_or_else(|| r.as_str().map(str::to_string).unwrap_or_else(|| gist(&r.to_string(), 2000)));
            (text, failed)
        }
        _ => (item["status"].as_str().unwrap_or("completed").to_string(), failed),
    }
}

/// A Muse item drawn as a chip: (chip name, argument object). A tool call's
/// `args` is the model's JSON verbatim; a kind this engine does not know is
/// drawn by its name and the host's one-line `fallbackText` (MSP: unknown
/// kinds render generically).
#[logged]
fn muse_tool(item: &Value) -> (String, Value) {
    let s = |k: &str| item[k].as_str().unwrap_or("").to_string();
    match item["kind"].as_str().unwrap_or("") {
        "toolCall" => {
            let args = item["args"].as_str().and_then(|a| serde_json::from_str::<Value>(a).ok()).unwrap_or_else(|| json!({}));
            (item["tool"].as_str().unwrap_or("tool").to_string(), args)
        }
        "subagent" => ("subagent".into(), json!({ "role": s("role"), "objective": s("objective"), "subagent": s("subagentId") })),
        "reminderChild" => ("reminder".into(), json!({ "reminder": s("reminderAgentId"), "blocking": item["blocking"] })),
        "workflow" => ("workflow".into(), json!({ "script": s("scriptId"), "phase": s("declaredPhase") })),
        "userShell" => ("shell".into(), json!({ "command": s("commandText") })),
        other => (if other.is_empty() { "item".into() } else { other.to_string() }, json!({ "summary": s("fallbackText") })),
    }
}

/// A settled Muse item's visible result, and whether it failed (MSP: any
/// terminal status but `completed`).
#[logged]
fn muse_result(item: &Value) -> (String, bool) {
    let status = item["status"].as_str().unwrap_or("completed");
    let failed = status != "completed";
    let reason = item["failureReason"].as_str().or(item["failureKind"].as_str());
    let text = match item["kind"].as_str().unwrap_or("") {
        "toolCall" | "userShell" => item["visibleOutput"].as_str().map(str::to_string),
        "subagent" => item.pointer("/result/summary").or(item.pointer("/result/text")).and_then(Value::as_str).map(str::to_string),
        "workflow" => item["finalSummary"].as_str().or(item["message"].as_str()).map(str::to_string),
        _ => None,
    }
    .filter(|t| !t.is_empty())
    .or_else(|| reason.map(str::to_string))
    .or_else(|| item["fallbackText"].as_str().map(str::to_string))
    .unwrap_or_else(|| status.to_string());
    (text, failed)
}

/// A checklist's steps (Codex's plan, Muse's todo list) as the desk's todo
/// items.
#[logged]
fn plan_todos(steps: &[Value]) -> Vec<Value> {
    steps
        .iter()
        .filter_map(|s| {
            let step = s["step"].as_str()?;
            let status = match s["status"].as_str().unwrap_or("pending") {
                "inProgress" => "in_progress",
                "completed" => "completed",
                _ => "pending",
            };
            Some(json!({ "content": step, "status": status, "activeForm": step }))
        })
        .collect()
}

/// The turn's newest call of a tool, a chip of that name or shown as the
/// checklist for it: its row's key and its id. Newest is the latest row, then
/// the latest place in it.
#[nolog] // the turn's rows (bulk)
fn newest_call(rows: &HashMap<String, (i64, Value)>, tools: &HashMap<String, String>, tool: &str) -> Option<(String, String)> {
    let mut newest: Option<((i64, usize), String, String)> = None;
    for (id, key) in tools {
        let Some((seq, row)) = rows.get(key) else { continue };
        let Some(at) = row["tools"].as_array().and_then(|a| a.iter()
            .position(|c| c["id"] == id.as_str() && (c["name"] == tool || c["native_tool"] == tool))) else { continue };
        if newest.as_ref().is_none_or(|(pos, _, _)| (*seq, at) > *pos) {
            newest = Some(((*seq, at), key.clone(), id.clone()));
        }
    }
    newest.map(|(_, key, id)| (key, id))
}

/// The todo list a call wrote, on that call's chip: shown as the checklist
/// chip (`TodoWrite`, the name the transcript and the progress panel read),
/// with the call's own tool name kept in `native_tool`.
#[logged]
fn muse_todo_chip(chip: &mut Value, tool: &str, todos: &[Value]) {
    chip["native_tool"] = json!(tool);
    chip["name"] = json!("TodoWrite");
    chip["arg"] = json!("todos");
    chip["todos"] = json!(todos);
}

/// A settled Muse call's result on its chip: the input it ran with, the
/// output (clipped) and its line count, when it ended, and the error when it
/// failed.
#[nolog] // the call's output (muse_result logs the item)
fn muse_settle_chip(chip: &mut Value, item: &Value, input: &Value, text: &str, failed: bool) {
    let (clipped, truncated) = convo::clip(text, 4000);
    chip["input"] = input.clone();
    chip["result"] = json!(clipped);
    chip["result_lines"] = json!(text.lines().count());
    chip["ended_at"] = json!(now_iso());
    let refs = convo::tool_refs(chip["name"].as_str().unwrap_or(""), input, Some(text));
    chip["refs"] = refs;
    if truncated || item["truncated"] == true {
        chip["truncated"] = json!(true);
    }
    if failed {
        chip["error"] = json!(gist(text, 500));
    }
}

/// What an idle agent is woken with when a command Muse moved to the
/// background has finished: the command and how it ended. Never its output:
/// Muse puts that into the session itself, once.
#[logged]
fn muse_finished_note(bg: &MuseBg, item: &Value) -> String {
    let reason = item["failureReason"].as_str().filter(|r| !r.is_empty());
    let how = match (item["status"].as_str().unwrap_or("completed"), reason) {
        ("completed", _) => "it completed".to_string(),
        ("failed", Some(r)) => format!("it failed: {r}"),
        ("cancelled", Some(r)) => format!("it was cancelled: {r}"),
        ("cancelled", None) => "it was cancelled".to_string(),
        (other, Some(r)) => format!("it ended {other}: {r}"),
        (other, None) => format!("it ended {other}"),
    };
    format!(
        "Your background command has finished ({how}): {} `{}`. Muse has put its output and exit status into your context; \
         this message only wakes you so you can act on them.",
        bg.name,
        gist(&bg.arg, 300)
    )
}

/// What the agent is told when its Muse host ends while commands it moved to
/// the background still run: they ended with the host and no result will
/// arrive.
#[logged]
fn muse_lost_note(lost: &[(String, MuseBg)], reason: &str) -> String {
    let list = lost.iter().take(20).map(|(_, b)| format!("- {} `{}`", b.name, gist(&b.arg, 200))).collect::<Vec<_>>().join("\n");
    let more = if lost.len() > 20 { format!("\n… and {} more", lost.len() - 20) } else { String::new() };
    let (what, them) = if lost.len() == 1 { ("A command you ran in the background".to_string(), "it") } else {
        (format!("{} commands you ran in the background", lost.len()), "them")
    };
    format!(
        "{what} did not finish: the Muse host running {them} stopped ({reason}), and a command Muse runs ends with its host. \
         No result will arrive for:\n{list}{more}\nCheck the real state (files, processes) before relying on {them}, and run \
         {them} again if you still need {them}."
    )
}

/// A Claude background task's end on its chip: what the command printed
/// (clipped), or for any other task the CLI's summary; the line count and the
/// end time; and the summary as the error when it did not complete. A failed
/// shell command keeps its full output for reading on demand.
#[nolog] // the command's output
fn claude_settle_chip(chip: &mut Value, text: &str, more: bool, status: &str, summary: &str) {
    let failed = status != "completed";
    let (clipped, cut) = convo::clip(text, 4000);
    chip["result"] = json!(clipped);
    chip["result_lines"] = json!(text.lines().count());
    chip["ended_at"] = json!(now_iso());
    let refs = convo::tool_refs(chip["name"].as_str().unwrap_or(""), &chip["input"], Some(text));
    chip["refs"] = refs;
    if cut || more {
        chip["truncated"] = json!(true);
    }
    if failed {
        chip["error"] = json!(gist(if summary.is_empty() { status } else { summary }, 500));
    }
    convo::retain_failed_shell_output(chip, text, failed, more);
}

/// What an idle agent is woken with when a background task of its Claude
/// Code CLI has ended: the call (as its chip names it) and how it ended.
/// Never its output: the CLI hands the model its notification (status, exit
/// code, output file) itself, once.
#[logged]
fn claude_finished_note(bg: Option<&ClaudeBg>, v: &Value) -> String {
    let status = v["status"].as_str().unwrap_or("completed");
    let code = tasks::reported_exit_code(v).map(|c| format!(", exit code {c}")).unwrap_or_default();
    let how = match status {
        "completed" => format!("it completed{code}"),
        "failed" => format!("it failed{code}"),
        "stopped" | "killed" | "cancelled" => format!("it was {status}{code}"),
        other => format!("it ended {other}{code}"),
    };
    let (what, label) = match bg {
        Some(b) => (if b.shell { "command" } else { "task" }, format!("{} `{}`", b.name, gist(&b.arg, 300))),
        None => ("task", format!("`{}`", gist(v["summary"].as_str().unwrap_or("a background task"), 300))),
    };
    format!(
        "Your background {what} has finished ({how}): {label}. Claude Code has put its notification (status, exit code and \
         output file) into your context; this message only wakes you so you can act on it."
    )
}

#[cfg(test)]
mod print_tests {
    use super::*;

    #[nolog]
    fn print(prompt: &str, notes: Option<&str>) -> Fingerprint {
        let parts = PRINT_PARTS.iter().map(|k| (*k, if *k == "system_prompt" { prompt.to_string() } else { format!("{k}-1") })).collect();
        Fingerprint { parts, org_notes: notes.map(str::to_string), instructions: None, compact_at: None }
    }

    /// Another agent's edit of the org's shared notes leaves a warm CLI
    /// usable (coordinator ruling (b), 2026-10-13), and the notes' digest
    /// survives an engine restart beside the parts.
    /// A text-only change of the system prompt keeps a warm Claude CLI (the changed
    /// sections ride its next turn: runtime/prompt_sections.rs); any other part still respawns.
    #[test]
    fn a_prompt_text_change_alone_keeps_a_warm_claude_cli() {
        let a = print("p", None);
        assert!(a.same_but_prompt_text(&print("q", None)));
        assert!(a.same_but_prompt_text(&a.clone()));
        let mut other = print("q", None);
        other.parts.iter_mut().find(|(k, _)| *k == "tools").unwrap().1 = "tools-2".into();
        assert!(!a.same_but_prompt_text(&other), "a tools change still respawns");
        let mut folders = print("p", None);
        folders.parts.iter_mut().find(|(k, _)| *k == "folders").unwrap().1 = "x".into();
        assert!(!a.same_but_prompt_text(&folders));
    }

    #[test]
    fn org_notes_never_make_a_warm_cli_stale_and_are_kept_across_restarts() {
        let a = print("p", Some("n1"));
        assert_eq!(a, print("p", Some("n2")));
        assert!(a.changed(&print("p", Some("n2"))).is_empty());
        assert_ne!(a, print("q", Some("n1")));
        let back = Fingerprint::from_json(&a.to_json()).unwrap();
        assert_eq!((back.org_notes.as_deref(), &back.parts), (Some("n1"), &a.parts));
        // a fingerprint saved before the notes existed reads, their digest unknown
        let old = json!(a.parts.iter().map(|(k, v)| json!([k, v])).collect::<Vec<_>>());
        let back = Fingerprint::from_json(&old).unwrap();
        assert_eq!((back.org_notes, back.parts), (None, a.parts));
    }

    #[test]
    fn private_file_and_threshold_metadata_roundtrip_without_changing_launch_equality() {
        let a = print("p", Some("n"));
        let mut b = a.clone();
        let mut files = super::super::next_turn::Instructions::default();
        files.text(std::path::Path::new("not-a-real-file.md"), "own_scratch", "private instruction");
        b.instructions = Some(files);
        b.compact_at = Some(0.7);
        assert_eq!(a, b);
        let saved = b.to_json();
        assert!(!saved.to_string().contains("private instruction"));
        let restored = Fingerprint::from_json(&saved).unwrap();
        assert_eq!(restored.compact_at, Some(0.7));
        let rows = restored.instructions.as_ref().unwrap().compare(b.instructions.as_ref());
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["status"], "unchanged");
    }
}

/// Follow one Muse tool call of the running turn: in flight (and whether
/// Muse moved it to the background, which it does by itself to a shell
/// command still running after about 10 s) until its item settles, when its
/// record is returned.
#[nolog] // every tool item event, with the item's output
fn muse_track_tool(tools: &mut HashMap<String, MuseTool>, id: &str, item: &Value, done: bool) -> Option<MuseTool> {
    if done {
        return tools.remove(id);
    }
    let background = item["background"].as_bool() == Some(true)
        || item.pointer("/backgroundStatus/state").and_then(Value::as_str) == Some("backgrounded");
    let call = tools.entry(id.to_string()).or_insert_with(|| MuseTool {
        name: item["tool"].as_str().filter(|s| !s.is_empty()).unwrap_or("tool").to_string(),
        background: false,
        stop_asked: None,
    });
    call.background |= background;
    None
}

/// The tool calls a silent Muse turn is waiting on, all to be stopped. None
/// when the silence is the model's (nothing in flight but background work)
/// or a call Orgtree already stopped is still in flight: that stop did not
/// take, so the turn ends as before instead of waiting on it again.
#[logged]
fn muse_silent_calls(tools: &HashMap<String, MuseTool>) -> Option<Vec<String>> {
    let waiting: Vec<(&String, &MuseTool)> = tools.iter().filter(|(_, c)| !c.background).collect();
    if waiting.is_empty() || waiting.iter().any(|(_, c)| c.stop_asked.is_some()) {
        return None;
    }
    let mut ids: Vec<String> = waiting.into_iter().map(|(id, _)| id.clone()).collect();
    ids.sort();
    Some(ids)
}

/// What a Muse turn is told when Orgtree stops its silent tool calls.
#[logged]
fn muse_silence_note(names: &[String], limit_s: u64) -> String {
    let span = span_text(limit_s);
    match names {
        [one] => format!("Orgtree stopped your {one} call: it produced no output for {span}, the silence limit for a turn. \
                          Treat that call as failed and carry on with your turn."),
        many => format!("Orgtree stopped your {} tool calls ({}): they produced no output for {span}, the silence limit for a turn. \
                         Treat those calls as failed and carry on with your turn.", many.len(), many.join(", ")),
    }
}

/// A limit in seconds in words; whole minutes as minutes.
#[logged]
fn span_text(s: u64) -> String {
    let (n, unit) = if s >= 60 && s % 60 == 0 { (s / 60, "minute") } else { (s, "second") };
    format!("{n} {unit}{}", if n == 1 { "" } else { "s" })
}

#[cfg(test)]
mod muse_silence_tests {
    use super::*;

    fn started(tools: &mut HashMap<String, MuseTool>, id: &str, tool: &str) {
        muse_track_tool(tools, id, &json!({ "itemId": id, "kind": "toolCall", "tool": tool, "status": "inProgress" }), false);
    }

    #[test]
    fn muse_silence_stops_each_waiting_call_once() {
        let mut tools = HashMap::new();
        assert_eq!(muse_silent_calls(&tools), None, "nothing in flight: the model is silent");
        started(&mut tools, "b", "powershell");
        started(&mut tools, "a", "mcp__slow__wait");
        assert_eq!(muse_silent_calls(&tools), Some(vec!["a".to_string(), "b".to_string()]));
        // a stop asked a whole limit ago that did not take: the turn ends as before
        tools.get_mut("a").unwrap().stop_asked = Some((Instant::now(), 600));
        assert_eq!(muse_silent_calls(&tools), None);
        // once the stopped call settles, a later silent call is stopped in its turn
        let gone = muse_track_tool(&mut tools, "a", &json!({ "itemId": "a", "kind": "toolCall", "status": "cancelled" }), true);
        assert_eq!(gone.and_then(|c| c.stop_asked).map(|(_, limit)| limit), Some(600));
        assert_eq!(muse_silent_calls(&tools), Some(vec!["b".to_string()]));
    }

    #[test]
    fn muse_background_work_is_not_the_turns_silence() {
        let mut tools = HashMap::new();
        started(&mut tools, "x", "powershell");
        // Muse moved it to the background by itself (measured shape, 1.4.6)
        muse_track_tool(&mut tools, "x", &json!({ "itemId": "x", "kind": "toolCall", "tool": "powershell", "status": "inProgress",
            "backgroundStatus": { "state": "backgrounded", "detail": "{}" } }), false);
        assert!(tools["x"].background);
        assert_eq!(muse_silent_calls(&tools), None);
        started(&mut tools, "y", "read_file");
        muse_track_tool(&mut tools, "y", &json!({ "itemId": "y", "kind": "toolCall", "status": "inProgress", "background": true }), false);
        assert!(tools["y"].background && tools["y"].name == "read_file", "a later update keeps the name and the flag");
        assert_eq!(muse_silent_calls(&tools), None);
    }

    #[test]
    fn a_todo_list_lands_on_the_call_that_wrote_it() {
        // Muse 1.4.6's list (measured 2026-10-14): `text`, camelCase statuses
        let plan: Vec<Value> = [("inProgress", "Locate the old project"), ("pending", "Design the app"), ("completed", "Read the brief")]
            .iter().map(|(s, t)| json!({ "step": t, "status": s })).collect();
        let todos = plan_todos(&plan);
        assert_eq!(todos.iter().map(|t| t["status"].as_str().unwrap()).collect::<Vec<_>>(), ["in_progress", "pending", "completed"]);
        assert_eq!(todos[0], json!({ "content": "Locate the old project", "status": "in_progress", "activeForm": "Locate the old project" }));
        // the turn's newest write_todos call: a later row, then a later place in a row
        let chip = |id: &str, name: &str| json!({ "id": id, "name": name, "arg": "", "started_at": "2026-10-14T17:31:54Z" });
        let rows: HashMap<String, (i64, Value)> = HashMap::from([
            ("r1".to_string(), (5, json!({ "tools": [chip("w1", "write_todos"), chip("p1", "powershell")] }))),
            ("r2".to_string(), (9, json!({ "tools": [chip("w2", "write_todos"), chip("w3", "write_todos"), chip("p2", "powershell")] }))),
        ]);
        let tools: HashMap<String, String> = [("w1", "r1"), ("p1", "r1"), ("w2", "r2"), ("w3", "r2"), ("p2", "r2")]
            .iter().map(|(i, k)| (i.to_string(), k.to_string())).collect();
        assert_eq!(newest_call(&rows, &tools, "write_todos"), Some(("r2".to_string(), "w3".to_string())));
        assert_eq!(newest_call(&rows, &tools, "read_file"), None, "no such call: the plan chip instead");
        // the call's own chip becomes the checklist, its id and timing kept
        let mut c = chip("w3", "write_todos");
        muse_todo_chip(&mut c, "write_todos", &todos);
        assert_eq!((c["name"].as_str(), c["arg"].as_str(), c["native_tool"].as_str()), (Some("TodoWrite"), Some("todos"), Some("write_todos")));
        assert_eq!((c["id"].as_str(), c["started_at"].as_str()), (Some("w3"), Some("2026-10-14T17:31:54Z")));
        assert_eq!(c["todos"], json!(todos));
        // a second list from the same call finds it again by its own tool name
        let rows: HashMap<String, (i64, Value)> = HashMap::from([("r2".to_string(), (9, json!({ "tools": [c] })))]);
        let tools = HashMap::from([("w3".to_string(), "r2".to_string())]);
        assert_eq!(newest_call(&rows, &tools, "write_todos"), Some(("r2".to_string(), "w3".to_string())));
    }

    /// A command Muse moved to the background and that finished after its
    /// turn: the chip gets its result, and the agent's wake message names the
    /// command and how it ended but never repeats the output, which Muse
    /// delivers itself (measured item shapes, 1.4.6).
    #[test]
    fn muse_background_results_land_on_the_chip_and_the_wake_names_the_outcome() {
        let bg = MuseBg { seq: 7, name: "powershell".into(), arg: "Start-Sleep -Seconds 15; Write-Output MARK".into() };
        let done = json!({ "itemId": "x", "kind": "toolCall", "tool": "powershell", "status": "completed", "visibleOutput": "MARK\r\n" });
        let failed = json!({ "itemId": "x", "kind": "toolCall", "tool": "powershell", "status": "failed",
                             "failureReason": "process exited with status 3", "visibleOutput": "MARK\r\n" });
        let note = muse_finished_note(&bg, &done);
        assert!(note.contains("has finished (it completed): powershell `Start-Sleep -Seconds 15; Write-Output MARK`"), "{note}");
        assert!(note.contains("Muse has put its output and exit status into your context"), "{note}");
        let note = muse_finished_note(&bg, &failed);
        assert!(note.contains("(it failed: process exited with status 3)"), "{note}");
        let cancelled = json!({ "status": "cancelled", "failureReason": "cancelled by runtime client" });
        assert!(muse_finished_note(&bg, &cancelled).contains("(it was cancelled: cancelled by runtime client)"));
        // the arg names the marker (it is the command); the output's line never travels on its own
        assert!(!muse_finished_note(&bg, &failed).contains("MARK\r\n"));

        let input = json!({ "command": "Start-Sleep -Seconds 15; Write-Output MARK" });
        let mut chip = json!({ "id": "x", "name": "powershell", "arg": bg.arg, "started_at": "2026-10-13T21:29:00Z" });
        let (text, bad) = muse_result(&done);
        muse_settle_chip(&mut chip, &done, &input, &text, bad);
        assert_eq!((chip["result"].as_str(), chip["result_lines"].as_u64(), chip.get("error")), (Some("MARK\r\n"), Some(1), None));
        assert!(chip["ended_at"].is_string() && chip["input"] == input);
        let (text, bad) = muse_result(&failed);
        muse_settle_chip(&mut chip, &failed, &input, &text, bad);
        assert!(bad && chip["error"].is_string());
    }

    #[test]
    fn muse_background_commands_lost_with_their_host_are_listed_once() {
        let b = |seq: i64, arg: &str| (format!("i{seq}"), MuseBg { seq, name: "powershell".into(), arg: arg.into() });
        let one = muse_lost_note(&[b(1, "npm test")], "the host was stopped");
        assert!(one.starts_with("A command you ran in the background did not finish: the Muse host running it stopped (the host was stopped)"), "{one}");
        assert!(one.contains("No result will arrive for:\n- powershell `npm test`\n") && one.contains("run it again"), "{one}");
        let two = muse_lost_note(&[b(1, "npm test"), b(2, "cargo build")], "the host exited: crashed");
        assert!(two.starts_with("2 commands you ran in the background did not finish") && two.contains("- powershell `cargo build`"), "{two}");
        let many: Vec<(String, MuseBg)> = (0..23).map(|i| b(i, "x")).collect();
        let note = muse_lost_note(&many, "r");
        assert_eq!(note.matches("\n- powershell").count(), 20);
        assert!(note.contains("… and 3 more"), "{note}");
    }

    #[test]
    fn muse_silence_note_names_the_call_and_the_limit() {
        assert_eq!(span_text(600), "10 minutes");
        assert_eq!(span_text(60), "1 minute");
        assert_eq!(span_text(90), "90 seconds");
        assert_eq!(span_text(1), "1 second");
        let one = muse_silence_note(&["powershell".to_string()], 600);
        assert!(one.contains("your powershell call") && one.contains("no output for 10 minutes") && one.contains("silence limit"), "{one}");
        let two = muse_silence_note(&["a".to_string(), "b".to_string()], 3);
        assert!(two.contains("your 2 tool calls (a, b)") && two.contains("3 seconds"), "{two}");
    }
}

#[cfg(test)]
mod claude_bg_tests {
    use super::*;

    fn bash() -> ClaudeBg {
        ClaudeBg { seq: 7, tool: "toolu_1".into(), name: "Bash".into(), arg: "npm run build".into(), shell: true }
    }

    #[test]
    fn the_wake_note_names_the_call_and_how_it_ended_never_its_output() {
        let done = json!({ "status": "completed", "summary": "Background command \"npm run build\" completed (exit code 0)",
                           "output_file": r"C:\t\b1.output" });
        let note = claude_finished_note(Some(&bash()), &done);
        assert!(note.starts_with("Your background command has finished (it completed, exit code 0): Bash `npm run build`."), "{note}");
        assert!(note.contains("this message only wakes you"), "{note}");
        let failed = json!({ "status": "failed", "summary": "Background command \"node exit.js\" failed with exit code 3" });
        assert!(claude_finished_note(Some(&bash()), &failed).contains("(it failed, exit code 3)"));
        let killed = json!({ "status": "killed", "summary": "Background command \"npm run build\" was killed" });
        assert!(claude_finished_note(Some(&bash()), &killed).contains("(it was killed)"));
        let agent = ClaudeBg { shell: false, name: "Agent".into(), arg: "review the diff".into(), ..bash() };
        assert!(claude_finished_note(Some(&agent), &done).starts_with("Your background task has finished (it completed, exit code 0): Agent `review the diff`."));
        let unknown = claude_finished_note(None, &done);
        assert!(unknown.contains("`Background command \"npm run build\" completed (exit code 0)`"), "{unknown}");
    }

    #[test]
    fn a_settled_chip_shows_the_output_and_a_failed_one_keeps_it() {
        let mut chip = json!({ "id": "toolu_1", "name": "Bash", "arg": "npm test", "input": { "command": "npm test", "run_in_background": true },
                               "result": "Command running in background with ID: b1." });
        claude_settle_chip(&mut chip, "ok 1\nok 2\n", false, "completed", "Background command \"npm test\" completed (exit code 0)");
        assert_eq!(chip["result"], "ok 1\nok 2\n");
        assert_eq!(chip["result_lines"], 2);
        assert!(chip["error"].is_null() && chip["truncated"].is_null() && chip["ended_at"].is_string(), "{chip}");
        let mut failed = json!({ "id": "toolu_2", "name": "Bash", "arg": "npm test", "input": { "command": "npm test" } });
        claude_settle_chip(&mut failed, "not ok 3\n", true, "failed", "Background command \"npm test\" failed with exit code 1");
        assert_eq!(failed["error"], "Background command \"npm test\" failed with exit code 1");
        assert_eq!(failed["truncated"], true);
        assert_eq!(failed["failed_shell_output"]["output"], "not ok 3\n");
        // a background subagent's chip gets the CLI's summary
        let mut agent = json!({ "id": "toolu_3", "name": "Agent", "arg": "review", "input": { "prompt": "review" } });
        claude_settle_chip(&mut agent, "Agent \"review\" completed", false, "completed", "Agent \"review\" completed");
        assert_eq!(agent["result"], "Agent \"review\" completed");
        assert!(agent.get("failed_shell_output").is_none());
    }
}

#[cfg(test)]
mod session_end_tests {
    use super::*;

    /// The user, 2026-10-16 11:03Z: a turn the sign-out cut off resumes at
    /// once, as after an engine restart mid-turn; a turn that was
    /// interrupted, halted, timed out or retired does not.
    #[test]
    fn only_a_turn_the_session_cut_off_continues() {
        assert!(may_be_session_end(true, true, false));
        assert!(!may_be_session_end(true, true, true), "a deliberate end never resumes");
        assert!(!may_be_session_end(false, true, false), "a CLI the engine started ends with no session");
        assert!(!may_be_session_end(true, false, false), "no turn, nothing to resume");
    }

    use crate::runtime::session_host::Host;
    const B: Host = Host { session: 7, helper: (700, 11) };
    const A: (u32, (u32, u64)) = (2, (200, 22));

    /// rig-sol-b's finding on 0bc97a4 (2026-10-16 13:27Z): with helpers in two
    /// of the user's sessions, a CLI whose own helper went (its session ended)
    /// while the other stays must see its session end, so its cut turn resumes.
    #[test]
    fn a_cli_sees_its_own_helper_go_while_another_stays() {
        assert!(helper_gone(B, &[A]));
    }

    /// The same: a later helper in its session, or a later process with its
    /// helper's pid, is not the helper that started it.
    #[test]
    fn a_later_helper_in_its_session_is_not_its_own() {
        assert!(helper_gone(B, &[A, (7, (701, 33))]), "another helper in session 7");
        assert!(helper_gone(B, &[A, (7, (700, 44))]), "a later process with B's pid");
    }

    /// While its own helper hosts, its exit is no session end; with no helper
    /// left it is.
    #[test]
    fn its_own_live_helper_keeps_it() {
        assert!(!helper_gone(B, &[A, (7, (700, 11))]));
        assert!(!helper_gone(B, &[(7, (700, 11))]));
        assert!(helper_gone(B, &[]));
    }
}

#[cfg(test)]
mod claude_thinking_time_tests {
    use super::*;
    use std::time::Duration;

    fn stream(t: &mut Turn, ev: Value, at: Instant) { t.observe_claude_thought(&ev, at); }
    fn begin(t: &mut Turn, mid: &str, at: Instant) {
        stream(t, json!({"type":"message_start","message":{"id":mid}}), at);
    }
    fn start(t: &mut Turn, index: u64, kind: &str, at: Instant) {
        stream(t, json!({"type":"content_block_start","index":index,"content_block":{"type":kind}}), at);
    }
    fn stop(t: &mut Turn, index: u64, at: Instant) {
        stream(t, json!({"type":"content_block_stop","index":index}), at);
    }
    fn land(t: &mut Turn, row: &mut Value, mid: &str, kind: &str, at: Instant) {
        t.append_claude_thought(row, &json!({"type":kind,"thinking":"Synthetic reasoning"}), mid, at);
    }

    #[test]
    fn completed_claude_block_keeps_stop_time_through_delayed_finalization_and_reload() {
        let mut t=Turn::new(1,false); let at=Instant::now(); let mut row=json!({"role":"assistant","text":"","content_blocks":[]});
        begin(&mut t,"m",at); start(&mut t,0,"thinking",at);
        stop(&mut t,0,at+Duration::from_secs(125));
        land(&mut t,&mut row,"m","thinking",at+Duration::from_secs(300));
        assert_eq!(row["thinking"],"Synthetic reasoning","actual native thought assembly must execute");
        let loaded:Value=serde_json::from_str(&row.to_string()).unwrap();
        assert_eq!(loaded["content_blocks"][0]["think_secs"],125.0);
        assert_eq!(loaded["think_secs"],125.0);
        if let Ok(path)=std::env::var("CLAUDE_THOUGHT_FIXTURE") {
            std::fs::write(path,loaded.to_string()).unwrap();
        }
    }
    #[test]
    fn separate_blocks_and_sealed_thinking_keep_their_own_durations() {
        let mut t=Turn::new(1,false); let at=Instant::now(); let mut row=json!({"role":"assistant","text":"","content_blocks":[]});
        begin(&mut t,"m",at); start(&mut t,0,"thinking",at);
        start(&mut t,0,"thinking",at+Duration::from_secs(20)); // duplicate never resets
        start(&mut t,1,"text",at+Duration::from_secs(30));
        stop(&mut t,1,at+Duration::from_secs(40)); // other blocks never stop the thought
        stop(&mut t,0,at+Duration::from_secs(60));
        stop(&mut t,0,at+Duration::from_secs(90));
        land(&mut t,&mut row,"m","thinking",at+Duration::from_secs(120));
        start(&mut t,2,"redacted_thinking",at+Duration::from_secs(130));
        stop(&mut t,2,at+Duration::from_secs(132));
        land(&mut t,&mut row,"m","redacted_thinking",at+Duration::from_secs(140));
        assert_eq!(row["content_blocks"][0]["think_secs"],60.0);
        assert_eq!(row["content_blocks"][1]["think_secs"],2.0);
        assert!(row["content_blocks"][1]["sealed"].as_bool().unwrap());
        assert!(row.get("think_secs").is_none(),"no ambiguous whole-row duration for multiple thoughts");
    }
    #[test]
    fn unobserved_history_and_other_messages_never_borrow_a_clock() {
        let mut t=Turn::new(1,false); let at=Instant::now();
        begin(&mut t,"a",at); start(&mut t,0,"thinking",at);
        let mut historic=json!({"role":"assistant","text":"","content_blocks":[]}); land(&mut t,&mut historic,"history","thinking",at+Duration::from_secs(300));
        assert!(historic.get("think_secs").is_none());
        assert!(historic["content_blocks"][0].get("think_secs").is_none());
        let mut current=json!({"role":"assistant","text":"","content_blocks":[]}); land(&mut t,&mut current,"a","thinking",at+Duration::from_secs(7));
        assert_eq!(current["content_blocks"][0]["think_secs"],7.0,"final native block is an observed end if stop is absent");
        let mut replay=json!({"role":"assistant","text":"","content_blocks":[]}); land(&mut t,&mut replay,"a","thinking",at+Duration::from_secs(20));
        assert!(replay.get("think_secs").is_none(),"consumed timing cannot be replayed");
        begin(&mut t,"b",at+Duration::from_secs(30));
        let mut next=json!({"role":"assistant","text":"","content_blocks":[]}); land(&mut t,&mut next,"b","thinking",at+Duration::from_secs(99));
        assert!(next.get("think_secs").is_none());
    }

    #[test]
    fn adjacent_grouping_sums_only_fully_measured_blocks() {
        let mut t=Turn::new(1,false); let at=Instant::now();
        let mut row=json!({"role":"assistant","text":"","content_blocks":[]});
        begin(&mut t,"m",at); start(&mut t,0,"thinking",at);
        stop(&mut t,0,at+Duration::from_secs(3));
        land(&mut t,&mut row,"m","thinking",at+Duration::from_secs(5));
        start(&mut t,1,"thinking",at+Duration::from_secs(10));
        stop(&mut t,1,at+Duration::from_secs(14));
        land(&mut t,&mut row,"m","thinking",at+Duration::from_secs(20));
        assert_eq!(row["content_blocks"].as_array().unwrap().len(),1);
        assert_eq!(row["content_blocks"][0]["think_secs"],7.0);
        assert_eq!(row["think_secs"],7.0);
        land(&mut t,&mut row,"m","thinking",at+Duration::from_secs(30));
        assert!(row["content_blocks"][0].get("think_secs").is_none());
        assert!(row.get("think_secs").is_none(),"partial timing must not be presented as the entire group");
    }

    #[test]
    fn reported_thinking_duration_wins_and_invalid_values_fall_back_to_measured_time() {
        let at=Instant::now();
        for (reported,expected) in [(json!({"duration_ms":42000}),42.0),
            (json!({"think_secs":0}),0.0), (json!({"thinking_duration_ms":9000}),9.0),
            (json!({"duration_ms":-1}),125.0), (json!({"duration_ms":"unknown"}),125.0)] {
            let mut t=Turn::new(1,false);begin(&mut t,"m",at);start(&mut t,0,"thinking",at);
            stop(&mut t,0,at+Duration::from_secs(125));
            let mut block=json!({"type":"thinking","thinking":"Synthetic reasoning"});
            block.as_object_mut().unwrap().extend(reported.as_object().unwrap().clone());
            let mut row=json!({"role":"assistant","text":"","content_blocks":[]});
            t.append_claude_thought(&mut row,&block,"m",at+Duration::from_secs(300));
            assert_eq!(row["content_blocks"][0]["think_secs"],expected,"provider timing is authoritative only when numeric, finite and nonnegative");
            if expected == 42.0 {
                if let Ok(path)=std::env::var("CLAUDE_REPORTED_FIXTURE") { std::fs::write(path,row.to_string()).unwrap(); }
            }
        }
        let mut t=Turn::new(1,false);begin(&mut t,"m",at);
        stream(&mut t,json!({"type":"content_block_start","index":0,"content_block":{"type":"thinking","duration_ms":17000}}),at);
        stream(&mut t,json!({"type":"content_block_stop","index":0,"thinking_duration_ms":23000}),at+Duration::from_secs(125));
        let mut row=json!({"role":"assistant","text":"","content_blocks":[]});
        land(&mut t,&mut row,"m","thinking",at+Duration::from_secs(300));
        assert_eq!(row["think_secs"],23.0,"stream block timing wins over computed time");
        let mut history=json!({"role":"assistant","text":"","content_blocks":[]});
        t.append_claude_thought(&mut history,&json!({"type":"redacted_thinking","duration_ms":8000}),"history",at);
        assert_eq!(history["think_secs"],8.0,"a transmitted historical duration needs no fabricated start");
        begin(&mut t,"next",at);start(&mut t,0,"thinking",at);
        stop(&mut t,0,at+Duration::from_secs(3));
        stream(&mut t,json!({"type":"result","duration_ms":999000}),at+Duration::from_secs(4));
        let mut next=json!({"role":"assistant","text":"","content_blocks":[]});
        land(&mut t,&mut next,"next","thinking",at+Duration::from_secs(5));
        assert_eq!(next["think_secs"],3.0,"whole-turn runtime is never a thinking clock");
    }
}

#[cfg(test)]
mod incomplete_response_tests {
    use super::*;
    #[test]
    fn incomplete_response_from_native_stop_without_completed_message() {
        let mut t=Turn::new(41,false);
        t.thinking="Earlier thought stays separate".into();
        for ev in [json!({"type":"message_start","message":{"id":"synthetic-stop"}}),
            json!({"type":"content_block_start","index":0,"content_block":{"type":"text"}}),
            json!({"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"Visible unfinished reply"}})] {
            t.observe_claude_text(&ev);
        }
        // EOF/interrupt: there is no assistant message or content_block_stop.
        t.interrupted=true;
        let row=t.incomplete_response("now").unwrap();
        assert_eq!(row["text"],"Visible unfinished reply");assert_eq!(row["assistant_state"],"partial");
        assert_eq!(row["interrupted"],true);assert!(row.get("thinking").is_none());
        assert_eq!(t.thinking,"Earlier thought stays separate");
        assert_eq!(row["incomplete_key"],super::super::incomplete_response::key("claude","synthetic-stop"));
        t.draft.clear();assert!(t.incomplete_response("now").is_none());
    }
}

/// Answer a waiting caller, THEN run the slow follow-up. The caller's reply is a oneshot, so it is delivered
/// before `after` is polled even once; a failure in `after` is the caller's to log and cannot reach the reply.
#[nolog]
async fn answer_then<T>(reply: tokio::sync::oneshot::Sender<T>, value: T, after: impl std::future::Future<Output = ()>) {
    let _ = reply.send(value);
    after.await;
}

#[cfg(test)]
mod answer_then_tests {
    use super::answer_then;
    use std::time::Duration;
    use tokio::sync::oneshot;

    /// The settings Save closes on the Effort reply: it must arrive while the idle-CLI replacement is still running.
    #[tokio::test]
    async fn the_reply_arrives_while_the_follow_up_is_still_running() {
        let (reply, answer) = oneshot::channel::<&str>();
        let (open, gate) = oneshot::channel::<()>();
        let (started_tx, started) = oneshot::channel::<()>();
        let follow_up = tokio::spawn(answer_then(reply, "saved", async move {
            let _ = started_tx.send(());
            let _ = gate.await; // the replacement: closed until the test opens it
        }));
        let got = tokio::time::timeout(Duration::from_secs(5), answer).await.expect("the reply must not wait for the follow-up");
        assert_eq!(got.unwrap(), "saved");
        started.await.unwrap();
        assert!(!follow_up.is_finished(), "positive control: the follow-up is still running when the reply is in hand");
        open.send(()).unwrap();
        follow_up.await.unwrap();
    }

    /// CONTROL: the old order (follow-up first, reply after) holds the reply back, so the test above can fail.
    #[tokio::test]
    async fn control_replying_after_the_follow_up_holds_the_reply_back() {
        let (reply, answer) = oneshot::channel::<&str>();
        let (open, gate) = oneshot::channel::<()>();
        let old = tokio::spawn(async move {
            let _ = gate.await; // the replacement first, as before
            let _ = reply.send("saved");
        });
        assert!(tokio::time::timeout(Duration::from_millis(150), answer).await.is_err(), "the old order really blocks the reply");
        open.send(()).unwrap();
        old.await.unwrap();
    }

    /// A panic in the follow-up stays the follow-up's: the reply was already delivered and the panic surfaces on the task.
    #[tokio::test]
    async fn a_panicking_follow_up_still_leaves_the_reply_delivered_and_the_panic_visible() {
        let (reply, answer) = oneshot::channel::<u8>();
        let task = tokio::spawn(answer_then(reply, 7, async { panic!("replacement failed") }));
        assert_eq!(answer.await.unwrap(), 7);
        assert!(task.await.unwrap_err().is_panic(), "the panic is not swallowed");
    }
}

/// A Persistent turn's ceiling (USER 2026-12-12 m0dd588d2c6c4: Codex's Persistent runs a task up to 24 hours).
const PERSISTENT_TURN_S: u64 = 86_400;

/// A turn's (silence limit, total ceiling) in seconds, 0 = none. A Persistent turn may think silently for hours, so
/// it has no silence limit and a 24-hour ceiling in place of the seat's own; other turns keep the runtime settings.
#[nolog]
fn turn_limits(idle_s: u64, total_s: u64, persistent: bool) -> (u64, u64) {
    if persistent { (0, PERSISTENT_TURN_S) } else { (idle_s, total_s) }
}

#[cfg(test)]
mod persistent_turn_tests {
    use super::*;

    /// A Persistent turn (Codex effort `persistent`, Astra 6.3; USER 2026-12-12 m0dd588d2c6c4) may think silently for
    /// hours: no silence limit, and a 24-hour ceiling in place of the seat's own. Other turns keep the settings.
    #[test]
    fn a_persistent_turn_has_a_24_hour_ceiling_and_no_silence_limit() {
        assert_eq!(turn_limits(1_800, 3_600, false), (1_800, 3_600));
        assert_eq!(turn_limits(1_800, 3_600, true), (0, PERSISTENT_TURN_S));
        assert_eq!(turn_limits(0, 0, true), (0, PERSISTENT_TURN_S), "a disabled total still ends a persistent turn");
        assert_eq!(PERSISTENT_TURN_S, 86_400);
        let t = Turn::new(1, false);
        assert!(!t.persistent, "a turn is not persistent unless its CLI runs that effort");
    }
}

#[cfg(test)]
mod acp_thinking_tests {
    use super::*;

    #[test]
    fn acp_thought_chunks_accumulate_live_and_commit_once_when_finished() {
        let mut t = Turn::new(7, false);
        let chunks = [
            "First 15-token Kimi reasoning chunk: inspecting runtime/actor.rs ",
            "second 15-token Kimi reasoning chunk: checking convo.ts live state ",
            "third 15-token Kimi reasoning chunk: verifying thought collation.",
        ];
        let mut expected = String::new();
        for (i, chunk) in chunks.iter().enumerate() {
            expected.push_str(chunk);
            let update = json!({
                "sessionUpdate": "agent_thought_chunk",
                "messageId": "msg_kimi_thought_1",
                "content": { "type": "text", "text": chunk }
            });
            let (flushed, frames) = t.observe_acp_thought(&update);
            assert!(flushed.is_none(), "in-progress ACP thinking must not commit a durable row on chunk {i}");
            assert_eq!(t.thinking, expected, "turn.thinking must accumulate every streamed chunk live");
            assert!(
                !frames.iter().any(|(kind, _)| *kind == "text"),
                "streamed thought chunks must not emit a text frame that clears live thinking"
            );
            if i == 0 {
                assert_eq!(frames, vec![("thinking_start", json!({})), ("thinking", json!({ "text": chunk }))]);
            } else {
                assert_eq!(frames, vec![("thinking", json!({ "text": chunk }))]);
            }
        }
        let committed = t.take_acp_thought().expect("completed ACP thought block must produce one collated row");
        assert_eq!(committed.0, "msg_kimi_thought_1");
        assert_eq!(committed.1, expected);
        assert!(t.thinking.is_empty(), "finishing the thought block clears the live thinking buffer");
        assert!(t.thinking_order.is_none());
        t.rows.insert(committed.0.clone(), (1, json!({"role":"assistant","text":"","thinking":committed.1,"tools":[]})));

        // A later thought block in the same turn that reuses the same messageId
        // gets a fresh row id instead of overwriting the earlier row above a tool call.
        let (flushed, frames) = t.observe_acp_thought(&json!({
            "sessionUpdate": "agent_thought_chunk",
            "messageId": "msg_kimi_thought_1",
            "content": { "type": "text", "text": "Second thought block after tool call" }
        }));
        assert!(flushed.is_none());
        assert_eq!(frames[0].0, "thinking_start");
        assert_eq!(t.thinking, "Second thought block after tool call");
        let second = t.take_acp_thought().expect("second thought block");
        assert_ne!(second.0, "msg_kimi_thought_1");
        assert_eq!(second.1, "Second thought block after tool call");
    }

    #[test]
    fn agy_acp_text_buffers_live_draft_without_committing_and_uses_unique_turn_scoped_ids() {
        let mut t1 = Turn::new(41, false);
        t1.agy_acp = true;

        // Leading blank lines and multi-chunk accumulation stay live in t.draft.
        for chunk in ["\n\n", "First ", "answer."] {
            let upd = json!({
                "sessionUpdate": "agent_message_chunk",
                "messageId": "step-1",
                "content": { "type": "text", "text": chunk }
            });
            assert!(!t1.acp_text_ends(upd["messageId"].as_str()));
            assert_eq!(t1.observe_acp_text(&upd).as_deref(), Some(chunk));
        }
        assert_eq!(t1.draft, "\n\nFirst answer.");
        assert_eq!(t1.acp_text_body(), Some("\n\nFirst answer."));
        assert!(t1.rows.is_empty(), "streamed chunks must not write durable rows mid-block");
        assert!(t1.agy_final_text_after_tools);

        // Changing messageId signals a flush before the new block opens.
        assert!(t1.acp_text_ends(Some("step-2")));
        let (id1, body1) = t1.take_acp_text().expect("first block");
        assert_eq!(id1, "agy-acp-41-text-1");
        assert_eq!(body1, "\n\nFirst answer.");
        assert!(t1.draft.is_empty());
        assert!(t1.draft_order.is_none());
        assert!(t1.draft_key.is_none());

        // Second block with identical text inside the same turn gets a distinct id.
        let upd2 = json!({
            "sessionUpdate": "agent_message_chunk",
            "messageId": "step-2",
            "content": { "type": "text", "text": "\n\nFirst answer." }
        });
        assert_eq!(t1.observe_acp_text(&upd2).as_deref(), Some("\n\nFirst answer."));
        let (id2, body2) = t1.take_acp_text().expect("second block");
        assert_eq!(id2, "agy-acp-41-text-2");
        assert_eq!(body2, "\n\nFirst answer.");
        assert_ne!(id1, id2);

        // Whitespace-only block does not mark final answer or produce an incomplete_response row.
        let ws = json!({
            "sessionUpdate": "agent_message_chunk",
            "messageId": "step-3",
            "content": { "type": "text", "text": " \n\n\t " }
        });
        t1.agy_final_text_after_tools = false;
        assert_eq!(t1.observe_acp_text(&ws).as_deref(), Some(" \n\n\t "));
        assert!(!t1.agy_final_text_after_tools);
        assert!(t1.incomplete_response("2026-12-28T18:00:00Z").is_none());
        let (_, ws_body) = t1.take_acp_text().expect("whitespace block");
        assert!(ws_body.trim().is_empty());

        // Interrupted partial text produces one partial row via incomplete_response.
        let cut = json!({
            "sessionUpdate": "agent_message_chunk",
            "messageId": "step-4",
            "content": { "type": "text", "text": "Halfway answer" }
        });
        t1.observe_acp_text(&cut);
        t1.interrupted = true;
        let partial = t1.incomplete_response("2026-12-28T18:00:01Z").expect("partial row");
        assert_eq!(partial["text"], "Halfway answer");
        assert_eq!(partial["assistant_state"], "partial");
        assert_eq!(partial["interrupted"], true);

        // A later/resumed/reset turn reusing CLI messageId "step-1" gets a fresh turn-scoped id.
        let mut t2 = Turn::new(42, false);
        t2.agy_acp = true;
        let upd_t2 = json!({
            "sessionUpdate": "agent_message_chunk",
            "messageId": "step-1",
            "content": { "type": "text", "text": "\n\nFirst answer." }
        });
        t2.observe_acp_text(&upd_t2);
        let (id_t2, body_t2) = t2.take_acp_text().expect("turn 2 block");
        assert_eq!(id_t2, "agy-acp-42-text-1");
        assert_eq!(body_t2, "\n\nFirst answer.");
        assert_ne!(id1, id_t2);
    }

    #[test]
    fn a_closed_block_stays_queued_until_saved_and_never_joins_the_next_one() {
        let say = |t: &mut Turn, id: &str, text: &str| {
            t.observe_acp_text(&json!({ "messageId": id, "content": { "type": "text", "text": text } }));
        };
        let mut t = Turn::new(44, false);
        t.agy_acp = true;
        say(&mut t, "step-1", "Before the mail.");
        assert!(t.close_acp_blocks());
        assert!(!t.close_acp_blocks(), "nothing is open any more");
        // not saved yet; mail arrives, then the next block opens
        t.agy_on_input_delivered(Utc::now());
        t.codex_row = None;
        say(&mut t, "step-1", "After the mail.");
        assert_eq!(t.acp_text_body(), Some("After the mail."));
        t.observe_acp_thought(&json!({ "messageId": "step-2", "content": { "text": "Hm." } }));
        assert!(t.close_acp_blocks());
        let texts: Vec<_> = t.acp_unsaved.iter().map(|b| b.row["text"].as_str().unwrap().to_string()).collect();
        assert_eq!(texts, ["Before the mail.", "", "After the mail."]);
        assert!(t.acp_unsaved.iter().all(|b| b.row.get("assistant_state").is_none()), "a finished block is not partial");
        assert!(!acp_silent(&t), "unsaved text is still an answer");

        // saved only now, the block from before the mail is not the answer to the mail
        assert!(t.acp_block_saved(7));
        assert!(t.codex_row.is_none() && t.acp_text.is_none());
        assert!(!t.acp_block_saved(8), "a thought");
        assert!(t.acp_text.is_none());
        assert!(t.acp_block_saved(9));
        assert_eq!(t.acp_text, t.codex_row);
        assert_eq!(t.acp_text.as_deref(), Some("agy-acp-44-text-2"));
        assert_eq!(t.rows.len(), 3);
        // a second thought under the same CLI id gets a row of its own
        t.queue_acp_thought("step-2".into(), "Again.".into());
        assert_ne!(t.acp_unsaved[0].id, "step-2");
        // an OpenCode turn names its rows apart
        let mut o = Turn::new(45, false);
        o.acp = true;
        o.observe_acp_text(&json!({ "content": { "type": "text", "text": "No message id." } }));
        assert_eq!(o.take_acp_text().unwrap().0, "acp-45-text-1");
        // whitespace alone closes without a row
        t.acp_unsaved.clear();
        say(&mut t, "step-5", " \n ");
        assert!(t.close_acp_blocks());
        assert!(t.acp_unsaved.is_empty());
    }

    #[test]
    fn agy_acp_text_caps_at_64000_chars_safely_on_multibyte_chunks() {
        let mut t = Turn::new(43, false);
        t.agy_acp = true;
        let chunk = "🦀".repeat(20_000);
        for _ in 0..4 {
            t.observe_acp_text(&json!({
                "sessionUpdate": "agent_message_chunk",
                "messageId": "step-big",
                "content": { "type": "text", "text": chunk }
            }));
        }
        assert_eq!(t.draft.chars().count(), 64_000);
        let (_, body) = t.take_acp_text().expect("capped body");
        assert_eq!(body.chars().count(), 64_000);
    }
}

#[cfg(test)]
mod agy_soft_end_tests {
    use super::*;

    fn soft_allowed(t: &Turn, err: &str) -> bool {
        agyrt::is_soft_trailing_end(
            true,
            t.killed || t.interrupted || t.session_ended,
            false,
            t.agy_active_tools.len(),
            t.agy_open_responses.len() + t.agy_text.len(),
            t.agy_steer.is_some(),
            t.agy_status_for_input.as_ref().map(|(s, _)| s.as_str()),
            t.agy_final_text_after_tools,
            err,
        )
    }

    #[test]
    fn soft_end_requires_completed_latest_answer_and_fresh_status_after_steer() {
        let reject = "API error: INVALID_ARGUMENT (code 400): request rejected";
        let t0 = Utc::now();
        let t1 = t0 + chrono::Duration::seconds(5);
        let t2 = t0 + chrono::Duration::seconds(10);

        // Positive finished control: done -> completed final answer -> trailing 400 -> soft-end allowed.
        let mut t = Turn::new(1, false);
        t.agy_on_status("done".into(), t0);
        t.agy_on_response_started(2);
        t.agy_text.insert(2, "First request complete.".into());
        assert!(!soft_allowed(&t, reject), "in-flight response must not soft-end");
        t.agy_text.remove(&2);
        t.agy_on_response_done(2, true);
        assert!(soft_allowed(&t, reject), "finished control must soft-end");

        // Reviewer case 1: an interrupted later answer after an earlier completed one must NOT soft-end.
        let mut partial = Turn::new(2, false);
        partial.agy_on_status("done".into(), t0);
        partial.agy_on_response_started(2);
        partial.agy_on_response_done(2, true);
        assert!(soft_allowed(&partial, reject));
        partial.agy_on_response_started(18);
        partial.agy_text.insert(18, "An unfinished second answer begins.".into());
        assert!(!soft_allowed(&partial, reject), "interrupted second answer must go down stall path");

        // Reviewer case 2: a delivered follow-up steer clears prior completion and status.
        let mut steered = Turn::new(3, false);
        steered.agy_on_status("done".into(), t0);
        steered.agy_on_response_started(2);
        steered.agy_on_response_done(2, true);
        assert!(soft_allowed(&steered, reject));
        steered.agy_on_input_delivered(t1);
        assert!(!soft_allowed(&steered, reject), "unanswered follow-up must NOT soft-end");
        assert!(steered.status_reported.is_some(), "diagnostic last status stays available for stall door");
        // A late-arriving StateNote timestamped BEFORE the steer must not satisfy the new input.
        steered.agy_on_status("done".into(), t0);
        steered.agy_on_response_started(7);
        steered.agy_on_response_done(7, true);
        assert!(!soft_allowed(&steered, reject), "status report must come AFTER the latest delivered input");
        // Once fresh status (at >= delivered_at) AND completed final answer arrive, soft-end is allowed again.
        steered.agy_on_status("done".into(), t2);
        steered.agy_on_tool_step("orgtree_status");
        steered.agy_on_response_started(9);
        steered.agy_on_response_done(9, true);
        assert!(soft_allowed(&steered, reject), "fresh status + completed final answer after steer allows soft-end");

        // Follow-up 1: pre-delivery response finishing DONE after steer + fresh status must NEVER count as the new input's answer.
        let mut older = Turn::new(5, false);
        older.agy_on_response_started(18);
        older.agy_text.insert(18, "Buffered text from request A.".into());
        older.agy_on_input_delivered(t1);
        assert!(older.agy_text.is_empty(), "delivery must clear pre-delivery buffered response text");
        assert!(older.agy_open_responses.is_empty());
        older.agy_on_status("done".into(), t2);
        older.agy_on_tool_step("orgtree_status");
        // Even if step 18 completes DONE (with empty or late-delta text), it began before delivery.
        older.agy_on_response_done(18, false);
        assert!(!soft_allowed(&older, reject), "pre-delivery response finishing with empty text must NOT soft-end");
        older.agy_on_response_done(18, true);
        assert!(!soft_allowed(&older, reject), "pre-delivery response finishing even with late text must NOT soft-end");
        // A fresh response begun AFTER delivery qualifies once DONE.
        older.agy_on_response_started(19);
        older.agy_text.insert(19, "Fresh answer to request B.".into());
        older.agy_text.remove(&19);
        older.agy_on_response_done(19, true);
        assert!(soft_allowed(&older, reject), "fresh response begun after delivery qualifies for soft-end");

        // Follow-up 2: BOTH orders (`done -> answer -> error` AND `answer -> done -> error`) soft-end,
        // while any non-status tool after the answer clears completion and stalls.
        for status_tool in ["orgtree_status", "default_api:orgtree_status", "mcp__orgtree__status", "mcp__orgtree__orgtree_status"] {
            let mut status_last = Turn::new(6, false);
            status_last.agy_on_response_started(2);
            status_last.agy_on_response_done(2, true);
            status_last.agy_on_tool_step(status_tool);
            status_last.agy_on_status("done".into(), t0);
            assert!(soft_allowed(&status_last, reject), "{status_tool} after final answer must allow soft-end");
            status_last.agy_on_tool_step("orgtree_chart");
            assert!(!soft_allowed(&status_last, reject), "non-status tool after final answer must clear completion");
        }
        // `orgtree_status(working)` after final answer still stalls because status is not done/idle.
        let mut working_last = Turn::new(7, false);
        working_last.agy_on_response_started(2);
        working_last.agy_on_response_done(2, true);
        working_last.agy_on_tool_step("orgtree_status");
        working_last.agy_on_status("working".into(), t0);
        assert!(!soft_allowed(&working_last, reject), "working status after final answer must NOT soft-end");

        // Follow-up 3: recovery client_op parser distinguishes recovery turns from fresh assignments.
        let op = crate::domain::runtime_notices::agy_tool_hang_resume_client_op(8, 42);
        assert_eq!(crate::domain::runtime_notices::parse_agy_tool_hang_resume_origin(&op, 8), Some(42));
        assert_eq!(crate::domain::runtime_notices::parse_agy_tool_hang_resume_origin(&op, 9), None);
        assert_eq!(crate::domain::runtime_notices::parse_agy_tool_hang_resume_origin("other-op:8:42", 8), None);
        assert_eq!(crate::domain::runtime_notices::parse_agy_tool_hang_resume_origin("agy-tool-hang-resume:8:0", 8), None);

        // Mid-turn 400 auto-resume client_op parser mirrors tool-hang and never collides with it.
        let op_400 = crate::domain::runtime_notices::agy_400_resume_client_op(8, 99);
        assert_eq!(crate::domain::runtime_notices::parse_agy_400_resume_origin(&op_400, 8), Some(99));
        assert_eq!(crate::domain::runtime_notices::parse_agy_400_resume_origin(&op_400, 9), None);
        assert_eq!(crate::domain::runtime_notices::parse_agy_400_resume_origin(&op, 8), None);
        assert_eq!(crate::domain::runtime_notices::parse_agy_tool_hang_resume_origin(&op_400, 8), None);
        assert_eq!(crate::domain::runtime_notices::parse_agy_400_resume_origin("agy-400-resume:8:0", 8), None);

        // Race case: a fresh post-steer status arriving just before commit_agy_steer is preserved.
        let mut racy = Turn::new(4, false);
        racy.agy_on_status("done".into(), t2);
        racy.agy_on_input_delivered(t1);
        racy.agy_on_response_started(11);
        racy.agy_on_response_done(11, true);
        assert!(soft_allowed(&racy, reject), "status timestamped after steer delivery survives commit_agy_steer");
    }
}

#[cfg(test)]
#[path = "received_picture_tests.rs"]
mod received_picture_tests;

#[cfg(test)]
#[path = "actor_read_claim_tests.rs"]
mod read_claim_tests;

#[cfg(test)]
mod account_gate_pg_tests {
    use super::*;
    use crate::accounts::{AccountInfo, Accounts};
    use crate::providers::catalog;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "requires an isolated orginbox_queue_fixture database"]
    async fn account_gate_allows_limited_agy_and_muse_to_try_turn_while_keeping_other_gates() {
        let url = std::env::var("ORGTREE_ORGINBOX_TEST_URL").expect("explicit synthetic fixture URL");
        let cfg: tokio_postgres::Config = url.parse().unwrap();
        assert_eq!(cfg.get_dbname(), Some("orginbox_queue_fixture"));
        assert_eq!(cfg.get_user(), Some("orginbox_queue_fixture"));
        let (mut c, connection) = cfg.connect(tokio_postgres::NoTls).await.unwrap();
        tokio::spawn(async move { let _ = connection.await; });
        c.batch_execute("DROP SCHEMA IF EXISTS ot CASCADE; DROP TABLE IF EXISTS public.ot_migrations").await.unwrap();
        crate::migrate::run(&mut c, &|_| {}).await.unwrap();

        let root = PathBuf::from(std::env::var("ORGTREE_ORGINBOX_TEST_ROOT").expect("owned engine root"));
        let g2_home = root.join("synthetic-google-2");
        let g2_token_dir = g2_home.join(".gemini").join("antigravity-cli");
        std::fs::create_dir_all(&g2_token_dir).unwrap();
        std::fs::write(g2_token_dir.join("antigravity-oauth-token"), b"{}").unwrap();
        let g_off_home = root.join("synthetic-google-off");
        let g_off_token_dir = g_off_home.join(".gemini").join("antigravity-cli");
        std::fs::create_dir_all(&g_off_token_dir).unwrap();
        std::fs::write(g_off_token_dir.join("antigravity-oauth-token"), b"{}").unwrap();
        let mut engine = Engine::for_tests(root);
        let mgr = deadpool_postgres::Manager::from_config(
            cfg,
            tokio_postgres::NoTls,
            deadpool_postgres::ManagerConfig { recycling_method: deadpool_postgres::RecyclingMethod::Fast },
        );
        Arc::get_mut(&mut engine).unwrap().db = deadpool_postgres::Pool::builder(mgr)
            .max_size(8)
            .runtime(deadpool_postgres::Runtime::Tokio1)
            .build()
            .unwrap();

        let org_id: i64 = c.query_one(
            "INSERT INTO ot.orgs(uuid,slug,name,settings) VALUES(gen_random_uuid(),'gate-fixture','Gate Fixture','{}') RETURNING id",
            &[],
        ).await.unwrap().get(0);
        engine.orgs.insert(crate::orgs::provisional(org_id, "gate-fixture".into(), "gate-fixture".into(), "Gate Fixture".into()));

        let future = Utc::now() + chrono::Duration::hours(6);
        let mut google_marks = HashMap::new();
        google_marks.insert("agy:gemini".to_string(), (future, "observed".to_string()));
        let mut muse_marks = HashMap::new();
        muse_marks.insert(catalog::muse_pool("wonder"), (future, "observed".to_string()));

        let g2 = AccountInfo {
            id: "google-2".into(), provider: "google".into(), kind: "subscription".into(),
            label: "google-2".into(), email: None, tint_ordinal: 0, auth: "authenticated".into(),
            config_dir: Some(g2_home.to_string_lossy().into_owned()), enabled: true, origin_org: None,
            marks: google_marks, ord: 0, ambient: false, credential: 0, harness: None,
        };
        let m1 = AccountInfo {
            id: "muse-1".into(), provider: "muse".into(), kind: "subscription".into(),
            label: "muse-1".into(), email: None, tint_ordinal: 0, auth: "authenticated".into(),
            config_dir: Some("synthetic/muse-1".into()), enabled: true, origin_org: None,
            marks: muse_marks, ord: 0, ambient: false, credential: 0, harness: None,
        };
        let inactive = AccountInfo {
            id: "google-off".into(), provider: "google".into(), kind: "subscription".into(),
            label: "google-off".into(), email: None, tint_ordinal: 0, auth: "authenticated".into(),
            config_dir: Some(g_off_home.to_string_lossy().into_owned()), enabled: false, origin_org: None,
            marks: HashMap::new(), ord: 1, ambient: false, credential: 0, harness: None,
        };
        Arc::get_mut(&mut engine).unwrap().accounts = Accounts::for_tests(vec![g2, m1, inactive]);

        // Exhaust native Antigravity gemini-5h window.
        engine.usage.put_for_tests("agy", &json!({
            "available": true,
            "limits": [{ "group": "gemini-5h", "percent": 100.0, "resets_at": iso(future) }]
        }), std::time::Duration::ZERO);

        let build = |name: &str, tier: &str, provider: &str, account: Option<&str>| {
            let engine = engine.clone();
            let name = name.to_string();
            let tier = tier.to_string();
            let provider = provider.to_string();
            let account = account.map(str::to_string);
            async move {
                let client = engine.db.get().await.unwrap();
                let id: i64 = client.query_one(
                    "INSERT INTO ot.agents(org_id,name,tier,provider,account,state,born) VALUES($1,$2,$3,$4,$5,'live','2026-12-08') RETURNING id",
                    &[&org_id, &name, &tier, &provider, &account],
                ).await.unwrap().get(0);
                let row = client.query_one(
                    "SELECT name, coalesce((extra->>'cost_seen')::float8, 0), tier, extra->'cache_receipt', kind FROM ot.agents WHERE id = $1",
                    &[&id],
                ).await.unwrap();
                let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
                let handle = Arc::new(crate::runtime::AgentHandle {
                    id, org_id, tx,
                    view: arc_swap::ArcSwap::from_pointee(json!({})),
                    helpers: arc_swap::ArcSwap::from_pointee(json!({})),
                });
                let actor = Actor::new(engine.clone(), handle, Startup { connection: client, row }).await.unwrap();
                let ctx = actor.load_ctx().await.unwrap();
                (actor, ctx)
            }
        };

        // 1. Native Antigravity at 100%: account_gate must allow trying the turn (no pre-turn refusal).
        let (a_agy_nat, ctx_agy_nat) = build("agy-nat", "hydrogen", "google", None).await;
        let res = a_agy_nat.account_gate(&ctx_agy_nat, None);
        assert!(res.is_ok(), "exhausted native Antigravity must be allowed to try its turn: {res:?}");

        // 2. Registered Antigravity profile marked limited: must allow trying the turn.
        let (a_agy_prof, ctx_agy_prof) = build("agy-prof", "hydrogen", "google", Some("google-2")).await;
        let res = a_agy_prof.account_gate(&ctx_agy_prof, None);
        assert!(res.is_ok(), "marked Antigravity profile must be allowed to try its turn: {res:?}");

        // 3. Registered Muse account marked limited: must allow trying the turn.
        let (a_muse, ctx_muse) = build("muse-lim", "wonder", "muse", Some("muse-1")).await;
        let res = a_muse.account_gate(&ctx_muse, None);
        assert!(res.is_ok(), "marked Muse account must be allowed to try its turn: {res:?}");

        // 4. Control: inactive account is STILL refused by account_gate as inactive (not SignedOut).
        let (a_off, ctx_off) = build("agy-off", "hydrogen", "google", Some("google-off")).await;
        let off_err = a_off.account_gate(&ctx_off, None).unwrap_err().to_string();
        assert!(off_err.contains("inactive"), "inactive account must stay refused as inactive, got: {off_err}");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "requires an isolated orginbox_queue_fixture database"]
    async fn google_held_account_reports_parked_once_per_episode_and_respects_idle_and_unreachable() {
        use crate::domain::mail::{self, From, Outgoing};
        use crate::providers::agy_auth::{self, Login, Refusal, Stamp};
        use crate::runtime::event_text;

        let url = std::env::var("ORGTREE_ORGINBOX_TEST_URL").expect("explicit synthetic fixture URL");
        let cfg: tokio_postgres::Config = url.parse().unwrap();
        assert_eq!(cfg.get_dbname(), Some("orginbox_queue_fixture"));
        assert_eq!(cfg.get_user(), Some("orginbox_queue_fixture"));
        let (mut c, connection) = cfg.connect(tokio_postgres::NoTls).await.unwrap();
        tokio::spawn(async move { let _ = connection.await; });
        c.batch_execute("DROP SCHEMA IF EXISTS ot CASCADE; DROP TABLE IF EXISTS public.ot_migrations").await.unwrap();
        crate::migrate::run(&mut c, &|_| {}).await.unwrap();

        let root = PathBuf::from(std::env::var("ORGTREE_ORGINBOX_TEST_ROOT").expect("owned engine root"))
            .join(format!("google-parked-{}", crate::util::random_hex(5)));
        std::fs::create_dir_all(&root).unwrap();

        // Stateful fake `agy` script for login --status (uses goto labels to avoid cmd.exe `)` quoting traps).
        let state_file = root.join("fake-agy-state.txt");
        #[cfg(windows)]
        let fake_agy = {
            let p = root.join("fake-agy.cmd");
            let body = format!(
                "@echo off\r\nsetlocal\r\nset /p STATE=<\"{}\"\r\n\
                 if \"%STATE%\"==\"unavail\" goto :unavail\r\n\
                 if \"%STATE%\"==\"signed_out\" goto :signed_out\r\n\
                 if \"%STATE%\"==\"ok_g1\" goto :ok_g1\r\n\
                 exit /b 1\r\n\
                 :unavail\r\necho Error: could not verify saved credentials: Post \"https://oauth2.googleapis.com/token\": tls: failed to verify certificate: x509: certificate has expired or is not yet valid 1>&2\r\nexit /b 1\r\n\
                 :signed_out\r\necho Error: not signed in 1>&2\r\nexit /b 1\r\n\
                 :ok_g1\r\necho Signed in as acct2@example.invalid (Google OAuth).\r\nexit /b 0\r\n",
                state_file.display()
            );
            std::fs::write(&p, body).unwrap();
            p
        };
        #[cfg(not(windows))]
        let fake_agy = {
            use std::os::unix::fs::PermissionsExt;
            let p = root.join("fake-agy.sh");
            let body = format!(
                "#!/bin/sh\nSTATE=$(cat \"{}\")\n\
                 case \"$STATE\" in\n\
                 unavail) echo 'Error: could not verify saved credentials: Post \"https://oauth2.googleapis.com/token\": tls: failed to verify certificate: x509: certificate has expired or is not yet valid' >&2; exit 1;;\n\
                 signed_out) echo 'Error: not signed in' >&2; exit 1;;\n\
                 ok_g1) echo 'Signed in as acct2@example.invalid (Google OAuth).'; exit 0;;\n\
                 esac\nexit 1\n",
                state_file.display()
            );
            std::fs::write(&p, body).unwrap();
            let mut perms = std::fs::metadata(&p).unwrap().permissions();
            perms.set_mode(0o755);
            std::fs::set_permissions(&p, perms).unwrap();
            p
        };

        let g1_home = root.join("google-1-home");
        let g1_tok_dir = g1_home.join(".gemini").join("antigravity-cli");
        std::fs::create_dir_all(&g1_tok_dir).unwrap();
        std::fs::write(g1_tok_dir.join("antigravity-oauth-token"), b"synthetic-g1-token").unwrap();
        let g1_stamp = {
            let m = std::fs::metadata(g1_tok_dir.join("antigravity-oauth-token")).unwrap();
            let t = m.modified().unwrap().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos() as u64;
            let mut h: u64 = 0xcbf2_9ce4_8422_2325;
            for b in t.to_le_bytes().into_iter().chain(m.len().to_le_bytes()) { h ^= b as u64; h = h.wrapping_mul(0x0100_0000_01b3); }
            Stamp(h | 1)
        };
        let g1_login = Login::Profile { id: "google-1".into(), home: g1_home.clone() };
        let primary_stamp = Stamp((1 << 63) | 940);

        let org_id: i64 = c.query_one(
            "INSERT INTO ot.orgs(uuid,slug,name,settings) VALUES(gen_random_uuid(),'parked-fixture','Parked Fixture','{}') RETURNING id",
            &[],
        ).await.unwrap().get(0);

        let boss_id: i64 = c.query_one(
            "INSERT INTO ot.agents(org_id,name,tier,provider,state,born) VALUES($1,'boss','sol','openai','live','2026-12-31') RETURNING id",
            &[&org_id],
        ).await.unwrap().get(0);
        let worker_id: i64 = c.query_one(
            "INSERT INTO ot.agents(org_id,name,parent_id,tier,provider,account,state,born) VALUES($1,'worker',$2,'neon','google','google-1','live','2026-12-31') RETURNING id",
            &[&org_id, &boss_id],
        ).await.unwrap().get(0);
        let idle_id: i64 = c.query_one(
            "INSERT INTO ot.agents(org_id,name,parent_id,tier,provider,account,state,born) VALUES($1,'idle-worker',$2,'neon','google','google-1','live','2026-12-31') RETURNING id",
            &[&org_id, &boss_id],
        ).await.unwrap().get(0);
        let top_id: i64 = c.query_one(
            "INSERT INTO ot.agents(org_id,name,parent_id,tier,provider,account,state,born) VALUES($1,'top-google',NULL,'neon','google',NULL,'live','2026-12-31') RETURNING id",
            &[&org_id],
        ).await.unwrap().get(0);

        let make_engine = |cfg: &tokio_postgres::Config, data_root: &std::path::Path, fake_agy: &std::path::Path, g1_home: &std::path::Path, primary_meta: Option<Stamp>| {
            let mut engine = Engine::for_tests(data_root.to_path_buf());
            let mgr = deadpool_postgres::Manager::from_config(
                cfg.clone(),
                tokio_postgres::NoTls,
                deadpool_postgres::ManagerConfig { recycling_method: deadpool_postgres::RecyclingMethod::Fast },
            );
            Arc::get_mut(&mut engine).unwrap().db = deadpool_postgres::Pool::builder(mgr)
                .max_size(8)
                .runtime(deadpool_postgres::Runtime::Tokio1)
                .build()
                .unwrap();
            engine.orgs.insert(crate::orgs::provisional(org_id, "parked-fixture".into(), "parked-fixture".into(), "Parked Fixture".into()));
            let g1 = AccountInfo {
                id: "google-1".into(), provider: "google".into(), kind: "managed".into(),
                label: "google-1".into(), email: Some("acct2@example.invalid".into()), tint_ordinal: 1,
                auth: "authenticated".into(), config_dir: Some(g1_home.to_string_lossy().into_owned()),
                enabled: true, origin_org: None, marks: HashMap::new(), ord: 1, ambient: false,
                credential: 0, harness: None,
            };
            Arc::get_mut(&mut engine).unwrap().accounts = Accounts::for_tests(vec![g1]);
            engine.providers.state.rcu(|cur| {
                let mut st = crate::providers::State::clone(cur);
                st.agy.installed = true;
                st.agy.path = Some(fake_agy.to_path_buf());
                st
            });
            agy_auth::catalog_test_metadata(&engine, Ok(primary_meta));
            agy_auth::set_test_version(&engine, fake_agy, "1.6.7");
            for id in [boss_id, worker_id, idle_id, top_id] {
                let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
                let handle = Arc::new(crate::runtime::AgentHandle {
                    id, org_id, tx,
                    view: arc_swap::ArcSwap::from_pointee(json!({})),
                    helpers: arc_swap::ArcSwap::from_pointee(json!({})),
                });
                engine.agents.map.pin().insert(id, handle);
            }
            engine
        };

        let make_actor = |engine: &Arc<Engine>, id: i64| {
            let engine = engine.clone();
            async move {
                let client = engine.db.get().await.unwrap();
                let row = client.query_one(
                    "SELECT name, coalesce((extra->>'cost_seen')::float8, 0), tier, extra->'cache_receipt', kind FROM ot.agents WHERE id = $1",
                    &[&id],
                ).await.unwrap();
                let handle = engine.agents.map.pin().get(&id).unwrap().clone();
                Actor::new(engine, handle, Startup { connection: client, row }).await.unwrap()
            }
        };

        async fn parked_mails_for(c: &tokio_postgres::Client, org_id: i64, recipient_kind: &str, recipient_name: &str) -> Vec<tokio_postgres::Row> {
            c.query(
                "SELECT body, ev FROM ot.mail WHERE org_id = $1 AND recipient_kind = $2 AND recipient_name = $3 AND ev->>'variant' = 'runtime.report_parked' ORDER BY id",
                &[&org_id, &recipient_kind, &recipient_name],
            ).await.unwrap()
        }

        let data_root = root.join("engine-data");
        let engine = make_engine(&cfg, &data_root, &fake_agy, &g1_home, None);
        let mut worker = make_actor(&engine, worker_id).await;
        let mut idle_worker = make_actor(&engine, idle_id).await;

        // 1. Unreachable ("can't be reached right now") with waking mail waiting -> 0 parked reports, mail stays pending.
        std::fs::write(&state_file, "unavail").unwrap();
        mail::send(&engine, org_id, Outgoing::new(From::Agent { id: boss_id, name: "boss".into(), generation: 1 }, "worker", "please work on task 1")).await.unwrap();
        assert_eq!(worker.start_turn().await.unwrap(), false);
        assert!(parked_mails_for(&c, org_id, "agent", "boss").await.is_empty(), "unreachable Google check must never emit REPORT PARKED");
        let pending_count: i64 = c.query_one(
            "SELECT count(*) FROM ot.mail WHERE recipient_agent_id = $1 AND state = 'pending' AND NOT notice", &[&worker_id]
        ).await.unwrap().get(0);
        assert_eq!(pending_count, 1, "waiting mail must remain pending during outage");

        // 2. Held and idle (no waking mail, and passive notice only) -> 0 parked reports.
        agy_auth::refuse_for(&engine, &g1_login, g1_stamp, Refusal::Refused);
        assert_eq!(idle_worker.start_turn().await.unwrap(), false);
        let mut passive = Outgoing::new(From::System, "idle-worker", "passive fyi");
        passive.kind = "notice".into();
        passive.notice = true;
        mail::send(&engine, org_id, passive).await.unwrap();
        assert_eq!(idle_worker.start_turn().await.unwrap(), false);
        assert!(parked_mails_for(&c, org_id, "agent", "boss").await.is_empty(), "held idle agent must send nothing");

        // 3. Held (signed out) with waking mail waiting -> exactly 1 REPORT PARKED to live superior.
        assert_eq!(worker.start_turn().await.unwrap(), false);
        let reports = parked_mails_for(&c, org_id, "agent", "boss").await;
        assert_eq!(reports.len(), 1, "held agent with waiting mail must emit 1 REPORT PARKED");
        let body: String = reports[0].get(0);
        let ev: Value = reports[0].get(1);
        let rendered = event_text::render_agent(&ev).expect("runtime.report_parked must render for superior");
        for text in [&body, &rendered] {
            assert!(text.contains("google-1"), "report must name account google-1: {text}");
            assert!(text.contains("Refresh") && text.contains("App settings > Providers"), "report must explain Refresh remedy: {text}");
            assert!(text.to_lowercase().contains("sign in again"), "report must mention sign in again: {text}");
        }
        let pending_after_hold: i64 = c.query_one(
            "SELECT count(*) FROM ot.mail WHERE recipient_agent_id = $1 AND state = 'pending' AND NOT notice", &[&worker_id]
        ).await.unwrap().get(0);
        assert_eq!(pending_after_hold, 1, "waiting mail must remain pending while held");

        // 4. Five-minute recheck still signed out, new waking mail, and Orgtree restart -> still 1 report.
        std::fs::write(&state_file, "signed_out").unwrap();
        agy_auth::refuse_for(&engine, &g1_login, g1_stamp, Refusal::Refused);
        assert_eq!(worker.start_turn().await.unwrap(), false);
        mail::send(&engine, org_id, Outgoing::new(From::Agent { id: boss_id, name: "boss".into(), generation: 1 }, "worker", "follow-up mail while still held")).await.unwrap();
        assert_eq!(worker.start_turn().await.unwrap(), false);
        let engine_restarted = make_engine(&cfg, &data_root, &fake_agy, &g1_home, None);
        let mut worker_restarted = make_actor(&engine_restarted, worker_id).await;
        assert_eq!(worker_restarted.start_turn().await.unwrap(), false);
        assert_eq!(
            parked_mails_for(&c, org_id, "agent", "boss").await.len(),
            1,
            "recheck, new mail, and restart must not send a second REPORT PARKED"
        );

        // 5. Account comes back and is held again -> sends a 2nd REPORT PARKED.
        std::fs::write(&state_file, "ok_g1").unwrap();
        agy_auth::clear_profile_state(&engine_restarted, "google-1");
        let who = agy_auth::user_identity_for(&engine_restarted, &fake_agy, &g1_login).await.unwrap();
        assert_eq!(who.as_deref(), Some("acct2@example.invalid"));
        recovery::clear_google_parked_login(&engine_restarted, &g1_login).await;
        agy_auth::refuse_prompted_for(&engine_restarted, &g1_login, g1_stamp);
        assert_eq!(worker_restarted.start_turn().await.unwrap(), false);
        assert_eq!(
            parked_mails_for(&c, org_id, "agent", "boss").await.len(),
            2,
            "a new hold after the account came back must send a second REPORT PARKED"
        );

        // 6. Top-level agent (no superior) on default google/primary -> goes to `@user`.
        let engine_primary = make_engine(&cfg, &data_root, &fake_agy, &g1_home, Some(primary_stamp));
        let mut top_actor = make_actor(&engine_primary, top_id).await;
        agy_auth::refuse_prompted_for(&engine_primary, &Login::Primary, primary_stamp);
        mail::send(&engine_primary, org_id, Outgoing::new(From::User, "top-google", "start top-level work")).await.unwrap();
        assert_eq!(top_actor.start_turn().await.unwrap(), false);
        let user_reports = parked_mails_for(&c, org_id, "user", "@user").await;
        assert_eq!(user_reports.len(), 1, "top-level held agent must report to user");
        let user_body: String = user_reports[0].get(0);
        let user_ev: Value = user_reports[0].get(1);
        assert_eq!(user_ev["audience"], "user");
        assert!(user_body.contains("google/primary"), "top-level report must name google/primary: {user_body}");
        assert!(user_body.contains("Refresh") && user_body.contains("App settings > Providers"), "top-level report must explain Refresh: {user_body}");
        assert!(user_body.to_lowercase().contains("sign in again"), "top-level report must mention sign in again: {user_body}");

        // 7. Control: other providers' `recovery::parked(..., "auth", ...)` stays unchanged
        //    and `clear_google_parked_login` never touches non-Google agents.
        recovery::parked(&engine_primary, org_id, boss_id, "auth", "401 Unauthorized").await;
        recovery::clear_google_parked_login(&engine_primary, &Login::Primary).await;
        let boss_extra: Value = c.query_one("SELECT extra FROM ot.agents WHERE id = $1", &[&boss_id]).await.unwrap().get(0);
        assert_eq!(boss_extra["parked_run"], 1, "Google recovery clear must never touch non-Google parked_run");
        let all_user_reports = parked_mails_for(&c, org_id, "user", "@user").await;
        assert_eq!(all_user_reports.len(), 2);
        let auth_body: String = all_user_reports[1].get(0);
        let auth_ev: Value = all_user_reports[1].get(1);
        assert!(auth_body.contains("had its credential REJECTED"));
        assert_eq!(auth_ev["lane"], "primary");

        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "requires an isolated orginbox_queue_fixture database"]
    async fn google_hold_after_network_fault_wakes_waiting_agents_once_without_new_mail_or_restart() {
        use crate::domain::mail::{self, From, Outgoing};
        use crate::providers::agy_auth::{self, Login, Stamp};
        use std::time::Duration;

        let url = std::env::var("ORGTREE_ORGINBOX_TEST_URL").expect("explicit synthetic fixture URL");
        let cfg: tokio_postgres::Config = url.parse().unwrap();
        assert_eq!(cfg.get_dbname(), Some("orginbox_queue_fixture"));
        assert_eq!(cfg.get_user(), Some("orginbox_queue_fixture"));
        let (mut c, connection) = cfg.connect(tokio_postgres::NoTls).await.unwrap();
        tokio::spawn(async move { let _ = connection.await; });
        c.batch_execute("DROP SCHEMA IF EXISTS ot CASCADE; DROP TABLE IF EXISTS public.ot_migrations").await.unwrap();
        crate::migrate::run(&mut c, &|_| {}).await.unwrap();

        let root = PathBuf::from(std::env::var("ORGTREE_ORGINBOX_TEST_ROOT").expect("owned engine root"))
            .join(format!("google-hold-wake-{}", crate::util::random_hex(5)));
        std::fs::create_dir_all(&root).unwrap();

        let state_file = root.join("fake-agy-state.txt");
        #[cfg(windows)]
        let fake_agy = {
            let p = root.join("fake-agy.cmd");
            let body = format!(
                "@echo off\r\nsetlocal\r\n\
                 if \"%~1\"==\"--version\" (\r\n  echo 1.6.7\r\n  exit /b 0\r\n)\r\n\
                 set /p STATE=<\"{}\"\r\n\
                 if \"%STATE%\"==\"unavail\" goto :unavail\r\n\
                 if \"%STATE%\"==\"signed_out\" goto :signed_out\r\n\
                 if \"%STATE%\"==\"prompt\" goto :prompt\r\n\
                 if \"%STATE%\"==\"unknown\" goto :unknown\r\n\
                 if \"%STATE%\"==\"ok_g1\" goto :ok_g1\r\n\
                 exit /b 1\r\n\
                 :unavail\r\necho Error: could not verify saved credentials: Post \"https://oauth2.googleapis.com/token\": tls: failed to verify certificate: x509: certificate has expired or is not yet valid 1>&2\r\nexit /b 1\r\n\
                 :signed_out\r\necho Error: not signed in 1>&2\r\nexit /b 1\r\n\
                 :prompt\r\necho Authentication required. Please visit the URL to log in:\r\necho https://accounts.google.com/o/oauth2/auth?client_id=test\r\nexit /b 1\r\n\
                 :unknown\r\necho unexpected auth status reply 1>&2\r\nexit /b 1\r\n\
                 :ok_g1\r\necho Signed in as acct2@example.invalid (Google OAuth).\r\nexit /b 0\r\n",
                state_file.display()
            );
            std::fs::write(&p, body).unwrap();
            p
        };
        #[cfg(not(windows))]
        let fake_agy = {
            use std::os::unix::fs::PermissionsExt;
            let p = root.join("fake-agy.sh");
            let body = format!(
                "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo 1.6.7; exit 0; fi\n\
                 STATE=$(cat \"{}\")\n\
                 case \"$STATE\" in\n\
                 unavail) echo 'Error: could not verify saved credentials: Post \"https://oauth2.googleapis.com/token\": tls: failed to verify certificate: x509: certificate has expired or is not yet valid' >&2; exit 1;;\n\
                 signed_out) echo 'Error: not signed in' >&2; exit 1;;\n\
                 prompt) echo 'Authentication required. Please visit the URL to log in:'; echo 'https://accounts.google.com/o/oauth2/auth?client_id=test'; exit 1;;\n\
                 unknown) echo 'unexpected auth status reply' >&2; exit 1;;\n\
                 ok_g1) echo 'Signed in as acct2@example.invalid (Google OAuth).'; exit 0;;\n\
                 esac\nexit 1\n",
                state_file.display()
            );
            std::fs::write(&p, body).unwrap();
            let mut perms = std::fs::metadata(&p).unwrap().permissions();
            perms.set_mode(0o755);
            std::fs::set_permissions(&p, perms).unwrap();
            p
        };

        let data_root = root.join("engine-data");
        let g1_home = data_root.join("profiles").join("google-1");
        let g1_tok_dir = g1_home.join(".gemini").join("antigravity-cli");
        std::fs::create_dir_all(&g1_tok_dir).unwrap();
        std::fs::write(g1_tok_dir.join("antigravity-oauth-token"), b"synthetic-g1-token").unwrap();
        let g1_login = Login::Profile { id: "google-1".into(), home: g1_home.clone() };
        let primary_stamp = Stamp((1 << 63) | 941);

        let org_id: i64 = c.query_one(
            "INSERT INTO ot.orgs(uuid,slug,name,settings) VALUES(gen_random_uuid(),'hold-wake-fixture','Hold Wake Fixture','{}') RETURNING id",
            &[],
        ).await.unwrap().get(0);
        let boss_id: i64 = c.query_one(
            "INSERT INTO ot.agents(org_id,name,tier,provider,state,born) VALUES($1,'boss','sol','openai','live','2026-12-31') RETURNING id",
            &[&org_id],
        ).await.unwrap().get(0);
        let worker_id: i64 = c.query_one(
            "INSERT INTO ot.agents(org_id,name,parent_id,tier,provider,account,state,born) VALUES($1,'worker',$2,'neon','google','google-1','live','2026-12-31') RETURNING id",
            &[&org_id, &boss_id],
        ).await.unwrap().get(0);
        let idle_g1_id: i64 = c.query_one(
            "INSERT INTO ot.agents(org_id,name,parent_id,tier,provider,account,state,born) VALUES($1,'idle-g1',$2,'neon','google','google-1','live','2026-12-31') RETURNING id",
            &[&org_id, &boss_id],
        ).await.unwrap().get(0);
        let passive_g1_id: i64 = c.query_one(
            "INSERT INTO ot.agents(org_id,name,parent_id,tier,provider,account,state,born) VALUES($1,'passive-g1',$2,'neon','google','google-1','live','2026-12-31') RETURNING id",
            &[&org_id, &boss_id],
        ).await.unwrap().get(0);
        let spy_g1_id: i64 = c.query_one(
            "INSERT INTO ot.agents(org_id,name,parent_id,tier,provider,account,state,born) VALUES($1,'spy-g1',$2,'neon','google','google-1','live','2026-12-31') RETURNING id",
            &[&org_id, &boss_id],
        ).await.unwrap().get(0);
        let top_id: i64 = c.query_one(
            "INSERT INTO ot.agents(org_id,name,parent_id,tier,provider,account,state,born) VALUES($1,'top-google',NULL,'neon','google',NULL,'live','2026-12-31') RETURNING id",
            &[&org_id],
        ).await.unwrap().get(0);
        let idle_top_id: i64 = c.query_one(
            "INSERT INTO ot.agents(org_id,name,parent_id,tier,provider,account,state,born) VALUES($1,'idle-top',NULL,'neon','google',NULL,'live','2026-12-31') RETURNING id",
            &[&org_id],
        ).await.unwrap().get(0);
        let spy_top_id: i64 = c.query_one(
            "INSERT INTO ot.agents(org_id,name,parent_id,tier,provider,account,state,born) VALUES($1,'spy-top',NULL,'neon','google',NULL,'live','2026-12-31') RETURNING id",
            &[&org_id],
        ).await.unwrap().get(0);

        let g1_acct = AccountInfo {
            id: "google-1".into(), provider: "google".into(), kind: "managed".into(),
            label: "google-1".into(), email: Some("acct2@example.invalid".into()), tint_ordinal: 1,
            auth: "authenticated".into(), config_dir: Some(g1_home.to_string_lossy().into_owned()),
            enabled: true, origin_org: None, marks: HashMap::new(), ord: 1, ambient: false,
            credential: 0, harness: None,
        };

        let mut engine = Engine::for_tests(data_root.clone());
        let mgr = deadpool_postgres::Manager::from_config(
            cfg.clone(),
            tokio_postgres::NoTls,
            deadpool_postgres::ManagerConfig { recycling_method: deadpool_postgres::RecyclingMethod::Fast },
        );
        Arc::get_mut(&mut engine).unwrap().db = deadpool_postgres::Pool::builder(mgr)
            .max_size(8)
            .runtime(deadpool_postgres::Runtime::Tokio1)
            .build()
            .unwrap();
        let (sched, sched_inbox) = crate::runtime::sched::Scheduler::new(4);
        Arc::get_mut(&mut engine).unwrap().sched = sched;
        Arc::get_mut(&mut engine).unwrap().accounts = Accounts::for_tests(vec![g1_acct.clone()]);
        engine.orgs.insert(crate::orgs::provisional(org_id, "hold-wake-fixture".into(), "hold-wake-fixture".into(), "Hold Wake Fixture".into()));
        engine.providers.state.rcu(|cur| {
            let mut st = crate::providers::State::clone(cur);
            st.agy.installed = true;
            st.agy.path = Some(fake_agy.clone());
            st
        });
        agy_auth::catalog_test_metadata(&engine, Ok(Some(primary_stamp)));
        agy_auth::set_test_version(&engine, &fake_agy, "1.6.7");
        crate::runtime::sched::start(&engine, sched_inbox);

        // Keep boss and spy receivers alive so boss never spawns Codex and we can count exact wakes.
        let (boss_tx, _boss_rx) = tokio::sync::mpsc::unbounded_channel();
        engine.agents.map.pin().insert(boss_id, Arc::new(crate::runtime::AgentHandle {
            id: boss_id, org_id, tx: boss_tx,
            view: arc_swap::ArcSwap::from_pointee(json!({})),
            helpers: arc_swap::ArcSwap::from_pointee(json!({})),
        }));
        let (spy_g1_tx, mut spy_g1_rx) = tokio::sync::mpsc::unbounded_channel();
        engine.agents.map.pin().insert(spy_g1_id, Arc::new(crate::runtime::AgentHandle {
            id: spy_g1_id, org_id, tx: spy_g1_tx,
            view: arc_swap::ArcSwap::from_pointee(json!({})),
            helpers: arc_swap::ArcSwap::from_pointee(json!({})),
        }));
        let (spy_top_tx, mut spy_top_rx) = tokio::sync::mpsc::unbounded_channel();
        engine.agents.map.pin().insert(spy_top_id, Arc::new(crate::runtime::AgentHandle {
            id: spy_top_id, org_id, tx: spy_top_tx,
            view: arc_swap::ArcSwap::from_pointee(json!({})),
            helpers: arc_swap::ArcSwap::from_pointee(json!({})),
        }));

        async fn count_parked(c: &tokio_postgres::Client, org_id: i64, kind: &str, name: &str) -> Vec<(String, Value)> {
            c.query(
                "SELECT body, ev FROM ot.mail WHERE org_id = $1 AND recipient_kind = $2 AND recipient_name = $3 AND ev->>'variant' = 'runtime.report_parked' ORDER BY id",
                &[&org_id, &kind, &name],
            ).await.unwrap().into_iter().map(|r| (r.get(0), r.get(1))).collect()
        }
        fn drain_wakes(rx: &mut tokio::sync::mpsc::UnboundedReceiver<crate::runtime::Envelope>) -> usize {
            let mut n = 0;
            while let Ok(env) = rx.try_recv() {
                if matches!(env.msg, crate::runtime::AgentMsg::Wake) { n += 1; }
            }
            n
        }

        // Start real actors for idle agents so they would report if woken improperly.
        let _ = crate::runtime::actor(&engine, org_id, idle_g1_id);
        let _ = crate::runtime::actor(&engine, org_id, passive_g1_id);
        let _ = crate::runtime::actor(&engine, org_id, idle_top_id);

        // 1. Registered google-1: mail waits during a network fault (no report), then background check answers "not signed in".
        std::fs::write(&state_file, "unavail").unwrap();
        let mut passive = Outgoing::new(From::System, "passive-g1", "passive notice");
        passive.kind = "notice".into();
        passive.notice = true;
        mail::send(&engine, org_id, passive).await.unwrap();
        mail::send(&engine, org_id, Outgoing::new(From::Agent { id: boss_id, name: "boss".into(), generation: 1 }, "worker", "work during outage")).await.unwrap();
        mail::send(&engine, org_id, Outgoing::new(From::Agent { id: boss_id, name: "boss".into(), generation: 1 }, "spy-g1", "spy work")).await.unwrap();
        let _ = drain_wakes(&mut spy_g1_rx);

        // Wait for worker's initial start_turn to hit Failure::Unavailable and settle.
        for _ in 0..80 {
            if agy_auth::is_unhealthy(&engine, &g1_login) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(agy_auth::is_unhealthy(&engine, &g1_login), "initial fault should mark google-1 unhealthy");
        assert!(count_parked(&c, org_id, "agent", "boss").await.is_empty(), "network fault must not send REPORT PARKED");

        // Now background check answers "not signed in" (no new mail, no restart, no manual start_turn).
        std::fs::write(&state_file, "signed_out").unwrap();
        let _ = crate::usage::registered(&engine, &g1_acct, false).await;

        let mut g1_reports = Vec::new();
        for _ in 0..60 {
            g1_reports = count_parked(&c, org_id, "agent", "boss").await;
            if !g1_reports.is_empty() { break; }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert_eq!(g1_reports.len(), 1, "transition from fault to signed-out hold must wake waiting agent and emit 1 REPORT PARKED without new mail or restart");
        assert!(g1_reports[0].0.contains("worker") && g1_reports[0].0.contains("google-1"), "unexpected report body: {}", g1_reports[0].0);
        assert_eq!(drain_wakes(&mut spy_g1_rx), 1, "waiting agent on google-1 must be woken exactly once on not-held -> held");
        let worker_pending: i64 = c.query_one("SELECT count(*) FROM ot.mail WHERE recipient_agent_id = $1 AND state = 'pending' AND NOT notice", &[&worker_id]).await.unwrap().get(0);
        assert_eq!(worker_pending, 1, "worker's waiting mail must stay pending");

        // A later 5-minute recheck that only renews the existing hold must NOT wake waiting agents again.
        let latch_file = data_root.join("diagnostics").join("agy-auth-latch-google-1.json");
        assert!(latch_file.is_file(), "signed-out hold must persist google-1 latch");
        let old_time = std::time::SystemTime::now() - Duration::from_secs(600);
        std::fs::OpenOptions::new().write(true).open(&latch_file).unwrap().set_modified(old_time).unwrap();
        let _ = crate::usage::registered(&engine, &g1_acct, true).await;
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(drain_wakes(&mut spy_g1_rx), 0, "5-minute recheck renewing an existing hold must not wake waiting agents again");
        assert_eq!(count_parked(&c, org_id, "agent", "boss").await.len(), 1, "idle/passive agents and rechecks must emit no extra report");

        // 2. Default google/primary: mail waits during a network fault, then background check hits a sign-in prompt.
        std::fs::write(&state_file, "unavail").unwrap();
        mail::send(&engine, org_id, Outgoing::new(From::User, "top-google", "top-level work during outage")).await.unwrap();
        mail::send(&engine, org_id, Outgoing::new(From::User, "spy-top", "spy top work")).await.unwrap();
        let _ = drain_wakes(&mut spy_top_rx);

        for _ in 0..80 {
            if agy_auth::is_unhealthy(&engine, &Login::Primary) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(agy_auth::is_unhealthy(&engine, &Login::Primary), "initial fault should mark google/primary unhealthy");
        assert!(count_parked(&c, org_id, "user", "@user").await.is_empty(), "network fault on default account must not send REPORT PARKED");

        // Background check hits an interactive OAuth sign-in prompt (no new mail, no restart).
        std::fs::write(&state_file, "prompt").unwrap();
        let _ = crate::usage::antigravity(&engine, false).await;

        let mut primary_reports = Vec::new();
        for _ in 0..60 {
            primary_reports = count_parked(&c, org_id, "user", "@user").await;
            if !primary_reports.is_empty() { break; }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert_eq!(primary_reports.len(), 1, "transition from fault to sign-in prompt hold on default Google must wake waiting agent and emit 1 REPORT PARKED");
        assert!(primary_reports[0].0.contains("top-google") && primary_reports[0].0.contains("google/primary"), "unexpected primary report: {}", primary_reports[0].0);
        assert_eq!(drain_wakes(&mut spy_top_rx), 1, "waiting agent on google/primary must be woken exactly once on not-held -> held");
        let top_pending: i64 = c.query_one("SELECT count(*) FROM ot.mail WHERE recipient_agent_id = $1 AND state = 'pending' AND NOT notice", &[&top_id]).await.unwrap().get(0);
        assert_eq!(top_pending, 1, "top-google's waiting mail must stay pending");

        // Repeat check while already prompted sends 0 wakes and 0 extra reports.
        let _ = crate::usage::antigravity(&engine, true).await;
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(drain_wakes(&mut spy_top_rx), 0, "repeat check on prompted hold must not wake again");
        assert_eq!(count_parked(&c, org_id, "user", "@user").await.len(), 1, "idle-top must send nothing");

        // 3. Recovery then a fresh unknown/untrusted hold wakes once again and emits a 2nd report.
        agy_auth::catalog_test_metadata(&engine, Ok(None)); // unblock primary isolation check for google-1
        std::fs::write(&state_file, "ok_g1").unwrap();
        agy_auth::clear_profile_state(&engine, "google-1");
        let who = agy_auth::user_identity_for(&engine, &fake_agy, &g1_login).await.unwrap();
        assert_eq!(who.as_deref(), Some("acct2@example.invalid"));
        recovery::clear_google_parked_login(&engine, &g1_login).await;
        // Drop cached pass so the next background check runs live.
        agy_auth::user_recheck(&engine);
        std::fs::write(&state_file, "unknown").unwrap();
        let _ = crate::usage::registered(&engine, &g1_acct, true).await;

        let mut g1_after = Vec::new();
        for _ in 0..60 {
            g1_after = count_parked(&c, org_id, "agent", "boss").await;
            if g1_after.len() >= 2 { break; }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert_eq!(g1_after.len(), 2, "a new hold after recovery must wake waiting agent once and emit a 2nd REPORT PARKED");
        assert_eq!(drain_wakes(&mut spy_g1_rx), 1, "new hold after recovery must wake waiting agent once");

        engine.request_shutdown();
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = std::fs::remove_dir_all(&root);
    }
}
