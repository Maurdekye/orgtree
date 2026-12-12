//! Persisted per-panel custom app file-reference cap (2^31-1 = 2,147,483,647;
//! USER 2026-12-12 mcd180345377d + me3ef2f33bd58) and dedup lookup index
//! (`0103_custom_app_file_refs_lookup`).
//!
//! Synthetic PG fixture in the style of `outbox_db_tests.rs` and
//! `topics_db_tests.rs`: a throwaway cluster and role named `file_refs_fixture`
//! (`ORGTREE_FILE_REFS_TEST_URL`) and optional owned output root
//! (`ORGTREE_FILE_REFS_TEST_ROOT`, where the 100k test writes
//! `file-refs-100k.json`). Run with `--ignored --test-threads=1`, never against
//! an ambient database.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;
use serde_json::{json, Value};
use tokio_postgres::NoTls;
use crate::engine::Engine;
use super::bridge::{Bound, Registry as HostRegistry};

const DEDUP_EXPLAIN_SQL: &str = "EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON) SELECT id FROM ot.custom_app_file_refs WHERE org_id=$1 AND app_id=$2 AND panel_id=$3 AND app_rev=$4 AND grant_id=$5 AND md5(path)=md5($6) AND path=$6 LIMIT 1";
const COUNT_EXPLAIN_SQL: &str = "EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON) SELECT count(*) FROM ot.custom_app_file_refs WHERE org_id=$1 AND app_id=$2 AND panel_id=$3";

