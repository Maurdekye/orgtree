//! Sign-in and sign-out notices (docket
//! let-agents-query-machine-sign-in-state-and-which; the user, 2026-10-16
//! 12:07Z: at sign-in and at sign-out every running turn is told, at its next
//! tool boundary, where its next turn will run; idle agents are told without
//! being woken). An engine in Session 0 watches whether the sign-in helper
//! hosts, which is where new turns run. A loss that holds for `MISSING_CHECKS`
//! two-second checks (recovery is immediate), from what agents were last told (kept in `FILE`, so an engine
//! restart while the user stays signed in tells nobody anything), sends every
//! live agent one passive line. `mail::send` wakes an agent whose actor runs,
//! so a running turn takes the line at its next tool boundary (Claude's hook,
//! Codex's and Muse's steer, Antigravity's hook) and an idle one at its next
//! turn. The move notices of the turn where an agent really moves
//! (`runtime_notices::SESSION_UPGRADE`, `SESSION_DOWNGRADE`) are unchanged.
//! Only the helper's own transitions while this engine keeps running are told
//! (decision 94, invariant 6; the user, 2026-10-22 07:34:52Z): a helper that
//! comes or goes with the engine's own start is part of its restart, which
//! the restart notice alone tells. A helper that stops while the user is still
//! signed in is told as such, not as a sign-out.
//! The same change fires the watchdog events `session.signed_in` and
//! `session.signed_out`, and at sign-in working agents idle in Session 0 get
//! their checkup at once (`reminders::checkups_at_sign_in`; the user,
//! 2026-10-16 12:12Z, 2c). Whenever a helper starts hosting, the engine's own
//! start included, the idle CLIs parked in Session 0 are warmed again in the
//! signed-in session (`runtime::rehost_all`; the user, 2026-10-22 14:21Z:
//! "Move them at sign-in"). While the user is signed in and no helper
//! connects, the engine starts the helper's own task, less and less often
//! (`keepalive_wait`, 2d).

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use serde_json::json;

use crate::engine::Engine;

const SIGNED_IN: &str = "signed-in";
const SESSION0: &str = "session0";
/// What agents were last told, in the data folder.
const FILE: &str = "session-placement.json";
const CHECK_EVERY: Duration = Duration::from_secs(2);
/// One transient lease/desktop miss must not move turns or notify agents.
const MISSING_CHECKS: u32 = 3;

/// Placement decisions shared by the watcher and its focused regression tests.
struct Placement {
    told: bool,
    misses: u32,
    last_miss: Option<std::time::Instant>,
    startup_until: Option<std::time::Instant>,
}

#[logged]
impl Placement {
    fn new(signed_in: bool) -> Self { Self { told: signed_in, misses: 0, last_miss: None, startup_until: None } }

    fn startup(signed_in: bool, until: std::time::Instant) -> Self {
        Self { startup_until: Some(until), ..Self::new(signed_in) }
    }

    fn observe(&mut self, hosting: bool, at: std::time::Instant) -> Option<bool> {
        // The engine's own start: a helper that comes or goes with it is part
        // of its restart, so agents count as told without a notice.
        let starting = self.startup_until.is_some_and(|until| at < until);
        if hosting {
            self.startup_until = None;
            if self.told && self.misses > 0 {
                tracing::info!(missed_checks=self.misses,"suppressed transient session-placement blip");
            }
            self.misses = 0;
            self.last_miss = None;
            let news = !self.told && !starting;
            self.told = true;
            return news.then_some(true);
        }
        // Absence before the helper's first reconnect is unknown, not a
        // sign-out. End this grace early on success; never renew it on loss.
        if starting { return None; }
        if self.startup_until.take().is_some() {
            self.told = false;
            return None;
        }
        if !self.told { return None; }
        // Skip overdue ticks in the watcher; this independent guard also
        // rejects burst replays without rejecting normal timer jitter.
        if self.last_miss.is_some_and(|last| at.saturating_duration_since(last) < CHECK_EVERY / 2) { return None; }
        self.last_miss = Some(at);
        self.misses += 1;
        if self.misses < MISSING_CHECKS { return None; }
        self.told = false;
        Some(false)
    }
}

