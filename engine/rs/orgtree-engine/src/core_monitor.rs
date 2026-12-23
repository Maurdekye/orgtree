//! Engine-owned lifecycle monitor. Bounded mailbox, no database lease or global
//! lock; all process observations are read-only. Shutdown uses runtime's drain.
use crate::{core_process::{self, Identity, Life}, core_state::{self, Snapshot}, engine::Engine};
use arc_swap::ArcSwapOption;
use std::{path::Path, sync::Arc, time::{Duration, Instant}};
use tokio::sync::{mpsc, oneshot};

pub enum Command {
    Member { desktop: bool, who: Identity, reply: oneshot::Sender<bool> },
    Transition { who: Identity, finish: bool, installing: bool, reply: oneshot::Sender<bool> },
}
pub struct Core {
    send: mpsc::Sender<Command>,
    pub state: Arc<ArcSwapOption<Snapshot>>,
    pub enabled: bool,
}
#[nolog]
impl Core {
    pub fn channel() -> (Self, mpsc::Receiver<Command>) {
        let (send, recv) = mpsc::channel(16);
        let enabled = cfg!(windows) && matches!(std::env::var("ORGTREE_CORE_MODE").as_deref(), Ok("boot" | "managed"));
        (Self { send, state: Arc::new(ArcSwapOption::empty()), enabled }, recv)
    }
    pub async fn member(&self, desktop: bool, pid: u32) -> bool {
        if !self.enabled { return true; }
        let Some(who) = core_process::identity(pid) else { return false };
        let (reply, answer) = oneshot::channel();
        if self.send.try_send(Command::Member { desktop, who, reply }).is_err() { return false; }
        tokio::time::timeout(Duration::from_secs(5), answer).await.ok().and_then(Result::ok).unwrap_or(false)
    }
    pub async fn transition(&self, pid: u32, finish: bool, installing: bool) -> bool {
        if !self.enabled { return true; }
        let Some(who) = core_process::identity(pid) else { return false };
        let (reply, answer) = oneshot::channel();
        if self.send.try_send(Command::Transition { who, finish, installing, reply }).is_err() { return false; }
        tokio::time::timeout(Duration::from_secs(5), answer).await.ok().and_then(Result::ok).unwrap_or(false)
    }
}

#[nolog]
pub fn start(engine: &Arc<Engine>, recv: mpsc::Receiver<Command>) {
    if !engine.core.enabled { return; }
    #[cfg(windows)] {
        let engine = engine.clone();
        tokio::spawn(async move { monitor(engine, recv).await; });
    }
    #[cfg(not(windows))] let _ = recv;
}

