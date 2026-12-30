//! Bringing a backup back. Nothing in use is overwritten: everything goes into
//! a new folder, the restored database is started there and checked, and only
//! then is the folder (or the database) switched. What was in use stays.
//!
//! The first start on restored data is where Orgtree learns of it, from a
//! marker: every organization starts stopped, so that no agent acts on mail
//! that was answered long ago, and the hosted hub is told, so that its numbers
//! run ahead of what apps have already seen.
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio_postgres::NoTls;

use super::helper::Helper;
use crate::config::Config;
use crate::pg::{Cluster, ENGINE_DB};

/// in a data folder whose restored data has not been started yet
const MARKER: &str = ".backup-restored.json";
/// what the marker becomes; the hub gets its id at every start
const APPLIED: &str = "backup-restored.json";
/// in `<data>/pg`: a database waiting to take the place of the one in use
const SWAP: &str = "swap.json";
const REPLACED: &str = "replaced";
/// in a folder whose restore has not finished: which backup it is
const UNFINISHED: &str = ".restoring.json";
const KEEP_REPLACED_DAYS: i64 = 30;
/// left free after a restore
const SPARE: u64 = 2 << 30;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Restored {
    /// new for each restore, also of the same backup
    pub id: String,
    pub run: String,
    /// when the backup was made and when it was brought back
    pub made: String,
    pub restored: String,
    /// organizations whose folders the backup does not have; empty for a database alone
    pub left_out: Vec<String>,
    pub database_only: bool,
}

#[logged]
fn describe(info: &Value, database_only: bool) -> Restored {
    let list = |v: &Value| v.as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default();
    Restored {
        id: crate::util::random_hex(16),
        run: info["run"].as_str().unwrap_or_default().into(),
        made: info["started"].as_str().unwrap_or_default().into(),
        restored: crate::util::now_iso(),
        left_out: if database_only { vec![] } else { list(&info["left_out"]) },
        database_only,
    }
}

/// Can this version open what the backup holds?
#[logged]
pub fn fits(info: &Value) -> Result<()> {
    let known = info["migration"].as_str().is_none_or(|m| crate::migrate::MIGRATIONS.iter().any(|(n, _)| *n == m));
    if !known || info["hub_schema"].as_i64().is_some_and(|s| s > crate::hub_backup::HUB_SCHEMA) {
        bail!("this backup was made by Orgtree {}: install that version or a newer one first", info["version"].as_str().unwrap_or("of a newer version"));
    }
    if info["format"].as_i64() != Some(1) {
        bail!("this backup has a format that this version does not know");
    }
    Ok(())
}

#[logged]
fn parts(info: &Value, wanted: impl Fn(&str) -> bool) -> Vec<Value> {
    info["parts"].as_array().into_iter().flatten().filter(|p| p["part"].as_str().is_some_and(&wanted)).map(|p| p["snapshot"].clone()).collect()
}

/// `to` is empty, or holds an earlier try of the same restore, which goes on
/// from there; and there is room.
#[logged]
pub fn prepare(to: &Path, info: &Value) -> Result<()> {
    fits(info)?;
    let note = to.join(UNFINISHED);
    if std::fs::read(&note).ok().and_then(|t| serde_json::from_slice::<Value>(&t).ok()).is_some_and(|v| v["run"] == info["run"]) {
        return Ok(());
    }
    super::service::must_be_empty(to)?;
    std::fs::create_dir_all(to).with_context(|| format!("could not make {}", to.display()))?;
    let need = info["bytes"].as_u64().unwrap_or(0) + SPARE;
    if let Some(free) = crate::domain::docs::free_bytes(to).filter(|f| *f < need) {
        bail!("this restore needs {} GB and {} GB are free there", need >> 30, free >> 30);
    }
    write(&note, &json!({"run": info["run"]}))
}

fn database_damage(done: &Value) -> Option<&Value> {
    done["problems"].as_array().into_iter().flatten().find(|p| p["path"].as_str().is_some_and(|p| p == "data/pg" || p.starts_with("data/pg/") || p == "a folder"))
}

