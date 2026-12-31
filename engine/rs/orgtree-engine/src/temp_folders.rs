//! The `temp` folder in every agent's working folder, every team's and project's folder and the organization's shared
//! folder (docket orgtree-a-built-in-temp-folder-in-every-agent-s-f; docs/rust-engine/temp-folders.md).
//!
//! The name and the place alone decide, whoever made it and when (USER 2026-12-31 14:48:46Z mde0aee2a55dc): directly in
//! one of those folders, `temp` is the temp folder. Further down, for example in a project, it is an ordinary one.
//!
//! Deleting is a move into `<data>/temp-trash` first, which takes a moment whatever is inside, and the slow part goes
//! on in the background. A link is never followed: not one in the place of the folder or above it, and one inside is
//! removed itself. What a program holds open stays, and for a retired agent it is tried again.
use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use tokio_postgres::GenericClient;

use crate::config::TEAMS_DIR;
use crate::engine::Engine;
use crate::http::scratch_files::is_link;

pub const NAME: &str = "temp";
/// under the data folder; not in a backup
pub const TRASH: &str = "temp-trash";
/// beside a folder on another disk than the data. Exports leave names that start like this out.
const TRASH_BESIDE: &str = ".orgtree-temp-trash";
/// in `ot.kv`, with the agent's id: retired since this version, and its temp folder is not deleted yet
const DUE: &str = "temp_folder_due:";
const RETRY: Duration = Duration::from_secs(60 * 60);
/// a program that ends with its agent lets go within this time
const SOON: Duration = Duration::from_secs(60);

/// Whether this name, directly in one of the folders, is the temp folder.
#[nolog]
pub fn is_name(name: &str) -> bool {
    if cfg!(windows) { name.eq_ignore_ascii_case(NAME) } else { name == NAME }
}

/// The temp folders of one organization, by the scratch root it has now, as they are on the disk; and what lies beside
/// one to be deleted.
#[nolog]
pub fn of_org(scratch_root: &Path) -> Vec<PathBuf> {
    let inside = |dir: &Path| std::fs::read_dir(dir).into_iter().flatten().flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).map(|e| e.path()).collect::<Vec<_>>();
    let mut out = vec![];
    for folder in inside(scratch_root) {
        let folders = if folder.file_name() == Some(TEAMS_DIR.as_ref()) { inside(&folder) } else { vec![folder] };
        for f in folders {
            // with its own spelling, and also when it is a link
            out.extend(std::fs::read_dir(f).into_iter().flatten().flatten()
                .filter(|e| { let n = e.file_name(); is_name(&n.to_string_lossy()) || n == TRASH_BESIDE }).filter(|e| e.file_type().is_ok_and(|t| !t.is_file())).map(|e| e.path()));
        }
    }
    out
}

/// Whether `folder` is what it says: itself no link and, below the data folder, nothing above it either.
#[nolog]
fn plain(data: &Path, folder: &Path) -> bool {
    if crate::domain::scope::path_within(&folder.to_string_lossy(), &data.to_string_lossy()) {
        return crate::http::scratch_files::unlinked_root(data, data, folder).is_ok();
    }
    // the folder of an agent from an older version lies where its user put it
    std::fs::symlink_metadata(folder).is_ok_and(|m| m.is_dir() && !is_link(&m))
}

/// Makes `temp` in `folder` when nothing of that name is there. Nothing here stops an agent from starting.
#[nolog]
pub fn make(data: &Path, folder: &Path) {
    let temp = folder.join(NAME);
    if std::fs::symlink_metadata(&temp).is_err_and(|e| e.kind() == io::ErrorKind::NotFound) && plain(data, folder) {
        if let Err(e) = std::fs::create_dir(&temp) {
            tracing::warn!(folder = %temp.display(), error = %e, "a temp folder could not be made");
        }
    }
}

/// These agents are being retired. With the retirement's own transaction, so that it is not forgotten.
#[logged]
pub async fn due(tx: &(impl GenericClient + Sync), agents: &[i64]) -> Result<()> {
    tx.execute(
        "INSERT INTO ot.kv (key, value) SELECT $2::text || id, 'true'::jsonb FROM ot.agents WHERE id = ANY($1) AND kind <> 'project' ON CONFLICT (key) DO NOTHING",
        &[&agents, &DUE]).await?;
    Ok(())
}

