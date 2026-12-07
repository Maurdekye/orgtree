//! Unsend (DELETE /api/orgs/{slug}/nodes/{nid}/mail/{mid}) for own-agent and
//! project mail, including Hubchat-style refusal wording, untruncated body +
//! missing-attachment detection, and pure-question ask reopening
//! (@ticket:orgtree/orgtree-chats-panel-unsend-for-hub-chats-mail-hu;
//! USER 2026-12-06 16:48:55Z mee0ddfbe8aa9).
//!
//! Run against isolated `orginbox_queue_fixture` PG:
//! `cargo test -p orgtree-engine --bin orgtree-engine -- --ignored --test-threads=1 http::nodes::retract_tests`.
use super::*;
use axum::http::StatusCode;
use serde_json::json;

struct World {
    e: Arc<Engine>,
    c: tokio_postgres::Client,
    org: Arc<OrgHandle>,
    root: PathBuf,
}

#[nolog]
async fn world() -> World {
    let url = std::env::var("ORGTREE_ORGINBOX_TEST_URL").expect("explicit synthetic fixture URL");
    let cfg: tokio_postgres::Config = url.parse().unwrap();
    assert_eq!(cfg.get_dbname(), Some("orginbox_queue_fixture"));
    assert_eq!(cfg.get_user(), Some("orginbox_queue_fixture"));
    let (mut c, connection) = cfg.connect(tokio_postgres::NoTls).await.unwrap();
    tokio::spawn(async move { let _ = connection.await; });
    c.batch_execute("DROP SCHEMA IF EXISTS ot CASCADE; DROP TABLE IF EXISTS public.ot_migrations").await.unwrap();
    crate::migrate::run(&mut c, &|_| {}).await.unwrap();
    let org_id: i64 = c.query_one(
        "INSERT INTO ot.orgs(uuid,slug,name,settings) VALUES(gen_random_uuid(),'retract-fixture','fixture','{}') RETURNING id",
        &[],
    ).await.unwrap().get(0);
    let root = PathBuf::from(std::env::var("ORGTREE_ORGINBOX_TEST_ROOT").expect("owned engine root"));
    assert!(root.is_absolute() && root.is_dir(), "the owned engine root");
    let _ = std::fs::remove_dir_all(root.join("uploads").join("retract-fixture"));
    std::fs::create_dir_all(root.join("uploads").join("retract-fixture").join("worker")).unwrap();
    let mut engine = Engine::for_tests(root.clone());
    let mgr = deadpool_postgres::Manager::from_config(
        cfg,
        tokio_postgres::NoTls,
        deadpool_postgres::ManagerConfig { recycling_method: deadpool_postgres::RecyclingMethod::Fast },
    );
    Arc::get_mut(&mut engine).unwrap().db = deadpool_postgres::Pool::builder(mgr)
        .max_size(4)
        .runtime(deadpool_postgres::Runtime::Tokio1)
        .build()
        .unwrap();
    engine.orgs.insert(crate::orgs::provisional(org_id, "retract-fixture".into(), "retract-fixture".into(), "fixture".into()));
    let org = engine.orgs.by_id(org_id).unwrap();
    World { e: engine, c, org, root }
}

#[nolog]
impl World {
    async fn node(&self, name: &str, kind: &str) -> Agent {
        let id: i64 = self.c.query_one(
            "INSERT INTO ot.agents(org_id,name,tier,kind,state,born) VALUES($1,$2,'sol',$3,'live','2026-12-06') RETURNING id",
            &[&self.org.id, &name, &kind],
        ).await.unwrap().get(0);
        Agent { id, name: name.into(), state: "live".into(), parent_id: None, kind: kind.into() }
    }

    async fn mail(&self, uid: &str, sender: &str, to: &Agent, body: &str, attachments: Value, state: &str) {
        self.c.execute(
            "INSERT INTO ot.mail(uid,org_id,sender,recipient_kind,recipient_agent_id,recipient_name,body,attachments,state)
             VALUES($1,$2,$3,'agent',$4,$5,$6,$7,$8)",
            &[&uid, &self.org.id, &sender, &to.id, &to.name, &body, &attachments, &state],
        ).await.unwrap();
    }

