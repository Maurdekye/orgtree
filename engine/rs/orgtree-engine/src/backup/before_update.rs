//! The copy of the database that lets the user return to the version before an
//! update. Taken at the first start of a version with new migrations, while the
//! cluster is stopped: exact, and whichever way the update came.
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use serde_json::{json, Value};
use tokio_postgres::NoTls;

use crate::config::Config;
use crate::pg::{Cluster, ENGINE_DB};

/// the step's name for the desktop and the boot host: both give it an hour between two signs of life
/// (`policy.ts` COPY_PHASE, `host.rs`)
const PHASE: &str = "database-copy-before-update";
/// `ot.kv`: which version used this database last
const VERSION_KEY: &str = "engine_version";
/// `ot.kv`: why the last copy was not made; the settings show it
pub const FAILED_KEY: &str = "before_update_copy_failed";

/// in `<data>/pg`, on the same disk: putting it back is a rename
pub const DIR: &str = "before-update";
const KEEP: usize = 2;
/// left free after the copy
const SPARE: u64 = 1 << 30;

/// The last version for which each migration was the newest one. Versions up to 4.20.0 did not write down which one
/// they are; later ones do (`note_version`), so this list is complete.
const LAST_WITH: &[(&str, &str)] = &[
    ("0012_account_origin_and_mark_audit", "4.0.0"), ("0013_hub_mail_parity", "4.0.1"), ("0015_mail_conversation", "4.1.3"),
    ("0020_clear_legacy_limit_locks", "4.2.0"), ("0023_undo_history", "4.3.0"), ("0024_logo_undo", "4.3.1"), ("0027_watchdog_schedule", "4.3.3"),
    ("0051_dead_letter_readers", "4.4.1"), ("0055_org_inbox_dnd", "4.4.2"), ("0056_incomplete_response", "4.4.3"), ("0057_reminder_pages", "4.4.6"),
    ("0077_panel_event_bodies", "4.5.1"), ("0079_org_inbox_delivered_to", "4.5.3"), ("0080_mention_recency_outside", "4.5.4"),
    ("0084_org_inbox_projects", "4.5.9"), ("0085_org_inbox_waiting", "4.5.11"), ("0087_app_site_secrets", "4.5.13"), ("0088_user_origin", "4.6.2"),
    ("0089_latest_model_version", "4.6.9"), ("0093_net_lockdown", "4.7.1"), ("0094_mail_waited_from", "4.8.1"), ("0096_outside_job_copies", "4.9.0"),
    ("0098_hub_threads_active", "4.9.1"), ("0100_mail_reactions", "4.10.1"), ("0101_hub_thread_of", "4.10.3"), ("0102_app_retained", "4.11.0"),
    ("0103_custom_app_file_refs_lookup", "4.11.2"), ("0104_org_inbox_question_answers", "4.12.0"), ("0106_opencode_reaction_notices", "4.13.0"),
    ("0108_hub_feed_flags", "4.14.4"), ("0117_net_contact_hubs_address", "4.15.2"), ("0118_net_unsent", "4.17.0"), ("0120_hub_feed_links", "4.18.5"),
    ("0122_hub_agent_invites", "4.20.0"),
];

/// in a copy, laid out like a data folder, so that it can be started where it is (`restore::prepare_to_go_back`)
pub const CLUSTER: &str = "pg/cluster";
const INFO: &str = "copy.json";

#[derive(Debug)]
pub struct Copy {
    pub dir: PathBuf,
    pub bytes: u64,
}

/// How far a copy is.
#[derive(Default)]
pub struct Told {
    done: AtomicU64,
    all: AtomicU64,
}

fn size(dir: &Path) -> std::io::Result<u64> {
    let mut n = 0;
    for e in std::fs::read_dir(dir)? {
        let e = e?;
        let m = e.metadata()?;
        n += if m.is_dir() { size(&e.path())? } else { m.len() };
    }
    Ok(n)
}

fn copy_all(from: &Path, to: &Path, told: &Told) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for e in std::fs::read_dir(from)? {
        let e = e?;
        let (src, dst) = (e.path(), to.join(e.file_name()));
        if e.metadata()?.is_dir() {
            copy_all(&src, &dst, told)?;
        } else if e.file_name() != "postmaster.pid" {
            told.done.fetch_add(std::fs::copy(&src, &dst)?, Relaxed);
        }
    }
    Ok(())
}

