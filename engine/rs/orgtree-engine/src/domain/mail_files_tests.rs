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
fn a_file_gone_since_the_senders_check_says_nothing_about_the_readers_folder() {
    let root = folder(&["peer"]);
    let gone = root.0.join("gone.txt");
    let why = format!("{:#}", blocked(&[reader(&root.0, "peer", &[], &[])], &[gone.clone()]).unwrap_err());
    assert_eq!(why, format!("{} no longer exists, so nothing was sent to peer", gone.display()));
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
    assert_eq!(refusal(false, "", "bob", &[("bob".into(), vec![f("a.txt")])], Some(Path::new("shared"))),
        "@bob can't access a.txt, so nothing was sent to bob. Put it in shared, which you share, and send this again.");
    assert_eq!(refusal(false, "", "bob", &[("bob".into(), vec![f("a.txt"), f("b.txt")])], None),
        "@bob can't access a.txt and b.txt, so nothing was sent to bob. You share no folder you can write to: write what it needs to know in the message, or ask your superior for a shared folder.");
    assert_eq!(refusal(true, " in project build", "build", &[("x".into(), vec![f("a.txt")]), ("y".into(), vec![f("a.txt")])], Some(Path::new("shared"))),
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
    async fn send(&self, from: &str, to: &str, folder: &Path) -> Result<mail::Sent> { self.reply(from, to, folder, None).await }
    async fn reply(&self, from: &str, to: &str, folder: &Path, reply_to: Option<&str>) -> Result<mail::Sent> {
        let file = folder.join("report.txt");
        std::fs::write(&file, b"x").unwrap();
        let mut out = Outgoing::new(From::Agent { id: self.id(from).await, name: from.into(), generation: 1 }, to, "see the file");
        out.wake = false;
        out.reply_to = reply_to.map(|id| json!({ "id": id }));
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

/// `C`'s job for `court`, handed to `holder` as the queue does in ACK mode: the job's id and the holder's copy.
#[nolog]
async fn handed(w: &World, holder: &str) -> (String, String) {
    let (court, by) = (w.id("court").await, w.id(holder).await);
    let job = w.send("C", "court", &w.team("court").await).await.unwrap().uid;
    let copy = crate::util::uid("m");
    let c = w.e.db.get().await.unwrap();
    c.execute("INSERT INTO ot.mail(uid,org_id,sender,sender_agent_id,recipient_kind,recipient_agent_id,recipient_name,body,state,extra) VALUES($1,$2,'C',$3,'agent',$4,$5,'the job','read',$6)",
        &[&copy, &w.org.id, &w.id("C").await, &by, &holder, &json!({ "via_project": { "id": court, "name": "court", "mail": job, "ack": true } })]).await.unwrap();
    c.execute("UPDATE ot.mail SET state='read', extra = extra || $2 WHERE uid=$1", &[&job, &json!({ "claimed": { "by_id": by, "ack": true, "copy": copy } })]).await.unwrap();
    (job, copy)
}

#[tokio::test]
#[ignore = "requires the disposable audience_fixture DB/role; never an ambient DB"]
async fn the_reply_that_finishes_a_job_takes_any_file_the_worker_has() {
    let w = world().await;
    let (job, copy) = handed(&w, "arch").await;
    let own = w.own("arch");
    assert!(w.refused("arch", "court", &own).await.starts_with("@mia in project court can't access"), "other mail of the worker to the project is checked");
    let sent = w.reply("arch", "court", &own, Some(&copy)).await.expect("mia can't access the file, and doesn't receive it");
    let done: Option<String> = w.e.db.get().await.unwrap().query_one("SELECT extra->'claimed'->>'ack_mail' FROM ot.mail WHERE uid=$1", &[&job]).await.unwrap().get(0);
    assert_eq!(done, Some(sent.uid), "the job is finished");
}

#[tokio::test]
#[ignore = "requires the disposable audience_fixture DB/role; never an ambient DB"]
async fn a_follow_up_to_a_job_is_refused_while_its_holder_cant_access_the_file() {
    let w = world().await;
    // the holder may be outside the project: here `crm`, which doesn't hold the project's folder
    let (job, _) = handed(&w, "crm").await;
    let (project, team) = (w.team("court").await, w.team("C").await);
    let before = w.mails().await;
    let why = format!("{:#}", w.reply("C", "court", &project, Some(&job)).await.expect_err("refused"));
    assert!(why.starts_with("@crm, who holds the job, can't access") && why.contains(&format!("Put it in {}", team.display())), "{why}");
    assert_eq!(w.mails().await, before, "nothing is stored");
    let sent = w.reply("C", "court", &team, Some(&job)).await.unwrap();
    let to: String = w.e.db.get().await.unwrap().query_one("SELECT recipient_name FROM ot.mail WHERE uid=$1", &[&sent.uid]).await.unwrap().get(0);
    assert_eq!(to, "crm");
}

#[tokio::test]
#[ignore = "requires the disposable audience_fixture DB/role; never an ambient DB"]
async fn a_follow_up_to_a_job_is_checked_for_its_holder_alone() {
    let w = world().await;
    let (job, _) = handed(&w, "arch").await;
    let own = w.own("arch");
    let why = w.refused("C", "court", &own).await;
    assert!(why.starts_with("@mia in project court can't access"), "a new job may go to mia: {why}");
    w.reply("C", "court", &own, Some(&job)).await.expect("mia doesn't get the follow-up");
}

#[tokio::test]
#[ignore = "requires the disposable audience_fixture DB/role; never an ambient DB"]
async fn a_reply_to_a_finished_job_is_a_new_job_for_the_projects_agents() {
    let w = world().await;
    let (job, _) = handed(&w, "crm").await;
    w.e.db.get().await.unwrap().execute("UPDATE ot.mail SET extra = jsonb_set(extra, '{claimed,acked_at}', '\"2026-12-23T00:00:00Z\"') WHERE uid=$1", &[&job]).await.unwrap();
    w.reply("C", "court", &w.team("court").await, Some(&job)).await.expect("crm, which held it, gets nothing");
}

#[tokio::test]
#[ignore = "requires the disposable audience_fixture DB/role; never an ambient DB"]
async fn a_follow_up_to_a_relayed_job_is_checked_where_it_goes() {
    let w = world().await;
    let c = w.e.db.get().await.unwrap();
    let q: i64 = c.query_one("INSERT INTO ot.agents(org_id,name,kind,parent_id,tier,state,born) VALUES($1,'yard','project',$2,'project','live','2026-11-03') RETURNING id",
        &[&w.org.id, &w.id("C").await]).await.unwrap().get(0);
    c.execute("INSERT INTO ot.agents(org_id,name,kind,parent_id,tier,state,born) VALUES($1,'zed','agent',$2,'sol','live','2026-11-03')", &[&w.org.id, &q]).await.unwrap();
    std::fs::create_dir_all(w.own("zed")).unwrap();
    std::fs::create_dir_all(w.team("yard").await).unwrap();
    // `C`'s job for `court`, relayed into `yard`: the child is `C`'s mail there
    let (court, yard) = (w.team("court").await, w.team("yard").await);
    let (job, child) = (w.send("C", "court", &court).await.unwrap().uid, w.send("C", "yard", &yard).await.unwrap().uid);
    c.execute("UPDATE ot.mail SET state='read', extra = extra || $2 WHERE uid=$1",
        &[&job, &json!({ "claimed": { "by_project": q, "ack": true }, "relayed_to": { "project": q, "job": child } })]).await.unwrap();
    // while the child waits, any agent of `yard` may get it
    let why = format!("{:#}", w.reply("C", "court", &court, Some(&job)).await.expect_err("refused"));
    assert!(why.starts_with("@zed in project yard can't access") && why.contains("nothing was sent to court"), "{why}");
    w.reply("C", "court", &yard, Some(&job)).await.unwrap();
    // then its holder alone
    c.execute("UPDATE ot.mail SET state='read', extra = extra || $2 WHERE uid=$1", &[&child, &json!({ "claimed": { "by_id": w.id("zed").await, "ack": true } })]).await.unwrap();
    let why = format!("{:#}", w.reply("C", "court", &court, Some(&job)).await.expect_err("refused"));
    assert!(why.starts_with("@zed, who holds the job, can't access"), "{why}");
    let sent = w.reply("C", "court", &w.own("zed"), Some(&job)).await.unwrap();
    let to: String = c.query_one("SELECT recipient_name FROM ot.mail WHERE uid=$1", &[&sent.uid]).await.unwrap().get(0);
    assert_eq!(to, "zed");
}

#[tokio::test]
#[ignore = "requires the disposable audience_fixture DB/role; never an ambient DB"]
async fn a_sender_that_cant_write_is_told_no_folder() {
    let w = world().await;
    w.e.db.get().await.unwrap().execute("UPDATE ot.agents SET scope='{\"tools\":{\"edit\":false}}' WHERE org_id=$1 AND name='crm'", &[&w.org.id]).await.unwrap();
    let why = w.refused("crm", "S", &w.own("crm")).await;
    assert!(why.contains("You share no folder you can write to"), "{why}");
}

/// Custom apps use the same answer for what an agent may change (`apps/file_scopes.rs::agent_mode`).
#[tokio::test]
#[ignore = "requires the disposable audience_fixture DB/role; never an ambient DB"]
async fn an_agents_folders_are_its_grants_within_its_superiors_and_what_it_shares() {
    let w = world().await;
    let c = w.e.db.get().await.unwrap();
    c.execute("UPDATE ot.orgs SET settings = settings || '{\"dirs\":[{\"path\":\"D:/a\",\"mode\":\"rw\"},{\"path\":\"D:/b\",\"mode\":\"rw\"}]}' WHERE id=$1", &[&w.org.id]).await.unwrap();
    for (name, scope) in [("C", json!({ "add_dirs": [{ "path": "D:/a", "mode": "ro" }] })),
        ("S", json!({ "add_dirs": [{ "path": "D:/a", "mode": "rw" }, { "path": "D:/b", "mode": "rw" }] }))] {
        c.execute("UPDATE ot.agents SET scope=$3 WHERE org_id=$1 AND name=$2", &[&w.org.id, &name, &scope]).await.unwrap();
    }
    drop(c);
    let held = |scope: Value| scope["add_dirs"].as_array().unwrap().iter()
        .map(|d| (PathBuf::from(d["path"].as_str().unwrap().replace('/', "\\")), d["mode"].as_str().unwrap().to_string())).collect::<Vec<_>>();
    let rw = |p: PathBuf| (PathBuf::from(p.to_string_lossy().replace('/', "\\")), "rw".to_string());
    let (a, notes) = ((PathBuf::from(r"D:\a"), "ro".to_string()), rw(w.e.cfg.org_notes_dir("files")));
    let s = held(docs::folder_scope(&w.e, &w.org, w.id("S").await).await.unwrap());
    assert_eq!(s, [a.clone(), notes.clone(), rw(w.team("S").await), rw(w.team("C").await)], "no more than its superior holds");
    let top = held(docs::folder_scope(&w.e, &w.org, w.id("C").await).await.unwrap());
    assert_eq!(top, [a, notes, rw(w.team("C").await), rw(w.team("court").await)], "a project below it too");
}
