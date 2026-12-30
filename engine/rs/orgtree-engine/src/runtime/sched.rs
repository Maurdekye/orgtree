//! Turn admission: at most N model turns run at once machine-wide. Waiting
//! turns run first-come-first-served within an org and round-robin across
//! orgs. One task runs the queue; agents ask it for a slot over a channel and
//! give the slot back by dropping it. Lowering N never stops a running turn.
//! The same task keeps the machine-wide cap on idle ("parked") CLI processes:
//! past the cap, the one parked longest is asked to close.
//! A turn on one of the user's language model servers also counts against that
//! server's own agents-at-once cap (one GPU serves only a few agents): while
//! the server is full the turn waits, and the turns queued behind it that
//! the cap does not hold back go first. The cap is read from the settings at
//! each look at the queue, so a change of it (`recheck`) also counts for the
//! turns that already wait; lowering it stops no running turn.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use tokio::sync::{mpsc, oneshot};

use crate::engine::Engine;

pub struct Scheduler {
    tx: mpsc::UnboundedSender<(Msg, tracing::Span)>,
    pub limit: AtomicUsize,
    pub held: Arc<AtomicUsize>,
    pub waiting: Arc<AtomicUsize>,
}

/// The scheduler task's inbox, handed to `start` once.
pub struct SchedInbox(mpsc::UnboundedReceiver<(Msg, tracing::Span)>);

/// A per-resource cap a turn also needs room under: (key, cap). The cap is
/// the one when the turn began to wait; it counts only when the settings have
/// none for the key any more (the server was removed).
pub type Lane = Option<(String, usize)>;

enum Msg {
    Want { org: i64, agent: i64, lane: Lane, reply: oneshot::Sender<Slot> },
    Cancel { agent: i64 },
    Released { lane: Option<String> },
    Limit(usize),
    /// a cap may have changed: look at the queue again
    Recheck,
    Stats(oneshot::Sender<SchedStats>),
    Parked(i64),
    Unparked(i64),
}

/// Idle CLI processes kept alive at most, machine-wide.
pub const MAX_PARKED: usize = 64;

/// The idle cap: `MAX_PARKED`, or in rig mode `ORGTREE_RIG_MAX_PARKED` (a
/// proof's smaller cap, at least 1). Read once, when the scheduler starts.
#[logged]
fn max_parked() -> usize {
    crate::rig::active()
        .then(|| std::env::var("ORGTREE_RIG_MAX_PARKED").ok()?.trim().parse::<usize>().ok())
        .flatten()
        .filter(|n| *n >= 1)
        .unwrap_or(MAX_PARKED)
}

#[derive(Clone, Debug, Default)]
pub struct SchedStats {
    pub limit: usize,
    pub held: usize,
    pub waiting: usize,
    pub waiting_by_org: HashMap<i64, usize>,
    /// agent → (position, waiting when it queued)
    pub queue: Vec<(i64, i64)>,
}

/// A held turn slot; dropping it frees the slot.
pub struct Slot {
    span: tracing::Span,
    tx: mpsc::UnboundedSender<(Msg, tracing::Span)>,
    held: Arc<AtomicUsize>,
    org: i64,
    agent: i64,
    /// the language model server this turn holds a place on
    lane: Option<String>,
}

impl std::fmt::Debug for Slot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Slot")
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        let _entered = self.span.enter();
        let held = self.held.fetch_sub(1, Ordering::SeqCst) - 1;
        tracing::info!(org = self.org, agent = self.agent, held, lane = ?self.lane, "turn slot released");
        let _ = self.tx.send((Msg::Released { lane: self.lane.take() }, self.span.clone()));
    }
}

#[logged]
impl Scheduler {
    fn post(&self, msg: Msg) {
        let _ = self.tx.send((msg, tracing::Span::current()));
    }

    pub fn new(limit: usize) -> (Self, SchedInbox) {
        let (tx, rx) = mpsc::unbounded_channel();
        (
            Scheduler {
                tx,
                limit: AtomicUsize::new(limit.max(1)),
                held: Arc::new(AtomicUsize::new(0)),
                waiting: Arc::new(AtomicUsize::new(0)),
            },
            SchedInbox(rx),
        )
    }

    /// Ask for a slot; resolves when one is granted. `lane`: a language
    /// server's (id, agents-at-once cap) the turn also needs room on.
    pub fn want(&self, org: i64, agent: i64, lane: Lane) -> oneshot::Receiver<Slot> {
        let (reply, rx) = oneshot::channel();
        self.post(Msg::Want { org, agent, lane, reply });
        rx
    }

    pub fn cancel(&self, agent: i64) {
        self.post(Msg::Cancel { agent });
    }

