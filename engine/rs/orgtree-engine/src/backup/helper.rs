//! The engine's side of `orgtree-backup`: one JSON command per line, one
//! command at a time (engine/rs/orgtree-backup/src/main.rs has the other side).
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use anyhow::{anyhow, bail, Context, Result};
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio_util::sync::CancellationToken;

/// A stopped helper saves what it has first; it is ended when that takes longer.
const STOP_WAIT: Duration = Duration::from_secs(60);

pub struct Helper {
    child: Child,
    to: ChildStdin,
    from: Lines<BufReader<ChildStdout>>,
    stop: CancellationToken,
}

/// Beside the engine; tests name another one.
#[logged]
pub fn program(exe_dir: &Path) -> PathBuf {
    std::env::var_os("ORGTREE_BACKUP_HELPER").map_or_else(|| exe_dir.join(crate::util::exe_name("orgtree-backup")), PathBuf::from)
}

impl Helper {
    /// The key goes through the pipe only: never a command line, never the log.
    #[nolog]
    pub async fn open(program: &Path, repo: &Path, key: &str, create: bool, quiet: bool, stop: CancellationToken) -> Result<Self> {
        let mut cmd = Command::new(program);
        cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).kill_on_drop(true);
        crate::winproc::no_window(&mut cmd);
        let mut child = cmd.spawn().with_context(|| format!("could not start {}", program.display()))?;
        let to = child.stdin.take().ok_or_else(|| anyhow!("no way to talk to the backup program"))?;
        let from = BufReader::new(child.stdout.take().ok_or_else(|| anyhow!("no way to hear the backup program"))?).lines();
        let mut h = Self { child, to, from, stop };
        h.call(json!({"cmd": "open", "repo": repo, "key": key, "create": create, "quiet": quiet}), &mut |_| {}).await?;
        Ok(h)
    }

    /// One command's result. `progress` gets the lines before it.
    #[nolog]
    pub async fn call(&mut self, cmd: Value, progress: &mut (dyn FnMut(&Value) + Send)) -> Result<Value> {
        if self.stop.is_cancelled() {
            bail!("stopped");
        }
        self.say(&cmd).await?;
        let mut stopping = false;
        loop {
            let line = tokio::select! {
                line = self.from.next_line() => line?,
                () = self.stop.cancelled(), if !stopping => {
                    stopping = true;
                    self.say(&json!({"cmd": "cancel"})).await?;
                    continue;
                }
                () = tokio::time::sleep(STOP_WAIT), if stopping => {
                    let _ = self.child.start_kill();
                    bail!("stopped");
                }
            };
            let Some(line) = line else {
                let end = self.child.wait().await.map_or_else(|e| e.to_string(), |s| s.to_string());
                bail!("the backup program ended unexpectedly ({end})");
            };
            let v: Value = serde_json::from_str(&line).context("the backup program answered something unreadable")?;
            match v["ev"].as_str() {
                Some("done") => return Ok(v["result"].clone()),
                Some("failed") => bail!("{}", v["error"].as_str().unwrap_or("the backup program failed")),
                _ => progress(&v),
            }
        }
    }

    #[nolog]
    async fn say(&mut self, v: &Value) -> Result<()> {
        self.to.write_all(format!("{v}\n").as_bytes()).await.context("the backup program is gone")?;
        Ok(self.to.flush().await?)
    }
}
