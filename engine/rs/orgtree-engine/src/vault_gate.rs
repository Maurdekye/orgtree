//! When the user's saved Windows sign-ins may be read
//! (docs/rust-engine/boot-credential-warning.md, "Nothing reads the vault
//! before the first sign-in").
//!
//! The boot engine runs on an S4U logon, which has no key for the user's
//! DPAPI data until the user has signed in to Windows. Reading Credential
//! Manager before that fails, and the saved sign-ins were gone afterwards
//! (measured 2026-12-18 and 2026-12-28). So nothing here reads it earlier:
//! not the engine, and not `agy`, `gh` or `git` started by it.
//!
//! The one place that decides. An engine that runs in the user's own session,
//! a standalone engine and other systems are always `Open`, as before.

use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::Arc;

use crate::engine::Engine;

/// How long a sign-in without a connected helper counts as unfinished. The
/// same wait as a turn start's for the helper, so a missing helper delays
/// these agents by a minute and never holds them for good.
const CONFIRM_MS: i64 = crate::runtime::session_host::SETTLE_MS;

/// The user, 2026-12-28 20:24:16Z: "Keep them running". Google agents, `gh`
/// and `git` go on after a sign-out. True makes a
/// sign-out hold them again, as before the first sign-in.
const HOLD_AFTER_SIGN_OUT: bool = false;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Vault {
    /// The user is signed in: everything may read.
    Open,
    /// Signed out again after a sign-in this engine saw: the engine itself
    /// reads nothing, agents go on.
    SignedOut,
    /// No sign-in since this engine started. Nothing may read.
    BeforeSignIn,
    /// The same, because Windows cannot say whether the user is signed in and
    /// no signed-in helper or app has connected.
    Unknown,
}

#[nolog]
impl Vault {
    /// Whether the engine itself may read the saved sign-ins now.
    pub fn engine_may_read(self) -> bool {
        self == Vault::Open
    }
    /// Whether an agent's command that reads them may run now.
    pub fn agents_may_read(self) -> bool {
        self == Vault::Open || (self == Vault::SignedOut && !HOLD_AFTER_SIGN_OUT)
    }
}

/// What the engine knows about the sign-in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reading {
    /// the engine's own logon has no key of its own (the boot engine)
    pub isolated: bool,
    /// the session watch's last reading (None: not read, or Windows cannot say)
    pub signed_in: Option<bool>,
    /// for how long that reading has said "signed in"
    pub signed_in_ms: i64,
    /// a helper or the app, checked to run on the user's interactive logon, is connected
    pub helper: bool,
    /// this engine has seen `Open` before
    pub seen: bool,
}

#[nolog]
pub fn decide(r: &Reading) -> Vault {
    if !r.isolated {
        return Vault::Open;
    }
    let open = match r.signed_in {
        // a helper's lease outlives a sign-out by some seconds
        Some(false) => false,
        Some(true) => r.helper || r.signed_in_ms >= CONFIRM_MS,
        None => r.helper,
    };
    if open {
        Vault::Open
    } else if r.seen {
        Vault::SignedOut
    } else if r.signed_in.is_none() {
        Vault::Unknown
    } else {
        Vault::BeforeSignIn
    }
}

/// The gate's memory, one per engine.
#[derive(Default)]
pub struct Gate {
    seen: AtomicBool,
    /// Unix ms since when the reading says "signed in" (0: it does not)
    since: AtomicI64,
    /// the last state the watch acted on was `Open`
    open: AtomicBool,
    /// a rig engine has seen its stand-in for a signed-out user
    stand_in: AtomicBool,
    #[cfg(test)]
    pub test: std::sync::Mutex<Option<Reading>>,
}

#[nolog]
impl Gate {
    /// Each reading of the session watch.
    pub fn note(&self, signed_in: Option<bool>, now_ms: i64) {
        if signed_in == Some(true) {
            let _ = self.since.compare_exchange(0, now_ms, Ordering::Relaxed, Ordering::Relaxed);
        } else {
            self.since.store(0, Ordering::Relaxed);
        }
    }
}

/// The state now. Reads only what the engine already knows; never the vault.
#[nolog]
pub fn now(engine: &Engine) -> Vault {
    let gate = &engine.credential_bridge.vault;
    #[cfg(test)]
    let reading = match *gate.test.lock().unwrap() {
        Some(r) => Reading { seen: r.seen || gate.seen.load(Ordering::Relaxed), ..r },
        None => return Vault::Open,
    };
    #[cfg(not(test))]
    let reading = {
        let bridge = &engine.credential_bridge;
        let since = gate.since.load(Ordering::Relaxed);
        Reading {
            isolated: isolated(engine),
            signed_in: bridge.user_signed_in(),
            signed_in_ms: if since == 0 { 0 } else { chrono::Utc::now().timestamp_millis() - since },
            helper: bridge.ready() || bridge.can_host(),
            seen: gate.seen.load(Ordering::Relaxed),
        }
    };
    let state = decide(&reading);
    if state == Vault::Open {
        gate.seen.store(true, Ordering::Relaxed);
    }
    state
}

