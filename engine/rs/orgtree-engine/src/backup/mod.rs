//! Backups of the whole data folder while Orgtree and its agents keep working
//! (docs/rust-engine/backups.md). This file makes one backup; `helper` talks
//! to the program that reads and stores, `database` copies the running
//! cluster, `before_update` is the quick copy that undoes an update, and
//! `restore` brings a backup back. `service` is what the user and the agents see.
//!
//! The database is saved first and the folders after it: a file the database
//! speaks of is then in the backup too.
pub mod before_update;
pub mod cli;
pub mod database;
mod disks;
pub mod helper;
pub mod key;
mod left_out;
pub mod restore;
pub mod service;
#[cfg(test)]
mod cluster_tests;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use chrono::{DateTime, Datelike, Local, Utc};
use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;

/// In the data folder, but no part of a backup: made again by Orgtree, only
/// useful to it while it runs, or a backup itself.
const NOT_SAVED: &[&str] = &[
    crate::temp_folders::TRASH, crate::storage::FILE, "shared-skills", "diagnostics", "host-logs", "crash_reports", "credential-adapters", ".import-staging", "import-jobs",
    "pg/cluster/data", "pg/cluster/log", "pg/before-update", "pg/replaced", "backup-restored.json", "profiles/opencode-discovery",
    // tells two installations apart, so a restored one makes its own (install_id.rs)
    "install.json",
    ".port", ".desktop-engine.lock", "engine-attach.json", "boot-host.lock", "core-handover.lock", "mailhub/hub.pid", "mailhub/hub.log", "mailhub/hub.log.1",
];
/// in `<data>/pg`, by the start of their names: databases that wait for the next start or that a crash left. Restored
/// with the order beside them, one would take the place of the restored database.
const NOT_SAVED_PG: &[&str] = &["restored-", "restoring-", "swap."];
/// named in the summary; more than this and only their number is
const NAMED_PROBLEMS: usize = 200;

pub struct Plan {
    pub data_root: PathBuf,
    /// the cluster's own files
    pub cluster_data: PathBuf,
    /// any database of the cluster
    pub db: tokio_postgres::Config,
    pub run: String,
    /// one installation's backups, also after it was brought back
    pub series: String,
    /// "schedule", "user" or an agent's `org/name`
    pub by: String,
    /// organizations whose folders and conversations are not saved, by their folder's name
    pub left_out: BTreeSet<String>,
    /// their agents' conversations, as names in the backup
    pub left_out_files: Vec<String>,
    /// made by hand without an organization that the nightly one has: it stands in for no day's backup
    pub partial: bool,
}

fn part(name: &str, run: &str, src: &Path, at: &str, exclude: &[String]) -> Value {
    json!({"cmd": "part", "name": name, "run": run, "roots": [{"src": src, "as": at}], "exclude": exclude, "skip_regenerable": true})
}

/// The folders under scratch and workspaces: each organization's own, and any
/// other there (a deleted organization's, a stray one). In a settled order.
fn org_folders(data: &Path) -> BTreeSet<String> {
    ["scratch", "workspaces"].iter().flat_map(|d| std::fs::read_dir(data.join(d)).into_iter().flatten().flatten())
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).map(|e| e.file_name().to_string_lossy().into_owned()).collect()
}

