//! Feed rights are outside-mail rights (design 6.3; the user: "interacting with a feed has the same permission
//! requirements as interacting with outside contacts"; lead 2026-12-17 mce2de160aaa3: reuse the helpers that
//! decide outside mail and walk the cases). Each case asserts the feed right AND that feeds and outside mail
//! (`orginbox::may_send_extern`) agree. Same isolated `orginbox_queue_fixture` database as
//! `orginbox::queue_tests`; run them one at a time:
//! `cargo test -p orgtree-engine --bin orgtree-engine -- --ignored --test-threads=1 domain::hub_feeds::rights_tests`.
use serde_json::{json, Value};
use tokio_postgres::NoTls;

use super::*;

pub(crate) struct World {
    pub(crate) e: Arc<Engine>,
    pub(crate) c: tokio_postgres::Client,
    pub(crate) org: i64,
    pub(crate) ids: std::collections::BTreeMap<&'static str, i64>,
}

/// An engine on the fixture's database as it is: the world's own, or a second one that starts where the first stopped.
#[nolog]
pub(crate) fn engine_on(org: i64) -> Arc<Engine> {
    let cfg: tokio_postgres::Config = std::env::var("ORGTREE_ORGINBOX_TEST_URL").expect("explicit synthetic fixture URL").parse().unwrap();
    let mut engine = Engine::for_tests(std::path::PathBuf::from(std::env::var("ORGTREE_ORGINBOX_TEST_ROOT").expect("owned engine root")));
    let mgr = deadpool_postgres::Manager::from_config(cfg, NoTls, deadpool_postgres::ManagerConfig { recycling_method: deadpool_postgres::RecyclingMethod::Fast });
    Arc::get_mut(&mut engine).unwrap().db = deadpool_postgres::Pool::builder(mgr).max_size(4).runtime(deadpool_postgres::Runtime::Tokio1).build().unwrap();
    engine.orgs.insert(crate::orgs::provisional(org, "feeds-r".into(), "feeds-r".into(), "feeds-r".into()));
    engine
}

/// Org `feeds-r`: top-level `boss` with `front`, `scout` and `plain` under it; a top-level project `pool` with
/// `worker` under it; a top-level project `side` with `helper` under it. No grants yet.
#[nolog]
pub(crate) async fn world(settings: Value) -> World {
    let url = std::env::var("ORGTREE_ORGINBOX_TEST_URL").expect("explicit synthetic fixture URL");
    let cfg: tokio_postgres::Config = url.parse().unwrap();
    assert_eq!(cfg.get_dbname(), Some("orginbox_queue_fixture"));
    assert_eq!(cfg.get_user(), Some("orginbox_queue_fixture"));
    let (mut c, connection) = cfg.connect(NoTls).await.unwrap();
    tokio::spawn(async move {
        let _ = connection.await;
    });
    c.batch_execute("DROP SCHEMA IF EXISTS ot CASCADE; DROP TABLE IF EXISTS public.ot_migrations").await.unwrap();
    crate::migrate::run(&mut c, &|_| {}).await.unwrap();
    let org: i64 = c
        .query_one("INSERT INTO ot.orgs(uuid,slug,name,settings) VALUES(gen_random_uuid(),'feeds-r','r',$1) RETURNING id", &[&settings])
        .await
        .unwrap()
        .get(0);
    let engine = engine_on(org);
    let mut ids = std::collections::BTreeMap::new();
    let node = |name: &'static str, kind: &'static str, parent: Option<i64>| {
        let c = &c;
        async move {
            let tier = if kind == "project" { "project" } else { "sol" };
            let id: i64 = c
                .query_one(
                    "INSERT INTO ot.agents(org_id,name,parent_id,kind,tier,state,scope,born) VALUES($1,$2,$3,$4,$5,'live','{}','2026-12-17') RETURNING id",
                    &[&org, &name, &parent, &kind, &tier],
                )
                .await
                .unwrap()
                .get(0);
            (name, id)
        }
    };
    let (n, boss) = node("boss", "agent", None).await;
    ids.insert(n, boss);
    for name in ["front", "scout", "plain"] {
        let (n, id) = node(name, "agent", Some(boss)).await;
        ids.insert(n, id);
    }
    let (n, pool) = node("pool", "project", None).await;
    ids.insert(n, pool);
    let (n, id) = node("worker", "agent", Some(pool)).await;
    ids.insert(n, id);
    let (n, side) = node("side", "project", None).await;
    ids.insert(n, side);
    let (n, id) = node("helper", "agent", Some(side)).await;
    ids.insert(n, id);
    World { e: engine, c, org, ids }
}

