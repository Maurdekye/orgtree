//! Backups as the user and the agents see them: the settings, one job at a
//! time, the nightly run and what is said about the last ones.
//!
//! The user's requests (`http/backups.rs`) reach everything here. Agents reach
//! `start` and `brief` alone (`tools/backup.rs`).
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use anyhow::{anyhow, bail, Context, Result};
use chrono::{DateTime, Datelike, Local, NaiveTime, TimeZone, Utc};
use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;

use super::{disks, helper::Helper, key, restore, Plan};
use crate::domain::docs::free_bytes;
use crate::engine::Engine;

/// `ot.kv`: how the last runs went
const STATE: &str = "backup_state";
/// `ot.kv`: folder sizes as last measured
const SIZES: &str = "backup_sizes";
/// `ot.kv`: which backups in a shared folder are this installation's
const SERIES: &str = "backup_series";
const TRY_AGAIN: chrono::Duration = chrono::Duration::hours(1);
const OLD: chrono::Duration = chrono::Duration::days(3);
const TEST_EVERY: chrono::Duration = chrono::Duration::days(30);
/// how the folder of a test begins, inside the backup folder; the rest is random
const TEST_FOLDER: &str = "orgtree-test-";
/// always kept, also when the disk is full
const ALWAYS: usize = 2;
/// free space that even a small backup needs
const LEAST: u64 = 1 << 30;

#[derive(Default)]
pub struct Backups {
    /// how to reach the cluster itself (`pg_backup_start` belongs to no one database)
    pub cluster: OnceLock<tokio_postgres::Config>,
    job: Mutex<Option<Job>>,
    list: Mutex<Option<Value>>,
}

struct Job {
    kind: &'static str,
    run: String,
    by: String,
    started: DateTime<Utc>,
    now: Value,
    stop: CancellationToken,
}

impl Job {
    fn told(&self) -> Value {
        json!({"kind": self.kind, "run": self.run, "by": self.by, "started": crate::util::iso(self.started), "now": self.now})
    }
}

/// Frees the place when the job ends, however it ends.
struct Place(Arc<Engine>);

impl Drop for Place {
    fn drop(&mut self) {
        *self.0.backups.job.lock().unwrap() = None;
    }
}

pub struct Settings {
    pub folder: Option<PathBuf>,
    pub nightly: bool,
    pub at: NaiveTime,
    pub daily: usize,
    pub weekly: usize,
    /// organizations left out, by their uuid: a renamed one stays left out
    pub left_out: BTreeSet<String>,
    pub last_choice: BTreeSet<String>,
}

#[logged]
pub fn settings(engine: &Engine) -> Settings {
    let all = engine.settings.get();
    let s = &all["backups"];
    let set = |v: &Value| v.as_array().into_iter().flatten().filter_map(|x| x.as_str().map(str::to_string)).collect();
    let count = |v: &Value, or: u64| usize::try_from(v.as_u64().unwrap_or(or)).unwrap_or(usize::MAX);
    Settings {
        folder: s["folder"].as_str().filter(|f| !f.is_empty()).map(PathBuf::from),
        nightly: s["nightly"].as_bool().unwrap_or(true),
        at: s["at"].as_str().and_then(|t| NaiveTime::parse_from_str(t, "%H:%M").ok()).unwrap_or_else(|| NaiveTime::from_hms_opt(4, 0, 0).expect("a time")),
        daily: count(&s["keep_daily"], 7),
        weekly: count(&s["keep_weekly"], 4),
        left_out: set(&s["left_out"]),
        last_choice: set(&s["last_choice"]),
    }
}

#[logged]
async fn kv(engine: &Engine, name: &str) -> Result<Value> {
    Ok(engine.conn().await?.query_opt("SELECT value FROM ot.kv WHERE key = $1", &[&name]).await?.map_or(Value::Null, |r| r.get(0)))
}

#[logged]
async fn put(engine: &Engine, name: &str, v: &Value) -> Result<()> {
    engine.conn().await?.execute("INSERT INTO ot.kv (key, value) VALUES ($1, $2) ON CONFLICT (key) DO UPDATE SET value = excluded.value, updated_at = now()", &[&name, v]).await?;
    Ok(())
}

/// `ot.kv`'s state with `change` made to it
#[logged]
async fn change(engine: &Engine, change: impl FnOnce(&mut Value) + Send) -> Result<()> {
    let mut s = kv(engine, STATE).await?;
    if !s.is_object() {
        s = json!({});
    }
    change(&mut s);
    put(engine, STATE, &s).await
}

fn time(v: &Value) -> Option<DateTime<Utc>> {
    v.as_str().and_then(crate::util::parse_ts)
}

