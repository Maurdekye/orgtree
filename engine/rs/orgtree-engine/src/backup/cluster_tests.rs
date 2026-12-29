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
    for f in ["scratch/one/a/note.md", "scratch/two/b/note.md", "profiles/p/auth.json", "app-settings.json", "shared-skills/x/SKILL.md", "install.json"] {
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
    let mut plan = Plan { data_root: data.clone(), cluster_data: cluster.data_dir.clone(), db: cluster.connect_config("postgres"), run: String::new(), by: "user".into(),
        left_out: BTreeSet::from(["two".to_string()]), left_out_files: vec![] };
    let mut made = json!(null);
    let mut before = 0i64;
    // the second one is where a file that passes for unchanged would show
    for run in ["r1", "r2"] {
        plan.run = run.into();
        before = c.query_one("SELECT count(*) FROM t", &[]).await.unwrap().get(0);
        made = make(&plan, &mut h, &token, &mut |_| {}).await.unwrap();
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
