//! Mail with a file is refused for an agent that can't access the file. The database tests use the disposable
//! `audience_fixture` database, as `audiences/descendant_tests.rs` does (`--test-threads=1 --ignored`).
use super::*;
use crate::domain::mail::{self, From, Outgoing};
use serde_json::json;
use std::sync::Arc;

struct Folder(PathBuf);
#[nolog]
impl Drop for Folder {
    fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
}
#[nolog]
fn folder(dirs: &[&str]) -> Folder {
    let made = std::env::temp_dir().join(crate::util::uid("mail-files"));
    std::fs::create_dir_all(&made).unwrap();
    for d in dirs { std::fs::create_dir_all(made.join(d)).unwrap(); }
    Folder(crate::config::strip_verbatim(&std::fs::canonicalize(&made).unwrap()))
}
#[nolog]
fn reader(root: &Path, name: &str, dirs: &[&str], reports: &[&str]) -> Presenter {
    Presenter { id: 1, name: name.into(), may_present: false, org_headless: false, scratch: root.join(name),
        dirs: dirs.iter().map(|d| root.join(d).to_string_lossy().into_owned()).collect(), reports: reports.iter().map(|r| root.join(r)).collect() }
}

#[test]
fn only_who_cant_access_a_file_is_named_with_that_file() {
    let root = folder(&["sender", "peer", "boss", "team"]);
    let file = |at: &str| { let p = root.0.join(at); std::fs::write(&p, b"x").unwrap(); p };
    let (own, team) = (file("sender/own.txt"), file("team/plan.txt"));
    let (peer, boss) = (reader(&root.0, "peer", &["team"], &[]), reader(&root.0, "boss", &["team"], &["sender"]));
    let files = [own.clone(), team];
    assert_eq!(blocked(&[boss.clone(), peer.clone()], &files).unwrap(), [("peer".to_string(), vec![own])], "a superior reads its report's folder");
    assert!(blocked(&[boss.clone(), peer.clone()], &files[1..]).unwrap().is_empty());
    let folders = vec![root.0.join("gone"), root.0.join("sender"), root.0.join("team")];
    assert_eq!(shared(&[boss, peer], folders), Some(root.0.join("team")), "the first that every reader can access");
}

#[test]
fn a_folder_is_named_only_when_the_sender_can_write_there_the_nearest_team_first() {
    let dirs = json!([{ "path": "g", "mode": "rw" }, { "path": "r", "mode": "ro" }, { "path": "all", "mode": "rw", "org_notes": true },
        { "path": "mine", "mode": "rw", "team_id": 3 }, { "path": "up", "mode": "rw", "team_id": 2 }]);
    let of = |v: Value, p| ranked(&v, p).iter().map(|d| d.to_string_lossy().into_owned()).collect::<Vec<_>>();
    assert_eq!(of(json!({ "add_dirs": dirs, "tools": { "edit": true } }), None), ["mine", "up", "all", "g"]);
    assert_eq!(of(json!({ "add_dirs": dirs }), Some(2)), ["up", "mine", "all", "g"], "a project's own folder first");
    assert!(of(json!({ "add_dirs": dirs, "tools": { "edit": false } }), None).is_empty());
    assert!(of(json!({ "add_dirs": dirs, "permission_mode": "plan" }), None).is_empty());
}

#[test]
fn the_refusal_says_who_what_and_what_next() {
    let f = |n: &str| PathBuf::from(n);
    assert_eq!(refusal(false, "bob", &[("bob".into(), vec![f("a.txt")])], Some(Path::new("shared"))),
        "@bob can't access a.txt, so nothing was sent to bob. Put it in shared, which you share, and send this again.");
    assert_eq!(refusal(false, "bob", &[("bob".into(), vec![f("a.txt"), f("b.txt")])], None),
        "@bob can't access a.txt and b.txt, so nothing was sent to bob. You share no folder you can write to: write what it needs to know in the message, or ask your superior for a shared folder.");
    assert_eq!(refusal(true, "build", &[("x".into(), vec![f("a.txt")]), ("y".into(), vec![f("a.txt")])], Some(Path::new("shared"))),
        "@x and @y in project build can't access a.txt, so nothing was sent to build. Put it in shared, which you share, and send this again.");
    let many = listed((0..12).map(|n| n.to_string()).collect());
    assert!(many.ends_with("9 and 2 more"), "{many}");
}