#[cfg(windows)]
#[nolog]
async fn monitor(engine: Arc<Engine>, mut recv: mpsc::Receiver<Command>) {
    use crate::core_policy::{Decision, Policy};
    let root = &engine.cfg.data_root;
    let Some(identity) = core_process::identity(std::process::id()) else { engine.request_shutdown(); return };
    let boot = std::env::var("ORGTREE_CORE_MODE").as_deref() == Ok("boot");
    let parent = engine.cfg.parent_pid.and_then(core_process::identity);
    let previous = core_state::read(root);
    let mut state = Snapshot { generation: engine.boot.id.clone(), engine: identity, host: if boot { parent.clone() } else { None },
        desktop: if boot { None } else { parent }, helper: None, sessions: vec![], transition_until: 0, transition_desktop: None, installing: false, completion_requested: false };
    if let Some(old) = previous.as_ref().filter(|s| s.engine == state.engine || core_state::transition(s)) {
        state.desktop = old.desktop.clone();
        state.helper = old.helper.clone();
        state.transition_until = old.transition_until;
        state.transition_desktop = old.transition_desktop.clone();
        state.installing = old.installing;
        state.completion_requested = old.completion_requested;
    }
    let mut sessions = core_process::Sessions::new();
    if let Some(found) = core_state::sessions(root, &mut sessions) {
        if core_state::blocked(root, &found) { engine.request_shutdown(); return; }
        state.sessions = found;
    }
    if core_state::write(root, &state).is_err() { engine.request_shutdown(); return; }
    engine.core.state.store(Some(Arc::new(state.clone())));
    let began = Instant::now(); let mut policy = Policy::new(boot);
    let mut desktop_gone = None; let mut helper_gone = None;
    let mut host_gone = None;
    let mut last_unavailable = None;
    let mut timer = tokio::time::interval(Duration::from_secs(1));
    loop {
        tokio::select! {
            _ = engine.shutdown.cancelled() => {
                break;
            }
            cmd = recv.recv() => {
                let Some(cmd) = cmd else { break };
                let stopped = core_state::stopped(root, &state);
                let before = state.clone();
                let accepted = apply(&mut state, &cmd, stopped);
                if accepted { finish_ready_transition(&mut state, boot); }
                let written = accepted && core_state::write(root, &state).is_ok();
                let ok = keep_or_restore(&mut state, before, written);
                if ok { engine.core.state.store(Some(Arc::new(state.clone()))); }
                match cmd { Command::Member { reply, .. } | Command::Transition { reply, .. } => { let _ = reply.send(ok); } }
            }
            _ = timer.tick() => {
                let current = core_state::sessions(root, &mut sessions);
                if let Some(current) = &current {
                    if *current != state.sessions {
                        // A new interactive logon cannot reuse dead identities from
                        // the old one; startup grace restarts for the new epoch.
                        state.sessions = current.clone();
                        state.desktop = if boot { None } else { engine.cfg.parent_pid.and_then(core_process::identity) };
                        state.helper = None; state.transition_until = 0; state.transition_desktop = None; state.installing = false;
                        state.completion_requested = false;
                        desktop_gone = None; helper_gone = None; policy = Policy::new(boot);
                        let _ = core_state::write(root, &state);
                        engine.core.state.store(Some(Arc::new(state.clone())));
                    }
                }
                let signed_in = current.as_ref().map(|s| !s.is_empty());
                if !core_state::stopped(root, &state) && drop_lapsed_transition(&mut state) {
                    let _ = core_state::write(root, &state);
                    engine.core.state.store(Some(Arc::new(state.clone())));
                }
                if !core_state::stopped(root, &state) && finish_ready_transition(&mut state, boot) {
                    let _ = core_state::write(root, &state);
                    engine.core.state.store(Some(Arc::new(state.clone())));
                }
                let decision = if core_state::stopped(root, &state) { Decision::Stop("core shutdown already requested") }
                    else if state.transition_until != 0 && signed_in == Some(true) { Decision::Keep }
                    else if signed_in == Some(true) && boot && presence(state.host.as_ref(), &mut host_gone) == crate::core_policy::Presence::Gone {
                        Decision::Unavailable("boot host exited")
                    } else {
                        policy.tick(began.elapsed().as_millis() as u64, signed_in,
                            presence(state.desktop.as_ref(), &mut desktop_gone), presence(state.helper.as_ref(), &mut helper_gone))
                    };
                if let Decision::Unavailable(reason) = decision {
                    if last_unavailable != Some(reason) {
                        tracing::warn!(reason, "Core component unavailable; preserving healthy peers");
                        last_unavailable = Some(reason);
                    }
                } else { last_unavailable = None; }
                if let Decision::Stop(reason) = decision {
                    let _ = core_state::stop(root, &state, reason);
                    tracing::warn!(reason, "Core application process lost; requesting coordinated shutdown");
                    engine.request_shutdown(); break;
                }
            }
        }
    }
}

/// One member's registration or lifecycle request; whether it was accepted.
#[cfg(windows)]
#[nolog]
fn apply(state: &mut Snapshot, cmd: &Command, stopped: bool) -> bool {
    if !stopped {
        drop_lapsed_transition(state);
        // a restart whose own desktop is gone for certain: nobody is left to finish it but the desktop asking now
        if matches!(cmd, Command::Transition { .. }) && !state.installing
            && state.transition_desktop.as_ref().is_some_and(|d| core_process::life(d) == Life::Gone) { clear_transition(state); }
    }
    match cmd {
        Command::Member { desktop, who, .. } => {
            let previous = if *desktop { &state.desktop } else { &state.helper };
            let replacement = previous.as_ref().is_some_and(|p| core_process::life(p) == Life::Gone)
                || (state.installing && core_state::transition(state) && *desktop);
            let member = if *desktop { &mut state.desktop } else { &mut state.helper };
            if !stopped && (replacement || member.as_ref().is_none_or(|old| old == who)) {
                *member = Some(who.clone()); true
            } else { false }
        }
        Command::Transition { who, finish, installing, .. } => {
            if !transition_allowed(state, who, stopped) { false }
            else if *finish {
                // Production desktop attach can finish before the
                // replacement helper registers. Keep the original
                // allowance until every required identity is alive.
                state.completion_requested = state.transition_until != 0; true
            } else if state.transition_until == 0 {
                state.transition_until = core_state::now() + crate::core_policy::TRANSITION_MAX_MS as i64;
                state.transition_desktop = Some(who.clone());
                state.installing = *installing; state.completion_requested = false; true
            } else { false }
        }
    }
}

