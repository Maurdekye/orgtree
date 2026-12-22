//! A copy of the built-in mail hub's database before a newer hub upgrades it.
//!
//! The hub upgrades its database when it starts, and an older hub refuses a
//! newer database. So the first start of a hub with a newer schema is one way:
//! an earlier Orgtree could not run its own hub afterwards. Orgtree therefore
//! saves the database first, in `<data>/mailhub-backups`, with a script beside
//! it that puts it back. When the copy cannot be made, the new hub is not
//! started and the database stays as it was. Copies are never deleted here.
use std::path::{Path, PathBuf};
use std::process::Stdio;

use anyhow::{bail, Context, Result};
use serde_json::{json, Value};
use tokio::process::Command;

/// The schema the bundled hub brings its database to (its newest migration:
/// `the_schema_is_the_bundled_hubs` checks it against the pinned source).
pub const HUB_SCHEMA: i64 = 36;
/// Free space left over after the copy.
const SPARE: u64 = 1024 * 1024 * 1024;

/// Where the hub's database is and how to reach it. Never printed.
pub struct Source<'a> {
    pub url: &'a str,
    pub password: &'a str,
    /// the bundled PostgreSQL programs
    pub bin: &'a Path,
}

/// What the database says of itself: its schema, and how much was ever written.
struct Facts {
    schema: i64,
    written: String,
    bytes: u64,
}

#[nolog]
async fn facts(s: &Source<'_>) -> Result<Option<Facts>> {
    let mut cfg: tokio_postgres::Config = s.url.parse()?;
    cfg.password(s.password).connect_timeout(std::time::Duration::from_secs(10));
    let (c, conn) = cfg.connect(tokio_postgres::NoTls).await?;
    let task = tokio::spawn(conn);
    let read = async {
        // a hub that never started has nothing to keep; its tables are in a schema of its own
        if c.query_one("SELECT to_regnamespace('mailhub') IS NULL", &[]).await?.get::<_, bool>(0) {
            return anyhow::Ok(None);
        }
        let schema = c
            .query_opt("SELECT (v #>> '{}')::bigint FROM mailhub.hub_meta WHERE k = 'schema_version'", &[])
            .await?
            .map_or(0, |r| r.get::<_, i64>(0));
        let r = c
            .query_one(
                "SELECT coalesce(sum(n_tup_ins + n_tup_upd + n_tup_del), 0)::text, pg_database_size(current_database())::bigint FROM pg_stat_user_tables",
                &[],
            )
            .await?;
        Ok(Some(Facts { schema, written: r.get(0), bytes: r.get::<_, i64>(1) as u64 }))
    }
    .await;
    drop(c);
    task.abort();
    read
}

/// Is the database older than the bundled hub's schema?
#[nolog]
pub async fn owed(s: &Source<'_>) -> Result<bool> {
    Ok(facts(s).await?.is_some_and(|f| f.schema < HUB_SCHEMA))
}