/// Takes the one place there is, or says what has it.
fn take(engine: &Arc<Engine>, kind: &'static str, by: &str) -> std::result::Result<(Place, String, CancellationToken), Value> {
    let mut job = engine.backups.job.lock().unwrap();
    if let Some(j) = job.as_ref() {
        return Err(j.told());
    }
    let (run, stop) = (format!("{}-{}", Utc::now().format("%Y%m%d-%H%M%S"), crate::util::random_hex(3)), engine.shutdown.child_token());
    *job = Some(Job { kind, run: run.clone(), by: by.into(), started: Utc::now(), now: Value::Null, stop: stop.clone() });
    Ok((Place(engine.clone()), run, stop))
}

fn note(engine: &Engine, v: &Value) {
    if let Some(j) = engine.backups.job.lock().unwrap().as_mut() {
        j.now = v.clone();
    }
}

/// Stops what runs. What a backup has saved so far helps the next one.
#[logged]
pub fn stop(engine: &Engine) -> bool {
    engine.backups.job.lock().unwrap().as_ref().map(|j| j.stop.cancel()).is_some()
}

#[logged]
async fn open(engine: &Engine, folder: &Path, stop: &CancellationToken, quiet: bool) -> Result<Helper> {
    let Some(key) = key::load(&engine.cfg.path("secrets")) else { bail!("the recovery key is missing: choose the backup folder again in App settings > Backups and enter it") };
    Helper::open(&super::helper::program(&engine.cfg.exe_dir), folder, &key, false, quiet, stop.clone()).await
}

/// How the refusal begins that the user can answer with `replace` (the settings look for it).
const ANOTHER_KEY: &str = "this folder's backups have another recovery key";

/// Choose the folder, for the first time or another one. A folder that already
/// holds backups needs their key. Answers the key when a new one was made.
/// Another key than the one in use takes its place only with `replace`; the
/// earlier one stays on this computer, because the earlier backups need it.
#[nolog]
pub async fn choose_folder(engine: &Arc<Engine>, folder: &Path, typed: Option<&str>, replace: bool) -> Result<Option<String>> {
    if !folder.is_absolute() {
        bail!("choose a folder with its full path");
    }
    let (new, data) = (crate::data_location::comparable_path(folder), crate::data_location::comparable_path(&engine.cfg.data_root));
    if Path::new(&new).starts_with(&data) || Path::new(&data).starts_with(&new) {
        bail!("choose a folder outside Orgtree's data folder: a backup inside it would be lost with it");
    }
    let secrets = engine.cfg.path("secrets");
    let typed = typed.map(|t| key::read(t).ok_or_else(|| anyhow!("that is not a recovery key: it has 8 groups of 5 letters and digits"))).transpose()?;
    let there = folder.join("config").is_file();
    let (use_key, made) = match (typed, key::load(&secrets)) {
        (Some(k), _) | (None, Some(k)) => (k, false),
        (None, None) if there => bail!("this folder already holds backups: enter their recovery key"),
        (None, None) => (key::new()?, true),
    };
    let h = Helper::open(&super::helper::program(&engine.cfg.exe_dir), folder, &use_key, !there, false, engine.shutdown.child_token()).await?;
    drop(h);
    let before = key::load(&secrets).filter(|k| *k != use_key);
    if before.is_some() && !replace {
        bail!("{ANOTHER_KEY}. The backups made until now need the present key, which Orgtree keeps");
    }
    std::fs::create_dir_all(&secrets)?;
    if let Some(k) = before {
        key::keep_earlier(&secrets, &k)?;
    }
    key::store(&secrets, &use_key)?;
    let mut c = engine.conn().await?;
    engine.settings.merge(&mut c, json!({"backups": {"folder": folder}})).await?;
    *engine.backups.list.lock().unwrap() = None;
    Ok(made.then_some(use_key))
}

/// Starts a backup and returns at once; the running job when there is one.
#[logged]
pub async fn start(engine: &Arc<Engine>, by: &str, left_out: BTreeSet<String>) -> Result<Value> {
    let Some(folder) = settings(engine).folder else { bail!("backups aren't set up yet: the user chooses a place for them in App settings > Backups") };
    let (place, run, stop) = match take(engine, "backup", by) {
        Ok(t) => t,
        Err(running) => return Ok(json!({"already_running": running})),
    };
    let (engine, by, answer) = (engine.clone(), by.to_string(), json!({"started": run}));
    tokio::spawn(async move {
        let made = crate::util::boxed(|| one(&engine, &folder, &run, &by, &left_out, &stop)).await;
        if let Err(e) = keep_result(&engine, made, stop.is_cancelled()).await {
            tracing::warn!(error = %format!("{e:#}"), "the backup's result could not be kept");
        }
        *engine.backups.list.lock().unwrap() = None;
        drop(place);
    });
    Ok(answer)
}

