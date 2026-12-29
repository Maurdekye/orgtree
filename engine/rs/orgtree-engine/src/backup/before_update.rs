//! The copy of the database that lets the user return to the version before an
//! update. Taken at the first start of a version with new migrations, while the
//! cluster is stopped: exact, and whichever way the update came.
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde_json::{json, Value};
use tokio_postgres::NoTls;

use crate::config::Config;
use crate::pg::{Cluster, ENGINE_DB};

/// `ot.kv`: which version used this database last
const VERSION_KEY: &str = "engine_version";
/// `ot.kv`: why the last copy was not made; the settings show it
pub const FAILED_KEY: &str = "before_update_copy_failed";

/// in `<data>/pg`, on the same disk: putting it back is a rename
pub const DIR: &str = "before-update";
const KEEP: usize = 2;
/// left free after the copy
const SPARE: u64 = 1 << 30;

#[derive(Debug)]
pub struct Copy {
    pub dir: PathBuf,
    pub bytes: u64,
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

fn copy_all(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for e in std::fs::read_dir(from)? {
        let e = e?;
        let (src, dst) = (e.path(), to.join(e.file_name()));
        if e.metadata()?.is_dir() {
            copy_all(&src, &dst)?;
        } else if e.file_name() != "postmaster.pid" {
            std::fs::copy(&src, &dst)?;
        }
    }
    Ok(())
}

/// BLOCKING. `data_dir` belongs to a stopped cluster. `was` describes the
/// database as it is: the version that wrote it last and its newest migration.
#[logged]
pub fn take(data_dir: &Path, pg: &Path, was: &Value, free: impl Fn(&Path) -> Option<u64>) -> Result<Copy> {
    let top = pg.join(DIR);
    std::fs::create_dir_all(&top).with_context(|| format!("could not make {}", top.display()))?;
    // what an interrupted copy left
    for e in std::fs::read_dir(&top)?.flatten() {
        if e.file_name().to_string_lossy().ends_with(".partial") {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
    let bytes = size(data_dir)?;
    // the oldest goes first when both do not fit
    let need = bytes.saturating_add(SPARE);
    let mut have = list(pg);
    while have.len() >= KEEP || (!have.is_empty() && free(&top).is_some_and(|f| f < need)) {
        let old = have.pop().expect("not empty");
        let _ = std::fs::remove_dir_all(&old.0);
    }
    if let Some(f) = free(&top).filter(|f| *f < need) {
        anyhow::bail!("it needs {} MB of free disk space and there are {} MB", need >> 20, f >> 20);
    }
    let name = format!("{}-{}", chrono::Utc::now().format("%Y%m%d-%H%M%S"), was["version"].as_str().unwrap_or("earlier"));
    let (partial, dir) = (top.join(format!("{name}.partial")), top.join(&name));
    let made = (|| -> Result<()> {
        copy_all(data_dir, &partial.join("data"))?;
        let mut info = was.clone();
        info["at"] = json!(crate::util::now_iso());
        info["bytes"] = json!(bytes);
        std::fs::write(partial.join("copy.json"), serde_json::to_vec_pretty(&info)?)?;
        Ok(std::fs::rename(&partial, &dir)?)
    })();
    if let Err(e) = made {
        let _ = std::fs::remove_dir_all(&partial);
        return Err(e);
    }
    Ok(Copy { dir, bytes })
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
        Ok(Some(json!({"version": kv(VERSION_KEY).await?, "migration": have.iter().max(), "for": env!("CARGO_PKG_VERSION")})))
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
    progress("database-copy-before-update");
    let started = std::time::Instant::now();
    cluster.stop().await;
    let (data_dir, pg) = (cluster.data_dir.clone(), cfg.path("pg"));
    let made = tokio::task::spawn_blocking(move || take(&data_dir, &pg, &was, crate::domain::docs::free_bytes)).await.map_err(anyhow::Error::from).and_then(|r| r);
    *cluster = Cluster::start_observed(cfg, progress, cancelled).await?;
    let failed = match &made {
        Ok(c) => {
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

/// After the migrations: this version is the one a later update can go back to.
#[logged]
pub async fn note_version(cluster: &Cluster) -> Result<()> {
    put(cluster, VERSION_KEY, &json!(env!("CARGO_PKG_VERSION"))).await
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

/// The finished copies, newest first, with what `take` wrote about them.
#[logged]
pub fn list(pg: &Path) -> Vec<(PathBuf, Value)> {
    let mut v: Vec<_> = std::fs::read_dir(pg.join(DIR)).into_iter().flatten().flatten().map(|e| e.path())
        .filter_map(|p| Some((p.clone(), serde_json::from_str(&std::fs::read_to_string(p.join("copy.json")).ok()?).ok()?))).collect();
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
            let c = take(&d, &t, &json!({"version": v}), |_| None).unwrap();
            assert_eq!(std::fs::read(c.dir.join("data/base/1/1259")).unwrap(), vec![7u8; 5000]);
            assert!(!c.dir.join("data/postmaster.pid").exists());
            std::thread::sleep(std::time::Duration::from_millis(1100));
        }
        assert_eq!(list(&t).iter().map(|(_, i)| i["version"].as_str().unwrap()).collect::<Vec<_>>(), ["4.21.0", "4.20.0"]);
        assert_eq!(std::fs::read_dir(t.join(DIR)).unwrap().count(), 2);
        std::fs::remove_dir_all(t).unwrap();
    }

    #[test]
    fn without_room_nothing_is_copied_and_the_reason_is_said() {
        let t = temp();
        let d = cluster(&t);
        let e = take(&d, &t, &json!({"version": "4.19.0"}), |_| Some(1 << 20)).unwrap_err();
        assert!(e.to_string().contains("there are 1 MB"), "{e}");
        assert_eq!(std::fs::read_dir(t.join(DIR)).unwrap().count(), 0);
        std::fs::remove_dir_all(t).unwrap();
    }
}