/// Moves `from` into `to`, or as much of it as nobody holds open. The answer: how many files stayed.
/// `Err` only when the two are on different disks.
#[nolog]
fn aside(from: &Path, to: &Path, depth: usize) -> io::Result<u64> {
    let m = match std::fs::symlink_metadata(from) {
        Ok(m) => m,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(0),
        Err(_) => return Ok(1),
    };
    match std::fs::rename(from, to.join(uuid::Uuid::new_v4().simple().to_string())) {
        Ok(()) => return Ok(0),
        Err(e) if e.kind() == io::ErrorKind::NotFound && std::fs::symlink_metadata(from).is_err() => return Ok(0),
        Err(e) if e.kind() == io::ErrorKind::CrossesDevices => return Err(e),
        Err(_) => {}
    }
    if !m.is_dir() || is_link(&m) || depth > 200 {
        return Ok(1);
    }
    let left = inside_aside(from, to, depth + 1)?;
    // nothing in it any more, but the folder itself is held: it counts
    Ok(if std::fs::remove_dir(from).is_ok() { left } else { left.max(1) })
}

#[nolog]
fn inside_aside(dir: &Path, to: &Path, depth: usize) -> io::Result<u64> {
    let mut left = 0;
    let Ok(list) = std::fs::read_dir(dir) else { return Ok(1) };
    for e in list.flatten() {
        left += aside(&e.path(), to, depth)?;
    }
    Ok(left)
}

