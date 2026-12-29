//! Whether OpenCode can be used here (docs/rust-engine/opencode-acp.md, "The
//! start check"). Four answers are kept apart: not found, found but no answer
//! in time, found but unusable, and ready. Only the first is "not installed".
//!
//! After a timeout OpenCode is asked again by itself with growing pauses, one
//! check at a time. Its agents keep their mail meanwhile (`Waiting`) and start
//! as soon as it answers.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use crate::engine::Engine;
use crate::providers::{CliStatus, State};

/// How long the check of a provider pass waits, so that a slow OpenCode does
/// not hold up the other providers' results.
const FIRST_LIMIT: Duration = Duration::from_secs(15);
/// How long the checks after a timeout wait: nothing waits for them.
const RECHECK_LIMIT: Duration = Duration::from_secs(60);
/// The pauses between them; the last one repeats.
const PAUSES: [u64; 6] = [5, 15, 30, 60, 120, 300];
/// The shortest pause, also when an agent wants to start.
const SHORTEST: u64 = PAUSES[0];

/// Why an OpenCode that was found cannot be used now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fault {
    /// It did not answer in time: nothing is known about it yet.
    Slow,
    /// It answered wrongly, ended or could not be started: what happened.
    Broken(String),
}

/// What one check found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Missing,
    Slow(PathBuf),
    Broken(PathBuf, String),
    Ready(PathBuf, String),
}

/// One per engine.
#[derive(Default)]
pub struct Checks {
    /// held across a check: at most one runs
    one: tokio::sync::Mutex<()>,
    /// the checks after a timeout are under way
    rechecking: AtomicBool,
    /// an agent wants to start: do not sit out a long pause
    wanted: tokio::sync::Notify,
}

/// OpenCode did not answer in time: the agent's mail waits, nothing failed.
#[derive(Debug)]
pub struct Waiting;

#[nolog]
impl std::fmt::Display for Waiting {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("OpenCode is installed, but it did not answer in time. Orgtree keeps checking it. \
            The mail waits, and this agent starts by itself as soon as OpenCode answers")
    }
}
impl std::error::Error for Waiting {}

/// Whether agents on OpenCode wait now.
#[nolog]
pub fn held(state: &State) -> bool {
    matches!(state.opencode_fault, Some((_, Fault::Slow)))
}

/// The state after a check. A timeout says nothing against an OpenCode that
/// answered before from the same file: it stays usable, and a launch
/// negotiates again anyway.
#[nolog]
fn apply(state: &mut State, outcome: &Outcome) {
    if let Outcome::Slow(path) = outcome {
        if state.opencode.installed && state.opencode.path.as_deref() == Some(path) {
            return;
        }
    }
    state.opencode = CliStatus::default();
    state.opencode_fault = None;
    match outcome {
        Outcome::Missing => {}
        Outcome::Slow(path) => state.opencode_fault = Some((path.clone(), Fault::Slow)),
        Outcome::Broken(path, why) => state.opencode_fault = Some((path.clone(), Fault::Broken(why.clone()))),
        Outcome::Ready(path, version) => {
            state.opencode = CliStatus {
                installed: true,
                path: Some(path.clone()),
                version: Some(version.clone()),
                source: "ACP initialize".into(),
                ..CliStatus::default()
            }
        }
    }
}

#[nolog]
fn update(engine: &Engine, change: impl Fn(&mut State)) {
    engine.providers.state.rcu(|current| {
        let mut next = State::clone(current);
        change(&mut next);
        next
    });
}

#[logged]
async fn check(engine: &Engine, limit: Duration) {
    let outcome = crate::runtime::opencode::check(engine.cfg.path("profiles").join("opencode-discovery"), limit).await;
    match &outcome {
        Outcome::Slow(path) => tracing::warn!(path = %path.display(), waited_s = limit.as_secs(), "OpenCode did not answer in time"),
        Outcome::Broken(path, why) => tracing::warn!(path = %path.display(), why = %why, "OpenCode was found but cannot be used"),
        Outcome::Missing | Outcome::Ready(..) => {}
    }
    update(engine, |s| apply(s, &outcome));
}

/// The OpenCode part of a full provider pass. While the checks after a timeout
/// are under way they own the answer, and the pass only asks for the next one.
#[logged]
pub async fn on_provider_pass(engine: &Arc<Engine>) {
    let checks = &engine.providers.opencode_checks;
    if checks.rechecking.load(Ordering::SeqCst) {
        checks.wanted.notify_one();
        return;
    }
    {
        let _one = checks.one.lock().await;
        check(engine, FIRST_LIMIT).await;
    }
    if held(&engine.providers.state.load()) {
        recheck(engine);
    }
}