/// What a move of the data folder leaves for the next start: the database and the CLIs' own files name the old one.
#[logged]
fn moved(info: &Value, to: &Path) -> Result<Value> {
    let was = info["data_root"].as_str().unwrap_or_default();
    Ok(json!({"version": 1, "fromRoot": was, "fromRootVariants": [was], "toRoot": crate::config::canonical(to)?, "movedAt": crate::util::now_iso()}))
}

/// Everything into `to`, a folder that `prepare` accepted. Files that did not come back are in the result, by name;
/// without all of the database's own files it is no restore.
#[logged]
pub async fn everything(h: &mut Helper, cfg: &Config, info: &Value, to: &Path, progress: &mut (dyn FnMut(&Value) + Send)) -> Result<Value> {
    let done = h.call(json!({"cmd": "restore", "parts": parts(info, |_| true), "to": to, "strip": "data"}), progress).await?;
    if let Some(p) = database_damage(&done) {
        bail!("the database in this backup is damaged ({}): choose another backup. Single files can still be copied out of this one", p["why"].as_str().unwrap_or_default());
    }
    progress(&json!({"part": "check"}));
    prove(cfg, to).await?;
    write(&to.join(crate::data_relocate::MOVED_MARKER_FILE), &moved(info, to)?)?;
    write(&to.join(MARKER), &serde_json::to_value(describe(info, false))?)?;
    let _ = std::fs::remove_file(to.join(UNFINISHED));
    Ok(done)
}

/// The database alone. It takes the place of the one in use at the next start.
#[logged]
pub async fn database_only(h: &mut Helper, cfg: &Config, info: &Value, progress: &mut (dyn FnMut(&Value) + Send)) -> Result<()> {
    fits(info)?;
    let pg = cfg.path("pg");
    let restored = describe(info, true);
    // laid out as a data folder, so that it can be started and checked
    let top = pg.join(format!("restoring-{}", restored.id));
    let out = async {
        let done = h.call(json!({"cmd": "restore", "parts": parts(info, |p| p.starts_with("database")), "to": top, "strip": "data"}), progress).await?;
        if done["problems"].as_array().is_some_and(|p| !p.is_empty()) {
            bail!("the database in this backup is damaged: {}", done["problems"][0]["why"].as_str().unwrap_or_default());
        }
        let secrets = top.join("pg/cluster/secrets");
        std::fs::create_dir_all(&secrets)?;
        std::fs::copy(pg.join("cluster/secrets/credentials.json"), secrets.join("credentials.json"))?;
        progress(&json!({"part": "check"}));
        prove(cfg, &top).await?;
        let ready = format!("restored-{}", restored.id);
        std::fs::rename(top.join("pg/cluster/data"), pg.join(&ready))?;
        let away = crate::data_location::comparable_path(Path::new(info["data_root"].as_str().unwrap_or_default())) != crate::data_location::comparable_path(&cfg.data_root);
        let moved = if away { moved(info, &cfg.data_root)? } else { Value::Null };
        write(&pg.join(SWAP), &json!({"data": ready, "restored": restored, "moved": moved}))
    }
    .await;
    // this one's folder, and a database from an earlier restore that was still waiting
    clear_leftovers(cfg);
    out
}