/// An announced restart or update that did not finish in its time is over: the members are watched as usual again,
/// and the desktop that registers may complete its start and announce the next one. Kept instead, it refused every
/// later desktop until the engine restarted (an update that took over 3 minutes, 2026-12-23). True when one was dropped.
#[cfg(windows)]
#[nolog]
fn drop_lapsed_transition(state: &mut Snapshot) -> bool {
    if state.transition_until == 0 || core_state::transition_in_time(state) { return false; }
    tracing::warn!(installing = state.installing, "an announced restart or update did not finish in its time; back to ordinary monitoring");
    clear_transition(state);
    true
}

#[cfg(windows)]
#[nolog]
fn clear_transition(state: &mut Snapshot) {
    state.transition_until = 0;
    state.transition_desktop = None;
    state.installing = false;
    state.completion_requested = false;
}

#[cfg(windows)]
#[nolog]
fn transition_allowed(state: &Snapshot, who: &Identity, stopped: bool) -> bool {
    !stopped && state.desktop.as_ref() == Some(who)
        && (state.transition_until == 0 || core_state::transition(state))
}

#[cfg(windows)]
#[nolog]
fn finish_ready_transition(state: &mut Snapshot, boot: bool) -> bool {
    let alive = |who: &Option<Identity>| who.as_ref().is_some_and(|who| core_process::life(who) == Life::Alive);
    if !state.completion_requested || !core_state::transition(state)
        || !alive(&state.desktop) || (boot && (!alive(&state.host) || !alive(&state.helper))) { return false; }
    clear_transition(state);
    true
}

#[cfg(windows)]
#[nolog]
fn presence(who: Option<&Identity>, gone: &mut Option<Instant>) -> crate::core_policy::Presence {
    use crate::core_policy::Presence;
    let Some(who) = who else { *gone = None; return Presence::Missing };
    match core_process::life(who) {
        Life::Alive => { *gone = None; Presence::Alive },
        Life::Unknown => Presence::Unknown,
        Life::Gone => {
            // Windows tears down interactive processes during sign-out before
            // WTS necessarily drops the logon. Allow that bounded reconciliation.
            if gone.get_or_insert_with(Instant::now).elapsed() >= Duration::from_secs(5) { Presence::Gone } else { Presence::Unknown }
        }
    }
}

/// Native read-only process check for the desktop after HTTP fails; a process
/// exit (not a network timeout) latches shutdown. `begin` is startup-only.
#[nolog]
pub fn cli(args: &[String]) -> std::process::ExitCode {
    #[cfg(windows)] {
        if args.len() != 2 || !Path::new(&args[1]).is_absolute() { return std::process::ExitCode::from(2); }
        let root = Path::new(&args[1]);
        if args[0] == "begin" {
            return match core_state::begin(root) {
                Ok(()) => std::process::ExitCode::SUCCESS,
                Err(refusal) => { eprintln!("{}", refusal.json()); std::process::ExitCode::from(1) },
            };
        }
        if args[0] == "quiesce" {
            // Read-only proof for a Data location move (R6): which writers
            // of this folder have not exited yet. Never writes into it.
            let members = core_state::unquiet_writers(root, broker_life(root));
            println!("{}", serde_json::json!({"quiet": members.is_empty(),
                "members": members.iter().map(|(role, life)| serde_json::json!({"role": role,
                    "life": if *life == Life::Alive { "alive" } else { "unknown" }})).collect::<Vec<_>>()}));
            return std::process::ExitCode::SUCCESS;
        }
        if args[0] != "status" { return std::process::ExitCode::from(2); }
        let mut session = core_process::Sessions::new();
        let active = core_state::sessions(root, &mut session);
        let stopped = core_state::read(root).is_some_and(|s| active.as_ref().is_some_and(|a| core_state::observe_engine(root, &s, a)));
        let state = core_state::read(root);
        println!("{}", serde_json::json!({"stopped":stopped,
            "generation":state.as_ref().map(|s| &s.generation),
            "engineGone":state.as_ref().is_some_and(|s| core_process::life(&s.engine) == Life::Gone),
            "transitioning":state.as_ref().is_some_and(core_state::recovery_deferred)}));
    }
    #[cfg(not(windows))] let _ = args;
    std::process::ExitCode::SUCCESS
}