pub const SIGNED_IN_NOTICE: &str = "[ORGTREE SIGN-IN NOTICE] Orgtree's sign-in helper connected for the signed-in user: your next turn runs in their signed-in Windows session, with access to their desktop and apps. orgtree_session shows where you run.";
pub const SIGNED_IN_KEPT_NOTICE: &str = "[ORGTREE SIGN-IN NOTICE] Orgtree's sign-in helper connected for the signed-in user, but your session preference keeps your next turn in Windows Session 0. orgtree_session shows where you run and sets the preference.";
pub const SIGNED_IN_HELD_NOTICE: &str = "[ORGTREE SIGN-IN NOTICE] Orgtree's sign-in helper connected for the signed-in user, but your CLI still runs background work, so your next turn stays in Windows Session 0; a later turn moves once that work is done. orgtree_session shows where you run.";
pub const SIGNED_IN_USE_NOTICE: &str = "[ORGTREE SIGN-IN NOTICE] Orgtree's sign-in helper connected for the signed-in user, but you picked Windows Session 0 for your next turn (orgtree_session `use`); the turns after it follow your preference. orgtree_session shows where you run.";
pub const SIGNED_OUT_NOTICE: &str = "[ORGTREE SIGN-OUT NOTICE] The user signed out: your next turn runs in Windows Session 0, without their desktop and apps. orgtree_session shows where you run.";
pub const HELPER_STOPPED_NOTICE: &str = "[ORGTREE SIGN-OUT NOTICE] Orgtree's sign-in helper stopped while the user is still signed in: Orgtree starts it again, and your next turn waits up to 60 s for it before it runs in Windows Session 0, without their desktop and apps. orgtree_session shows where you run.";

/// The down notice, by whether the engine's user is still signed in (an
/// unread sign-in counts as signed in: only a reading says signed out).
#[nolog]
pub fn down_notice(signed_in: Option<bool>) -> &'static str {
    if signed_in == Some(false) { SIGNED_OUT_NOTICE } else { HELPER_STOPPED_NOTICE }
}

/// Whether a steady reading of where new turns run (`signed-in` while the
/// sign-in helper hosts, else `session0`) is news to agents last told `last`:
/// Some(true) for the signed-in session, Some(false) for Session 0.
#[logged]
pub fn announce(last: &str, now: &str) -> Option<bool> {
    (last != now).then_some(now == SIGNED_IN)
}

/// Start watching (an engine in Session 0 only: elsewhere every turn runs in
/// the signed-in session and nothing moves).
#[logged]
pub fn start(engine: &Arc<Engine>) {
    if !crate::runtime::codex::session0() {
        return;
    }
    let engine = engine.clone();
    tokio::spawn(async move { watch(engine).await });
}