/// Saves everything. `progress` gets the part's name with the helper's own
/// numbers. The summary it returns is what the backup will say of itself; it
/// is one only once it was checked and `finish` was called.
#[logged]
pub async fn make(plan: &Plan, h: &mut helper::Helper, stop: &CancellationToken, progress: &mut (dyn FnMut(&Value) + Send)) -> Result<Value> {
    let started = Utc::now();
    let mut parts = vec![];
    let mut problems = vec![];
    let mut run_part = async |h: &mut helper::Helper, cmd: Value| -> Result<()> {
        let name = cmd["name"].as_str().unwrap_or_default().to_string();
        progress(&json!({"part": name, "files": 0, "bytes": 0}));
        let mut done = h.call(cmd, &mut |v| {
            let mut v = v.clone();
            v["part"] = json!(name);
            progress(&v);
        }).await.with_context(|| format!("saving {name}"))?;
        let found = done["problems"].as_array().cloned().unwrap_or_default();
        // one file short, and the restored database is damaged or does not start
        if let Some(p) = found.first().filter(|_| name.starts_with("database")) {
            anyhow::bail!("the database could not be saved: {} ({})", p["path"].as_str().unwrap_or_default(), p["why"].as_str().unwrap_or_default());
        }
        done["problems"] = json!(found.len());
        problems.extend(found);
        parts.push(done);
        Ok(())
    };

    let mode = database::begin(&plan.db).await?;
    run_part(h, database::files_part(&plan.run, &plan.cluster_data)).await?;
    let log = mode.end(&plan.run, &plan.cluster_data).await?;
    run_part(h, log).await?;
    drop(mode);

    let names = |l: &[&str]| l.iter().map(|n| format!("data/{n}")).collect::<Vec<_>>();
    let mut settings = names(NOT_SAVED);
    settings.extend(names(&["scratch", "workspaces", "profiles"]));
    settings.extend(std::fs::read_dir(plan.data_root.join("pg")).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| NOT_SAVED_PG.iter().any(|p| n.starts_with(p))).map(|n| format!("data/pg/{n}")));
    run_part(h, part("settings", &plan.run, &plan.data_root, "data", &settings)).await?;
    let mut profiles = names(NOT_SAVED);
    profiles.extend(plan.left_out_files.iter().cloned());
    run_part(h, part("sign-ins", &plan.run, &plan.data_root.join("profiles"), "data/profiles", &profiles)).await?;
    let (mut saved, mut left) = (vec![], vec![]);
    for org in org_folders(&plan.data_root) {
        if plan.left_out.contains(&org) {
            left.push(org);
            continue;
        }
        let roots: Vec<Value> = ["scratch", "workspaces"].iter().map(|d| json!({"src": plan.data_root.join(d).join(&org), "as": format!("data/{d}/{org}")})).collect();
        let scratch = plan.data_root.join("scratch").join(&org);
        let temps: Vec<String> = crate::temp_folders::of_org(&scratch).iter().filter_map(|t| t.strip_prefix(&scratch).ok())
            .map(|t| format!("data/scratch/{org}/{}", t.to_string_lossy().replace('\\', "/"))).collect();
        run_part(h, json!({"cmd": "part", "name": format!("org {org}"), "run": plan.run, "roots": roots, "exclude": temps, "skip_regenerable": true})).await?;
        saved.push(org);
    }

    let sum = |k: &str| parts.iter().filter_map(|p| p[k].as_u64()).sum::<u64>();
    let info = json!({
        "format": 1, "run": plan.run, "by": plan.by, "started": crate::util::iso(started), "ended": crate::util::now_iso(),
        "version": env!("CARGO_PKG_VERSION"), "migration": crate::migrate::MIGRATIONS.last().map(|m| m.0), "hub_schema": crate::hub_backup::HUB_SCHEMA,
        "os": std::env::consts::OS, "series": plan.series, "data_root": plan.data_root, "orgs": saved, "left_out": left, "partial": plan.partial,
        "files": sum("files"), "bytes": sum("bytes"), "stored": sum("stored"),
        "problem_count": problems.len(), "problems": problems.iter().take(NAMED_PROBLEMS).collect::<Vec<_>>(), "parts": parts,
    });
    if stop.is_cancelled() {
        anyhow::bail!("stopped");
    }
    Ok(info)
}

/// From here on it is a backup.
#[logged]
pub async fn finish(h: &mut helper::Helper, info: &Value) -> Result<()> {
    h.call(json!({"cmd": "finish", "run": info["run"], "info": info}), &mut |_| {}).await?;
    Ok(())
}

/// The runs to keep of `have`: the last `daily` days' newest and the last
/// `weekly` weeks' newest, in local time, and always the newest two.
#[logged]
pub fn keep(have: &[(String, DateTime<Utc>)], daily: usize, weekly: usize) -> BTreeSet<String> {
    let mut sorted: Vec<_> = have.iter().collect();
    sorted.sort_by(|a, b| b.1.cmp(&a.1));
    let mut kept: BTreeSet<String> = sorted.iter().take(2).map(|r| r.0.clone()).collect();
    let mut newest_of = |n: usize, period: &dyn Fn(DateTime<Local>) -> (i32, u32)| {
        let mut seen = vec![];
        for (run, at) in &sorted {
            let p = period(at.with_timezone(&Local));
            if !seen.contains(&p) {
                if seen.len() == n {
                    break;
                }
                seen.push(p);
                kept.insert(run.clone());
            }
        }
    };
    newest_of(daily, &|t| (t.year(), t.ordinal()));
    newest_of(weekly, &|t| (t.iso_week().year(), t.iso_week().week()));
    kept
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Duration, TimeZone};

    #[test]
    fn seven_days_and_four_weeks_are_kept() {
        let noon = Local.with_ymd_and_hms(2026, 12, 30, 12, 0, 0).unwrap().with_timezone(&Utc);
        let have: Vec<_> = (0..60).map(|d| (format!("r{d:02}"), noon - Duration::days(d))).collect();
        let k = keep(&have, 7, 4);
        for d in 0..7 {
            assert!(k.contains(&format!("r{d:02}")), "day {d}");
        }
        // Wednesday: the newest of the weeks before are Sundays 3, 10 and 17 days ago
        assert_eq!(k.iter().skip(7).cloned().collect::<Vec<_>>(), ["r10", "r17"]);
        assert_eq!(keep(&have, 0, 0).len(), 2);
        // several on one day: the last one of that day
        let two = [("a".to_string(), noon), ("b".to_string(), noon - Duration::hours(1)), ("c".to_string(), noon - Duration::hours(2))];
        assert_eq!(keep(&two, 7, 4).into_iter().collect::<Vec<_>>(), ["a", "b"]);
    }
}