    async fn ask(&self, uid: &str, agent: &Agent, kind: &str, status: &str, body: Value, rev: i32, answer: Option<Value>, answer_mail: Option<&str>) {
        self.c.execute(
            "INSERT INTO ot.asks(uid,org_id,agent_id,kind,status,body,rev,resolved_at,answer,answer_mail)
             VALUES($1,$2,$3,$4,$5,$6,$7,CASE WHEN $5='open' THEN NULL ELSE now() END,$8,$9)",
            &[&uid, &self.org.id, &agent.id, &kind, &status, &body, &rev, &answer, &answer_mail],
        ).await.unwrap();
    }

    async fn unsend(&self, nid: &str, mid: &str) -> ApiResult<Value> {
        retract(State(self.e.clone()), Path(("retract-fixture".into(), nid.into(), mid.into())))
            .await
            .map(|j| j.0)
    }

    async fn mail_state(&self, mid: &str) -> String {
        self.c.query_one("SELECT state FROM ot.mail WHERE uid = $1", &[&mid]).await.unwrap().get(0)
    }
}

/// Pending own-agent mail unsends cleanly, returns its untruncated body, and reports
/// any attachment files that are no longer on disk while leaving surviving ones intact.
#[tokio::test]
#[ignore]
#[nolog]
async fn pending_agent_mail_unsends_with_body_and_missing_attachments() {
    let w = world().await;
    let worker = w.node("worker", "agent").await;
    let kept = w.root.join("uploads").join("retract-fixture").join("worker").join("u1-kept.txt");
    let gone = w.root.join("uploads").join("retract-fixture").join("worker").join("u2-gone.png");
    std::fs::write(&kept, "hello file").unwrap();
    let atts = json!([
        { "name": "kept.txt", "path": kept.to_string_lossy(), "bytes": 10 },
        { "name": "gone.png", "path": gone.to_string_lossy(), "bytes": 42 },
    ]);
    w.mail("m-att", "@user", &worker, "Full exact text to restore", atts, "pending").await;

    let res = w.unsend("worker", "m-att").await.expect("pending mail should unsend");
    assert_eq!(res["retracted"], "m-att");
    assert_eq!(res["body"], "Full exact text to restore");
    assert_eq!(res["missing_attachments"], json!(["gone.png"]));
    assert_eq!(res["missing_paths"], json!([gone.to_string_lossy()]));
    assert_eq!(w.mail_state("m-att").await, "retracted");
    assert!(kept.exists(), "surviving upload stays on disk for resend");
}

/// Refusal wording mirrors Hubchat's cancel-send wording across closed states and non-owned mail.
#[tokio::test]
#[ignore]
#[nolog]
async fn closed_window_and_foreign_mail_return_hubchat_refusal_reasons() {
    let w = world().await;
    let worker = w.node("worker", "agent").await;
    let proj = w.node("crew", "project").await;

    w.mail("m-delivering", "@user", &worker, "a", json!([]), "delivering").await;
    w.mail("m-delivered", "@user", &worker, "b", json!([]), "delivered").await;
    w.mail("m-read", "@user", &worker, "c", json!([]), "read").await;
    w.mail("m-retracted", "@user", &worker, "d", json!([]), "retracted").await;
    w.mail("m-other", "lead", &worker, "e", json!([]), "pending").await;
    w.mail("m-proj-wait", "@user", &proj, "job waiting", json!([]), "pending").await;
    w.mail("m-proj-claimed", "@user", &proj, "job claimed", json!([]), "read").await;

    // Waiting project job CAN be unsent
    let ok = w.unsend("crew", "m-proj-wait").await.expect("waiting project job should unsend");
    assert_eq!(ok["retracted"], "m-proj-wait");
    assert_eq!(ok["body"], "job waiting");
    assert_eq!(w.mail_state("m-proj-wait").await, "retracted");

    // Claimed project job (state = 'read') is refused as already delivered
    let e_proj = w.unsend("crew", "m-proj-claimed").await.unwrap_err();
    assert_eq!(e_proj.status, StatusCode::CONFLICT);
    assert_eq!(e_proj.detail, "Already delivered, so it can't be unsent");

    for (mid, expected) in [
        ("m-delivering", "Already delivered, so it can't be unsent"),
        ("m-delivered", "Already read, so it can't be unsent"),
        ("m-read", "Already read, so it can't be unsent"),
        ("m-retracted", "Already unsent"),
        ("m-other", "That message isn't yours to unsend, or no longer exists"),
        ("m-missing", "That message isn't yours to unsend, or no longer exists"),
    ] {
        let err = w.unsend("worker", mid).await.expect_err(&format!("{mid} must fail"));
        assert_eq!(err.status, StatusCode::CONFLICT, "{mid}");
        assert_eq!(err.detail, expected, "{mid}");
    }
    assert_eq!(w.mail_state("m-other").await, "pending", "another sender's mail stays untouched");
}

