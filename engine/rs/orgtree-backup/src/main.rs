//! Orgtree's backup helper. The engine starts it, sends one JSON command per
//! line and gets JSON lines back; every command ends with `done` or `failed`.
//! The end of its input means the engine is gone: it saves what it has and
//! ends. The repository is restic's format, so restic itself can open it.
//!
//! What and why: docs/rust-engine/backups.md.
mod back;
mod quiet;
mod repo;
mod source;
mod store;

use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{mpsc, Arc};

use anyhow::{bail, Context, Result};
use serde::Deserialize;
use serde_json::{json, Value};

use source::{Watch, What};

#[derive(Deserialize)]
#[serde(tag = "cmd", rename_all = "kebab-case")]
enum Cmd {
    /// open the repository, or make it when `create` is set
    Open {
        repo: PathBuf,
        /// the recovery key; only ever sent here, never on a command line
        key: String,
        #[serde(default)]
        create: bool,
        /// low priority, and slower while the computer is busy
        #[serde(default)]
        quiet: bool,
    },
    /// save one part
    Part {
        name: String,
        run: String,
        #[serde(flatten)]
        what: What,
        /// save a progress point this often
        #[serde(default = "ten_minutes")]
        point_s: u64,
    },
    /// the parts of `run` are one backup from here on
    Finish { run: String, info: Value },
    List,
    /// read `n` of every `of` stored pieces (`of` 0: only the structure)
    Check { n: u32, of: u32 },
    /// read the pieces again that a check found damaged
    Damaged,
    /// read back what was written since the last time
    VerifyNew,
    /// everything that starts with `only` (all when empty) into `to`, each
    /// name's `strip` prefix removed
    Restore {
        parts: Vec<String>,
        to: PathBuf,
        #[serde(default)]
        strip: String,
        #[serde(default)]
        only: Vec<String>,
        #[serde(default)]
        exclude: Vec<String>,
    },
    /// what is in a folder of a backup
    Ls { parts: Vec<String>, path: String },
    /// delete these runs, and what only they used; with `tries` also all that never became a backup
    Forget {
        runs: Vec<String>,
        #[serde(default)]
        tries: bool,
    },
}

fn ten_minutes() -> u64 {
    600
}

fn say(v: &Value) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{v}");
    let _ = out.flush();
}

fn main() {
    let watch = Arc::new(Watch::default());
    let (tx, rx) = mpsc::channel::<String>();
    {
        let watch = watch.clone();
        std::thread::spawn(move || {
            for line in std::io::stdin().lock().lines() {
                let Ok(line) = line else { break };
                // the only command that does not wait for the one before it
                if line.contains("\"cancel\"") && serde_json::from_str::<Value>(&line).is_ok_and(|v| v["cmd"] == "cancel") {
                    watch.cancel.store(true, Relaxed);
                } else if tx.send(line).is_err() {
                    break;
                }
            }
            watch.cancel.store(true, Relaxed);
        });
    }
    let mut repo = None;
    for line in rx {
        if line.trim().is_empty() {
            continue;
        }
        let id = serde_json::from_str::<Value>(&line).map(|v| v["id"].clone()).unwrap_or(Value::Null);
        let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(&line, &mut repo, &watch)));
        let end = match done {
            Ok(Ok(v)) => json!({"ev": "done", "id": id, "result": v}),
            Ok(Err(e)) => json!({"ev": "failed", "id": id, "error": format!("{e:#}"), "cancelled": watch.cancelled()}),
            // the library panics in places; one bad command must not take the rest along
            Err(p) => {
                let said = p.downcast_ref::<String>().cloned().or_else(|| p.downcast_ref::<&str>().map(|s| (*s).to_string()));
                json!({"ev": "failed", "id": id, "error": format!("internal error: {}", said.unwrap_or_default())})
            }
        };
        say(&end);
    }
}

fn run(line: &str, repo: &mut Option<repo::Repo>, watch: &Arc<Watch>) -> Result<Value> {
    let cmd: Cmd = serde_json::from_str(line).context("not a command")?;
    if let Cmd::Open { repo: dir, key, create, quiet } = cmd {
        if quiet {
            quiet::begin();
        }
        let r = repo::Repo::open(&dir, &key, create)?;
        let made = r.made;
        *repo = Some(r);
        return Ok(json!({ "made": made }));
    }
    let Some(r) = repo.as_mut() else { bail!("no repository is open") };
    match cmd {
        Cmd::Open { .. } => unreachable!(),
        Cmd::Part { name, run, what, point_s } => {
            let _ticks = Ticks::start(watch.clone());
            r.part(&name, &run, what, point_s, watch)
        }
        Cmd::Finish { run, info } => r.finish(&run, &info),
        Cmd::List => r.list(),
        Cmd::Check { n, of } => {
            let _ticks = Ticks::start(watch.clone());
            r.check(n, of, watch)
        }
        Cmd::Damaged => r.damaged(watch),
        Cmd::VerifyNew => {
            let _ticks = Ticks::start(watch.clone());
            r.verify_new(watch)
        }
        Cmd::Restore { parts, to, strip, only, exclude } => {
            let _ticks = Ticks::start(watch.clone());
            back::restore(r, &parts, &back::Wanted { to, strip, only, exclude }, watch)
        }
        Cmd::Ls { parts, path } => back::ls(r, &parts, &path),
        Cmd::Forget { runs, tries } => r.forget(&runs, tries, watch),
    }
}

/// `progress` lines once a second while a long command runs
struct Ticks(Option<mpsc::Sender<()>>, Option<std::thread::JoinHandle<()>>);

impl Ticks {
    fn start(watch: Arc<Watch>) -> Self {
        let (tx, rx) = mpsc::channel::<()>();
        let t = std::thread::spawn(move || {
            while rx.recv_timeout(std::time::Duration::from_secs(1)) == Err(mpsc::RecvTimeoutError::Timeout) {
                let now = watch.now.lock().unwrap().clone();
                say(&json!({"ev": "progress", "files": watch.files.load(Relaxed), "bytes": watch.bytes.load(Relaxed), "now": now}));
            }
        });
        Self(Some(tx), Some(t))
    }
}

impl Drop for Ticks {
    fn drop(&mut self) {
        self.0.take();
        if let Some(t) = self.1.take() {
            let _ = t.join();
        }
    }
}
