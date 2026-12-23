//! Small local lifecycle journal shared by the engine, boot host and helper.
//! Contains process identities and transition intent only, never credentials.
//! The engine owns the snapshot. Any survivor may atomically latch a stop for
//! that exact generation. An old observer cannot stop or revive a new one.
use crate::core_process::{self, Identity, Life, Session};
use serde::{Deserialize, Serialize};
use std::{io::{Read, Write}, path::{Path, PathBuf}};

const FILE: &str = "core-lifecycle.json";
const MAX: u64 = 16 * 1024;

/// WTS in production. The debug rig can model normal sign-out without logging
/// the real operator out; its marker is accepted only in a non-live rig root.
#[cfg(windows)]
#[nolog]
pub fn sessions(root: &Path, source: &mut Option<core_process::Sessions>) -> Option<Vec<Session>> {
    #[cfg(debug_assertions)]
    if std::env::var("ORGTREE_ENGINE_RIG").as_deref() == Ok("1")
        && std::env::var("ORGTREE_ENGINE_SAFE_START").as_deref() == Ok("1")
        && root.join(".orgtree-rig-root").is_file()
    {
        let resolved = root.canonicalize().ok()?;
        let live = dirs::data_dir()?.join("Orgtree v2").canonicalize().ok()?;
        if !resolved.to_string_lossy().to_lowercase().starts_with(&live.to_string_lossy().to_lowercase())
            && root.join("core-rig-signed-out").is_file() { return Some(vec![]); }
    }
    #[cfg(not(debug_assertions))] let _ = root;
    source.as_mut().and_then(|s| s.read())
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Snapshot {
    pub generation: String,
    pub engine: Identity,
    pub host: Option<Identity>,
    pub desktop: Option<Identity>,
    pub helper: Option<Identity>,
    pub sessions: Vec<Session>,
    pub transition_until: i64,
    pub transition_desktop: Option<Identity>,
    #[serde(default)]
    pub installing: bool,
    #[serde(default)]
    pub completion_requested: bool,
}

#[nolog]
pub fn now() -> i64 { chrono::Utc::now().timestamp_millis() }

#[nolog]
pub fn read(root: &Path) -> Option<Snapshot> {
    let mut bytes = Vec::new();
    std::fs::File::open(root.join(FILE)).ok()?.take(MAX + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > MAX { return None; }
    let value: Snapshot = serde_json::from_slice(&bytes).ok()?;
    (valid_generation(&value.generation) && value.sessions.len() <= 32).then_some(value)
}

#[nolog]
fn valid_generation(value: &str) -> bool {
    value.len() == 32 && value.bytes().all(|b| b.is_ascii_hexdigit())
}

#[nolog]
fn stop_path(root: &Path, generation: &str) -> Option<PathBuf> {
    valid_generation(generation).then(|| root.join(format!("core-stop-{generation}.json")))
}

#[nolog]
pub fn stopped(root: &Path, state: &Snapshot) -> bool {
    stop_path(root, &state.generation).is_some_and(|p| p.is_file()) || manual_quit_matches(root, &state.sessions)
}

#[nolog]
fn manual_quit_matches(root: &Path, active: &[Session]) -> bool {
    let mut bytes = Vec::new();
    let Ok(f) = std::fs::File::open(root.join("core-manual-quit.json")) else { return false; };
    if f.take(MAX + 1).read_to_end(&mut bytes).is_err() || bytes.len() as u64 > MAX { return true; }
    let Ok(sessions) = serde_json::from_slice::<Vec<Session>>(&bytes) else { return true; };
    sessions.iter().any(|s| active.contains(s))
}

/// Root-wide for this operator logon: closes the old/new-generation race when
/// manual Quit overlaps a replacement engine publishing its own snapshot.
#[nolog]
pub fn manual_quit(root: &Path, state: &Snapshot) -> std::io::Result<()> {
    manual_quit_sessions(root, &state.sessions)?;
    stop(root, state, "manual quit")
}

#[nolog]
pub fn manual_quit_sessions(root: &Path, sessions: &[Session]) -> std::io::Result<()> {
    if sessions.is_empty() { return Err(std::io::ErrorKind::InvalidInput.into()); }
    let tmp = root.join(format!(".core-quit-{}.tmp", uuid::Uuid::new_v4().simple()));
    let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(&tmp)?;
    f.write_all(&serde_json::to_vec(sessions)?)?; f.sync_all()?; drop(f);
    replace(&tmp, &root.join("core-manual-quit.json"))
}

#[nolog]
pub fn stop(root: &Path, state: &Snapshot, reason: &str) -> std::io::Result<()> {
    // A stale observer is harmless even if a new snapshot is committed between
    // this check and create_new: the filename binds its action to the old epoch.
    if read(root).is_none_or(|s| s.generation != state.generation) { return Ok(()); }
    let path = stop_path(root, &state.generation).ok_or(std::io::ErrorKind::InvalidInput)?;
    match std::fs::OpenOptions::new().write(true).create_new(true).open(path) {
        Ok(mut f) => {
            f.write_all(serde_json::json!({"generation":state.generation,"reason":reason,"at_ms":now()}).to_string().as_bytes())?;
            f.sync_all()
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
        Err(e) => Err(e),
    }
}

#[nolog]
pub fn write(root: &Path, state: &Snapshot) -> std::io::Result<()> {
    let bytes = serde_json::to_vec(state)?;
    if bytes.len() as u64 > MAX { return Err(std::io::ErrorKind::InvalidData.into()); }
    let tmp = root.join(format!(".core-lifecycle-{}.tmp", uuid::Uuid::new_v4().simple()));
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&tmp)?;
    file.write_all(&bytes)?;
    file.sync_all()?;
    drop(file);
    let result = replace(&tmp, &root.join(FILE));
    if result.is_err() { let _ = std::fs::remove_file(tmp); }
    result
}

#[cfg(windows)]
#[nolog]
fn replace(from: &Path, to: &Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH};
    let from: Vec<_> = from.as_os_str().encode_wide().chain(Some(0)).collect();
    let to: Vec<_> = to.as_os_str().encode_wide().chain(Some(0)).collect();
    if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH) } == 0 {
        Err(std::io::Error::last_os_error())
    } else { Ok(()) }
}
#[cfg(not(windows))]
#[nolog]
fn replace(from: &Path, to: &Path) -> std::io::Result<()> { std::fs::rename(from, to) }