/// How a run ended, for the settings, the agents and the next night.
#[logged]
async fn keep_result(engine: &Engine, made: Result<Value>, stopped: bool) -> Result<()> {
    change(engine, |s| {
        s["last_try"] = json!(crate::util::now_iso());
        match made {
            Ok(info) => {
                tracing::info!(stored = %info["stored"], problems = %info["problem_count"], "backup made");
                s["last_good"] = json!({"at": info["ended"], "run": info["run"], "stored": info["stored"], "bytes": info["bytes"], "problem_count": info["problem_count"], "by": info["by"],
                    "partial": info["partial"], "nothing_deleted": info["nothing_deleted"]});
                if info["partial"] != true {
                    s["last_whole"] = info["ended"].clone();
                }
                s["failures"] = json!(0);
                s["error"] = Value::Null;
            }
            // stopped by the user or by the engine's own end: no failure
            Err(_) if stopped => {}
            Err(e) => {
                tracing::warn!(error = %format!("{e:#}"), "the backup failed");
                s["failures"] = json!(s["failures"].as_u64().unwrap_or(0) + 1);
                s["error"] = json!(format!("{e:#}"));
            }
        }
    })
    .await
}

/// This installation's own mark on its backups, made once.
#[logged]
async fn series(engine: &Engine) -> Result<String> {
    let id = json!(crate::util::random_hex(8));
    let r = engine.conn().await?.query_one("INSERT INTO ot.kv (key, value) VALUES ($1, $2) ON CONFLICT (key) DO UPDATE SET key = excluded.key RETURNING value", &[&SERIES, &id]).await?;
    Ok(r.get::<_, Value>(0).as_str().unwrap_or_default().to_string())
}

#[logged]
async fn one(engine: &Arc<Engine>, folder: &Path, run: &str, by: &str, left_out: &BTreeSet<String>, stop: &CancellationToken) -> Result<Value> {
    if !folder.join("config").is_file() {
        bail!("the backup folder {} can't be reached", folder.display());
    }
    let Some(db) = engine.backups.cluster.get().cloned() else { bail!("the database is not ready yet") };
    let mut h = open(engine, folder, stop, true).await?;
    clear_test(engine, folder).await;
    let mine = series(engine).await?;
    let first = kv(engine, SIZES).await?["orgs"].as_object().into_iter().flatten().filter_map(|(_, v)| v.as_u64()).sum::<u64>() / 2;
    let state = kv(engine, STATE).await?;
    let try_it = !state["tested"]["error"].is_null() || time(&state["tested"]["at"]).is_none_or(|t| Utc::now() - t > TEST_EVERY);
    let cluster = engine.cfg.path("pg/cluster/data");
    let test_takes = if try_it { tokio::task::spawn_blocking(move || disks::folder_size(&cluster, &[])).await? } else { 0 };
    before(&mut h, &mine, &bad(&state), (first, test_takes), &|| Some((free_bytes(folder)?, disks::total(folder)?))).await?;
    let wanted: Vec<String> = left_out.iter().cloned().collect();
    let rows = engine.conn().await?.query("SELECT id, slug FROM ot.orgs WHERE uuid::text = ANY($1)", &[&wanted]).await?;
    let ids: Vec<i64> = rows.iter().map(|r| r.get(0)).collect();
    let s = settings(engine);
    let plan = Plan {
        data_root: engine.cfg.data_root.clone(),
        cluster_data: engine.cfg.path("pg/cluster/data"),
        db,
        run: run.into(),
        series: mine.clone(),
        by: by.into(),
        left_out: rows.iter().map(|r| r.get(1)).collect(),
        left_out_files: super::left_out::files(engine, &ids).await?,
        partial: left_out.iter().any(|o| !s.left_out.contains(o)),
    };
    let mut info = super::make(&plan, &mut h, stop, &mut |v| note(engine, v)).await?;
    // it counts as a backup only once all of this went well
    note(engine, &json!({"part": "check"}));
    sound(&mut h, Local::now().ordinal() % 30, 30, &mut |_| {}).await?;
    if try_it {
        note(engine, &json!({"part": "test"}));
        test(engine, folder, &mut h, &info).await?;
    }
    super::finish(&mut h, &info).await?;
    let list = h.call(json!({"cmd": "list"}), &mut |_| {}).await?;
    // the backup is made; what goes wrong with old ones is told, and takes nothing from it
    match h.call(json!({"cmd": "forget", "runs": expired(&list, &mine, &bad(&state), s.daily, s.weekly)}), &mut |_| {}).await {
        Ok(f) if f["no_lock"] == true => info["nothing_deleted"] = json!("this folder can't be locked, so Orgtree never deletes old backups in it"),
        Ok(f) if f["damaged"].as_u64().unwrap_or(0) > 0 => bail!("the backup disk gave back other data than was written: check the disk"),
        Ok(_) => {}
        Err(e) => {
            tracing::warn!(error = %format!("{e:#}"), "old backups could not be deleted");
            info["nothing_deleted"] = json!(format!("{e:#}"));
        }
    }
    Ok(info)
}

