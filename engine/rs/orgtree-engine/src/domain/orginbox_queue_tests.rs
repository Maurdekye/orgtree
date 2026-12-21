//! Project holders of the org mailbox (USER 2026-11-03 m99ee62b87e70, mdf5da6c51202, m896fa990fc53,
//! m63e16cf45188; spec rev 2.1 T4-T19). Each test builds its own disposable `ot` schema in the isolated
//! `orginbox_queue_fixture` database (`ORGTREE_ORGINBOX_TEST_URL`, user and database both
//! `orginbox_queue_fixture`; `ORGTREE_ORGINBOX_TEST_ROOT` = an owned engine root), so run them one at a time:
//! `cargo test -p orgtree-engine -- --ignored --test-threads=1 domain::orginbox::queue_tests`.
use super::*;
use tokio_postgres::NoTls;

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn stall_alert_outside_delivery_resets_live_holder_but_not_halted() {
    let mut w = world(true).await;
    let target = w.agent("holder", None).await;
    w.grant("holder").await;
    w.e.stopping.store(true, std::sync::atomic::Ordering::SeqCst);
    // Same retained inert handle as holdings/db_tests.rs: no actor or CLI runs.
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let handle = Arc::new(crate::runtime::AgentHandle { id:target, org_id:w.org, tx,
        view:arc_swap::ArcSwap::from_pointee(Value::Null),
        helpers:arc_swap::ArcSwap::from_pointee(json!({"count":0,"items":[],"truncated":false})) });
    w.e.agents.map.pin().insert(target, handle.clone());
    assert!(Arc::ptr_eq(&crate::runtime::actor(&w.e, w.org, target), &handle));
    let other = json!({"net_fail_run":2,"balance_probe_run":3,"parked_run":4,"last_wall":{"kind":"synthetic"},
        "ctx_reset_run":5,"native_ctx_retry_run":6,"rate_limit_run":7});
    // Check the halted preservation before the live red assertion can fail.
    for halted in [true, false] {
        let mut seeded = other.clone(); seeded["hard_fail_run"] = json!(1);
        let halt = halted.then(|| json!({"at":"synthetic"}));
        w.c.execute("UPDATE ot.agents SET extra=$2,halt=$3 WHERE id=$1", &[&target,&seeded,&halt]).await.unwrap();
        let (_, published) = w.arrive(&uid("stall-net"), "@org:synthetic", "synthetic deliberate outside wake", json!([])).await;
        assert_eq!(published.copies.len(), 1);
        assert_eq!(published.copies[0].3, !halted);
        let actual: Value = w.c.query_one("SELECT extra FROM ot.agents WHERE id=$1", &[&target]).await.unwrap().get(0);
        assert_eq!(actual, if halted { seeded } else { other.clone() });
        super::wake_copies(&w.e, w.org, published.copies, "org_inbox");
        let mut wakes = 0;
        while let Ok(envelope) = rx.try_recv() {
            assert!(matches!(envelope.msg, crate::runtime::AgentMsg::Wake));
            wakes += 1;
        }
        // One message, one wake: a live holder's `runtime::wake` is not repeated by the running-handle
        // notification, which remains for a halted holder (integrate-multi-hub-deliveries, "wakes the agent once").
        assert_eq!(wakes, 1);
        assert!(Arc::ptr_eq(&crate::runtime::actor(&w.e, w.org, target), &handle));
    }
}

struct World {
    e: Arc<Engine>,
    c: tokio_postgres::Client,
    org: i64,
}

#[nolog]
async fn world(multi: bool) -> World {
    let url = std::env::var("ORGTREE_ORGINBOX_TEST_URL").expect("explicit synthetic fixture URL");
    let cfg: tokio_postgres::Config = url.parse().unwrap();
    assert_eq!(cfg.get_dbname(), Some("orginbox_queue_fixture"));
    assert_eq!(cfg.get_user(), Some("orginbox_queue_fixture"));
    let (mut c, connection) = cfg.connect(NoTls).await.unwrap();
    tokio::spawn(async move { let _ = connection.await; });
    c.batch_execute("DROP SCHEMA IF EXISTS ot CASCADE; DROP TABLE IF EXISTS public.ot_migrations").await.unwrap();
    crate::migrate::run(&mut c, &|_| {}).await.unwrap();
    let settings = json!({ "org_inbox_multi_holder": multi });
    let org: i64 = c.query_one("INSERT INTO ot.orgs(uuid,slug,name,settings) VALUES(gen_random_uuid(),'queue-fixture','fixture',$1) RETURNING id", &[&settings]).await.unwrap().get(0);
    let mut engine = Engine::for_tests(std::path::PathBuf::from(std::env::var("ORGTREE_ORGINBOX_TEST_ROOT").expect("owned engine root")));
    let mgr = deadpool_postgres::Manager::from_config(cfg, NoTls, deadpool_postgres::ManagerConfig { recycling_method: deadpool_postgres::RecyclingMethod::Fast });
    Arc::get_mut(&mut engine).unwrap().db = deadpool_postgres::Pool::builder(mgr).max_size(4).runtime(deadpool_postgres::Runtime::Tokio1).build().unwrap();
    World { e: engine, c, org }
}