#[logged]
async fn watch(engine: Arc<Engine>) {
    let path = engine.cfg.data_root.join(FILE);
    let mut told = read(&path).unwrap_or_else(|| SESSION0.to_string());
    // Observe immediately: keepalive must run during startup, and a helper
    // that connects then stops must get the ordinary loss debounce.
    let elapsed = (chrono::Utc::now() - engine.boot.started_at).to_std().unwrap_or_default();
    let until = std::time::Instant::now() + crate::runtime::actor::SESSION_SETTLE.saturating_sub(elapsed);
    let mut placement = Placement::startup(told == SIGNED_IN, until);
    let mut keep = Keepalive::default();
    #[cfg(windows)]
    let mut sessions = crate::core_process::Sessions::new();
    let mut tick = tokio::time::interval(CHECK_EVERY);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut was_hosting = false;
    loop {
        tokio::select! {
            _ = engine.shutdown.cancelled() => break,
            _ = tick.tick() => {}
        }
        let hosts = engine.credential_bridge.hosting();
        let hosting = !hosts.is_empty();
        // the user is signed in (read as the core monitor reads it) and no helper
        #[cfg(windows)]
        let signed_in = crate::core_state::sessions(&engine.cfg.data_root, &mut sessions).map(|s| !s.is_empty());
        #[cfg(not(windows))]
        let signed_in: Option<bool> = None;
        #[cfg(windows)]
        keepalive(&engine, &mut keep, signed_in == Some(true) && !hosting).await;
        #[cfg(not(windows))]
        let _ = &mut keep;
        let hosting = hosting && signed_in != Some(false);
        engine.credential_bridge.note_reading(signed_in, hosting);
        crate::vault_gate::tick(&engine);
        let now = if hosting { SIGNED_IN } else { SESSION0 };
        let changed = placement.observe(hosting, std::time::Instant::now());
        if hosting {
            engine.credential_bridge.set_placement_hosts(hosts);
        } else if !placement.told && placement.startup_until.is_none() {
            engine.credential_bridge.set_placement_hosts(Vec::new());
        }
        // a helper that starts hosting, the engine's own start included, takes
        // the idle CLIs parked in Session 0 (the user, 2026-10-22 14:21Z)
        if hosting && !was_hosting {
            crate::runtime::rehost_all(&engine);
        }
        was_hosting = hosting;
        // what agents count as told, also when the engine's own start changed
        // it without a notice
        let counted = if placement.told { SIGNED_IN } else { SESSION0 };
        if told != counted {
            told = counted.to_string();
            write(&path, &told);
        }
        let Some(up) = changed else { continue };
        tracing::info!(to = now, "where new turns run changed; every agent is told");
        if let Err(e) = tell(&engine, up, signed_in).await {
            tracing::warn!(error = %format!("{e:#}"), "the sign-in or sign-out notice could not be sent");
        }
        // watchdogs may wait for it (2c), and working agents idle in Session 0
        // get their checkup now, after the notice, so they move at once
        crate::runtime::watchdogs::events::machine(&engine, if up { "session.signed_in" } else { "session.signed_out" }, json!({ "to": now }));
        if up {
            crate::runtime::reminders::checkups_at_sign_in(&engine).await;
        }
    }
}

/// One passive line to every live agent of every active organization. At
/// sign-in it says where the agent's next turn runs: as its own runtime would
/// start that turn now (`view_of`), else by its stored preference; at a loss,
/// whether the user signed out or only the helper stopped (`down_notice`).
#[logged]
async fn tell(engine: &Arc<Engine>, up: bool, signed_in: Option<bool>) -> anyhow::Result<()> {
    use crate::runtime::session_host as sh;
    let client = engine.db.get().await?;
    let rows = client
        .query(
            "SELECT a.id, a.org_id, a.scope->'session' FROM ot.agents a JOIN ot.orgs o ON o.id = a.org_id
              WHERE a.state = 'live' AND a.kind = 'agent' AND o.state = 'active' ORDER BY a.id",
            &[],
        )
        .await?;
    drop(client);
    let sessions = sh::host_sessions(engine);
    let agents: Vec<(i64, i64, sh::Pref)> = rows
        .iter()
        .map(|r| {
            let pref: Option<serde_json::Value> = r.get(2);
            (r.get(0), r.get(1), sh::parse_pref(pref.as_ref().unwrap_or(&serde_json::Value::Null)).unwrap_or(sh::Pref::SignedIn))
        })
        .collect();
    let views = futures::future::join_all(agents.iter().map(|(agent, _, pref)| async move {
        if up {
            view_of(engine, *agent, pref).await
        } else {
            None
        }
    }))
    .await;
    for ((agent, org, pref), view) in agents.into_iter().zip(views) {
        let text = if up { sign_in_line(sh::choose(&sessions, &pref, None).is_some(), view.as_ref()) } else { down_notice(signed_in) };
        if let Err(e) = crate::domain::mail::system_event(engine, org, agent, text, true, None).await {
            tracing::warn!(agent, error = %format!("{e:#}"), "the sign-in or sign-out notice could not be sent to an agent");
        }
    }
    Ok(())
}