/// Whether the credential broker of `root` still runs in this Windows
/// session: its single-instance mutex exists while it lives. The mutex name
/// hashes the root as the broker resolved it, so every spelling the broker
/// may have used is probed (as given, as configured, canonical).
#[cfg(windows)]
#[nolog]
fn broker_life(root: &Path) -> Life {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_FILE_NOT_FOUND};
    use windows_sys::Win32::System::Threading::OpenMutexW;
    const SYNCHRONIZE: u32 = 0x0010_0000;
    let mut spellings: Vec<std::path::PathBuf> = vec![root.to_path_buf()];
    if let Ok(resolved) = crate::data_location::resolve_from(None, std::env::var_os("APPDATA").as_deref(),
        std::env::var_os("USERPROFILE").as_deref(), true) {
        spellings.push(resolved.path);
    }
    for p in spellings.clone() {
        if let Ok(real) = std::fs::canonicalize(&p) {
            let text = real.to_string_lossy().to_string();
            spellings.push(real);
            if let Some(plain) = text.strip_prefix(r"\\?\") { spellings.push(plain.into()); }
        }
        let text = p.to_string_lossy().to_string();
        let trimmed = text.trim_end_matches(['\\', '/']);
        if trimmed.len() != text.len() { spellings.push(trimmed.into()); }
    }
    let mut life = Life::Gone;
    for p in spellings {
        let name: Vec<u16> = std::ffi::OsStr::new(&crate::data_location::broker_mutex_name(&p, None)).encode_wide().chain(Some(0)).collect();
        let h = unsafe { OpenMutexW(SYNCHRONIZE, 0, name.as_ptr()) };
        if !h.is_null() {
            unsafe { CloseHandle(h) };
            return Life::Alive;
        }
        if unsafe { GetLastError() } != ERROR_FILE_NOT_FOUND { life = Life::Unknown; }
    }
    life
}