struct World { e: Arc<Engine>, org: Arc<OrgHandle>, _root: Folder, root: PathBuf }

/// `C` -> `S` -> `deep`; `C` -> `crm`; `C` -> project `court` -> `arch`, `mia`; `X` (another top) -> `out`.
#[nolog]
async fn world() -> World {
    let url = std::env::var("ORGTREE_AUDIENCE_TEST_URL").expect("explicit synthetic fixture URL");
    let cfg: tokio_postgres::Config = url.parse().unwrap();
    assert_eq!((cfg.get_dbname(), cfg.get_user()), (Some("audience_fixture"), Some("audience_fixture")));
    let (mut client, connection) = cfg.connect(tokio_postgres::NoTls).await.unwrap();
    tokio::spawn(async move { let _ = connection.await; });
    client.batch_execute("DROP SCHEMA IF EXISTS ot CASCADE; DROP TABLE IF EXISTS public.ot_migrations").await.unwrap();
    crate::migrate::run(&mut client, &|_| {}).await.unwrap();
    let made = folder(&[]);
    let mut engine = Engine::for_tests(made.0.clone());
    let mgr = deadpool_postgres::Manager::from_config(cfg, tokio_postgres::NoTls, deadpool_postgres::ManagerConfig { recycling_method: deadpool_postgres::RecyclingMethod::Fast });
    Arc::get_mut(&mut engine).unwrap().db = deadpool_postgres::Pool::builder(mgr).max_size(4).runtime(deadpool_postgres::Runtime::Tokio1).build().unwrap();
    let id: i64 = client.query_one("INSERT INTO ot.orgs(uuid,slug,name) VALUES(gen_random_uuid(),'files','fixture') RETURNING id", &[]).await.unwrap().get(0);
    std::fs::create_dir_all(engine.cfg.org_notes_dir("files")).unwrap();
    for (name, kind, parent) in [("C", "agent", None), ("S", "agent", Some("C")), ("deep", "agent", Some("S")), ("crm", "agent", Some("C")),
        ("court", "project", Some("C")), ("arch", "agent", Some("court")), ("mia", "agent", Some("court")), ("X", "agent", None), ("out", "agent", Some("X"))] {
        let tier = if kind == "project" { "project" } else { "sol" };
        let node: i64 = client.query_one("INSERT INTO ot.agents(org_id,name,kind,parent_id,tier,state,born)
            VALUES($1,$2,$3,(SELECT id FROM ot.agents WHERE org_id=$1 AND name=$4),$5,'live','2026-11-03') RETURNING id", &[&id, &name, &kind, &parent, &tier]).await.unwrap().get(0);
        std::fs::create_dir_all(engine.cfg.teams_dir("files").join(node.to_string())).unwrap();
        std::fs::create_dir_all(engine.cfg.scratch_root("files").join(name)).unwrap();
    }
    let org = crate::orgs::provisional(id, "fixture".into(), "files".into(), "fixture".into());
    engine.orgs.insert(org.clone());
    World { e: engine, org, root: made.0.clone(), _root: made }
}

#[nolog]
impl World {
    async fn id(&self, name: &str) -> i64 {
        self.e.db.get().await.unwrap().query_one("SELECT id FROM ot.agents WHERE org_id=$1 AND name=$2", &[&self.org.id, &name]).await.unwrap().get(0)
    }
    async fn team(&self, name: &str) -> PathBuf { self.e.cfg.teams_dir("files").join(self.id(name).await.to_string()) }
    fn own(&self, name: &str) -> PathBuf { self.e.cfg.scratch_root("files").join(name) }
    async fn send(&self, from: &str, to: &str, folder: &Path) -> Result<mail::Sent> {
        let file = folder.join("report.txt");
        std::fs::write(&file, b"x").unwrap();
        let mut out = Outgoing::new(From::Agent { id: self.id(from).await, name: from.into(), generation: 1 }, to, "see the file");
        out.wake = false;
        out.shared_paths = vec![crate::config::strip_verbatim(&std::fs::canonicalize(file).unwrap())];
        mail::send(&self.e, self.org.id, out).await
    }
    async fn refused(&self, from: &str, to: &str, folder: &Path) -> String {
        let before = self.mails().await;
        let why = format!("{:#}", self.send(from, to, folder).await.expect_err("refused"));
        assert_eq!(self.mails().await, before, "nothing is stored: {why}");
        why
    }
    async fn mails(&self) -> i64 {
        self.e.db.get().await.unwrap().query_one("SELECT count(*) FROM ot.mail WHERE org_id=$1", &[&self.org.id]).await.unwrap().get(0)
    }
}

#[tokio::test]
#[ignore = "requires the disposable audience_fixture DB/role; never an ambient DB"]
async fn mail_to_an_agent_that_cant_access_the_file_is_refused_and_stores_nothing() {
    let w = world().await;
    assert!(w.root.is_dir());
    // a peer: refused, with the superior's team folder named; from there it goes
    let why = w.refused("crm", "S", &w.own("crm")).await;
    let team = w.team("C").await;
    assert!(why.contains("@S can't access") && why.contains("report.txt") && why.contains(&format!("Put it in {}", team.display())), "{why}");
    w.send("crm", "S", &team).await.unwrap();
    // up: a superior reads its reports' folders, at any depth it may be written to
    w.send("deep", "S", &w.own("deep")).await.unwrap();
    // down: a report doesn't read its superior's folder; the superior's own team folder is the nearest
    let why = w.refused("S", "deep", &w.own("S")).await;
    let own = w.team("S").await;
    assert!(why.contains(&format!("Put it in {}", own.display())), "{why}");
    w.send("S", "deep", &own).await.unwrap();
    w.send("S", "deep", &w.own("deep")).await.unwrap();
    // someone the sender may not write to: the ordinary refusal, nothing about folders
    let why = w.refused("crm", "out", &w.own("crm")).await;
    assert!(!why.contains("access report") && !why.contains("can't access") && !why.contains("Put it in"), "{why}");
}

#[tokio::test]
#[ignore = "requires the disposable audience_fixture DB/role; never an ambient DB"]
async fn mail_to_a_project_is_refused_while_an_agent_under_it_cant_access_the_file() {
    let w = world().await;
    let project = w.team("court").await;
    let why = w.refused("C", "court", &w.own("C")).await;
    assert!(why.contains("@arch and @mia in project court can't access") && why.contains(&format!("Put it in {}", project.display())), "{why}");
    let why = w.refused("C", "court", &w.own("arch")).await;
    assert!(why.starts_with("@mia in project court can't access"), "arch reads its own folder: {why}");
    w.send("C", "court", &project).await.unwrap();
    // a retired agent is handed nothing
    w.e.db.get().await.unwrap().execute("UPDATE ot.agents SET state='archived' WHERE org_id=$1 AND name='mia'", &[&w.org.id]).await.unwrap();
    w.send("C", "court", &w.own("arch")).await.unwrap();
}

#[tokio::test]
#[ignore = "requires the disposable audience_fixture DB/role; never an ambient DB"]
async fn a_sender_that_cant_write_is_told_no_folder() {
    let w = world().await;
    w.e.db.get().await.unwrap().execute("UPDATE ot.agents SET scope='{\"tools\":{\"edit\":false}}' WHERE org_id=$1 AND name='crm'", &[&w.org.id]).await.unwrap();
    let why = w.refused("crm", "S", &w.own("crm")).await;
    assert!(why.contains("You share no folder you can write to"), "{why}");
}