/// Pure-question ask answers reopen the ask atomically when unsent while still pending,
/// bump its rev, and return the previous answer for pre-filling. Credit/scope asks and
/// asks superseded by a newer open ask are refused without mutating mail or ask.
#[tokio::test]
#[ignore]
#[nolog]
async fn pure_question_ask_reopens_atomically_while_credit_scope_and_superseded_refuse() {
    let w = world().await;
    let worker = w.node("worker", "agent").await;

    // 1. Pure-question ask answered -> pending answer mail -> Unsend reopens ask
    let q_parts = crate::domain::asks::Parts {
        questions: vec![json!({
            "header": "Mode",
            "question": "Which mode?",
            "options": [{ "label": "Fast" }, { "label": "Safe" }],
            "multi": false
        })],
        credit: None,
        scope: None,
    };
    let (q_kind, q_body) = crate::domain::asks::compose("q-pure", 1, &q_parts);
    let q_ans = json!({ "revs": { "ask": 1 }, "answers": ["Fast"] });
    w.mail("m-ans-pure", "@user", &worker, "The user resolved your request:\n\nQ: Which mode?\nA: Fast", json!([]), "pending").await;
    w.ask("q-pure", &worker, &q_kind, "answered", q_body, 1, Some(q_ans.clone()), Some("m-ans-pure")).await;

    let res = w.unsend("worker", "m-ans-pure").await.expect("pure question answer should unsend");
    assert_eq!(res["retracted"], "m-ans-pure");
    assert_eq!(res["reopened_ask"]["id"], "q-pure");
    assert_eq!(res["reopened_ask"]["answer"], q_ans);
    assert_eq!(w.mail_state("m-ans-pure").await, "retracted");

    let ask_row = w.c.query_one(
        "SELECT status, rev, answer, answer_mail, resolved_at, body FROM ot.asks WHERE uid = 'q-pure'",
        &[],
    ).await.unwrap();
    assert_eq!(ask_row.get::<_, String>(0), "open");
    assert_eq!(ask_row.get::<_, i32>(1), 2, "rev bumped so stale submits cannot race");
    assert_eq!(ask_row.get::<_, Option<Value>>(2), None);
    assert_eq!(ask_row.get::<_, Option<String>>(3), None);
    assert_eq!(ask_row.get::<_, Option<chrono::DateTime<chrono::Utc>>>(4), None);
    assert_eq!(ask_row.get::<_, Value>(5)["revs"]["ask"], json!(2));

    // 2. While q-pure is open, unsending another pending question answer on the same agent is refused
    let (q2_kind, q2_body) = crate::domain::asks::compose("q-older", 1, &q_parts);
    w.mail("m-ans-older", "@user", &worker, "old answer", json!([]), "pending").await;
    w.ask("q-older", &worker, &q2_kind, "answered", q2_body, 1, Some(q_ans.clone()), Some("m-ans-older")).await;
    let err_newer = w.unsend("worker", "m-ans-older").await.unwrap_err();
    assert_eq!(err_newer.status, StatusCode::CONFLICT);
    assert_eq!(err_newer.detail, "A newer request is already open, so this answer can't be unsent");
    assert_eq!(w.mail_state("m-ans-older").await, "pending", "mail stays pending on refusal");

    // 3. Mixed/credit ask answer is refused even with no open ask
    let helper = w.node("helper", "agent").await;
    let mixed_parts = crate::domain::asks::Parts {
        questions: q_parts.questions.clone(),
        credit: Some(json!({ "old": 1.0, "new": 2.0, "reason": "need seat" })),
        scope: None,
    };
    let (m_kind, m_body) = crate::domain::asks::compose("q-credit", 1, &mixed_parts);
    w.mail("m-ans-credit", "@user", &helper, "credit resolved", json!([]), "pending").await;
    w.ask("q-credit", &helper, &m_kind, "answered", m_body, 1, Some(json!({ "credits": { "granted": 2 } })), Some("m-ans-credit")).await;
    let err_credit = w.unsend("helper", "m-ans-credit").await.unwrap_err();
    assert_eq!(err_credit.status, StatusCode::CONFLICT);
    assert_eq!(err_credit.detail, "Credit, scope and permission decisions can't be unsent");
    assert_eq!(w.mail_state("m-ans-credit").await, "pending", "credit decision mail stays pending");
    let c_status: String = w.c.query_one("SELECT status FROM ot.asks WHERE uid = 'q-credit'", &[]).await.unwrap().get(0);
    assert_eq!(c_status, "answered", "credit ask stays answered");
}

