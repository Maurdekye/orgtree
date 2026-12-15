//! Synthetic native-history and PostgreSQL custody tests. No ambient database,
//! provider configuration, credentials or installed user history is consulted.
use super::*;
use serde_json::json;

struct Temp(std::path::PathBuf);
impl Temp {
    fn path(&self) -> &std::path::Path {
        &self.0
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn native_fixture() -> (Temp, std::path::PathBuf, rusqlite::Connection) {
    let dir =
        Temp(std::env::temp_dir().join(format!("opencode-mail-fixture-{}", uuid::Uuid::new_v4())));
    std::fs::create_dir(&dir.0).unwrap();
    let path = dir.path().join("opencode.db");
    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute_batch(
        "CREATE TABLE session_v2(id TEXT PRIMARY KEY);
        CREATE TABLE session_inbox(id TEXT PRIMARY KEY, session_id TEXT, type TEXT);
        CREATE TABLE session_message(id TEXT PRIMARY KEY, session_id TEXT, type TEXT);
        INSERT INTO session_v2 VALUES('ses_fixture');",
    )
    .unwrap();
    (dir, path, db)
}

#[test]
fn opencode_mail_native_pending_and_promoted_are_equivalent() {
    let (_dir, path, db) = native_fixture();
    assert_eq!(
        native_evidence(&path, "ses_fixture", "msg_fixture"),
        Evidence::Absent
    );
    db.execute_batch("INSERT INTO session_inbox VALUES('msg_fixture','ses_fixture','user')")
        .unwrap();
    assert_eq!(
        native_evidence(&path, "ses_fixture", "msg_fixture"),
        Evidence::Admitted
    );
    db.execute_batch(
        "BEGIN; INSERT INTO session_message SELECT * FROM session_inbox;
        DELETE FROM session_inbox; COMMIT;",
    )
    .unwrap();
    assert_eq!(
        native_evidence(&path, "ses_fixture", "msg_fixture"),
        Evidence::Admitted
    );
}

#[test]
fn opencode_mail_native_identity_is_exact_and_never_reads_content() {
    let (_dir, path, db) = native_fixture();
    db.execute_batch("INSERT INTO session_message VALUES('msg_fixture','ses_other','user')")
        .unwrap();
    assert_eq!(
        native_evidence(&path, "ses_fixture", "msg_fixture"),
        Evidence::Unknown
    );
    db.execute_batch("UPDATE session_message SET session_id='ses_fixture',type='assistant'")
        .unwrap();
    assert_eq!(
        native_evidence(&path, "ses_fixture", "msg_fixture"),
        Evidence::Unknown
    );
    assert_eq!(
        native_evidence(&path, "missing_session", "msg_other"),
        Evidence::Unknown
    );
}

#[test]
fn opencode_mail_native_missing_corrupt_and_partial_schema_are_unknown() {
    let (dir, path, db) = native_fixture();
    assert_eq!(
        native_evidence(&dir.path().join("missing.db"), "ses_fixture", "msg_fixture"),
        Evidence::Unknown
    );
    assert!(
        !dir.path().join("missing.db").exists(),
        "read-only must not create a DB"
    );
    db.execute_batch("DROP TABLE session_inbox").unwrap();
    assert_eq!(
        native_evidence(&path, "ses_fixture", "msg_fixture"),
        Evidence::Unknown
    );
    drop(db);
    std::fs::write(&path, b"not SQLite").unwrap();
    assert_eq!(
        native_evidence(&path, "ses_fixture", "msg_fixture"),
        Evidence::Unknown
    );
}

#[test]
fn opencode_mail_native_sees_committed_wal_without_changing_it() {
    let (_dir, path, db) = native_fixture();
    db.execute_batch(
        "PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0;
        INSERT INTO session_inbox VALUES('msg_fixture','ses_fixture','user')",
    )
    .unwrap();
    let wal = path.with_extension("db-wal");
    let before = std::fs::read(&wal).unwrap();
    assert_eq!(
        native_evidence(&path, "ses_fixture", "msg_fixture"),
        Evidence::Admitted
    );
    assert_eq!(std::fs::read(&wal).unwrap(), before);
}

#[test]
fn opencode_mail_native_locked_is_bounded_unknown() {
    let (_dir, path, db) = native_fixture();
    db.execute_batch("BEGIN EXCLUSIVE").unwrap();
    let at = std::time::Instant::now();
    assert_eq!(
        native_evidence(&path, "ses_fixture", "msg_fixture"),
        Evidence::Unknown
    );
    assert!(at.elapsed() < std::time::Duration::from_secs(1));
}

#[test]
fn opencode_mail_version_and_request_bounds_fail_closed() {
    assert!(supported(Some("2.0.28")));
    for version in [
        None,
        Some("2.0.27"),
        Some("2.0.29"),
        Some("2.0.28-dev"),
        Some("3.0.0"),
    ] {
        assert!(!supported(version));
    }
    assert!(request(&json!({"protocol":1,"op":"claim","sessionID":"ses_fixture"})).is_some());
    assert!(validate_batch_with_reactions("ses_fixture", "[ORG NOTICES]", &[], &[42]).is_ok());
    assert!(validate_batch_with_reactions("ses_fixture", "[ORG NOTICES]", &[], &[]).is_err());
    for value in [
        json!({"protocol":2,"op":"claim","sessionID":"ses_fixture"}),
        json!({"protocol":1,"op":"claim","sessionID":"../other"}),
        json!({"protocol":1,"op":"ack","sessionID":"ses_fixture","id":"not_message"}),
        json!({"protocol":1,"op":"read","sessionID":"ses_fixture"}),
        json!({"protocol":1,"op":"claim","sessionID":"x".repeat(129)}),
    ] {
        assert!(request(&value).is_none());
    }
}

#[test]
fn opencode_mail_uncertain_warning_survives_typed_events_and_reference_budget() {
    let mail = super::super::prompt::Mail {
        uid: "m_fixture".into(),
        sender: "@system".into(),
        kind: "message".into(),
        body: "x".repeat(200_000),
        at: chrono::DateTime::from_timestamp(0, 0).unwrap(),
        attachments: json!([]),
        notice: false,
        one_time: false,
        urgent: false,
        reply_to: json!(null),
        replies: json!([]),
        ev: json!({"variant":"runtime.restarted"}),
        via_project: None,
        via_project_ack: false, via_project_outside: false,
        uncertain_mid_turn: true,
        dm_panel: false,
        desk: false,
        private_app: false,
        hub_thread: None,
        thread_note: None,
        effort_adjusted: None,
    };
    let result =
        super::super::prompt::batch(&[mail], "", &Default::default(), None, 4096, false).unwrap();
    assert!(result.text.contains(WARNING));
    assert_eq!(result.text.matches(WARNING).count(), 1);
}

/// Deliberately ignored in ordinary workspace runs; the author rig creates a
/// fresh cluster with this exact role and database and runs --ignored explicitly.
#[tokio::test]
#[ignore = "requires isolated opencode_mail_fixture cluster"]
async fn opencode_mail_pg_custody_dnd_order_restart_duplicates_and_atomic_failure() {
    let url =
        std::env::var("ORGTREE_OPENCODE_MAIL_TEST_URL").expect("explicit synthetic URL required");
    let cfg: tokio_postgres::Config = url.parse().unwrap();
    assert_eq!(cfg.get_dbname(), Some("opencode_mail_fixture"));
    assert_eq!(cfg.get_user(), Some("opencode_mail_fixture"));
    let (mut client, connection) = cfg.connect(tokio_postgres::NoTls).await.unwrap();
    let connection = tokio::spawn(async move { connection.await.unwrap() });
    client
        .batch_execute("DROP SCHEMA IF EXISTS ot CASCADE; DROP TABLE IF EXISTS public.ot_migrations")
        .await
        .unwrap();
    crate::migrate::run(&mut client, &|_| {}).await.unwrap();
    client
        .batch_execute(
            "ALTER TABLE ot.convo ADD CONSTRAINT opencode_mail_fixture_reject
               CHECK (NOT (body ? 'synthetic_reject'));
             INSERT INTO ot.orgs(id, uuid, slug, name, settings)
               OVERRIDING SYSTEM VALUE
               VALUES (1, gen_random_uuid(), 'opencode-fixture', 'OpenCode Fixture', '{}');
             INSERT INTO ot.agents(id, org_id, name, state, tier, born, generation)
               OVERRIDING SYSTEM VALUE
               VALUES (1, 1, 'agent-1', 'live', 'opencode', 'synthetic', 1),
                      (2, 1, 'agent-2', 'live', 'opencode', 'synthetic', 1);
             INSERT INTO ot.turns(id, agent_id, started_at, do_not_disturb)
               OVERRIDING SYSTEM VALUE
               VALUES (10, 1, now(), true),
                      (11, 2, now(), false);
             INSERT INTO ot.mail(id, uid, org_id, sender, recipient_kind, recipient_agent_id,
                                 recipient_name, kind, body, urgent, state, ev, extra)
               OVERRIDING SYSTEM VALUE
               VALUES (1, 'm1', 1, 'sender', 'agent', 1, 'agent-1', 'message', 'normal', false, 'pending', '{}', '{}'),
                      (2, 'm2', 1, 'sender', 'agent', 1, 'agent-1', 'message', 'urgent', true, 'pending', '{}', '{}'),
                      (3, 'm3', 1, 'sender', 'agent', 1, 'agent-1', 'message', 'later', false, 'pending', '{}', '{}'),
                      (4, 'm4', 1, 'sender', 'agent', 2, 'agent-2', 'message', 'other agent', false, 'pending', '{}', '{}');
             SELECT setval(pg_get_serial_sequence('ot.orgs', 'id'), 100),
                    setval(pg_get_serial_sequence('ot.agents', 'id'), 100),
                    setval(pg_get_serial_sequence('ot.turns', 'id'), 100),
                    setval(pg_get_serial_sequence('ot.mail', 'id'), 100);",
        )
        .await
        .unwrap();
    let raw = claim(&client, 1, 10).await.unwrap();
    assert_eq!(
        raw.iter()
            .map(|r| r["id"].as_i64().unwrap())
            .collect::<Vec<_>>(),
        vec![2]
    );
    let preview: i64 = client
        .query_one("SELECT count(*) FROM ot.mail WHERE state='delivering'", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(preview, 0, "formatting does not take custody");
    let body = json!({"role":"user","text":"PRIVATE_CANARY","mail_ids":["m2"]});
    let batch = persist(&client, 1, 10, "ses_fixture", "PRIVATE_CANARY", &raw, &body)
        .await
        .unwrap();
    let loaded = load(&client, 1).await.unwrap().unwrap();
    assert_eq!(batch.id, loaded.id, "actor reload retains provider id");
    assert_eq!(batch.text, loaded.text);
    assert!(
        claim(&client, 1, 10).await.unwrap().is_empty(),
        "outstanding custody blocks a second claim"
    );
    assert!(acknowledge(&client, 2, "ses_fixture", &batch.id)
        .await
        .unwrap()
        .is_empty());
    assert!(acknowledge(&client, 1, "wrong", &batch.id)
        .await
        .unwrap()
        .is_empty());
    let mut engine = crate::engine::Engine::for_tests(std::path::PathBuf::new());
    assert!(crate::domain::mail::acknowledge_turn(&engine, &client, 10)
        .await.unwrap().is_empty(), "generic turn completion cannot acknowledge bridge custody");
    assert!(load(&client, 1).await.unwrap().is_some());
    let receipts = acknowledge(&client, 1, "ses_fixture", &batch.id)
        .await
        .unwrap();
    assert_eq!(receipts.len(), 1);
    assert!(acknowledge(&client, 1, "ses_fixture", &batch.id)
        .await
        .unwrap()
        .is_empty());
    assert!(load(&client, 1).await.unwrap().is_none());
    client
        .execute("UPDATE ot.turns SET do_not_disturb=false WHERE id=10", &[])
        .await
        .unwrap();
    let raw = claim(&client, 1, 10).await.unwrap();
    assert_eq!(
        raw.iter()
            .map(|r| r["id"].as_i64().unwrap())
            .collect::<Vec<_>>(),
        vec![1, 3]
    );
    let batch = persist(
        &client,
        1,
        10,
        "ses_fixture",
        "more mail",
        &raw,
        &json!({"role":"user","synthetic_reject":true,"text":"PRIVATE_CANARY"}),
    )
    .await
    .unwrap();
    let failure = acknowledge(&client, 1, "ses_fixture", &batch.id)
        .await
        .unwrap_err();
    assert!(!format!("{failure:?}").contains("PRIVATE_CANARY"));
    assert!(
        load(&client, 1).await.unwrap().is_some(),
        "rollback retains custody"
    );
    let count: i64 = client
        .query_one("SELECT count(*) FROM ot.mail WHERE state='delivered'", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(count, 1, "ack and transcript must roll back together");
    assert!(release(&client, 1, &batch.id, true).await.unwrap());
    assert!(
        !release(&client, 1, &batch.id, true).await.unwrap(),
        "fallback happens once"
    );
    assert!(
        load(&client, 1).await.unwrap().is_none(),
        "no held batch crosses a second turn boundary"
    );
    assert!(
        claim(&client, 1, 10).await.unwrap().is_empty(),
        "ambiguous mail waits for ordinary next-turn delivery"
    );
    let fallback: i64 = client
        .query_one(
            "SELECT count(*) FROM ot.mail WHERE state='pending'
        AND extra->>'opencode_ambiguous'='true'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(fallback, 2);
    let normal: i64 = client
        .query_one(
            "SELECT count(*) FROM ot.mail WHERE recipient_agent_id=2 AND state='pending'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(normal, 1);
    // A DND change/manual read between preview and persistence must reject the
    // whole prefix without claiming its remaining members.
    client
        .batch_execute("UPDATE ot.mail SET extra='{}' WHERE id IN(1,3)")
        .await
        .unwrap();
    let raw = claim(&client, 1, 10).await.unwrap();
    client
        .batch_execute("UPDATE ot.turns SET do_not_disturb=true WHERE id=10")
        .await
        .unwrap();
    assert!(persist(&client, 1, 10, "ses_fixture", "text", &raw, &body)
        .await
        .is_err());
    client
        .batch_execute(
            "UPDATE ot.turns SET do_not_disturb=false WHERE id=10; UPDATE ot.mail SET state='read' WHERE id=1",
        )
        .await
        .unwrap();
    assert!(persist(&client, 1, 10, "ses_fixture", "text", &raw, &body)
        .await
        .is_err());
    let left: String = client
        .query_one("SELECT state FROM ot.mail WHERE id=3", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(left, "pending");
    let raw = claim(&client, 1, 10).await.unwrap();
    let batch = persist(&client, 1, 10, "ses_fixture", "text", &raw, &body)
        .await
        .unwrap();
    let (second, connection2) = cfg.connect(tokio_postgres::NoTls).await.unwrap();
    let connection2 = tokio::spawn(async move { connection2.await.unwrap() });
    let (a, b) = tokio::join!(
        acknowledge(&client, 1, "ses_fixture", &batch.id),
        acknowledge(&second, 1, "ses_fixture", &batch.id)
    );
    assert_eq!(
        a.unwrap().len() + b.unwrap().len(),
        1,
        "concurrent duplicate ack commits one receipt"
    );
    drop(second);
    connection2.await.unwrap();
    // Exercise the actual context-retry transaction, including its wake and
    // original-mail marker, against a held bridge batch and an ordinary claim.
    // No production engine or provider is started by this isolated fixture.
    client
        .batch_execute(
            "INSERT INTO ot.agents(id, org_id, name, state, tier, born, generation, session_id)
               OVERRIDING SYSTEM VALUE
               VALUES (3, 1, 'fixture', 'live', 'opencode', 'synthetic', 1, 'ses_retry');
             INSERT INTO ot.turns(id, agent_id, started_at, do_not_disturb)
               OVERRIDING SYSTEM VALUE
               VALUES (12, 3, now(), false);
             INSERT INTO ot.mail(id, uid, org_id, sender, recipient_kind, recipient_agent_id,
                                 recipient_name, kind, body, urgent, state, turn_id, ev, extra)
               OVERRIDING SYSTEM VALUE
               VALUES (5, 'held', 1, 'sender', 'agent', 3, 'fixture', 'message', 'held bridge text', false, 'pending', NULL, '{}', '{}'),
                      (6, 'ordinary', 1, 'sender', 'agent', 3, 'fixture', 'message', 'ordinary text', false, 'delivering', 12, '{}', '{}');",
        )
        .await
        .unwrap();
    let raw = claim(&client, 3, 12).await.unwrap();
    let held = persist(&client, 3, 12, "ses_retry", "held bridge text", &raw,
        &json!({"role":"user","text":"held bridge text","mail_ids":["held"]})).await.unwrap();
    let manager = deadpool_postgres::Manager::new(cfg.clone(), tokio_postgres::NoTls);
    std::sync::Arc::get_mut(&mut engine).unwrap().db = deadpool_postgres::Pool::builder(manager)
        .max_size(1).runtime(deadpool_postgres::Runtime::Tokio1).build().unwrap();
    assert!(super::super::context_reset::retry(&engine, 1, 3, 12, "synthetic context full").await.unwrap());
    let row = client.query_one("SELECT state,turn_id,extra FROM ot.mail WHERE id=5", &[]).await.unwrap();
    assert_eq!(row.get::<_,String>(0), "delivering", "context retry must leave bridge custody intact");
    assert_eq!(row.get::<_,Option<i64>>(1), Some(12));
    assert!(row.get::<_,serde_json::Value>(2).get("context_retry_original").is_none());
    assert_eq!(load(&client, 3).await.unwrap().unwrap().id, held.id);
    let row = client.query_one("SELECT state,turn_id,extra FROM ot.mail WHERE id=6", &[]).await.unwrap();
    assert_eq!(row.get::<_,String>(0), "pending", "ordinary unconsumed input still retries");
    assert_eq!(row.get::<_,Option<i64>>(1), None);
    assert_eq!(row.get::<_,serde_json::Value>(2)["context_retry_original"], 12);
    assert!(super::super::context_reset::retry(&engine, 1, 3, 12, "same failure").await.unwrap());
    let wake = client.query_one("SELECT count(*),min(body) FROM ot.mail WHERE uid='context-retry-12'", &[]).await.unwrap();
    assert_eq!(wake.get::<_,i64>(0), 1);
    assert!(!wake.get::<_,String>(1).contains("held bridge text"));
    assert_eq!(acknowledge(&client, 3, "ses_retry", &held.id).await.unwrap().len(), 1);
    drop(engine);
    drop(client);
    connection.await.unwrap();
}