impl World {
    #[nolog]
    async fn agent(&self, name: &str, parent: Option<i64>) -> i64 {
        self.c.query_one("INSERT INTO ot.agents(org_id,name,parent_id,tier,state,born) VALUES($1,$2,$3,'sol','live','2026-11-03') RETURNING id", &[&self.org, &name, &parent]).await.unwrap().get(0)
    }
    #[nolog]
    async fn project(&self, name: &str, ack: bool) -> i64 {
        let scope = json!({ "mail_queue": if ack { "ack" } else { "round_robin" } });
        self.c.query_one("INSERT INTO ot.agents(org_id,name,kind,tier,state,scope,born) VALUES($1,$2,'project','project','live',$3,'2026-11-03') RETURNING id", &[&self.org, &name, &scope]).await.unwrap().get(0)
    }
    #[nolog]
    async fn grant(&self, name: &str) {
        self.c.execute("INSERT INTO ot.audiences (org_id, grantee, grantor, reason) VALUES ($1,$2,'@extern','fixture')", &[&self.org, &name]).await.unwrap();
    }
    /// A received hub message, published through the router. Returns its org-mailbox uid.
    #[nolog]
    async fn arrive(&mut self, net_id: &str, peer: &str, body: &str, replies: Value) -> (String, jobs::Published) {
        let uid = uid("x");
        let first = replies.as_array().and_then(|a| a.first()).cloned();
        self.c.execute(
            "INSERT INTO ot.org_inbox (uid, org_id, dir, peer, body, net_id, hub, reply_to, replies) VALUES ($1,$2,'in',$3,$4,$5,'hub1',$6,$7)",
            &[&uid, &self.org, &peer, &body, &net_id, &first, &replies]).await.unwrap();
        let tx = self.c.transaction().await.unwrap();
        let (p, held) = publish_new(&self.e, &tx, self.org, &uid).await.unwrap();
        assert!(!held);
        tx.commit().await.unwrap();
        (uid, p)
    }
    #[nolog]
    async fn job_extra(&self, mail_uid: &str) -> Value {
        self.c.query_one("SELECT extra FROM ot.mail WHERE uid=$1", &[&mail_uid]).await.unwrap().get(0)
    }
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn t4_every_holder_gets_it_agents_as_copies_projects_as_one_job_each() {
    let mut w = world(true).await;
    w.agent("front", None).await;
    w.grant("front").await;
    let p1 = w.project("intake", true).await;
    let p2 = w.project("support", false).await;
    w.grant("intake").await;
    w.grant("support").await;
    let (uid, p) = w.arrive("n1", "@net:bob.1", "hello", json!([])).await;
    assert_eq!(p.copies.len(), 1, "one agent copy");
    assert_eq!(p.jobs.len(), 2, "one pending job per project holder");
    for (job, project) in p.jobs.iter().zip([p1, p2]) {
        assert_eq!(job.project, project);
        let r = w.c.query_one("SELECT sender, sender_agent_id, recipient_agent_id, state, net_id, net_hub, extra FROM ot.mail WHERE uid=$1", &[&job.mail]).await.unwrap();
        assert_eq!(r.get::<_, String>(0), "@net:bob.1", "the exact outside peer stays the sender");
        assert_eq!(r.get::<_, Option<i64>>(1), None);
        assert_eq!(r.get::<_, i64>(2), project);
        assert_eq!(r.get::<_, String>(3), "pending");
        assert_eq!(r.get::<_, Option<String>>(4).as_deref(), Some("n1"));
        assert_eq!(r.get::<_, Option<String>>(5).as_deref(), Some("hub1"));
        assert_eq!(r.get::<_, Value>(6)["org_inbox"], json!({ "uid": uid, "peer": "@net:bob.1" }));
    }
    let delivered: Value = w.c.query_one("SELECT delivered_to FROM ot.org_inbox WHERE uid=$1", &[&uid]).await.unwrap().get(0);
    assert_eq!(delivered, json!(["front", "intake", "support"]), "agents and projects in delivery order");
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn t6_an_unrunnable_agent_holder_with_a_project_holder_gets_a_waiting_copy_and_no_fallback() {
    let mut w = world(true).await;
    let front = w.agent("front", None).await;
    w.agent("other", None).await;
    w.grant("front").await;
    w.project("intake", true).await;
    w.grant("intake").await;
    w.c.execute("UPDATE ot.agents SET halt='{\"why\":\"fixture\"}'::jsonb WHERE id=$1", &[&front]).await.ok();
    let (_, p) = w.arrive("n2", "@net:bob.1", "hello", json!([])).await;
    assert_eq!(p.copies.iter().map(|c| c.1.as_str()).collect::<Vec<_>>(), vec!["front"], "the holder keeps its (waiting) copy");
    assert_eq!(p.jobs.len(), 1);
    let auto: i64 = w.c.query_one("SELECT count(*) FROM ot.audiences WHERE org_id=$1 AND grantee='other'", &[&w.org]).await.unwrap().get(0);
    assert_eq!(auto, 0, "nobody is auto-granted while a project holder exists");
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn single_holder_mode_newest_grant_wins_across_agents_and_projects() {
    let w = world(false).await;
    w.agent("front", None).await;
    w.project("intake", true).await;
    w.grant("front").await;
    w.grant("intake").await;
    assert_eq!(holder_rows(&w.c, w.org, false).await.unwrap(), vec![("intake".to_string(), "project".to_string())]);
    assert!(holder_agents(&w.c, w.org, false).await.unwrap().is_empty());
    assert_eq!(holder_agents(&w.c, w.org, true).await.unwrap(), vec!["front".to_string()]);
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn t8_a_worker_replies_until_it_acks_and_never_to_anyone_else() {
    let mut w = world(true).await;
    w.agent("front", None).await;
    w.grant("front").await;
    let proj = w.project("intake", true).await;
    w.grant("intake").await;
    let worker = w.agent("worker", Some(proj)).await;
    let (_, p) = w.arrive("n3", "@net:bob.1", "hello", json!([])).await;
    let job = p.jobs[0].mail.clone();
    // hand it out the way the queue does: the claim and the worker's copy
    let copy = uid("m");
    w.c.execute("INSERT INTO ot.mail(uid,org_id,sender,recipient_kind,recipient_agent_id,recipient_name,body,state,extra) VALUES($1,$2,'@net:bob.1','agent',$3,'worker','hello','pending',$4)",
        &[&copy, &w.org, &worker, &json!({ "outside_job": job, "via_project": { "id": proj, "name": "intake", "mail": job, "ack": true, "outside": true } })]).await.unwrap();
    w.c.execute("UPDATE ot.mail SET state='read', extra = extra || $2 WHERE uid=$1", &[&job, &json!({ "claimed": { "by_id": worker, "ack": true, "copy": copy } })]).await.unwrap();
    let mk = |to: &str, reply: Option<Value>| {
        let mut o = Outgoing::new(From::Agent { id: worker, name: "worker".into(), generation: 1 }, to, "reply");
        o.reply_to = reply;
        o
    };
    let out = mk("@net:bob.1", Some(json!({ "id": copy, "from": "@net:bob.1" })));
    assert!(matches!(jobs::reply_right(&w.e, w.org, worker, &out).await.unwrap(), jobs::Reply::Allowed(j) if j == job), "before the ack");
    assert!(matches!(jobs::reply_right(&w.e, w.org, worker, &out).await.unwrap(), jobs::Reply::Allowed(_)), "and again: several replies are allowed");
    let elsewhere = mk("@net:mallory.9", out.reply_to.clone());
    assert!(matches!(jobs::reply_right(&w.e, w.org, worker, &elsewhere).await.unwrap(), jobs::Reply::Refused), "only to the job's own sender");
    let bare = mk("@net:bob.1", None);
    assert!(matches!(jobs::reply_right(&w.e, w.org, worker, &bare).await.unwrap(), jobs::Reply::NotApplicable), "no reply_to names no job");
    // the ACK ends the right
    w.c.execute("UPDATE ot.mail SET extra = jsonb_set(extra,'{claimed,acked_at}', to_jsonb(now())) WHERE uid=$1", &[&job]).await.unwrap();
    assert!(matches!(jobs::reply_right(&w.e, w.org, worker, &out).await.unwrap(), jobs::Reply::Refused), "after the ack");
    // round-robin handed (ack false): no limit even though acked_at is set
    w.c.execute("UPDATE ot.mail SET extra = jsonb_set(extra,'{claimed,ack}', 'false'::jsonb) WHERE uid=$1", &[&job]).await.unwrap();
    assert!(matches!(jobs::reply_right(&w.e, w.org, worker, &out).await.unwrap(), jobs::Reply::Allowed(_)), "without ACK mode the right has no end");
    // taken back: the job is pending again and unclaimed
    w.c.execute("UPDATE ot.mail SET state='pending', extra = extra - 'claimed' WHERE uid=$1", &[&job]).await.unwrap();
    assert!(matches!(jobs::reply_right(&w.e, w.org, worker, &out).await.unwrap(), jobs::Reply::Refused), "a taken-back job revokes it");
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn t14_a_hub_reply_to_an_agents_message_goes_to_that_agent_only() {
    let mut w = world(true).await;
    w.agent("front", None).await;
    w.grant("front").await;
    w.project("intake", true).await;
    w.grant("intake").await;
    let worker = w.agent("worker", None).await;
    let sent = uid("x");
    w.c.execute("INSERT INTO ot.org_inbox(uid,org_id,dir,peer,body,by_name,state,net_id,sender_agent_id,sender_generation,via_job) VALUES($1,$2,'out','@net:bob.1','q?','worker','delivered','out1',$3,1,'job-7')",
        &[&sent, &w.org, &worker]).await.unwrap();
    let quote = json!({ "kind": "mail", "box": "org", "id": sent, "peer": "@net:bob.1", "net_id": "out1", "gist": "q?" });
    let (_, p) = w.arrive("n4", "@net:bob.1", "answer", json!([quote])).await;
    assert_eq!(p.copies.iter().map(|c| c.1.as_str()).collect::<Vec<_>>(), vec!["worker"]);
    assert!(p.jobs.is_empty(), "no project and no other holder gets it");
    assert_eq!(w.job_extra(&p.copies[0].2).await["outside_job"], "job-7", "the thread keeps the worker's job right");
    // a retired sender falls through to every holder
    w.c.execute("UPDATE ot.agents SET state='deleted' WHERE id=$1", &[&worker]).await.unwrap();
    let (_, p) = w.arrive("n5", "@net:bob.1", "answer 2", json!([quote])).await;
    assert_eq!(p.copies.len(), 1);
    assert_eq!(p.copies[0].1, "front");
    assert_eq!(p.jobs.len(), 1);
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn t15_to_t17_a_follow_up_is_bundled_sent_to_the_holder_or_made_a_new_job() {
    let mut w = world(true).await;
    let proj = w.project("intake", true).await;
    w.grant("intake").await;
    let worker = w.agent("worker", Some(proj)).await;
    let (first, p) = w.arrive("n6", "@net:bob.1", "original", json!([])).await;
    let job = p.jobs[0].mail.clone();
    let quote = json!({ "kind": "mail", "box": "org", "id": first, "peer": "@net:bob.1", "net_id": "n6", "gist": "original" });
    // T15: the job is pending: the follow-up is bundled with it
    let (_, p2) = w.arrive("n7", "@net:bob.1", "follow-up 1", json!([quote])).await;
    assert!(p2.jobs.is_empty(), "no new queue place");
    let b: (String, Value) = { let r = w.c.query_one("SELECT state, extra FROM ot.mail WHERE recipient_agent_id=$1 AND body='follow-up 1'", &[&proj]).await.unwrap(); (r.get(0), r.get(1)) };
    assert_eq!(b.0, "read");
    assert_eq!(b.1["bundled_with"], json!(job));
    // T16: claimed, not acked, ACK mode: straight to the holder
    let copy = uid("m");
    w.c.execute("INSERT INTO ot.mail(uid,org_id,sender,recipient_kind,recipient_agent_id,recipient_name,body,state,extra) VALUES($1,$2,'@net:bob.1','agent',$3,'worker','original','pending','{}')", &[&copy, &w.org, &worker]).await.unwrap();
    w.c.execute("UPDATE ot.mail SET state='read', extra = extra || $2 WHERE uid=$1", &[&job, &json!({ "claimed": { "by_id": worker, "ack": true, "copy": copy } })]).await.unwrap();
    let (_, p3) = w.arrive("n8", "@net:bob.1", "follow-up 2", json!([quote])).await;
    assert!(p3.jobs.is_empty());
    assert_eq!(p3.copies.len(), 1);
    assert_eq!(p3.copies[0].1, "worker");
    assert_eq!(w.job_extra(&p3.copies[0].2).await["outside_job"], json!(job));
    // T17 + H (USER 2026-11-25 mff1aa564451b): acked, the worker finished it: to that worker while it is live under the
    // project; otherwise a new job in the project's queue
    w.c.execute("UPDATE ot.mail SET extra = jsonb_set(extra,'{claimed,acked_at}', to_jsonb(now())) WHERE uid=$1", &[&job]).await.unwrap();
    let (_, p4) = w.arrive("n9", "@net:bob.1", "follow-up 3", json!([quote])).await;
    assert!(p4.jobs.is_empty(), "H: no new job while the worker is live under the project");
    assert_eq!(p4.copies.iter().map(|c| c.1.as_str()).collect::<Vec<_>>(), vec!["worker"]);
    assert_eq!(w.job_extra(&p4.copies[0].2).await["outside_job"], json!(job), "the worker keeps the job's reply right");
    w.c.execute("UPDATE ot.agents SET parent_id=NULL WHERE id=$1", &[&worker]).await.unwrap();
    let (_, p5) = w.arrive("n10", "@net:bob.1", "follow-up 4", json!([quote])).await;
    assert_eq!(p5.jobs.len(), 1, "moved out of the project: a new job, threaded to the original");
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn t19_busy_counts_a_project_holder_with_a_runnable_listener() {
    let w = world(true).await;
    let proj = w.project("intake", true).await;
    w.grant("intake").await;
    let worker = w.agent("worker", Some(proj)).await;
    assert!(busy(&w.c, w.org, true).await.unwrap(), "a project nobody listens to is busy");
    w.c.execute("INSERT INTO ot.watchdogs(org_id,uid,owner_agent_id,kind,state,memo,name,target,interval_s) VALUES($1,'d1',$2,'fair_queue','armed',$3,'d1','intake',15)",
        &[&w.org, &worker, &json!({ "target_id": proj.to_string() })]).await.unwrap();
    assert!(!busy(&w.c, w.org, true).await.unwrap(), "a runnable listener makes it online");
    w.c.execute("UPDATE ot.agents SET halt='{\"why\":\"fixture\"}'::jsonb WHERE id=$1", &[&worker]).await.ok();
    assert!(busy(&w.c, w.org, true).await.unwrap(), "a halted listener does not");
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn t22_an_org_reply_carries_the_message_id_and_threads_back_to_the_sending_agent() {
    let w = world(true).await;
    let a_boss = w.agent("boss", None).await;
    let b: i64 = w.c.query_one("INSERT INTO ot.orgs(uuid,slug,name,settings) VALUES(gen_random_uuid(),'queue-b','b',$1) RETURNING id", &[&json!({ "org_inbox_multi_holder": true })]).await.unwrap().get(0);
    let b_front: i64 = w.c.query_one("INSERT INTO ot.agents(org_id,name,tier,state,born) VALUES($1,'front','sol','live','2026-11-03') RETURNING id", &[&b]).await.unwrap().get(0);
    w.c.execute("INSERT INTO ot.audiences (org_id, grantee, grantor, reason) VALUES ($1,'front','@extern','fixture')", &[&b]).await.unwrap();
    for (id, slug) in [(w.org, "queue-fixture"), (b, "queue-b")] {
        w.e.orgs.insert(crate::orgs::provisional(id, slug.into(), slug.into(), slug.into()));
    }
    // A's boss writes to B
    let sent = send_extern(&w.e, w.org, &Outgoing::new(From::Agent { id: a_boss, name: "boss".into(), generation: 1 }, "@org:queue-b", "question?")).await.unwrap();
    let out = w.c.query_one("SELECT net_id, sender_agent_id FROM ot.org_inbox WHERE org_id=$1 AND uid=$2", &[&w.org, &sent.uid]).await.unwrap();
    let id: String = out.get::<_, Option<String>>(0).expect("the sent row carries a message id");
    assert_eq!(id.len(), 32, "the hub's id format");
    assert_eq!(out.get::<_, Option<i64>>(1), Some(a_boss), "the sending agent is recorded");
    let inc = w.c.query_one("SELECT uid, net_id, hub FROM ot.org_inbox WHERE org_id=$1 AND dir='in'", &[&b]).await.unwrap();
    assert_eq!(inc.get::<_, Option<String>>(1).as_deref(), Some(id.as_str()), "the receiver's row has the same id");
    assert_eq!(inc.get::<_, Option<String>>(2), None, "hub stays NULL: it did not come over a mail hub");
    // B's front answers, quoting the message by its id
    let mut back = Outgoing::new(From::Agent { id: b_front, name: "front".into(), generation: 1 }, "@org:queue-fixture", "answer");
    back.reply_to = Some(json!({ "kind": "mail", "box": "org", "id": inc.get::<_, String>(0), "net_id": id, "peer": "@org:queue-fixture", "gist": "question?" }));
    send_extern(&w.e, b, &back).await.unwrap();
    // A's row of the answer points at A's own sent row, and the answer goes to the boss only
    let got = w.c.query_one("SELECT reply_to, delivered_to FROM ot.org_inbox WHERE org_id=$1 AND dir='in'", &[&w.org]).await.unwrap();
    assert_eq!(got.get::<_, Value>(0)["id"], json!(sent.uid), "re-pointed at the receiver's own row");
    assert_eq!(got.get::<_, Value>(1), json!(["boss"]));
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn t1_t2_t3_a_project_holds_the_audience_like_an_agent_and_its_members_inherit_nothing() {
    use crate::domain::audiences::grant;
    use crate::domain::ops::Actor;
    for multi in [false, true] {
        let w = world(multi).await;
        let org = crate::orgs::provisional(w.org, "queue-fixture".into(), "queue-fixture".into(), "fixture".into());
        w.e.orgs.insert(org.clone());
        w.agent("front", None).await;
        let proj = w.project("intake", false).await; // any queue mode
        let worker = w.agent("worker", Some(proj)).await;
        grant(&w.e, &org, &Actor::User, "front", Some("extern"), "t").await.unwrap();
        grant(&w.e, &org, &Actor::User, "intake", Some("extern"), "t").await.unwrap();
        let holders = holder_rows(&w.c, w.org, multi).await.unwrap();
        if multi {
            assert_eq!(holders.len(), 2, "multi on: an agent and a project hold it together");
        } else {
            assert_eq!(holders, vec![("intake".to_string(), "project".to_string())], "multi off: the project replaced the agent");
            grant(&w.e, &org, &Actor::User, "front", Some("extern"), "t").await.unwrap();
            assert_eq!(holder_rows(&w.c, w.org, false).await.unwrap(), vec![("front".to_string(), "agent".to_string())], "and the reverse");
            grant(&w.e, &org, &Actor::User, "intake", Some("extern"), "t").await.unwrap();
        }
        // T3: the project's members inherit nothing and cannot manage its grants
        assert!(!may_send_extern(&w.e, w.org, worker, "worker").await.unwrap());
        let by_member = grant(&w.e, &org, &Actor::Agent { id: worker, name: "worker".into() }, "intake", Some("extern"), "t").await;
        assert!(by_member.is_err(), "a member does not manage the project's grants");
        let out = Outgoing::new(From::Agent { id: worker, name: "worker".into(), generation: 1 }, "@net:bob.1", "hi");
        assert!(send_extern(&w.e, w.org, &out).await.is_err(), "no job, no outside right");
        // control: a member of a top-level project that holds nothing keeps today's rights
        let plain = w.project("plain", true).await;
        let free = w.agent("free", Some(plain)).await;
        assert!(may_send_extern(&w.e, w.org, free, "free").await.unwrap(), "no grant on its project: unchanged");
        // and a revoked grant makes the first project's members top-level again for outside mail
        w.c.execute("UPDATE ot.audiences SET revoked_at=now() WHERE org_id=$1 AND grantee='intake' AND grantor='@extern'", &[&w.org]).await.unwrap();
        assert!(may_send_extern(&w.e, w.org, worker, "worker").await.unwrap(), "revoked: top-level again");
    }
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn t21_purge_takes_bundled_follow_ups_and_the_follow_up_lookup_uses_its_index() {
    let mut w = world(true).await;
    let proj = w.project("intake", true).await;
    w.grant("intake").await;
    let (first, p) = w.arrive("n20", "@net:bob.1", "original", json!([])).await;
    let quote = json!({ "kind": "mail", "box": "org", "id": first, "peer": "@net:bob.1", "net_id": "n20", "gist": "original" });
    w.arrive("n21", "@net:bob.1", "bundled", json!([quote])).await;
    let _ = p;
    let tx = w.c.transaction().await.unwrap();
    assert_eq!(crate::domain::projects::purge_waiting(&tx, proj, "tester").await.unwrap(), 1);
    tx.commit().await.unwrap();
    let left: i64 = w.c.query_one("SELECT count(*) FROM ot.mail WHERE recipient_agent_id=$1 AND state<>'retracted'", &[&proj]).await.unwrap().get(0);
    assert_eq!(left, 0, "the bundled follow-up went with its job");
    // the D14 lookup is index-driven on a seeded project mailbox
    w.c.execute("INSERT INTO ot.mail(uid,org_id,sender,recipient_kind,recipient_agent_id,recipient_name,body,state,extra)
                 SELECT 'seed'||g, $1, '@net:x.1', 'agent', $2, 'intake', 'b', 'read', '{}'::jsonb FROM generate_series(1,10000) g", &[&w.org, &proj]).await.unwrap();
    w.c.batch_execute("ANALYZE ot.mail").await.unwrap();
    let plan: Vec<String> = w.c.query(
        "EXPLAIN SELECT uid FROM ot.mail WHERE recipient_agent_id=7 AND extra ? 'org_inbox' AND extra->'org_inbox'->>'uid'='u' AND NOT (extra ? 'bundled_with')", &[])
        .await.unwrap().iter().map(|r| r.get(0)).collect();
    let plan = plan.join("
");
    assert!(!plan.contains("Seq Scan on mail"), "no sequential scan of the project mailbox: {plan}");
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn t23_retrying_a_dead_letter_bundles_its_follow_ups_again() {
    let mut w = world(true).await;
    let proj = w.project("intake", true).await;
    w.grant("intake").await;
    let (first, p) = w.arrive("n30", "@net:bob.1", "original", json!([])).await;
    let job = p.jobs[0].mail.clone();
    let quote = json!({ "kind": "mail", "box": "org", "id": first, "peer": "@net:bob.1", "net_id": "n30", "gist": "original" });
    w.arrive("n31", "@net:bob.1", "more", json!([quote])).await;
    // handed out once (bundled_handed set), then dead-lettered
    w.c.execute("UPDATE ot.mail SET extra = extra || '{\"bundled_handed\":\"c1\"}'::jsonb WHERE recipient_agent_id=$1 AND extra ? 'bundled_with'", &[&proj]).await.unwrap();
    w.c.execute("UPDATE ot.mail SET state='read', extra = extra || '{\"dead_letter\":{\"by\":\"w\",\"why\":\"x\",\"attempts\":3}}'::jsonb WHERE uid=$1", &[&job]).await.unwrap();
    let tx = w.c.transaction().await.unwrap();
    crate::domain::dead_letters::retry(&tx, proj, "intake", &job, "tester").await.unwrap();
    tx.commit().await.unwrap();
    let again: bool = w.c.query_one("SELECT NOT (extra ? 'bundled_handed') FROM ot.mail WHERE recipient_agent_id=$1 AND extra ? 'bundled_with'", &[&proj]).await.unwrap().get(0);
    assert!(again, "the follow-up is ready to be handed out with the retried job");
}

// ---------------------------------------------------------------- review fixes of cac08dd (spec rev 2.3)

/// A project, its worker, and a job handed to the worker the way the queue does it.
#[nolog]
async fn handed(w: &mut World, ack: bool) -> (i64, i64, String, String, String) {
    let proj = w.project("intake", ack).await;
    w.grant("intake").await;
    let worker = w.agent("worker", Some(proj)).await;
    let (first, p) = w.arrive("nh", "@net:bob.1", "original", json!([])).await;
    let job = p.jobs[0].mail.clone();
    let copy = uid("m");
    w.c.execute("INSERT INTO ot.mail(uid,org_id,sender,recipient_kind,recipient_agent_id,recipient_name,body,state,extra) VALUES($1,$2,'@net:bob.1','agent',$3,'worker','original','pending',$4)",
        &[&copy, &w.org, &worker, &json!({ "outside_job": job, "via_project": { "id": proj, "name": "intake", "mail": job, "ack": ack, "outside": true } })]).await.unwrap();
    w.c.execute("UPDATE ot.mail SET state='read', extra = extra || $2 WHERE uid=$1", &[&job, &json!({ "claimed": { "by_id": worker, "ack": ack, "copy": copy } })]).await.unwrap();
    (proj, worker, first, job, copy)
}

#[nolog]
fn quote_of(uid: &str, net_id: &str) -> Value {
    json!({ "kind": "mail", "box": "org", "id": uid, "peer": "@net:bob.1", "net_id": net_id, "gist": "x" })
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn t26_a_reclaimed_job_hands_its_bundled_follow_ups_out_again() {
    let mut w = world(true).await;
    let (proj, worker, first, job, copy) = handed(&mut w, true).await;
    w.arrive("nh1", "@net:bob.1", "bundled", json!([quote_of(&first, "nh")])).await;
    // a bundled follow-up was handed out with the job, then the worker let it go
    w.c.execute("UPDATE ot.mail SET extra = extra || '{\"bundled_handed\":\"c1\"}'::jsonb WHERE recipient_agent_id=$1 AND extra ? 'bundled_with'", &[&proj]).await.unwrap();
    let row: i64 = w.c.query_one("SELECT id FROM ot.mail WHERE uid=$1", &[&job]).await.unwrap().get(0);
    let tx = w.c.transaction().await.unwrap();
    crate::domain::projects::reclaim_in(&tx, w.org, proj, row, worker, "tester", "let it go", "released", "taken_back", false, Some(&copy)).await.unwrap().expect("reclaimed");
    tx.commit().await.unwrap();
    let handed_again: bool = w.c.query_one("SELECT NOT (extra ? 'bundled_handed') FROM ot.mail WHERE recipient_agent_id=$1 AND extra ? 'bundled_with'", &[&proj]).await.unwrap().get(0);
    assert!(handed_again, "the next worker gets the job AND its follow-ups");
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn t27_follow_up_copies_never_ask_for_an_ack() {
    let mut w = world(true).await;
    let (_, _, first, _, _) = handed(&mut w, true).await;
    let (_, p) = w.arrive("nh2", "@net:bob.1", "direct follow-up", json!([quote_of(&first, "nh")])).await;
    assert_eq!(p.copies.len(), 1, "sent straight to the holder");
    let via = w.job_extra(&p.copies[0].2).await["via_project"].clone();
    assert_eq!(via["ack"], json!(false), "the worker acks the JOB, which closes its follow-ups: {via}");
    // source guard: the bundled copies made at hand-out say the same, and the lookup is bounded to the project
    let src = include_str!("projects.rs");
    assert!(src.contains("\"dog\": w.uid, \"ack\": false,"), "bundled copies never ask for an ack");
    assert!(src.contains("AND recipient_agent_id = $2"), "the hand-out lookup names the project mailbox");
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn t28_a_follow_up_is_recorded_like_the_job_and_a_reply_to_it_follows_the_jobs_state() {
    let mut w = world(true).await;
    let proj = w.project("intake", true).await;
    w.grant("intake").await;
    let worker = w.agent("worker", Some(proj)).await;
    let (first, p) = w.arrive("nj", "@net:bob.1", "original", json!([])).await;
    let job = p.jobs[0].mail.clone();
    // F1 while the job is pending: bundled; the project (not a worker) is where it was delivered
    let (f1, _) = w.arrive("nj1", "@net:bob.1", "bundled one", json!([quote_of(&first, "nj")])).await;
    let d1: Value = w.c.query_one("SELECT delivered_to FROM ot.org_inbox WHERE uid=$1", &[&f1]).await.unwrap().get(0);
    assert_eq!(d1, json!(["intake"]), "a bundled follow-up records its project");
    // a reply quoting F1 while the job is still pending is bundled again: no copy, no new job
    let (_, r1) = w.arrive("nj2", "@net:bob.1", "about bundled", json!([quote_of(&f1, "nj1")])).await;
    assert!(r1.jobs.is_empty() && r1.copies.is_empty(), "it follows the pending job");
    // the job is handed to the worker (unacked, ACK mode)
    let copy = uid("m");
    w.c.execute("INSERT INTO ot.mail(uid,org_id,sender,recipient_kind,recipient_agent_id,recipient_name,body,state,extra) VALUES($1,$2,'@net:bob.1','agent',$3,'worker','original','pending','{}')", &[&copy, &w.org, &worker]).await.unwrap();
    w.c.execute("UPDATE ot.mail SET state='read', extra = extra || $2 WHERE uid=$1", &[&job, &json!({ "claimed": { "by_id": worker, "ack": true, "copy": copy } })]).await.unwrap();
    let (f2, p2) = w.arrive("nj3", "@net:bob.1", "direct", json!([quote_of(&first, "nj")])).await;
    assert_eq!(p2.copies.len(), 1);
    let d2: Value = w.c.query_one("SELECT delivered_to FROM ot.org_inbox WHERE uid=$1", &[&f2]).await.unwrap().get(0);
    assert_eq!(d2, json!(["intake"]), "a direct follow-up records the project, not the worker it was handed to");
    // a reply quoting the direct follow-up still reaches the holder while the job is open ...
    let (_, r2) = w.arrive("nj4", "@net:bob.1", "about direct", json!([quote_of(&f2, "nj3")])).await;
    assert_eq!(r2.copies.iter().map(|c| c.1.as_str()).collect::<Vec<_>>(), vec!["worker"]);
    // ... and after the ACK, H (USER 2026-11-25 mff1aa564451b): to the worker while it is live under the project
    w.c.execute("UPDATE ot.mail SET extra = jsonb_set(extra,'{claimed,acked_at}', to_jsonb(now())) WHERE uid=$1", &[&job]).await.unwrap();
    let (_, r3) = w.arrive("nj5", "@net:bob.1", "after the ack", json!([quote_of(&f2, "nj3")])).await;
    assert_eq!(r3.copies.iter().map(|c| c.1.as_str()).collect::<Vec<_>>(), vec!["worker"], "H: the worker that finished it");
    assert!(r3.jobs.is_empty(), "no new job while it is live under the project");
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn t25_a_worker_moved_out_of_the_project_loses_the_reply_right_and_regains_it_moving_back() {
    for ack in [true, false] {
        let mut w = world(true).await;
        let (proj, worker, _, job, copy) = handed(&mut w, ack).await;
        let mut out = Outgoing::new(From::Agent { id: worker, name: "worker".into(), generation: 1 }, "@net:bob.1", "reply");
        out.reply_to = Some(json!({ "id": copy, "from": "@net:bob.1" }));
        assert!(matches!(jobs::reply_right(&w.e, w.org, worker, &out).await.unwrap(), jobs::Reply::Allowed(j) if j == job), "a member, ack={ack}");
        w.c.execute("UPDATE ot.agents SET parent_id=NULL WHERE id=$1", &[&worker]).await.unwrap();
        assert!(matches!(jobs::reply_right(&w.e, w.org, worker, &out).await.unwrap(), jobs::Reply::Refused), "moved out, ack={ack}");
        w.c.execute("UPDATE ot.agents SET parent_id=$2 WHERE id=$1", &[&worker, &proj]).await.unwrap();
        assert!(matches!(jobs::reply_right(&w.e, w.org, worker, &out).await.unwrap(), jobs::Reply::Allowed(_)), "moved back, ack={ack}: the still-valid claim works again");
    }
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn t29_the_send_rechecks_the_right_on_its_own_transaction() {
    let mut w = world(true).await;
    let (_, worker, _, job, copy) = handed(&mut w, true).await;
    let mut out = Outgoing::new(From::Agent { id: worker, name: "worker".into(), generation: 1 }, "@net:bob.1", "reply");
    out.reply_to = Some(json!({ "id": copy, "from": "@net:bob.1" }));
    let tx = w.c.transaction().await.unwrap();
    jobs::recheck(&tx, w.org, worker, &out, &job, "net:bob.1").await.expect("allowed while the claim is open");
    tx.rollback().await.unwrap();
    w.c.execute("UPDATE ot.mail SET extra = jsonb_set(extra,'{claimed,acked_at}', to_jsonb(now())) WHERE uid=$1", &[&job]).await.unwrap();
    let tx = w.c.transaction().await.unwrap();
    assert!(jobs::recheck(&tx, w.org, worker, &out, &job, "net:bob.1").await.is_err(), "an ack between the early check and the send is caught");
    tx.rollback().await.unwrap();
    // source guards: the job is read FOR SHARE, and the @net: row gets via_job in its own INSERT
    assert!(include_str!("orginbox_jobs.rs").contains("FOR SHARE OF j"));
    let net = include_str!("../net.rs");
    assert!(net.contains("recheck_job_reply(&*tx, org_id, j)") && net.contains("sender_generation, replies, via_job, via_weak, hub_thread, via_thread_weak, thread_refs, answers)"), "queue_row checks and writes via_job in one transaction");
    assert!(!include_str!("orginbox.rs").contains("UPDATE ot.org_inbox SET via_job=$2"), "no after-the-fact UPDATE of via_job");
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn t3_i_ii_a_paused_grant_still_restricts_members_and_a_retired_project_restricts_nobody() {
    let w = world(true).await;
    let proj = w.project("intake", false).await;
    w.grant("intake").await;
    let worker = w.agent("worker", Some(proj)).await;
    // (i) paused: delivery stops, the restriction and the auto-grant block stay; the member's send changes nothing
    w.c.execute("UPDATE ot.audiences SET paused=true WHERE org_id=$1 AND grantee='intake' AND grantor='@extern'", &[&w.org]).await.unwrap();
    assert!(!may_send_extern(&w.e, w.org, worker, "worker").await.unwrap(), "a paused grant still restricts its members");
    let out = Outgoing::new(From::Agent { id: worker, name: "worker".into(), generation: 1 }, "@net:bob.1", "hi");
    assert!(send_extern(&w.e, w.org, &out).await.is_err(), "refused");
    let auto: i64 = w.c.query_one("SELECT count(*) FROM ot.audiences WHERE org_id=$1 AND grantee='worker'", &[&w.org]).await.unwrap().get(0);
    assert_eq!(auto, 0, "nothing was auto-granted");
    let kept: (bool, bool) = { let r = w.c.query_one("SELECT paused, revoked_at IS NULL FROM ot.audiences WHERE org_id=$1 AND grantee='intake' AND grantor='@extern'", &[&w.org]).await.unwrap(); (r.get(0), r.get(1)) };
    assert_eq!(kept, (true, true), "the project's grant is unchanged: still paused, not revoked");
    // (ii) retired project: its members send as top-level, and the grant row is left as it is
    w.c.execute("UPDATE ot.agents SET state='deleted' WHERE id=$1", &[&proj]).await.unwrap();
    assert!(may_send_extern(&w.e, w.org, worker, "worker").await.unwrap(), "a retired project restricts nobody");
    let row_kept: bool = w.c.query_one("SELECT revoked_at IS NULL FROM ot.audiences WHERE org_id=$1 AND grantee='intake' AND grantor='@extern'", &[&w.org]).await.unwrap().get(0);
    assert!(row_kept, "the grant row is not revoked on retire");
    w.c.execute("UPDATE ot.agents SET state='live' WHERE id=$1", &[&proj]).await.unwrap();
    assert!(!may_send_extern(&w.e, w.org, worker, "worker").await.unwrap(), "a rehire restores the restriction");
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn t30_the_hand_out_and_carry_lookups_use_their_partial_indexes() {
    let w = world(true).await;
    let proj = w.project("intake", true).await;
    // WORST CASE: one outside peer's long history in one project mailbox (same recipient, same sender, a hub id each)
    w.c.execute("INSERT INTO ot.mail(uid,org_id,sender,recipient_kind,recipient_agent_id,recipient_name,body,state,net_id,extra)
                 SELECT 'seed'||g, $1, '@net:x.1', 'agent', $2, 'intake', 'b', 'read', 'n'||g, '{}'::jsonb FROM generate_series(1,10000) g", &[&w.org, &proj]).await.unwrap();
    w.c.batch_execute("ANALYZE ot.mail").await.unwrap();
    let explain = |sql: String| { let c = &w.c; async move {
        c.query(&format!("EXPLAIN {sql}"), &[]).await.unwrap().iter().map(|r| r.get::<_, String>(0)).collect::<Vec<_>>().join("\n") } };
    let handout = explain(format!("SELECT id FROM ot.mail WHERE extra ? 'bundled_with' AND extra->>'bundled_with' = 'u' AND recipient_agent_id = {proj} AND NOT (extra ? 'bundled_handed')")).await;
    assert!(handout.contains("mail_bundled_with") && !handout.contains("Seq Scan on mail"), "the bundled hand-out uses mail_bundled_with: {handout}");
    let carry = explain(format!("SELECT extra->>'outside_job' FROM ot.mail WHERE org_id={} AND recipient_agent_id={proj} AND net_id='n5' AND sender='@net:x.1' AND sender_agent_id IS NULL AND net_id IS NOT NULL ORDER BY id DESC LIMIT 1", w.org)).await;
    assert!(carry.contains("mail_outside_net") && !carry.contains("Seq Scan on mail"), "the carry lookup uses mail_outside_net, however long one peer's history is: {carry}");
    assert!(include_str!("orginbox_jobs.rs").contains("AND sender_agent_id IS NULL AND net_id IS NOT NULL ORDER BY id DESC LIMIT 1"), "the query matches the index predicate exactly");
}

// ---------------------------------------------------------------- a nested descendant of the holder project (locks in 40f1bc6)

/// P (ACK) holds the org mailbox; Q is a project under P; A and B are agents inside Q. A has armed a fair_queue on P and
/// holds the claim on the job; B did not.
#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn t31_a_nested_descendant_that_claimed_the_job_replies_and_gets_the_threads_back_but_its_neighbour_cannot() {
    let mut w = world(true).await;
    w.e.orgs.insert(crate::orgs::provisional(w.org, "queue-fixture".into(), "queue-fixture".into(), "fixture".into()));
    let p_id = w.project("P", true).await;
    w.grant("P").await;
    let q_id = w.project("Q", true).await;
    w.c.execute("UPDATE ot.agents SET parent_id=$2 WHERE id=$1", &[&q_id, &p_id]).await.unwrap();
    let a = w.agent("A", Some(q_id)).await;
    let b = w.agent("B", Some(q_id)).await;
    // A arms a fair_queue on P
    w.c.execute("INSERT INTO ot.watchdogs(org_id,uid,owner_agent_id,kind,state,memo,name,target,interval_s) VALUES($1,'dq',$2,'fair_queue','armed',$3,'dq','P',15)",
        &[&w.org, &a, &json!({ "target_id": p_id.to_string() })]).await.unwrap();
    // outside mail from a synthetic peer: one job in P, handed to A the way the queue does
    let (first, p) = w.arrive("nn", "@net:bob.1", "original", json!([])).await;
    assert_eq!(p.jobs.len(), 1);
    let job = p.jobs[0].mail.clone();
    let copy = uid("m");
    w.c.execute("INSERT INTO ot.mail(uid,org_id,sender,recipient_kind,recipient_agent_id,recipient_name,body,state,extra) VALUES($1,$2,'@net:bob.1','agent',$3,'A','original','pending',$4)",
        &[&copy, &w.org, &a, &json!({ "outside_job": job, "via_project": { "id": p_id, "name": "P", "mail": job, "ack": true, "outside": true } })]).await.unwrap();
    w.c.execute("UPDATE ot.mail SET state='read', extra = extra || $2 WHERE uid=$1", &[&job, &json!({ "claimed": { "by_id": a, "ack": true, "copy": copy } })]).await.unwrap();
    let mk = |id: i64, name: &str| {
        let mut o = Outgoing::new(From::Agent { id, name: name.into(), generation: 1 }, "@net:bob.1", "my reply");
        o.reply_to = Some(json!({ "id": copy, "from": "@net:bob.1" }));
        o
    };
    // 3. A has the reply right and the out row records A as its sender
    assert!(matches!(jobs::reply_right(&w.e, w.org, a, &mk(a, "A")).await.unwrap(), jobs::Reply::Allowed(j) if j == job), "A, nested two levels below P, may reply");
    // the fixture has no mail hub: the send passes the reply-right check and stops at the queueing step
    let hub = send_extern(&w.e, w.org, &mk(a, "A")).await.expect_err("no hub in the fixture");
    assert!(format!("{hub:#}").contains("mail hub is not running"), "A's reply got past the right check: {hub:#}");
    w.c.execute("INSERT INTO ot.org_inbox(uid,org_id,dir,peer,body,by_name,state,net_id,sender_agent_id,sender_generation,via_job) VALUES('xo1',$1,'out','@net:bob.1','my reply','A','delivered','out1',$2,1,$3)",
        &[&w.org, &a, &job]).await.unwrap();
    let out = w.c.query_one("SELECT uid, net_id, sender_agent_id, via_job FROM ot.org_inbox WHERE org_id=$1 AND dir='out' AND body='my reply'", &[&w.org]).await.unwrap();
    assert_eq!(out.get::<_, Option<i64>>(2), Some(a), "the out row's sender_agent_id is A");
    assert_eq!(out.get::<_, Option<String>>(3).as_deref(), Some(job.as_str()), "and it remembers the job");
    // 4. a hub reply that quotes that out row is delivered to A (D13)
    let out_uid: String = out.get(0);
    let out_net: Option<String> = out.get(1);
    let quote = json!({ "kind": "mail", "box": "org", "id": out_uid, "peer": "@net:bob.1", "net_id": out_net, "gist": "my reply" });
    let (_, back) = w.arrive("nn1", "@net:bob.1", "thanks", json!([quote])).await;
    assert_eq!(back.copies.iter().map(|c| c.1.as_str()).collect::<Vec<_>>(), vec!["A"], "the hub reply goes to A");
    assert!(back.jobs.is_empty(), "and makes no new job");
    // 5. a follow-up to the original while A holds the un-ACKed claim goes to A ...
    let (_, f1) = w.arrive("nn2", "@net:bob.1", "follow-up 1", json!([quote_of(&first, "nn")])).await;
    assert!(f1.jobs.is_empty());
    assert_eq!(f1.copies.iter().map(|c| c.1.as_str()).collect::<Vec<_>>(), vec!["A"], "D14: straight to the claimant");
    // ... and after A ACKs, H (USER 2026-11-25 mff1aa564451b): still to A while it is live under P
    w.c.execute("UPDATE ot.mail SET extra = jsonb_set(extra,'{claimed,acked_at}', to_jsonb(now())) WHERE uid=$1", &[&job]).await.unwrap();
    let (_, f2) = w.arrive("nn3", "@net:bob.1", "follow-up 2", json!([quote_of(&first, "nn")])).await;
    assert_eq!(f2.copies.iter().map(|c| c.1.as_str()).collect::<Vec<_>>(), vec!["A"], "H: A finished it and is under P");
    assert!(f2.jobs.is_empty(), "no new job in P");
    // 6. control: B, in Q but not the claimant, has no reply right
    assert!(!matches!(jobs::reply_right(&w.e, w.org, b, &mk(b, "B")).await.unwrap(), jobs::Reply::Allowed(_)), "B is not the claimant");
    let refused = send_extern(&w.e, w.org, &mk(b, "B")).await.expect_err("B's outside reply is refused");
    assert!(format!("{refused:#}").contains("org-mailbox audience"), "refused by the right check, not by the hub: {refused:#}");
}

// ---------------------------------------------------------------- job-scoped replies for ANY project mail (relay spec rev 1.2, G1-G3, GR1-GR9)

/// P (a project, ACK or not) with a direct worker W; agent A (top-level, an audience with P but no route back) mails P;
/// the job is handed to W the way the queue does it. Returns (W, A, job uid, W's copy uid).
#[nolog]
async fn plain_job(w: &mut World, ack: bool) -> (i64, i64, String, String) {
    w.e.orgs.insert(crate::orgs::provisional(w.org, "queue-fixture".into(), "queue-fixture".into(), "fixture".into()));
    let proj = w.project("P", ack).await;
    let a = w.agent("A", None).await;
    w.c.execute("INSERT INTO ot.audiences (org_id, grantee, grantor, reason) VALUES ($1,'A','P','fixture')", &[&w.org]).await.unwrap();
    let q = w.project("Q", ack).await;
    w.c.execute("UPDATE ot.agents SET parent_id=$2 WHERE id=$1", &[&q, &proj]).await.unwrap();
    let worker = w.agent("W", Some(q)).await;
    let mut o = Outgoing::new(From::Agent { id: a, name: "A".into(), generation: 1 }, "P", "do this");
    o.wake = false;
    let job = crate::domain::mail::send(&w.e, w.org, o).await.unwrap().uid;
    let copy = uid("m");
    w.c.execute("INSERT INTO ot.mail(uid,org_id,sender,sender_agent_id,recipient_kind,recipient_agent_id,recipient_name,body,state,extra) VALUES($1,$2,'A',$3,'agent',$4,'W','do this','pending',$5)",
        &[&copy, &w.org, &a, &worker, &json!({ "via_project": { "id": proj, "name": "P", "mail": job, "ack": ack } })]).await.unwrap();
    w.c.execute("UPDATE ot.mail SET state='read', extra = extra || $2 WHERE uid=$1", &[&job, &json!({ "claimed": { "by_id": worker, "ack": ack, "copy": copy } })]).await.unwrap();
    (worker, a, job, copy)
}

#[nolog]
fn from_agent(id: i64, name: &str, to: &str, body: &str, reply_to: Option<Value>) -> Outgoing {
    let mut o = Outgoing::new(From::Agent { id, name: name.into(), generation: 1 }, to, body);
    o.reply_to = reply_to;
    o.wake = false;
    o
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn gr1_the_holder_replies_to_the_jobs_sender_naming_its_copy() {
    let mut w = world(true).await;
    let (worker, _a, _job, copy) = plain_job(&mut w, true).await;
    crate::domain::mail::send(&w.e, w.org, from_agent(worker, "W", "A", "done", Some(json!({ "id": copy, "from": "A" })))).await.expect("G1: the job-scoped reply is delivered");
    let n: i64 = w.c.query_one("SELECT count(*) FROM ot.mail WHERE org_id=$1 AND sender='W' AND recipient_name='A' AND body='done'", &[&w.org]).await.unwrap().get(0);
    assert_eq!(n, 1);
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn gr2_without_naming_the_copy_or_to_anyone_else_it_is_refused_control() {
    let mut w = world(true).await;
    let (worker, _a, _job, copy) = plain_job(&mut w, true).await;
    w.agent("Z", None).await;
    assert!(crate::domain::mail::send(&w.e, w.org, from_agent(worker, "W", "A", "done", None)).await.is_err(), "no reply_to");
    assert!(crate::domain::mail::send(&w.e, w.org, from_agent(worker, "W", "Z", "done", Some(json!({ "id": copy, "from": "A" })))).await.is_err(), "names the copy but writes to someone else");
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn gr3_the_ack_is_recorded_and_the_reply_after_it_is_refused_in_ack_mode_only() {
    let mut w = world(true).await;
    let (worker, _a, job, copy) = plain_job(&mut w, true).await;
    let q = Some(json!({ "id": copy, "from": "A" }));
    crate::domain::mail::send(&w.e, w.org, from_agent(worker, "W", "A", "first", q.clone())).await.expect("before the ack");
    crate::domain::mail::send(&w.e, w.org, from_agent(worker, "W", "P", "acking", q.clone())).await.expect("mail to the project naming the copy is the ack");
    let acked: bool = w.c.query_one("SELECT extra->'claimed'->>'acked_at' IS NOT NULL FROM ot.mail WHERE uid=$1", &[&job]).await.unwrap().get(0);
    assert!(acked, "the ack is recorded");
    assert!(crate::domain::mail::send(&w.e, w.org, from_agent(worker, "W", "A", "late", q.clone())).await.is_err(), "after the ack");
    // round-robin: no limit
    let mut w2 = world(true).await;
    let (worker2, _a2, _j2, copy2) = plain_job(&mut w2, false).await;
    let q2 = Some(json!({ "id": copy2, "from": "A" }));
    crate::domain::mail::send(&w2.e, w2.org, from_agent(worker2, "W", "A", "one", q2.clone())).await.unwrap();
    crate::domain::mail::send(&w2.e, w2.org, from_agent(worker2, "W", "A", "two", q2)).await.expect("round-robin: replies have no end");
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn gr4_the_sender_replies_back_to_the_workers_reply_until_the_ack() {
    let mut w = world(true).await;
    let (worker, a, job, copy) = plain_job(&mut w, true).await;
    let m = crate::domain::mail::send(&w.e, w.org, from_agent(worker, "W", "A", "question?", Some(json!({ "id": copy, "from": "A" })))).await.unwrap().uid;
    let back = Some(json!({ "id": m, "from": "W" }));
    crate::domain::mail::send(&w.e, w.org, from_agent(a, "A", "W", "answer", back.clone())).await.expect("G2: delivered to W");
    w.c.execute("UPDATE ot.mail SET extra = jsonb_set(extra,'{claimed,acked_at}', to_jsonb(now())) WHERE uid=$1", &[&job]).await.unwrap();
    assert!(crate::domain::mail::send(&w.e, w.org, from_agent(a, "A", "W", "again", back)).await.is_err(), "after the ack");
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn gr5_a_follow_up_naming_the_senders_own_mail_goes_to_the_holder_not_a_new_job() {
    let mut w = world(true).await;
    let (worker, a, job, _copy) = plain_job(&mut w, true).await;
    crate::domain::mail::send(&w.e, w.org, from_agent(a, "A", "P", "one more thing", Some(json!({ "id": job, "from": "A" })))).await.unwrap();
    let pending: i64 = w.c.query_one("SELECT count(*) FROM ot.mail m JOIN ot.agents p ON p.id=m.recipient_agent_id AND p.name='P' WHERE m.org_id=$1 AND m.state='pending'", &[&w.org]).await.unwrap().get(0);
    assert_eq!(pending, 0, "G3: no new job in P");
    let got: i64 = w.c.query_one("SELECT count(*) FROM ot.mail WHERE org_id=$1 AND recipient_agent_id=$2 AND body='one more thing'", &[&w.org, &worker]).await.unwrap().get(0);
    assert_eq!(got, 1, "it went to the holder");
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn gr7_u2_any_holder_replies_to_the_user_job_scoped_and_only_the_user() {
    let mut w = world(true).await;
    w.e.orgs.insert(crate::orgs::provisional(w.org, "queue-fixture".into(), "queue-fixture".into(), "fixture".into()));
    let proj = w.project("P", true).await;
    let boss = w.agent("boss", None).await; // an agent above P: W is not a top-level agent
    w.c.execute("UPDATE ot.agents SET parent_id=$2 WHERE id=$1", &[&proj, &boss]).await.unwrap();
    let q = w.project("Q", true).await;
    w.c.execute("UPDATE ot.agents SET parent_id=$2 WHERE id=$1", &[&q, &proj]).await.unwrap();
    let worker = w.agent("W", Some(q)).await; // nested, no user audience
    let job = uid("m");
    w.c.execute("INSERT INTO ot.mail(uid,org_id,sender,recipient_kind,recipient_agent_id,recipient_name,body,state,extra) VALUES($1,$2,'user','agent',$3,'P','from the user','pending','{}')",
        &[&job, &w.org, &proj]).await.unwrap();
    let copy = uid("m");
    w.c.execute("INSERT INTO ot.mail(uid,org_id,sender,recipient_kind,recipient_agent_id,recipient_name,body,state,extra) VALUES($1,$2,'user','agent',$3,'W','from the user','pending',$4)",
        &[&copy, &w.org, &worker, &json!({ "via_project": { "id": proj, "name": "P", "mail": job, "ack": true } })]).await.unwrap();
    w.c.execute("UPDATE ot.mail SET state='read', extra = extra || $2 WHERE uid=$1", &[&job, &json!({ "claimed": { "by_id": worker, "ack": true, "copy": copy } })]).await.unwrap();
    w.agent("Z", None).await;
    let named = Some(json!({ "id": copy, "from": "user" }));
    crate::domain::mail::send(&w.e, w.org, from_agent(worker, "W", "user", "report", named.clone())).await.expect("U2: the holder may answer the user about its job");
    assert!(crate::domain::mail::send(&w.e, w.org, from_agent(worker, "W", "user", "unscoped", None)).await.is_err(), "reply only: no reply_to, no right");
    assert!(crate::domain::mail::send(&w.e, w.org, from_agent(worker, "W", "Z", "x", named)).await.is_err(), "only that one sender");
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn gr8_a_retired_sender_is_refused_and_a_rehired_one_allowed() {
    let mut w = world(true).await;
    let (worker, a, _job, copy) = plain_job(&mut w, true).await;
    let q = Some(json!({ "id": copy, "from": "A" }));
    w.c.execute("UPDATE ot.agents SET state='archived' WHERE id=$1", &[&a]).await.unwrap();
    let e = crate::domain::mail::send(&w.e, w.org, from_agent(worker, "W", "A", "x", q.clone())).await.expect_err("retired sender");
    assert!(format!("{e:#}").contains("A"), "{e:#}");
    w.c.execute("UPDATE ot.agents SET state='live' WHERE id=$1", &[&a]).await.unwrap();
    crate::domain::mail::send(&w.e, w.org, from_agent(worker, "W", "A", "x", q)).await.expect("rehired: same identity");
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn gr9_a_watchdog_sender_gets_no_reply_control() {
    let mut w = world(true).await;
    let (worker, _a, _job, copy) = plain_job(&mut w, true).await;
    w.c.execute("UPDATE ot.mail SET sender='P/dg', sender_agent_id=NULL WHERE uid=$1", &[&copy]).await.unwrap();
    assert!(crate::domain::mail::send(&w.e, w.org, from_agent(worker, "W", "P/dg", "x", Some(json!({ "id": copy, "from": "P/dg" })))).await.is_err());
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn gr10_an_ack_cannot_slip_between_the_route_check_and_the_send() {
    let mut w = world(true).await;
    let (worker, a, job, copy) = plain_job(&mut w, true).await;
    let out = from_agent(worker, "W", "A", "done", Some(json!({ "id": copy, "from": "A" })));
    let mut conn = w.e.db.get().await.unwrap();
    let tx = conn.transaction().await.unwrap();
    assert!(jobs::job_route(&*tx, w.org, worker, &out, Some(a)).await.unwrap().is_some(), "open: the route holds and locks the job row");
    // the ACK from another connection waits for the send's transaction instead of landing inside it
    let ps = [&job as &(dyn tokio_postgres::types::ToSql + Sync)];
    let ack = w.c.execute("UPDATE ot.mail SET extra = jsonb_set(extra,'{claimed,acked_at}', to_jsonb(now())) WHERE uid=$1", &ps);
    assert!(tokio::time::timeout(std::time::Duration::from_millis(700), ack).await.is_err(), "the ACK is held back while the route is locked");
    tx.rollback().await.unwrap();
    drop(conn);
    // after the lock is gone the ACK lands, and the same check now refuses
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    let c2 = w.e.db.get().await.unwrap();
    assert!(jobs::job_route(&**c2, w.org, worker, &out, Some(a)).await.unwrap().is_none(), "acked: refused, nothing would be written");
    let acked: bool = c2.query_one("SELECT extra->'claimed'->>'acked_at' IS NOT NULL FROM ot.mail WHERE uid=$1", &[&job]).await.unwrap().get(0);
    assert!(acked);
}

/// An ACK that lands AFTER the early route check and BEFORE the send's own transaction must stop the send: refusal, no row.
#[nolog]
async fn ack_between_check_and_send(w: &World, send: impl std::future::Future<Output = Result<Sent>>, job: &str) -> Result<Sent> {
    let reached = Arc::new(tokio::sync::Notify::new());
    let proceed = Arc::new(tokio::sync::Notify::new());
    *crate::domain::mail::ROUTE_GATE.lock().unwrap() = Some((reached.clone(), proceed.clone()));
    let acker = async {
        reached.notified().await;
        w.c.execute("UPDATE ot.mail SET extra = jsonb_set(extra,'{claimed,acked_at}', to_jsonb(now())) WHERE uid=$1", &[&job]).await.unwrap();
        proceed.notify_one();
    };
    let (r, _) = tokio::join!(send, acker);
    r
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn gr11_an_ack_between_the_early_check_and_the_send_stops_an_agent_reply_and_writes_no_row() {
    let mut w = world(true).await;
    let (worker, _a, job, copy) = plain_job(&mut w, true).await;
    let send = crate::domain::mail::send(&w.e, w.org, from_agent(worker, "W", "A", "late reply", Some(json!({ "id": copy, "from": "A" }))));
    let r = ack_between_check_and_send(&w, send, &job).await;
    assert!(r.is_err(), "the ACK won: the send is refused");
    let n: i64 = w.c.query_one("SELECT count(*) FROM ot.mail WHERE org_id=$1 AND body='late reply'", &[&w.org]).await.unwrap().get(0);
    assert_eq!(n, 0, "and nothing was inserted");
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn gr12_an_ack_between_the_early_check_and_the_send_stops_a_reply_to_the_user_and_writes_no_row() {
    let mut w = world(true).await;
    w.e.orgs.insert(crate::orgs::provisional(w.org, "queue-fixture".into(), "queue-fixture".into(), "fixture".into()));
    let proj = w.project("P", true).await;
    let boss = w.agent("boss", None).await;
    w.c.execute("UPDATE ot.agents SET parent_id=$2 WHERE id=$1", &[&proj, &boss]).await.unwrap();
    let worker = w.agent("W", Some(proj)).await;
    let job = uid("m");
    w.c.execute("INSERT INTO ot.mail(uid,org_id,sender,recipient_kind,recipient_agent_id,recipient_name,body,state,extra) VALUES($1,$2,'user','agent',$3,'P','from the user','pending','{}')",
        &[&job, &w.org, &proj]).await.unwrap();
    let copy = uid("m");
    w.c.execute("INSERT INTO ot.mail(uid,org_id,sender,recipient_kind,recipient_agent_id,recipient_name,body,state,extra) VALUES($1,$2,'user','agent',$3,'W','from the user','pending',$4)",
        &[&copy, &w.org, &worker, &json!({ "via_project": { "id": proj, "name": "P", "mail": job, "ack": true } })]).await.unwrap();
    w.c.execute("UPDATE ot.mail SET state='read', extra = extra || $2 WHERE uid=$1", &[&job, &json!({ "claimed": { "by_id": worker, "ack": true, "copy": copy } })]).await.unwrap();
    let send = crate::domain::mail::send(&w.e, w.org, from_agent(worker, "W", "user", "late report", Some(json!({ "id": copy, "from": "user" }))));
    let r = ack_between_check_and_send(&w, send, &job).await;
    assert!(r.is_err(), "the ACK won: the send is refused");
    let n: i64 = w.c.query_one("SELECT count(*) FROM ot.mail WHERE org_id=$1 AND body='late report'", &[&w.org]).await.unwrap().get(0);
    assert_eq!(n, 0, "and nothing was inserted");
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn gr4b_a_reply_the_normal_rules_already_allow_is_still_a_job_reply_the_sender_can_answer() {
    let mut w = world(true).await;
    let (worker, a, _job, copy) = plain_job(&mut w, true).await;
    // W already reaches A through a one-way audience; A has no route to W (W is nested, A's audience is with P only)
    w.c.execute("INSERT INTO ot.audiences (org_id, grantee, grantor, reason) VALUES ($1,'W','A','fixture')", &[&w.org]).await.unwrap();
    let m = crate::domain::mail::send(&w.e, w.org, from_agent(worker, "W", "A", "question?", Some(json!({ "id": copy, "from": "A" })))).await.expect("allowed by the normal rules").uid;
    let stamped: bool = w.c.query_one("SELECT extra ? 'job_reply' FROM ot.mail WHERE uid=$1", &[&m]).await.unwrap().get(0);
    assert!(stamped, "an allowed reply that names W's copy of the job carries the job-reply stamp");
    crate::domain::mail::send(&w.e, w.org, from_agent(a, "A", "W", "answer", Some(json!({ "id": m, "from": "W" })))).await.expect("G2: A answers back although it has no route to W");
}

// ---------------------------------------------------------------- a Hubchat reply's quote line (USER 2026-11-05 mb1883a706391)

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn rq1_a_hubchat_reply_to_our_message_is_stored_without_its_quote_line() {
    let w = world(false).await;
    w.e.orgs.insert(crate::orgs::provisional(w.org, "queue-fixture".into(), "queue-fixture".into(), "fixture".into()));
    let sent = "Here's what the fix does now. When a panel is resized from its bottom-right corner, the frame follows the pointer and the content keeps its scroll position.\n\nMore.";
    w.c.execute("INSERT INTO ot.org_inbox(uid,org_id,dir,peer,body,by_name,state,net_id) VALUES('rq-out',$1,'out','@net:bob.1',$2,'A','delivered','rq-out-net')",
        &[&w.org, &sent]).await.unwrap();
    let first: String = sent.lines().next().unwrap().chars().take(120).collect();
    let reply = format!("> {first}\nLooks good, ship it.");
    assert!(deliver_inbound_replies(&w.e, w.org, "@net:bob.1", &reply, vec![], "rq-in-net", "hub1", &["rq-out-net".into()]).await.unwrap());
    let (body, quoted): (String, Value) = { let r = w.c.query_one("SELECT body, reply_to FROM ot.org_inbox WHERE org_id=$1 AND dir='in' AND net_id='rq-in-net'", &[&w.org]).await.unwrap(); (r.get(0), r.get(1)) };
    assert_eq!(body, "Looks good, ship it.", "the context shows once, in the reply block");
    assert_eq!(quoted["id"], "rq-out", "the reply block still names the answered message");
    let mine = "> Here's what the fix does now.\nmy own words";
    assert!(deliver_inbound_replies(&w.e, w.org, "@net:bob.1", mine, vec![], "rq-in-net-2", "hub1", &["rq-out-net".into()]).await.unwrap());
    let kept: String = w.c.query_one("SELECT body FROM ot.org_inbox WHERE org_id=$1 AND dir='in' AND net_id='rq-in-net-2'", &[&w.org]).await.unwrap().get(0);
    assert_eq!(kept, mine, "a quote that is not Hubchat's exact one stays");
}

// ---- mail that arrived before any holder existed waits for the first holder ---------------------------------------
// Docket `org-mail-that-arrives-before-any-mailbox-holder-e` (USER 2026-11-09 m01535356a9d7 "Fix in 4.5.10"):
// outside mail that finds no org-mailbox holder stays in the org mailbox; the first holder(s) to gain the audience
// get it as normal mail, oldest first, and the recurring `release_page` pass is what hands it over (it runs every
// 20 s per org and at start-up, so a grant, a hire with the audience and an engine restart are all covered).

#[nolog]
async fn copies_of(w: &World, name: &str) -> Vec<(String, Option<String>, Option<String>)> {
    w.c.query("SELECT body, net_id, net_hub FROM ot.mail WHERE org_id=$1 AND recipient_name=$2 AND sender LIKE '@net:%' ORDER BY id", &[&w.org, &name])
        .await.unwrap().iter().map(|r| (r.get(0), r.get(1), r.get(2))).collect()
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn waiting_mail_goes_to_the_first_holder_oldest_first_once() {
    let mut w = world(false).await;
    let (u1, p1) = w.arrive("n1", "@net:bob.1", "first", json!([])).await;
    let (_u2, p2) = w.arrive("n2", "@net:bob.1", "second", json!([])).await;
    assert!(p1.copies.is_empty() && p2.copies.is_empty(), "nobody holds the org mailbox yet");
    w.agent("front", None).await;
    w.grant("front").await;
    assert_eq!(release_page(&w.e, w.org).await.unwrap(), 2, "both waiting rows are handed over");
    assert_eq!(copies_of(&w, "front").await, [("first".to_string(), Some("n1".into()), Some("hub1".into())), ("second".to_string(), Some("n2".into()), Some("hub1".into()))],
        "oldest first, carrying the hub id so reading them marks them read on the hub");
    let delivered: Value = w.c.query_one("SELECT delivered_to FROM ot.org_inbox WHERE uid=$1", &[&u1]).await.unwrap().get(0);
    assert_eq!(delivered, json!(["front"]));
    assert_eq!(release_page(&w.e, w.org).await.unwrap(), 0, "handed over once");
    assert_eq!(copies_of(&w, "front").await.len(), 2, "no duplicate");
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn waiting_mail_goes_to_every_holder_that_gains_the_audience_together_and_not_to_later_ones() {
    let mut w = world(true).await;
    w.arrive("n1", "@net:bob.1", "hello", json!([])).await;
    w.agent("a", None).await;
    w.agent("b", None).await;
    w.grant("a").await;
    w.grant("b").await;
    assert_eq!(release_page(&w.e, w.org).await.unwrap(), 1);
    assert_eq!(copies_of(&w, "a").await.len(), 1, "every holder gets a copy");
    assert_eq!(copies_of(&w, "b").await.len(), 1);
    w.agent("c", None).await;
    w.grant("c").await;
    release_page(&w.e, w.org).await.unwrap();
    assert!(copies_of(&w, "c").await.is_empty(), "a holder added later does not get it again");
    assert_eq!(copies_of(&w, "a").await.len(), 1);
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn waiting_mail_reaches_a_project_holder_as_a_queued_job() {
    let mut w = world(false).await;
    w.arrive("n1", "@net:bob.1", "hello", json!([])).await;
    let p = w.project("intake", true).await;
    w.grant("intake").await;
    assert_eq!(release_page(&w.e, w.org).await.unwrap(), 1);
    let jobs: Vec<(String, String)> = w.c.query("SELECT state, body FROM ot.mail WHERE recipient_agent_id=$1 AND extra ? 'org_inbox'", &[&p])
        .await.unwrap().iter().map(|r| (r.get(0), r.get(1))).collect();
    assert_eq!(jobs, [("pending".to_string(), "hello".to_string())]);
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn waiting_mail_that_was_read_or_is_not_waiting_is_left_alone() {
    let mut w = world(false).await;
    let (read_uid, _) = w.arrive("n1", "@net:bob.1", "already read", json!([])).await;
    w.c.execute("UPDATE ot.org_inbox SET read=true WHERE uid=$1", &[&read_uid]).await.unwrap();
    w.agent("front", None).await;
    w.grant("front").await;
    assert_eq!(release_page(&w.e, w.org).await.unwrap(), 0, "the user read it themselves: not waiting");
    assert!(copies_of(&w, "front").await.is_empty());
    // an outgoing row is never "waiting mail"
    w.c.execute("INSERT INTO ot.org_inbox (uid, org_id, dir, peer, body) VALUES ('o1', $1, 'out', '@net:bob.1', 'sent')", &[&w.org]).await.unwrap();
    assert_eq!(release_page(&w.e, w.org).await.unwrap(), 0);
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn without_a_holder_the_waiting_mail_keeps_waiting() {
    let mut w = world(false).await;
    w.arrive("n1", "@net:bob.1", "hello", json!([])).await;
    assert_eq!(release_page(&w.e, w.org).await.unwrap(), 0, "still nobody to give it to");
    let delivered: Value = w.c.query_one("SELECT delivered_to FROM ot.org_inbox WHERE org_id=$1 AND dir='in'", &[&w.org]).await.unwrap().get(0);
    assert_eq!(delivered, json!([]));
}

/// The user's job in project P, as the queue leaves it: `state` pending, or handed to worker W (`claimed`).
#[nolog]
async fn user_job(w: &mut World, ack: bool, handed: bool) -> (i64, String) {
    w.e.orgs.insert(crate::orgs::provisional(w.org, "queue-fixture".into(), "queue-fixture".into(), "fixture".into()));
    let proj = w.project("P", ack).await;
    let worker = w.agent("W", Some(proj)).await;
    let job = uid("m");
    w.c.execute("INSERT INTO ot.mail(uid,org_id,sender,recipient_kind,recipient_agent_id,recipient_name,body,state,extra) VALUES($1,$2,'@user','agent',$3,'P','from the user','pending','{}')",
        &[&job, &w.org, &proj]).await.unwrap();
    if handed {
        let copy = uid("m");
        w.c.execute("INSERT INTO ot.mail(uid,org_id,sender,recipient_kind,recipient_agent_id,recipient_name,body,state,extra) VALUES($1,$2,'@user','agent',$3,'W','from the user','pending',$4)",
            &[&copy, &w.org, &worker, &json!({ "via_project": { "id": proj, "name": "P", "mail": job, "ack": ack } })]).await.unwrap();
        w.c.execute("UPDATE ot.mail SET state='read', extra = extra || $2 WHERE uid=$1", &[&job, &json!({ "claimed": { "by_id": worker, "ack": ack, "copy": copy } })]).await.unwrap();
    }
    (worker, job)
}

#[nolog]
fn from_user(to: &str, body: &str, job: &str) -> Outgoing {
    let mut o = Outgoing::new(From::User, to, body);
    o.reply_to = Some(json!({ "id": job, "from": "user" }));
    o.wake = false;
    o
}

// USER 2026-11-23 mb52269db6058: the user's follow-up in a project thread follows the rules an outside
// sender's follow-up follows (D14, G3): to the holder while the job is held and un-ACKed, bundled while
// it waits, a new job otherwise.
#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn u3_the_users_follow_up_goes_to_the_holder_of_their_job_not_a_new_job() {
    let mut w = world(true).await;
    let (worker, job) = user_job(&mut w, true, true).await;
    let sent = crate::domain::mail::send(&w.e, w.org, from_user("P", "one more thing", &job)).await.unwrap();
    let pending: i64 = w.c.query_one("SELECT count(*) FROM ot.mail m JOIN ot.agents p ON p.id=m.recipient_agent_id AND p.name='P' WHERE m.org_id=$1 AND m.state='pending'", &[&w.org]).await.unwrap().get(0);
    assert_eq!(pending, 0, "no new job in P");
    let row = w.c.query_one("SELECT sender, sender_agent_id, state, extra FROM ot.mail WHERE org_id=$1 AND recipient_agent_id=$2 AND body='one more thing'", &[&w.org, &worker]).await.unwrap();
    assert_eq!(row.get::<_, String>(0), "@user", "it is still the user's mail");
    assert_eq!(row.get::<_, Option<i64>>(1), None);
    assert_eq!(row.get::<_, String>(2), "pending", "waiting for the holder");
    let via = &row.get::<_, Value>(3)["via_project"];
    assert_eq!((via["name"].as_str(), via["job"].as_str(), via["followup"].as_bool()), (Some("P"), Some(job.as_str()), Some(true)));
    assert!(sent.delivery.contains("Delivered to W"), "{}", sent.delivery);
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn u4_the_users_follow_up_is_bundled_while_the_job_waits_and_a_new_job_after_the_ack() {
    let mut w = world(true).await;
    let (_worker, job) = user_job(&mut w, true, false).await;
    crate::domain::mail::send(&w.e, w.org, from_user("P", "and this", &job)).await.unwrap();
    let bundled: (String, Option<String>) = { let r = w.c.query_one("SELECT state, extra->>'bundled_with' FROM ot.mail WHERE org_id=$1 AND body='and this'", &[&w.org]).await.unwrap(); (r.get(0), r.get(1)) };
    assert_eq!(bundled, ("read".to_string(), Some(job.clone())), "bundled with the waiting job, not a job of its own");
    // once the job is acknowledged, a follow-up is a new job (the holder's custody has ended)
    let mut w2 = world(true).await;
    let (worker2, job2) = user_job(&mut w2, true, true).await;
    w2.c.execute("UPDATE ot.mail SET extra = jsonb_set(extra,'{claimed,acked_at}', to_jsonb(now())) WHERE uid=$1", &[&job2]).await.unwrap();
    crate::domain::mail::send(&w2.e, w2.org, from_user("P", "later", &job2)).await.unwrap();
    let new_job: i64 = w2.c.query_one("SELECT count(*) FROM ot.mail m JOIN ot.agents p ON p.id=m.recipient_agent_id AND p.name='P' WHERE m.org_id=$1 AND m.body='later' AND NOT (m.extra ? 'bundled_with')", &[&w2.org]).await.unwrap().get(0);
    assert_eq!(new_job, 1, "a new job in P");
    let direct: i64 = w2.c.query_one("SELECT count(*) FROM ot.mail WHERE org_id=$1 AND recipient_agent_id=$2 AND body='later' AND extra->'via_project'->>'followup'='true'", &[&w2.org, &worker2]).await.unwrap().get(0);
    assert_eq!(direct, 0, "not sent to the former holder as a follow-up");
}

/// Each holder copy names the org mailbox row it came from, and the row finds its copies, so a mail link can open the same
/// mail on the other side (docket mail-link-context-menus-open-in-recipient-s-inbo; @coordinator-opus me123cd3dfa03 option a,
/// no migration): an agent copy by `extra.org_inbox_source`, a project job by its existing `extra.org_inbox.uid`.
#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn ml1_an_inbound_rows_copies_name_it_and_it_finds_them() {
    let mut w = world(true).await;
    w.agent("front", None).await;
    w.grant("front").await;
    w.project("intake", true).await;
    w.grant("intake").await;
    let (uid, p) = w.arrive("ml1", "@net:bob.1", "hello", json!([])).await;
    let copy = p.copies[0].2.clone();
    assert_eq!(w.job_extra(&copy).await["org_inbox_source"], json!(uid), "the agent copy names its row");
    let row: Value = w.c.query_one("SELECT to_jsonb(i) FROM ot.org_inbox i WHERE uid=$1", &[&uid]).await.unwrap().get(0);
    let found = row_copies(&w.c, w.org, &row).await.unwrap();
    assert_eq!(found, json!([{ "agent": "front", "id": copy, "read": false }, { "agent": "intake", "id": p.jobs[0].mail, "read": false }]), "in delivery order");
    // a holder that read its copy says so (its transcript has the delivery row; rig-sol-b m54a67753d15a)
    w.c.execute("UPDATE ot.mail SET state='read' WHERE uid=$1", &[&copy]).await.unwrap();
    assert_eq!(row_copies(&w.c, w.org, &row).await.unwrap()[0]["read"], json!(true));
    // a row from before the stamp, or one nobody got, finds none
    w.c.execute("UPDATE ot.mail SET extra = extra - 'org_inbox_source' WHERE uid=$1", &[&copy]).await.unwrap();
    let found = row_copies(&w.c, w.org, &row).await.unwrap();
    assert_eq!(found, json!([{ "agent": "intake", "id": p.jobs[0].mail, "read": false }]));
}

/// AN AGENT'S MAIL TO AN OUTSIDE PARTY IS IN ITS SENT (USER 2026-11-28 m3b0568389632 "agent mail sent to the org outbox
/// should be in its sent"; docket mail-link-context-menus-open-in-recipient-s-inbo): the org mailbox's own 'out' row,
/// read by its sender (no copy, no migration), with the org row's id, so "View in @agent's outbox" and "View in org
/// outbox" open the same message. The window, every page (the cursor names its last row: 2*id for a mail, 2*id+1 for an org
/// row, mail_history::agent_sent_page), and the exact read.
#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn ml2_an_agents_mail_to_an_outside_party_is_in_its_sent() {
    let w = world(true).await;
    let writer = w.agent("writer", None).await;
    let other = w.agent("other", None).await;
    let mail = |uid: &'static str, at: &'static str| {
        let c = &w.c; let org = w.org;
        async move {
            c.query_one("INSERT INTO ot.mail(uid,org_id,sender,sender_agent_id,recipient_kind,recipient_agent_id,recipient_name,body,state,created_at)
                         VALUES($1,$2,'writer',$3,'agent',$4,'other','b','read',$5::text::timestamptz) RETURNING id",
                &[&uid, &org, &writer, &other, &at]).await.unwrap().get::<_, i64>(0)
        }
    };
    let older = mail("m-old", "2026-11-28T09:00:00Z").await;
    let newer = mail("m-new", "2026-11-28T11:00:00Z").await;
    w.c.execute("INSERT INTO ot.org_inbox (uid, org_id, dir, peer, body, by_name, state, at, sender_agent_id)
                 VALUES ('x-out', $1, 'out', '@net:bob.1', 'to bob', 'writer', 'delivered', '2026-11-28T10:00:00Z', $2)",
        &[&w.org, &writer]).await.unwrap();
    // someone else's outside mail is not in writer's Sent
    w.c.execute("INSERT INTO ot.org_inbox (uid, org_id, dir, peer, body, by_name, state, at, sender_agent_id)
                 VALUES ('x-other', $1, 'out', '@net:bob.1', 'not writer', 'other', 'delivered', '2026-11-28T10:30:00Z', $2)",
        &[&w.org, &other]).await.unwrap();
    let window = crate::feed::compute::agent_mailbox(&w.c, writer).await.unwrap();
    let sent: Vec<&Value> = window.iter().filter(|(_, r)| r["folder"] == "sent").map(|(_, r)| &r["mail"]).collect();
    let row = sent.iter().find(|m| m["id"] == "x-out").expect("the window's Sent lists the org row");
    assert_eq!((row["from"].clone(), row["to"].clone(), row["org_row"].clone()), (json!("writer"), json!("@net:bob.1"), json!("x-out")), "{row}");
    assert_eq!(sent.len(), 3, "two mails and the one org row: {sent:?}");
    let page = crate::domain::mail_history::agent_page(&w.c, w.org, writer, "sent", None).await.unwrap();
    assert!(page["sent"].as_array().unwrap().iter().any(|m| m["id"] == "x-out"), "the first page: {page}");
    let page = crate::domain::mail_history::agent_page(&w.c, w.org, writer, "sent", Some(newer * 2)).await.unwrap();
    assert!(page["sent"].as_array().unwrap().iter().any(|m| m["id"] == "x-out"), "the page before the newer mail holds it: {page}");
    let page = crate::domain::mail_history::agent_page(&w.c, w.org, writer, "sent", Some(older * 2)).await.unwrap();
    assert!(!page["sent"].as_array().unwrap().iter().any(|m| m["id"] == "x-out"), "and the page before the older mail does not: {page}");
    let found = agent_sent_by_id(&w.c, w.org, "x-out", "writer").await.unwrap().expect("the exact read finds it in writer's box");
    assert_eq!(found["to"], "@net:bob.1");
    assert!(agent_sent_by_id(&w.c, w.org, "x-out", "other").await.unwrap().is_none(), "never in another agent's box");
}

/// AN AGENT'S SENT PAGES AND REFRESHES ITS OUTSIDE MAIL ON ITS OWN (bounce mb41f6f93a568, integ-sol-d): with outside mail
/// only, every row is reached through next_cursor, once; with mail of both kinds (one at the very time of an org row), the
/// same; and an exact refresh of retained ids returns the org rows too, so a refresh never drops an older outside mail.
#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn ml3_sent_pages_and_refreshes_outside_mail_on_its_own() {
    let w = world(true).await;
    let writer = w.agent("writer", None).await;
    let other = w.agent("other", None).await;
    w.c.execute("INSERT INTO ot.org_inbox (uid, org_id, dir, peer, body, by_name, state, at, sender_agent_id)
                 SELECT 'o' || lpad(g::text, 3, '0'), $1, 'out', '@net:bob.1', 'b', 'writer', 'delivered',
                        '2026-11-01T00:00:00Z'::timestamptz + g * interval '1 minute', $2 FROM generate_series(0, 159) g",
        &[&w.org, &writer]).await.unwrap();
    let ids = walk_sent(&w.c, w.org, writer).await;
    assert_eq!(ids.len(), 160, "outside mail only: all 160 rows are reached");
    assert_eq!(ids.iter().collect::<std::collections::HashSet<_>>().len(), 160, "each once");
    assert_eq!((ids[0].as_str(), ids[159].as_str()), ("o159", "o000"), "newest first");
    // five mails among them; m0 at the very time of o020
    w.c.execute("INSERT INTO ot.mail(uid,org_id,sender,sender_agent_id,recipient_kind,recipient_agent_id,recipient_name,body,state,created_at)
                 SELECT 'm' || g, $1, 'writer', $2, 'agent', $3, 'other', 'b', 'read',
                        '2026-11-01T00:20:00Z'::timestamptz + g * interval '37 minutes' FROM generate_series(0, 4) g",
        &[&w.org, &writer, &other]).await.unwrap();
    let ids = walk_sent(&w.c, w.org, writer).await;
    assert_eq!(ids.len(), 165, "both kinds: {ids:?}");
    assert_eq!(ids.iter().collect::<std::collections::HashSet<_>>().len(), 165, "each once");
    let at = |id: &str| ids.iter().position(|x| x == id).unwrap();
    assert!(at("o021") < at("m0") && at("m0") < at("o019"), "in time order");
    // a refresh of retained ids, older outside mail among them
    let page = crate::domain::mail_history::selected_page(&w.c, w.org, Some(writer), "sent", r#"["o000","o159","m4"]"#).await.unwrap();
    let mut got: Vec<&str> = page["sent"].as_array().unwrap().iter().map(|m| m["id"].as_str().unwrap()).collect();
    got.sort();
    assert_eq!(got, ["m4", "o000", "o159"], "the refresh returns the org rows too: {page}");
    assert_eq!(page["sent"].as_array().unwrap().iter().find(|m| m["id"] == "o000").unwrap()["org_row"], "o000");
    // never another agent's
    let page = crate::domain::mail_history::selected_page(&w.c, w.org, Some(other), "sent", r#"["o000"]"#).await.unwrap();
    assert!(page["sent"].as_array().unwrap().is_empty(), "{page}");
}

/// Every row of an agent's Sent, page by page through next_cursor.
#[nolog]
async fn walk_sent(c: &tokio_postgres::Client, org: i64, agent: i64) -> Vec<String> {
    let (mut ids, mut cursor) = (Vec::<String>::new(), None::<i64>);
    for _ in 0..20 {
        let page = crate::domain::mail_history::agent_page(c, org, agent, "sent", cursor).await.unwrap();
        ids.extend(page["sent"].as_array().unwrap().iter().map(|m| m["id"].as_str().unwrap().to_string()));
        match page["next_cursor"].as_str() { Some(n) => cursor = Some(n.parse().unwrap()), None => return ids }
    }
    panic!("the pages end")
}
