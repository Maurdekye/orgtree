//! `orgtree-engine backup …`: backups without the desktop. What needs the
//! running engine asks it over its own HTTP interface, so there is one job at a
//! time whoever started it. Bringing everything back and going back after an
//! update work on a data folder that no engine uses.
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use anyhow::{anyhow, bail, Context, Result};
use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;

use super::{helper, key, restore};
use crate::config::Config;
use crate::launch::RootLock;

const HELP: &str = "\
orgtree-engine backup <command>        (ORGTREE_DATA names the data folder)

With the standalone engine running:
  place <folder> [--replace-key]
                              where backups go; prints the recovery key once
  key                         print the recovery key again, and those of earlier folders
  now [--without <org>]...    make a backup and wait for it
  status                      how the last ones went, and what runs now
  list                        the backups in the folder
  set [--at HH:MM] [--nightly on|off] [--daily N] [--weekly N] [--without <org>]... [--all-orgs]
  check <backup>              read a backup back and start its database as a test
  files <backup> <path>... --to <empty folder>
  database <backup>           bring back the database alone, at the next start

With the engine stopped:
  restore --from <folder> [<backup>]
                              bring everything back into ORGTREE_DATA, which must be empty;
                              without <backup>, the newest one
  go-back [--yes]             undo the last update: the database as it was before it;
                              --yes also when the mail hub then stays off
  go-back --prepare           only ready it and tell what it would mean, as JSON
  go-back --ready             what --prepare or the settings readied, without asking

A folder that already holds backups needs their recovery key, and so does restore:
in ORGTREE_BACKUP_KEY, or typed in when asked.
";

#[logged]
pub fn run(args: &[String]) -> ExitCode {
    let Ok(rt) = tokio::runtime::Builder::new_multi_thread().enable_all().build() else { return ExitCode::from(1) };
    match rt.block_on(command(args)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("orgtree-engine backup: {e:#}");
            ExitCode::from(1)
        }
    }
}

/// Words, and options with their values.
#[derive(Debug, Default, PartialEq)]
struct Said {
    words: Vec<String>,
    options: Vec<(String, String)>,
}

fn read(args: &[String], with_value: &[&str], alone: &[&str]) -> Result<Said> {
    let (mut said, mut it) = (Said::default(), args.iter());
    while let Some(a) = it.next() {
        match a.strip_prefix("--") {
            Some(o) if with_value.contains(&o) => said.options.push((o.into(), it.next().ok_or_else(|| anyhow!("--{o} needs a value"))?.clone())),
            Some(o) if alone.contains(&o) => said.options.push((o.into(), String::new())),
            Some(_) => bail!("unknown option {a}"),
            None => said.words.push(a.clone()),
        }
    }
    Ok(said)
}

impl Said {
    fn all(&self, name: &str) -> Vec<&str> {
        self.options.iter().filter(|(n, _)| n == name).map(|(_, v)| v.as_str()).collect()
    }
    fn one(&self, name: &str) -> Option<&str> {
        self.all(name).last().copied()
    }
    fn word(&self, n: usize, what: &str) -> Result<&str> {
        self.words.get(n).map(String::as_str).ok_or_else(|| anyhow!("say {what}"))
    }
}

