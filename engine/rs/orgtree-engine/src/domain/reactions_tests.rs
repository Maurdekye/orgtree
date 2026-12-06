//! Tests for message reactions (unit + isolated PG fixture).
//! Run DB tests alone:
//! `cargo test -p orgtree-engine -- --ignored --test-threads=1 domain::reactions::tests`

use super::*;
use std::path::PathBuf;
use serde_json::json;

// ---------------------------------------------------------------- Emoji validator & canonicalizer

#[test]
fn emoji_accept_and_canonicalize_shared_vectors() {
    // Shared vectors locked with Mail hub 2.9.0 and Hubchat 1.7.0 (Section 4.1).
    let vectors = [
        ("👍", "👍"),
        ("👍\u{FE0F}", "👍"),
        ("👍\u{FE0E}", "👍"),
        ("❤", "❤️"),
        ("❤\u{FE0E}", "❤️"),
        ("❤️", "❤️"),
        ("☑", "☑️"),
        ("1\u{20E3}", "1️⃣"),
        ("1️⃣", "1️⃣"),
        ("0\u{20E3}", "0️⃣"),
        ("#\u{20E3}", "#️⃣"),
        ("*\u{20E3}", "*️⃣"),
        ("👍🏽", "👍🏽"),
        ("☝\u{FE0F}🏽", "☝🏽"),
        ("☝", "☝️"),
        ("☀", "☀️"),
        ("⚠", "⚠️"),
        ("✈", "✈️"),
        ("👀\u{FE0F}", "👀"),
        ("✅\u{FE0E}", "✅"),
        ("🇺🇸", "🇺🇸"),
        ("👩‍💻", "👩‍💻"),
        ("❤️‍🔥", "❤️‍🔥"),
        ("❤\u{200D}🔥", "❤️‍🔥"),
        ("❤️\u{200D}🔥\u{FE0F}", "❤️‍🔥"),
        ("👨‍⚕️", "👨‍⚕️"),
        ("👨\u{200D}⚕", "👨‍⚕️"),
        ("🏳\u{200D}🌈", "🏳️‍🌈"),
        ("🏴󠁧󠁢󠁳󠁣󠁴󠁿", "🏴󠁧󠁢󠁳󠁣󠁴󠁿"),
    ];
    for (raw, want) in vectors {
        let got = emoji::canonicalize(raw).unwrap_or_else(|e| panic!("expected accept for {raw:?} ({:X?}): {e}", raw.chars().collect::<Vec<_>>()));
        assert_eq!(got, want, "raw={raw:?}");
        // Canonicalization is idempotent.
        assert_eq!(emoji::canonicalize(&got).unwrap(), want, "idempotency for {raw:?}");
    }
}

#[test]
fn emoji_reject_invalid_shared_vectors() {
    let long_zwj: String = std::iter::repeat("👩").take(17).collect::<Vec<_>>().join("\u{200D}"); // 33 scalars > 32
    let over_bytes: String = std::iter::repeat("👍").take(17).collect(); // 68 UTF-8 bytes > 64
    let bad_vectors = [
        "",
        " ",
        "\t",
        " 👍",
        "👍 ",
        "👍\n",
        "a",
        "1",
        "*",
        "#",
        "👍😂",
        "👀👀",
        "🇺🇸🇬🇧",
        "🇺",
        "🏽",
        "👍🏽🏽",
        "\u{FE0F}",
        "\u{FE0E}",
        "\u{200D}",
        "👍\u{200D}",
        "\u{200D}👍",
        "👍\u{200D}\u{200D}😂",
        "a\u{FE0F}",
        "👍\u{202E}",
        "🏴󠁧󠁢󠁳󠁣󠁴",       // unterminated tag sequence
        "🏴\u{E007F}",  // empty tag sequence
        "a\u{20E3}",    // non-keycap base
        "1\u{FE0F}",    // keycap base without U+20E3
        long_zwj.as_str(),
        over_bytes.as_str(),
    ];
    for bad in bad_vectors {
        assert!(emoji::canonicalize(bad).is_err(), "expected reject for {bad:?}");
    }
}

#[test]
fn wake_mode_defaults_to_first_and_honors_org_and_app_settings() {
    let empty_app = Map::new();
    assert_eq!(wake_mode(&json!({}), &empty_app), "first");
    assert_eq!(wake_mode(&json!({"reaction_wake": "never"}), &empty_app), "never");
    assert_eq!(wake_mode(&json!({"reaction_wake": "always"}), &empty_app), "always");
    assert_eq!(wake_mode(&json!({"reaction_wake": "garbage"}), &empty_app), "first");

    let mut app = Map::new();
    app.insert("reaction_wake".into(), json!("never"));
    assert_eq!(wake_mode(&json!({}), &app), "never");
    assert_eq!(wake_mode(&json!({"reaction_wake": "always"}), &app), "always");
}

// ---------------------------------------------------------------- Isolated PG Fixture