impl World {
    #[nolog]
    pub(crate) async fn grant(&self, grantee: &str, grantor: &str) {
        self.c
            .execute("INSERT INTO ot.audiences (org_id, grantee, grantor, reason) VALUES ($1,$2,$3,'fixture')", &[&self.org, &grantee, &grantor])
            .await
            .unwrap();
    }
    /// The feed right of `name`, after checking that feeds and outside mail agree on it.
    #[nolog]
    async fn feed_right(&self, name: &str) -> Option<Right> {
        let id = self.ids[name];
        let got = right(&self.e, self.org, id).await.unwrap();
        let mail = orginbox::may_send_extern(&self.e, self.org, id, name).await.unwrap();
        assert_eq!(got.is_some(), mail, "{name}: feeds say {got:?}, outside mail says {mail}");
        got
    }
}

#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_holder_a_weak_link_and_a_top_level_agent_beside_a_holder() {
    let w = world(json!({ "org_inbox_multi_holder": true })).await;
    w.grant("front", "@extern").await;
    w.grant("scout", "@extern-weak").await;
    assert_eq!(w.feed_right("front").await, Some(Right::Holder), "a holder reads, subscribes and writes");
    assert_eq!(w.feed_right("scout").await, Some(Right::Weak), "a weak link inspects, posts and reacts");
    assert_eq!(w.feed_right("boss").await, Some(Right::Weak), "a top-level agent beside another holder is a weak link");
    assert_eq!(w.feed_right("plain").await, None, "an agent with neither has nothing");
    // under top-level projects that hold nothing, an agent is top-level for outside mail
    assert_eq!(w.feed_right("worker").await, Some(Right::Weak));
    assert_eq!(w.feed_right("helper").await, Some(Right::Weak));
    let mut holders = may_subscribe(&w.e, w.org).await.unwrap();
    holders.sort();
    assert_eq!(holders, vec!["front".to_string()]);
    // what each refusal says, and its code
    let weak = require(&w.e, w.org, w.ids["scout"], Need::Subscribe).await.unwrap_err();
    let coded = weak.downcast_ref::<crate::domain::undo::Coded>().expect("a coded refusal");
    assert_eq!((coded.status, coded.code), (403, "feed_right"));
    assert_eq!(coded.extra, json!({ "need": "subscribe", "has": "weak" }));
    assert!(coded.detail.contains("holder"), "{}", coded.detail);
    assert_eq!(require(&w.e, w.org, w.ids["scout"], Need::Write).await.unwrap(), Right::Weak);
    let none = require(&w.e, w.org, w.ids["plain"], Need::Inspect).await.unwrap_err();
    assert_eq!(none.downcast_ref::<crate::domain::undo::Coded>().unwrap().extra, json!({ "need": "inspect", "has": null }));
}

#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn top_level_agents_are_holders_while_nobody_holds_the_mailbox() {
    let w = world(json!({})).await;
    w.grant("scout", "@extern-weak").await;
    assert_eq!(w.feed_right("boss").await, Some(Right::Holder), "no other holder: a top-level agent is one");
    assert_eq!(w.feed_right("worker").await, Some(Right::Holder));
    assert_eq!(w.feed_right("scout").await, Some(Right::Weak), "a weak link is not a holder and stays weak");
    assert_eq!(w.feed_right("front").await, None);
    let mut holders = may_subscribe(&w.e, w.org).await.unwrap();
    holders.sort();
    assert_eq!(holders, vec!["boss".to_string(), "helper".to_string(), "worker".to_string()]);
}

#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_holding_project_takes_its_members_out_and_makes_top_level_agents_weak() {
    let w = world(json!({})).await;
    w.grant("pool", "@extern").await;
    // an agent under a holding project is not top-level for outside mail, and has no feed right of its own
    assert_eq!(w.feed_right("worker").await, None);
    // another holder exists (a project): top-level agents are weak links
    assert_eq!(w.feed_right("boss").await, Some(Right::Weak));
    assert_eq!(w.feed_right("helper").await, Some(Right::Weak));
    assert!(may_subscribe(&w.e, w.org).await.unwrap().is_empty(), "a project holds no feed subscription");
}