/// Before anything is saved: a folder with damaged pieces gets no new backup, because that one would use them, and
/// keeps all it has. Then room, by deleting the oldest of this installation's own backups.
/// `takes`: the first backup, about, and the test start of the database when one is due; `space`: free and in all.
#[logged]
pub(super) async fn before(h: &mut Helper, mine: &str, bad: &BTreeSet<String>, takes: (u64, u64), space: &(dyn Fn() -> Option<(u64, u64)> + Send + Sync)) -> Result<()> {
    whole(&h.call(json!({"cmd": "damaged"}), &mut |_| {}).await?)?;
    let low = || space().is_some_and(|(free, all)| free < all / 10);
    let mut list = h.call(json!({"cmd": "list"}), &mut |_| {}).await?;
    while low() {
        // the newest complete ones stay; one that is bad protects nothing, and only the user deletes it
        let have: Vec<Own> = own(&list, mine).into_iter().filter(|b| !bad.contains(&b.run)).collect();
        let stay: Vec<&str> = have.iter().filter(|b| !b.partial).take(ALWAYS).map(|b| b.run.as_str()).collect();
        let Some(oldest) = have.iter().rfind(|b| !stay.contains(&b.run.as_str())) else { break };
        let f = h.call(json!({"cmd": "forget", "runs": [oldest.run]}), &mut |_| {}).await?;
        whole(&f)?;
        if f["removed"].as_u64().unwrap_or(0) == 0 {
            break;
        }
        list = h.call(json!({"cmd": "list"}), &mut |_| {}).await?;
    }
    let have = own(&list, mine);
    // the first one holds everything; compressed that takes about half (measured 2026-12-29)
    let need = match have.len() {
        0 => takes.0,
        1 => LEAST,
        _ => have[0].stored.max(LEAST),
    } + takes.1;
    if space().is_some_and(|(free, _)| free < need) {
        // what runs that never finished had saved: a small disk would stay full of it
        whole(&h.call(json!({"cmd": "forget", "runs": [], "tries": true}), &mut |_| {}).await?)?;
    }
    if let Some((free, _)) = space().filter(|(f, _)| *f < need) {
        let gb = |n: u64| format!("{:.1} GB", n as f64 / 1e9);
        bail!("the backup disk is full: this backup needs about {}, and {} are free. That is {} too few. The backups that are there are kept", gb(need), gb(free), gb(need - free));
    }
    Ok(())
}

/// Ends the run when the helper found damaged pieces, also those it finds while it packs anew after deleting.
fn whole(found: &Value) -> Result<()> {
    let n = found["damaged"].as_u64().unwrap_or(0);
    if n > 0 {
        bail!("{n} stored pieces in this backup folder are damaged, so no new backup is made there and nothing more is deleted. Check the disk and choose a new folder; what is whole in the old one can still be restored");
    }
    Ok(())
}

/// Everything that was written is read back, and `n` of every `of` stored pieces.
#[logged]
pub(super) async fn sound(h: &mut Helper, n: u32, of: u32, tell: &mut (dyn FnMut(&Value) + Send)) -> Result<()> {
    let read = h.call(json!({"cmd": "verify-new"}), tell).await?;
    if read["bad"].as_array().is_some_and(|b| !b.is_empty()) {
        bail!("the backup disk gave back other data than was written: check the disk");
    }
    let c = h.call(json!({"cmd": "check", "n": n, "of": of}), tell).await?;
    if c["sound"] != true {
        bail!("stored backups are damaged: {}", c["errors"][0].as_str().unwrap_or_default());
    }
    Ok(())
}

struct Own {
    run: String,
    at: DateTime<Utc>,
    partial: bool,
    stored: u64,
}

/// One installation's backups, newest first. Two may share a folder, and neither decides about the other's.
fn own(list: &Value, mine: &str) -> Vec<Own> {
    let mut v: Vec<Own> = list["backups"].as_array().into_iter().flatten().filter(|b| b["info"]["series"] == mine)
        .filter_map(|b| Some(Own { run: b["run"].as_str()?.into(), at: time(&b["finished"])?, partial: b["info"]["partial"] == true, stored: b["info"]["stored"].as_u64().unwrap_or(0) })).collect();
    v.sort_by(|a, b| b.at.cmp(&a.at));
    v
}

/// The runs a check by hand found bad: they count for nothing, and only the user deletes them.
fn bad(state: &Value) -> BTreeSet<String> {
    state["bad"].as_object().into_iter().flatten().map(|(k, _)| k.clone()).collect()
}

/// Which of this installation's backups have had their time. Those without an organization that the nightly one has
/// are counted apart: such a one never pushes out a complete one of the same day.
#[logged]
fn expired(list: &Value, mine: &str, bad: &BTreeSet<String>, daily: usize, weekly: usize) -> Vec<String> {
    let have: Vec<Own> = own(list, mine).into_iter().filter(|b| !bad.contains(&b.run)).collect();
    let of = |partial: bool| have.iter().filter(|b| b.partial == partial).map(|b| (b.run.clone(), b.at)).collect::<Vec<_>>();
    let mut kept = super::keep(&of(false), daily, weekly);
    kept.extend(super::keep(&of(true), daily, 0));
    have.into_iter().map(|b| b.run).filter(|r| !kept.contains(r)).collect()
}