struct World {
    e: Arc<Engine>,
    c: tokio_postgres::Client,
    org_id: i64,
    org_slug: String,
    #[allow(dead_code)]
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
    let org_id: i64 = c
        .query_one(
            "INSERT INTO ot.orgs(uuid,slug,name,settings) VALUES(gen_random_uuid(),'rx-fixture','RX Fixture','{}') RETURNING id",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    let root = PathBuf::from(std::env::var("ORGTREE_ORGINBOX_TEST_ROOT").expect("owned engine root"));
    assert!(root.is_absolute() && root.is_dir(), "owned engine root");
    let mut engine = Engine::for_tests(root.clone());
    let mgr = deadpool_postgres::Manager::from_config(
        cfg,
        tokio_postgres::NoTls,
        deadpool_postgres::ManagerConfig { recycling_method: deadpool_postgres::RecyclingMethod::Fast },
    );
    Arc::get_mut(&mut engine).unwrap().db = deadpool_postgres::Pool::builder(mgr)
        .max_size(8)
        .runtime(deadpool_postgres::Runtime::Tokio1)
        .build()
        .unwrap();
    engine.orgs.insert(crate::orgs::provisional(
        org_id,
        "rx-fixture".into(),
        "rx-fixture".into(),
        "RX Fixture".into(),
    ));
    World { e: engine, c, org_id, org_slug: "rx-fixture".into(), root }
}

#[nolog]
impl World {
    async fn agent(&self, org_id: i64, name: &str, state: &str) -> i64 {
        self.c
            .query_one(
                "INSERT INTO ot.agents(org_id,name,tier,state,born) VALUES($1,$2,'sol',$3,'2026-12-06') RETURNING id",
                &[&org_id, &name, &state],
            )
            .await
            .unwrap()
            .get(0)
    }

    async fn project(&self, org_id: i64, name: &str) -> i64 {
        self.c
            .query_one(
                "INSERT INTO ot.agents(org_id,name,tier,kind,state,born) VALUES($1,$2,'project','project','live','2026-12-06') RETURNING id",
                &[&org_id, &name],
            )
            .await
            .unwrap()
            .get(0)
    }

    async fn set_wake(&self, org_id: i64, mode: &str) {
        self.c
            .execute(
                "UPDATE ot.orgs SET settings = settings || jsonb_build_object('reaction_wake', $2::text) WHERE id = $1",
                &[&org_id, &mode],
            )
            .await
            .unwrap();
    }

    async fn agent_mail(
        &self,
        org_id: i64,
        uid: &str,
        from_id: i64,
        from_name: &str,
        to_id: i64,
        to_name: &str,
        body: &str,
        state: &str,
        extra: Value,
    ) {
        self.c
            .execute(
                "INSERT INTO ot.mail(uid,org_id,sender,sender_agent_id,recipient_kind,recipient_agent_id,recipient_name,kind,body,state,extra)
                 VALUES($1,$2,$3,$4,'agent',$5,$6,'message',$7,$8,$9)",
                &[&uid, &org_id, &from_name, &from_id, &to_id, &to_name, &body, &state, &extra],
            )
            .await
            .unwrap();
    }

    async fn user_to_agent(&self, org_id: i64, uid: &str, to_id: i64, to_name: &str, body: &str) {
        self.c
            .execute(
                "INSERT INTO ot.mail(uid,org_id,sender,recipient_kind,recipient_agent_id,recipient_name,kind,body,state)
                 VALUES($1,$2,'@user','agent',$3,$4,'message',$5,'delivered')",
                &[&uid, &org_id, &to_id, &to_name, &body],
            )
            .await
            .unwrap();
    }

    async fn agent_to_user(&self, org_id: i64, uid: &str, from_id: i64, from_name: &str, body: &str) {
        self.c
            .execute(
                "INSERT INTO ot.mail(uid,org_id,sender,sender_agent_id,recipient_kind,recipient_name,kind,body,state)
                 VALUES($1,$2,$3,$4,'user','@user','message',$5,'read')",
                &[&uid, &org_id, &from_name, &from_id, &body],
            )
            .await
            .unwrap();
    }

    async fn count(&self, sql: &str) -> i64 {
        self.c.query_one(sql, &[]).await.unwrap().get(0)
    }