/// Databases that nothing will use any more, each as large as the one in use: what a crash or a second restore left,
/// and the ones set aside longer than a month ago. The newest one set aside stays that long. Not while a restore runs.
#[logged]
pub fn clear_leftovers(cfg: &Config) {
    let pg = cfg.path("pg");
    let order: Value = std::fs::read_to_string(pg.join(SWAP)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(Value::Null);
    for e in std::fs::read_dir(&pg).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with("restoring-") || (name.starts_with("restored-") && order["data"] != json!(name)) {
            if let Err(e) = std::fs::remove_dir_all(e.path()) {
                tracing::warn!(error = %e, name, "a database that is not needed any more could not be removed");
            }
        }
    }
    let old = (chrono::Utc::now() - chrono::Duration::days(KEEP_REPLACED_DAYS)).format("%Y%m%d-%H%M%S").to_string();
    for (n, dir) in replaced(cfg).iter().enumerate() {
        if n > 0 || dir.file_name().is_some_and(|d| d.to_string_lossy().as_ref() < old.as_str()) {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

/// Start the restored cluster on its own, read all of it and stop it again.
#[logged]
pub async fn prove(cfg: &Config, root: &Path) -> Result<()> {
    with_cluster(cfg, root, |cluster| Box::pin(check_all(cluster))).await.context("the restored database can't be used")
}

/// Starts the cluster of another data folder beside the one in use, and stops it again.
#[nolog]
async fn with_cluster<T: Send + 'static>(cfg: &Config, root: &Path, work: impl for<'a> FnOnce(&'a Cluster) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<T>> + 'a>> + Send + 'static) -> Result<T> {
    let mut there = cfg.clone();
    there.data_root = root.to_path_buf();
    there.pg_bootstrap = false;
    // starting a cluster cannot move between threads, and callers run on tasks that do
    let here = tokio::runtime::Handle::current();
    tokio::task::spawn_blocking(move || {
        here.block_on(async {
            let mut cluster = Cluster::start(&there, &|_| {}).await.context("it did not start")?;
            let done = work(&cluster).await;
            cluster.stop().await;
            done
        })
    })
    .await?
}

#[logged]
async fn check_all(cluster: &Cluster) -> Result<()> {
    let list = |db: &'static str| async move {
        let (c, conn) = cluster.connect_config(db).connect(NoTls).await?;
        let t = tokio::spawn(conn);
        let names: Vec<String> = c.query("SELECT datname FROM pg_database WHERE NOT datistemplate AND datallowconn AND datname LIKE 'orgtree%' ORDER BY 1", &[]).await?.iter().map(|r| r.get(0)).collect();
        t.abort();
        anyhow::Ok(names)
    };
    let names = list("postgres").await?;
    if !names.iter().any(|n| n == ENGINE_DB) {
        bail!("the restored cluster has no Orgtree database");
    }
    for db in names {
        let (mut c, conn) = cluster.connect_config(&db).connect(NoTls).await?;
        let t = tokio::spawn(conn);
        // rolled back: the check leaves nothing in the restored database
        let tx = c.transaction().await?;
        tx.batch_execute("CREATE EXTENSION IF NOT EXISTS amcheck").await?;
        // long texts are in tables of their own (`t`, in pg_toast)
        tx.batch_execute(
            "DO $$ DECLARE r record; bad bigint; BEGIN
               FOR r IN SELECT c.oid, c.relkind, c.relam FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace
                        LEFT JOIN pg_index i ON i.indexrelid = c.oid
                        WHERE c.relkind IN ('r', 't', 'i') AND n.nspname !~ '^pg_(toast_)?temp' AND c.relpersistence = 'p' AND (i.indisvalid IS NULL OR i.indisvalid) LOOP
                 IF r.relkind <> 'i' THEN
                   SELECT count(*) INTO bad FROM verify_heapam(r.oid::regclass, check_toast := r.relkind = 'r');
                   IF bad > 0 THEN RAISE EXCEPTION 'table % is damaged', r.oid::regclass; END IF;
                 ELSIF r.relam = 403 THEN
                   PERFORM bt_index_check(r.oid::regclass);
                 END IF;
               END LOOP; END $$",
        )
        .await
        .with_context(|| format!("the restored database {db} is damaged"))?;
        tx.rollback().await?;
        t.abort();
    }
    Ok(())
}

/// Before the cluster starts: put a waiting database in place. The one that was
/// in use is kept beside it. A start that is interrupted here goes on next time.
#[logged]
pub fn swap_if_waiting(cfg: &Config) -> Result<()> {
    if cfg.path(UNFINISHED).exists() {
        bail!("a restore into {} has not finished: start it again", cfg.data_root.display());
    }
    let pg = cfg.path("pg");
    let order = pg.join(SWAP);
    let Ok(text) = std::fs::read_to_string(&order) else { return Ok(()) };
    let v: Value = serde_json::from_str(&text).context("pg/swap.json is unreadable")?;
    // named from pg/ on: an order that came along in a backup must not reach into another data folder
    let name = Path::new(v["data"].as_str().unwrap_or_default());
    if name.as_os_str().is_empty() || !name.components().all(|c| matches!(c, std::path::Component::Normal(_))) {
        bail!("pg/swap.json names {}, which is not in this data folder", name.display());
    }
    let (new, live) = (pg.join(name), pg.join("cluster/data"));
    if new.join("PG_VERSION").is_file() {
        if !crate::pg::stopped(&new) {
            bail!("the database {} is running", new.display());
        }
        if live.join("PG_VERSION").is_file() {
            if live.join("postmaster.pid").exists() && !crate::pg::stopped(&live) {
                bail!("the database is still running");
            }
            let kept = pg.join(REPLACED);
            std::fs::create_dir_all(&kept)?;
            std::fs::rename(&live, kept.join(chrono::Utc::now().format("%Y%m%d-%H%M%S").to_string())).context("the current database could not be set aside")?;
        }
        std::fs::rename(&new, &live).context("the restored database could not be put in place")?;
    } else if !live.join("PG_VERSION").is_file() {
        bail!("the restored database {} is missing", new.display());
    }
    if !v["moved"].is_null() {
        write(&cfg.path(crate::data_relocate::MOVED_MARKER_FILE), &v["moved"])?;
    }
    if !v["restored"].is_null() {
        write(&cfg.path(MARKER), &v["restored"])?;
    }
    if !v["applied"].is_null() {
        // an older version starts next and leaves the marker alone: a newer one must not find it long after
        let _ = std::fs::remove_file(cfg.path(MARKER));
        write(&cfg.path(APPLIED), &v["applied"])?;
    }
    Ok(std::fs::remove_file(order)?)
}

/// The user asked to go back while the engine runs: `main` does it once the
/// database has stopped. Lost with a crash, and then nothing has happened.
pub static GO_BACK_AT_END: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The first version whose mail hub can go on with numbers that were moved ahead (Mail hub 2.14.0).
const HUB_MOVES_SINCE: (u32, u32) = (4, 20);

fn at_least(version: &str, (major, minor): (u32, u32)) -> bool {
    let mut n = version.split(['.', '-']).map(|p| p.parse::<u32>().unwrap_or(0));
    (n.next().unwrap_or(0), n.next().unwrap_or(0)) >= (major, minor)
}

/// Readies the copy from before the last update for the older version, which knows nothing of restores: that one would
/// start every organization and let its hub count over numbers it has given out. So both are done here, in the copy
/// itself, which is started where it lies. The database in use is not touched, so this may run beside the engine; when
/// it fails or is never followed by `go_back`, nothing has happened. Answers what the copy says of itself; `hub_off`
/// says why the older version's mail hub will not start.
#[logged]
pub async fn prepare_to_go_back(cfg: &Config) -> Result<Value> {
    let Some((dir, mut info)) = super::before_update::list(&cfg.path("pg")).into_iter().next() else { bail!("there is no copy from before an update") };
    let id = crate::util::random_hex(16);
    let (made, version, of) = (info["at"].as_str().unwrap_or_default().to_string(), info["version"].as_str().unwrap_or_default().to_string(), id.clone());
    let hub_off = with_cluster(cfg, &dir, move |cluster| {
        Box::pin(async move {
            stop_all_in_old(cluster, &made).await?;
            hub_for_old(cluster, &version, &of).await
        })
    })
    .await
    .context("the copy from before the update can't be used")?;
    if let Some(why) = &hub_off {
        tracing::warn!(why, "the mail hub stays off in the older version");
    }
    info["prepared"] = json!(id);
    info["hub_off"] = json!(hub_off);
    super::before_update::write_info(&dir, &info)?;
    Ok(info)
}

/// Every organization stopped, in a database whose schema may be an old one: only that itself has to work.
#[logged]
async fn stop_all_in_old(cluster: &Cluster, made: &str) -> Result<()> {
    let (c, conn) = cluster.connect_config(ENGINE_DB).connect(NoTls).await?;
    let t = tokio::spawn(conn);
    let latch = json!({"at": crate::util::now_iso(), "by": "@user", "why": "restored", "backup": made});
    c.execute("UPDATE ot.orgs SET killswitch = coalesce(killswitch, $1) WHERE state = 'active'", &[&latch]).await.context("the organizations could not be stopped")?;
    for sql in ["UPDATE ot.custom_panels SET is_running = false, is_open = false WHERE is_running OR is_open", "UPDATE ot.watchdogs SET state = 'paused' WHERE state = 'armed'"] {
        if let Err(e) = c.batch_execute(sql).await {
            tracing::info!(error = %e, "not in this older database");
        }
    }
    drop(c);
    t.abort();
    Ok(())
}

/// Moves the hub's numbers ahead, or closes its database so that the older hub does not start. The next version that
/// knows restores opens it again (`mailhub::ensure_database`). Answers why it was closed.
#[logged]
async fn hub_for_old(cluster: &Cluster, version: &str, id: &str) -> Result<Option<String>> {
    use crate::mailhub::{HUB_DB, HUB_ROLE};
    let (c, conn) = cluster.connect_config("postgres").connect(NoTls).await?;
    let t = tokio::spawn(conn);
    let mut there = c.query_opt("SELECT 1 FROM pg_database WHERE datname = $1", &[&HUB_DB]).await?.is_some();
    if there {
        // closed by an earlier try; and the engine makes this database before any hub has used it
        c.batch_execute(&format!("ALTER DATABASE {HUB_DB} ALLOW_CONNECTIONS true")).await?;
        let (h, conn) = cluster.connect_config(HUB_DB).connect(NoTls).await?;
        let t = tokio::spawn(conn);
        there = h.query_one("SELECT EXISTS (SELECT 1 FROM pg_class WHERE relname = 'hub_meta' AND relkind = 'r')", &[]).await?.get(0);
        drop(h);
        t.abort();
    }
    let why = if !there {
        None
    } else if !at_least(version, HUB_MOVES_SINCE) {
        Some("its mail hub is too old to go on after a restore".to_string())
    } else {
        move_hub_on(cluster, &format!("postgres://{HUB_ROLE}@127.0.0.1:{}/{HUB_DB}", cluster.port), id).await.err().map(|e| format!("{e:#}"))
    };
    if there {
        c.batch_execute(&format!("ALTER DATABASE {HUB_DB} ALLOW_CONNECTIONS {}", why.is_none())).await.context("the mail hub's database could not be closed")?;
    }
    drop(c);
    t.abort();
    Ok(why)
}

/// `orgtree-mailhub restored <id>`: once per id, all or nothing, and never an upgrade of the database.
#[nolog]
async fn move_hub_on(cluster: &Cluster, url: &str, id: &str) -> Result<()> {
    let bin = crate::mailhub::hub_binary().map_err(anyhow::Error::msg)?;
    let creds: Value = serde_json::from_str(&std::fs::read_to_string(cluster.cluster_dir.join("secrets/credentials.json"))?)?;
    let mut cmd = tokio::process::Command::new(bin);
    cmd.args(["restored", id]).env("HUB_DATABASE_URL", url).env("HUB_DATABASE_PASSWORD", creds[crate::mailhub::HUB_ROLE].as_str().unwrap_or_default());
    cmd.env_remove("ORGTREE_V2_TOKEN").env_remove("ORGTREE_DATA").stdin(std::process::Stdio::null()).kill_on_drop(true);
    crate::winproc::no_window(&mut cmd);
    let out = tokio::time::timeout(std::time::Duration::from_secs(60), cmd.output()).await.context("the mail hub took too long")?.context("the mail hub program did not start")?;
    if !out.status.success() {
        let said = String::from_utf8_lossy(&out.stderr);
        bail!("{}", said.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("the mail hub could not move its numbers ahead").trim_start_matches("orgtree-mailhub: ").trim());
    }
    Ok(())
}

fn readied(cfg: &Config) -> Result<(PathBuf, Value)> {
    let ready = super::before_update::list(&cfg.path("pg")).into_iter().next().filter(|(_, i)| i["prepared"].is_string());
    ready.context("the copy from before the update was not prepared")
}

/// The user has read what going back means: `go_back` runs when this engine has ended.
#[logged]
pub fn confirm_go_back(cfg: &Config) -> Result<Value> {
    let (_, info) = readied(cfg)?;
    GO_BACK_AT_END.store(true, std::sync::atomic::Ordering::Relaxed);
    Ok(info)
}

/// Undoes an update: the copy that `prepare_to_go_back` readied takes the place of the database.
/// The engine is not running. Answers what the copy says of itself.
#[logged]
pub fn go_back(cfg: &Config) -> Result<Value> {
    let pg = cfg.path("pg");
    let (dir, info) = readied(cfg)?;
    let name = dir.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let mut restored = describe(&json!({"run": name, "started": info["at"]}), true);
    restored.id = info["prepared"].as_str().unwrap_or_default().into();
    write(&pg.join(SWAP), &json!({"data": format!("{}/{name}/{}/data", super::before_update::DIR, super::before_update::CLUSTER), "applied": restored}))?;
    swap_if_waiting(cfg)?;
    let _ = std::fs::remove_dir_all(dir);
    Ok(info)
}

/// Databases a restore set aside, newest first.
#[logged]
pub fn replaced(cfg: &Config) -> Vec<PathBuf> {
    let mut v: Vec<_> = std::fs::read_dir(cfg.path("pg").join(REPLACED)).into_iter().flatten().flatten().map(|e| e.path()).collect();
    v.sort();
    v.reverse();
    v
}

/// The first start on restored data, after the migrations and before any
/// organization is loaded: all of them are stopped, as by **Stop all**.
#[logged]
pub async fn first_start(cfg: &Config, client: &mut tokio_postgres::Client) -> Result<Option<Restored>> {
    let marker = cfg.path(MARKER);
    let Ok(text) = std::fs::read_to_string(&marker) else { return Ok(None) };
    let r: Restored = serde_json::from_str(&text).context(".backup-restored.json is unreadable")?;
    let tx = client.transaction().await?;
    let latch = json!({"at": crate::util::now_iso(), "by": "@user", "why": "restored", "backup": r.made});
    for row in tx.query("SELECT id, slug FROM ot.orgs WHERE state = 'active' ORDER BY id", &[]).await? {
        let (org, slug): (i64, String) = (row.get(0), row.get(1));
        crate::domain::apps::runtime::hold_apps(&tx, org).await?;
        tx.execute("UPDATE ot.orgs SET killswitch = coalesce(killswitch, $2), row_version = row_version + 1 WHERE id = $1", &[&org, &latch]).await?;
        crate::domain::apps::runtime::stop_all(&tx, org).await?;
        tx.execute(
            "UPDATE ot.watchdogs SET state = 'paused', memo = memo || jsonb_build_object('paused_why', $2::text) WHERE org_id = $1 AND state = 'armed'",
            &[&org, &"the data was restored from a backup"],
        )
        .await?;
        let detail = json!({"made": r.made, "database_only": r.database_only, "without_files": r.left_out.contains(&slug)});
        tx.execute("INSERT INTO ot.events (org_id, op, actor, detail) VALUES ($1, 'backup_restored', '@user', $2)", &[&org, &detail]).await?;
    }
    tx.commit().await?;
    // folders that organizations left out of the backup need to exist
    for slug in &r.left_out {
        let dir = cfg.scratch_root(slug);
        std::fs::create_dir_all(&dir)?;
        std::fs::write(dir.join("NOT-IN-THE-BACKUP.md"), format!("This organization's files weren't in the backup of {}, because it was left out of it. Its chats, tickets and settings are there.\n", r.made))?;
    }
    std::fs::rename(&marker, cfg.path(APPLIED))?;
    tracing::info!(backup = %r.made, database_only = r.database_only, "started on restored data; every organization is stopped");
    Ok(Some(r))
}

/// The id the hosted hub is started with (`HUB_RESTORED`): it moves its
/// numbers ahead once per id, so the same one may be given every time.
#[logged]
pub fn hub_id(cfg: &Config) -> Option<String> {
    let r: Restored = serde_json::from_str(&std::fs::read_to_string(cfg.path(APPLIED)).ok()?).ok()?;
    Some(r.id)
}

#[logged]
fn write(path: &Path, v: &Value) -> Result<()> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(v)?)?;
    std::fs::rename(&tmp, path).with_context(|| format!("could not write {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_newer_versions_backup_is_refused_by_name() {
        let ours = json!({"format": 1, "version": "4.20.0", "migration": crate::migrate::MIGRATIONS.last().unwrap().0, "hub_schema": crate::hub_backup::HUB_SCHEMA});
        fits(&ours).unwrap();
        let mut old = ours.clone();
        old["migration"] = json!("0100_mail_reactions");
        fits(&old).unwrap();
        for (k, v) in [("migration", json!("9999_later")), ("hub_schema", json!(crate::hub_backup::HUB_SCHEMA + 1))] {
            let mut newer = ours.clone();
            newer[k] = v;
            assert!(fits(&newer).unwrap_err().to_string().contains("Orgtree 4.20.0"));
        }
    }

    #[test]
    fn a_waiting_database_takes_its_place_and_an_interrupted_swap_goes_on() {
        let t = std::env::temp_dir().join(crate::util::uid("swap-"));
        let cfg = crate::engine::Engine::for_tests(t.clone()).cfg.clone();
        let (pg, new) = (t.join("pg"), t.join("pg/restored-x"));
        for (d, v) in [(pg.join("cluster/data"), "old"), (new.clone(), "new")] {
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join("PG_VERSION"), v).unwrap();
        }
        let r = describe(&json!({"run": "r", "started": "2026-12-29T02:00:00Z"}), true);
        write(&pg.join(SWAP), &json!({"data": "restored-x", "restored": r, "moved": {"version": 1}})).unwrap();
        // ended between the two renames
        std::fs::create_dir_all(pg.join(REPLACED)).unwrap();
        std::fs::rename(pg.join("cluster/data"), pg.join(REPLACED).join("1")).unwrap();
        swap_if_waiting(&cfg).unwrap();
        assert_eq!(std::fs::read_to_string(pg.join("cluster/data/PG_VERSION")).unwrap(), "new");
        assert_eq!(std::fs::read_to_string(replaced(&cfg)[0].join("PG_VERSION")).unwrap(), "old");
        assert!(!pg.join(SWAP).exists() && t.join(MARKER).exists() && t.join(crate::data_relocate::MOVED_MARKER_FILE).exists());
        swap_if_waiting(&cfg).unwrap();
        // an order that names a database of another data folder
        for elsewhere in [new.to_str().unwrap(), "../../other/pg/restored-y", ""] {
            write(&pg.join(SWAP), &json!({"data": elsewhere, "restored": r})).unwrap();
            assert!(swap_if_waiting(&cfg).unwrap_err().to_string().contains("not in this data folder"));
        }
        std::fs::remove_dir_all(t).unwrap();
    }

    #[test]
    fn an_update_is_undone_from_its_copy() {
        let t = std::env::temp_dir().join(crate::util::uid("go-back-"));
        let cfg = crate::engine::Engine::for_tests(t.clone()).cfg.clone();
        let (pg, live) = (t.join("pg"), t.join("pg/cluster/data"));
        std::fs::create_dir_all(&live).unwrap();
        assert!(go_back(&cfg).unwrap_err().to_string().contains("not prepared"));
        std::fs::write(live.join("PG_VERSION"), "before").unwrap();
        super::super::before_update::take(&live, &pg, &json!({"version": "4.20.0"}), |_| None, &Default::default()).unwrap().unwrap();
        std::fs::write(live.join("PG_VERSION"), "after").unwrap();
        assert!(go_back(&cfg).unwrap_err().to_string().contains("not prepared"));
        let (dir, mut info) = super::super::before_update::list(&pg).remove(0);
        info["prepared"] = json!("id1");
        super::super::before_update::write_info(&dir, &info).unwrap();
        assert_eq!(go_back(&cfg).unwrap()["version"], "4.20.0");
        assert_eq!(std::fs::read_to_string(live.join("PG_VERSION")).unwrap(), "before");
        assert_eq!(std::fs::read_to_string(replaced(&cfg)[0].join("PG_VERSION")).unwrap(), "after");
        // done already: a newer version that starts long after must not stop everything again
        assert!(!t.join(MARKER).exists() && super::super::before_update::list(&pg).is_empty());
        assert_eq!(hub_id(&cfg).as_deref(), Some("id1"));
        std::fs::remove_dir_all(t).unwrap();
    }

    #[test]
    fn databases_nobody_needs_go() {
        let t = std::env::temp_dir().join(crate::util::uid("leftovers-"));
        let cfg = crate::engine::Engine::for_tests(t.clone()).cfg.clone();
        let pg = t.join("pg");
        let now = |days: i64| (chrono::Utc::now() - chrono::Duration::days(days)).format("%Y%m%d-%H%M%S").to_string();
        let (new, older) = (format!("replaced/{}", now(1)), format!("replaced/{}", now(3)));
        for d in ["cluster/data", "restoring-a", "restored-b", "restored-c", &new, &older] {
            std::fs::create_dir_all(pg.join(d)).unwrap();
        }
        write(&pg.join(SWAP), &json!({"data": "restored-c"})).unwrap();
        clear_leftovers(&cfg);
        for (d, there) in [("cluster/data", true), ("restoring-a", false), ("restored-b", false), ("restored-c", true), (new.as_str(), true), (older.as_str(), false)] {
            assert_eq!(pg.join(d).exists(), there, "{d}");
        }
        std::fs::rename(pg.join(&new), pg.join("replaced").join(now(31))).unwrap();
        clear_leftovers(&cfg);
        assert!(replaced(&cfg).is_empty());
        std::fs::remove_dir_all(t).unwrap();
    }

    #[test]
    fn versions_are_compared_as_numbers() {
        for (v, there) in [("4.20.0", true), ("4.21.0-alpha.1", true), ("5.0.0", true), ("4.19.9", false), ("4.9.0", false), ("earlier", false), ("", false)] {
            assert_eq!(at_least(v, HUB_MOVES_SINCE), there, "{v}");
        }
    }

    #[test]
    fn an_interrupted_restore_goes_on_and_no_engine_starts_on_it() {
        let t = std::env::temp_dir().join(crate::util::uid("restore-again-"));
        let cfg = crate::engine::Engine::for_tests(t.clone()).cfg.clone();
        let _ = std::fs::remove_dir_all(&t);
        let of = |run: &str| json!({"format": 1, "run": run, "bytes": 1});
        prepare(&t, &of("r1")).unwrap();
        std::fs::write(t.join("half"), "x").unwrap();
        prepare(&t, &of("r1")).unwrap();
        assert!(prepare(&t, &of("r2")).unwrap_err().to_string().contains("not empty"));
        assert!(swap_if_waiting(&cfg).unwrap_err().to_string().contains("not finished"));
        std::fs::remove_dir_all(t).unwrap();
    }

    /// The hosted hub must know `HUB_RESTORED`, or a restore could make apps delete newer messages.
    #[test]
    fn the_bundled_hub_can_be_told_of_a_restore() {
        let hub = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../mailhub/hub/src");
        let known = std::fs::read_dir(hub).unwrap().flatten().any(|f| std::fs::read_to_string(f.path()).is_ok_and(|t| t.contains("HUB_RESTORED")));
        assert!(known, "pin a mail hub with HUB_RESTORED before this ships");
    }
}