/// The database of a backup, restored on the backup disk, started and read.
/// In a folder that this run makes, with a name nobody else has.
#[logged]
async fn test(engine: &Engine, folder: &Path, h: &mut Helper, info: &Value) -> Result<()> {
    let name = format!("{TEST_FOLDER}{}", crate::util::random_hex(8));
    let to = folder.join(&name);
    // noted first: a crash leaves gigabytes, and only what is noted is ever removed
    change(engine, |s| s["test_folder"] = json!(name)).await?;
    let tried = async {
        std::fs::create_dir(&to)?;
        h.call(json!({"cmd": "restore", "parts": snapshots(info), "to": to, "strip": "data", "only": ["data/pg"]}), &mut |_| {}).await?;
        restore::prove(&engine.cfg, &to).await
    }
    .await;
    clear_test(engine, folder).await;
    let tested = json!({"at": crate::util::now_iso(), "run": info["run"], "error": tried.as_ref().err().map(|e| format!("{e:#}"))});
    change(engine, |s| s["tested"] = tested).await?;
    tried.context("a test start of the saved database failed")
}

/// Removes the test folder this installation made last, when it is still there.
#[logged]
async fn clear_test(engine: &Engine, folder: &Path) {
    let name = kv(engine, STATE).await.ok().and_then(|s| s["test_folder"].as_str().map(str::to_string)).unwrap_or_default();
    if !name.starts_with(TEST_FOLDER) || name.contains(['/', '\\']) {
        return;
    }
    let gone = match std::fs::remove_dir_all(folder.join(&name)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            tracing::warn!(error = %e, name, "the folder of a backup test could not be removed");
            false
        }
        _ => folder.is_dir(),
    };
    if gone {
        let _ = change(engine, |s| s["test_folder"] = Value::Null).await;
    }
}

/// What agents may know: whether it is set up, what runs, how the last ones went.
#[logged]
pub async fn brief(engine: &Engine) -> Result<Value> {
    let (s, state) = (settings(engine), kv(engine, STATE).await?);
    let running = engine.backups.job.lock().unwrap().as_ref().map(Job::told);
    let good = time(&state["last_good"]["at"]);
    let failures = state["failures"].as_u64().unwrap_or(0);
    let warning = s.folder.is_some() && (failures >= 2 || good.map_or(failures > 0, |t| Utc::now() - t > OLD));
    Ok(json!({
        "set_up": s.folder.is_some(), "running": running, "last_good": state["last_good"], "failures": failures, "error": state["error"],
        "tested": state["tested"], "nightly": s.nightly.then(|| s.at.format("%H:%M").to_string()), "warning": warning,
    }))
}

/// For the user's settings: `brief`, the choices, the place and the sizes.
#[logged]
pub async fn status(engine: &Arc<Engine>) -> Result<Value> {
    let s = settings(engine);
    let data = &engine.cfg.data_root;
    let sizes = kv(engine, SIZES).await?;
    if time(&sizes["at"]).is_none_or(|t| Utc::now() - t > chrono::Duration::hours(6)) {
        measure(engine);
    }
    let orgs: Vec<Value> = engine.conn().await?.query("SELECT uuid::text, slug, name FROM ot.orgs WHERE state = 'active' ORDER BY id", &[]).await?.iter()
        .map(|r| json!({"uuid": r.get::<_, String>(0), "slug": r.get::<_, String>(1), "name": r.get::<_, String>(2), "bytes": sizes["orgs"][r.get::<_, String>(1).as_str()]})).collect();
    let place = s.folder.as_ref().map(|f| json!({"path": f, "reachable": f.join("config").is_file(), "free": free_bytes(f), "total": disks::total(f), "same_disk": disks::same(f, data)}));
    let suggested = if s.folder.is_none() { disks::suggest(data) } else { None };
    let mut v = brief(engine).await?;
    let more = json!({
        "last_act": kv(engine, STATE).await?["last_act"], "place": place, "suggested": suggested, "nightly_on": s.nightly, "at": s.at.format("%H:%M").to_string(),
        "keep_daily": s.daily, "keep_weekly": s.weekly, "left_out": s.left_out, "last_choice": s.last_choice, "orgs": orgs, "sizes_at": sizes["at"],
        "copy_before_update": engine.settings.get().pointer("/backups/copy_before_update").and_then(Value::as_bool).unwrap_or(true),
        "copies_before_update": super::before_update::list(&engine.cfg.path("pg")).into_iter().map(|(_, i)| i).collect::<Vec<_>>(),
        "copy_failed": kv(engine, super::before_update::FAILED_KEY).await?, "has_key": key::load(&engine.cfg.path("secrets")).is_some(),
    });
    if let (Value::Object(v), Value::Object(more)) = (&mut v, more) {
        v.extend(more);
    }
    Ok(v)
}

