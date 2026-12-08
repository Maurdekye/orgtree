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
fn bundled_emoji_table_entries_all_pass_validator() {
    let data_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../apps/desktop/renderer/src/canvas/emojiData.ts");
    let src = std::fs::read_to_string(&data_path).unwrap_or_else(|e| {
        panic!("missing bundled emoji data at {}: {e}", data_path.display())
    });
    let marker = "export const EMOJI_PACKED = `";
    let start = src
        .find(marker)
        .expect("EMOJI_PACKED marker missing in apps/desktop/renderer/src/canvas/emojiData.ts")
        + marker.len();
    let rest = &src[start..];
    let end = rest
        .find("`;")
        .expect("closing backtick for EMOJI_PACKED missing");
    let packed = &rest[..end];

    let tones = ["\u{1F3FB}", "\u{1F3FC}", "\u{1F3FD}", "\u{1F3FE}", "\u{1F3FF}"];
    let mut base_count = 0usize;
    let mut tone_base_count = 0usize;
    let mut total_checked = 0usize;

    for (lineno, line) in packed.lines().enumerate() {
        if line.is_empty() {
            continue;
        }
        let cols: Vec<&str> = line.split('\t').collect();
        assert!(
            cols.len() >= 3,
            "malformed emojiData row {}: {line:?}",
            lineno + 1
        );
        let emoji = cols[1];
        let tone = cols.get(4).copied().unwrap_or("");
        let canon = emoji::canonicalize(emoji).unwrap_or_else(|e| {
            panic!("base row {} ({emoji:?}) rejected by emoji::canonicalize: {e}", lineno + 1)
        });
        assert_eq!(
            canon, emoji,
            "base row {} ({emoji:?}) is not already canonical (got {canon:?})",
            lineno + 1
        );
        base_count += 1;
        total_checked += 1;

        if !tone.is_empty() {
            tone_base_count += 1;
            for m in tones {
                let toned = if tone == "1" {
                    let mut chars = emoji.chars();
                    let first = chars.next().expect("non-empty emoji");
                    let rest_str = chars.as_str();
                    let tail = rest_str.strip_prefix('\u{FE0F}').unwrap_or(rest_str);
                    format!("{first}{m}{tail}")
                } else {
                    tone.replace('T', m)
                };
                let toned_canon = emoji::canonicalize(&toned).unwrap_or_else(|e| {
                    panic!(
                        "toned row {} ({toned:?}) rejected by emoji::canonicalize: {e}",
                        lineno + 1
                    )
                });
                assert_eq!(
                    toned_canon, toned,
                    "toned row {} ({toned:?}) is not canonical (got {toned_canon:?})",
                    lineno + 1
                );
                total_checked += 1;
            }
        }
    }

    assert!(base_count >= 1800, "expected full Unicode catalog (>=1800), got {base_count}");
    assert!(tone_base_count >= 300, "expected tone-capable entries (>=300), got {tone_base_count}");
    assert_eq!(total_checked, base_count + tone_base_count * 5);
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

// ---------------------------------------------------------------- Hub-synced reactions (Mail hub 2.9.0)

struct MockHubState {
    features: Vec<String>,
    version: String,
    react_status: u16,
    react_body: Value,
    retry_after: Option<String>,
    posts: Vec<(String, Option<String>, Value)>,
}

struct MockHub {
    addr: String,
    state: Arc<std::sync::Mutex<MockHubState>>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for MockHub {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn start_mock_hub(version: &str, features: &[&str]) -> MockHub {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = format!("http://{}", listener.local_addr().unwrap());
    let state = Arc::new(std::sync::Mutex::new(MockHubState {
        features: features.iter().map(|s| s.to_string()).collect(),
        version: version.to_string(),
        react_status: 200,
        react_body: json!({ "ok": true, "changed": true, "reactions": [] }),
        retry_after: None,
        posts: Vec::new(),
    }));
    let st = state.clone();
    let task = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else { break };
            let st = st.clone();
            tokio::spawn(async move {
                let mut buf = vec![0u8; 32768];
                let Ok(n) = sock.read(&mut buf).await else { return };
                if n == 0 {
                    return;
                }
                let raw = String::from_utf8_lossy(&buf[..n]).to_string();
                let mut parts = raw.splitn(2, "\r\n\r\n");
                let head = parts.next().unwrap_or("");
                let mut body_str = parts.next().unwrap_or("").to_string();
                let mut content_len = 0usize;
                let mut auth_hdr: Option<String> = None;
                for line in head.lines().skip(1) {
                    if let Some((k, v)) = line.split_once(':') {
                        if k.eq_ignore_ascii_case("content-length") {
                            content_len = v.trim().parse().unwrap_or(0);
                        } else if k.eq_ignore_ascii_case("x-org-auth") {
                            auth_hdr = Some(v.trim().to_string());
                        }
                    }
                }
                while body_str.len() < content_len {
                    let mut extra = vec![0u8; 8192];
                    let Ok(m) = sock.read(&mut extra).await else { break };
                    if m == 0 {
                        break;
                    }
                    body_str.push_str(&String::from_utf8_lossy(&extra[..m]));
                }
                let req_line = head.lines().next().unwrap_or("");
                let path = req_line.split_whitespace().nth(1).unwrap_or("/");
                let (status, extra_hdr, resp_body) = {
                    let mut guard = st.lock().unwrap();
                    if path.starts_with("/healthz") {
                        let b = json!({
                            "ok": true,
                            "name": "mock-hub",
                            "version": guard.version,
                            "features": guard.features,
                        });
                        (200u16, String::new(), b)
                    } else if path.starts_with("/api/reactions") {
                        let parsed: Value = serde_json::from_str(&body_str).unwrap_or(Value::Null);
                        guard.posts.push((path.to_string(), auth_hdr, parsed));
                        let extra = guard
                            .retry_after
                            .as_ref()
                            .map(|r| format!("Retry-After: {r}\r\n"))
                            .unwrap_or_default();
                        (guard.react_status, extra, guard.react_body.clone())
                    } else {
                        (404u16, String::new(), json!({ "detail": "not found" }))
                    }
                };
                let bytes = resp_body.to_string();
                let resp = format!(
                    "HTTP/1.1 {status} OK\r\nContent-Type: application/json\r\n{extra_hdr}Content-Length: {}\r\nConnection: close\r\n\r\n{bytes}",
                    bytes.len()
                );
                let _ = sock.write_all(resp.as_bytes()).await;
            });
        }
    });
    MockHub { addr, state, task }
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn hub_outbound_capability_gate_ref_counting_offline_collapse_and_drain() {
    let w = world().await;
    let a1 = w.agent(w.org_id, "alpha", "live").await;
    let a2 = w.agent(w.org_id, "beta", "live").await;

    let hub_old = start_mock_hub("2.8.0", &["last_active", "threads", "client_kinds"]).await;
    let hub_new = start_mock_hub("2.9.0", &["last_active", "threads", "client_kinds", "reactions"]).await;
    crate::net::fixture_hubs(
        &w.e,
        w.org_id,
        "acme.123456",
        &[
            ("old28", &hub_old.addr, Some("2.8.0"), &["alice.3f9c2a"]),
            ("new29", &hub_new.addr, Some("2.9.0"), &["alice.3f9c2a"]),
        ],
    );

    // 1. Old hub (2.8.0 without "reactions") refuses cleanly naming the hub (Q1-A).
    w.c.execute(
        "INSERT INTO ot.org_inbox (uid, org_id, dir, peer, body, by_name, state, net_id, hub, sender_agent_id)
         VALUES ('x-old', $1, 'in', '@net:alice.3f9c2a', 'from old hub', 'alice', 'delivered', 'net-old-1', 'old28', NULL)",
        &[&w.org_id],
    ).await.unwrap();
    w.c.execute(
        "INSERT INTO ot.mail (uid, org_id, sender, recipient_kind, recipient_agent_id, recipient_name, kind, body, state, extra)
         VALUES ('m-old', $1, '@net:alice.3f9c2a', 'agent', $2, 'alpha', 'message', 'from old hub', 'delivered', $3)",
        &[&w.org_id, &a1, &json!({"org_inbox_source": "x-old"})],
    ).await.unwrap();
    let err = agent_react(&w.e, w.org_id, a1, "alpha", "m-old", "👍", Op::Add).await.unwrap_err().to_string();
    assert!(err.contains("old28") && err.contains("2.9.0"), "expected hub name & 2.9.0 refusal, got: {err}");
    assert_eq!(w.count("SELECT count(*) FROM ot.net_pending_reactions").await, 0);

    // 2. Unsent queued outbound message refuses cleanly.
    w.c.execute(
        "INSERT INTO ot.org_inbox (uid, org_id, dir, peer, body, by_name, state, net_id, hub, sender_agent_id)
         VALUES ('x-queued', $1, 'out', '@net:alice.3f9c2a', 'still queued', 'alpha', 'queued', 'net-q-1', NULL, $2)",
        &[&w.org_id, &a1],
    ).await.unwrap();
    let err_q = agent_react(&w.e, w.org_id, a1, "alpha", "x-queued", "👍", Op::Add).await.unwrap_err().to_string();
    assert!(err_q.contains("unsent") || err_q.contains("hub"), "expected unsent refusal, got: {err_q}");

    // 3. Hub 2.9.0 message: ref-counting (0->1 queues, 1->2 local, offline collapse 2->1->0->1 -> 1 POST).
    w.c.execute(
        "INSERT INTO ot.org_inbox (uid, org_id, dir, peer, body, by_name, state, net_id, hub, sender_agent_id)
         VALUES ('x-new', $1, 'in', '@net:alice.3f9c2a', 'from 2.9 hub', 'alice', 'delivered', 'net-new-1', 'new29', NULL)",
        &[&w.org_id],
    ).await.unwrap();
    w.c.execute(
        "INSERT INTO ot.mail (uid, org_id, sender, recipient_kind, recipient_agent_id, recipient_name, kind, body, state, extra)
         VALUES ('m-n1', $1, '@net:alice.3f9c2a', 'agent', $2, 'alpha', 'message', 'from 2.9 hub', 'delivered', $4),
                ('m-n2', $1, '@net:alice.3f9c2a', 'agent', $3, 'beta', 'message', 'from 2.9 hub', 'delivered', $4)",
        &[&w.org_id, &a1, &a2, &json!({"org_inbox_source": "x-new"})],
    ).await.unwrap();

    let r1 = agent_react(&w.e, w.org_id, a1, "alpha", "m-n1", "👍", Op::Add).await.unwrap();
    assert_eq!(r1.hub_delivery, "queued");
    assert_eq!(w.count("SELECT count(*) FROM ot.net_pending_reactions WHERE net_id='net-new-1' AND op='add'").await, 1);

    let r2 = agent_react(&w.e, w.org_id, a2, "beta", "m-n2", "👍", Op::Add).await.unwrap();
    assert_eq!(r2.hub_delivery, "local", "1->2 ref-count must send zero extra hub traffic");
    assert_eq!(w.count("SELECT count(*) FROM ot.net_pending_reactions WHERE net_id='net-new-1'").await, 1);

    // Offline collapse: 2->1 (local), 1->0 (collapses pending row to remove), 0->1 (collapses back to add).
    let r3 = agent_react(&w.e, w.org_id, a1, "alpha", "m-n1", "👍", Op::Remove).await.unwrap();
    assert_eq!(r3.hub_delivery, "local");
    let r4 = agent_react(&w.e, w.org_id, a2, "beta", "m-n2", "👍", Op::Remove).await.unwrap();
    assert_eq!(r4.hub_delivery, "queued");
    assert_eq!(w.count("SELECT count(*) FROM ot.net_pending_reactions WHERE net_id='net-new-1' AND op='remove'").await, 1);
    let r5 = agent_react(&w.e, w.org_id, a1, "alpha", "m-n1", "👍", Op::Add).await.unwrap();
    assert_eq!(r5.hub_delivery, "queued");
    assert_eq!(w.count("SELECT count(*) FROM ot.net_pending_reactions WHERE net_id='net-new-1' AND op='add'").await, 1);

    // Drain sends ONE POST /api/reactions with org hub address only (never agent name!).
    let parts = w.e.net.parts.load_full();
    crate::net::reactions::drain(&w.e, &parts).await;
    assert_eq!(w.count("SELECT count(*) FROM ot.net_pending_reactions WHERE net_id='net-new-1'").await, 0);
    {
        let posts = &hub_new.state.lock().unwrap().posts;
        assert_eq!(posts.len(), 1);
        assert_eq!(posts[0].0, "/api/reactions");
        assert_eq!(posts[0].1.as_deref(), Some("acme.123456:s3cret"));
        assert_eq!(posts[0].2["message_id"], "net-new-1");
        assert_eq!(posts[0].2["emoji"], "👍");
        assert_eq!(posts[0].2["op"], "add");
        assert_eq!(posts[0].2["slug"], "acme.123456");
        assert!(!posts[0].2.to_string().contains("alpha"), "internal agent name must never cross wire");
    }

    // 4. Rate limit 429 keeps pending row with Retry-After backoff.
    {
        let mut st = hub_new.state.lock().unwrap();
        st.react_status = 429;
        st.retry_after = Some("15".into());
        st.react_body = json!({ "detail": "rate limited", "retry_after": 15 });
    }
    agent_react(&w.e, w.org_id, a1, "alpha", "m-n1", "❤️", Op::Add).await.unwrap();
    crate::net::reactions::drain(&w.e, &parts).await;
    let tries_429: i32 = w.c
        .query_one("SELECT tries FROM ot.net_pending_reactions WHERE net_id='net-new-1' AND emoji='❤️'", &[])
        .await.unwrap().get(0);
    assert_eq!(tries_429, 1);
    assert_eq!(w.count("SELECT count(*) FROM ot.mail_reactions WHERE target_uid='x-new' AND emoji='❤️'").await, 1);

    // 5. Terminal 403/404/422 drops pending row and reverts local optimistic add.
    w.c.execute("UPDATE ot.net_pending_reactions SET next_at = now() - interval '1 second' WHERE net_id='net-new-1' AND emoji='❤️'", &[]).await.unwrap();
    {
        let mut st = hub_new.state.lock().unwrap();
        st.react_status = 403;
        st.retry_after = None;
        st.react_body = json!({ "detail": "blocked", "blocked_by": "alice.3f9c2a" });
    }
    crate::net::reactions::drain(&w.e, &parts).await;
    assert_eq!(w.count("SELECT count(*) FROM ot.net_pending_reactions WHERE net_id='net-new-1' AND emoji='❤️'").await, 0);
    assert_eq!(w.count("SELECT count(*) FROM ot.mail_reactions WHERE target_uid='x-new' AND emoji='❤️'").await, 0, "terminal 403 must revert optimistic local add");
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn hub_inbound_multi_hub_union_no_wipe_no_double_wake_and_self_echo_filter() {
    let w = world().await;
    let alpha = w.agent(w.org_id, "alpha", "live").await;
    w.set_wake(w.org_id, "first").await;

    w.c.execute(
        "INSERT INTO ot.org_inbox (uid, org_id, dir, peer, body, by_name, state, net_id, hub, sender_agent_id)
         VALUES ('x-mh', $1, 'out', '@net:alice.3f9c2a', 'Multi-hub outbound', 'alpha', 'sent', 'net-mh-1', 'hub-a', $2)",
        &[&w.org_id, &alpha],
    ).await.unwrap();
    // Seed live cursors for both hubs (past bootstrap).
    w.c.execute(
        "INSERT INTO ot.net_reaction_cursors (org_id, hub_id, cursor) VALUES ($1, 'hub-a', '1'), ($1, 'hub-b', '1')",
        &[&w.org_id],
    ).await.unwrap();

    let t0 = chrono::DateTime::parse_from_rfc3339("2026-12-06T14:00:00.000Z").unwrap().with_timezone(&Utc);
    let t1 = chrono::DateTime::parse_from_rfc3339("2026-12-06T14:00:05.000Z").unwrap().with_timezone(&Utc);

    // Hub A delivers our own org echo + alice ❤️: own echo skipped, alice wakes alpha once.
    apply_hub_reaction_page(
        &w.e,
        w.org_id,
        "hub-a",
        "acme.123456",
        &[HubReactionChange {
            message_id: "net-mh-1".into(),
            reactions: vec![
                HubReactionItem { by: "acme.123456".into(), emoji: "👍".into(), at: t0 },
                HubReactionItem { by: "alice.3f9c2a".into(), emoji: "❤".into(), at: t1 },
            ],
        }],
        "2",
        false,
        false,
    ).await.unwrap();

    assert_eq!(w.count("SELECT count(*) FROM ot.net_hub_reactions WHERE org_inbox_uid='x-mh'").await, 1, "own org echo must not enter net_hub_reactions");
    assert_eq!(w.count("SELECT count(*) FROM ot.mail_reactions WHERE target_uid='x-mh' AND actor_kind='net' AND emoji='❤️'").await, 1);
    assert_eq!(w.count("SELECT count(*) FROM ot.mail WHERE kind='reaction' AND recipient_agent_id IS NOT NULL").await, 1);
    let cur_a: String = w.c.query_one("SELECT cursor FROM ot.net_reaction_cursors WHERE org_id=$1 AND hub_id='hub-a'", &[&w.org_id]).await.unwrap().get(0);
    assert_eq!(cur_a, "2");

    // Hub B delivers [] -> must NEVER wipe Hub A's reaction!
    apply_hub_reaction_page(
        &w.e,
        w.org_id,
        "hub-b",
        "acme.123456",
        &[HubReactionChange { message_id: "net-mh-1".into(), reactions: vec![] }],
        "2",
        false,
        false,
    ).await.unwrap();
    assert_eq!(w.count("SELECT count(*) FROM ot.mail_reactions WHERE target_uid='x-mh' AND actor_kind='net' AND emoji='❤️'").await, 1);
    assert_eq!(w.count("SELECT count(*) FROM ot.mail_reaction_notices").await, 0);

    // Switch to "always", mark prior wake delivered; Hub B now also reports alice ❤️ -> union unchanged, 0 duplicate wake!
    w.set_wake(w.org_id, "always").await;
    w.c.execute("UPDATE ot.mail SET state='delivered' WHERE kind='reaction'", &[]).await.unwrap();
    apply_hub_reaction_page(
        &w.e,
        w.org_id,
        "hub-b",
        "acme.123456",
        &[HubReactionChange {
            message_id: "net-mh-1".into(),
            reactions: vec![HubReactionItem { by: "alice.3f9c2a".into(), emoji: "❤️".into(), at: t1 }],
        }],
        "3",
        false,
        false,
    ).await.unwrap();
    assert_eq!(w.count("SELECT count(*) FROM ot.mail WHERE kind='reaction'").await, 1, "multi-hub dup must produce 0 wakes even under always");

    // Hub A drops alice ❤️ while Hub B still holds it -> still present!
    apply_hub_reaction_page(
        &w.e,
        w.org_id,
        "hub-a",
        "acme.123456",
        &[HubReactionChange { message_id: "net-mh-1".into(), reactions: vec![] }],
        "3",
        false,
        false,
    ).await.unwrap();
    assert_eq!(w.count("SELECT count(*) FROM ot.mail_reactions WHERE target_uid='x-mh' AND actor_kind='net'").await, 1);

    // Hub B also drops alice ❤️ -> union now empty -> removed + passive removal notice, 0 wakes.
    apply_hub_reaction_page(
        &w.e,
        w.org_id,
        "hub-b",
        "acme.123456",
        &[HubReactionChange { message_id: "net-mh-1".into(), reactions: vec![] }],
        "4",
        false,
        false,
    ).await.unwrap();
    assert_eq!(w.count("SELECT count(*) FROM ot.mail_reactions WHERE target_uid='x-mh' AND actor_kind='net'").await, 0);
    assert_eq!(w.count("SELECT count(*) FROM ot.mail_reaction_notices WHERE target_uid='x-mh' AND delta='removed'").await, 1);
    assert_eq!(w.count("SELECT count(*) FROM ot.mail WHERE kind='reaction'").await, 1);
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn hub_inbound_upgrade_bootstrap_multipage_offline_catchup_and_reset() {
    let w = world().await;
    let alpha = w.agent(w.org_id, "alpha", "live").await;
    w.set_wake(w.org_id, "first").await;

    for (uid, nid) in [("x-h1", "net-h1"), ("x-h2", "net-h2"), ("x-off", "net-off"), ("x-alw", "net-alw")] {
        w.c.execute(
            "INSERT INTO ot.org_inbox (uid, org_id, dir, peer, body, by_name, state, net_id, hub, sender_agent_id)
             VALUES ($1, $2, 'out', '@net:alice.3f9c2a', $1, 'alpha', 'sent', $3, 'hub-a', $4)",
            &[&uid, &w.org_id, &nid, &alpha],
        ).await.unwrap();
    }

    let t1 = chrono::DateTime::parse_from_rfc3339("2026-12-06T14:00:01.000Z").unwrap().with_timezone(&Utc);
    let t2 = chrono::DateTime::parse_from_rfc3339("2026-12-06T14:00:02.000Z").unwrap().with_timezone(&Utc);
    let t3 = chrono::DateTime::parse_from_rfc3339("2026-12-06T14:00:03.000Z").unwrap().with_timezone(&Utc);

    // 1. Multi-page silent upgrade bootstrap (page 1 more=true -> boot:10; page 2 more=false -> 20).
    apply_hub_reaction_page(
        &w.e, w.org_id, "hub-a", "acme.123456",
        &[HubReactionChange {
            message_id: "net-h1".into(),
            reactions: vec![HubReactionItem { by: "alice.3f9c2a".into(), emoji: "👍".into(), at: t1 }],
        }],
        "10", true, true,
    ).await.unwrap();
    let c1: String = w.c.query_one("SELECT cursor FROM ot.net_reaction_cursors WHERE org_id=$1 AND hub_id='hub-a'", &[&w.org_id]).await.unwrap().get(0);
    assert_eq!(c1, "boot:10");
    assert_eq!(w.count("SELECT count(*) FROM ot.mail WHERE kind='reaction'").await, 0);
    assert_eq!(w.count("SELECT count(*) FROM ot.mail_reaction_notices").await, 0);
    assert_eq!(w.count("SELECT count(*) FROM ot.mail_reaction_state WHERE target_uid='x-h1'").await, 1);

    apply_hub_reaction_page(
        &w.e, w.org_id, "hub-a", "acme.123456",
        &[HubReactionChange {
            message_id: "net-h2".into(),
            reactions: vec![HubReactionItem { by: "bob.2".into(), emoji: "👀".into(), at: t1 }],
        }],
        "20", true, false,
    ).await.unwrap();
    let c2: String = w.c.query_one("SELECT cursor FROM ot.net_reaction_cursors WHERE org_id=$1 AND hub_id='hub-a'", &[&w.org_id]).await.unwrap().get(0);
    assert_eq!(c2, "20");
    assert_eq!(w.count("SELECT count(*) FROM ot.mail WHERE kind='reaction'").await, 0);
    assert_eq!(w.count("SELECT count(*) FROM ot.mail_reaction_notices").await, 0);
    assert_eq!(w.count("SELECT count(*) FROM ot.mail_reaction_state WHERE target_uid='x-h2'").await, 1);

    // Live reaction on already-bootstrapped x-h1 must NOT wake under "first" (routes to passive notice).
    apply_hub_reaction_page(
        &w.e, w.org_id, "hub-a", "acme.123456",
        &[HubReactionChange {
            message_id: "net-h1".into(),
            reactions: vec![
                HubReactionItem { by: "alice.3f9c2a".into(), emoji: "👍".into(), at: t1 },
                HubReactionItem { by: "carol.3".into(), emoji: "🔥".into(), at: t2 },
            ],
        }],
        "21", false, false,
    ).await.unwrap();
    assert_eq!(w.count("SELECT count(*) FROM ot.mail WHERE kind='reaction'").await, 0);
    assert_eq!(w.count("SELECT count(*) FROM ot.mail_reaction_notices WHERE target_uid='x-h1' AND emoji='🔥'").await, 1);

    // 2. Offline catch-up ordering: bob @ t2 listed before alice @ t1 -> alice @ t1 wins first latch, bob @ t2 passive notice!
    apply_hub_reaction_page(
        &w.e, w.org_id, "hub-a", "acme.123456",
        &[HubReactionChange {
            message_id: "net-off".into(),
            reactions: vec![
                HubReactionItem { by: "bob.2".into(), emoji: "❤️".into(), at: t2 },
                HubReactionItem { by: "alice.1".into(), emoji: "👍".into(), at: t1 },
            ],
        }],
        "22", false, false,
    ).await.unwrap();
    let first_actor: String = w.c.query_one("SELECT first_actor_id FROM ot.mail_reaction_state WHERE target_uid='x-off'", &[]).await.unwrap().get(0);
    assert_eq!(first_actor, "@net:alice.1", "earliest timestamp must claim first-wake latch");
    assert_eq!(w.count("SELECT count(*) FROM ot.mail WHERE kind='reaction'").await, 1);
    assert_eq!(w.count("SELECT count(*) FROM ot.mail_reaction_notices WHERE target_uid='x-off' AND actor_id='@net:bob.2'").await, 1);

    // 3. Hub reset replay + "always" burst coalescing + pre-delivery retract cancel.
    w.set_wake(w.org_id, "always").await;
    apply_hub_reaction_page(
        &w.e, w.org_id, "hub-a", "acme.123456",
        &[HubReactionChange {
            message_id: "net-alw".into(),
            reactions: vec![
                HubReactionItem { by: "alice.1".into(), emoji: "👍".into(), at: t1 },
                HubReactionItem { by: "bob.2".into(), emoji: "🔥".into(), at: t2 },
            ],
        }],
        "23", false, false,
    ).await.unwrap();
    // Both external peers have distinct trust buckets (ext:@net:alice.1 vs ext:@net:bob.2) so trust boundaries never mix,
    // while two reactions from alice.1 coalesce into one pending row!
    apply_hub_reaction_page(
        &w.e, w.org_id, "hub-a", "acme.123456",
        &[HubReactionChange {
            message_id: "net-alw".into(),
            reactions: vec![
                HubReactionItem { by: "alice.1".into(), emoji: "👍".into(), at: t1 },
                HubReactionItem { by: "alice.1".into(), emoji: "✅".into(), at: t3 },
                HubReactionItem { by: "bob.2".into(), emoji: "🔥".into(), at: t2 },
            ],
        }],
        "24", false, false,
    ).await.unwrap();
    let alice_pending: i64 = w.c.query_one(
        "SELECT count(*) FROM ot.mail WHERE kind='reaction' AND state='pending' AND extra->'reaction_target'->>'uid'='x-alw' AND extra->>'reaction_bucket'='ext:@net:alice.1'",
        &[],
    ).await.unwrap().get(0);
    assert_eq!(alice_pending, 1, "same-peer burst must coalesce in-place into one pending wake row");

    // Pre-delivery retract: both alice.1 reactions vanish -> pending wake row for alice.1 is deleted cleanly!
    apply_hub_reaction_page(
        &w.e, w.org_id, "hub-a", "acme.123456",
        &[HubReactionChange {
            message_id: "net-alw".into(),
            reactions: vec![HubReactionItem { by: "bob.2".into(), emoji: "🔥".into(), at: t2 }],
        }],
        "25", false, false,
    ).await.unwrap();
    let alice_after: i64 = w.c.query_one(
        "SELECT count(*) FROM ot.mail WHERE kind='reaction' AND state='pending' AND extra->'reaction_target'->>'uid'='x-alw' AND extra->>'reaction_bucket'='ext:@net:alice.1'",
        &[],
    ).await.unwrap().get(0);
    assert_eq!(alice_after, 0, "retracted pending adds must cancel the wake row");
    assert_eq!(w.count("SELECT count(*) FROM ot.mail_reaction_notices WHERE target_uid='x-alw' AND actor_id='@net:alice.1'").await, 0);
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn hub_poller_end_to_end_messages_before_reactions_and_re_register() {
    let w = world().await;
    let hub_old = start_mock_hub("2.8.0", &["last_active", "threads", "client_kinds"]).await;
    let hub_new = start_mock_hub("2.9.0", &["last_active", "threads", "client_kinds", "reactions"]).await;
    crate::net::fixture_hubs(
        &w.e,
        w.org_id,
        "acme.123456",
        &[
            ("old28", &hub_old.addr, Some("2.8.0"), &["alice.3f9c2a"]),
            ("new29", &hub_new.addr, Some("2.9.0"), &["alice.3f9c2a"]),
        ],
    );
    let parts = w.e.net.parts.load_full();
    let part = parts[0].clone();

    // 1. Old hub omits "reactions" from poll body.
    let mut ask_old = Some(json!({ "threads": { "acme.123456": "1" }, "client_kinds": true }));
    let sent_old = crate::net::reactions::attach_poll(
        &w.e,
        &[(part.clone(), "old28".into())],
        &hub_old.addr,
        &mut ask_old,
        &[(w.org_id, "1".into())],
        &HashSet::new(),
    ).await;
    assert!(sent_old.is_empty());
    assert!(ask_old.as_ref().unwrap().get("reactions").is_none());

    // 2. New hub attaches "reactions": { "acme.123456": "" } with bootstrap=true.
    let mut ask_new = Some(json!({ "threads": { "acme.123456": "1" }, "client_kinds": true }));
    let sent_new = crate::net::reactions::attach_poll(
        &w.e,
        &[(part.clone(), "new29".into())],
        &hub_new.addr,
        &mut ask_new,
        &[(w.org_id, "1".into())],
        &HashSet::new(),
    ).await;
    assert_eq!(sent_new.len(), 1);
    assert!(sent_new[0].bootstrap);
    assert_eq!(ask_new.as_ref().unwrap()["reactions"], json!({ "acme.123456": "" }));

    // 3. Same poll delivers a new message AND its reaction: message stored first, then reactions::heard attaches it!
    w.c.execute(
        "INSERT INTO ot.org_inbox (uid, org_id, dir, peer, body, by_name, state, net_id, hub)
         VALUES ('x-in1', $1, 'in', '@net:alice.3f9c2a', 'Hello with reaction', 'alice', 'delivered', 'net-in-1', 'new29')",
        &[&w.org_id],
    ).await.unwrap();
    let poll_answer = json!({
        "reactions": {
            "acme.123456": {
                "cursor": "7",
                "more": false,
                "changes": [{
                    "message_id": "net-in-1",
                    "reactions": [{ "by": "alice.3f9c2a", "emoji": "👀", "at": "2026-12-06T15:00:00.000Z" }]
                }]
            }
        }
    });
    let more = crate::net::reactions::heard(&w.e, &[(part.clone(), "new29".into())], &poll_answer, &sent_new).await;
    assert!(!more);
    let rx = list_for_target(&w.c, w.org_id, "org_inbox", "x-in1").await.unwrap();
    assert_eq!(rx.len(), 1);
    assert_eq!(rx[0]["emoji"], "👀");
    assert_eq!(rx[0]["actor_id"], "@net:alice.3f9c2a");

    // 4. Re-registration resets existing live cursor to "" without deleting the row (stays non-bootstrap!).
    crate::net::reactions::registered(&w.e, w.org_id, "new29").await;
    let cur_after: String = w.c.query_one("SELECT cursor FROM ot.net_reaction_cursors WHERE org_id=$1 AND hub_id='new29'", &[&w.org_id]).await.unwrap().get(0);
    assert_eq!(cur_after, "");
    let mut ask_after = None;
    let sent_after = crate::net::reactions::attach_poll(
        &w.e,
        &[(part, "new29".into())],
        &hub_new.addr,
        &mut ask_after,
        &[],
        &HashSet::new(),
    ).await;
    assert_eq!(sent_after.len(), 1);
    assert!(!sent_after[0].bootstrap, "re-registration after live cursor must keep bootstrap=false");
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn reaction_change_notices_produce_transcript_cards_across_wake_modes_and_reactors() {
    let w = world().await;
    let alpha = w.agent(w.org_id, "alpha", "live").await;
    let beta = w.agent(w.org_id, "beta", "live").await;

    // 1. Default ("first") mode: first reaction wakes as mail -> ZERO passive notice cards (no duplicate!).
    w.set_wake(w.org_id, "first").await;
    w.agent_to_user(w.org_id, "m-build", alpha, "alpha", "Orgtree 4.10.0-alpha.1 built").await;
    let first = user_react(&w.e, w.org_id, "m-build", "👍", Op::Add).await.unwrap();
    assert!(first.woke_author);
    // Simulate delivery of the first waking mail so later changes are not cancelled pre-delivery.
    w.c.execute("UPDATE ot.mail SET state='delivered' WHERE recipient_agent_id=$1 AND kind='reaction'", &[&alpha]).await.unwrap();
    let t0 = w.new_turn(alpha).await;
    {
        let mut conn = w.e.db.get().await.unwrap();
        let tx = conn.transaction().await.unwrap();
        let c0 = claim_notices_for_turn(&tx, w.org_id, alpha, t0).await.unwrap();
        tx.commit().await.unwrap();
        assert!(c0.notice_lines.is_empty());
        assert!(c0.transcript_rows.is_empty(), "waking first reaction must not produce a second notice card");
    }

    // 2. Swap under "first" mode: user removes 👍 and adds 😂 😮 -> 1 unchanged ORG NOTICES line + 1 card.
    user_react(&w.e, w.org_id, "m-build", "👍", Op::Remove).await.unwrap();
    user_react(&w.e, w.org_id, "m-build", "😂", Op::Add).await.unwrap();
    user_react(&w.e, w.org_id, "m-build", "😮", Op::Add).await.unwrap();

    // Unsent turn claim -> release -> must be claimable cleanly on the actual delivered turn.
    let t_fail = w.new_turn(alpha).await;
    {
        let mut conn = w.e.db.get().await.unwrap();
        let tx = conn.transaction().await.unwrap();
        let c_fail = claim_notices_for_turn(&tx, w.org_id, alpha, t_fail).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(c_fail.notice_lines.len(), 1);
        assert_eq!(c_fail.transcript_rows.len(), 1);
    }
    release_claimed_notices(&w.e, t_fail).await.unwrap();

    let t1 = w.new_turn(alpha).await;
    let c1 = {
        let mut conn = w.e.db.get().await.unwrap();
        let tx = conn.transaction().await.unwrap();
        let c = claim_notices_for_turn(&tx, w.org_id, alpha, t1).await.unwrap();
        tx.commit().await.unwrap();
        c
    };
    assert_eq!(c1.notice_lines.len(), 1);
    assert!(c1.notice_lines[0].1.contains("user removed 👍, added 😂 😮 (now: 😂×1, 😮×1)"), "{}", c1.notice_lines[0].1);
    assert_eq!(c1.transcript_rows.len(), 1, "one card for the batched swap notice");
    let card1 = &c1.transcript_rows[0];
    assert_eq!(card1["from"], "@user");
    assert_eq!(card1["kind"], "reaction");
    assert_eq!(card1["notice"], false);
    assert!(card1.get("id").is_none());
    assert_eq!(card1["body"], "Changed reaction: 😂 😮, removed 👍");
    assert_eq!(card1["reply_to"]["kind"], "mail");
    assert_eq!(card1["reply_to"]["box"], "user");
    assert_eq!(card1["reply_to"]["id"], "m-build");
    assert_eq!(card1["reply_to"]["from"], "alpha");
    assert_eq!(card1["reply_to"]["gist"], "Orgtree 4.10.0-alpha.1 built");
    assert_eq!(card1["replies"][0]["id"], "m-build");
    acknowledge_notices(&w.c, t1).await.unwrap();

    // 3. Partial removal leaving remaining reaction -> "Changed reaction: 😂, removed 😮"
    user_react(&w.e, w.org_id, "m-build", "😮", Op::Remove).await.unwrap();
    let t2 = w.new_turn(alpha).await;
    let c2 = {
        let mut conn = w.e.db.get().await.unwrap();
        let tx = conn.transaction().await.unwrap();
        let c = claim_notices_for_turn(&tx, w.org_id, alpha, t2).await.unwrap();
        tx.commit().await.unwrap();
        c
    };
    assert_eq!(c2.transcript_rows.len(), 1);
    assert_eq!(c2.transcript_rows[0]["body"], "Changed reaction: 😂, removed 😮");
    acknowledge_notices(&w.c, t2).await.unwrap();

    // 4. Removing the last reaction -> "Removed reaction 😂"
    user_react(&w.e, w.org_id, "m-build", "😂", Op::Remove).await.unwrap();
    let t3 = w.new_turn(alpha).await;
    let c3 = {
        let mut conn = w.e.db.get().await.unwrap();
        let tx = conn.transaction().await.unwrap();
        let c = claim_notices_for_turn(&tx, w.org_id, alpha, t3).await.unwrap();
        tx.commit().await.unwrap();
        c
    };
    assert_eq!(c3.transcript_rows.len(), 1);
    assert_eq!(c3.transcript_rows[0]["from"], "@user");
    assert_eq!(c3.transcript_rows[0]["body"], "Removed reaction 😂");
    acknowledge_notices(&w.c, t3).await.unwrap();

    // 5. "always" mode: waking add produces 0 notice cards; removal produces 1 notice card.
    w.set_wake(w.org_id, "always").await;
    let always_add = user_react(&w.e, w.org_id, "m-build", "👀", Op::Add).await.unwrap();
    assert!(always_add.woke_author);
    w.c.execute("UPDATE ot.mail SET state='delivered' WHERE recipient_agent_id=$1 AND kind='reaction'", &[&alpha]).await.unwrap();
    let t4 = w.new_turn(alpha).await;
    {
        let mut conn = w.e.db.get().await.unwrap();
        let tx = conn.transaction().await.unwrap();
        let c4 = claim_notices_for_turn(&tx, w.org_id, alpha, t4).await.unwrap();
        tx.commit().await.unwrap();
        assert!(c4.transcript_rows.is_empty(), "waking add under always mode must not duplicate into a notice card");
    }
    user_react(&w.e, w.org_id, "m-build", "👀", Op::Remove).await.unwrap();
    let t5 = w.new_turn(alpha).await;
    let c5 = {
        let mut conn = w.e.db.get().await.unwrap();
        let tx = conn.transaction().await.unwrap();
        let c = claim_notices_for_turn(&tx, w.org_id, alpha, t5).await.unwrap();
        tx.commit().await.unwrap();
        c
    };
    assert_eq!(c5.transcript_rows.len(), 1);
    assert_eq!(c5.transcript_rows[0]["body"], "Removed reaction 👀");
    acknowledge_notices(&w.c, t5).await.unwrap();

    // 6. "never" mode + agent reactor (beta) + multi-actor batched single card + net-zero cancellation.
    w.set_wake(w.org_id, "never").await;
    w.agent_mail(w.org_id, "m-peer", alpha, "alpha", beta, "beta", "Peer update", "delivered", json!({})).await;
    agent_react(&w.e, w.org_id, beta, "beta", "m-peer", "🔥", Op::Add).await.unwrap();
    // Net-zero add+remove on same emoji cancels completely -> never shown in transcript!
    agent_react(&w.e, w.org_id, beta, "beta", "m-peer", "✅", Op::Add).await.unwrap();
    agent_react(&w.e, w.org_id, beta, "beta", "m-peer", "✅", Op::Remove).await.unwrap();
    let t6 = w.new_turn(alpha).await;
    let c6 = {
        let mut conn = w.e.db.get().await.unwrap();
        let tx = conn.transaction().await.unwrap();
        let c = claim_notices_for_turn(&tx, w.org_id, alpha, t6).await.unwrap();
        tx.commit().await.unwrap();
        c
    };
    assert_eq!(c6.transcript_rows.len(), 1);
    assert_eq!(c6.transcript_rows[0]["from"], "beta");
    assert_eq!(c6.transcript_rows[0]["body"], "Changed reaction: 🔥");
    assert_eq!(c6.transcript_rows[0]["reply_to"]["box"], "node");
    assert_eq!(c6.transcript_rows[0]["reply_to"]["node"], "beta");
    assert_eq!(c6.transcript_rows[0]["reply_to"]["id"], "m-peer");
    acknowledge_notices(&w.c, t6).await.unwrap();

    // Multi-actor change on one message (two @net: hub reactors) produces ONE card matching the ONE notice line.
    w.c.execute(
        "INSERT INTO ot.org_inbox (uid, org_id, dir, peer, body, sender_agent_id, by_name, state, net_id, hub)
         VALUES ('x-out', $1, 'out', '@net:bob.2', 'Outbound release note', $2, 'alpha', 'sent', 'net-out-1', 'h1')",
        &[&w.org_id, &alpha],
    ).await.unwrap();
    apply_hub_reaction_page(
        &w.e,
        w.org_id,
        "h1",
        "rx-fixture.1",
        &[HubReactionChange {
            message_id: "net-out-1".into(),
            reactions: vec![HubReactionItem { by: "bob.2".into(), emoji: "👍".into(), at: Utc::now() }],
        }],
        "1",
        false,
        false,
    ).await.unwrap();
    let t7 = w.new_turn(alpha).await;
    let c7 = {
        let mut conn = w.e.db.get().await.unwrap();
        let tx = conn.transaction().await.unwrap();
        let c = claim_notices_for_turn(&tx, w.org_id, alpha, t7).await.unwrap();
        tx.commit().await.unwrap();
        c
    };
    assert_eq!(c7.transcript_rows.len(), 1);
    assert_eq!(c7.transcript_rows[0]["from"], "@net:bob.2");
    assert_eq!(c7.transcript_rows[0]["body"], "Changed reaction: 👍");
    assert_eq!(c7.transcript_rows[0]["reply_to"]["box"], "org");
    assert_eq!(c7.transcript_rows[0]["reply_to"]["id"], "x-out");
    acknowledge_notices(&w.c, t7).await.unwrap();

    // Now BOTH @net:bob.2 (swaps 👍 -> 🔥) and @net:alice.1 (adds 👀) change reactions on x-out before next turn.
    apply_hub_reaction_page(
        &w.e,
        w.org_id,
        "h1",
        "rx-fixture.1",
        &[HubReactionChange {
            message_id: "net-out-1".into(),
            reactions: vec![
                HubReactionItem { by: "bob.2".into(), emoji: "🔥".into(), at: Utc::now() },
                HubReactionItem { by: "alice.1".into(), emoji: "👀".into(), at: Utc::now() },
            ],
        }],
        "2",
        false,
        false,
    ).await.unwrap();
    let t8 = w.new_turn(alpha).await;
    let c8 = {
        let mut conn = w.e.db.get().await.unwrap();
        let tx = conn.transaction().await.unwrap();
        let c = claim_notices_for_turn(&tx, w.org_id, alpha, t8).await.unwrap();
        tx.commit().await.unwrap();
        c
    };
    assert_eq!(c8.notice_lines.len(), 1, "one notice line for both reactors");
    assert_eq!(c8.transcript_rows.len(), 1, "one batched card matching the one notice line");
    assert_eq!(c8.transcript_rows[0]["from"], "@system");
    let body8 = c8.transcript_rows[0]["body"].as_str().unwrap();
    assert!(body8.contains("@net:bob.2: 🔥, removed 👍"), "{body8}");
    assert!(body8.contains("@net:alice.1: 👀"), "{body8}");
    acknowledge_notices(&w.c, t8).await.unwrap();
}