    async fn new_turn(&self, agent_id: i64) -> i64 {
        self.c
            .query_one("INSERT INTO ot.turns(agent_id, started_at) VALUES($1, now()) RETURNING id", &[&agent_id])
            .await
            .unwrap()
            .get(0)
    }
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn auth_validation_caps_and_idempotency() {
    let w = world().await;
    let alpha = w.agent(w.org_id, "alpha", "live").await;
    let beta = w.agent(w.org_id, "beta", "live").await;
    let gamma = w.agent(w.org_id, "gamma", "live").await;
    let outsider = w.agent(w.org_id, "outsider", "live").await;

    w.agent_mail(w.org_id, "m-1", alpha, "alpha", beta, "beta", "Hello beta", "delivered", json!({})).await;
    w.agent_mail(w.org_id, "m-retracted", alpha, "alpha", beta, "beta", "Oops", "retracted", json!({})).await;

    // Non-existent message -> NotFound
    let err = agent_react(&w.e, w.org_id, beta, "beta", "m-missing", "👍", Op::Add).await.unwrap_err();
    assert!(matches!(err.downcast_ref::<crate::domain::UserError>(), Some(crate::domain::UserError::NotFound(_))), "{err:#}");

    // Foreign agent not a participant -> Forbidden
    let err = agent_react(&w.e, w.org_id, outsider, "outsider", "m-1", "👍", Op::Add).await.unwrap_err();
    assert!(matches!(err.downcast_ref::<crate::domain::UserError>(), Some(crate::domain::UserError::Forbidden(_))), "{err:#}");

    // Retracted message -> Unprocessable/BadRequest
    assert!(agent_react(&w.e, w.org_id, beta, "beta", "m-retracted", "👍", Op::Add).await.is_err());

    // Invalid emoji -> Unprocessable
    let err = agent_react(&w.e, w.org_id, beta, "beta", "m-1", "👍😂", Op::Add).await.unwrap_err();
    assert!(matches!(err.downcast_ref::<crate::domain::UserError>(), Some(crate::domain::UserError::Unprocessable(_))), "{err:#}");

    // Canonicalization & idempotent add
    let r1 = agent_react(&w.e, w.org_id, beta, "beta", "m-1", "❤", Op::Add).await.unwrap();
    assert_eq!((r1.ok, r1.active, r1.changed, r1.emoji.as_str(), r1.hub_delivery.as_str()), (true, true, true, "❤️", "local"));
    assert!(r1.woke_author, "first non-author reaction wakes under default 'first'");

    // Reaction-to-reaction loop refused 422
    let wake_uid: String = w.c.query_one("SELECT uid FROM ot.mail WHERE kind = 'reaction' LIMIT 1", &[]).await.unwrap().get(0);
    let err = agent_react(&w.e, w.org_id, alpha, "alpha", &wake_uid, "👍", Op::Add).await.unwrap_err();
    assert!(matches!(err.downcast_ref::<crate::domain::UserError>(), Some(crate::domain::UserError::Unprocessable(_))), "{err:#}");

    // Repeat with alternate VS16/VS15 spelling -> idempotent no-op
    let r2 = agent_react(&w.e, w.org_id, beta, "beta", "m-1", "❤️", Op::Add).await.unwrap();
    assert_eq!((r2.active, r2.changed, r2.woke_author), (true, false, false));

    // Remove absent emoji -> idempotent no-op
    let r_abs = agent_react(&w.e, w.org_id, beta, "beta", "m-1", "😂", Op::Remove).await.unwrap();
    assert_eq!((r_abs.active, r_abs.changed, r_abs.woke_author), (false, false, false));

    // Cap 10 per actor per message (beta already has ❤️ = 1)
    let nine = ["👍", "👀", "✅", "😂", "😮", "😢", "🔥", "🎉", "🚀"];
    for e in nine {
        agent_react(&w.e, w.org_id, beta, "beta", "m-1", e, Op::Add).await.unwrap();
    }
    let err = agent_react(&w.e, w.org_id, beta, "beta", "m-1", "🙏", Op::Add).await.unwrap_err();
    assert!(matches!(err.downcast_ref::<crate::domain::UserError>(), Some(crate::domain::UserError::Unprocessable(_))), "11th emoji by same actor: {err:#}");

    // Cap 20 distinct emojis per message: alpha adds 10 more distinct -> 20 total
    let ten_more = ["🙏", "💯", "🤔", "👏", "🙌", "💡", "⚡", "✨", "🎯", "🧠"];
    for e in ten_more {
        agent_react(&w.e, w.org_id, alpha, "alpha", "m-1", e, Op::Add).await.unwrap();
    }
    // Remove 1 of beta's so beta is below 10/actor, then try a 21st distinct emoji: must refuse 20-distinct cap!
    // Wait: removing one of beta's unique emojis drops distinct to 19; first have alpha react with beta's emoji? Alpha is at 10!
    // Instead insert gamma as a third reaction on a fresh message or test with user on a user-agent message:
    w.agent_to_user(w.org_id, "m-cap20", alpha, "alpha", "cap20 test").await;
    for e in ["👍", "👀", "✅", "😂", "😮", "😢", "🔥", "🎉", "🚀", "❤️"] {
        agent_react(&w.e, w.org_id, alpha, "alpha", "m-cap20", e, Op::Add).await.unwrap();
    }
    for e in ten_more {
        user_react(&w.e, w.org_id, "m-cap20", e, Op::Add).await.unwrap();
    }
    // Now m-cap20 has 20 distinct emojis (alpha=10, user=10). Remove 1 from user so user has 9, add a duplicate of alpha's
    // while keeping 20 distinct, then test a 21st distinct via a 3rd actor? Actually even simpler:
    // On m-cap20, alpha has 10 distinct and user has 10 distinct (20 total). Add gamma via direct row for 20 distinct,
    // or have beta/alpha/user share a message. Even simpler: user removes "🧠" -> 19 distinct, user adds "👍" (already present!) -> 19 distinct,
    // alpha is at 10, let's insert 1 distinct by user "🧠" back -> 20 distinct, and remove 1 from alpha -> 19...
    // To hit 20 distinct with an actor who has < 10, insert 10 by alpha, 9 by user, 1 by gamma via SQL on m-cap20:
    let _ = gamma;
    w.c.execute(
        "DELETE FROM ot.mail_reactions WHERE org_id=$1 AND target_uid='m-cap20' AND actor_kind='user' AND emoji='🧠'",
        &[&w.org_id],
    ).await.unwrap();
    w.c.execute(
        "INSERT INTO ot.mail_reactions(org_id,target_kind,target_uid,actor_kind,actor_id,actor_name,emoji) VALUES($1,'mail','m-cap20','agent',$2,'gamma','🧠')",
        &[&w.org_id, &gamma.to_string()],
    ).await.unwrap();
    // Now m-cap20 has 20 distinct emojis, and user only has 9 (< 10)!
    // User adding a 21st distinct emoji must fail 422:
    let err = user_react(&w.e, w.org_id, "m-cap20", "🌟", Op::Add).await.unwrap_err();
    assert!(matches!(err.downcast_ref::<crate::domain::UserError>(), Some(crate::domain::UserError::Unprocessable(_))), "21st distinct emoji: {err:#}");
    // User adding an ALREADY-present emoji ("👍") succeeds because distinct stays 20 and user goes 9->10!
    let ok = user_react(&w.e, w.org_id, "m-cap20", "👍", Op::Add).await.unwrap();
    assert!(ok.changed && ok.active);
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn reaction_wake_never_first_and_always_semantics() {
    let w = world().await;
    let alpha = w.agent(w.org_id, "alpha", "live").await;
    let beta = w.agent(w.org_id, "beta", "live").await;

    // 1. Self-reaction never wakes, never latches, never notices
    w.agent_mail(w.org_id, "m-self", alpha, "alpha", beta, "beta", "Self check", "delivered", json!({})).await;
    let r = agent_react(&w.e, w.org_id, alpha, "alpha", "m-self", "👍", Op::Add).await.unwrap();
    assert!(!r.woke_author);
    assert_eq!(w.count("SELECT count(*) FROM ot.mail WHERE kind='reaction'").await, 0);
    assert_eq!(w.count("SELECT count(*) FROM ot.mail_reaction_state").await, 0);
    assert_eq!(w.count("SELECT count(*) FROM ot.mail_reaction_notices").await, 0);

    // 2. Mode "never": never wakes; adds & removes coalesce to net-zero in notices
    w.set_wake(w.org_id, "never").await;
    w.agent_mail(w.org_id, "m-never", alpha, "alpha", beta, "beta", "Never mode", "delivered", json!({})).await;
    let r = agent_react(&w.e, w.org_id, beta, "beta", "m-never", "👀", Op::Add).await.unwrap();
    assert!(!r.woke_author);
    assert_eq!(w.count("SELECT count(*) FROM ot.mail WHERE kind='reaction'").await, 0);
    assert_eq!(w.count("SELECT count(*) FROM ot.mail_reaction_notices WHERE target_uid='m-never'").await, 1);
    let r = agent_react(&w.e, w.org_id, beta, "beta", "m-never", "👀", Op::Remove).await.unwrap();
    assert!(!r.woke_author);
    assert_eq!(w.count("SELECT count(*) FROM ot.mail_reaction_notices WHERE target_uid='m-never'").await, 0, "added+removed cancels to net-zero");

    // 3. Mode "first": 1st wakes (no duplicate notice), 2nd passive, drop-to-0 + re-add stays passive (monotonic latch)
    w.set_wake(w.org_id, "first").await;
    w.agent_mail(w.org_id, "m-first", alpha, "alpha", beta, "beta", "First mode", "delivered", json!({})).await;
    let r1 = agent_react(&w.e, w.org_id, beta, "beta", "m-first", "👀", Op::Add).await.unwrap();
    assert!(r1.woke_author);
    assert_eq!(w.count("SELECT count(*) FROM ot.mail WHERE kind='reaction' AND extra->'reaction_target'->>'uid'='m-first'").await, 1);
    assert_eq!(w.count("SELECT count(*) FROM ot.mail_reaction_notices WHERE target_uid='m-first'").await, 0, "no duplicate notice for waking reaction");
    // Simulate delivery of that waking mail
    w.c.execute("UPDATE ot.mail SET state='delivered' WHERE kind='reaction' AND extra->'reaction_target'->>'uid'='m-first'", &[]).await.unwrap();
    // Second add -> passive notice
    let r2 = agent_react(&w.e, w.org_id, beta, "beta", "m-first", "👍", Op::Add).await.unwrap();
    assert!(!r2.woke_author);
    assert_eq!(w.count("SELECT count(*) FROM ot.mail_reaction_notices WHERE target_uid='m-first' AND emoji='👍' AND delta='added'").await, 1);
    // Remove ALL reactions (count drops to 0)
    agent_react(&w.e, w.org_id, beta, "beta", "m-first", "👀", Op::Remove).await.unwrap();
    agent_react(&w.e, w.org_id, beta, "beta", "m-first", "👍", Op::Remove).await.unwrap();
    assert_eq!(w.count("SELECT count(*) FROM ot.mail_reactions WHERE target_uid='m-first'").await, 0);
    // Re-add -> latch is monotonic, MUST NOT wake a second time!
    let r3 = agent_react(&w.e, w.org_id, beta, "beta", "m-first", "🔥", Op::Add).await.unwrap();
    assert!(!r3.woke_author);
    assert_eq!(w.count("SELECT count(*) FROM ot.mail WHERE kind='reaction' AND extra->'reaction_target'->>'uid'='m-first'").await, 1);

    // 4. Mode "always": in-place pending coalescing + pre-delivery retract cancellation
    w.set_wake(w.org_id, "always").await;
    w.agent_mail(w.org_id, "m-always", alpha, "alpha", beta, "beta", "Always mode", "delivered", json!({})).await;
    let a1 = agent_react(&w.e, w.org_id, beta, "beta", "m-always", "👍", Op::Add).await.unwrap();
    assert!(a1.woke_author);
    let a2 = agent_react(&w.e, w.org_id, beta, "beta", "m-always", "❤️", Op::Add).await.unwrap();
    assert!(a2.woke_author);
    // Still ONLY ONE pending reaction row, coalesced in place!
    assert_eq!(w.count("SELECT count(*) FROM ot.mail WHERE kind='reaction' AND state='pending' AND extra->'reaction_target'->>'uid'='m-always'").await, 1);
    let row = w.c.query_one("SELECT body, extra->'reaction_adds' FROM ot.mail WHERE kind='reaction' AND state='pending' AND extra->'reaction_target'->>'uid'='m-always'", &[]).await.unwrap();
    let body: String = row.get(0);
    let adds: Value = row.get(1);
    assert_eq!(adds.as_array().unwrap().len(), 2);
    assert!(body.contains("👍") && body.contains("❤️"), "{body}");

    // Retract one before delivery -> pruned in place, 0 passive removed notice
    let rm1 = agent_react(&w.e, w.org_id, beta, "beta", "m-always", "👍", Op::Remove).await.unwrap();
    assert!(!rm1.woke_author);
    let adds_after: Value = w.c.query_one("SELECT extra->'reaction_adds' FROM ot.mail WHERE kind='reaction' AND state='pending' AND extra->'reaction_target'->>'uid'='m-always'", &[]).await.unwrap().get(0);
    assert_eq!(adds_after.as_array().unwrap().len(), 1);
    assert_eq!(w.count("SELECT count(*) FROM ot.mail_reaction_notices WHERE target_uid='m-always'").await, 0);

    // Retract the last remaining one before delivery -> pending row DELETED (mis-tap wake cancelled!)
    let rm2 = agent_react(&w.e, w.org_id, beta, "beta", "m-always", "❤️", Op::Remove).await.unwrap();
    assert!(!rm2.woke_author);
    assert_eq!(w.count("SELECT count(*) FROM ot.mail WHERE kind='reaction' AND extra->'reaction_target'->>'uid'='m-always'").await, 0);
    assert_eq!(w.count("SELECT count(*) FROM ot.mail_reaction_notices WHERE target_uid='m-always'").await, 0);

    // Fresh add -> delivered -> subsequent add creates a second wake; removing delivered writes passive notice
    agent_react(&w.e, w.org_id, beta, "beta", "m-always", "✅", Op::Add).await.unwrap();
    w.c.execute("UPDATE ot.mail SET state='delivered' WHERE kind='reaction' AND extra->'reaction_target'->>'uid'='m-always'", &[]).await.unwrap();
    let a3 = agent_react(&w.e, w.org_id, beta, "beta", "m-always", "🎉", Op::Add).await.unwrap();
    assert!(a3.woke_author);
    assert_eq!(w.count("SELECT count(*) FROM ot.mail WHERE kind='reaction' AND extra->'reaction_target'->>'uid'='m-always'").await, 2);
    let rm3 = agent_react(&w.e, w.org_id, beta, "beta", "m-always", "✅", Op::Remove).await.unwrap();
    assert!(!rm3.woke_author);
    assert_eq!(w.count("SELECT count(*) FROM ot.mail_reaction_notices WHERE target_uid='m-always' AND emoji='✅' AND delta='removed'").await, 1);
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn concurrent_first_reaction_race_wakes_strictly_once() {
    let w = world().await;
    w.set_wake(w.org_id, "first").await;
    let alpha = w.agent(w.org_id, "alpha", "live").await;
    let beta = w.agent(w.org_id, "beta", "live").await;
    w.agent_mail(w.org_id, "m-race", alpha, "alpha", beta, "beta", "Race test", "delivered", json!({})).await;

    let (r1, r2, r3, r4) = tokio::join!(
        agent_react(&w.e, w.org_id, beta, "beta", "m-race", "👍", Op::Add),
        agent_react(&w.e, w.org_id, beta, "beta", "m-race", "❤️", Op::Add),
        agent_react(&w.e, w.org_id, beta, "beta", "m-race", "👀", Op::Add),
        agent_react(&w.e, w.org_id, beta, "beta", "m-race", "✅", Op::Add),
    );
    let results = [r1.unwrap(), r2.unwrap(), r3.unwrap(), r4.unwrap()];
    let wakes = results.iter().filter(|r| r.woke_author).count();
    assert_eq!(wakes, 1, "strictly one concurrent reaction may win the first-wake latch");
    assert_eq!(w.count("SELECT count(*) FROM ot.mail_reactions WHERE target_uid='m-race'").await, 4);
    assert_eq!(w.count("SELECT count(*) FROM ot.mail WHERE kind='reaction' AND extra->'reaction_target'->>'uid'='m-race'").await, 1);
    assert_eq!(w.count("SELECT count(*) FROM ot.mail_reaction_notices WHERE target_uid='m-race'").await, 3);
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn passive_notices_claim_render_overflow_ack_and_requeue() {
    let w = world().await;
    w.set_wake(w.org_id, "never").await;
    let alpha = w.agent(w.org_id, "alpha", "live").await;
    let beta = w.agent(w.org_id, "beta", "live").await;

    // Create 17 messages and react to all 17 -> tests 15-message cap + overflow line
    for i in 1..=17 {
        let uid = format!("m-ov-{i:02}");
        w.agent_mail(w.org_id, &uid, alpha, "alpha", beta, "beta", &format!("Message {i}"), "delivered", json!({})).await;
        agent_react(&w.e, w.org_id, beta, "beta", &uid, "👍", Op::Add).await.unwrap();
    }

    // Rename beta -> beta-renamed BEFORE preview/claim: rendered notices must show live name!
    w.c.execute("UPDATE ot.agents SET name='beta-renamed' WHERE id=$1", &[&beta]).await.unwrap();

    // Preview is strictly read-only
    let preview = preview_notices(&w.c, w.org_id, alpha).await.unwrap();
    assert_eq!(preview.len(), 16, "15 message lines + 1 overflow line");
    assert!(preview[0].1.contains("beta-renamed added 👍"), "{}", preview[0].1);
    assert!(preview[15].1.contains("+2 older messages with reaction changes"), "{}", preview[15].1);
    assert_eq!(w.count("SELECT count(*) FROM ot.mail_reaction_notices WHERE claimed_turn IS NOT NULL").await, 0);

    // Claim into turn 1
    let t1 = w.new_turn(alpha).await;
    let mut conn = w.e.db.get().await.unwrap();
    let tx = conn.transaction().await.unwrap();
    let claimed = claim_notices(&tx, w.org_id, alpha, t1).await.unwrap();
    tx.commit().await.unwrap();
    drop(conn);
    assert_eq!(claimed.len(), 16);
    assert_eq!(w.count("SELECT count(*) FROM ot.mail_reaction_notices WHERE claimed_turn IS NULL").await, 0);

    // While turn 1 is failing to launch: beta-renamed removes 👍 on m-ov-01 (opposite delta!)
    // and adds ❤️ on m-ov-02 (distinct emoji!)
    agent_react(&w.e, w.org_id, beta, "beta-renamed", "m-ov-01", "👍", Op::Remove).await.unwrap();
    agent_react(&w.e, w.org_id, beta, "beta-renamed", "m-ov-02", "❤️", Op::Add).await.unwrap();

    // Release claimed notices on failed launch -> must NOT collide with unique index, and m-ov-01 👍 must cancel to net-zero!
    release_claimed_notices(&w.e, t1).await.unwrap();
    assert_eq!(w.count("SELECT count(*) FROM ot.mail_reaction_notices WHERE target_uid='m-ov-01'").await, 0, "claimed add + pending remove cancels on requeue");
    assert_eq!(w.count("SELECT count(*) FROM ot.mail_reaction_notices WHERE target_uid='m-ov-02' AND claimed_turn IS NULL").await, 2);

    // Re-claim into turn 2 and acknowledge -> delivered_turn set, next preview empty
    let t2 = w.new_turn(alpha).await;
    let mut conn = w.e.db.get().await.unwrap();
    let tx = conn.transaction().await.unwrap();
    let claimed2 = claim_notices(&tx, w.org_id, alpha, t2).await.unwrap();
    tx.commit().await.unwrap();
    drop(conn);
    assert!(!claimed2.is_empty());
    let settled = acknowledge_notices(&w.c, t2).await.unwrap();
    assert!(settled >= 16);
    assert!(preview_notices(&w.c, w.org_id, alpha).await.unwrap().is_empty());
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn one_time_ack_jobs_user_authored_and_q5_read_only() {
    let w = world().await;
    w.set_wake(w.org_id, "first").await;
    let alpha = w.agent(w.org_id, "alpha", "live").await;
    let beta = w.agent(w.org_id, "beta", "live").await;
    let retired = w.agent(w.org_id, "retired-one", "archived").await;
    let proj = w.project(w.org_id, "queue-proj").await;

    // 1. one_time message -> allowed, wakes alpha, grants ZERO ot.audiences rows
    w.agent_mail(w.org_id, "m-one-time", alpha, "alpha", beta, "beta", "FYI one-time", "delivered", json!({"one_time": true})).await;
    let r = agent_react(&w.e, w.org_id, beta, "beta", "m-one-time", "👍", Op::Add).await.unwrap();
    assert!(r.woke_author);
    assert_eq!(w.count("SELECT count(*) FROM ot.audiences").await, 0, "one_time reaction must never escalate reply audience");

    // 2. ACK-mode project job copy -> reaction succeeds and NEVER acks the job!
    w.agent_mail(
        w.org_id,
        "m-job",
        alpha,
        "alpha",
        proj,
        "queue-proj",
        "Run checks",
        "read",
        json!({"claimed": {"by": "beta", "by_id": beta, "copy": "m-job-copy", "ack": true}}),
    ).await;
    w.agent_mail(
        w.org_id,
        "m-job-copy",
        alpha,
        "alpha",
        beta,
        "beta",
        "Run checks",
        "delivered",
        json!({"via_project": {"id": proj, "name": "queue-proj", "mail": "m-job", "ack": true}}),
    ).await;
    agent_react(&w.e, w.org_id, beta, "beta", "m-job-copy", "👀", Op::Add).await.unwrap();
    let acked_at: Option<String> = w.c
        .query_one("SELECT extra->'claimed'->>'acked_at' FROM ot.mail WHERE uid='m-job'", &[])
        .await
        .unwrap()
        .get(0);
    assert!(acked_at.is_none(), "orgtree_react must NEVER ack a project job");

    // 3. Agent reacting to user-authored mail -> passive only (no ot.mail wake, no unread bump)
    w.user_to_agent(w.org_id, "m-from-user", alpha, "alpha", "Check this").await;
    let user_before = w.count("SELECT count(*) FROM ot.mail WHERE recipient_kind='user'").await;
    let r = agent_react(&w.e, w.org_id, alpha, "alpha", "m-from-user", "👀", Op::Add).await.unwrap();
    assert!(!r.woke_author);
    assert_eq!(w.count("SELECT count(*) FROM ot.mail WHERE recipient_kind='user'").await, user_before);

    // 4. User reacting via user_react to agent-to-user mail -> succeeds, wakes alpha, and NEVER enters user's Sent box or chat history
    w.agent_to_user(w.org_id, "m-to-user", alpha, "alpha", "Done!").await;
    let ur = user_react(&w.e, w.org_id, "m-to-user", "👍", Op::Add).await.unwrap();
    assert!(ur.ok && ur.active && ur.changed && ur.woke_author);
    let (_, _, sent) = crate::feed::compute::user_mail(&w.c, w.org_id).await.unwrap();
    assert!(!sent.iter().any(|(_, m)| m["kind"] == "reaction"), "reaction wake must not pollute user Sent");
    let chat = crate::domain::mail_history::user_page(&w.c, w.org_id, "chat", None, Some("alpha")).await.unwrap();
    assert!(!chat["sent"].as_array().unwrap().iter().any(|m| m["kind"] == "reaction"), "reaction wake must not pollute DM chat");

    // 5. Q5-A: user_react refused on agent-to-agent mail and on ot.org_inbox rows
    let err = user_react(&w.e, w.org_id, "m-one-time", "👍", Op::Add).await.unwrap_err();
    assert!(matches!(err.downcast_ref::<crate::domain::UserError>(), Some(crate::domain::UserError::Forbidden(_))), "{err:#}");
    w.c.execute(
        "INSERT INTO ot.org_inbox(uid,org_id,dir,peer,body,net_id) VALUES('x-org-1',$1,'in','@net:alice.1','hi','n-1')",
        &[&w.org_id],
    ).await.unwrap();
    let err = user_react(&w.e, w.org_id, "x-org-1", "👍", Op::Add).await.unwrap_err();
    assert!(matches!(err.downcast_ref::<crate::domain::UserError>(), Some(crate::domain::UserError::Forbidden(_))), "OrgInboxModal must stay read-only for user: {err:#}");

    // 6. Retired author never wakes and gets no notice
    w.agent_mail(w.org_id, "m-retired", retired, "retired-one", beta, "beta", "Old msg", "delivered", json!({})).await;
    let rr = agent_react(&w.e, w.org_id, beta, "beta", "m-retired", "👍", Op::Add).await.unwrap();
    assert!(!rr.woke_author);
    let retired_wakes: i64 = w.c.query_one("SELECT count(*) FROM ot.mail WHERE recipient_agent_id=$1", &[&retired]).await.unwrap().get(0);
    assert_eq!(retired_wakes, 0);
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn local_cross_org_mirroring_ref_counting_and_per_org_wake() {
    let w = world().await;
    let org_b: i64 = w.c
        .query_one("INSERT INTO ot.orgs(uuid,slug,name,settings) VALUES(gen_random_uuid(),'org-b','Org B','{}') RETURNING id", &[])
        .await
        .unwrap()
        .get(0);
    w.e.orgs.insert(crate::orgs::provisional(org_b, "org-b".into(), "org-b".into(), "Org B".into()));
    w.set_wake(w.org_id, "first").await;
    w.set_wake(org_b, "never").await;

    let alpha = w.agent(w.org_id, "alpha", "live").await;
    let beta1 = w.agent(org_b, "beta1", "live").await;
    let beta2 = w.agent(org_b, "beta2", "live").await;

    // Seed linked @org: pair sharing net_id = 'local-net-1'
    w.c.execute(
        "INSERT INTO ot.org_inbox(uid,org_id,dir,peer,body,by_name,sender_agent_id,state,net_id)
         VALUES('x-a-out',$1,'out','@org:org-b','Cross-org ping','alpha',$2,'delivered','local-net-1')",
        &[&w.org_id, &alpha],
    ).await.unwrap();
    w.c.execute(
        "INSERT INTO ot.org_inbox(uid,org_id,dir,peer,body,net_id)
         VALUES('x-b-in',$1,'in','@org:rx-fixture','Cross-org ping','local-net-1')",
        &[&org_b],
    ).await.unwrap();
    // Holder copies in org-b pointing to x-b-in
    w.c.execute(
        "INSERT INTO ot.mail(uid,org_id,sender,recipient_kind,recipient_agent_id,recipient_name,kind,body,state,net_id,extra)
         VALUES('m-b1',$1,'@org:rx-fixture','agent',$2,'beta1','message','Cross-org ping','delivered','local-net-1',jsonb_build_object('org_inbox_source','x-b-in')),
               ('m-b2',$1,'@org:rx-fixture','agent',$3,'beta2','message','Cross-org ping','delivered','local-net-1',jsonb_build_object('org_inbox_source','x-b-in'))",
        &[&org_b, &beta1, &beta2],
    ).await.unwrap();

    // beta1 reacts 👍 (0 -> 1): mirrors to org-a as @org:org-b (never leaking 'beta1') and wakes alpha!
    let r1 = agent_react(&w.e, org_b, beta1, "beta1", "m-b1", "👍", Op::Add).await.unwrap();
    assert_eq!((r1.target_kind.as_str(), r1.target_uid.as_str()), ("org_inbox", "x-b-in"));
    let org_a_rx = list_for_target(&w.c, w.org_id, "org_inbox", "x-a-out").await.unwrap();
    assert_eq!(org_a_rx.len(), 1);
    assert_eq!(org_a_rx[0]["actor_kind"], "org");
    assert_eq!(org_a_rx[0]["by"], "@org:org-b");
    assert!(!org_a_rx[0].to_string().contains("beta1"), "internal agent name must never cross org boundary");
    let wake_row = w.c.query_one("SELECT sender, kind, body FROM ot.mail WHERE org_id=$1 AND recipient_agent_id=$2 AND kind='reaction'", &[&w.org_id, &alpha]).await.unwrap();
    assert_eq!(wake_row.get::<_, String>(0), "@org:org-b");
    assert_eq!(wake_row.get::<_, String>(1), "reaction");
    // Mark delivered
    w.c.execute("UPDATE ot.mail SET state='delivered' WHERE org_id=$1 AND kind='reaction'", &[&w.org_id]).await.unwrap();

    // beta2 also adds 👍 (1 -> 2): org-a stays at 1 @org:org-b row, zero duplicate wake/notice
    agent_react(&w.e, org_b, beta2, "beta2", "m-b2", "👍", Op::Add).await.unwrap();
    assert_eq!(list_for_target(&w.c, w.org_id, "org_inbox", "x-a-out").await.unwrap().len(), 1);
    assert_eq!(w.count("SELECT count(*) FROM ot.mail_reaction_notices").await, 0);

    // beta1 removes 👍 (2 -> 1): org-a STILL has @org:org-b 👍!
    agent_react(&w.e, org_b, beta1, "beta1", "m-b1", "👍", Op::Remove).await.unwrap();
    assert_eq!(list_for_target(&w.c, w.org_id, "org_inbox", "x-a-out").await.unwrap().len(), 1);

    // beta2 removes 👍 (1 -> 0): org-a removes @org:org-b 👍 and records passive removal notice for alpha!
    agent_react(&w.e, org_b, beta2, "beta2", "m-b2", "👍", Op::Remove).await.unwrap();
    assert_eq!(list_for_target(&w.c, w.org_id, "org_inbox", "x-a-out").await.unwrap().len(), 0);
    let a_notices: i64 = w.c.query_one("SELECT count(*) FROM ot.mail_reaction_notices WHERE org_id=$1 AND recipient_id=$2 AND delta='removed'", &[&w.org_id, &alpha]).await.unwrap().get(0);
    assert_eq!(a_notices, 1);
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn mail_projections_attach_reactions_and_resolve_live_renames() {
    let w = world().await;
    let alpha = w.agent(w.org_id, "alpha", "live").await;
    let beta = w.agent(w.org_id, "beta", "live").await;

    w.agent_to_user(w.org_id, "m-u1", alpha, "alpha", "With reaction").await;
    w.agent_to_user(w.org_id, "m-u2", alpha, "alpha", "Without reaction").await;
    w.agent_mail(w.org_id, "m-ab", alpha, "alpha", beta, "beta", "Peer msg", "pending", json!({})).await;

    user_react(&w.e, w.org_id, "m-u1", "👍", Op::Add).await.unwrap();
    agent_react(&w.e, w.org_id, beta, "beta", "m-ab", "👀", Op::Add).await.unwrap();

    // Rename beta -> beta-v2: projections must reflect live name!
    w.c.execute("UPDATE ot.agents SET name='beta-v2' WHERE id=$1", &[&beta]).await.unwrap();

    // 1. compute::user_mail
    let (_, read, _) = crate::feed::compute::user_mail(&w.c, w.org_id).await.unwrap();
    let u1 = read.iter().find(|(_, m)| m["id"] == "m-u1").unwrap();
    let u2 = read.iter().find(|(_, m)| m["id"] == "m-u2").unwrap();
    assert_eq!(u1.1["reactions"][0]["emoji"], "👍");
    assert_eq!(u1.1["reactions"][0]["actor_kind"], "user");
    assert!(u2.1.get("reactions").is_none(), "empty reactions must be omitted");

    // 2. mail_history::user_page
    let page = crate::domain::mail_history::user_page(&w.c, w.org_id, "inbox", None, None).await.unwrap();
    let p_u1 = page["delivered"].as_array().unwrap().iter().find(|m| m["id"] == "m-u1").unwrap();
    assert_eq!(p_u1["reactions"][0]["emoji"], "👍");

    // 3. compute::agent_mailbox (alpha sent m-ab -> shows beta-v2 👀!)
    let alpha_box = crate::feed::compute::agent_mailbox(&w.c, alpha).await.unwrap();
    let ab = alpha_box.iter().find(|(_, v)| v["mail"]["id"] == "m-ab").unwrap();
    assert_eq!(ab.1["mail"]["reactions"][0]["emoji"], "👀");
    assert_eq!(ab.1["mail"]["reactions"][0]["by"], "beta-v2");

    // 4. orgtree_inbox list/fetch/conversation
    let caller_beta = crate::runtime::Caller { org_id: w.org_id, org_slug: w.org_slug.clone(), agent_id: beta, name: "beta-v2".into() };
    let (ok, list_json) = crate::tools::call_tool(&w.e, &caller_beta, "orgtree_inbox", &json!({"action": "list"}), None).await;
    assert!(ok, "{list_json}");
    let list_val: Value = serde_json::from_str(&list_json).unwrap();
    let l_ab = list_val["messages"].as_array().unwrap().iter().find(|m| m["id"] == "m-ab").unwrap();
    assert_eq!(l_ab["reactions"][0]["emoji"], "👀");
    assert_eq!(l_ab["reactions"][0]["by"], "beta-v2");

    let (ok, fetch_json) = crate::tools::call_tool(&w.e, &caller_beta, "orgtree_inbox", &json!({"action": "fetch", "message_ids": ["m-ab"]}), None).await;
    assert!(ok, "{fetch_json}");
    let fetch_val: Value = serde_json::from_str(&fetch_json).unwrap();
    assert_eq!(fetch_val["messages"][0]["reactions"][0]["emoji"], "👀");

    let (ok, conv_json) = crate::tools::call_tool(&w.e, &caller_beta, "orgtree_inbox", &json!({"action": "conversation", "peer": "alpha"}), None).await;
    assert!(ok, "{conv_json}");
    let conv_val: Value = serde_json::from_str(&conv_json).unwrap();
    let c_ab = conv_val["messages"].as_array().unwrap().iter().find(|m| m["id"] == "m-ab").unwrap();
    assert_eq!(c_ab["reactions"][0]["emoji"], "👀");
}