/// Each organization's folders, in the background.
#[logged]
fn measure(engine: &Arc<Engine>) {
    use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
    static RUNNING: AtomicBool = AtomicBool::new(false);
    if RUNNING.swap(true, SeqCst) {
        return;
    }
    let engine = engine.clone();
    tokio::spawn(async move {
        let data = engine.cfg.data_root.clone();
        let sizes = tokio::task::spawn_blocking(move || {
            super::org_folders(&data).into_iter().map(|o| {
                let temps = crate::temp_folders::of_org(&data.join("scratch").join(&o));
                let n: u64 = ["scratch", "workspaces"].iter().map(|d| disks::folder_size(&data.join(d).join(&o), &temps)).sum();
                (o, json!(n))
            }).collect::<serde_json::Map<_, _>>()
        }).await;
        if let Ok(orgs) = sizes {
            let _ = put(&engine, SIZES, &json!({"at": crate::util::now_iso(), "orgs": orgs})).await;
        }
        RUNNING.store(false, SeqCst);
    });
}

/// The backups in the folder, newest first. Read again after each change.
#[logged]
pub async fn list(engine: &Arc<Engine>) -> Result<Value> {
    let known = engine.backups.list.lock().unwrap().clone();
    if let Some(l) = known {
        return Ok(l);
    }
    let Some(folder) = settings(engine).folder else { return Ok(json!({"backups": []})) };
    let mut l = open(engine, &folder, &engine.shutdown.child_token(), false).await?.call(json!({"cmd": "list"}), &mut |_| {}).await?;
    let state = kv(engine, STATE).await?;
    for b in l["backups"].as_array_mut().into_iter().flatten() {
        b["bad"] = state["bad"][b["run"].as_str().unwrap_or_default()].clone();
    }
    *engine.backups.list.lock().unwrap() = Some(l.clone());
    Ok(l)
}

#[logged]
async fn find(engine: &Arc<Engine>, run: &str) -> Result<(PathBuf, Value)> {
    let Some(folder) = settings(engine).folder else { bail!("backups aren't set up yet") };
    let l = list(engine).await?;
    let info = l["backups"].as_array().into_iter().flatten().find(|b| b["run"] == run).map(|b| b["info"].clone());
    info.map(|i| (folder, i)).ok_or_else(|| anyhow!("that backup is gone"))
}

/// What the user can do with one backup.
#[derive(Clone, Debug, serde::Deserialize)]
#[serde(tag = "do", rename_all = "kebab-case")]
pub enum Act {
    Check,
    Delete,
    /// copy files and folders (as named in the data folder) out into a new folder
    Files { paths: Vec<String>, to: PathBuf },
    Restore { to: PathBuf },
    RestoreDatabase,
}

/// Does one of them, start to end; `status` shows how far it is, and how the
/// last one ended, for a window that was closed meanwhile.
#[logged]
pub async fn act(engine: &Arc<Engine>, run: &str, what: Act) -> Result<Value> {
    let shown = match &what {
        Act::Delete => None,
        Act::Check => Some(json!({"do": "check"})),
        Act::Files { to, .. } => Some(json!({"do": "files", "to": to})),
        Act::Restore { to } => Some(json!({"do": "restore", "to": to})),
        Act::RestoreDatabase => Some(json!({"do": "restore-database"})),
    };
    let done = perform(engine, run, what).await;
    if let Some(mut last) = shown {
        last["run"] = json!(run);
        last["at"] = json!(crate::util::now_iso());
        match &done {
            Ok(r) => last["result"] = r.clone(),
            Err(e) => last["error"] = json!(format!("{e:#}")),
        }
        change(engine, |s| s["last_act"] = last).await?;
    }
    done
}

/// The names in a backup start with `data`; the user names what is in the data folder.
fn stored(path: &str) -> String {
    let p = path.replace('\\', "/");
    let p = p.trim_matches('/');
    if p.is_empty() { "data".into() } else { format!("data/{p}") }
}