/// Already-read refusals include `reason: "already_read"`, `now` (engine unix ms),
/// and `read_at` (when recorded) so clients suppress notices for reads > 60 s old.
/// Unknown read times omit `read_at`, and `already_delivered` refusals never carry `read_at`.
#[tokio::test]
#[ignore]
#[nolog]
async fn already_read_refusal_includes_read_at_and_now_while_delivered_and_unknown_do_not() {
    let w = world().await;
    let worker = w.node("worker", "agent").await;
    let proj = w.node("crew", "project").await;

    // 1. Agent consumed 90 s ago (`delivered_at`)
    w.mail("m-old-90", "@user", &worker, "old", json!([]), "delivered").await;
    w.c.execute(
        "UPDATE ot.mail SET delivered_at = now() - interval '90 seconds', read_at = NULL WHERE uid = 'm-old-90'",
        &[],
    ).await.unwrap();
    let e_old = w.unsend("worker", "m-old-90").await.unwrap_err();
    assert_eq!(e_old.status, StatusCode::CONFLICT);
    assert_eq!(e_old.detail, "Already read, so it can't be unsent");
    let extra_old = e_old.extra.expect("already_read refusal must include structured extra");
    assert_eq!(extra_old["reason"], json!("already_read"));
    let old_read_at = extra_old["read_at"].as_str().expect("90s-old refusal must include read_at");
    let old_read_ms = chrono::DateTime::parse_from_rfc3339(old_read_at).unwrap().timestamp_millis();
    let old_now_ms = extra_old["now"].as_i64().expect("already_read refusal must include engine `now`");
    assert!(old_now_ms - old_read_ms > 60_000, "90s ago must exceed 60s: now={old_now_ms} read={old_read_ms}");

    // 2. Agent manually read 10 s ago (`read_at` takes precedence over older `delivered_at`)
    w.mail("m-fresh-10", "@user", &worker, "fresh", json!([]), "read").await;
    w.c.execute(
        "UPDATE ot.mail SET delivered_at = now() - interval '120 seconds', read_at = now() - interval '10 seconds' WHERE uid = 'm-fresh-10'",
        &[],
    ).await.unwrap();
    let e_fresh = w.unsend("worker", "m-fresh-10").await.unwrap_err();
    let extra_fresh = e_fresh.extra.expect("10s refusal must include structured extra");
    assert_eq!(extra_fresh["reason"], json!("already_read"));
    let fresh_read_ms = chrono::DateTime::parse_from_rfc3339(extra_fresh["read_at"].as_str().unwrap()).unwrap().timestamp_millis();
    let fresh_now_ms = extra_fresh["now"].as_i64().unwrap();
    assert!(fresh_now_ms - fresh_read_ms <= 60_000, "10s ago must stay within 60s: now={fresh_now_ms} read={fresh_read_ms}");

    // 3. Unknown read time (both read_at and delivered_at NULL) -> omits read_at
    w.mail("m-unk-read", "@user", &worker, "unknown", json!([]), "delivered").await;
    w.c.execute(
        "UPDATE ot.mail SET delivered_at = NULL, read_at = NULL WHERE uid = 'm-unk-read'",
        &[],
    ).await.unwrap();
    let e_unk = w.unsend("worker", "m-unk-read").await.unwrap_err();
    let extra_unk = e_unk.extra.expect("unknown-time already_read must still include reason and now");
    assert_eq!(extra_unk["reason"], json!("already_read"));
    assert!(extra_unk.get("read_at").is_none(), "unknown read time must omit read_at: {extra_unk}");

    // 4. Project job and delivering agent mail -> reason: already_delivered, no read_at
    w.mail("m-proj-old", "@user", &proj, "job", json!([]), "read").await;
    w.c.execute(
        "UPDATE ot.mail SET read_at = now() - interval '90 seconds' WHERE uid = 'm-proj-old'",
        &[],
    ).await.unwrap();
    let e_proj = w.unsend("crew", "m-proj-old").await.unwrap_err();
    assert_eq!(e_proj.detail, "Already delivered, so it can't be unsent");
    let extra_proj = e_proj.extra.expect("already_delivered refusal should carry reason");
    assert_eq!(extra_proj["reason"], json!("already_delivered"));
    assert!(extra_proj.get("read_at").is_none(), "already_delivered must never include read_at");
}