#[nolog]
pub fn recovery_deferred(state: &Snapshot) -> bool {
    // Intent has an absolute, nonextendable deadline. An expired operation
    // can be reported unavailable but cannot suppress recovery forever.
    state.transition_until > now()
}

/// The deadline alone. One further ahead than any allowance (the clock was set back) counts as passed.
#[nolog]
pub fn transition_in_time(state: &Snapshot) -> bool {
    let remaining = state.transition_until.saturating_sub(now());
    remaining > 0 && remaining <= 180_000
}

#[nolog]
pub fn transition(state: &Snapshot) -> bool {
    transition_in_time(state)
        && (state.installing || state.transition_desktop.as_ref().is_some_and(|d| core_process::life(d) == Life::Alive))
}

/// Called by survivors and automatic launch paths. A task retry must not bring
/// the stopped epoch back while the same operator logon is still present.
#[nolog]
pub fn blocked(root: &Path, sessions: &[Session]) -> bool {
    if manual_quit_matches(root, sessions) { return true; }
    let Some(state) = read(root) else { return false };
    stopped(root, &state) && state.sessions.iter().any(|s| sessions.contains(s))
}

/// Only an explicit application stop is terminal. Unexpected engine loss
/// leaves the desktop and helper alive for independent recovery (user 2026-10-12).
#[nolog]
pub fn observe_engine(root: &Path, state: &Snapshot, sessions: &[Session]) -> bool {
    if !state.sessions.iter().any(|s| sessions.contains(s)) { return false; }
    if stopped(root, state) { return true; }
    false
}