/// One at a time, with the backups.
#[logged]
async fn perform(engine: &Arc<Engine>, run: &str, what: Act) -> Result<Value> {
    let (folder, info) = find(engine, run).await?;
    let kind = match what {
        Act::Check => "check",
        Act::Delete => "delete",
        Act::Files { .. } => "files",
        Act::Restore { .. } | Act::RestoreDatabase => "restore",
    };
    let (_place, _, stop) = match take(engine, kind, "user") {
        Ok(t) => t,
        Err(j) => bail!("a {} is running: wait for it or stop it first", j["kind"].as_str().unwrap_or("backup")),
    };
    let mut h = open(engine, &folder, &stop, false).await?;
    let mut tell = |v: &Value| note(engine, v);
    match what {
        Act::Check => {
            let good = async {
                sound(&mut h, 0, 1, &mut tell).await?;
                test(engine, &folder, &mut h, &info).await
            }
            .await;
            if stop.is_cancelled() {
                bail!("stopped");
            }
            let why = good.as_ref().err().map(|e| format!("{e:#}"));
            change(engine, |s| match why {
                Some(w) => s["bad"][run] = json!(w),
                None => {
                    if let Some(b) = s["bad"].as_object_mut() {
                        b.remove(run);
                    }
                }
            })
            .await?;
            *engine.backups.list.lock().unwrap() = None;
            good.map(|()| json!({"sound": true}))
        }
        Act::Delete => {
            if h.call(json!({"cmd": "forget", "runs": [run]}), &mut tell).await?["no_lock"] == true {
                bail!("this folder can't be locked, and another Orgtree may be saving there now: nothing was deleted");
            }
            *engine.backups.list.lock().unwrap() = None;
            Ok(json!({"deleted": run}))
        }
        Act::Files { paths, to } => {
            must_be_empty(&to)?;
            if paths.is_empty() {
                bail!("choose at least one file or folder");
            }
            h.call(json!({"cmd": "restore", "parts": snapshots(&info), "to": to, "strip": "data", "only": paths.iter().map(|p| stored(p)).collect::<Vec<_>>()}), &mut tell).await
        }
        Act::Restore { to } => {
            restore::prepare(&to, &info)?;
            let done = restore::everything(&mut h, &engine.cfg, &info, &to, &mut tell).await?;
            if let Some(k) = key::load(&engine.cfg.path("secrets")) {
                key::store(&to.join("secrets"), &k)?;
            }
            Ok(json!({"restored": to, "files": done["files"], "problems": done["problems"]}))
        }
        Act::RestoreDatabase => {
            restore::database_only(&mut h, &engine.cfg, &info, &mut tell).await?;
            Ok(json!({"at_next_start": true}))
        }
    }
}

pub(super) fn snapshots(info: &Value) -> Vec<Value> {
    info["parts"].as_array().into_iter().flatten().map(|p| p["snapshot"].clone()).collect()
}

pub(super) fn must_be_empty(to: &Path) -> Result<()> {
    if !to.is_absolute() {
        bail!("choose a folder with its full path");
    }
    if std::fs::read_dir(to).is_ok_and(|mut d| d.next().is_some()) {
        bail!("{} is not empty: choose a new or an empty folder", to.display());
    }
    Ok(())
}

/// Readies the copy from before the last update (the desktop then ends this engine and runs `backup go-back --ready`).
#[logged]
pub async fn go_back(engine: &Arc<Engine>) -> Result<Value> {
    let (_place, _, _) = take(engine, "go-back", "user").map_err(|j| anyhow!("a {} is running: wait for it or stop it first", j["kind"].as_str().unwrap_or("backup")))?;
    restore::prepare_to_go_back(&engine.cfg).await
}

/// Why there is no copy from before the last update, until the user has seen it.
#[logged]
pub async fn unseen_copy_failure(engine: &Engine) -> Result<Value> {
    let v = kv(engine, super::before_update::FAILED_KEY).await?;
    Ok(if v["seen"] == true { Value::Null } else { v })
}

#[logged]
pub async fn copy_failure_seen(engine: &Engine) -> Result<()> {
    let mut v = kv(engine, super::before_update::FAILED_KEY).await?;
    if v.is_object() {
        v["seen"] = json!(true);
        put(engine, super::before_update::FAILED_KEY, &v).await?;
    }
    Ok(())
}

#[logged]
pub async fn seen(engine: &Engine) -> Result<()> {
    change(engine, |s| s["last_act"] = Value::Null).await
}

#[logged]
pub async fn browse(engine: &Arc<Engine>, run: &str, path: &str) -> Result<Value> {
    let (folder, info) = find(engine, run).await?;
    open(engine, &folder, &engine.shutdown.child_token(), false).await?.call(json!({"cmd": "ls", "parts": snapshots(&info), "path": stored(path)}), &mut |_| {}).await
}

/// When the last nightly backup was due.
fn due(now: DateTime<Local>, at: NaiveTime) -> DateTime<Utc> {
    let day = if now.time() >= at { now.date_naive() } else { now.date_naive() - chrono::Duration::days(1) };
    // an hour that the change of clocks skips: any time that day will do
    Local.from_local_datetime(&day.and_time(at)).earliest().unwrap_or(now).with_timezone(&Utc)
}

/// Is a nightly backup owed? One missed while the computer was off is made up for.
fn owed(state: &Value, due: DateTime<Utc>, now: DateTime<Utc>) -> bool {
    let tried_since = time(&state["last_try"]).filter(|t| *t >= due);
    let again = |t| state["failures"].as_u64().unwrap_or(0) > 0 && now - t >= TRY_AGAIN;
    // one by hand without an organization does not stand in for the night's
    let whole = if state["last_whole"].is_null() && state["last_good"]["partial"] != true { &state["last_good"]["at"] } else { &state["last_whole"] };
    time(whole).is_none_or(|t| t < due) && tried_since.is_none_or(again)
}