/// A folder of its own in the trash. `None`: not even that can be made, or a link stands there.
#[nolog]
fn bin(trash: &Path) -> Option<PathBuf> {
    // `wipe` takes an empty trash folder away, also between two steps of this
    for _ in 0..20 {
        match std::fs::symlink_metadata(trash) {
            Ok(m) if is_link(&m) || !m.is_dir() => return None,
            Ok(_) => {}
            Err(_) => { let _ = std::fs::create_dir(trash); }
        }
        let dir = trash.join(uuid::Uuid::new_v4().simple().to_string());
        if std::fs::create_dir(&dir).is_ok() {
            return Some(dir);
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    None
}

/// What a deletion did.
#[derive(Clone, Debug, Default)]
pub struct Gone {
    /// where the files are now, until `wipe_soon` gets it
    pub trash: Option<PathBuf>,
    /// files that stayed: a program holds them open
    pub left: u64,
    /// nothing was touched, because this is no plain folder
    pub refused: bool,
}

/// Takes `temp` away (`keep`: only what is in it). Blocking, and quick: it only moves.
#[nolog]
pub fn take(data: &Path, temp: &Path, keep: bool) -> Gone {
    // nothing there, or a file of that name, which is an ordinary one
    if std::fs::symlink_metadata(temp).map_or_else(|e| e.kind() == io::ErrorKind::NotFound, |m| m.is_file() && !is_link(&m)) {
        return Gone::default();
    }
    if !temp.file_name().is_some_and(|n| is_name(&n.to_string_lossy())) || !plain(data, temp) {
        tracing::warn!(folder = %temp.display(), "a temp folder is a link or lies behind one: nothing was deleted");
        return Gone { refused: true, ..Gone::default() };
    }
    let trashes = [Some(data.join(TRASH)), temp.parent().map(|p| p.join(TRASH_BESIDE))];
    for trash in trashes.iter().flatten() {
        let Some(to) = bin(trash) else { continue };
        match if keep { inside_aside(temp, &to, 0) } else { aside(temp, &to, 0) } {
            Ok(left) => return Gone { trash: Some(to), left, refused: false },
            Err(_) => {
                let _ = std::fs::remove_dir(&to);
            }
        }
    }
    Gone { left: 1, ..Gone::default() }
}

/// Deletes one folder of a trash. Blocking, and slow for a large one. `remove_dir_all` removes links and does not follow
/// them.
#[nolog]
fn wipe(bin: &Path) {
    let trash = bin.parent().filter(|t| std::fs::symlink_metadata(t).is_ok_and(|m| m.is_dir() && !is_link(&m)));
    let Some(trash) = trash else { return };
    let _ = std::fs::remove_dir_all(bin);
    // only when nothing else is in it
    let _ = std::fs::remove_dir(trash);
}

/// one large deletion at a time
static WIPING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Deletes what `take` moved away, one after the other.
#[logged]
pub fn wipe_soon(bins: Vec<PathBuf>) {
    if bins.is_empty() {
        return;
    }
    tokio::spawn(async move {
        let _one = WIPING.lock().await;
        let _ = tokio::task::spawn_blocking(move || bins.iter().for_each(|b| wipe(b))).await;
    });
}

/// What a crash or a program that held a file open left in the trash folders, when it lies there for `age`: another
/// call may be filling or counting a younger one.
#[logged]
async fn leftovers(engine: &Arc<Engine>, age: Duration) -> Result<()> {
    let client = engine.conn().await?;
    let stored: Vec<PathBuf> = client.query("SELECT DISTINCT scratch_dir FROM ot.agents WHERE scratch_dir IS NOT NULL", &[]).await?.iter().map(|r| PathBuf::from(r.get::<_, String>(0))).collect();
    drop(client);
    let data = engine.cfg.data_root.clone();
    let _one = WIPING.lock().await;
    tokio::task::spawn_blocking(move || {
        let mut trashes = vec![data.join(TRASH)];
        trashes.extend(stored.iter().map(|d| d.join(TRASH_BESIDE)));
        for org in std::fs::read_dir(data.join("scratch")).into_iter().flatten().flatten() {
            trashes.extend(of_org(&org.path()).into_iter().filter(|p| p.file_name() == Some(TRASH_BESIDE.as_ref())));
        }
        for t in trashes {
            if !std::fs::symlink_metadata(&t).is_ok_and(|m| m.is_dir() && !is_link(&m)) {
                continue;
            }
            for bin in std::fs::read_dir(&t).into_iter().flatten().flatten() {
                if bin.metadata().and_then(|m| m.modified()).is_ok_and(|at| at.elapsed().unwrap_or_default() >= age) {
                    wipe(&bin.path());
                }
            }
        }
    }).await?;
    Ok(())
}

#[nolog]
fn same(a: &Path, b: &Path) -> bool {
    let (a, b) = (a.to_string_lossy(), b.to_string_lossy());
    crate::domain::scope::path_within(&a, &b) && crate::domain::scope::path_within(&b, &a)
}

/// Deletes the temp folders of the agents that were retired. The answer: how many files are still held open.
#[logged]
pub async fn sweep(engine: &Arc<Engine>) -> Result<u64> {
    let mut client = engine.conn().await?;
    let ids: Vec<i64> = client.query("SELECT substr(key, $2)::bigint FROM ot.kv WHERE starts_with(key, $1)", &[&DUE, &(DUE.len() as i32 + 1)]).await?.iter().map(|r| r.get(0)).collect();
    let (mut left, mut bins) = (0, vec![]);
    for id in ids {
        let tx = client.transaction().await?;
        // held until the files are moved, so that a rehire waits for it and then finds its new folder untouched
        let row = tx.query_opt("SELECT a.state, a.scratch_dir, a.name, a.org_id, o.state = 'active', o.slug FROM ot.agents a JOIN ot.orgs o ON o.id = a.org_id WHERE a.id = $1 FOR UPDATE OF a", &[&id]).await?;
        let mut stays = 0;
        // a deleted organization's went with it, and another may have its name now
        if let Some(r) = row.filter(|r| r.get::<_, &str>(0) != "live" && r.get(4)) {
            let scratch = engine.cfg.scratch_root(r.get(5));
            let folder = |stored: Option<String>, name: &str| stored.map_or_else(|| scratch.join(name), PathBuf::from);
            let dir = folder(r.get(1), r.get(2));
            // the name of a deleted or renamed agent can be taken again, and with it the folder
            let taken = tx.query("SELECT scratch_dir, name FROM ot.agents WHERE org_id = $1 AND state = 'live' AND kind <> 'project'", &[&r.get::<_, i64>(3)]).await?
                .iter().any(|o| same(&folder(o.get(0), o.get(1)), &dir));
            if !taken {
                let (data, temp) = (engine.cfg.data_root.clone(), dir.join(NAME));
                let gone = tokio::task::spawn_blocking(move || take(&data, &temp, false)).await?;
                stays = gone.left;
                bins.extend(gone.trash);
            }
        }
        left += stays;
        if stays == 0 {
            tx.execute("DELETE FROM ot.kv WHERE key = $1", &[&format!("{DUE}{id}")]).await?;
        }
        tx.commit().await?;
    }
    wipe_soon(bins);
    Ok(left)
}

/// After a retirement: now, and once more when the agent's programs have ended.
#[logged]
pub fn sweep_soon(engine: &Arc<Engine>) {
    let engine = engine.clone();
    tokio::spawn(async move {
        if swept(&engine).await > 0 {
            tokio::time::sleep(SOON).await;
            swept(&engine).await;
        }
    });
}

#[logged]
async fn swept(engine: &Arc<Engine>) -> u64 {
    match sweep(engine).await {
        Ok(0) => 0,
        Ok(n) => {
            tracing::info!(files = n, "temp files of retired agents are still in use; they are deleted later");
            n
        }
        Err(e) => {
            tracing::warn!(error = %format!("{e:#}"), "the temp folders of retired agents could not be deleted");
            1
        }
    }
}

/// At the engine's start and then every hour.
#[logged]
pub fn start(engine: &Arc<Engine>) {
    let engine = engine.clone();
    tokio::spawn(async move {
        let mut age = Duration::ZERO;
        loop {
            if let Err(e) = leftovers(&engine, age).await {
                tracing::warn!(error = %format!("{e:#}"), "old temp files could not be deleted");
            }
            age = RETRY;
            swept(&engine).await;
            tokio::select! {
                () = engine.shutdown.cancelled() => return,
                () = tokio::time::sleep(RETRY) => {}
            }
        }
    });
}

/// Deletes those of a deleted organization, once its folders lie in `trash` (`orgops::delete`).
#[logged]
pub async fn org_deleted(engine: &Arc<Engine>, org: i64, slug: &str, trash: &Path) -> Result<()> {
    let client = engine.conn().await?;
    let data = engine.cfg.data_root.clone();
    // folders outside the data are not moved with the organization
    let beside: Vec<PathBuf> = client.query("SELECT scratch_dir FROM ot.agents WHERE org_id = $1 AND scratch_dir IS NOT NULL AND kind <> 'project'", &[&org]).await?
        .iter().map(|r| PathBuf::from(r.get::<_, String>(0)).join(NAME)).filter(|p| !p.starts_with(&data)).collect();
    // when they would not move, they are still in the old place; else another organization may have that name by now
    let moved = trash.join("scratch");
    let root = if moved.is_dir() { moved } else { engine.cfg.scratch_root(slug) };
    let bins = tokio::task::spawn_blocking(move || {
        of_org(&root).into_iter().filter(|t| t.file_name() != Some(TRASH_BESIDE.as_ref())).chain(beside).filter_map(|temp| take(&data, &temp, false).trash).collect()
    }).await?;
    wipe_soon(bins);
    Ok(())
}

/// One emptied folder.
#[derive(Clone, Copy, Debug, Default)]
pub struct Emptied {
    pub freed: crate::storage::Size,
    pub left: u64,
    pub refused: bool,
}

/// Empties these folders, each once; they stay. `until`: how long what they held may be counted.
#[logged]
pub async fn empty(engine: &Arc<Engine>, folders: Vec<PathBuf>, until: std::time::Instant) -> Result<HashMap<PathBuf, Emptied>> {
    let data = engine.cfg.data_root.clone();
    let (out, bins) = tokio::task::spawn_blocking(move || {
        let mut seen = HashSet::new();
        let gone: Vec<(PathBuf, Gone)> = folders.into_iter().filter(|p| seen.insert(p.clone())).map(|p| { let g = take(&data, &p, true); (p, g) }).collect();
        let bins: Vec<PathBuf> = gone.iter().filter_map(|(_, g)| g.trash.clone()).collect();
        let out = gone.into_iter().map(|(p, g)| {
            let freed = g.trash.map(|t| crate::storage::measure(&t, &HashSet::new(), Some(until))).unwrap_or_default();
            (p, Emptied { freed, left: g.left, refused: g.refused })
        }).collect();
        (out, bins)
    }).await?;
    wipe_soon(bins);
    Ok(out)
}

/// Tells an agent that somebody emptied its temp folder, without waking it: it may look for what is missing.
#[logged]
pub async fn tell(engine: &Arc<Engine>, org: i64, agent: i64, by: &str, whose: &str, freed: &str) {
    let text = format!("{by} emptied the temp folder in {whose} at {} ({freed} freed). Build caches and logs that were there have to be made again.", crate::util::now_iso());
    if let Err(error) = crate::domain::mail::system_event(engine, org, agent, &text, true, None).await {
        tracing::warn!(agent, error = %format!("{error:#}"), "the notice about an emptied temp folder could not be sent");
    }
}

#[cfg(test)]
mod db_tests;
#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// a link to a folder, as an agent could make one without special rights
    pub(crate) fn link(to: &Path, at: &Path) {
        #[cfg(windows)]
        {
            // `cmd` takes a forward slash for an option
            let [at, to] = [at, to].map(|p| p.to_string_lossy().replace('/', "\\"));
            assert!(std::process::Command::new("cmd").args(["/c", "mklink", "/J", &at, &to]).output().unwrap().status.success());
        }
        #[cfg(not(windows))]
        std::os::unix::fs::symlink(to, at).unwrap();
    }

    struct Data(PathBuf);
    impl Drop for Data {
        fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
    }
    /// `<data>/scratch/org/ann`, made; and a folder that nothing may touch
    fn data() -> (Data, PathBuf, PathBuf) {
        let t = std::env::temp_dir().join(crate::util::uid("temps"));
        std::fs::create_dir_all(&t).unwrap();
        let t = crate::config::strip_verbatim(&std::fs::canonicalize(t).unwrap());
        let (ann, precious) = (t.join("scratch/org/ann"), t.join("precious"));
        std::fs::create_dir_all(&ann).unwrap();
        std::fs::create_dir_all(&precious).unwrap();
        std::fs::write(precious.join("keep"), "x").unwrap();
        (Data(t), ann, precious)
    }

    #[test]
    fn it_is_made_once_and_a_link_or_file_in_its_place_is_left_alone() {
        let (d, ann, precious) = data();
        make(&d.0, &ann);
        assert!(ann.join(NAME).is_dir());
        std::fs::write(ann.join("temp/mine"), "x").unwrap();
        make(&d.0, &ann);
        assert!(ann.join("temp/mine").exists());
        let bob = d.0.join("scratch/org/bob");
        link(&precious, &bob);
        make(&d.0, &bob);
        assert!(!precious.join(NAME).exists(), "not through a link");
        make(&d.0, &d.0.join("scratch/org/nobody"));
        assert!(!d.0.join("scratch/org/nobody").exists());
    }

    #[test]
    fn only_the_top_level_of_the_right_folders_counts() {
        let (d, ann, precious) = data();
        let org = d.0.join("scratch/org");
        for p in ["ann/temp/x", "ann/project/temp", "_shared/temp", "_teams/7/temp", "_teams/8/other/temp", "_teams/temp", "temp/inner"] {
            std::fs::create_dir_all(org.join(p)).unwrap();
        }
        std::fs::create_dir(org.join("bob")).unwrap();
        std::fs::write(org.join("bob/temp"), "a file").unwrap();
        std::fs::create_dir(org.join("eve")).unwrap();
        link(&precious, &org.join("eve/temp"));
        let mut got: Vec<String> = of_org(&org).iter().map(|p| p.strip_prefix(&org).unwrap().to_string_lossy().replace('\\', "/")).collect();
        got.sort();
        assert_eq!(got, ["_shared/temp", "_teams/7/temp", "ann/temp", "eve/temp"]);
        assert!(ann.exists() && is_name(NAME) && !is_name("tmp") && is_name("Temp") == cfg!(windows));
    }

    #[test]
    fn a_link_inside_goes_and_what_it_points_to_stays() {
        let (d, ann, precious) = data();
        let temp = ann.join(NAME);
        std::fs::create_dir_all(temp.join("cache/deep")).unwrap();
        std::fs::write(temp.join("cache/deep/f"), "x").unwrap();
        let mut ro = std::fs::metadata(temp.join("cache/deep/f")).unwrap().permissions();
        ro.set_readonly(true);
        std::fs::set_permissions(temp.join("cache/deep/f"), ro).unwrap();
        link(&precious, &temp.join("cache/out"));
        std::fs::write(ann.join("notes"), "x").unwrap();
        let g = take(&d.0, &temp, false);
        assert_eq!((g.left, g.refused), (0, false));
        assert!(!temp.exists() && ann.join("notes").exists());
        wipe(&g.trash.unwrap());
        assert!(!d.0.join(TRASH).exists(), "read-only files go too");
        assert!(precious.join("keep").exists());
    }

    #[test]
    fn a_link_in_its_place_or_above_it_stops_everything() {
        let (d, ann, precious) = data();
        std::fs::create_dir(precious.join(NAME)).unwrap();
        std::fs::write(precious.join("temp/keep"), "x").unwrap();
        link(&precious, &ann.join(NAME));
        assert!(take(&d.0, &ann.join(NAME), false).refused && take(&d.0, &ann.join(NAME), true).refused);
        let bob = d.0.join("scratch/org/bob");
        link(&precious, &bob);
        assert!(take(&d.0, &bob.join(NAME), false).refused);
        assert!(take(&d.0, &precious, false).refused, "nothing else is ever taken");
        assert!(precious.join("temp/keep").exists() && precious.join("keep").exists() && !d.0.join(TRASH).exists());
        // nor is one followed in the place of the trash
        std::fs::create_dir(d.0.join("scratch/org/eve")).unwrap();
        std::fs::create_dir(d.0.join("scratch/org/eve/temp")).unwrap();
        link(&precious, &d.0.join(TRASH));
        let g = take(&d.0, &d.0.join("scratch/org/eve/temp"), false);
        assert_eq!(g.left, 0, "the one beside it is used");
        assert!(g.trash.as_ref().unwrap().starts_with(d.0.join("scratch/org/eve").join(TRASH_BESIDE)));
        assert_eq!(of_org(&d.0.join("scratch/org")).iter().filter(|p| p.ends_with(TRASH_BESIDE)).count(), 1, "not in a backup either");
        wipe(&g.trash.unwrap());
        assert!(!d.0.join("scratch/org/eve").join(TRASH_BESIDE).exists());
        wipe(&d.0.join(TRASH).join("keep"));
        assert!(precious.join("keep").exists());
    }

    #[test]
    fn emptying_keeps_the_folder_and_one_that_is_gone_is_fine() {
        let (d, ann, _) = data();
        let temp = ann.join(NAME);
        assert_eq!(take(&d.0, &temp, true).left, 0);
        std::fs::create_dir_all(temp.join("a")).unwrap();
        std::fs::write(temp.join("a/f"), "x").unwrap();
        std::fs::write(temp.join("log"), "x").unwrap();
        // two at the same time: neither touches what the other moved
        let other = take(&d.0, &d.0.join("scratch/org/ann/temp"), true);
        std::fs::create_dir_all(temp.join("a")).unwrap();
        std::fs::write(temp.join("a/f"), "x").unwrap();
        std::fs::write(temp.join("log"), "x").unwrap();
        let g = take(&d.0, &temp, true);
        wipe(&other.trash.unwrap());
        assert!(g.left == 0 && temp.is_dir() && std::fs::read_dir(&temp).unwrap().next().is_none());
        assert_eq!(crate::storage::measure(&g.trash.unwrap(), &HashSet::new(), None).files, 2);
        std::fs::remove_dir(&temp).unwrap();
        std::fs::write(&temp, "a file").unwrap();
        let g = take(&d.0, &temp, true);
        assert!(g.left == 0 && !g.refused && temp.is_file(), "a file of that name is an ordinary one");
    }

    #[cfg(windows)]
    #[test]
    fn a_file_in_use_stays_and_the_rest_goes() {
        use std::os::windows::fs::OpenOptionsExt;
        let (d, ann, _) = data();
        let temp = ann.join(NAME);
        std::fs::create_dir_all(temp.join("cache/deep")).unwrap();
        for f in ["cache/deep/held", "cache/deep/free", "cache/other", "log"] {
            std::fs::write(temp.join(f), "x").unwrap();
        }
        let held = std::fs::OpenOptions::new().read(true).share_mode(0).open(temp.join("cache/deep/held")).unwrap();
        assert!(take(&d.0, &temp, false).left >= 1);
        assert!(temp.join("cache/deep/held").exists() && !temp.join("log").exists() && !temp.join("cache/other").exists() && !temp.join("cache/deep/free").exists());
        drop(held);
        assert_eq!(take(&d.0, &temp, false).left, 0);
        assert!(!temp.exists());
    }
}