/// Why `begin` refused a new launch. `core-control begin` prints it as one
/// JSON line of fixed words and numbers (never a path or process text), so
/// the desktop can record which member held the launch back and why.
#[derive(Debug, PartialEq, Eq)]
pub enum Refusal {
    /// members of the stopped cohort not proven gone: role, life, and for an
    /// Unknown one the probe call and Windows error behind it
    Members(Vec<(&'static str, Life, Option<core_process::Failed>)>),
    /// the stopped generation's snapshot could not be removed
    Session,
    /// the manual-Quit barrier could not be removed
    Quit,
}

impl Refusal {
    #[nolog]
    pub fn message(&self) -> &'static str {
        match self {
            Refusal::Members(_) => "The previous Orgtree session is still stopping. Wait for it to finish, then reopen Orgtree.",
            Refusal::Session => "Could not release the previous Orgtree session.",
            Refusal::Quit => "Could not release the previous manual Quit.",
        }
    }

    #[nolog]
    pub fn json(&self) -> serde_json::Value {
        let refused = match self { Refusal::Members(_) => "members", Refusal::Session => "session", Refusal::Quit => "quit" };
        let mut out = serde_json::json!({"refused": refused, "message": self.message()});
        if let Refusal::Members(members) = self {
            out["members"] = members.iter().map(|(role, life, failed)| {
                let mut m = serde_json::json!({"role": role, "life": if *life == Life::Alive { "alive" } else { "unknown" }});
                if let Some(f) = failed { m["stage"] = f.stage.into(); m["os"] = f.os.into(); }
                m
            }).collect();
        }
        out
    }
}

/// Only a new desktop launch calls this (never its retry/recovery loop). It
/// cannot clear a stop while any member of the previous cohort still runs.
#[nolog]
pub fn begin(root: &Path) -> Result<(), Refusal> {
    let Some(state) = read(root) else {
        // A Quit before the first engine journal still has a barrier. An
        // explicit desktop launch can clear it; automatic launches never do.
        return match std::fs::remove_file(root.join("core-manual-quit.json")) {
            Ok(()) => Ok(()), Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(_) => Err(Refusal::Quit),
        };
    };
    if !stopped(root, &state) { return Ok(()); }
    // every stamped member is probed, so the refusal names all that held it back
    let held: Vec<_> = [("engine", Some(&state.engine)), ("host", state.host.as_ref()),
        ("desktop", state.desktop.as_ref()), ("helper", state.helper.as_ref())]
        .into_iter().filter_map(|(role, m)| m.map(|m| (role, core_process::diagnose(m))))
        .filter(|(_, (life, _))| *life != Life::Gone).map(|(role, (life, failed))| (role, life, failed)).collect();
    if !held.is_empty() { return Err(Refusal::Members(held)); }
    // Removing the old snapshot releases automatic-start suppression. Its
    // immutable stop record remains as small durable shutdown evidence.
    std::fs::remove_file(root.join(FILE)).map_err(|_| Refusal::Session)?;
    match std::fs::remove_file(root.join("core-manual-quit.json")) {
        Ok(()) => Ok(()), Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(_) => Err(Refusal::Quit),
    }
}

/// The writers of `root` a Data location move must see exit before it scans
/// the folder: the engine, boot host and sign-in helper stamped in the
/// snapshot, the desktop recovery watch (`core-recovery-watcher.json`) and the
/// credential broker (`broker`: whether its per-root mutex still exists).
/// Each is judged by its stamped identity (PID plus creation time), never by
/// image name. Read-only: nothing is written into `root`. Returns the members
/// not proven gone; empty means quiet.
#[nolog]
pub fn unquiet_writers(root: &Path, broker: Life) -> Vec<(&'static str, Life)> {
    let mut out = Vec::new();
    // Only a record that does not exist is absent: one that is there but
    // cannot be opened or read (invalid, held without sharing) is unknown,
    // so the move waits and then rolls back (R6-R1).
    match std::fs::File::open(root.join(FILE)) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => out.push(("snapshot", Life::Unknown)),
        Ok(_) => match read(root) {
            Some(state) => {
                for (role, who) in [("engine", Some(&state.engine)), ("host", state.host.as_ref()), ("helper", state.helper.as_ref())] {
                    if let Some(who) = who {
                        let life = core_process::life(who);
                        if life != Life::Gone { out.push((role, life)); }
                    }
                }
            }
            None => out.push(("snapshot", Life::Unknown)),
        },
    }
    let mut bytes = Vec::new();
    match std::fs::File::open(root.join("core-recovery-watcher.json")) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => out.push(("watcher", Life::Unknown)),
        Ok(f) => {
            if f.take(MAX + 1).read_to_end(&mut bytes).is_ok() && bytes.len() as u64 <= MAX {
                match serde_json::from_slice::<(Identity, Identity)>(&bytes) {
                    Ok((_desktop, watcher)) => {
                        let life = core_process::life(&watcher);
                        if life != Life::Gone { out.push(("watcher", life)); }
                    }
                    Err(_) => out.push(("watcher", Life::Unknown)),
                }
            } else {
                out.push(("watcher", Life::Unknown));
            }
        }
    }
    if broker != Life::Gone { out.push(("broker", broker)); }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    /// R6: a move scans the old folder only once every stamped writer is
    /// gone. A live member (this test process) or an unreadable watcher record
    /// keeps it unquiet; gone members, an absent watcher record and an exited
    /// broker leave it quiet.
    #[cfg(windows)]
    #[test]
    fn a_data_move_waits_for_every_stamped_writer_of_its_folder() {
        let dir = std::env::temp_dir().join(format!("orgtree-core-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let alive = core_process::identity(std::process::id()).unwrap();
        let gone = Identity { pid: u32::MAX, created: "0".into() };
        assert!(unquiet_writers(&dir, Life::Gone).is_empty(), "no journal, no watcher, no broker");
        let mut state = Snapshot { generation: "d".repeat(32), engine: gone.clone(), host: Some(gone.clone()),
            desktop: Some(alive.clone()), helper: Some(alive.clone()), sessions: vec![], transition_until: 0,
            transition_desktop: None, installing: false, completion_requested: false };
        write(&dir, &state).unwrap();
        assert_eq!(unquiet_writers(&dir, Life::Gone), vec![("helper", Life::Alive)], "the desktop itself is not waited for");
        state.helper = Some(gone.clone());
        write(&dir, &state).unwrap();
        assert!(unquiet_writers(&dir, Life::Gone).is_empty());
        assert_eq!(unquiet_writers(&dir, Life::Alive), vec![("broker", Life::Alive)]);
        std::fs::write(dir.join("core-recovery-watcher.json"), serde_json::to_vec(&(alive.clone(), alive.clone())).unwrap()).unwrap();
        assert_eq!(unquiet_writers(&dir, Life::Gone), vec![("watcher", Life::Alive)]);
        std::fs::write(dir.join("core-recovery-watcher.json"), serde_json::to_vec(&(alive, gone)).unwrap()).unwrap();
        assert!(unquiet_writers(&dir, Life::Gone).is_empty());
        std::fs::write(dir.join("core-recovery-watcher.json"), b"not json").unwrap();
        assert_eq!(unquiet_writers(&dir, Life::Gone), vec![("watcher", Life::Unknown)], "unreadable is never quiet");
        std::fs::remove_dir_all(dir).unwrap();
    }
    /// R6-R1 (@idle-limit-sol review of 32249b2): a lifecycle journal that is
    /// there but unreadable, or a watcher record another process holds open
    /// without sharing, is never taken for an absent writer.
    #[cfg(windows)]
    #[test]
    fn an_unreadable_writer_record_is_never_quiet() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = std::env::temp_dir().join(format!("orgtree-core-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(FILE), b"not json").unwrap();
        assert_eq!(unquiet_writers(&dir, Life::Gone), vec![("snapshot", Life::Unknown)], "invalid journal");
        std::fs::remove_file(dir.join(FILE)).unwrap();
        let alive = core_process::identity(std::process::id()).unwrap();
        let record = dir.join("core-recovery-watcher.json");
        std::fs::write(&record, serde_json::to_vec(&(alive.clone(), alive)).unwrap()).unwrap();
        let held = std::fs::OpenOptions::new().read(true).share_mode(0).open(&record).unwrap();
        assert_eq!(unquiet_writers(&dir, Life::Gone), vec![("watcher", Life::Unknown)], "record held without sharing");
        drop(held);
        assert_eq!(unquiet_writers(&dir, Life::Gone), vec![("watcher", Life::Alive)]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn old_observer_cannot_stop_new_generation() {
        let dir = std::env::temp_dir().join(format!("orgtree-core-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut a = Snapshot { generation: "a".repeat(32), engine: Identity { pid: 99, created: "1".into() },
            host: None, desktop: None, helper: None, sessions: vec![Session { id: 1, logon: "2".into() }],
            transition_until: 0, transition_desktop: None, installing: false, completion_requested: false };
        write(&dir, &a).unwrap();
        stop(&dir, &a, "first").unwrap();
        assert!(blocked(&dir, &a.sessions));
        assert!(!blocked(&dir, &[Session { id: 1, logon: "3".into() }]));
        let old = a.clone(); a.generation = "b".repeat(32);
        write(&dir, &a).unwrap(); stop(&dir, &old, "late").unwrap();
        assert!(!stopped(&dir, &a));
        assert!(!blocked(&dir, &a.sessions));
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn manual_quit_before_snapshot_blocks_start_and_survives_generation_race() {
        let dir = std::env::temp_dir().join(format!("orgtree-core-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let sessions = vec![Session { id: 1, logon: "test-logon".into() }];
        manual_quit_sessions(&dir, &sessions).unwrap();
        assert!(blocked(&dir, &sessions));
        assert!(!blocked(&dir, &[Session { id: 1, logon: "later-logon".into() }]));
        let state = Snapshot { generation: "b".repeat(32), engine: Identity { pid: u32::MAX, created: "0".into() },
            desktop: None, host: None, helper: None, sessions: sessions.clone(), transition_until: 0,
            transition_desktop: None, installing: false, completion_requested: false };
        write(&dir, &state).unwrap();
        assert!(stopped(&dir, &state));
        begin(&dir).unwrap();
        assert!(!blocked(&dir, &sessions));
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// A refused launch names every member not proven gone, in fixed words
    /// and numbers; the refusal itself is decided exactly as before.
    #[cfg(windows)]
    #[test]
    fn refused_begin_names_the_members_that_hold_it_back() {
        let dir = std::env::temp_dir().join(format!("orgtree-core-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        // this test process is alive under its own stamp; u32::MAX is no process
        let alive = core_process::identity(std::process::id()).unwrap();
        let gone = Identity { pid: u32::MAX, created: "0".into() };
        let state = Snapshot { generation: "c".repeat(32), engine: alive.clone(), host: Some(gone.clone()),
            desktop: Some(alive), helper: None, sessions: vec![Session { id: 1, logon: "2".into() }],
            transition_until: 0, transition_desktop: None, installing: false, completion_requested: false };
        write(&dir, &state).unwrap();
        stop(&dir, &state, "test").unwrap();
        let refusal = begin(&dir).unwrap_err();
        assert_eq!(refusal, Refusal::Members(vec![("engine", Life::Alive, None), ("desktop", Life::Alive, None)]));
        assert_eq!(refusal.json(), serde_json::json!({"refused": "members", "message": refusal.message(),
            "members": [{"role": "engine", "life": "alive"}, {"role": "desktop", "life": "alive"}]}));
        assert!(dir.join(FILE).is_file(), "a refused launch keeps the stopped generation");
        // an Unknown member carries the call and Windows error behind it
        let unknown = Refusal::Members(vec![("helper", Life::Unknown, Some(core_process::Failed { stage: "open", os: 5 }))]);
        assert_eq!(unknown.json()["members"], serde_json::json!([{"role": "helper", "life": "unknown", "stage": "open", "os": 5}]));
        // once every member is gone the same launch releases the generation
        let mut ended = state.clone();
        ended.engine = gone;
        ended.desktop = None;
        write(&dir, &ended).unwrap();
        begin(&dir).unwrap();
        assert!(!dir.join(FILE).exists());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