#[logged]
pub fn start_schedule(engine: &Arc<Engine>) {
    let engine = engine.clone();
    tokio::spawn(async move {
        {
            let cfg = engine.cfg.clone();
            let _ = tokio::task::spawn_blocking(move || restore::clear_leftovers(&cfg)).await;
        }
        loop {
            tokio::select! {
                () = engine.shutdown.cancelled() => return,
                () = tokio::time::sleep(Duration::from_secs(60)) => {}
            }
            let s = settings(&engine);
            if s.folder.is_none() || !s.nightly {
                continue;
            }
            match kv(&engine, STATE).await {
                Ok(state) if owed(&state, due(Local::now(), s.at), Utc::now()) => {
                    if let Err(e) = start(&engine, "schedule", s.left_out).await {
                        tracing::warn!(error = %format!("{e:#}"), "the nightly backup did not start");
                    }
                }
                Ok(_) => {}
                Err(e) => tracing::warn!(error = %format!("{e:#}"), "the state of the backups could not be read"),
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_are_named_as_in_the_data_folder() {
        assert_eq!(["", "scratch/one", "/scratch/one/", "scratch\\one"].map(stored), ["data", "data/scratch/one", "data/scratch/one", "data/scratch/one"]);
    }

    fn backups(l: &[(&str, &str, i64, bool)]) -> Value {
        let day = Local.with_ymd_and_hms(2026, 12, 29, 12, 0, 0).unwrap().with_timezone(&Utc);
        json!({"backups": l.iter().map(|(run, series, h, partial)| json!({"run": run, "finished": crate::util::iso(day - chrono::Duration::hours(*h)), "info": {"series": series, "partial": partial}})).collect::<Vec<_>>()})
    }

    #[test]
    fn damage_found_while_deleting_ends_the_run() {
        whole(&json!({"removed": 1, "damaged": 0})).unwrap();
        whole(&json!({"removed": 0, "no_lock": true})).unwrap();
        assert!(whole(&json!({"removed": 1, "damaged": 2})).unwrap_err().to_string().starts_with("2 stored pieces"));
    }

    #[test]
    fn two_installations_in_one_folder_never_delete_each_others() {
        let l = backups(&[("a1", "A", 0, false), ("a2", "A", 1, false), ("a3", "A", 2, false), ("b1", "B", 3, false), ("b2", "B", 4, false), ("b3", "B", 5, false)]);
        assert_eq!(expired(&l, "A", &BTreeSet::new(), 1, 0), ["a3"]);
        assert_eq!(expired(&l, "B", &BTreeSet::new(), 1, 0), ["b3"]);
        assert!(expired(&l, "C", &BTreeSet::new(), 0, 0).is_empty());
    }

    #[test]
    fn one_by_hand_without_an_organization_replaces_no_whole_one() {
        let l = backups(&[("p", "A", 0, true), ("w1", "A", 8, false), ("w2", "A", 32, false), ("w3", "A", 56, false)]);
        assert!(expired(&l, "A", &BTreeSet::new(), 3, 0).is_empty());
        // one that a check found bad counts for nothing and stays until the user deletes it
        assert!(expired(&l, "A", &BTreeSet::from(["w1".to_string()]), 1, 0).is_empty());
        assert_eq!(expired(&l, "A", &BTreeSet::new(), 1, 0), ["w3"]);
    }

    #[test]
    fn a_night_is_owed_once_and_a_failed_one_again_after_an_hour() {
        let at = NaiveTime::from_hms_opt(4, 0, 0).unwrap();
        let noon = Local.with_ymd_and_hms(2026, 12, 29, 12, 0, 0).unwrap();
        let d = due(noon, at);
        assert_eq!(d, Local.with_ymd_and_hms(2026, 12, 29, 4, 0, 0).unwrap().with_timezone(&Utc));
        assert_eq!(due(Local.with_ymd_and_hms(2026, 12, 29, 3, 59, 0).unwrap(), at), d - chrono::Duration::days(1));
        let (iso, now) = (crate::util::iso, noon.with_timezone(&Utc));
        assert!(owed(&Value::Null, d, now));
        let good = |t| json!({"last_good": {"at": iso(t)}, "last_try": iso(t), "failures": 0});
        assert!(owed(&good(d - chrono::Duration::hours(2)), d, now));
        assert!(!owed(&good(d + chrono::Duration::minutes(5)), d, now));
        let bad = |t| json!({"last_try": iso(t), "failures": 1});
        assert!(!owed(&bad(now - chrono::Duration::minutes(59)), d, now));
        assert!(owed(&bad(now - chrono::Duration::minutes(60)), d, now));
        // by hand without an organization: the night's is still owed
        let whole = d - chrono::Duration::hours(24);
        assert!(owed(&json!({"last_good": {"at": iso(d + chrono::Duration::hours(1)), "partial": true}, "last_whole": iso(whole), "failures": 0}), d, now));
        // stopped by the user: not again before the next night
        assert!(!owed(&json!({"last_try": iso(now - chrono::Duration::hours(3)), "failures": 0}), d, now));
    }
}