#[logged]
pub fn write_info(dir: &Path, info: &Value) -> Result<()> {
    let tmp = dir.join(format!("{INFO}.tmp"));
    std::fs::write(&tmp, serde_json::to_vec_pretty(info)?)?;
    Ok(std::fs::rename(tmp, dir.join(INFO))?)
}

/// The copy from before an update that has not succeeded yet.
fn unfinished(pg: &Path) -> Option<(PathBuf, Value)> {
    list(pg).into_iter().next().filter(|(_, i)| i["finished"] != true)
}

/// BLOCKING. `data_dir` belongs to a stopped cluster. `was` describes the
/// database as it is: the version that wrote it last and its newest migration.
/// None: the copy from before this update is there already, and the database is further on: another copy would hold
/// half of the update. While it is not, the failed update has changed nothing, and an older version may have worked on
/// it since: then the copy is made anew.
#[logged]
pub fn take(data_dir: &Path, pg: &Path, was: &Value, free: impl Fn(&Path) -> Option<u64>, told: &Told) -> Result<Option<Copy>> {
    let top = pg.join(DIR);
    std::fs::create_dir_all(&top).with_context(|| format!("could not make {}", top.display()))?;
    // what an interrupted copy left
    for e in std::fs::read_dir(&top)?.flatten() {
        if e.file_name().to_string_lossy().ends_with(".partial") {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
    // a crash after going back leaves a copy without its database
    for e in std::fs::read_dir(&top)?.flatten() {
        if !e.path().join(CLUSTER).join("data/PG_VERSION").is_file() {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
    let earlier = unfinished(pg);
    if let Some((dir, mut info)) = earlier.clone().filter(|(_, i)| i["migration"].as_str() < was["migration"].as_str()) {
        info["for"] = was["for"].clone();
        write_info(&dir, &info)?;
        return Ok(None);
    }
    let bytes = size(data_dir)?;
    told.all.store(bytes, Relaxed);
    let need = bytes.saturating_add(SPARE);
    // the one that is made anew goes too, but only once the new one is there
    let have: Vec<_> = list(pg).into_iter().filter(|(d, _)| earlier.as_ref().is_none_or(|(e, _)| e != d)).collect();
    // one stays beside the new one, or none when there is no room; none goes when even that is not enough
    let sizes: Vec<u64> = have.iter().map(|(d, _)| size(d).unwrap_or(0)).collect();
    let fits = |keep: usize| free(&top).is_none_or(|f| f.saturating_add(sizes.iter().skip(keep).sum()) >= need);
    let Some(keep) = (0..KEEP).rev().find(|k| fits(*k)) else {
        let there = free(&top).unwrap_or(0);
        let gb = |n: u64| format!("{:.1} GB", n as f64 / 1e9);
        anyhow::bail!("it needs {} of free disk space and {} are free, which is {} too few", gb(need), gb(there), gb(need - there.min(need)));
    };
    if free(&top).is_some_and(|f| f < need) {
        for (d, _) in have.iter().skip(keep) {
            let _ = std::fs::remove_dir_all(d);
        }
    }
    let name = format!("{}-{}", chrono::Utc::now().format("%Y%m%d-%H%M%S"), was["version"].as_str().unwrap_or("earlier"));
    let (partial, dir) = (top.join(format!("{name}.partial")), top.join(&name));
    let made = (|| -> Result<()> {
        let there = partial.join(CLUSTER);
        copy_all(data_dir, &there.join("data"), told)?;
        if let Some(secrets) = data_dir.parent().map(|p| p.join("secrets")).filter(|p| p.is_dir()) {
            copy_all(&secrets, &there.join("secrets"), told)?;
        }
        let mut info = was.clone();
        info["at"] = json!(crate::util::now_iso());
        info["bytes"] = json!(bytes);
        info["finished"] = json!(false);
        write_info(&partial, &info)?;
        Ok(std::fs::rename(&partial, &dir)?)
    })();
    if let Err(e) = made {
        let _ = std::fs::remove_dir_all(&partial);
        return Err(e);
    }
    for (d, _) in have.iter().skip(keep).chain(earlier.iter()) {
        let _ = std::fs::remove_dir_all(d);
    }
    Ok(Some(Copy { dir, bytes }))
}

/// What the database says of itself, when this version has migrations for it and
/// the user has not switched the copy off. None: nothing to copy.
#[logged]
async fn owed(cluster: &Cluster) -> Result<Option<Value>> {
    let (client, conn) = cluster.connect_config("postgres").connect(NoTls).await?;
    let task = tokio::spawn(conn);
    let there = client.query_opt("SELECT 1 FROM pg_database WHERE datname = $1", &[&ENGINE_DB]).await?.is_some();
    drop(client);
    task.abort();
    if !there {
        return Ok(None);
    }
    let (client, conn) = cluster.connect_config(ENGINE_DB).connect(NoTls).await?;
    let task = tokio::spawn(conn);
    let read = async {
        if !client.query_one("SELECT to_regclass('public.ot_migrations') IS NOT NULL", &[]).await?.get::<_, bool>(0) {
            return anyhow::Ok(None);
        }
        let have: Vec<String> = client.query("SELECT name FROM public.ot_migrations ORDER BY applied_at, name", &[]).await?.iter().map(|r| r.get(0)).collect();
        if have.is_empty() || crate::migrate::MIGRATIONS.iter().all(|(n, _)| have.iter().any(|h| h == n)) {
            return Ok(None);
        }
        let kv = |key: &'static str| { let client = &client; async move { anyhow::Ok(client.query_opt("SELECT value FROM ot.kv WHERE key = $1", &[&key]).await?.map(|r| r.get::<_, Value>(0))) } };
        if kv(crate::settings::KEY).await?.is_some_and(|s| s.pointer("/backups/copy_before_update") == Some(&json!(false))) {
            return Ok(None);
        }
        let newest = have.iter().max();
        let version = match kv(VERSION_KEY).await? {
            Some(v) if v.is_string() => v,
            _ => json!(newest.and_then(|m| LAST_WITH.iter().find(|(n, _)| n == m)).map(|(_, v)| *v)),
        };
        Ok(Some(json!({"version": version, "migration": newest, "for": env!("CARGO_PKG_VERSION")})))
    }
    .await;
    drop(client);
    task.abort();
    read
}

/// Before the migrations of a new version: stop the cluster, copy it, start it
/// again. Without room for the copy the update goes on (the desktop says so
/// before it installs); the reason is kept for the settings.
#[logged]
pub async fn if_owed(cfg: &Config, cluster: &mut Cluster, progress: &dyn Fn(&str), cancelled: &tokio_util::sync::CancellationToken) -> Result<()> {
    let was = match owed(cluster).await {
        Ok(Some(w)) => w,
        Ok(None) => return Ok(()),
        Err(e) => {
            tracing::warn!(error = %format!("{e:#}"), "whether the database needs a copy before this update could not be read");
            return Ok(());
        }
    };
    progress(PHASE);
    let started = std::time::Instant::now();
    cluster.stop().await;
    let (data_dir, pg, told) = (cluster.data_dir.clone(), cfg.path("pg"), Arc::new(Told::default()));
    let mut job = tokio::task::spawn_blocking({
        let told = told.clone();
        move || take(&data_dir, &pg, &was, crate::domain::docs::free_bytes, &told)
    });
    // gigabytes on a slow disk: whoever waits for this start hears that it goes on
    let made = loop {
        let gb = |n: &AtomicU64| n.load(Relaxed) as f64 / 1e9;
        let phase = format!("{PHASE}: {:.1} of {:.1} GB", gb(&told.done), gb(&told.all));
        progress(&phase);
        waiting(cfg, "running", &phase);
        tokio::select! {
            r = &mut job => break r.map_err(anyhow::Error::from).and_then(|r| r),
            () = tokio::time::sleep(Duration::from_secs(2)) => {}
        }
    };
    waiting(cfg, "done", PHASE);
    *cluster = Cluster::start_observed(cfg, progress, cancelled).await?;
    let failed = match &made {
        Ok(None) => {
            tracing::info!("the copy from before this update is kept: the update did not succeed yet");
            Value::Null
        }
        Ok(Some(c)) => {
            tracing::info!(dir = %c.dir.display(), bytes = c.bytes, ms = started.elapsed().as_millis() as u64, "the database was copied before this update changes it");
            Value::Null
        }
        Err(e) => {
            tracing::warn!(error = %format!("{e:#}"), "the database could not be copied before this update");
            json!({"at": crate::util::now_iso(), "for": env!("CARGO_PKG_VERSION"), "why": format!("{e:#}")})
        }
    };
    put(cluster, FAILED_KEY, &failed).await
}

/// For a desktop that waits for an engine it did not start and so cannot hear (`readConversionStatus` in policy.ts).
#[logged]
fn waiting(cfg: &Config, state: &str, phase: &str) {
    let to = cfg.path("conversion/current.json");
    let v = json!({"schema": "orgtree.conversion-status/v1", "state": state, "phase": phase, "pid": std::process::id(), "at": crate::util::now_iso(), "log": null, "reason": null});
    let tmp = to.with_extension("tmp");
    let _ = std::fs::create_dir_all(cfg.path("conversion")).and_then(|()| std::fs::write(&tmp, v.to_string())).and_then(|()| std::fs::rename(&tmp, &to));
}

/// After the migrations: this version is the one a later update can go back to, and the copy from before this update
/// has done its duty.
#[logged]
pub async fn note_version(cfg: &Config, cluster: &Cluster) -> Result<()> {
    put(cluster, VERSION_KEY, &json!(env!("CARGO_PKG_VERSION"))).await?;
    finished(&cfg.path("pg"));
    Ok(())
}

/// A file that cannot be written now (a virus scanner, a full disk) is no reason not to start: the next start does it.
#[logged]
fn finished(pg: &Path) {
    for (dir, mut info) in list(pg) {
        if info["finished"] != true {
            info["finished"] = json!(true);
            if let Err(e) = write_info(&dir, &info) {
                tracing::warn!(error = %format!("{e:#}"), dir = %dir.display(), "the copy from before the update could not be marked as finished");
            }
        }
    }
}

#[logged]
async fn put(cluster: &Cluster, key: &str, value: &Value) -> Result<()> {
    let (client, conn) = cluster.connect_config(ENGINE_DB).connect(NoTls).await?;
    let task = tokio::spawn(conn);
    let r = client.execute("INSERT INTO ot.kv (key, value) VALUES ($1, $2) ON CONFLICT (key) DO UPDATE SET value = excluded.value, updated_at = now()", &[&key, value]).await;
    drop(client);
    task.abort();
    r?;
    Ok(())
}

/// The whole copies, newest first, with what `take` wrote about them.
#[logged]
pub fn list(pg: &Path) -> Vec<(PathBuf, Value)> {
    let mut v: Vec<_> = std::fs::read_dir(pg.join(DIR)).into_iter().flatten().flatten().map(|e| e.path())
        .filter(|p| p.join(CLUSTER).join("data/PG_VERSION").is_file())
        .filter_map(|p| Some((p.clone(), serde_json::from_str(&std::fs::read_to_string(p.join(INFO)).ok()?).ok()?))).collect();
    v.sort_by(|a: &(PathBuf, Value), b| b.0.cmp(&a.0));
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cluster(t: &Path) -> PathBuf {
        let d = t.join("cluster/data");
        std::fs::create_dir_all(d.join("base/1")).unwrap();
        std::fs::write(d.join("PG_VERSION"), "18").unwrap();
        std::fs::write(d.join("base/1/1259"), vec![7u8; 5000]).unwrap();
        std::fs::write(d.join("postmaster.pid"), "1").unwrap();
        d
    }

    fn temp() -> PathBuf {
        let d = std::env::temp_dir().join(crate::util::uid("before-update-"));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn the_newest_two_copies_are_kept_whole() {
        let t = temp();
        let d = cluster(&t);
        std::fs::create_dir_all(t.join(DIR).join("20200101-000000-1.partial/data")).unwrap();
        for v in ["4.19.0", "4.20.0", "4.21.0"] {
            let c = take(&d, &t, &json!({"version": v}), |_| None, &Told::default()).unwrap().unwrap();
            assert_eq!(std::fs::read(c.dir.join("pg/cluster/data/base/1/1259")).unwrap(), vec![7u8; 5000]);
            assert!(!c.dir.join("pg/cluster/data/postmaster.pid").exists());
            finished(&t);
            std::thread::sleep(std::time::Duration::from_millis(1100));
        }
        assert_eq!(list(&t).iter().map(|(_, i)| i["version"].as_str().unwrap()).collect::<Vec<_>>(), ["4.21.0", "4.20.0"]);
        assert_eq!(std::fs::read_dir(t.join(DIR)).unwrap().count(), 2);
        std::fs::remove_dir_all(t).unwrap();
    }

    #[test]
    fn a_failing_update_keeps_the_copy_from_before_it() {
        let t = temp();
        let d = cluster(&t);
        let was = |m: &str, for_: &str| json!({"version": "4.20.0", "migration": m, "for": for_});
        assert!(take(&d, &t, &was("0122", "4.21.0"), |_| None, &Told::default()).unwrap().is_some());
        // the first of two migrations went in, the second fails at every start
        std::fs::write(d.join("base/1/1259"), "half updated").unwrap();
        for v in ["4.21.0", "4.21.0", "4.21.1"] {
            assert!(take(&d, &t, &was("0123", v), |_| None, &Told::default()).unwrap().is_none());
        }
        let l = list(&t);
        assert_eq!((l.len(), &l[0].1["for"]), (1, &json!("4.21.1")));
        assert_eq!(std::fs::read(l[0].0.join("pg/cluster/data/base/1/1259")).unwrap(), vec![7u8; 5000]);
        // an older database was brought back meanwhile: that one needs a copy of its own
        std::thread::sleep(Duration::from_millis(1100));
        assert!(take(&d, &t, &was("0100", "4.21.1"), |_| None, &Told::default()).unwrap().is_some());
        std::fs::remove_dir_all(t).unwrap();
    }

    /// The first migration failed, the user went on with the older version for a week, and then updates again.
    #[test]
    fn a_copy_that_time_has_passed_by_is_made_anew() {
        let t = temp();
        let d = cluster(&t);
        let was = json!({"version": "4.20.0", "migration": "0122", "for": "4.21.0"});
        let first = take(&d, &t, &was, |_| None, &Told::default()).unwrap().unwrap();
        std::fs::write(d.join("base/1/1259"), "a week later").unwrap();
        std::thread::sleep(Duration::from_millis(1100));
        // without room for a second one the first stays
        take(&d, &t, &was, |_| Some(10), &Told::default()).unwrap_err();
        assert!(first.dir.is_dir());
        take(&d, &t, &was, |_| None, &Told::default()).unwrap().unwrap();
        let l = list(&t);
        assert_eq!(l.len(), 1);
        assert_eq!(std::fs::read(l[0].0.join("pg/cluster/data/base/1/1259")).unwrap(), b"a week later");
        std::fs::remove_dir_all(t).unwrap();
    }

    #[test]
    fn a_locked_or_empty_copy_stops_nothing() {
        let t = temp();
        let d = cluster(&t);
        let c = take(&d, &t, &json!({"version": "4.20.0", "migration": "0122"}), |_| None, &Told::default()).unwrap().unwrap();
        // in the way of the file that is written first
        std::fs::create_dir(c.dir.join("copy.json.tmp")).unwrap();
        finished(&t);
        assert_eq!(list(&t)[0].1["finished"], false);
        std::fs::remove_dir(c.dir.join("copy.json.tmp")).unwrap();
        finished(&t);
        assert_eq!(list(&t)[0].1["finished"], true);
        // its database was put in place, and then a crash
        std::fs::remove_dir_all(c.dir.join("pg")).unwrap();
        assert!(list(&t).is_empty());
        std::thread::sleep(Duration::from_millis(1100));
        take(&d, &t, &json!({"version": "4.21.0"}), |_| None, &Told::default()).unwrap().unwrap();
        assert!(!c.dir.exists());
        std::fs::remove_dir_all(t).unwrap();
    }

    #[test]
    fn older_copies_go_only_when_the_new_one_then_fits() {
        let t = temp();
        let d = cluster(&t);
        for v in ["4.19.0", "4.20.0"] {
            take(&d, &t, &json!({"version": v}), |_| None, &Told::default()).unwrap().unwrap();
            finished(&t);
            std::thread::sleep(Duration::from_millis(1100));
        }
        let was = json!({"version": "4.21.0"});
        take(&d, &t, &was, |_| Some(10), &Told::default()).unwrap_err();
        assert_eq!(list(&t).len(), 2, "no room even without them: they stay");
        // room for one more copy than is free
        take(&d, &t, &was, |_| Some(SPARE + 4000), &Told::default()).unwrap().unwrap();
        assert_eq!(list(&t).iter().map(|(_, i)| i["version"].as_str().unwrap()).collect::<Vec<_>>(), ["4.21.0", "4.20.0"]);
        std::fs::remove_dir_all(t).unwrap();
    }

    #[test]
    fn every_released_schema_has_its_version() {
        assert_eq!(LAST_WITH.last().unwrap().1, "4.20.0");
        for (m, _) in LAST_WITH {
            assert!(crate::migrate::MIGRATIONS.iter().any(|(n, _)| n == m), "{m}");
        }
    }

    #[test]
    fn without_room_nothing_is_copied_and_the_reason_is_said() {
        let t = temp();
        let d = cluster(&t);
        let e = take(&d, &t, &json!({"version": "4.19.0"}), |_| Some(1 << 20), &Told::default()).unwrap_err();
        assert!(e.to_string().contains("it needs 1.1 GB") && e.to_string().contains("1.1 GB too few"), "{e}");
        assert_eq!(std::fs::read_dir(t.join(DIR)).unwrap().count(), 0);
        std::fs::remove_dir_all(t).unwrap();
    }
}