/// An agent's own launch got no answer in time.
#[logged]
pub fn launch_timed_out(engine: &Arc<Engine>, exe: &Path) {
    update(engine, |s| {
        s.opencode = CliStatus::default();
        s.opencode_fault = Some((exe.to_path_buf(), Fault::Slow));
    });
    crate::providers::publish(engine);
    recheck(engine);
}

/// Ask again until OpenCode answers, is gone or turns out unusable, then wake
/// the agents whose mail waited. A call while that is under way only shortens
/// the pause.
#[logged]
pub fn recheck(engine: &Arc<Engine>) {
    if engine.providers.opencode_checks.rechecking.swap(true, Ordering::SeqCst) {
        engine.providers.opencode_checks.wanted.notify_one();
        return;
    }
    let engine = engine.clone();
    tokio::spawn(async move {
        let checks = &engine.providers.opencode_checks;
        let mut tries = 0;
        while held(&engine.providers.state.load()) {
            let rest = pause(tries) - SHORTEST;
            tokio::select! {
                _ = async {
                    tokio::time::sleep(Duration::from_secs(SHORTEST)).await;
                    let _ = tokio::time::timeout(Duration::from_secs(rest), checks.wanted.notified()).await;
                } => {}
                _ = engine.shutdown.cancelled() => return,
            }
            let _one = checks.one.lock().await;
            check(&engine, RECHECK_LIMIT).await;
            // whoever asked while it ran has its answer
            let _ = tokio::time::timeout(Duration::ZERO, checks.wanted.notified()).await;
            tries += 1;
        }
        checks.rechecking.store(false, Ordering::SeqCst);
        // a launch that timed out in between found the checks still under way
        if held(&engine.providers.state.load()) {
            return recheck(&engine);
        }
        tracing::info!(tries, "OpenCode was checked again; agents that waited for it start");
        crate::providers::publish(&engine);
        for lane in [crate::providers::catalog::OPENROUTER, crate::providers::catalog::LANGSERVER] {
            crate::accounts::wake_waiting(&engine, crate::accounts::Waiting::Provider(lane.into())).await;
        }
    });
}

#[nolog]
fn pause(tries: usize) -> u64 {
    PAUSES[tries.min(PAUSES.len() - 1)]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn exe() -> PathBuf { std::env::current_exe().unwrap() }
    fn after(outcomes: &[Outcome]) -> State {
        let mut s = State { probed: true, ..State::default() };
        for o in outcomes { apply(&mut s, o); }
        s
    }
    fn found(s: &State) -> Option<PathBuf> { crate::runtime::opencode::located(s) }

    #[test]
    fn a_timeout_is_not_a_missing_opencode() {
        let slow = after(&[Outcome::Slow(exe())]);
        assert!(held(&slow));
        assert_eq!(found(&slow), Some(exe()), "it is installed");
        let missing = after(&[Outcome::Missing]);
        assert!(!held(&missing));
        assert_eq!(found(&missing), None);
        let broken = after(&[Outcome::Broken(exe(), "wrong version".into())]);
        assert!(!held(&broken), "an unusable OpenCode is not waited for");
        assert_eq!(found(&broken), None);
        assert_eq!(broken.opencode_fault, Some((exe(), Fault::Broken("wrong version".into()))));
    }

    #[test]
    fn the_next_answer_replaces_a_timeout() {
        let ready = after(&[Outcome::Slow(exe()), Outcome::Ready(exe(), "2.0.28".into())]);
        assert!(!held(&ready) && ready.opencode.installed);
        assert_eq!(ready.opencode_fault, None);
        assert!(!held(&after(&[Outcome::Slow(exe()), Outcome::Missing])));
        assert!(!held(&after(&[Outcome::Slow(exe()), Outcome::Broken(exe(), "x".into())])));
    }

    #[test]
    fn a_later_timeout_keeps_an_opencode_that_answered_before() {
        let kept = after(&[Outcome::Ready(exe(), "2.0.28".into()), Outcome::Slow(exe())]);
        assert!(kept.opencode.installed && !held(&kept));
        let other = exe().with_file_name("another-opencode");
        assert!(held(&after(&[Outcome::Ready(exe(), "2.0.28".into()), Outcome::Slow(other)])), "another file has not answered yet");
    }

    #[test]
    fn a_waiting_opencode_that_is_removed_is_not_installed() {
        assert_eq!(found(&after(&[Outcome::Slow(exe().with_file_name("removed-opencode"))])), None);
    }

    #[test]
    fn the_pauses_grow_and_then_stay() {
        assert!(PAUSES.windows(2).all(|w| w[0] < w[1]));
        assert_eq!((pause(0), pause(5), pause(500)), (5, 300, 300));
    }
}