#[logged]
async fn command(args: &[String]) -> Result<()> {
    let (name, rest) = args.split_first().map_or(("help", args), |(n, r)| (n.as_str(), r));
    match name {
        "place" => {
            let said = read(rest, &[], &["replace-key"])?;
            let folder = PathBuf::from(said.word(0, "which folder")?);
            let replace = said.one("replace-key").is_some();
            let made = Api::new()?.put("/place", json!({"folder": folder, "key": std::env::var("ORGTREE_BACKUP_KEY").ok(), "replace_key": replace})).await
                .map_err(|e| if e.to_string().contains("another recovery key") { anyhow!("{e:#}. Say --replace-key to use this folder") } else { e })?;
            println!("Backups go to {}.", folder.display());
            if let Some(k) = made["recovery_key"].as_str() {
                println!("Recovery key: {k}\nKeep it somewhere else than on this computer. Nobody can open the backups without it.");
            }
        }
        "key" => {
            let k = Api::new()?.get("/key").await?;
            println!("{}", k["recovery_key"].as_str().unwrap_or_default());
            for e in k["earlier"].as_array().into_iter().flatten() {
                println!("{}  (an earlier folder's)", e.as_str().unwrap_or_default());
            }
        }
        "status" => status(&Api::new()?.get("").await?),
        "list" => {
            for b in Api::new()?.get("/list").await?["backups"].as_array().into_iter().flatten() {
                println!("{}", line(b));
            }
        }
        "now" => now(&read(rest, &["without"], &[])?).await?,
        "set" => {
            let said = read(rest, &["at", "nightly", "daily", "weekly", "without"], &["all-orgs"])?;
            let api = Api::new()?;
            let mut p = json!({});
            if let Some(t) = said.one("at") {
                p["at"] = json!(t);
            }
            if let Some(v) = said.one("nightly") {
                p["nightly"] = json!(match v {
                    "on" => true,
                    "off" => false,
                    _ => bail!("--nightly is on or off"),
                });
            }
            for (o, k) in [("daily", "keep_daily"), ("weekly", "keep_weekly")] {
                if let Some(n) = said.one(o) {
                    p[k] = json!(n.parse::<u64>().with_context(|| format!("--{o} needs a number"))?);
                }
            }
            if said.one("all-orgs").is_some() || said.one("without").is_some() {
                p["left_out"] = json!(uuids(&api.get("").await?, &said.all("without"))?);
            }
            status(&api.put("", p).await?);
        }
        "check" => {
            let run = read(rest, &[], &[])?.word(0, "which backup (see list)")?.to_string();
            act(&run, json!({"do": "check"})).await?;
            println!("The backup is sound, and its database starts.");
        }
        "files" => {
            let said = read(rest, &["to"], &[])?;
            let to = said.one("to").ok_or_else(|| anyhow!("say where with --to <empty folder>"))?;
            let done = act(said.word(0, "which backup (see list)")?, json!({"do": "files", "paths": said.words.get(1..).unwrap_or_default(), "to": to})).await?;
            println!("{} files copied to {to}.", done["files"]);
            problems(&done);
        }
        "database" => {
            let run = read(rest, &[], &[])?.word(0, "which backup (see list)")?.to_string();
            act(&run, json!({"do": "restore-database"})).await?;
            println!("Ready. The database from the backup is used from the next start on; every organization starts stopped.");
        }
        "restore" => everything(&read(rest, &["from"], &[])?).await?,
        "go-back" => {
            let cfg = Config::from_env(false)?;
            let _lock = nobody_uses(&cfg)?;
            let said = read(rest, &[], &["yes", "prepare", "ready"])?;
            let was = if said.one("ready").is_some() { restore::go_back(&cfg)? } else { restore::prepare_to_go_back(&cfg).await? };
            if said.one("prepare").is_some() {
                println!("{}", json!({"version": was["version"], "at": was["at"], "hub_off": was["hub_off"]}));
                return Ok(());
            }
            if let Some(why) = was["hub_off"].as_str() {
                let note = format!("The mail hub on this computer stays off in that version, so that no app loses messages: {why}.\nIts mail is safe, and it starts again when a newer version is installed.");
                if said.one("yes").is_none() && said.one("ready").is_none() {
                    bail!("nothing was changed yet.\n{note}\nSay go-back --yes to go back all the same");
                }
                println!("{note}");
            }
            if said.one("ready").is_none() {
                restore::go_back(&cfg)?;
            }
            println!(
                "The database is as it was on {}. Start Orgtree {} now: a newer version would update it again.\nEvery organization starts stopped. The database that was in use is kept in {}.",
                was["at"].as_str().unwrap_or("the day of the update"),
                was["version"].as_str().unwrap_or("(the version before the update)"),
                cfg.path("pg/replaced").display()
            );
        }
        "help" | "--help" | "-h" => print!("{HELP}"),
        other => bail!("unknown command {other:?}\n\n{HELP}"),
    }
    Ok(())
}

#[logged]
fn nobody_uses(cfg: &Config) -> Result<RootLock> {
    RootLock::acquire(&cfg.data_root)?.ok_or_else(|| anyhow!("an engine is using {}: stop it first", cfg.data_root.display()))
}

#[logged]
async fn now(said: &Said) -> Result<()> {
    let api = Api::new()?;
    let before = api.get("").await?;
    let out = if said.options.is_empty() { before["left_out"].clone() } else { json!(uuids(&before, &said.all("without"))?) };
    let r = api.post("/run", json!({ "left_out": out })).await?;
    let run = r["started"].as_str().or(r["already_running"]["run"].as_str()).unwrap_or_default().to_string();
    if !r["already_running"].is_null() {
        eprintln!("A {} is running already.", r["already_running"]["kind"].as_str().unwrap_or("backup"));
        if r["already_running"]["kind"] != "backup" {
            bail!("try again when it has finished");
        }
    }
    let after = loop {
        tokio::time::sleep(Duration::from_secs(2)).await;
        let s = api.get("").await?;
        if s["running"]["run"] != json!(run) {
            break s;
        }
        told(&s["running"]["now"]);
    };
    eprintln!();
    if after["last_good"]["run"] != json!(run) {
        bail!("no backup was made: {}", after["error"].as_str().unwrap_or("it was stopped"));
    }
    println!("{run}: {} saved, {} of it new.", size(&after["last_good"]["bytes"]), size(&after["last_good"]["stored"]));
    if let Some(why) = after["last_good"]["nothing_deleted"].as_str() {
        println!("Old backups were not deleted: {why}.");
    }
    if after["last_good"]["problem_count"].as_u64().unwrap_or(0) > 0 {
        println!("{} files could not be read; the backup names them.", after["last_good"]["problem_count"]);
    }
    Ok(())
}

