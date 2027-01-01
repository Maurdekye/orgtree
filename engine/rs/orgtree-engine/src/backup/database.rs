//! A copy of the running PostgreSQL cluster, by PostgreSQL's own low-level
//! procedure: its files are read while it works, between `pg_backup_start` and
//! `pg_backup_stop`, and the log written meanwhile is added. Restored, the
//! cluster repairs itself to one moment, for the engine's database and the
//! hosted hub's alike.
//!
//! `pg_basebackup` would do the same, but on Windows it damages what it writes
//! to a pipe (measured 2026-12-29, PostgreSQL 18.6).
use std::path::Path;

use anyhow::{bail, Context, Result};
use serde_json::{json, Value};
use tokio_postgres::{Client, Config, NoTls};

/// the cluster's name in a backup
pub const NAME: &str = "data/pg/cluster/data";
/// PostgreSQL makes the contents again (its manual, "Making a Base Backup Using the Low Level API")
const EMPTY: &[&str] = &["pg_wal", "pg_replslot", "pg_stat_tmp", "pg_subtrans", "pg_notify", "pg_serial", "pg_snapshots", "pg_dynshmem", "base/pgsql_tmp"];
const LEFT_OUT: &[&str] = &["postmaster.pid", "postmaster.opts"];

/// PostgreSQL in backup mode. It ends with this connection, so a failed run leaves nothing behind.
pub struct BackupMode {
    client: Client,
    conn: tokio::task::JoinHandle<()>,
    first_log: String,
}

impl Drop for BackupMode {
    fn drop(&mut self) {
        self.conn.abort();
    }
}

#[logged]
pub async fn begin(cfg: &Config) -> Result<BackupMode> {
    let (client, conn) = cfg.connect(NoTls).await.context("could not reach the database")?;
    let conn = tokio::spawn(async move {
        let _ = conn.await;
    });
    // the slot keeps the log files until they are saved; it goes with the connection
    let slot = format!("orgtree_backup_{}", crate::util::random_hex(4));
    client.query_one("SELECT pg_create_physical_replication_slot($1, true, true)::text", &[&slot]).await.context("the database could not keep its log for the backup")?;
    let first_log: String = client.query_one("SELECT pg_walfile_name(pg_backup_start('orgtree', true))", &[]).await.context("the database did not start its backup")?.get(0);
    Ok(BackupMode { client, conn, first_log })
}

/// The part that holds the cluster's files, for the helper.
#[logged]
pub fn files_part(run: &str, data_dir: &Path) -> Value {
    let under = |l: &[&str]| l.iter().map(|n| format!("{NAME}/{n}")).collect::<Vec<_>>();
    json!({"cmd": "part", "name": "database", "run": run, "database": true, "roots": [{"src": data_dir, "as": NAME}], "empty": under(EMPTY), "exclude": under(LEFT_OUT)})
}

#[logged]
impl BackupMode {
    /// Ends backup mode. The part to save next: without it the copy cannot be used.
    pub async fn end(&self, run: &str, data_dir: &Path) -> Result<Value> {
        let row = self.client.query_one("SELECT pg_walfile_name(lsn), labelfile FROM pg_backup_stop(false)", &[]).await.context("the database did not end its backup")?;
        let (last_log, label): (String, String) = (row.get(0), row.get(1));
        let dir = data_dir.join("pg_wal");
        let mut roots = vec![];
        for f in log_files(&self.first_log, &last_log)? {
            let src = dir.join(&f);
            if !src.is_file() {
                bail!("the database's log {f} is already gone");
            }
            roots.push(json!({"src": src, "as": format!("{NAME}/pg_wal/{f}")}));
        }
        for e in std::fs::read_dir(&dir)?.flatten() {
            let f = e.file_name().to_string_lossy().into_owned();
            if f.ends_with(".history") {
                roots.push(json!({"src": e.path(), "as": format!("{NAME}/pg_wal/{f}")}));
            }
        }
        Ok(json!({"cmd": "part", "name": "database-log", "run": run, "database": true, "roots": roots, "texts": [{"as": format!("{NAME}/backup_label"), "text": label}]}))
    }
}

/// Every 16 MB log file from `first` to `last`: 8 hex digits each of timeline, log and segment.
#[logged]
fn log_files(first: &str, last: &str) -> Result<Vec<String>> {
    let read = |s: &str| -> Option<(u32, u64)> {
        if s.len() != 24 {
            return None;
        }
        let part = |r: std::ops::Range<usize>| u32::from_str_radix(s.get(r)?, 16).ok();
        Some((part(0..8)?, u64::from(part(8..16)?) * 256 + u64::from(part(16..24)?)))
    };
    let (Some((t, a)), Some((t2, b))) = (read(first), read(last)) else { bail!("unexpected log file names {first}, {last}") };
    if t != t2 || b < a || b - a > 100_000 {
        bail!("the database's log changed during the backup ({first} to {last})");
    }
    Ok((a..=b).map(|n| format!("{t:08X}{:08X}{:08X}", n / 256, n % 256)).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn log_files_run_over_the_end_of_a_log() {
        assert_eq!(
            log_files("0000000100000001000000FE", "000000010000000200000001").unwrap(),
            ["0000000100000001000000FE", "0000000100000001000000FF", "000000010000000200000000", "000000010000000200000001"]
        );
        assert!(log_files("000000010000000200000001", "000000010000000200000000").is_err());
        assert!(log_files("000000010000000200000001", "000000020000000200000001").is_err());
    }
}
