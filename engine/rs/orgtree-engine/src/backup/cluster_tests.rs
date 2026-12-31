//! A real cluster, saved while it is written to, brought back and checked.
//! Needs ORGTREE_P03_PG_BIN and the built helper in ORGTREE_BACKUP_HELPER.
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Arc;

use serde_json::json;
use tokio_postgres::NoTls;
use tokio_util::sync::CancellationToken;

use super::*;
use crate::{config::Config, pg::Cluster};

fn cfg(data_root: PathBuf) -> Config {
    Config { data_root, data_root_id: String::new(), desktop_token: String::new(), ui_dir: None, parent_pid: None,
        pg_bin: Some(PathBuf::from(std::env::var_os("ORGTREE_P03_PG_BIN").expect("ORGTREE_P03_PG_BIN"))), exe_dir: PathBuf::new(), pg_bootstrap: true,
        standalone: false, bind: std::net::IpAddr::from([127, 0, 0, 1]), port: None, standalone_generated_token: false }
}

async fn connect(c: &Cluster) -> tokio_postgres::Client {
    let (client, conn) = c.connect_config("postgres").connect(NoTls).await.unwrap();
    tokio::spawn(conn);
    client
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs PostgreSQL and the backup helper"]
async fn a_backup_made_during_constant_writes_comes_back_whole() {
    let top = std::env::temp_dir().join(crate::util::uid("backup-cluster-"));
    let data = top.join("data");
    for f in ["scratch/one/a/note.md", "scratch/one/a/temp/cache/x", "scratch/one/_teams/7/temp/x", "scratch/one/a/project/temp/x", "temp-trash/y/x", "scratch/two/b/note.md", "profiles/p/auth.json", "app-settings.json", "shared-skills/x/SKILL.md", "install.json"] {
        std::fs::create_dir_all(data.join(f).parent().unwrap()).unwrap();
        std::fs::write(data.join(f), f).unwrap();
    }
    let mut cluster = Cluster::start(&cfg(data.clone()), &|_| {}).await.unwrap();
    let c = connect(&cluster).await;
    c.batch_execute("CREATE TABLE t(id bigserial PRIMARY KEY, b text); INSERT INTO t(b) SELECT repeat(md5(i::text), 20) FROM generate_series(1, 60000) i").await.unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let writer = tokio::spawn({
        let (c, stop) = (connect(&cluster).await, stop.clone());
        async move {
            while !stop.load(Relaxed) {
                c.batch_execute("INSERT INTO t(b) SELECT repeat(md5(random()::text), 20) FROM generate_series(1, 2000); UPDATE t SET b = b || 'x' WHERE id % 500 = 0").await.unwrap();
            }
        }
    });
    let (repo, token) = (top.join("repo"), CancellationToken::new());
    let mut h = helper::Helper::open(&helper::program(std::path::Path::new("")), &repo, "test-key", true, false, token.clone()).await.unwrap();
    let mut plan = Plan { data_root: data.clone(), cluster_data: cluster.data_dir.clone(), db: cluster.connect_config("postgres"), run: String::new(), series: "s".into(), by: "user".into(),
        left_out: BTreeSet::from(["two".to_string()]), left_out_files: vec![], partial: false };
    let mut made = json!(null);
    let mut before = 0i64;
    // the second one is where a file that passes for unchanged would show
    for run in ["r1", "r2"] {
        plan.run = run.into();
        before = c.query_one("SELECT count(*) FROM t", &[]).await.unwrap().get(0);
        made = make(&plan, &mut h, &token, &mut |_| {}).await.unwrap();
        service::sound(&mut h, 0, 1, &mut |_| {}).await.unwrap();
        finish(&mut h, &made).await.unwrap();
        assert_eq!(made["problem_count"], 0, "{made}");
    }
    assert_eq!((&made["orgs"], &made["left_out"]), (&json!(["one"]), &json!(["two"])));
    // the slot went with the backup
    assert_eq!(c.query_one("SELECT count(*) FROM pg_replication_slots", &[]).await.unwrap().get::<_, i64>(0), 0);
    stop.store(true, Relaxed);
    writer.await.unwrap();

    let back = top.join("back");
    let parts: Vec<_> = made["parts"].as_array().unwrap().iter().map(|p| p["snapshot"].clone()).collect();
    let r = h.call(json!({"cmd": "restore", "parts": parts, "to": back, "strip": "data"}), &mut |_| {}).await.unwrap();
    assert_eq!(r["problems"], json!([]));
    assert!(back.join("scratch/one/a/note.md").is_file() && back.join("profiles/p/auth.json").is_file() && back.join("app-settings.json").is_file());
    // the temp folders are left out, and only those
    assert!(!back.join("scratch/one/a/temp").exists() && !back.join("scratch/one/_teams/7/temp").exists() && !back.join("temp-trash").exists());
    assert!(back.join("scratch/one/a/project/temp/x").is_file());
    assert!(!back.join("scratch/two").exists() && !back.join("shared-skills").exists() && !back.join("install.json").exists());
    let mut restored = Cluster::start(&cfg(back), &|_| {}).await.unwrap();
    let c2 = connect(&restored).await;
    assert!(c2.query_one("SELECT count(*) FROM t", &[]).await.unwrap().get::<_, i64>(0) >= before);
    c2.batch_execute("CREATE EXTENSION amcheck; SELECT bt_index_check(indexrelid, true) FROM pg_index JOIN pg_class ON pg_class.oid = indexrelid WHERE relam = 403").await.unwrap();
    assert_eq!(c2.query_one("SELECT count(*) FROM verify_heapam('t')", &[]).await.unwrap().get::<_, i64>(0), 0);
    restored.stop().await;
    cluster.stop().await;
    std::fs::remove_dir_all(top).unwrap();
}

async fn engine_db(c: &Cluster) -> tokio_postgres::Client {
    let (client, conn) = c.connect_config(crate::pg::ENGINE_DB).connect(NoTls).await.unwrap();
    tokio::spawn(conn);
    client
}

async fn hub_db(c: &Cluster) -> tokio_postgres::Client {
    let (client, conn) = c.connect_config("orgtree_mailhub").connect(NoTls).await.unwrap();
    tokio::spawn(conn);
    client
}

async fn slugs(c: &tokio_postgres::Client) -> Vec<(String, bool)> {
    c.query("SELECT slug, killswitch IS NOT NULL FROM ot.orgs ORDER BY slug", &[]).await.unwrap().iter().map(|r| (r.get(0), r.get(1))).collect()
}

/// Everything into a new folder, then the database alone in place of the one in use.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs PostgreSQL and the backup helper"]
async fn restored_data_starts_with_every_organization_stopped() {
    let top = std::env::temp_dir().join(crate::util::uid("restore-cluster-"));
    let data = top.join("data");
    for f in ["scratch/one/a/note.md", "scratch/two/b/note.md"] {
        std::fs::create_dir_all(data.join(f).parent().unwrap()).unwrap();
        std::fs::write(data.join(f), f).unwrap();
    }
    let here = cfg(data.clone());
    let mut cluster = Cluster::start(&here, &|_| {}).await.unwrap();
    cluster.ensure_database(crate::pg::ENGINE_DB).await.unwrap();
    let mut c = engine_db(&cluster).await;
    crate::migrate::run(&mut c, &|_| {}).await.unwrap();
    c.batch_execute("INSERT INTO ot.orgs (uuid, slug, name) VALUES (gen_random_uuid(), 'one', 'One'), (gen_random_uuid(), 'two', 'Two')").await.unwrap();
    let token = CancellationToken::new();
    let mut h = helper::Helper::open(&helper::program(std::path::Path::new("")), &top.join("repo"), "test-key", true, false, token.clone()).await.unwrap();
    let plan = Plan { data_root: data.clone(), cluster_data: cluster.data_dir.clone(), db: cluster.connect_config("postgres"), run: "r1".into(), series: "s".into(), by: "user".into(),
        left_out: BTreeSet::from(["two".to_string()]), left_out_files: vec![], partial: false };
    // what waits for the next start belongs to no backup: this order would reach into the restored data
    std::fs::create_dir_all(data.join("pg/restored-x")).unwrap();
    std::fs::write(data.join("pg/restored-x/PG_VERSION"), "18").unwrap();
    std::fs::write(data.join("pg/swap.json"), json!({"data": "restored-x"}).to_string()).unwrap();
    let info = make(&plan, &mut h, &token, &mut |_| {}).await.unwrap();
    finish(&mut h, &info).await.unwrap();
    std::fs::remove_file(data.join("pg/swap.json")).unwrap();
    // after the backup: gone from what comes back
    c.batch_execute("INSERT INTO ot.orgs (uuid, slug, name) VALUES (gen_random_uuid(), 'zz-later', 'Later')").await.unwrap();

    let back = top.join("back");
    restore::prepare(&back, &info).unwrap();
    let done = restore::everything(&mut h, &here, &info, &back, &mut |_| {}).await.unwrap();
    assert_eq!(done["problems"], json!([]));
    assert!(!back.join("pg/swap.json").exists() && !back.join("pg/restored-x").exists());
    let there = cfg(back.clone());
    let mut restored = Cluster::start(&there, &|_| {}).await.unwrap();
    let mut c2 = engine_db(&restored).await;
    crate::migrate::run(&mut c2, &|_| {}).await.unwrap();
    let r = restore::first_start(&there, &mut c2).await.unwrap().unwrap();
    assert_eq!(slugs(&c2).await, [("one".to_string(), true), ("two".to_string(), true)]);
    assert!(back.join("scratch/one/a/note.md").is_file() && back.join("scratch/two/NOT-IN-THE-BACKUP.md").is_file());
    assert_eq!(c2.query_one("SELECT count(*) FROM ot.events WHERE op = 'backup_restored'", &[]).await.unwrap().get::<_, i64>(0), 2);
    assert_eq!(restore::hub_id(&there), Some(r.id));
    // once
    assert!(restore::first_start(&there, &mut c2).await.unwrap().is_none());
    restored.stop().await;

    restore::database_only(&mut h, &here, &info, &mut |_| {}).await.unwrap();
    assert_eq!(slugs(&c).await.len(), 3, "the one in use is not touched while it runs");
    drop(c);
    cluster.stop().await;
    restore::swap_if_waiting(&here).unwrap();
    let mut cluster = Cluster::start(&here, &|_| {}).await.unwrap();
    let mut c = engine_db(&cluster).await;
    assert!(restore::first_start(&here, &mut c).await.unwrap().unwrap().database_only);
    assert_eq!(slugs(&c).await, [("one".to_string(), true), ("two".to_string(), true)]);
    assert!(data.join("scratch/two/b/note.md").is_file(), "folders stay as they are");
    assert_eq!(restore::replaced(&here).len(), 1);
    drop(c);
    cluster.stop().await;
    std::fs::remove_dir_all(top).unwrap();
}

/// A file of the database that cannot be read: no backup, not one that is "complete except for 1 file".
#[cfg(windows)]
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs PostgreSQL and the backup helper"]
async fn an_unreadable_database_file_ends_the_run() {
    use std::os::windows::fs::OpenOptionsExt;
    let top = std::env::temp_dir().join(crate::util::uid("backup-locked-"));
    let data = top.join("data");
    std::fs::create_dir_all(data.join("scratch")).unwrap();
    let mut cluster = Cluster::start(&cfg(data.clone()), &|_| {}).await.unwrap();
    let odd = cluster.data_dir.join("base/not-readable");
    std::fs::write(&odd, "x").unwrap();
    let held = std::fs::File::options().read(true).share_mode(0).open(&odd).unwrap();
    let token = CancellationToken::new();
    let mut h = helper::Helper::open(&helper::program(std::path::Path::new("")), &top.join("repo"), "test-key", true, false, token.clone()).await.unwrap();
    let plan = Plan { data_root: data.clone(), cluster_data: cluster.data_dir.clone(), db: cluster.connect_config("postgres"), run: "r1".into(), series: "s".into(), by: "user".into(),
        left_out: BTreeSet::new(), left_out_files: vec![], partial: false };
    let e = make(&plan, &mut h, &token, &mut |_| {}).await.unwrap_err().to_string();
    assert!(e.contains("could not be saved") && e.contains("not-readable"), "{e}");
    assert_eq!(h.call(json!({"cmd": "list"}), &mut |_| {}).await.unwrap()["backups"], json!([]));
    drop(held);
    cluster.stop().await;
    drop(h);
    std::fs::remove_dir_all(top).unwrap();
}

/// One small backup of `series`, without a database.
async fn small(h: &mut helper::Helper, src: &std::path::Path, series: &str, run: &str, partial: bool) {
    std::fs::write(src.join("f"), run.repeat(2000)).unwrap();
    let p = h.call(json!({"cmd": "part", "name": format!("settings {series}"), "run": run, "roots": [{"src": src, "as": "data"}]}), &mut |_| {}).await.unwrap();
    finish(h, &json!({"run": run, "series": series, "partial": partial, "stored": 5000, "parts": [p]})).await.unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
}

async fn listed(h: &mut helper::Helper) -> Vec<String> {
    let l = h.call(json!({"cmd": "list"}), &mut |_| {}).await.unwrap();
    let mut v: Vec<String> = l["backups"].as_array().unwrap().iter().map(|b| b["run"].as_str().unwrap().to_string()).collect();
    v.sort();
    v
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the backup helper"]
async fn a_full_disk_and_a_damaged_piece_cost_no_good_backup() {
    let top = std::env::temp_dir().join(crate::util::uid("backup-full-"));
    let (src, repo) = (top.join("src"), top.join("repo"));
    std::fs::create_dir_all(&src).unwrap();
    let none = BTreeSet::new();
    let mut h = helper::Helper::open(&helper::program(std::path::Path::new("")), &repo, "test-key", true, false, CancellationToken::new()).await.unwrap();
    for (series, run) in [("B", "b1"), ("B", "b2"), ("B", "b3"), ("A", "a1"), ("A", "a2"), ("A", "a3"), ("A", "a4")] {
        small(&mut h, &src, series, run, false).await;
    }
    service::sound(&mut h, 0, 1, &mut |_| {}).await.unwrap();
    // room for a backup, but less than a tenth of the disk: this installation's oldest go, never its last two
    service::before(&mut h, "A", &none, (0, 0), &|| Some((5 << 30, 100 << 30))).await.unwrap();
    assert_eq!(listed(&mut h).await, ["a3", "a4", "b1", "b2", "b3"]);
    // no room at all: nothing more goes, and it says what is missing
    let e = service::before(&mut h, "A", &none, (0, 0), &|| Some((1 << 20, 100 << 30))).await.unwrap_err().to_string();
    assert!(e.contains("too few"), "{e}");
    let e = service::before(&mut h, "new", &none, (8 << 30, 0), &|| Some((2 << 30, 100 << 30))).await.unwrap_err().to_string();
    assert!(e.contains("8.6 GB") && e.contains("too few"), "{e}");
    assert_eq!(listed(&mut h).await, ["a3", "a4", "b1", "b2", "b3"]);

    // the test start of the database needs room too
    let e = service::before(&mut h, "A", &none, (0, 9 << 30), &|| Some((5 << 30, 40 << 30))).await.unwrap_err().to_string();
    assert!(e.contains("10.7 GB"), "{e}");

    // two by hand without an organization, and two that a check found bad, on top: the complete good ones still stay
    for (run, partial) in [("a5", true), ("a6", true), ("a7", false), ("a8", false)] {
        small(&mut h, &src, "A", run, partial).await;
    }
    service::sound(&mut h, 0, 1, &mut |_| {}).await.unwrap();
    let bad = BTreeSet::from(["a7".to_string(), "a8".to_string()]);
    service::before(&mut h, "A", &bad, (0, 0), &|| Some((5 << 30, 100 << 30))).await.unwrap();
    assert_eq!(listed(&mut h).await, ["a3", "a4", "a7", "a8", "b1", "b2", "b3"]);
    h.call(json!({"cmd": "forget", "runs": ["a7", "a8"]}), &mut |_| {}).await.unwrap();

    // one piece goes bad: every night fails, also on a nearly full disk, and all backups stay
    let mut packs: Vec<_> = std::fs::read_dir(repo.join("data")).unwrap().flatten().flat_map(|d| std::fs::read_dir(d.path()).unwrap().flatten()).map(|e| e.path()).collect();
    packs.sort();
    let mut bytes = std::fs::read(&packs[0]).unwrap();
    bytes[0] ^= 1;
    std::fs::write(&packs[0], bytes).unwrap();
    assert!(service::sound(&mut h, 0, 1, &mut |_| {}).await.unwrap_err().to_string().contains("damaged"));
    for _ in 0..3 {
        let e = service::before(&mut h, "A", &none, (0, 0), &|| Some((5 << 30, 100 << 30))).await.unwrap_err().to_string();
        assert!(e.contains("1 stored pieces") && e.contains("nothing more is deleted"), "{e}");
    }
    assert_eq!(listed(&mut h).await, ["a3", "a4", "b1", "b2", "b3"]);
    drop(h);
    std::fs::remove_dir_all(top).unwrap();
}

/// An update whose second migration fails at every start, and then back to a version that knows nothing of restores.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs PostgreSQL"]
async fn after_failed_updates_the_older_version_gets_its_database_with_everything_stopped() {
    let top = std::env::temp_dir().join(crate::util::uid("go-back-cluster-"));
    let here = cfg(top.join("data"));
    let mut cluster = Cluster::start(&here, &|_| {}).await.unwrap();
    cluster.ensure_database(crate::pg::ENGINE_DB).await.unwrap();
    let mut c = engine_db(&cluster).await;
    crate::migrate::run(&mut c, &|_| {}).await.unwrap();
    c.batch_execute("INSERT INTO ot.orgs (uuid, slug, name) VALUES (gen_random_uuid(), 'one', 'One')").await.unwrap();
    // a hub that the older version could not go on with
    connect(&cluster).await.batch_execute("CREATE DATABASE orgtree_mailhub").await.unwrap();
    hub_db(&cluster).await.batch_execute("CREATE TABLE hub_meta(k text PRIMARY KEY, v jsonb)").await.unwrap();
    drop(c);
    cluster.stop().await;
    for start in 0..3 {
        // the first of its migrations went in at the first start
        let was = json!({"version": "4.19.0", "migration": if start == 0 { "0118_net_unsent" } else { "0119" }, "for": "4.21.0"});
        let copy = before_update::take(&cluster.data_dir, &here.path("pg"), &was, |_| None, &Default::default()).unwrap();
        assert_eq!(copy.is_some(), start == 0);
        cluster = Cluster::start(&here, &|_| {}).await.unwrap();
        engine_db(&cluster).await.batch_execute(&format!("CREATE TABLE ot.half_an_update_{start}()")).await.unwrap();
        cluster.stop().await;
    }

    // beside the running database, as the settings do it
    cluster = Cluster::start(&here, &|_| {}).await.unwrap();
    let info = restore::prepare_to_go_back(&here).await.unwrap();
    assert!(info["hub_off"].as_str().unwrap().contains("too old"), "{info}");
    assert_eq!(slugs(&engine_db(&cluster).await).await, [("one".to_string(), false)], "the one in use is not touched");
    cluster.stop().await;
    restore::go_back(&here).unwrap();

    let mut cluster = Cluster::start(&here, &|_| {}).await.unwrap();
    let c = engine_db(&cluster).await;
    assert_eq!(slugs(&c).await, [("one".to_string(), true)]);
    assert_eq!(c.query_one("SELECT count(*) FROM pg_tables WHERE tablename LIKE 'half_an_update%'", &[]).await.unwrap().get::<_, i64>(0), 0);
    assert!(!c.query_one("SELECT datallowconn FROM pg_database WHERE datname = 'orgtree_mailhub'", &[]).await.unwrap().get::<_, bool>(0));
    assert_eq!(restore::hub_id(&here).as_deref(), info["prepared"].as_str());
    drop(c);
    cluster.stop().await;
    std::fs::remove_dir_all(top).unwrap();
}

/// Back to a version whose hub can go on: its numbers are ahead, and it stays open. ORGTREE_HUB_BIN names a hub with
/// the `restored` command.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs PostgreSQL and a mail hub"]
async fn the_older_versions_hub_goes_on_with_its_numbers_ahead() {
    let top = std::env::temp_dir().join(crate::util::uid("go-back-hub-"));
    let here = cfg(top.join("data"));
    let mut cluster = Cluster::start(&here, &|_| {}).await.unwrap();
    cluster.ensure_database(crate::pg::ENGINE_DB).await.unwrap();
    crate::migrate::run(&mut engine_db(&cluster).await, &|_| {}).await.unwrap();
    // as `mailhub::ensure_database` makes them: the database is there before any hub has used it
    let admin = connect(&cluster).await;
    admin.batch_execute("CREATE ROLE orgtree_mailhub LOGIN PASSWORD 'pw'").await.unwrap();
    admin.batch_execute("CREATE DATABASE orgtree_mailhub OWNER orgtree_mailhub").await.unwrap();
    drop(admin);
    let creds = cluster.cluster_dir.join("secrets/credentials.json");
    let mut c: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&creds).unwrap()).unwrap();
    c["orgtree_mailhub"] = json!("pw");
    std::fs::write(&creds, c.to_string()).unwrap();
    let was = json!({"version": "4.20.0", "migration": "0122_hub_agent_invites", "for": "4.21.0"});
    cluster.stop().await;
    before_update::take(&cluster.data_dir, &here.path("pg"), &was, |_| None, &Default::default()).unwrap().unwrap();
    assert!(restore::prepare_to_go_back(&here).await.unwrap()["hub_off"].is_null(), "a hub that never ran is no reason");
    std::fs::remove_dir_all(here.path("pg/before-update")).unwrap();

    let mut cluster = Cluster::start(&here, &|_| {}).await.unwrap();
    let made = tokio::process::Command::new(std::env::var_os("ORGTREE_HUB_BIN").expect("ORGTREE_HUB_BIN")).arg("migrate")
        .env("HUB_DATABASE_URL", format!("postgres://orgtree_mailhub@127.0.0.1:{}/orgtree_mailhub", cluster.port)).env("HUB_DATABASE_PASSWORD", "pw").output().await.unwrap();
    assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
    // what Mail hub 2.14.0 writes at each start
    hub_db(&cluster).await.batch_execute("INSERT INTO mailhub.hub_meta (k, v) VALUES ('hub_slug', '\"test\"')").await.unwrap();
    cluster.stop().await;
    before_update::take(&cluster.data_dir, &here.path("pg"), &was, |_| None, &Default::default()).unwrap().unwrap();
    let info = restore::prepare_to_go_back(&here).await.unwrap();
    assert!(info["hub_off"].is_null(), "{info}");
    restore::go_back(&here).unwrap();
    let mut cluster = Cluster::start(&here, &|_| {}).await.unwrap();
    let h = hub_db(&cluster).await;
    let id: String = h.query_one("SELECT v->>'id' FROM mailhub.hub_meta WHERE k = 'restored'", &[]).await.unwrap().get(0);
    assert_eq!(Some(id.as_str()), info["prepared"].as_str());
    assert!(h.query_one("SELECT last_value FROM mailhub.roster_seq", &[]).await.unwrap().get::<_, i64>(0) > 1 << 40);
    drop(h);
    cluster.stop().await;
    std::fs::remove_dir_all(top).unwrap();
}