struct TempRoot(Option<PathBuf>);
impl Drop for TempRoot {
    fn drop(&mut self) {
        if let Some(dir) = self.0.take() {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

struct World {
    e: Arc<Engine>,
    org_id: i64,
    bound_p1: Bound,
    bound_p2: Bound,
    granted: PathBuf,
    _temp: TempRoot,
}

#[nolog]
async fn world(db: &str) -> World {
    let url = std::env::var("ORGTREE_FILE_REFS_TEST_URL").expect("explicit synthetic fixture URL");
    let mut cfg: tokio_postgres::Config = url.parse().unwrap();
    assert_eq!(cfg.get_user(), Some("file_refs_fixture"), "the owned fixture role only");
    let (admin, conn) = cfg.connect(NoTls).await.unwrap();
    tokio::spawn(async move { let _ = conn.await; });
    admin.batch_execute(&format!("DROP DATABASE IF EXISTS {db}")).await.unwrap();
    admin.batch_execute(&format!("CREATE DATABASE {db}")).await.unwrap();
    cfg.dbname(db);
    let (mut client, conn) = cfg.connect(NoTls).await.unwrap();
    tokio::spawn(async move { let _ = conn.await; });
    crate::migrate::run(&mut client, &|_| {}).await.unwrap();
    let org_id: i64 = client
        .query_one("INSERT INTO ot.orgs(uuid,slug,name) VALUES(gen_random_uuid(),'file-refs-fixture','fixture') RETURNING id", &[])
        .await
        .unwrap()
        .get(0);
    let (root, temp) = match std::env::var("ORGTREE_FILE_REFS_TEST_ROOT") {
        Ok(dir) if !dir.trim().is_empty() => (PathBuf::from(dir).join(db), TempRoot(None)),
        _ => {
            let dir = std::env::temp_dir().join(crate::util::uid(&format!("file-refs-{db}-")));
            std::fs::create_dir_all(&dir).unwrap();
            (dir.clone(), TempRoot(Some(dir)))
        }
    };
    let granted = root.join("granted");
    let granted_raw = granted.to_string_lossy().to_string();
    client
        .execute(
            "INSERT INTO ot.custom_apps (org_id, id, name, html, created_by, capabilities, permissions) VALUES ($1, 'files', 'Files', '<p>x</p>', 'fixture', '[\"files.read\"]', '{\"files.read\":\"allow\"}')",
            &[&org_id],
        )
        .await
        .unwrap();
    client
        .execute(
            "INSERT INTO ot.custom_panels (org_id, id, app_id, label, is_open) VALUES ($1, 'files-panel-1', 'files', 'Panel 1', false), ($1, 'files-panel-2', 'files', 'Panel 2', false)",
            &[&org_id],
        )
        .await
        .unwrap();
    client
        .execute(
            "INSERT INTO ot.custom_app_file_grants (org_id, app_id, id, app_rev, scope, path, mode) VALUES ($1, 'files', 'app-grant-fixture', 1, 'folder', $2, 'read')",
            &[&org_id, &granted_raw],
        )
        .await
        .unwrap();

    let mut engine = Engine::for_tests(root);
    let mgr = deadpool_postgres::Manager::from_config(
        cfg,
        NoTls,
        deadpool_postgres::ManagerConfig { recycling_method: deadpool_postgres::RecyclingMethod::Fast },
    );
    Arc::get_mut(&mut engine).unwrap().db = deadpool_postgres::Pool::builder(mgr)
        .max_size(4)
        .runtime(deadpool_postgres::Runtime::Tokio1)
        .build()
        .unwrap();
    let handle = crate::orgs::provisional(org_id, "fixture".into(), "file-refs-fixture".into(), "fixture".into());
    engine.orgs.insert(handle);

    let hosts = HostRegistry::default();
    let gate = hosts.gate(org_id, "files").unwrap();
    let bound_p1 = Bound { org: org_id, app: "files".into(), panel: "files-panel-1".into(), rev: 1, generation: 1, gate: gate.clone() };
    let bound_p2 = Bound { org: org_id, app: "files".into(), panel: "files-panel-2".into(), rev: 1, generation: 1, gate };
    World { e: engine, org_id, bound_p1, bound_p2, granted, _temp: temp }
}

#[nolog]
fn plan_uses_index(node: &Value, index_name: &str) -> bool {
    if node["Index Name"].as_str() == Some(index_name) {
        return true;
    }
    if let Some(arr) = node.as_array() {
        return arr.iter().any(|item| plan_uses_index(item, index_name));
    }
    if let Some(plan) = node.get("Plan") {
        if plan_uses_index(plan, index_name) {
            return true;
        }
    }
    if let Some(children) = node["Plans"].as_array() {
        return children.iter().any(|child| plan_uses_index(child, index_name));
    }
    false
}

#[nolog]
fn plan_has_seq_scan(node: &Value) -> bool {
    if node["Node Type"].as_str() == Some("Seq Scan") {
        return true;
    }
    if let Some(arr) = node.as_array() {
        return arr.iter().any(plan_has_seq_scan);
    }
    if let Some(plan) = node.get("Plan") {
        if plan_has_seq_scan(plan) {
            return true;
        }
    }
    if let Some(children) = node["Plans"].as_array() {
        return children.iter().any(plan_has_seq_scan);
    }
    false
}

#[nolog]
fn plan_exec_ms(plan: &Value) -> f64 {
    plan.as_array()
        .and_then(|a| a.first())
        .and_then(|v| v["Execution Time"].as_f64())
        .unwrap_or(-1.0)
}

#[nolog]
fn plan_scan_node(node: &Value) -> Option<String> {
    if let Some(arr) = node.as_array() {
        return arr.iter().find_map(plan_scan_node);
    }
    if let Some(plan) = node.get("Plan") {
        return plan_scan_node(plan);
    }
    if let Some(nt) = node["Node Type"].as_str() {
        if nt.contains("Scan") {
            return Some(match node["Index Name"].as_str() {
                Some(idx) => format!("{nt} ({idx})"),
                None => nt.to_string(),
            });
        }
    }
    node["Plans"].as_array().and_then(|children| children.iter().find_map(plan_scan_node))
}

#[test]
fn persisted_panel_file_ref_cap_is_i32_max_and_lookup_migration_is_registered() {
    let (_, sql) = crate::migrate::MIGRATIONS
        .iter()
        .find(|(name, _)| *name == "0103_custom_app_file_refs_lookup")
        .expect("0103_custom_app_file_refs_lookup migration must be registered");
    assert!(sql.contains("custom_app_file_refs_lookup"), "missing index name: {sql}");
    assert!(
        sql.contains("(org_id, app_id, panel_id, app_rev, grant_id, md5(path))"),
        "missing expected lookup index columns: {sql}"
    );
    let src = include_str!("file_access.rs");
    assert!(!src.contains("count>=1024"), "old 1024 persisted cap still present");
    assert!(!src.contains("at most 1024 file references"), "old 1024 refusal text still present");
    assert!(src.contains("i32::MAX"), "persisted cap must use i32::MAX (2^31-1)");
    assert!(src.contains("md5(path)=md5($6)"), "dedup query must probe md5(path) index");
    assert!(src.contains("const REGISTRY_MAX:usize=4096;"), "engine-wide Allow-once REGISTRY_MAX must remain 4096");
}

#[tokio::test]
#[ignore = "requires owned disposable file_refs_fixture cluster; never an ambient DB"]
#[nolog]
async fn panel_stores_more_than_1024_persisted_file_references() {
    let w = world("file_refs_over_1024").await;
    let mut ids = HashSet::new();
    let mut mid_id = String::new();
    let mut last_id = String::new();
    let mut last_path = PathBuf::new();

    for i in 0..1025usize {
        let p = w.granted.join(format!("file_{i:04}.txt"));
        let r = super::stored_reference(&w.e, &w.bound_p1, "app-grant-fixture", &p)
            .await
            .unwrap_or_else(|e| panic!("stored_reference failed at ref #{}: {e}", i + 1));
        assert!(ids.insert(r.id.clone()), "duplicate id generated at ref #{}", i + 1);
        if i == 500 {
            mid_id = r.id.clone();
        }
        if i == 1024 {
            last_id = r.id;
            last_path = p;
        }
    }
    assert_eq!(ids.len(), 1025);

    // 1,025th reference resolves cleanly via reference()
    let loaded = super::reference(&w.e, &w.bound_p1, &last_id).await.unwrap();
    assert_eq!(loaded.path, last_path);
    assert_eq!(loaded.grant, "app-grant-fixture");

    // Re-storing an existing path deduplicates without adding a new row
    let dup = super::stored_reference(&w.e, &w.bound_p1, "app-grant-fixture", &w.granted.join("file_0500.txt"))
        .await
        .unwrap();
    assert_eq!(dup.id, mid_id);

    // A second panel gets its own isolated reference for the same path
    let other = super::stored_reference(&w.e, &w.bound_p2, "app-grant-fixture", &w.granted.join("file_0000.txt"))
        .await
        .unwrap();
    assert!(!ids.contains(&other.id));

    let client = w.e.db.get().await.unwrap();
    let p1_count: i64 = client
        .query_one(
            "SELECT count(*) FROM ot.custom_app_file_refs WHERE org_id=$1 AND app_id='files' AND panel_id='files-panel-1'",
            &[&w.org_id],
        )
        .await
        .unwrap()
        .get(0);
    let p2_count: i64 = client
        .query_one(
            "SELECT count(*) FROM ot.custom_app_file_refs WHERE org_id=$1 AND app_id='files' AND panel_id='files-panel-2'",
            &[&w.org_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(p1_count, 1025);
    assert_eq!(p2_count, 1);

    // Confirm EXPLAIN uses the dedup lookup index
    client.batch_execute("ANALYZE ot.custom_app_file_refs").await.unwrap();
    let probe_path = w.granted.join("file_0500.txt").to_string_lossy().to_string();
    let plan: Value = client
        .query_one(
            DEDUP_EXPLAIN_SQL,
            &[&w.org_id, &"files", &"files-panel-1", &1i64, &"app-grant-fixture", &probe_path],
        )
        .await
        .unwrap()
        .get(0);
    assert!(plan_uses_index(&plan, "custom_app_file_refs_lookup"), "dedup query did not use lookup index: {plan}");
    assert!(!plan_has_seq_scan(&plan), "dedup query fell back to Seq Scan: {plan}");
}

#[tokio::test]
#[ignore = "requires owned disposable file_refs_fixture cluster; never an ambient DB"]
#[nolog]
async fn panel_stored_reference_at_100k_existing_refs_is_fast_and_indexed() {
    let w = world("file_refs_100k").await;
    let prefix = format!("{}{}", w.granted.to_string_lossy(), std::path::MAIN_SEPARATOR);
    {
        let client = w.e.db.get().await.unwrap();
        client
            .execute(
                "INSERT INTO ot.custom_app_file_refs (org_id, app_id, panel_id, id, app_rev, grant_id, path) \
                 SELECT $1, 'files', 'files-panel-1', 'app-file' || lpad(to_hex(g), 12, '0'), 1, 'app-grant-fixture', $2 || 'file_' || g || '.txt' \
                 FROM generate_series(1, 100000) g",
                &[&w.org_id, &prefix],
            )
            .await
            .unwrap();
        client.batch_execute("ANALYZE ot.custom_app_file_refs").await.unwrap();
    }

    // Warm the pool connection once before timing
    let existing_50k = w.granted.join("file_50000.txt");
    let _warm = super::stored_reference(&w.e, &w.bound_p1, "app-grant-fixture", &existing_50k)
        .await
        .unwrap();

    // 1. BEFORE VACUUM: time one new stored_reference() and one duplicate stored_reference()
    let new_before_path = w.granted.join("brand_new_before_vac.txt");
    let t0 = Instant::now();
    let new_before = super::stored_reference(&w.e, &w.bound_p1, "app-grant-fixture", &new_before_path)
        .await
        .expect("stored_reference at 100,000 existing refs must succeed");
    let new_before_ms = t0.elapsed().as_secs_f64() * 1000.0;

    let t1 = Instant::now();
    let dup_before = super::stored_reference(&w.e, &w.bound_p1, "app-grant-fixture", &existing_50k)
        .await
        .unwrap();
    let dup_before_ms = t1.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(dup_before.id, "app-file00000000c350");

    let (dedup_miss_before, dedup_hit_before, count_before) = {
        let client = w.e.db.get().await.unwrap();
        let miss_raw = w.granted.join("never_seen_before_vac.txt").to_string_lossy().to_string();
        let hit_raw = existing_50k.to_string_lossy().to_string();
        let p_miss: Value = client
            .query_one(DEDUP_EXPLAIN_SQL, &[&w.org_id, &"files", &"files-panel-1", &1i64, &"app-grant-fixture", &miss_raw])
            .await
            .unwrap()
            .get(0);
        let p_hit: Value = client
            .query_one(DEDUP_EXPLAIN_SQL, &[&w.org_id, &"files", &"files-panel-1", &1i64, &"app-grant-fixture", &hit_raw])
            .await
            .unwrap()
            .get(0);
        let p_cnt: Value = client
            .query_one(COUNT_EXPLAIN_SQL, &[&w.org_id, &"files", &"files-panel-1"])
            .await
            .unwrap()
            .get(0);
        (p_miss, p_hit, p_cnt)
    };

    // 2. AFTER VACUUM ANALYZE: time one new stored_reference() and one duplicate stored_reference()
    {
        let client = w.e.db.get().await.unwrap();
        client.batch_execute("VACUUM ANALYZE ot.custom_app_file_refs").await.unwrap();
    }

    let new_after_path = w.granted.join("brand_new_after_vac.txt");
    let t2 = Instant::now();
    let new_after = super::stored_reference(&w.e, &w.bound_p1, "app-grant-fixture", &new_after_path)
        .await
        .unwrap();
    let new_after_ms = t2.elapsed().as_secs_f64() * 1000.0;
    assert_ne!(new_after.id, new_before.id);

    let existing_75k = w.granted.join("file_75000.txt");
    let t3 = Instant::now();
    let dup_after = super::stored_reference(&w.e, &w.bound_p1, "app-grant-fixture", &existing_75k)
        .await
        .unwrap();
    let dup_after_ms = t3.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(dup_after.id, "app-file0000000124f8");

    let (dedup_miss_after, dedup_hit_after, count_after, total_rows) = {
        let client = w.e.db.get().await.unwrap();
        let miss_raw = w.granted.join("never_seen_after_vac.txt").to_string_lossy().to_string();
        let hit_raw = existing_75k.to_string_lossy().to_string();
        let p_miss: Value = client
            .query_one(DEDUP_EXPLAIN_SQL, &[&w.org_id, &"files", &"files-panel-1", &1i64, &"app-grant-fixture", &miss_raw])
            .await
            .unwrap()
            .get(0);
        let p_hit: Value = client
            .query_one(DEDUP_EXPLAIN_SQL, &[&w.org_id, &"files", &"files-panel-1", &1i64, &"app-grant-fixture", &hit_raw])
            .await
            .unwrap()
            .get(0);
        let p_cnt: Value = client
            .query_one(COUNT_EXPLAIN_SQL, &[&w.org_id, &"files", &"files-panel-1"])
            .await
            .unwrap()
            .get(0);
        let total: i64 = client
            .query_one(
                "SELECT count(*) FROM ot.custom_app_file_refs WHERE org_id=$1 AND app_id='files' AND panel_id='files-panel-1'",
                &[&w.org_id],
            )
            .await
            .unwrap()
            .get(0);
        (p_miss, p_hit, p_cnt, total)
    };
    assert_eq!(total_rows, 100_002);

    let receipt = json!({
        "existing_refs_seeded": 100000,
        "final_refs_count": total_rows,
        "stored_reference_new_before_vacuum_ms": new_before_ms,
        "stored_reference_dup_before_vacuum_ms": dup_before_ms,
        "stored_reference_new_after_vacuum_ms": new_after_ms,
        "stored_reference_dup_after_vacuum_ms": dup_after_ms,
        "explain_dedup_miss_before_vacuum": {
            "scan": plan_scan_node(&dedup_miss_before),
            "execution_ms": plan_exec_ms(&dedup_miss_before),
            "uses_lookup_index": plan_uses_index(&dedup_miss_before, "custom_app_file_refs_lookup"),
            "has_seq_scan": plan_has_seq_scan(&dedup_miss_before),
        },
        "explain_dedup_hit_before_vacuum": {
            "scan": plan_scan_node(&dedup_hit_before),
            "execution_ms": plan_exec_ms(&dedup_hit_before),
            "uses_lookup_index": plan_uses_index(&dedup_hit_before, "custom_app_file_refs_lookup"),
            "has_seq_scan": plan_has_seq_scan(&dedup_hit_before),
        },
        "explain_count_before_vacuum": {
            "scan": plan_scan_node(&count_before),
            "execution_ms": plan_exec_ms(&count_before),
        },
        "explain_dedup_miss_after_vacuum": {
            "scan": plan_scan_node(&dedup_miss_after),
            "execution_ms": plan_exec_ms(&dedup_miss_after),
            "uses_lookup_index": plan_uses_index(&dedup_miss_after, "custom_app_file_refs_lookup"),
            "has_seq_scan": plan_has_seq_scan(&dedup_miss_after),
        },
        "explain_dedup_hit_after_vacuum": {
            "scan": plan_scan_node(&dedup_hit_after),
            "execution_ms": plan_exec_ms(&dedup_hit_after),
            "uses_lookup_index": plan_uses_index(&dedup_hit_after, "custom_app_file_refs_lookup"),
            "has_seq_scan": plan_has_seq_scan(&dedup_hit_after),
        },
        "explain_count_after_vacuum": {
            "scan": plan_scan_node(&count_after),
            "execution_ms": plan_exec_ms(&count_after),
        },
    });
    if let Ok(out_root) = std::env::var("ORGTREE_FILE_REFS_TEST_ROOT") {
        if !out_root.trim().is_empty() {
            let dir = PathBuf::from(&out_root);
            std::fs::create_dir_all(&dir).unwrap();
            let path = dir.join("file-refs-100k.json");
            std::fs::write(&path, serde_json::to_string_pretty(&receipt).unwrap()).unwrap();
        }
    }
    println!("FILE_REFS_100K_RECEIPT {receipt}");

    for (label, plan) in [
        ("dedup_miss_before_vacuum", &dedup_miss_before),
        ("dedup_hit_before_vacuum", &dedup_hit_before),
        ("dedup_miss_after_vacuum", &dedup_miss_after),
        ("dedup_hit_after_vacuum", &dedup_hit_after),
    ] {
        assert!(plan_uses_index(plan, "custom_app_file_refs_lookup"), "{label} did not use custom_app_file_refs_lookup: {plan}");
        assert!(!plan_has_seq_scan(plan), "{label} used Seq Scan: {plan}");
    }
}

#[test]
fn panel_ref_limit_bounds_and_message() {
    assert_eq!(super::PANEL_REFS_MAX, 2_147_483_647i64);
    assert_eq!(super::PANEL_REFS_MAX, i32::MAX as i64);
    assert_eq!(super::REGISTRY_MAX, 4096);
    assert_eq!(
        DEDUP_EXPLAIN_SQL,
        format!("EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON) {}", super::DEDUP_REF_SQL),
        "EXPLAIN query must stay identical to production DEDUP_REF_SQL"
    );
    assert!(super::check_panel_ref_limit(0, super::PANEL_REFS_MAX).is_ok());
    assert!(super::check_panel_ref_limit(1024, super::PANEL_REFS_MAX).is_ok());
    assert!(super::check_panel_ref_limit(super::PANEL_REFS_MAX - 1, super::PANEL_REFS_MAX).is_ok());

    let at_cap = super::check_panel_ref_limit(super::PANEL_REFS_MAX, super::PANEL_REFS_MAX).unwrap_err();
    match at_cap.downcast_ref::<crate::domain::UserError>() {
        Some(crate::domain::UserError::Conflict(msg)) => {
            assert_eq!(msg, "a panel can remember at most 2147483647 file references");
        }
        other => panic!("expected Conflict refusal at cap, got {other:?}"),
    }
    assert!(super::check_panel_ref_limit(super::PANEL_REFS_MAX + 1, super::PANEL_REFS_MAX).is_err());
}

#[tokio::test]
#[ignore = "requires owned disposable file_refs_fixture cluster; never an ambient DB"]
#[nolog]
async fn panel_refuses_new_ref_at_cap_while_allowing_dedup() {
    let w = world("file_refs_cap_control").await;
    let limit = 5i64;
    let mut stored_ids = Vec::new();
    for i in 0..limit {
        let p = w.granted.join(format!("capped_{i}.txt"));
        let r = super::stored_reference_with_limit(&w.e, &w.bound_p1, "app-grant-fixture", &p, limit)
            .await
            .unwrap();
        stored_ids.push(r.id);
    }

    // Re-opening an already-stored path at the cap returns the existing reference without refusing
    let dup = super::stored_reference_with_limit(
        &w.e,
        &w.bound_p1,
        "app-grant-fixture",
        &w.granted.join("capped_2.txt"),
        limit,
    )
    .await
    .unwrap();
    assert_eq!(dup.id, stored_ids[2]);

    // A new path at the cap refuses with Conflict and inserts no row
    let err = super::stored_reference_with_limit(
        &w.e,
        &w.bound_p1,
        "app-grant-fixture",
        &w.granted.join("capped_overflow.txt"),
        limit,
    )
    .await
    .err()
    .expect("new path at cap must refuse");
    match err.downcast_ref::<crate::domain::UserError>() {
        Some(crate::domain::UserError::Conflict(msg)) => {
            assert_eq!(msg, "a panel can remember at most 5 file references");
        }
        other => panic!("expected Conflict refusal at cap, got {other:?}"),
    }

    // Another panel of the same app still accepts references independently
    let other = super::stored_reference_with_limit(
        &w.e,
        &w.bound_p2,
        "app-grant-fixture",
        &w.granted.join("capped_overflow.txt"),
        limit,
    )
    .await
    .unwrap();
    assert!(!stored_ids.contains(&other.id));

    let client = w.e.db.get().await.unwrap();
    let p1_count: i64 = client
        .query_one(
            "SELECT count(*) FROM ot.custom_app_file_refs WHERE org_id=$1 AND app_id='files' AND panel_id='files-panel-1'",
            &[&w.org_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(p1_count, limit);
}
