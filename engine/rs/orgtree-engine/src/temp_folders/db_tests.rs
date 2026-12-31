//! Retiring, the agents' tool and a deleted organization, with a real database (ORGTREE_P03_PG_BIN).
use serde_json::{json, Value};
use tokio_postgres::NoTls;

use super::tests::link;
use super::*;
use crate::domain::ops::{self, Actor};
use crate::orgs::OrgHandle;
use crate::runtime::Caller;

struct World {
    top: PathBuf,
    cluster: crate::pg::Cluster,
    e: Arc<Engine>,
    org: Arc<OrgHandle>,
}

impl World {
    async fn new() -> World {
        let top = std::env::temp_dir().join(crate::util::uid("temps-db"));
        std::fs::create_dir_all(top.join("data")).unwrap();
        let data = crate::config::strip_verbatim(&std::fs::canonicalize(top.join("data")).unwrap());
        let mut engine = Engine::for_tests(data);
        let e = Arc::get_mut(&mut engine).unwrap();
        e.cfg.pg_bin = Some(PathBuf::from(std::env::var_os("ORGTREE_P03_PG_BIN").expect("ORGTREE_P03_PG_BIN")));
        e.cfg.pg_bootstrap = true;
        e.settings = crate::settings::AppSettings::new(json!({ "keep_warm": false }));
        let cluster = crate::pg::Cluster::start(&e.cfg, &|_| {}).await.unwrap();
        cluster.ensure_database(crate::pg::ENGINE_DB).await.unwrap();
        let db = cluster.connect_config(crate::pg::ENGINE_DB);
        let (mut c, conn) = db.connect(NoTls).await.unwrap();
        tokio::spawn(conn);
        crate::migrate::run(&mut c, &|_| {}).await.unwrap();
        let manager = deadpool_postgres::ManagerConfig { recycling_method: deadpool_postgres::RecyclingMethod::Fast };
        e.db = deadpool_postgres::Pool::builder(deadpool_postgres::Manager::from_config(db, NoTls, manager)).max_size(8).runtime(deadpool_postgres::Runtime::Tokio1).build().unwrap();
        let id: i64 = c.query_one("INSERT INTO ot.orgs (uuid, slug, name, settings) VALUES (gen_random_uuid(), 'acme', 'Acme', '{}') RETURNING id", &[]).await.unwrap().get(0);
        crate::orgs::load_all(&engine).await.unwrap();
        let org = engine.orgs.by_id(id).unwrap();
        World { top, cluster, e: engine, org }
    }

    async fn agent(&self, name: &str, parent: Option<i64>, state: &str) -> i64 {
        let c = self.e.conn().await.unwrap();
        let id = c.query_one(
            "INSERT INTO ot.agents (org_id, name, kind, parent_id, tier, state, born, grant_credits, scope) VALUES ($1, $2, 'agent', $3, 'sol', $4, '2026-12-31', 5, '{\"org_visibility\":\"full\"}') RETURNING id",
            &[&self.org.id, &name, &parent, &state]).await.unwrap().get(0);
        self.fill(&self.own(name));
        id
    }

    fn own(&self, name: &str) -> PathBuf {
        self.e.cfg.scratch_root("acme").join(name)
    }

    /// 10 bytes to keep and a temp folder with 1000
    fn fill(&self, folder: &Path) {
        std::fs::create_dir_all(folder.join("temp/cache")).unwrap();
        std::fs::write(folder.join("notes.md"), [b'n'; 10]).unwrap();
        std::fs::write(folder.join("temp/cache/big"), [b'x'; 1000]).unwrap();
    }

    async fn op(&self, req: Value) -> Value {
        ops::run(&self.e, &self.org, Actor::User, &req).await.unwrap()
    }

    async fn tool(&self, id: i64, name: &str, args: Value) -> Result<Value> {
        let caller = Caller { org_id: self.org.id, org_slug: "acme".into(), agent_id: id, name: name.into() };
        Ok(serde_json::from_str(&crate::tools::storage::run(&self.e, &caller, &args).await?.text).unwrap())
    }