/// How long the sign-in line waits for an agent's runtime to say where its
/// next turn runs.
const ASK: Duration = Duration::from_secs(5);

/// Where an agent's own runtime would start its next turn now (its
/// orgtree_session view), given its stored preference `pref` as that turn
/// will read it: None when its runtime does not run, or does not answer
/// within `ASK`.
#[logged]
async fn view_of(engine: &Arc<Engine>, agent: i64, pref: &crate::runtime::session_host::Pref) -> Option<serde_json::Value> {
    let h = engine.agents.get(agent)?;
    let (tx, rx) = tokio::sync::oneshot::channel();
    if !h.send(crate::runtime::AgentMsg::Session { pref: Some(pref.clone()), use_id: None, reply: tx }) {
        return None;
    }
    tokio::time::timeout(ASK, rx).await.ok()?.ok()
}

/// The sign-in line for one agent: where its own runtime would start its next
/// turn (`view`, its orgtree_session view, in which its on-demand `use` and a
/// CLI held by background work count; rig-sol-b, 2026-10-16), else where its
/// stored preference puts it (`by_pref`: one of the user's sessions).
#[logged]
fn sign_in_line(by_pref: bool, view: Option<&serde_json::Value>) -> &'static str {
    let Some(v) = view else {
        return if by_pref { SIGNED_IN_NOTICE } else { SIGNED_IN_KEPT_NOTICE };
    };
    if v["next_turn"] == SIGNED_IN {
        SIGNED_IN_NOTICE
    } else if v["held_by_background_work"] == true {
        SIGNED_IN_HELD_NOTICE
    } else if v["use"] == 0 {
        SIGNED_IN_USE_NOTICE
    } else {
        SIGNED_IN_KEPT_NOTICE
    }
}

/// How long the user may be signed in with no sign-in helper before the engine
/// starts the helper's own task, by attempts made (the user, 2026-10-16
/// 12:12Z, 2d): 30 s, then 2, 5 and 10 minutes, then every 10 minutes.
#[logged]
pub fn keepalive_wait(attempts: u32) -> Duration {
    Duration::from_secs(match attempts {
        0 => 30,
        1 => 120,
        2 => 300,
        _ => 600,
    })
}

/// The installer's sign-in helper task (tools/boot-engine-task.ps1).
const HELPER_TASK: &str = "Orgtree Credential Helper";
/// A rig proof's own stand-in for it, named in the rig's data folder.
const RIG_HELPER_TASK: &str = "rig-helper-task.txt";

/// The helper's scheduled task the engine may start: the installer's; in a
/// rig engine only a task a proof names, never the machine's own.
#[logged]
pub fn helper_task(rig: bool, rig_named: Option<&str>) -> Option<String> {
    if !rig {
        return Some(format!("\\{HELPER_TASK}"));
    }
    rig_named.map(str::trim).filter(|n| !n.is_empty()).map(|n| format!("\\{}", n.trim_start_matches('\\')))
}

/// The user is signed in and no helper connects: how long, and how often the
/// helper's task was started since.
#[derive(Default)]
#[cfg_attr(not(windows), allow(dead_code))]
struct Keepalive {
    since: Option<std::time::Instant>,
    attempts: u32,
}

/// Whether the helper's task starts now: after `keepalive_wait`, or at once
/// once a helper the engine refused for other administrator rights has left
/// (decision 94, invariant 7: its task runs at the engine's rights).
#[cfg_attr(not(windows), allow(dead_code))]
#[logged]
pub fn keepalive_due(waited: Duration, attempts: u32, refused_left: bool) -> bool {
    refused_left || waited >= keepalive_wait(attempts)
}