/// A request that answers at its end, with what the engine tells meanwhile.
#[logged]
async fn act(run: &str, what: Value) -> Result<Value> {
    let api = Api::new()?;
    let path = format!("/list/{run}");
    let work = api.post(&path, what);
    tokio::pin!(work);
    loop {
        tokio::select! {
            r = &mut work => {
                eprintln!();
                return r;
            }
            () = tokio::time::sleep(Duration::from_secs(2)) => {
                if let Ok(s) = api.get("").await {
                    told(&s["running"]["now"]);
                }
            }
        }
    }
}

/// Into an empty ORGTREE_DATA, also on another computer: only the folder and the key are needed.
#[logged]
async fn everything(said: &Said) -> Result<()> {
    let from = PathBuf::from(said.one("from").ok_or_else(|| anyhow!("say where the backups are with --from <folder>"))?);
    let cfg = Config::from_env(false)?;
    let k = typed_key()?;
    let stop = CancellationToken::new();
    let mut h = helper::Helper::open(&helper::program(&cfg.exe_dir), &from, &k, false, false, stop).await?;
    let all = h.call(json!({"cmd": "list"}), &mut |_| {}).await?;
    let mut have = all["backups"].as_array().into_iter().flatten();
    let b = match said.words.first() {
        Some(run) => have.find(|b| b["run"] == json!(run)).ok_or_else(|| anyhow!("there is no backup {run} in {}", from.display()))?,
        None => have.next().ok_or_else(|| anyhow!("there is no backup in {}", from.display()))?,
    };
    println!("{}", line(b));
    restore::prepare(&cfg.data_root, &b["info"])?;
    let _lock = nobody_uses(&cfg)?;
    let done = restore::everything(&mut h, &cfg, &b["info"], &cfg.data_root, &mut |v| told(v)).await?;
    key::store(&cfg.path("secrets"), &k)?;
    eprintln!();
    println!("{} files are back in {}, and the database was started and checked.\nEvery organization starts stopped.", done["files"], cfg.data_root.display());
    problems(&done);
    Ok(())
}

#[nolog]
fn typed_key() -> Result<String> {
    let said = match std::env::var("ORGTREE_BACKUP_KEY") {
        Ok(k) => k,
        Err(_) => {
            eprint!("Recovery key: ");
            let mut l = String::new();
            std::io::stdin().read_line(&mut l)?;
            l
        }
    };
    key::read(&said).ok_or_else(|| anyhow!("that is not a recovery key: it has 8 groups of 5 letters and digits"))
}

/// Organizations by the short name the user knows.
fn uuids(status: &Value, slugs: &[&str]) -> Result<BTreeSet<String>> {
    let orgs = status["orgs"].as_array().cloned().unwrap_or_default();
    slugs.iter().map(|s| {
        let o = orgs.iter().find(|o| o["slug"] == json!(s)).ok_or_else(|| anyhow!("there is no organization {s}"))?;
        Ok(o["uuid"].as_str().unwrap_or_default().to_string())
    }).collect()
}

fn size(v: &Value) -> String {
    let n = v.as_u64().unwrap_or(0) as f64;
    match n {
        n if n >= 1e9 => format!("{:.1} GB", n / 1e9),
        n if n >= 1e6 => format!("{:.0} MB", n / 1e6),
        n => format!("{:.0} KB", n / 1e3),
    }
}

/// one line that is written over
fn told(v: &Value) {
    if let Some(p) = v["part"].as_str().or(v["now"].as_str()) {
        let much = v["files"].as_u64().filter(|n| *n > 0).map(|n| format!(" · {n} files · {}", size(&v["bytes"]))).unwrap_or_default();
        eprint!("\r{:<78}", format!("{}{much}", p.chars().take(40).collect::<String>()));
    }
}

fn line(b: &Value) -> String {
    let i = &b["info"];
    let files = match i["problem_count"].as_u64().unwrap_or(0) {
        0 => "complete".to_string(),
        n => format!("complete except for {n} files"),
    };
    format!("{}  {}  {}  {files}  Orgtree {}", b["run"].as_str().unwrap_or_default(), i["started"].as_str().unwrap_or_default(), size(&i["bytes"]), i["version"].as_str().unwrap_or("?"))
}