/// Save the database when the next hub start would upgrade it. The copy's
/// path, or None when nothing had to be saved.
#[nolog]
pub async fn before_upgrade(s: &Source<'_>, dir: &Path, free: impl Fn(&Path) -> Option<u64>) -> Result<Option<PathBuf>> {
    let Some(f) = facts(s).await.context("could not read the mail hub's database")? else { return Ok(None) };
    if f.schema >= HUB_SCHEMA {
        return Ok(None);
    }
    std::fs::create_dir_all(dir).with_context(|| format!("could not make {}", dir.display()))?;
    if let Some(p) = same(dir, &f) {
        return Ok(Some(p));
    }
    if let Some(left) = free(dir) {
        let need = f.bytes.saturating_add(SPARE);
        if left < need {
            bail!("it needs {} MB of free disk space and there are {} MB", need / 1_048_576, left / 1_048_576);
        }
    }
    let name = format!("mail-hub-schema-{}-{}", f.schema, chrono::Utc::now().format("%Y%m%d-%H%M%S"));
    let (partial, file) = (dir.join(format!("{name}.partial")), dir.join(format!("{name}.dump")));
    let made = async {
        tool(s, "pg_dump", |c| {
            c.args(["--format=custom", "--no-password", "--dbname"]).arg(s.url).arg("--file").arg(&partial);
        })
        .await?;
        // readable from end to end, or it is no copy
        tool(s, "pg_restore", |c| {
            c.arg("--file").arg(if cfg!(windows) { "NUL" } else { "/dev/null" }).arg(&partial);
        })
        .await?;
        std::fs::File::options().write(true).open(&partial)?.sync_all()?;
        std::fs::write(dir.join("restore-mail-hub.ps1"), RESTORE)?;
        std::fs::rename(&partial, &file)?;
        let size = std::fs::metadata(&file)?.len();
        std::fs::write(file.with_extension("json"), json!({"schema": f.schema, "written": f.written, "bytes": size}).to_string())?;
        anyhow::Ok(())
    }
    .await;
    if let Err(e) = made {
        let _ = std::fs::remove_file(&partial);
        return Err(e);
    }
    Ok(Some(file))
}

/// The copy already made of exactly this database: a hub that then failed to
/// start does not fill the disk with one copy per start.
#[nolog]
fn same(dir: &Path, f: &Facts) -> Option<PathBuf> {
    std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "json")).find_map(|p| {
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&p).ok()?).ok()?;
        let dump = p.with_extension("dump");
        let whole = std::fs::metadata(&dump).is_ok_and(|m| Some(m.len()) == v["bytes"].as_u64());
        (whole && v["schema"] == f.schema && v["written"] == f.written).then_some(dump)
    })
}

#[nolog]
async fn tool(s: &Source<'_>, name: &str, args: impl FnOnce(&mut Command)) -> Result<()> {
    let mut c = Command::new(s.bin.join(crate::util::exe_name(name)));
    args(&mut c);
    c.env("PGPASSWORD", s.password).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped()).kill_on_drop(true);
    crate::winproc::no_window(&mut c);
    let out = c.output().await.with_context(|| format!("could not run {name}"))?;
    if !out.status.success() {
        let said = String::from_utf8_lossy(&out.stderr);
        let last = said.lines().map(str::trim).filter(|l| !l.is_empty()).next_back().unwrap_or("no reason given");
        bail!("{name} failed: {}", crate::trace::cut(last, 200));
    }
    Ok(())
}

/// A script written by an earlier version is replaced with this one, which
/// also keeps the hub's signing key (4.15.0-alpha.1 to alpha.3 did not).
#[logged]
pub fn refresh_script(dir: &Path) {
    let file = dir.join("restore-mail-hub.ps1");
    if std::fs::read_to_string(&file).is_ok_and(|have| have != RESTORE) {
        if let Err(error) = std::fs::write(&file, RESTORE) {
            tracing::warn!(%error, "the mail hub's restore script could not be brought up to date");
        }
    }
}