    /// This agent's CLI is idle and alive (a parked process).
    pub fn parked(&self, agent: i64) {
        self.post(Msg::Parked(agent));
    }

    pub fn unparked(&self, agent: i64) {
        self.post(Msg::Unparked(agent));
    }

    pub fn set_limit(&self, n: usize) {
        self.limit.store(n.max(1), Ordering::SeqCst);
        self.post(Msg::Limit(n.max(1)));
    }

    /// A language model server was changed: turns that wait for it may start now.
    pub fn recheck(&self) {
        self.post(Msg::Recheck);
    }

    pub async fn stats(&self) -> SchedStats {
        let (tx, rx) = oneshot::channel();
        if self.tx.send((Msg::Stats(tx), tracing::Span::current())).is_err() {
            return SchedStats::default();
        }
        rx.await.unwrap_or_default()
    }
}

#[logged]
pub fn start(engine: &Arc<Engine>, inbox: SchedInbox) {
    let engine = engine.clone();
    let mut rx = inbox.0;
    tokio::spawn(async move {
        let mut queues: HashMap<i64, VecDeque<(i64, Lane, oneshot::Sender<Slot>, tracing::Span)>> = HashMap::new();
        let mut rotation: VecDeque<i64> = VecDeque::new();
        let mut parked: VecDeque<i64> = VecDeque::new();
        let cap = max_parked();
        // turns running per language model server
        let mut lanes: HashMap<String, usize> = HashMap::new();
        let sched = &engine.sched;
        while let Some((msg, span)) = rx.recv().await {
            let _g = span.enter();
            match msg {
                Msg::Want { org, agent, lane, reply } => {
                    let q = queues.entry(org).or_default();
                    q.retain(|(a, _, _, _)| *a != agent);
                    q.push_back((agent, lane, reply, span.clone()));
                    if !rotation.contains(&org) {
                        rotation.push_back(org);
                    }
                }
                Msg::Cancel { agent } => {
                    for q in queues.values_mut() {
                        q.retain(|(a, _, _, _)| *a != agent);
                    }
                }
                Msg::Released { lane } => {
                    if let Some(k) = lane {
                        if let Some(n) = lanes.get_mut(&k) {
                            *n = n.saturating_sub(1);
                            if *n == 0 {
                                lanes.remove(&k);
                            }
                        }
                    }
                }
                Msg::Limit(_) | Msg::Recheck => {}
                Msg::Parked(agent) => {
                    parked.retain(|a| *a != agent);
                    parked.push_back(agent);
                    while parked.len() > cap {
                        let Some(oldest) = parked.pop_front() else { break };
                        if let Some(h) = engine.agents.get(oldest) {
                            h.send(crate::runtime::AgentMsg::CloseIdle);
                        }
                    }
                    continue;
                }
                Msg::Unparked(agent) => {
                    parked.retain(|a| *a != agent);
                    continue;
                }
                Msg::Stats(reply) => {
                    let waiting_by_org: HashMap<i64, usize> =
                        queues.iter().map(|(o, q)| (*o, q.len())).filter(|(_, n)| *n > 0).collect();
                    let mut queue = Vec::new();
                    for q in queues.values() {
                        for (i, (a, _, _, _)) in q.iter().enumerate() {
                            queue.push((*a, i as i64));
                        }
                    }
                    let _ = reply.send(SchedStats {
                        limit: sched.limit.load(Ordering::SeqCst),
                        held: sched.held.load(Ordering::SeqCst),
                        waiting: waiting_by_org.values().sum(),
                        waiting_by_org,
                        queue,
                    });
                    continue;
                }
            }
            // grant while there is room, round-robin across orgs; within an
            // org first come first served, except that a turn whose language
            // server is at its cap waits without holding up the ones behind it
            let settings = engine.settings.get();
            loop {
                if sched.held.load(Ordering::SeqCst) >= sched.limit.load(Ordering::SeqCst) {
                    break;
                }
                // one look at each org in the rotation for a turn that may start
                let mut picked = None;
                for _ in 0..rotation.len() {
                    let Some(org) = rotation.pop_front() else { break };
                    let Some(q) = queues.get_mut(&org) else { continue };
                    q.retain(|(_, _, reply, _)| !reply.is_closed());
                    let pos = q.iter().position(|(_, lane, _, _)| match lane {
                        Some((k, cap)) => lanes.get(k).copied().unwrap_or(0) < crate::langserver::lane_cap(&settings, k).unwrap_or((*cap).max(1)),
                        None => true,
                    });
                    let entry = pos.and_then(|i| q.remove(i));
                    if !q.is_empty() {
                        rotation.push_back(org);
                    }
                    if let Some(e) = entry {
                        picked = Some((org, e));
                        break;
                    }
                }
                let Some((org, (agent, lane, reply, owner_span))) = picked else { break };
                let held = sched.held.fetch_add(1, Ordering::SeqCst) + 1;
                let lane = lane.map(|(k, _)| k);
                if let Some(k) = &lane {
                    *lanes.entry(k.clone()).or_insert(0) += 1;
                }
                owner_span.in_scope(|| {
                    tracing::info!(org, agent, held, limit = sched.limit.load(Ordering::SeqCst), lane = ?lane, "turn slot granted");
                });
                let slot = Slot { span: owner_span, tx: sched.tx.clone(), held: sched.held.clone(), org, agent, lane };
                if let Err(slot) = reply.send(slot) {
                    drop(slot);
                }
            }
            let waiting: usize = queues.values().map(VecDeque::len).sum();
            sched.waiting.store(waiting, Ordering::SeqCst);
        }
    });
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use serde_json::{json, Value};

    use super::*;

    const ORG: i64 = 1;

    fn settings(agents_at_once: i64) -> Value {
        json!({ "language_servers": { "servers": { "ollama": { "id": "ollama", "max_agents": agents_at_once } } } })
    }

    /// An engine whose queue runs, with one model server.
    fn engine(agents_at_once: i64) -> Arc<Engine> {
        let mut e = Engine::for_tests("synthetic-unused-sched".into());
        let engine = Arc::get_mut(&mut e).unwrap();
        engine.settings = crate::settings::AppSettings::new(settings(agents_at_once));
        let (sched, inbox) = Scheduler::new(16);
        engine.sched = sched;
        start(&e, inbox);
        e
    }

    /// A turn that asks for a place on the server, as an agent does: with the number as it is then.
    fn turn(e: &Engine, org: i64, agent: i64) -> oneshot::Receiver<Slot> {
        let cap = e.settings.get().pointer("/language_servers/servers/ollama/max_agents").and_then(Value::as_i64).unwrap_or(1);
        e.sched.want(org, agent, Some(("langserver:ollama".into(), cap as usize)))
    }

    /// The user saves another number.
    fn save(e: &Engine, agents_at_once: i64) {
        e.settings.publish_for_tests(settings(agents_at_once));
        e.sched.recheck();
    }

    async fn runs(turn: &mut oneshot::Receiver<Slot>) -> Slot {
        tokio::time::timeout(Duration::from_secs(5), turn).await.expect("the turn starts").expect("a slot")
    }

    /// Everything asked so far was looked at, and this turn still waits.
    async fn waits(e: &Engine, turn: &mut oneshot::Receiver<Slot>) -> bool {
        e.sched.stats().await;
        matches!(turn.try_recv(), Err(oneshot::error::TryRecvError::Empty))
    }

    #[tokio::test]
    async fn raising_agents_at_once_starts_the_turns_that_already_wait_in_their_order() {
        let e = engine(1);
        let mut turns: Vec<_> = (1..=5).map(|agent| turn(&e, ORG, agent)).collect();
        let _first = runs(&mut turns[0]).await;
        assert!(waits(&e, &mut turns[1]).await);
        save(&e, 3);
        let _second = runs(&mut turns[1]).await;
        let _third = runs(&mut turns[2]).await;
        assert!(waits(&e, &mut turns[3]).await && waits(&e, &mut turns[4]).await, "up to the new number and no further");
    }

    #[tokio::test]
    async fn lowering_agents_at_once_starts_nothing_until_fewer_run() {
        let e = engine(3);
        let mut turns: Vec<_> = (1..=5).map(|agent| turn(&e, ORG, agent)).collect();
        let mut running = Vec::new();
        for turn in &mut turns[..3] {
            running.push(runs(turn).await);
        }
        save(&e, 1);
        for left in [2, 1] {
            running.pop();
            assert!(waits(&e, &mut turns[3]).await, "{left} still run");
        }
        running.pop();
        let _next = runs(&mut turns[3]).await;
        assert!(waits(&e, &mut turns[4]).await);
    }

    /// A server that was switched off or removed holds nobody back for ever: its waiting turns start as places
    /// come free, and then say what is wrong.
    #[tokio::test]
    async fn turns_that_wait_for_a_removed_or_switched_off_server_still_get_their_place() {
        for after in [json!({}), json!({ "language_servers": { "servers": { "ollama": { "id": "ollama", "max_agents": 1, "enabled": false } } } })] {
            let e = engine(1);
            let (mut one, mut two) = (turn(&e, ORG, 1), turn(&e, 2, 2));
            let first = runs(&mut one).await;
            e.settings.publish_for_tests(after);
            assert!(waits(&e, &mut two).await);
            drop(first);
            runs(&mut two).await;
        }
    }
}