/// Start the helper's task when the user has been signed in without a helper
/// for `keepalive_wait`, or a helper refused for its rights has left. A
/// disabled task refuses, which is logged like any other result. Windows
/// only: elsewhere nothing hosts.
#[cfg(windows)]
#[logged]
async fn keepalive(engine: &Arc<Engine>, k: &mut Keepalive, missing: bool) {
    if !missing {
        *k = Keepalive::default();
        return;
    }
    let since = *k.since.get_or_insert_with(std::time::Instant::now);
    if !keepalive_due(since.elapsed(), k.attempts, engine.credential_bridge.rights_refusal_ended()) {
        return;
    }
    let rig = crate::rig::active();
    let named = if rig { std::fs::read_to_string(engine.cfg.data_root.join(RIG_HELPER_TASK)).ok() } else { None };
    let Some(task) = helper_task(rig, named.as_deref()) else { return };
    k.attempts += 1;
    k.since = Some(std::time::Instant::now());
    let result = run_task(&task).await;
    tracing::info!(task = %task, attempt = k.attempts, result = %result,
        "the user is signed in but no sign-in helper connected: started the helper's task");
}

/// `schtasks /Run` by its absolute path; its exit code and first line.
#[cfg(windows)]
#[logged]
async fn run_task(task: &str) -> String {
    use std::os::windows::process::CommandExt;
    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
    let exe = std::path::PathBuf::from(root).join("System32").join("schtasks.exe");
    let task = task.to_string();
    tokio::task::spawn_blocking(move || {
        match std::process::Command::new(&exe).args(["/Run", "/TN", &task]).creation_flags(0x0800_0000).output() {
            Ok(o) => {
                let text = String::from_utf8_lossy(if o.status.success() { &o.stdout } else { &o.stderr }).trim().to_string();
                format!("exit {}: {}", o.status.code().unwrap_or(-1), text.lines().next().unwrap_or(""))
            }
            Err(e) => format!("schtasks could not start: {e}"),
        }
    })
    .await
    .unwrap_or_else(|e| format!("schtasks could not start: {e}"))
}

#[logged]
fn read(path: &Path) -> Option<String> {
    let v: serde_json::Value = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    v["placement"].as_str().filter(|p| *p == SIGNED_IN || *p == SESSION0).map(str::to_owned)
}