#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_closed_mailbox_or_the_kill_switch_shuts_every_right() {
    let w = world(json!({ "org_inbox_multi_holder": true })).await;
    w.grant("front", "@extern").await;
    w.grant("scout", "@extern-weak").await;
    w.c.execute("UPDATE ot.orgs SET settings = settings || '{\"org_inbox_enabled\": false}'::jsonb WHERE id = $1", &[&w.org]).await.unwrap();
    for name in ["front", "scout", "boss"] {
        assert_eq!(w.feed_right(name).await, None, "{name} under a closed mailbox");
    }
    assert!(may_subscribe(&w.e, w.org).await.unwrap().is_empty());
    w.c.execute("UPDATE ot.orgs SET settings = settings - 'org_inbox_enabled', killswitch = '{\"by\": \"user\"}' WHERE id = $1", &[&w.org]).await.unwrap();
    for name in ["front", "scout", "boss"] {
        assert_eq!(right(&w.e, w.org, w.ids[name]).await.unwrap(), None, "{name} under the kill switch");
    }
    assert!(may_subscribe(&w.e, w.org).await.unwrap().is_empty());
    // a halted or retired agent: retired has nothing
    w.c.execute("UPDATE ot.orgs SET killswitch = NULL WHERE id = $1", &[&w.org]).await.unwrap();
    w.c.execute("UPDATE ot.agents SET state = 'archived' WHERE id = $1", &[&w.ids["front"]]).await.unwrap();
    assert_eq!(w.feed_right("front").await, None, "a retired holder");
}

#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_thread_link_or_a_queue_job_gives_nothing_in_a_feed() {
    // design 6.3: "A link to a thread, or a job taken from a project's queue, gives nothing in a feed."
    let w = world(json!({ "org_inbox_multi_holder": true })).await;
    w.grant("front", "@extern").await;
    // `plain` binds a hub thread and `scout` is its weak link: neither is a holder or a weak link of the mailbox
    for (node, role) in [("plain", "primary"), ("scout", "weak")] {
        w.c.execute(
            "INSERT INTO ot.hub_thread_links (org_id, peer, name, node_id, role, granted_by) VALUES ($1, '@net:bob.1', 'auth-fix', $2, $3, 'fixture')",
            &[&w.org, &w.ids[node], &role],
        )
        .await
        .unwrap();
    }
    assert_eq!(w.feed_right("plain").await, None, "a thread's binder has no feed right");
    assert_eq!(w.feed_right("scout").await, None, "a thread's weak link has no feed right");
    // `pool` holds the mailbox as a project; `worker` took one of its outside jobs, the way the queue hands it
    // out (orginbox::queue_tests t8): the job and the worker's copy
    w.grant("pool", "@extern").await;
    let job = format!("m{}", uuid::Uuid::new_v4().simple());
    let copy = format!("m{}", uuid::Uuid::new_v4().simple());
    w.c.execute(
        "INSERT INTO ot.mail(uid,org_id,sender,recipient_kind,recipient_agent_id,recipient_name,body,state,extra) VALUES($1,$2,'@net:bob.1','agent',$3,'pool','hello','read',$4)",
        &[&job, &w.org, &w.ids["pool"], &json!({ "org_inbox": true, "claimed": { "by_id": w.ids["worker"], "ack": true, "copy": copy } })],
    )
    .await
    .unwrap();
    w.c.execute(
        "INSERT INTO ot.mail(uid,org_id,sender,recipient_kind,recipient_agent_id,recipient_name,body,state,extra) VALUES($1,$2,'@net:bob.1','agent',$3,'worker','hello','pending',$4)",
        &[&copy, &w.org, &w.ids["worker"], &json!({ "outside_job": job, "via_project": { "id": w.ids["pool"], "name": "pool", "mail": job, "ack": true, "outside": true } })],
    )
    .await
    .unwrap();
    assert_eq!(w.feed_right("worker").await, None, "a worker holding an outside job has no feed right");
    assert!(!may_subscribe(&w.e, w.org).await.unwrap().iter().any(|h| h == "worker" || h == "plain"));
}