fn status(s: &Value) {
    match s["place"]["path"].as_str() {
        None => println!("Backups aren't set up yet: orgtree-engine backup place <folder>"),
        Some(p) => println!("Backups go to {p}{}", if s["place"]["reachable"] == true { "" } else { ", which can't be reached now" }),
    }
    println!("Every night: {}", s["nightly"].as_str().unwrap_or("no"));
    println!("Kept: {} daily, {} weekly", s["keep_daily"], s["keep_weekly"]);
    let out: Vec<&str> = s["orgs"].as_array().into_iter().flatten().filter(|o| s["left_out"].as_array().is_some_and(|l| l.contains(&o["uuid"]))).filter_map(|o| o["slug"].as_str()).collect();
    if !out.is_empty() {
        println!("Without the files of: {}", out.join(", "));
    }
    println!("Last good one: {}", s["last_good"]["at"].as_str().unwrap_or("none yet"));
    if let Some(e) = s["error"].as_str() {
        println!("Last error: {e}");
    }
    if let Some(k) = s["running"]["kind"].as_str() {
        println!("Running now: {k}");
    }
}

fn problems(done: &Value) {
    for p in done["problems"].as_array().into_iter().flatten() {
        println!("not back: {} ({})", p["path"].as_str().unwrap_or_default(), p["why"].as_str().unwrap_or_default());
    }
}

struct Api {
    http: reqwest::Client,
    base: String,
    token: String,
}

impl Api {
    /// The standalone engine of ORGTREE_DATA, with the operator's token.
    #[nolog]
    fn new() -> Result<Self> {
        let data = PathBuf::from(std::env::var("ORGTREE_DATA").context("ORGTREE_DATA is not set")?);
        let token = std::env::var("ORGTREE_STANDALONE_TOKEN").ok().filter(|t| !t.is_empty())
            .or_else(|| std::fs::read_to_string(data.join(crate::config::STANDALONE_TOKEN_FILE)).ok())
            .ok_or_else(|| anyhow!("no standalone engine has used {} yet. In the desktop app, backups are in App settings > Backups", data.display()))?;
        let port = std::env::var("ORGTREE_PORT").ok().or_else(|| std::fs::read_to_string(data.join(".port")).ok()).ok_or_else(|| anyhow!("the engine is not running"))?;
        // a request to this computer never goes through a proxy
        let http = reqwest::Client::builder().no_proxy().build()?;
        Ok(Self { http, base: format!("http://127.0.0.1:{}/api/desktop/backups", port.trim()), token: token.trim().into() })
    }

    #[nolog]
    async fn send(&self, r: reqwest::RequestBuilder) -> Result<Value> {
        let a = r.bearer_auth(&self.token).send().await.map_err(|e| if e.is_connect() { anyhow!("the engine is not running") } else { e.into() })?;
        let good = a.status().is_success();
        let v: Value = a.json().await.context("the engine answered something unreadable")?;
        if !good {
            bail!("{}", v["error"].as_str().or(v["detail"].as_str()).unwrap_or("the engine refused"));
        }
        Ok(v)
    }

    #[nolog]
    async fn get(&self, path: &str) -> Result<Value> {
        self.send(self.http.get(format!("{}{path}", self.base))).await
    }

    #[nolog]
    async fn put(&self, path: &str, v: Value) -> Result<Value> {
        self.send(self.http.put(format!("{}{path}", self.base)).json(&v)).await
    }

    #[nolog]
    async fn post(&self, path: &str, v: Value) -> Result<Value> {
        self.send(self.http.post(format!("{}{path}", self.base)).json(&v)).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_and_words_in_any_order() {
        let a = |s: &str| s.split(' ').map(str::to_string).collect::<Vec<_>>();
        let r = read(&a("r1 scratch/one --to /out profiles"), &["to"], &[]).unwrap();
        assert_eq!((r.words.join(" "), r.one("to")), ("r1 scratch/one profiles".into(), Some("/out")));
        assert!(read(&a("--to"), &["to"], &[]).unwrap_err().to_string().contains("needs a value"));
        assert!(read(&a("--key x"), &["to"], &[]).is_err());
        let orgs = json!({"orgs": [{"uuid": "u1", "slug": "one"}, {"uuid": "u2", "slug": "two"}]});
        assert_eq!(uuids(&orgs, &["two"]).unwrap().into_iter().collect::<Vec<_>>(), ["u2"]);
        assert!(uuids(&orgs, &["three"]).unwrap_err().to_string().contains("no organization three"));
    }
}