    async fn end(mut self) {
        self.e.shutdown.cancel();
        self.e.db.close();
        self.cluster.stop().await;
        let _ = std::fs::remove_dir_all(&self.top);
    }
}

/// the deletion goes on in the background
async fn gone(p: &Path) {
    for _ in 0..200 {
        if !p.exists() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("{} is still there", p.display());
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs PostgreSQL"]
async fn retiring_deletes_the_temp_folder_and_nothing_else() {
    let w = World::new().await;
    let shared = w.e.cfg.org_notes_dir("acme");
    assert!(shared.join(NAME).is_dir(), "made with the organization");
    let old = w.agent("old", None, "archived").await;
    let lead = w.agent("lead", None, "live").await;
    let sub = w.agent("sub", Some(lead), "live").await;
    let team = crate::domain::teams::workspace(&w.e.cfg.teams_dir("acme"), lead);
    w.fill(&team);
    // one whose folder is used by a new agent of its earlier name
    let renamed = w.agent("carl", None, "live").await;
    let c = w.e.conn().await.unwrap();
    c.execute("UPDATE ot.agents SET scratch_dir = $2 WHERE id = $1", &[&renamed, &w.own("old2").to_string_lossy().to_string()]).await.unwrap();
    w.agent("old2", None, "live").await;

    w.op(json!({ "op": "retire", "node": "lead" })).await;
    w.op(json!({ "op": "retire", "node": "carl" })).await;
    gone(&w.own("lead").join(NAME)).await;
    gone(&w.own("sub").join(NAME)).await;
    gone(&w.e.cfg.data_root.join(TRASH)).await;
    assert!(w.own("lead/notes.md").exists() && w.own("sub/notes.md").exists());
    assert!(team.join("temp/cache/big").exists(), "a shared one stays");
    assert!(w.own("old/temp/cache/big").exists(), "retired before the update");
    assert!(w.own("old2/temp/cache/big").exists(), "somebody else works there now");
    sweep(&w.e).await.unwrap();
    assert!(w.own("old/temp/cache/big").exists() && w.own("old2/temp/cache/big").exists());
    let due: i64 = c.query_one("SELECT count(*) FROM ot.kv WHERE starts_with(key, $1)", &[&DUE]).await.unwrap().get(0);
    assert_eq!(due, 0);

    // a crash between the retirement and the deletion, and a rehire before it
    for (id, name) in [(sub, "sub"), (old, "old")] {
        w.fill(&w.own(name));
        due_now(&w, id).await;
    }
    c.execute("UPDATE ot.agents SET state = 'live' WHERE id = $1", &[&old]).await.unwrap();
    assert_eq!(sweep(&w.e).await.unwrap(), 0);
    assert!(!w.own("sub/temp").exists() && w.own("old/temp/cache/big").exists());
    drop(c);
    w.end().await;
}

async fn due_now(w: &World, id: i64) {
    due(&**w.e.conn().await.unwrap(), &[id]).await.unwrap();
}

#[cfg(windows)]
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs PostgreSQL"]
async fn a_file_in_use_is_tried_again() {
    use std::os::windows::fs::OpenOptionsExt;
    let w = World::new().await;
    w.agent("ann", None, "live").await;
    let held = std::fs::OpenOptions::new().read(true).share_mode(0).open(w.own("ann/temp/cache/big")).unwrap();
    w.op(json!({ "op": "retire", "node": "ann" })).await;
    assert!(sweep(&w.e).await.unwrap() > 0);
    assert!(w.own("ann/temp/cache/big").exists());
    drop(held);
    assert_eq!(sweep(&w.e).await.unwrap(), 0);
    assert!(!w.own("ann/temp").exists() && w.own("ann/notes.md").exists());
    w.end().await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs PostgreSQL"]
async fn the_tool_shows_and_empties_what_it_may() {
    let w = World::new().await;
    let lead = w.agent("lead", None, "live").await;
    let sub = w.agent("sub", Some(lead), "live").await;
    let busy = w.agent("busy", Some(sub), "live").await;
    w.agent("gone", Some(lead), "archived").await;
    w.agent("other", None, "live").await;
    let team = crate::domain::teams::workspace(&w.e.cfg.teams_dir("acme"), sub);
    w.fill(&team);
    let c = w.e.conn().await.unwrap();
    c.execute("UPDATE ot.agents SET inflight_at = now() WHERE id = ANY($1)", &[&vec![busy, lead]]).await.unwrap();

    let v = w.tool(lead, "lead", json!({ "action": "sizes" })).await.unwrap();
    assert_eq!((&v["agents"]["count"], &v["retired_agents"]["count"], &v["shared_folders"]["count"]), (&json!(3), &json!(1), &json!(1)), "{v}");
    assert_eq!((&v["total"]["bytes_without_temp"], &v["total"]["bytes_temp"]), (&json!(50), &json!(5000)), "{v}");
    let v = w.tool(lead, "lead", json!({ "action": "sizes", "scope": "org" })).await.unwrap();
    assert_eq!(v["agents"]["count"], 4, "{v}");
    // what the caller may not see is not counted
    c.execute("UPDATE ot.agents SET scope = '{\"org_visibility\":\"self\"}' WHERE id = $1", &[&sub]).await.unwrap();
    let v = w.tool(sub, "sub", json!({ "action": "sizes", "scope": "org" })).await.unwrap();
    assert!(v["agents"]["count"] == 2 && v["partial_view"].is_string(), "{v}");
    assert!(w.tool(sub, "sub", json!({ "action": "sizes", "node": "other" })).await.is_err());

    assert!(w.tool(sub, "sub", json!({ "action": "empty_temp", "node": "lead" })).await.is_err());
    assert!(w.tool(lead, "lead", json!({ "action": "empty_temp", "scope": "org" })).await.is_err());
    let v = w.tool(lead, "lead", json!({ "action": "empty_temp" })).await.unwrap();
    assert_eq!((&v["emptied"][0]["name"], &v["freed"]), (&json!("lead"), &json!("1000 bytes")), "its own only: {v}");
    let v = w.tool(lead, "lead", json!({ "action": "empty_temp", "scope": "below" })).await.unwrap();
    assert_eq!((v["emptied"].as_array().unwrap().len(), &v["left_out_working_now"]), (2, &json!(["busy"])), "{v}");
    assert!(w.own("busy/temp/cache/big").exists() && w.own("other/temp/cache/big").exists() && team.join("temp/cache/big").exists());
    assert!(w.own("sub/temp").is_dir() && w.own("sub/notes.md").exists() && !w.own("gone/temp/cache").exists());
    let v = w.tool(lead, "lead", json!({ "action": "empty_temp", "scope": "team", "include_working": true, "include_shared": true })).await.unwrap();
    assert_eq!(v["emptied"].as_array().unwrap().len(), 2, "busy and the shared folder: {v}");
    // each live one that lost files is told once a time, without being woken
    let told: Vec<(i64, i64)> = c.query("SELECT recipient_agent_id, count(*) FROM ot.mail WHERE body LIKE '%emptied the temp folder%' GROUP BY 1 ORDER BY 1", &[]).await.unwrap()
        .iter().map(|r| (r.get(0), r.get(1))).collect();
    assert_eq!(told, [(sub, 2), (busy, 1)]);
    let v = w.tool(lead, "lead", json!({ "action": "sizes" })).await.unwrap();
    assert_eq!(v["total"]["bytes_temp"], 0, "measured again: {v}");
    drop(c);
    w.end().await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs PostgreSQL"]
async fn the_settings_show_and_empty_one_folder_or_everything_below() {
    use crate::http::storage;
    use axum::extract::{Path as Slug, Query, State};
    let w = World::new().await;
    let lead = w.agent("lead", None, "live").await;
    let sub = w.agent("sub", Some(lead), "live").await;
    w.agent("gone", Some(sub), "archived").await;
    w.agent("other", None, "live").await;
    w.fill(&crate::domain::teams::workspace(&w.e.cfg.teams_dir("acme"), sub));
    w.fill(&w.e.cfg.org_notes_dir("acme"));
    w.e.conn().await.unwrap().execute("UPDATE ot.agents SET inflight_at = now() WHERE id = $1", &[&sub]).await.unwrap();
    let which = |node: Option<&str>| Query(serde_json::from_value::<storage::Which>(json!({ "node": node })).unwrap());
    let get = async |node: Option<&str>| loop {
        let v = storage::get(State(w.e.clone()), Slug("acme".into()), which(node)).await.map_err(|_| "get").unwrap().0;
        if v["measuring"] == 0 && v["all"]["measured_at"].is_string() {
            return v;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    let empty = async |node: Option<&str>, all: bool| storage::empty(State(w.e.clone()), Slug("acme".into()), which(node), axum::Json(serde_json::from_value(json!({ "all": all })).unwrap())).await.map_err(|_| "empty").unwrap().0;
    let v = get(Some("lead")).await;
    assert_eq!((&v["own"]["temp_bytes"], &v["own"]["bytes"], &v["own"]["folders"]), (&json!(1000), &json!(1010), &json!(1)), "{v}");
    assert_eq!((&v["all"]["temp_bytes"], &v["all"]["agents"], &v["all"]["retired"], &v["all"]["working"]), (&json!(4000), &json!(3), &json!(1), &json!(["sub"])), "{v}");
    let v = get(None).await;
    assert_eq!((&v["own"]["temp_bytes"], &v["all"]["temp_bytes"], &v["all"]["temp_folders"]), (&json!(1000), &json!(6000), &json!(6)), "{v}");

    assert_eq!(empty(Some("lead"), false).await["freed"], 1000);
    assert!(w.own("sub/temp/cache/big").exists() && !w.own("lead/temp/cache").exists());
    assert_eq!(empty(None, false).await["freed"], 1000);
    assert!(w.own("sub/temp/cache/big").exists(), "the org's own only");
    assert_eq!(get(Some("lead")).await["all"]["temp_bytes"], 3000, "known at once");
    assert_eq!(empty(Some("lead"), true).await["freed"], 3000);
    assert!(w.own("other/temp/cache/big").exists() && w.own("sub/notes.md").exists());
    assert_eq!(empty(None, true).await["freed"], 1000);
    assert_eq!(get(None).await["all"]["temp_bytes"], 0);
    w.end().await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs PostgreSQL"]
async fn a_deleted_organization_takes_its_temp_folders_with_it() {
    let w = World::new().await;
    let lead = w.agent("lead", None, "live").await;
    let team = crate::domain::teams::workspace(&w.e.cfg.teams_dir("acme"), lead);
    w.fill(&team);
    w.fill(&w.e.cfg.org_notes_dir("acme"));
    let precious = w.top.join("precious");
    std::fs::create_dir_all(&precious).unwrap();
    std::fs::write(precious.join("keep"), "x").unwrap();
    link(&precious, &w.own("lead/temp/out"));
    let v = crate::http::orgops::delete(axum::extract::State(w.e.clone()), axum::extract::Path("acme".into())).await.map_err(|_| "refused").unwrap().0;
    let trash = PathBuf::from(v["trash"].as_str().unwrap()).join("scratch");
    assert!(trash.join("lead/notes.md").exists() && trash.join("_shared/notes.md").exists());
    for f in ["lead", "_shared", &format!("_teams/{lead}")] {
        assert!(!trash.join(f).join(NAME).exists(), "{f}");
    }
    gone(&w.e.cfg.data_root.join(TRASH)).await;
    assert!(precious.join("keep").exists());
    w.end().await;
}