/// What the monitor keeps after a command: the state the command changed
/// only when it was accepted and written, else exactly the state before it,
/// so a refused or unwritten change never reaches a later tick's write or the
/// published state.
#[cfg(windows)]
#[nolog]
fn keep_or_restore(state: &mut Snapshot, before: Snapshot, ok: bool) -> bool {
    if !ok {
        *state = before;
    }
    ok
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    #[test]
    fn a_refused_or_unwritten_command_leaves_the_state_as_it_was() {
        // rig-sol-b's finding on a1f6c43: the revert dropped the prior tip's
        // rollback, so a command whose write failed kept its changes in the
        // monitor's state for a later tick to persist and publish
        let json = |s: &Snapshot| serde_json::to_value(s).unwrap();
        let before = pending();
        let mut state = before.clone();
        state.desktop = None;
        state.transition_until = 0;
        state.installing = false;
        state.completion_requested = false;
        assert!(!keep_or_restore(&mut state, before.clone(), false));
        assert_eq!(json(&state), json(&before), "a refused or unwritten command is undone");
        state.transition_until = 7;
        assert!(keep_or_restore(&mut state, before.clone(), true));
        assert_eq!(state.transition_until, 7, "an accepted, written command stays");
    }
    fn pending() -> Snapshot {
        let identity = core_process::identity(std::process::id()).unwrap();
        Snapshot { generation: "a".repeat(32), engine: identity.clone(), host: Some(identity.clone()),
            desktop: Some(identity.clone()), helper: Some(identity.clone()), sessions: vec![],
            transition_until: core_state::now() + 60_000, transition_desktop: Some(identity),
            installing: true, completion_requested: true }
    }
    fn gone() -> Option<Identity> { Some(Identity { pid: u32::MAX, created: "0".into() }) }
    fn answer() -> oneshot::Sender<bool> { oneshot::channel().0 }
    fn member(who: &Identity) -> Command { Command::Member { desktop: true, who: who.clone(), reply: answer() } }
    fn request(who: &Identity, finish: bool, installing: bool) -> Command {
        Command::Transition { who: who.clone(), finish, installing, reply: answer() }
    }
    /// What a new engine holds after it took over an update whose old desktop has exited.
    fn taken_over(until: i64) -> Snapshot {
        Snapshot { desktop: gone(), transition_desktop: gone(), transition_until: until, completion_requested: false, ..pending() }
    }
    #[test]
    fn a_desktop_starts_after_an_update_that_ran_out_of_time() {
        let me = pending().desktop.unwrap();
        for registers_first in [true, false] {
            // the time runs out before the desktop registers, or between that and `complete`
            let mut state = taken_over(core_state::now() + if registers_first { 60_000 } else { -1 });
            assert!(apply(&mut state, &member(&me), false));
            if registers_first { state.transition_until = core_state::now() - 1; }
            assert!(apply(&mut state, &request(&me, true, false), false), "the new desktop's start is refused");
            assert!(state.transition_until == 0 && state.transition_desktop.is_none() && !state.installing && !state.completion_requested);
            // a later restart, and after it a later update
            assert!(apply(&mut state, &request(&me, false, false), false));
            assert!(core_state::transition(&state) && !state.installing);
            assert!(apply(&mut state, &request(&me, true, false), false) && finish_ready_transition(&mut state, true));
            assert!(apply(&mut state, &request(&me, false, true), false));
            assert!(core_state::transition(&state) && state.installing);
        }
    }
    #[test]
    fn a_restart_whose_desktop_is_gone_does_not_refuse_the_next_desktop() {
        let me = pending().desktop.unwrap();
        let mut state = Snapshot { installing: false, ..taken_over(core_state::now() + 60_000) };
        // its time still counts for the others (the desktop's recovery waits for it)
        assert!(!drop_lapsed_transition(&mut state) && apply(&mut state, &member(&me), false) && state.transition_until != 0);
        assert!(apply(&mut state, &request(&me, true, false), false));
        assert_eq!(state.transition_until, 0);
    }
    #[test]
    fn a_transition_in_time_a_quit_and_a_living_desktop_keep_their_protection() {
        let me = pending().desktop.unwrap();
        let other = Identity { pid: me.pid, created: "1".into() };
        // in time: nothing is dropped, and a second request cannot extend it
        let mut state = pending();
        let until = state.transition_until;
        assert!(!drop_lapsed_transition(&mut state));
        assert!(!apply(&mut state, &request(&me, false, true), false));
        assert_eq!(state.transition_until, until);
        // a manual Quit: neither dropped nor accepted
        let mut state = Snapshot { transition_until: 1, ..pending() };
        assert!(!apply(&mut state, &member(&me), true) && !apply(&mut state, &request(&me, true, false), true));
        assert_eq!(state.transition_until, 1);
        // out of time with the desktop still running: another process can neither replace it nor act for it
        let mut state = Snapshot { transition_until: 1, ..pending() };
        assert!(!apply(&mut state, &member(&other), false) && !apply(&mut state, &request(&other, true, false), false));
        assert_eq!(state.desktop, Some(me));
    }
    #[test]
    fn complete_at_expiry_cannot_clear_or_rearm_before_timer() {
        for offset in [0, -1] {
            let mut state = pending();
            state.transition_until = core_state::now() + offset;
            let until = state.transition_until;
            assert!(!transition_allowed(&state, state.desktop.as_ref().unwrap(), false));
            assert!(!finish_ready_transition(&mut state, true));
            assert_eq!(state.transition_until, until);
            assert!(state.installing && state.completion_requested);
        }
    }
    #[test]
    fn pending_completion_checks_each_required_native_identity() {
        for role in ["desktop", "host", "helper"] {
            let mut state = pending();
            let gone = Some(Identity { pid: u32::MAX, created: "0".into() });
            match role { "desktop" => state.desktop = gone, "host" => state.host = gone, _ => state.helper = gone }
            let until = state.transition_until;
            assert!(!finish_ready_transition(&mut state, true), "{role}");
            assert_eq!(state.transition_until, until);
            assert!(state.completion_requested);
        }
        let mut state = pending();
        state.helper = None;
        assert!(!finish_ready_transition(&mut state, true));
        assert!(state.completion_requested);
        state.host = None;
        assert!(finish_ready_transition(&mut state, false));
    }
    #[test]
    fn pending_completion_finishes_once_members_are_ready() {
        let mut state = pending();
        assert!(transition_allowed(&state, state.desktop.as_ref().unwrap(), false));
        assert!(finish_ready_transition(&mut state, true));
        assert_eq!(state.transition_until, 0);
        assert!(!state.completion_requested && !state.installing);
        assert!(!finish_ready_transition(&mut state, true));
    }
}