#[logged]
fn write(path: &Path, placement: &str) {
    let tmp = path.with_extension("json.tmp");
    let body = json!({ "placement": placement, "at": crate::util::iso(chrono::Utc::now()) }).to_string();
    if std::fs::write(&tmp, body).is_ok() {
        let _ = std::fs::rename(&tmp, path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_delayed_helper_does_not_announce_false_signout_or_signin() {
        let at = std::time::Instant::now();
        let mut p = Placement::startup(true, at + Duration::from_secs(60));
        for sec in (0..36).step_by(2) {
            assert_eq!(p.observe(false, at + Duration::from_secs(sec)), None);
            assert!(p.told);
        }
        assert_eq!(p.observe(true, at + Duration::from_secs(35)), None);
        assert!(p.startup_until.is_none());
        assert_eq!(p.misses, 0);
    }

    #[test]
    fn a_helper_missing_after_the_engines_startup_is_part_of_its_restart() {
        // invariant 6 (the user, 2026-10-22 07:34:52Z): when the Session 0
        // engine cycles too, only its restart notice; the next turn's move
        // notice tells each agent where it runs
        let at = std::time::Instant::now();
        let mut p = Placement::startup(true, at + Duration::from_secs(60));
        for sec in [59, 60, 62, 64, 66, 68] {
            assert_eq!(p.observe(false, at + Duration::from_secs(sec)), None, "no down notice at {sec} s");
        }
        assert!(!p.told, "agents now count as told Session 0, silently");
        // a later helper is a transition while the engine stays up
        assert_eq!(p.observe(true, at + Duration::from_secs(70)), Some(true));
    }

    #[test]
    fn startup_grace_ends_on_first_helper_and_does_not_hide_later_loss() {
        let at = std::time::Instant::now();
        let mut p = Placement::startup(true, at + Duration::from_secs(60));
        assert_eq!(p.observe(true, at + Duration::from_secs(1)), None);
        assert_eq!(p.observe(false, at + Duration::from_secs(2)), None);
        assert_eq!(p.observe(false, at + Duration::from_secs(4)), None);
        assert_eq!(p.observe(false, at + Duration::from_secs(6)), Some(false));
        assert_eq!(p.observe(true, at + Duration::from_secs(8)), Some(true));
    }

    #[test]
    fn a_helper_that_comes_up_with_the_engine_is_part_of_its_restart() {
        let at = std::time::Instant::now();
        let mut p = Placement::startup(false, at + Duration::from_secs(60));
        assert_eq!(p.observe(false, at), None);
        assert!(p.startup_until.is_some());
        assert_eq!(p.observe(true, at + Duration::from_secs(2)), None, "no up notice for a helper that cycles with the engine");
        assert!(p.told, "agents now count as told the signed-in session, silently");
        assert_eq!(p.observe(true, at + Duration::from_secs(4)), None);
        // and a later loss is the helper's own transition
        for sec in [6, 8] { assert_eq!(p.observe(false, at + Duration::from_secs(sec)), None); }
        assert_eq!(p.observe(false, at + Duration::from_secs(10)), Some(false));
    }

    #[test]
    fn the_notices_say_what_went_up_or_down() {
        // invariant 6: a helper restart is no sign-in, a helper crash no sign-out
        for line in [SIGNED_IN_NOTICE, SIGNED_IN_KEPT_NOTICE, SIGNED_IN_HELD_NOTICE, SIGNED_IN_USE_NOTICE] {
            assert!(line.starts_with("[ORGTREE SIGN-IN NOTICE] Orgtree's sign-in helper connected"), "{line}");
        }
        assert!(down_notice(Some(false)).starts_with("[ORGTREE SIGN-OUT NOTICE] The user signed out"));
        let stopped = down_notice(Some(true));
        assert!(stopped.starts_with("[ORGTREE SIGN-OUT NOTICE] Orgtree's sign-in helper stopped while the user is still signed in"), "{stopped}");
        assert!(stopped.contains("waits up to 60 s"), "{stopped}");
        assert_eq!(down_notice(None), down_notice(Some(true)), "unread sign-in state reads as the helper's own stop");
    }

    #[test]
    fn session_blip_one_miss_then_recovery_stays_signed_in() {
        let at = std::time::Instant::now();
        let mut p = Placement::new(true);
        assert_eq!(p.observe(false,at),None);
        assert_eq!(p.observe(true,at+Duration::from_secs(2)),None);
        assert!(p.told);
    }

    #[test]
    fn session_blip_real_signout_needs_three_checks() {
        let at = std::time::Instant::now();
        let mut p = Placement::new(true);
        assert_eq!(p.observe(false,at),None);
        assert_eq!(p.observe(false,at+Duration::from_secs(2)),None);
        assert!(p.told,"placement must stay signed in during debounce");
        assert_eq!(p.observe(false,at+Duration::from_secs(4)),Some(false));
        assert_eq!(p.observe(false,at+Duration::from_secs(6)),None);
    }

    #[test]
    fn session_blip_recovery_is_immediate_and_clears_misses() {
        let at = std::time::Instant::now();
        let mut p = Placement::new(false);
        assert_eq!(p.observe(true,at),Some(true));
        assert_eq!(p.observe(false,at+Duration::from_secs(2)),None);
        assert_eq!(p.observe(true,at+Duration::from_secs(4)),None);
        assert_eq!(p.observe(false,at+Duration::from_secs(6)),None);
        assert_eq!(p.observe(false,at+Duration::from_secs(8)),None);
        assert_eq!(p.observe(false,at+Duration::from_secs(10)),Some(false));
    }

    #[test]
    fn session_blip_overdue_timer_burst_cannot_confirm_signout() {
        let at = std::time::Instant::now();
        let mut p = Placement::new(true);
        for _ in 0..10 { assert_eq!(p.observe(false,at),None); }
        assert!(p.told);
    }

    #[test]
    fn session_blip_logging_is_once_per_recovered_sequence() {
        // Callsite interest is process-global, even for thread-local subscribers.
        // Keep unrelated parallel tests from registering or rebuilding these
        // callsites while this test checks an exact event count.
        const CHILD: &str = "ORGTREE_SESSION_BLIP_LOG_TEST_CHILD";
        const TEST: &str = "runtime::session_watch::tests::session_blip_logging_is_once_per_recovered_sequence";
        if std::env::var_os(CHILD).is_none() {
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", TEST, "--nocapture", "--test-threads=1"])
                .env(CHILD, "1")
                .output().expect("run isolated tracing assertion");
            assert!(output.status.success(), "isolated tracing assertion failed: {}\n{}\n{}",
                output.status, String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
            assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed; 0 failed"),
                "the isolated test must actually execute");
            return;
        }
        use std::sync::{Arc,atomic::{AtomicUsize,Ordering}};
        use tracing_subscriber::prelude::*;
        struct Blips(Arc<AtomicUsize>);
        impl<S:tracing::Subscriber> tracing_subscriber::Layer<S> for Blips {
            fn on_event(&self,event:&tracing::Event<'_>,_:tracing_subscriber::layer::Context<'_,S>) {
                struct Message(bool);
                impl tracing::field::Visit for Message {
                    fn record_debug(&mut self,f:&tracing::field::Field,v:&dyn std::fmt::Debug) {
                        if f.name()=="message"&&format!("{v:?}").contains("suppressed transient session-placement blip") {self.0=true;}
                    }
                }
                let mut m=Message(false);event.record(&mut m);
                if m.0 {self.0.fetch_add(1,Ordering::Relaxed);}
            }
        }
        let logs=Arc::new(AtomicUsize::new(0));
        let dispatch=tracing::Dispatch::new(tracing_subscriber::registry().with(Blips(logs.clone())));
        // Reproduce a parallel test's first recovery on a thread with no
        // subscriber, after the collector exists but before it is installed.
        // tracing-core's single-dispatcher fast path caches Interest::never.
        std::thread::spawn(|| {
            let at=std::time::Instant::now();let mut p=Placement::new(true);
            assert_eq!(p.observe(false,at),None);
            assert_eq!(p.observe(true,at+Duration::from_secs(2)),None);
        }).join().unwrap();
        tracing::dispatcher::with_default(&dispatch,||{
            // Installing an existing dispatch does not invalidate Interest::never
            // cached by the no-subscriber thread. Rebuild with this collector active.
            tracing::callsite::rebuild_interest_cache();
            let at=std::time::Instant::now();let mut p=Placement::new(true);
            for (sec,good) in [(0,false),(2,true),(4,true),(6,false),(8,false),(10,true),(12,true)] {
                assert_eq!(p.observe(good,at+Duration::from_secs(sec)),None);
            }
        });
        assert_eq!(logs.load(Ordering::Relaxed),2);
    }

    #[test]
    fn only_a_change_from_what_agents_were_last_told_is_announced() {
        assert_eq!(announce("session0", "signed-in"), Some(true));
        assert_eq!(announce("signed-in", "session0"), Some(false));
        assert_eq!(announce("signed-in", "signed-in"), None);
        assert_eq!(announce("session0", "session0"), None);
    }

    /// The user, 2026-10-16 12:12Z (2d): when the user is signed in and no
    /// helper connects, the engine starts the helper's task after 30 s, then
    /// waits 2, 5 and 10 minutes between attempts.
    #[test]
    fn the_helper_is_started_after_30_s_then_less_and_less_often() {
        let s = |n| keepalive_wait(n).as_secs();
        assert_eq!((s(0), s(1), s(2), s(3), s(9)), (30, 120, 300, 600, 600));
        assert!(!keepalive_due(Duration::from_secs(29), 0, false));
        assert!(keepalive_due(Duration::from_secs(30), 0, false));
    }

    /// Invariant 7: a helper refused for other administrator rights leaves,
    /// and its task, which runs at the engine's rights, starts at once, so
    /// both sessions are available again within seconds (invariant 5).
    #[test]
    fn a_helper_refused_for_its_rights_is_started_again_at_once() {
        assert!(keepalive_due(Duration::ZERO, 0, true));
        assert!(keepalive_due(Duration::from_secs(1), 3, true));
    }

    /// A rig engine never starts the machine's own helper task, only one a
    /// proof names.
    #[test]
    fn a_rig_engine_starts_only_the_task_a_proof_names() {
        assert_eq!(helper_task(false, None).as_deref(), Some("\\Orgtree Credential Helper"));
        assert_eq!(helper_task(false, Some("x")).as_deref(), Some("\\Orgtree Credential Helper"));
        assert_eq!(helper_task(true, None), None);
        assert_eq!(helper_task(true, Some(" ")), None);
        assert_eq!(helper_task(true, Some("OrgtreeRigProof-1")).as_deref(), Some("\\OrgtreeRigProof-1"));
    }

    #[test]
    fn what_agents_were_told_survives_a_restart() {
        let dir = std::env::temp_dir().join(format!("orgtree-session-watch-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(FILE);
        assert_eq!(read(&path), None, "nothing told yet: the caller starts from Session 0");
        write(&path, SIGNED_IN);
        assert_eq!(read(&path).as_deref(), Some(SIGNED_IN));
        std::fs::write(&path, r#"{"placement":"elsewhere"}"#).unwrap();
        assert_eq!(read(&path), None, "an unknown value counts as nothing told");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn each_notice_is_one_line_and_names_where_the_next_turn_runs() {
        assert!(!SIGNED_IN_NOTICE.contains('\n') && SIGNED_IN_NOTICE.contains("your next turn runs in their signed-in Windows session"));
        assert!(!SIGNED_IN_KEPT_NOTICE.contains('\n') && SIGNED_IN_KEPT_NOTICE.contains("keeps your next turn in Windows Session 0"));
        assert!(!SIGNED_IN_HELD_NOTICE.contains('\n') && SIGNED_IN_HELD_NOTICE.contains("your next turn stays in Windows Session 0"));
        assert!(!SIGNED_IN_USE_NOTICE.contains('\n') && SIGNED_IN_USE_NOTICE.contains("you picked Windows Session 0 for your next turn"));
        assert!(!SIGNED_OUT_NOTICE.contains('\n') && SIGNED_OUT_NOTICE.contains("your next turn runs in Windows Session 0"));
    }

    // sign_in_line(by preference, the runtime's view): rig-sol-b's finding on
    // 0bc97a4 (2026-10-16 13:27Z): the line says where the agent's own
    // runtime will start its next turn, as orgtree_session reports it.

    #[test]
    fn a_cli_held_by_background_work_keeps_the_next_turn_in_session0_and_the_line_says_so() {
        let held = json!({ "next_turn": "session0", "held_by_background_work": true, "use": null });
        assert!(sign_in_line(true, Some(&held)).contains("background work"));
    }

    #[test]
    fn a_pick_of_session0_for_the_next_turn_keeps_it_there_and_the_line_says_so() {
        let picked = json!({ "next_turn": "session0", "held_by_background_work": false, "use": 0 });
        assert!(sign_in_line(true, Some(&picked)).contains("you picked Windows Session 0 for your next turn"));
    }

    #[test]
    fn a_session_picked_for_the_next_turn_wins_over_a_session0_preference() {
        let picked = json!({ "next_turn": "signed-in", "held_by_background_work": false, "use": 7 });
        assert_eq!(sign_in_line(false, Some(&picked)), SIGNED_IN_NOTICE);
    }

    /// With no runtime answering, the stored preference decides, as before.
    #[test]
    fn without_a_runtime_the_preference_decides() {
        assert_eq!(sign_in_line(true, None), SIGNED_IN_NOTICE);
        assert_eq!(sign_in_line(false, None), SIGNED_IN_KEPT_NOTICE);
        let kept = json!({ "next_turn": "session0", "held_by_background_work": false, "use": null });
        assert_eq!(sign_in_line(false, Some(&kept)), SIGNED_IN_KEPT_NOTICE);
    }
}