/// Puts a saved copy back. Beside the copies, so it is there when an earlier
/// Orgtree is installed again. It needs that Orgtree running (its PostgreSQL),
/// keeps the newer database under another name, and changes nothing until the
/// copy is loaded whole.
const RESTORE: &str = include_str!("restore-mail-hub.ps1");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[nolog]
    fn the_schema_is_the_bundled_hubs() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../mailhub/hub/migrations");
        let newest = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .filter_map(|e| e.file_name().to_string_lossy().get(..4).and_then(|n| n.parse::<i64>().ok()))
            .max();
        assert_eq!(newest, Some(HUB_SCHEMA), "a hub with a newer schema needs HUB_SCHEMA raised, or its upgrade is not saved first");
    }

    #[nolog]
    async fn db(name: &str) -> (tokio_postgres::Client, String) {
        let base = std::env::var("ORGTREE_ORGINBOX_TEST_URL").expect("explicit synthetic fixture URL");
        assert!(base.contains("host=127.0.0.1") && base.ends_with("dbname=orginbox_queue_fixture"));
        let (admin, conn) = base.parse::<tokio_postgres::Config>().unwrap().connect(tokio_postgres::NoTls).await.unwrap();
        tokio::spawn(conn);
        admin.batch_execute(&format!("DROP DATABASE IF EXISTS {name} WITH (FORCE)")).await.unwrap();
        admin.batch_execute(&format!("CREATE DATABASE {name}")).await.unwrap();
        let url = base.replace("dbname=orginbox_queue_fixture", &format!("dbname={name}"));
        let (c, conn) = url.parse::<tokio_postgres::Config>().unwrap().connect(tokio_postgres::NoTls).await.unwrap();
        tokio::spawn(conn);
        (c, url)
    }

    #[tokio::test]
    #[ignore = "requires an isolated orginbox_queue_fixture database and ORGTREE_TEST_PG_BIN"]
    #[nolog]
    async fn an_older_database_is_saved_once_whole_and_a_failed_copy_stops_the_upgrade() {
        let bin = PathBuf::from(std::env::var("ORGTREE_TEST_PG_BIN").unwrap());
        let dir = PathBuf::from(std::env::var("ORGTREE_ORGINBOX_TEST_ROOT").unwrap()).join(crate::util::uid("hub-backup"));
        let (c, url) = db("hub_backup_fixture").await;
        let s = Source { url: &url, password: "none", bin: &bin };
        let plenty = |_: &Path| Some(u64::MAX);
        // never started: nothing to save
        assert_eq!(before_upgrade(&s, &dir, plenty).await.unwrap(), None);
        c.batch_execute("CREATE SCHEMA mailhub; CREATE TABLE mailhub.hub_meta (k text PRIMARY KEY, v jsonb); CREATE TABLE mailhub.messages (n int, body text);
            INSERT INTO mailhub.hub_meta VALUES ('schema_version', '28'); INSERT INTO mailhub.messages SELECT i, 'mail ' || i FROM generate_series(1, 500) i; SELECT pg_stat_force_next_flush();")
            .await
            .unwrap();
        assert!(owed(&s).await.unwrap());
        // too little room, or no program: an error, and no half copy left
        assert!(format!("{:#}", before_upgrade(&s, &dir, |_| Some(1)).await.unwrap_err()).contains("free disk space"));
        let nowhere = Source { url: &url, password: "none", bin: &dir };
        assert!(before_upgrade(&nowhere, &dir, plenty).await.is_err());
        let files = || std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.contains("schema")).count();
        assert_eq!(files(), 0);
        let one = before_upgrade(&s, &dir, plenty).await.unwrap().unwrap();
        assert!(one.is_file() && dir.join("restore-mail-hub.ps1").is_file());
        // the same database again (its hub did not start): that copy
        assert_eq!(before_upgrade(&s, &dir, plenty).await.unwrap(), Some(one.clone()));
        // written to since: a new copy, and the first stays
        c.batch_execute("INSERT INTO mailhub.messages VALUES (501, 'later'); SELECT pg_stat_force_next_flush();").await.unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
        let two = before_upgrade(&s, &dir, plenty).await.unwrap().unwrap();
        assert!(two != one && one.is_file());
        // a script from an earlier version is replaced, and none is made where there are no copies
        let script = dir.join("restore-mail-hub.ps1");
        std::fs::write(&script, "older").unwrap();
        refresh_script(&dir);
        assert_eq!(std::fs::read_to_string(&script).unwrap(), RESTORE);
        refresh_script(&dir.join("none"));
        assert!(!dir.join("none").exists());
        // upgraded: nothing more to save
        c.batch_execute("UPDATE mailhub.hub_meta SET v = '36'").await.unwrap();
        assert!(!owed(&s).await.unwrap());
        assert_eq!(before_upgrade(&s, &dir, plenty).await.unwrap(), None);
    }
}