/// The boot engine: Session 0 on Windows. A standalone engine has no desktop
/// sign-in to wait for. A rig engine's fixtures never reach the real vault, so
/// it is gated only once its stand-in for a signed-out user has been there.
#[cfg(not(test))]
#[nolog]
fn isolated(engine: &Engine) -> bool {
    if !cfg!(windows) || engine.cfg.standalone || !crate::runtime::codex::session0() {
        return false;
    }
    if !crate::rig::active() {
        return true;
    }
    let stand_in = &engine.credential_bridge.vault.stand_in;
    if engine.cfg.data_root.join("core-rig-signed-out").is_file() {
        stand_in.store(true, Ordering::Relaxed);
    }
    stand_in.load(Ordering::Relaxed)
}

/// The session watch's check, every two seconds: once the vault opens, the
/// Google sign-in is read and the agents that waited for it start.
#[nolog]
pub fn tick(engine: &Arc<Engine>) {
    let gate = &engine.credential_bridge.vault;
    let state = now(engine);
    if state != Vault::Open {
        if gate.open.swap(false, Ordering::Relaxed) {
            tracing::info!(?state, "the user signed out of Windows: the engine no longer reads the saved Windows sign-ins");
        }
        return;
    }
    if gate.open.swap(true, Ordering::Relaxed) {
        return;
    }
    tracing::info!("the user is signed in to Windows: saved Windows sign-ins may be read; agents that waited for them start");
    let engine = engine.clone();
    tokio::spawn(async move {
        crate::providers::refresh_status(&engine, crate::providers::status_refresh::Scope::Google).await;
        crate::accounts::wake_waiting(&engine, crate::accounts::Waiting::Provider("google".into())).await;
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn boot() -> Reading {
        Reading { isolated: true, signed_in: Some(false), signed_in_ms: 0, helper: false, seen: false }
    }

    #[test]
    fn the_boot_engine_reads_nothing_before_the_first_sign_in() {
        for r in [boot(), Reading { signed_in: None, ..boot() }, Reading { signed_in: Some(true), signed_in_ms: 500, ..boot() }] {
            let state = decide(&r);
            assert!(!state.engine_may_read(), "{r:?}");
            assert!(!state.agents_may_read(), "{r:?}");
        }
        assert_eq!(decide(&boot()), Vault::BeforeSignIn);
        assert_eq!(decide(&Reading { signed_in: None, ..boot() }), Vault::Unknown);
    }

    #[test]
    fn a_sign_in_opens_with_its_helper_at_once_and_without_one_after_a_minute() {
        let on = Reading { signed_in: Some(true), signed_in_ms: 1_000, ..boot() };
        assert_eq!(decide(&on), Vault::BeforeSignIn);
        assert_eq!(decide(&Reading { helper: true, ..on }), Vault::Open);
        assert_eq!(decide(&Reading { signed_in_ms: CONFIRM_MS, ..on }), Vault::Open, "a missing helper never holds agents for good");
        assert_eq!(decide(&Reading { signed_in: None, helper: true, ..boot() }), Vault::Open, "a connected helper proves the sign-in");
        assert_eq!(decide(&Reading { signed_in: Some(false), helper: true, ..boot() }), Vault::BeforeSignIn, "a lease outlives the sign-out");
    }

    /// The user, 2026-12-28 20:24:16Z: "Keep them running".
    #[test]
    fn after_a_sign_out_agents_go_on_and_the_engine_stops_reading() {
        let state = decide(&Reading { seen: true, ..boot() });
        assert_eq!(state, Vault::SignedOut);
        assert!(!state.engine_may_read());
        assert!(state.agents_may_read());
    }

    #[test]
    fn an_engine_on_the_users_own_logon_is_never_held() {
        assert_eq!(decide(&Reading { isolated: false, signed_in: None, ..boot() }), Vault::Open);
    }

    #[test]
    fn a_sign_in_is_timed_from_its_first_reading_and_starts_over() {
        let gate = Gate::default();
        gate.note(Some(true), 1_000);
        gate.note(Some(true), 9_000);
        assert_eq!(gate.since.load(Ordering::Relaxed), 1_000);
        gate.note(Some(false), 10_000);
        gate.note(Some(true), 12_000);
        assert_eq!(gate.since.load(Ordering::Relaxed), 12_000);
    }
}
