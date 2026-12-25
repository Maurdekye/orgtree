//! Hub threads against a database (USER 2026-12-03 m3bdf028e3871; docs/rust-engine/hub-threads.md): the control
//! path through `run` (what the tool, the user's tool and the desktop route call), the catalog as hub news
//! stores it, and where arriving mail of a thread goes.
//! Same isolated `orginbox_queue_fixture` database as `orginbox::queue_tests`; run them one at a time:
//! `cargo test -p orgtree-engine --bin orgtree-engine -- --ignored --test-threads=1 domain::hub_thread_ops::fixture_tests`.
//! Every test runs under `FAKE_HUB`: no hub is called and no agent is woken. A thread the fake hub "made" is
//! not in the catalog until `known` stores it, as the hub's answer or its news does outside tests.
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};
use tokio_postgres::NoTls;

use super::*;
use crate::domain::hub_threads::News;
use crate::net::threads::HubThread;

const PEER: &str = "@net:alex.3f9c2a";
const WITH: &str = "alex.3f9c2a";
const HUB: &str = "hub1";
const OURS: &str = "acme.user.abc123";

struct World {
    e: Arc<Engine>,
    c: tokio_postgres::Client,
    org: i64,
    boss: i64,
    front: i64,
    scout: i64,
    kid: i64,
    mid: i64,
    leaf: i64,
}

/// Top-level `boss`; under it `front` (the primary mailbox holder), `scout` (with report `kid`) and `mid` (with
/// report `leaf`). So `scout` and `mid` are two branches, and neither has a mailbox link.
#[nolog]
async fn world() -> World {
    let url = std::env::var("ORGTREE_ORGINBOX_TEST_URL").expect("explicit synthetic fixture URL");
    let cfg: tokio_postgres::Config = url.parse().unwrap();
    assert_eq!(cfg.get_dbname(), Some("orginbox_queue_fixture"));
    assert_eq!(cfg.get_user(), Some("orginbox_queue_fixture"));
    let (mut c, connection) = cfg.connect(NoTls).await.unwrap();
    tokio::spawn(async move { let _ = connection.await; });
    c.batch_execute("DROP SCHEMA IF EXISTS ot CASCADE; DROP TABLE IF EXISTS public.ot_migrations").await.unwrap();
    crate::migrate::run(&mut c, &|_| {}).await.unwrap();
    let org: i64 = c.query_one("INSERT INTO ot.orgs(uuid,slug,name,settings) VALUES(gen_random_uuid(),'thread-a','a','{}') RETURNING id", &[]).await.unwrap().get(0);
    let mut engine = Engine::for_tests(std::path::PathBuf::from(std::env::var("ORGTREE_ORGINBOX_TEST_ROOT").expect("owned engine root")));
    let mgr = deadpool_postgres::Manager::from_config(cfg, NoTls, deadpool_postgres::ManagerConfig { recycling_method: deadpool_postgres::RecyclingMethod::Fast });
    Arc::get_mut(&mut engine).unwrap().db = deadpool_postgres::Pool::builder(mgr).max_size(4).runtime(deadpool_postgres::Runtime::Tokio1).build().unwrap();
    engine.orgs.insert(crate::orgs::provisional(org, "thread-a".into(), "thread-a".into(), "thread-a".into()));
    let agent = |name: &'static str, parent: Option<i64>| {
        let c = &c;
        async move {
            c.query_one("INSERT INTO ot.agents(org_id,name,parent_id,tier,state,born) VALUES($1,$2,$3,'sol','live','2026-12-03') RETURNING id", &[&org, &name, &parent])
                .await.unwrap().get::<_, i64>(0)
        }
    };
    let boss = agent("boss", None).await;
    let front = agent("front", Some(boss)).await;
    let scout = agent("scout", Some(boss)).await;
    let kid = agent("kid", Some(scout)).await;
    let mid = agent("mid", Some(boss)).await;
    let leaf = agent("leaf", Some(mid)).await;
    c.execute("INSERT INTO ot.audiences (org_id, grantee, grantor, reason) VALUES ($1,'front','@extern','fixture')", &[&org]).await.unwrap();
    World { e: engine, c, org, boss, front, scout, kid, mid, leaf }
}

#[nolog]
fn who(id: i64, name: &str) -> Actor {
    Actor::Agent { id, name: name.into() }
}

impl World {
    /// One call of the thread operations, as the tool makes it.
    #[nolog]
    async fn run(&self, actor: &Actor, args: Value) -> Result<Value> {
        let a: Args = serde_json::from_value(args).expect("the fields the tool takes");
        run(&self.e, self.org, actor, &a).await
    }
    /// The hub says the thread is there (its answer to a create, or its news).
    #[nolog]
    async fn known(&self, id: &str, name: &str, open: bool, rev: i64) {
        let t = HubThread { id: id.into(), with: WITH.into(), thread: name.into(), open, rev, created_by: Some(OURS.into()), created_at: None, state_by: Some(OURS.into()), state_at: None, active_at: None, peer_owner: None, picture: None };
        hub_threads::hear_news(&self.e, self.org, HUB, OURS, &[News::Is(t)], None).await.unwrap();
    }
    #[nolog]
    async fn binder(&self, name: &str) -> Option<String> {
        hub_threads::binder(&self.c, self.org, PEER, name).await.unwrap().map(|l| l.node)
    }
    #[nolog]
    async fn weak(&self, name: &str) -> Vec<String> {
        hub_threads::weak_links(&self.c, self.org, PEER, name).await.unwrap().into_iter().map(|l| l.node).collect()
    }
    /// How many mails `agent` holds whose text contains `part`.
    #[nolog]
    async fn mails(&self, agent: i64, part: &str) -> i64 {
        self.c.query_one("SELECT count(*) FROM ot.mail WHERE org_id=$1 AND recipient_agent_id=$2 AND position($3 in body) > 0", &[&self.org, &agent, &part]).await.unwrap().get(0)
    }
    /// Who holds a copy of the arrived mail with this hub id, by name, sorted.
    #[nolog]
    async fn got(&self, net_id: &str) -> Vec<String> {
        let mut names: Vec<String> = self.c.query("SELECT recipient_name FROM ot.mail WHERE org_id=$1 AND net_id=$2", &[&self.org, &net_id]).await.unwrap().iter().map(|r| r.get(0)).collect();
        names.sort();
        names
    }
}

/// Run `body` with a hub that answers each create from `answers` (taken from the end; none left: it makes the
/// thread).
#[nolog]
async fn faked<F: std::future::Future>(answers: Vec<std::result::Result<Made, String>>, body: F) -> F::Output {
    FAKE_HUB.scope(Arc::new(Mutex::new(answers)), body).await
}

#[nolog]
fn said(e: &anyhow::Error) -> String {
    format!("{e:#}")
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn create_and_bind_gives_the_thread_to_one_agent_and_tells_the_holders() {
    faked(vec![], async {
        let w = world().await;
        let out = w.run(&Actor::User, json!({"action": "create", "peer": PEER, "thread": "auth-fix", "agent": "scout"})).await.unwrap();
        assert_eq!((out["created"].clone(), out["pending"].clone(), out["binder"]["name"].clone(), out["binder"]["kind"].clone()), (json!(true), json!(false), json!("scout"), json!("agent")), "{out}");
        let link = hub_threads::binder(&w.c, w.org, PEER, "auth-fix").await.unwrap().expect("POSITIVE CONTROL: the binding is recorded");
        assert_eq!((link.node.as_str(), link.kind.as_str(), link.role.as_str(), link.pending), ("scout", "agent", "primary", false));
        assert_eq!(w.mails(w.front, "bound thread auth-fix with @net:alex.3f9c2a to agent scout").await, 1, "the mailbox holder is told, once");
        assert_eq!(w.mails(w.scout, "bound thread auth-fix with @net:alex.3f9c2a to you").await, 1, "the bound agent is told");
        assert_eq!(w.mails(w.boss, "bound thread auth-fix").await, 0, "nobody else is");
        // the link lists the thread before any hub names it; the hub's word makes it known
        let before = hub_threads::get(&w.c, w.org, PEER, "auth-fix").await.unwrap().expect("listed by its link");
        assert!(!before.known, "no hub has named it yet");
        w.known("7", "auth-fix", true, 1).await;
        let after = hub_threads::get(&w.c, w.org, PEER, "auth-fix").await.unwrap().expect("listed");
        assert!(after.known && after.open);
        assert_eq!(after.binder.as_ref().map(|b| b.node.as_str()), Some("scout"));
        assert_eq!(after.hubs, vec![HUB.to_string()]);
        // the same name again is never taken over: binding an existing thread is `grant`
        let again = w.run(&Actor::User, json!({"action": "create", "peer": PEER, "thread": "auth-fix", "agent": "kid"})).await.unwrap_err();
        assert!(said(&again).contains("grant"), "{}", said(&again));
        assert_eq!(w.binder("auth-fix").await.as_deref(), Some("scout"), "and the refused create changed nothing");
        // the audit names the create and the bind
        let ops: Vec<String> = w.c.query("SELECT op FROM ot.events WHERE org_id=$1 AND op LIKE 'thread_%' ORDER BY id", &[&w.org]).await.unwrap().iter().map(|r| r.get(0)).collect();
        assert!(ops.contains(&"thread_bind".to_string()) && ops.contains(&"thread_create".to_string()), "{ops:?}");
    })
    .await;
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_hub_that_refuses_or_has_the_name_leaves_no_link_behind() {
    faked(vec![Ok(Made::Exists), Err("the hub's limit of threads with that address is reached".into())], async {
        let w = world().await;
        // answers are taken from the end: first the refusal, then "that name exists"
        let refused = w.run(&Actor::User, json!({"action": "create", "peer": PEER, "thread": "one", "agent": "scout"})).await.unwrap_err();
        assert!(said(&refused).contains("limit"), "the hub's own words reach the caller: {}", said(&refused));
        assert_eq!(w.binder("one").await, None);
        let taken = w.run(&Actor::User, json!({"action": "create", "peer": PEER, "thread": "one", "agent": "scout"})).await.unwrap_err();
        assert!(said(&taken).contains("grant"), "{}", said(&taken));
        let left: i64 = w.c.query_one("SELECT count(*) FROM ot.hub_thread_links WHERE org_id=$1", &[&w.org]).await.unwrap().get(0);
        assert_eq!(left, 0, "no pending link outlives a create that did not happen");
        // POSITIVE CONTROL: with a hub that makes it, the same call binds
        w.run(&Actor::User, json!({"action": "create", "peer": PEER, "thread": "one", "agent": "scout"})).await.unwrap();
        assert_eq!(w.binder("one").await.as_deref(), Some("scout"));
    })
    .await;
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn who_may_create_and_bind() {
    faked(vec![], async {
        let w = world().await;
        let (boss, front, scout, mid, leaf) = (who(w.boss, "boss"), who(w.front, "front"), who(w.scout, "scout"), who(w.mid, "mid"), who(w.leaf, "leaf"));
        // a thread nobody is bound to: a top-level agent, a primary holder, the user; nobody else
        for (actor, name) in [(&scout, "free-a"), (&mid, "free-b"), (&leaf, "free-c")] {
            let e = w.run(actor, json!({"action": "create", "peer": PEER, "thread": name})).await.unwrap_err();
            assert!(said(&e).contains("without binding anyone"), "{name}: {}", said(&e));
        }
        for (actor, name) in [(&boss, "free-top"), (&front, "free-holder"), (&Actor::User, "free-user")] {
            let out = w.run(actor, json!({"action": "create", "peer": PEER, "thread": name})).await.unwrap();
            assert_eq!((out["created"].clone(), out["binder"].clone()), (json!(true), Value::Null), "{name}: {out}");
        }
        // a weak link is no binder: a create with only a weak link is still an unbound thread, so it takes the
        // same right (review 2026-12-04, OT-1), also for a superior of the linked agent
        let e = w.run(&scout, json!({"action": "create", "peer": PEER, "thread": "weak-only", "agent": "kid", "role": "weak"})).await.unwrap_err();
        assert!(said(&e).contains("without binding anyone"), "{}", said(&e));
        assert_eq!((w.binder("weak-only").await, w.weak("weak-only").await), (None, vec![]), "nothing is left of it");
        let out = w.run(&boss, json!({"action": "create", "peer": PEER, "thread": "weak-top", "agent": "kid", "role": "weak"})).await.unwrap();
        assert_eq!((out["created"].clone(), w.binder("weak-top").await, w.weak("weak-top").await), (json!(true), None, vec!["kid".to_string()]), "POSITIVE CONTROL, who may create an unbound thread: {out}");
        // binding: any superior of the agent, a primary holder, a top-level agent, the user
        assert!(w.run(&scout, json!({"action": "create", "peer": PEER, "thread": "own-report", "agent": "kid"})).await.is_ok(), "a superior binds its report, with no mailbox link of its own");
        assert!(w.run(&front, json!({"action": "create", "peer": PEER, "thread": "by-holder", "agent": "leaf"})).await.is_ok(), "a primary holder binds anyone");
        assert!(w.run(&boss, json!({"action": "create", "peer": PEER, "thread": "by-top", "agent": "leaf"})).await.is_ok(), "a top-level agent binds anyone");
        // not: another branch's agent, one's own superior, oneself
        for (actor, name, target) in [(&scout, "other-branch", "leaf"), (&leaf, "upwards", "mid"), (&leaf, "itself", "leaf")] {
            let e = w.run(actor, json!({"action": "create", "peer": PEER, "thread": name, "agent": target})).await.unwrap_err();
            assert_eq!(w.binder(name).await, None, "{name}: refused ({})", said(&e));
        }
        // an unknown node, a project named as an agent, a malformed name, a peer that is no hub address
        assert!(w.run(&Actor::User, json!({"action": "create", "peer": PEER, "thread": "x", "agent": "nobody"})).await.is_err());
        assert!(w.run(&Actor::User, json!({"action": "create", "peer": PEER, "thread": "Not A Name"})).await.is_err());
        assert!(w.run(&Actor::User, json!({"action": "create", "peer": "@org:elsewhere", "thread": "x"})).await.is_err());
    })
    .await;
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn grant_binds_an_existing_thread_moves_it_and_revoke_unbinds() {
    faked(vec![], async {
        let w = world().await;
        let (boss, mid, leaf) = (who(w.boss, "boss"), who(w.mid, "mid"), who(w.leaf, "leaf"));
        w.run(&Actor::User, json!({"action": "create", "peer": PEER, "thread": "ops"})).await.unwrap();
        w.known("3", "ops", true, 1).await;
        let g = w.run(&boss, json!({"action": "grant", "peer": PEER, "thread": "ops", "agent": "scout"})).await.unwrap();
        assert_eq!((g["granted"].clone(), g["role"].clone(), g["node"].clone()), (json!(true), json!("primary"), json!("scout")), "{g}");
        assert_eq!(w.binder("ops").await.as_deref(), Some("scout"));
        // the same grant again changes nothing and says so
        let same = w.run(&boss, json!({"action": "grant", "peer": PEER, "thread": "ops", "agent": "scout"})).await.unwrap();
        assert_eq!((same["granted"].clone(), same["already"].clone()), (json!(false), json!(true)), "{same}");
        // the binder is never also a weak link: nothing converts silently
        assert!(w.run(&boss, json!({"action": "grant", "peer": PEER, "thread": "ops", "agent": "scout", "role": "weak"})).await.is_err());
        // moving needs the right over both binders: `mid` has it over `leaf`, not over `scout`
        let e = w.run(&mid, json!({"action": "grant", "peer": PEER, "thread": "ops", "agent": "leaf"})).await.unwrap_err();
        assert_eq!(w.binder("ops").await.as_deref(), Some("scout"), "a manager cannot take another branch's thread: {}", said(&e));
        let moved = w.run(&boss, json!({"action": "grant", "peer": PEER, "thread": "ops", "agent": "leaf"})).await.unwrap();
        assert_eq!((moved["granted"].clone(), moved["node"].clone(), moved["replaced"]["name"].clone()), (json!(true), json!("leaf"), json!("scout")), "{moved}");
        assert_eq!(w.binder("ops").await.as_deref(), Some("leaf"));
        assert_eq!(w.mails(w.scout, "moved thread ops").await, 1, "the former binder is told");
        assert_eq!(w.mails(w.front, "bound thread ops").await, 2, "the holder hears of the bind and of the move");
        // the bound agent may give its own binding back; later mail goes to the holders
        let r = w.run(&leaf, json!({"action": "revoke", "peer": PEER, "thread": "ops", "agent": "leaf"})).await.unwrap();
        assert_eq!((r["revoked"].clone(), r["role"].clone()), (json!(true), json!("primary")), "{r}");
        assert_eq!(w.binder("ops").await, None);
        // a thread no hub has named cannot be granted: there is nothing to bind
        assert!(w.run(&boss, json!({"action": "grant", "peer": PEER, "thread": "never-made", "agent": "scout"})).await.is_err());
    })
    .await;
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn weak_thread_links() {
    faked(vec![], async {
        let w = world().await;
        let (scout, kid, mid) = (who(w.scout, "scout"), who(w.kid, "kid"), who(w.mid, "mid"));
        let project: i64 = w.c.query_one("INSERT INTO ot.agents(org_id,name,kind,tier,state,scope,born) VALUES($1,'intake','project','project','live','{}','2026-12-03') RETURNING id", &[&w.org]).await.unwrap().get(0);
        w.run(&Actor::User, json!({"action": "create", "peer": PEER, "thread": "notes"})).await.unwrap();
        w.known("4", "notes", true, 1).await;
        // on a thread nobody is bound to: anyone who may bind that agent
        assert!(w.run(&mid, json!({"action": "grant", "peer": PEER, "thread": "notes", "agent": "kid", "role": "weak"})).await.is_err(), "another branch's agent");
        let g = w.run(&scout, json!({"action": "grant", "peer": PEER, "thread": "notes", "agent": "kid", "role": "weak"})).await.unwrap();
        assert_eq!((g["granted"].clone(), g["role"].clone()), (json!(true), json!("weak")), "{g}");
        assert_eq!(w.weak("notes").await, vec!["kid"]);
        assert_eq!(w.binder("notes").await, None, "a weak link binds nobody");
        assert_eq!(w.mails(w.front, "gave kid a weak link to thread notes").await, 1, "the holders are told");
        // a project is never a weak link
        assert!(project > 0);
        let e = w.run(&Actor::User, json!({"action": "grant", "peer": PEER, "thread": "notes", "project": "intake", "role": "weak"})).await.unwrap_err();
        assert!(said(&e).contains("project"), "{}", said(&e));
        // a weak-link agent cannot be made the binder on top of it
        assert!(w.run(&Actor::User, json!({"action": "grant", "peer": PEER, "thread": "notes", "agent": "kid"})).await.is_err());
        // on a bound thread the grantor needs the right over the binder too
        w.run(&Actor::User, json!({"action": "grant", "peer": PEER, "thread": "notes", "agent": "leaf"})).await.unwrap();
        assert!(w.run(&scout, json!({"action": "grant", "peer": PEER, "thread": "notes", "agent": "scout", "role": "weak"})).await.is_err(), "no right over the binder `leaf`");
        // a project binds as the binder
        let p = w.run(&Actor::User, json!({"action": "create", "peer": PEER, "thread": "front-door", "project": "intake"})).await.unwrap();
        assert_eq!(p["binder"]["kind"], json!("project"), "{p}");
        // the weak-link agent gives its own link back
        let r = w.run(&kid, json!({"action": "revoke", "peer": PEER, "thread": "notes", "agent": "kid", "role": "weak"})).await.unwrap();
        assert_eq!(r["revoked"], json!(true), "{r}");
        assert!(w.weak("notes").await.is_empty());
    })
    .await;
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_request_goes_to_the_nearest_agent_that_may_grant_it() {
    faked(vec![], async {
        let w = world().await;
        let (scout, kid) = (who(w.scout, "scout"), who(w.kid, "kid"));
        w.run(&Actor::User, json!({"action": "create", "peer": PEER, "thread": "release"})).await.unwrap();
        w.known("5", "release", true, 1).await;
        let asked = w.run(&kid, json!({"action": "request", "peer": PEER, "thread": "release", "role": "weak", "reason": "I wrote the changelog"})).await.unwrap();
        assert_eq!((asked["requested"].clone(), asked["status"].clone()), (json!(true), json!("pending")), "{asked}");
        assert!(asked.get("decider").is_none() && !asked.to_string().contains("scout"), "asking reveals nothing of who decides: {asked}");
        assert!(w.weak("release").await.is_empty(), "asking gives nothing");
        let pending = requests_json(&w.c, w.org, None).await.unwrap();
        assert_eq!(pending.len(), 1, "{pending:?}");
        assert_eq!((pending[0]["node"].clone(), pending[0]["role"].clone(), pending[0]["decider"].clone()), (json!("kid"), json!("weak"), json!("scout")), "its superior may make exactly that grant: {pending:?}");
        // a denial settles it and gives nothing
        let denied = w.run(&scout, json!({"action": "deny", "peer": PEER, "thread": "release", "agent": "kid", "role": "weak", "reason": "not now"})).await.unwrap();
        assert_eq!(denied["denied"], json!(true), "{denied}");
        assert!(requests_json(&w.c, w.org, None).await.unwrap().is_empty());
        assert!(w.weak("release").await.is_empty());
        // asked again, the matching grant settles it and the link stands
        w.run(&kid, json!({"action": "request", "peer": PEER, "thread": "release", "role": "weak", "reason": "again"})).await.unwrap();
        w.run(&scout, json!({"action": "grant", "peer": PEER, "thread": "release", "agent": "kid", "role": "weak"})).await.unwrap();
        assert_eq!(w.weak("release").await, vec!["kid"]);
        assert!(requests_json(&w.c, w.org, None).await.unwrap().is_empty(), "the grant settled the request");
        let outcomes: Vec<String> = w.c.query("SELECT outcome FROM ot.hub_thread_requests WHERE org_id=$1 ORDER BY id", &[&w.org]).await.unwrap().iter().map(|r| r.get(0)).collect();
        assert_eq!(outcomes, vec!["denied", "granted"]);
        // a request nobody below the user can grant falls to the user
        let top = who(w.boss, "boss");
        let own = w.run(&top, json!({"action": "request", "peer": PEER, "thread": "release", "role": "primary", "reason": "mine"})).await;
        assert!(own.is_err(), "a top-level agent is told to make the grant itself");
    })
    .await;
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn close_and_reopen_are_for_those_who_manage_the_thread() {
    faked(vec![], async {
        let w = world().await;
        let (scout, kid, leaf) = (who(w.scout, "scout"), who(w.kid, "kid"), who(w.leaf, "leaf"));
        w.run(&Actor::User, json!({"action": "create", "peer": PEER, "thread": "billing", "agent": "kid"})).await.unwrap();
        w.known("6", "billing", true, 1).await;
        // a stranger, and a weak link, learn nothing and change nothing
        assert!(w.run(&leaf, json!({"action": "close", "peer": PEER, "thread": "billing"})).await.is_err());
        // the bound agent closes; the catalog follows the hub's word
        let closed = w.run(&kid, json!({"action": "close", "peer": PEER, "thread": "billing"})).await.unwrap();
        assert_eq!((closed["changed"].clone(), closed["open"].clone()), (json!(true), json!(false)), "{closed}");
        w.known("6", "billing", false, 2).await;
        let view = hub_threads::get(&w.c, w.org, PEER, "billing").await.unwrap().expect("still listed: it has a link");
        assert!(!view.open && view.known);
        assert_eq!(w.binder("billing").await.as_deref(), Some("kid"), "closing ends no link");
        let again = w.run(&kid, json!({"action": "close", "peer": PEER, "thread": "billing"})).await.unwrap();
        assert_eq!(again["changed"], json!(false), "already closed: {again}");
        // whoever may bind the binder reopens
        let open = w.run(&scout, json!({"action": "reopen", "peer": PEER, "thread": "billing"})).await.unwrap();
        assert_eq!((open["changed"].clone(), open["open"].clone()), (json!(true), json!(true)), "{open}");
        // a thread no hub knows cannot be closed
        assert!(w.run(&Actor::User, json!({"action": "close", "peer": PEER, "thread": "no-such"})).await.is_err());
    })
    .await;
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn links_end_with_the_thread_and_with_the_node() {
    faked(vec![], async {
        let mut w = world().await;
        w.run(&Actor::User, json!({"action": "create", "peer": PEER, "thread": "gone-soon", "agent": "kid"})).await.unwrap();
        w.known("8", "gone-soon", true, 1).await;
        w.run(&Actor::User, json!({"action": "grant", "peer": PEER, "thread": "gone-soon", "agent": "leaf", "role": "weak"})).await.unwrap();
        assert_eq!((w.binder("gone-soon").await.as_deref(), w.weak("gone-soon").await), (Some("kid"), vec!["leaf".to_string()]), "POSITIVE CONTROL");
        // the hub removed the thread: its links end and the holders are told
        hub_threads::hear_news(&w.e, w.org, HUB, OURS, &[News::Gone { id: "8".into(), with: WITH.into(), thread: "gone-soon".into() }], None).await.unwrap();
        assert_eq!((w.binder("gone-soon").await, w.weak("gone-soon").await), (None, Vec::<String>::new()));
        assert!(hub_threads::get(&w.c, w.org, PEER, "gone-soon").await.unwrap().is_none(), "nothing is left to list");
        // a thread made later under the same name gets no old link back
        w.known("9", "gone-soon", true, 1).await;
        assert_eq!(w.binder("gone-soon").await, None);
        // a node that goes takes its links with it
        w.run(&Actor::User, json!({"action": "grant", "peer": PEER, "thread": "gone-soon", "agent": "kid"})).await.unwrap();
        assert_eq!(w.binder("gone-soon").await.as_deref(), Some("kid"), "POSITIVE CONTROL");
        let kid = w.kid;
        let org = w.org;
        let tx = w.c.transaction().await.unwrap();
        nodes_gone(&tx, org, &[kid], "retired").await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(w.binder("gone-soon").await, None);
    })
    .await;
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_closed_mailbox_binds_nothing_but_still_lets_go() {
    faked(vec![], async {
        let w = world().await;
        w.run(&Actor::User, json!({"action": "create", "peer": PEER, "thread": "held", "agent": "kid"})).await.unwrap();
        w.known("10", "held", true, 1).await;
        w.c.execute("UPDATE ot.orgs SET settings = settings || '{\"org_inbox_enabled\": false}'::jsonb WHERE id=$1", &[&w.org]).await.unwrap();
        assert!(w.run(&Actor::User, json!({"action": "create", "peer": PEER, "thread": "later", "agent": "scout"})).await.is_err());
        assert!(w.run(&Actor::User, json!({"action": "grant", "peer": PEER, "thread": "held", "agent": "scout"})).await.is_err());
        assert_eq!(w.binder("held").await.as_deref(), Some("kid"));
        let r = w.run(&Actor::User, json!({"action": "revoke", "peer": PEER, "thread": "held", "agent": "kid"})).await.unwrap();
        assert_eq!(r["revoked"], json!(true), "removing a link is always allowed: {r}");
        assert_eq!(w.binder("held").await, None);
    })
    .await;
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn list_shows_an_agent_only_the_threads_it_is_linked_to() {
    faked(vec![], async {
        let w = world().await;
        let (boss, scout, leaf) = (who(w.boss, "boss"), who(w.scout, "scout"), who(w.leaf, "leaf"));
        w.run(&Actor::User, json!({"action": "create", "peer": PEER, "thread": "for-kid", "agent": "kid"})).await.unwrap();
        w.known("11", "for-kid", true, 1).await;
        w.run(&Actor::User, json!({"action": "create", "peer": PEER, "thread": "for-leaf", "agent": "leaf"})).await.unwrap();
        w.known("12", "for-leaf", true, 1).await;
        let names = |v: &Value| -> Vec<String> { v["threads"].as_array().map(|a| a.iter().filter_map(|t| t["name"].as_str().map(str::to_string)).collect()).unwrap_or_default() };
        let all = w.run(&boss, json!({"action": "list"})).await.unwrap();
        assert_eq!(names(&all), vec!["for-kid", "for-leaf"], "a top-level agent sees every thread: {all}");
        let mine = w.run(&leaf, json!({"action": "list"})).await.unwrap();
        assert_eq!(names(&mine), vec!["for-leaf"], "an agent sees its own: {mine}");
        let below = w.run(&scout, json!({"action": "list"})).await.unwrap();
        assert_eq!(names(&below), vec!["for-kid"], "and those of the nodes below it: {below}");
        assert!(!below.to_string().contains("for-leaf"), "listing reveals no other branch's thread");
        // the desktop's feed has every open or linked thread, with the requests and the presets beside it
        let fed = feed(&w.c, w.org, false).await.unwrap();
        assert_eq!(names(&fed), vec!["for-kid", "for-leaf"], "{fed}");
        assert!(fed["thread_requests"].is_array() && fed["thread_presets"].is_array(), "{fed}");
    })
    .await;
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn mail_of_a_bound_thread_goes_to_its_binder_alone() {
    faked(vec![], async {
        let w = world().await;
        w.run(&Actor::User, json!({"action": "create", "peer": PEER, "thread": "auth-fix", "agent": "kid"})).await.unwrap();
        w.known("13", "auth-fix", true, 1).await;
        // POSITIVE CONTROL: mail in no thread goes to the mailbox holder
        assert!(crate::domain::orginbox::deliver_inbound_in(&w.e, w.org, PEER, "plain hello", vec![], "in-main", HUB, &[], None).await.unwrap());
        assert_eq!(w.got("in-main").await, vec!["front"], "POSITIVE CONTROL: the main conversation is the mailbox's");
        // mail in the bound thread: its agent, and no holder gets a copy
        assert!(crate::domain::orginbox::deliver_inbound_in(&w.e, w.org, PEER, "about the fix", vec![], "in-thread", HUB, &[], Some("auth-fix")).await.unwrap());
        assert_eq!(w.got("in-thread").await, vec!["kid"]);
        let kept: Option<String> = w.c.query_one("SELECT hub_thread FROM ot.org_inbox WHERE org_id=$1 AND net_id='in-thread'", &[&w.org]).await.unwrap().get(0);
        assert_eq!(kept.as_deref(), Some("auth-fix"), "the row keeps its thread");
        // a thread nobody is bound to is bound by its first mail, to the mailbox's holder, and still says its
        // thread (USER 2026-12-04 m3f1af8bc29a9; before, it routed as the mailbox does and stayed unbound)
        w.run(&Actor::User, json!({"action": "create", "peer": PEER, "thread": "loose"})).await.unwrap();
        w.known("14", "loose", true, 1).await;
        assert!(crate::domain::orginbox::deliver_inbound_in(&w.e, w.org, PEER, "anyone?", vec![], "in-loose", HUB, &[], Some("loose")).await.unwrap());
        assert_eq!(w.got("in-loose").await, vec!["front"]);
        assert_eq!(w.binder("loose").await.as_deref(), Some("front"));
        // another contact's thread of the same name is another thread
        assert!(crate::domain::orginbox::deliver_inbound_in(&w.e, w.org, "@net:bob.1", "same name", vec![], "in-other", HUB, &[], Some("auth-fix")).await.unwrap());
        assert_eq!(w.got("in-other").await, vec!["front"], "a binding is for one contact's thread");
        // unbound again: the next mail binds it anew, to the mailbox's holder (kid read its mail first: an unread
        // copy would go on to the next binder at once, `a_rebind_hands_the_old_binders_undelivered_mail_...`)
        w.c.execute("UPDATE ot.mail SET state='delivered', delivered_at=now() WHERE org_id=$1 AND recipient_agent_id=$2 AND net_id='in-thread'", &[&w.org, &w.kid]).await.unwrap();
        w.run(&Actor::User, json!({"action": "revoke", "peer": PEER, "thread": "auth-fix", "agent": "kid"})).await.unwrap();
        assert_eq!(w.binder("auth-fix").await, None, "POSITIVE CONTROL: the revoke left it without a binder");
        assert!(crate::domain::orginbox::deliver_inbound_in(&w.e, w.org, PEER, "still there?", vec![], "in-after", HUB, &[], Some("auth-fix")).await.unwrap());
        assert_eq!(w.got("in-after").await, vec!["front"]);
        assert_eq!(w.binder("auth-fix").await.as_deref(), Some("front"));
    })
    .await;
}

/// USER 2026-12-04 m3f1af8bc29a9: "you should not have been able to reply to this thread without a binder; all
/// active threads that are ready to message need a binder to exist (and thus a node on the canvas). when sending
/// the first message in an unbound thread it locates and binds to a new recipient (prioritizing the primary
/// mailbox link if it exists, then the first weak link, then the first eligible top level agent, like a newly
/// claimed primary inbox audience)". Nobody on the org's side writes in a thread without a binder; the contact's
/// first mail binds it, in that order; a node with a weak link to the thread is never made its binder.
#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn the_first_mail_in_an_unbound_thread_binds_it_and_nobody_writes_there_before() {
    faked(vec![], async {
        let w = world().await;
        let make = |id: &'static str, name: &'static str| {
            let w = &w;
            async move {
                w.run(&Actor::User, json!({"action": "create", "peer": PEER, "thread": name})).await.unwrap();
                w.known(id, name, true, 1).await;
                assert_eq!(w.binder(name).await, None, "POSITIVE CONTROL: {name} is created without a binder");
            }
        };
        let arrive = |net_id: &'static str, name: &'static str| {
            let w = &w;
            async move { assert!(crate::domain::orginbox::deliver_inbound_in(&w.e, w.org, PEER, "hello", vec![], net_id, HUB, &[], Some(name)).await.unwrap()) }
        };
        // what the send path decides for an agent that names the thread
        let write = |id: i64, name: &'static str, thread: &'static str| {
            let w = &w;
            async move {
                let mut out = crate::domain::mail::Outgoing::new(crate::domain::mail::From::Agent { id, name: name.into(), generation: 1 }, PEER, "hi");
                out.thread = Some(thread.into());
                let t = hub_threads::thread_of_send(&w.e, w.org, &out, &format!("net:{WITH}")).await.unwrap().expect("the send names a thread");
                hub_threads::plan_send(&w.e, w.org, (id, name), &t, None, false).await.map(|_| ())
            }
        };
        let user_writes = |thread: &'static str| {
            let w = &w;
            async move {
                let mut out = crate::domain::mail::Outgoing::new(crate::domain::mail::From::User, PEER, "hi");
                out.thread = Some(thread.into());
                let t = hub_threads::thread_of_send(&w.e, w.org, &out, &format!("net:{WITH}")).await.unwrap().expect("the send names a thread");
                hub_threads::plan_free(&w.e, w.org, &t).await.map(|_| ())
            }
        };

        // 1. nobody writes in a thread without a binder: the holder, a top-level agent, the user
        make("21", "loose").await;
        for (id, name) in [(w.front, "front"), (w.boss, "boss")] {
            let e = write(id, name, "loose").await.expect_err("a send into a thread without a binder is refused");
            assert!(said(&e).contains("has no binder") && said(&e).contains("action=grant"), "{name}: {}", said(&e));
        }
        let e = user_writes("loose").await.expect_err("a send with no agent behind it too (the engine's own)");
        assert!(said(&e).contains("has no binder"), "{}", said(&e));

        // 2. the contact's first mail binds it to the mailbox's holder, who gets the mail and one note
        arrive("in-first", "loose").await;
        assert_eq!(w.binder("loose").await.as_deref(), Some("front"), "the primary mailbox link comes first");
        assert_eq!(w.got("in-first").await, vec!["front"]);
        assert_eq!(w.mails(w.front, "had no binder when mail arrived").await, 1, "one note, not the holders' and the binder's");
        let by: String = w.c.query_one("SELECT granted_by FROM ot.hub_thread_links WHERE org_id=$1 AND name='loose' AND ended_at IS NULL", &[&w.org]).await.unwrap().get(0);
        assert_eq!(by, "@system");
        let audited: i64 = w.c.query_one("SELECT count(*) FROM ot.events WHERE org_id=$1 AND op='thread_bind' AND detail->>'auto'='first mail' AND detail->>'thread'='loose'", &[&w.org]).await.unwrap().get(0);
        assert_eq!(audited, 1);
        // now it has a binder: the holder and a top-level agent may write, by the rights they always had
        write(w.front, "front", "loose").await.expect("POSITIVE CONTROL: the binder writes in its thread");
        write(w.boss, "boss", "loose").await.expect("a top-level agent writes in a bound thread");
        user_writes("loose").await.expect("and a send with no agent behind it");
        // more mail binds nothing again
        arrive("in-second", "loose").await;
        assert_eq!((w.binder("loose").await.as_deref(), w.mails(w.front, "had no binder when mail arrived").await), (Some("front"), 1));

        // 3. no holder: the agent with a weak link to the mailbox
        w.c.execute("UPDATE ot.audiences SET revoked_at = now() WHERE org_id=$1 AND grantor='@extern'", &[&w.org]).await.unwrap();
        w.c.execute("INSERT INTO ot.audiences (org_id, grantee, grantor, reason) VALUES ($1,'scout','@extern-weak','fixture')", &[&w.org]).await.unwrap();
        make("22", "for-weak").await;
        arrive("in-weak", "for-weak").await;
        assert_eq!(w.binder("for-weak").await.as_deref(), Some("scout"), "then the first weak link to the mailbox");
        assert_eq!(w.got("in-weak").await, vec!["scout"]);
        assert_eq!(w.mails(w.scout, "bound to you").await, 1, "the binder is told why it got the thread");

        // 4. no holder and no weak link: the first top-level agent
        w.c.execute("UPDATE ot.audiences SET revoked_at = now() WHERE org_id=$1 AND grantor='@extern-weak'", &[&w.org]).await.unwrap();
        make("23", "for-top").await;
        arrive("in-top", "for-top").await;
        assert_eq!(w.binder("for-top").await.as_deref(), Some("boss"), "then the first top-level agent");
        assert_eq!(w.got("in-top").await, vec!["boss"]);

        // 5. a node with a weak link to the thread is never made its binder: with nobody else, it stays unbound
        w.run(&Actor::User, json!({"action": "create", "peer": PEER, "thread": "weak-only", "agent": "boss", "role": "weak"})).await.unwrap();
        w.known("24", "weak-only", true, 1).await;
        assert_eq!(w.weak("weak-only").await, vec!["boss".to_string()], "POSITIVE CONTROL: the weak link stands");
        arrive("in-weak-only", "weak-only").await;
        assert_eq!(w.binder("weak-only").await, None);

        // 6. mail naming a thread no hub has told the org of binds nothing
        arrive("in-unknown", "never-made").await;
        assert_eq!(w.binder("never-made").await, None);
    })
    .await;
}

/// Review 2026-12-04 (@threads-astra, High): the first mail of an unbound thread that arrives during Org Do not
/// disturb is kept back, and a holder's pull could then take it, mark it read and so keep it from ever being
/// routed: the thread stayed without a binder and nobody could answer in it. The thread is bound when the mail
/// ARRIVES; the held row is then its binder's alone to pull, the binder may answer, and the end of Do not disturb
/// hands it to the binder.
#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn first_mail_during_org_do_not_disturb_binds_its_thread_on_arrival() {
    faked(vec![], async {
        let w = world().await;
        w.run(&Actor::User, json!({"action": "create", "peer": PEER, "thread": "quiet"})).await.unwrap();
        w.known("31", "quiet", true, 1).await;
        assert_eq!(w.binder("quiet").await, None, "POSITIVE CONTROL: created without a binder");
        w.c.execute("UPDATE ot.orgs SET settings = settings || '{\"org_inbox_mode\":\"dnd\"}' WHERE id=$1", &[&w.org]).await.unwrap();
        assert!(crate::domain::orginbox::deliver_inbound_in(&w.e, w.org, PEER, "are you there?", vec![], "in-dnd", HUB, &[], Some("quiet")).await.unwrap());
        // kept back: nobody has a copy, and the row waits
        assert_eq!(w.got("in-dnd").await, Vec::<String>::new(), "POSITIVE CONTROL: Do not disturb delivers nothing");
        let row: Value = w.c.query_one("SELECT to_jsonb(i) FROM ot.org_inbox i WHERE org_id=$1 AND net_id='in-dnd'", &[&w.org]).await.unwrap().get(0);
        assert_eq!(row["dnd_held"], json!(true), "POSITIVE CONTROL: the row is held");
        // but the thread has its binder already
        assert_eq!(w.binder("quiet").await.as_deref(), Some("front"), "bound on arrival, not when Do not disturb ends");
        // the held row is the binder's to pull, and nobody else's
        {
            let mut c = w.e.db.get().await.unwrap();
            let tx = c.transaction().await.unwrap();
            assert!(crate::domain::orginbox::jobs::pullable(&tx, w.org, &row, "front", true).await.unwrap(), "the binder may pull its thread's held mail");
            assert!(crate::domain::orginbox::jobs::pullable(&tx, w.org, &row, "front", false).await.unwrap(), "by its binding alone, without the mailbox");
            assert!(!crate::domain::orginbox::jobs::pullable(&tx, w.org, &row, "boss", true).await.unwrap(), "a top-level agent that is not the binder may not");
        }
        // and the binder may answer in the thread
        let mut out = crate::domain::mail::Outgoing::new(crate::domain::mail::From::Agent { id: w.front, name: "front".into(), generation: 1 }, PEER, "yes");
        out.thread = Some("quiet".into());
        let t = hub_threads::thread_of_send(&w.e, w.org, &out, &format!("net:{WITH}")).await.unwrap().expect("the send names a thread");
        hub_threads::plan_send(&w.e, w.org, (w.front, "front"), &t, None, false).await.expect("the binder answers in its thread");
        // the end of Do not disturb hands the row to the binder
        w.c.execute("UPDATE ot.orgs SET settings = settings || '{\"org_inbox_mode\":\"normal\"}' WHERE id=$1", &[&w.org]).await.unwrap();
        crate::domain::orginbox::release_page(&w.e, w.org).await.unwrap();
        assert_eq!(w.got("in-dnd").await, vec!["front"]);
        assert_eq!(w.mails(w.front, "had no binder when mail arrived").await, 1, "bound once");
    })
    .await;
}

/// Review 2026-12-04 (@threads-astra, High): mail of a thread that was removed, handled only later, must not bind
/// the thread that took its name, nor be delivered into it. The row records the thread it came in (`thread_refs`).
#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn old_mail_of_a_removed_thread_neither_binds_nor_enters_the_thread_that_took_its_name() {
    faked(vec![], async {
        let w = world().await;
        // the thread that has the name today is hub id 41; nobody is bound to it
        w.run(&Actor::User, json!({"action": "create", "peer": PEER, "thread": "again"})).await.unwrap();
        w.known("41", "again", true, 1).await;
        assert_eq!(w.binder("again").await, None, "POSITIVE CONTROL: no binder yet");
        let waiting = |uid: &'static str, id: &'static str| {
            let w = &w;
            async move {
                w.c.execute(
                    "INSERT INTO ot.org_inbox (uid, org_id, dir, peer, body, net_id, hub, hub_thread, thread_refs) VALUES ($1, $2, 'in', $3, 'x', $1, $4, 'again', $5)",
                    &[&uid, &w.org, &PEER, &HUB, &json!({ HUB: id })],
                )
                .await
                .unwrap();
            }
        };
        // a waiting row of the thread that had the name BEFORE (hub id 40), released now
        waiting("old-row", "40").await;
        crate::domain::orginbox::release_page(&w.e, w.org).await.unwrap();
        assert_eq!(w.binder("again").await, None, "old mail does not bind the thread that took the name");
        assert_eq!(w.got("old-row").await, vec!["front"], "it goes as the mailbox's mail does, to the holder");
        assert_eq!(w.mails(w.front, "had no binder when mail arrived").await, 0);
        // bound to somebody else now: old mail still does not go to that binder
        w.run(&Actor::User, json!({"action": "grant", "peer": PEER, "thread": "again", "agent": "kid"})).await.unwrap();
        waiting("old-row-2", "40").await;
        crate::domain::orginbox::release_page(&w.e, w.org).await.unwrap();
        assert_eq!(w.got("old-row-2").await, vec!["front"], "nor is it delivered into the replacement's binder");
        // Held under Do not disturb, the old row is the mailbox's to pull and never the replacement's binder's: by
        // the pull's own rule, and by the condition its list and pull choose rows with
        w.c.execute("UPDATE ot.orgs SET settings = settings || '{\"org_inbox_mode\":\"dnd\"}' WHERE id=$1", &[&w.org]).await.unwrap();
        w.c.execute(
            "INSERT INTO ot.org_inbox (uid, org_id, dir, peer, body, net_id, hub, hub_thread, thread_refs, dnd_held) VALUES ('old-held', $1, 'in', $2, 'x', 'old-held', $3, 'again', $4, true),
                                                                                                           ('new-held', $1, 'in', $2, 'x', 'new-held', $3, 'again', $5, true),
                                                                                                           ('bare-held', $1, 'in', $2, 'x', 'bare-held', $3, 'again', NULL, true)",
            &[&w.org, &PEER, &HUB, &json!({ HUB: "40" }), &json!({ HUB: "41" })],
        )
        .await
        .unwrap();
        {
            let mut c = w.e.db.get().await.unwrap();
            let tx = c.transaction().await.unwrap();
            let held = |uid: &'static str| {
                let tx = &tx;
                let org = w.org;
                async move { tx.query_one("SELECT to_jsonb(i) FROM ot.org_inbox i WHERE org_id=$1 AND uid=$2", &[&org, &uid]).await.unwrap().get::<_, Value>(0) }
            };
            let (old, new, bare) = (held("old-held").await, held("new-held").await, held("bare-held").await);
            let pull = crate::domain::orginbox::jobs::pullable;
            assert!(pull(&tx, w.org, &new, "kid", false).await.unwrap(), "POSITIVE CONTROL: the binder pulls its thread's held mail");
            assert!(!pull(&tx, w.org, &new, "front", true).await.unwrap(), "POSITIVE CONTROL: the holder does not pull a bound thread's mail");
            assert!(!pull(&tx, w.org, &old, "kid", false).await.unwrap(), "the replacement's binder is never offered the old thread's mail");
            assert!(pull(&tx, w.org, &old, "front", true).await.unwrap(), "it is the mailbox's: the holder may pull it");
            assert!(!pull(&tx, w.org, &bare, "kid", false).await.unwrap(), "a row with no recorded thread is not the binder's on its name alone");
            assert!(pull(&tx, w.org, &bare, "front", true).await.unwrap(), "it stays the mailbox's, as history");
            // the SQL condition says the same of the three rows
            let todays: Vec<String> = tx
                .query(&format!("SELECT i.uid FROM ot.org_inbox i WHERE i.org_id=$1 AND i.dnd_held AND {} ORDER BY i.uid", hub_threads::ROW_IN_TODAYS_THREAD), &[&w.org])
                .await
                .unwrap()
                .iter()
                .map(|r| r.get(0))
                .collect();
            assert_eq!(todays, vec!["new-held".to_string()], "only the row that came in today's thread is that thread's");
        }
        w.c.execute("DELETE FROM ot.org_inbox WHERE org_id=$1 AND uid IN ('old-held','new-held','bare-held')", &[&w.org]).await.unwrap();
        w.c.execute("UPDATE ot.orgs SET settings = settings || '{\"org_inbox_mode\":\"normal\"}' WHERE id=$1", &[&w.org]).await.unwrap();
        // POSITIVE CONTROL: mail of today's thread goes to its binder
        waiting("new-row", "41").await;
        crate::domain::orginbox::release_page(&w.e, w.org).await.unwrap();
        assert_eq!(w.got("new-row").await, vec!["kid"]);
        // and with no binder, mail of today's thread binds it
        w.run(&Actor::User, json!({"action": "revoke", "peer": PEER, "thread": "again", "agent": "kid"})).await.unwrap();
        waiting("new-row-2", "41").await;
        crate::domain::orginbox::release_page(&w.e, w.org).await.unwrap();
        assert_eq!(w.binder("again").await.as_deref(), Some("front"), "POSITIVE CONTROL: today's mail binds");
    })
    .await;
}

/// Review 2026-12-04 (@threads-astra, Medium): thread mail that arrived when nobody could be bound (no mailbox
/// holder, no weak mailbox link, no top-level agent) waits; once a top-level agent is there, the release pass binds
/// the thread to it and hands the mail over. Plain waiting mail of the main conversation still waits for a holder.
#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn waiting_thread_mail_is_bound_and_handed_over_once_somebody_can_be_bound() {
    faked(vec![], async {
        let w = world().await;
        w.run(&Actor::User, json!({"action": "create", "peer": PEER, "thread": "stranded"})).await.unwrap();
        w.known("51", "stranded", true, 1).await;
        // nobody is left: no mailbox holder, and no live agent at all
        w.c.execute("UPDATE ot.audiences SET revoked_at = now() WHERE org_id=$1 AND grantor='@extern'", &[&w.org]).await.unwrap();
        w.c.execute("UPDATE ot.agents SET state='archived' WHERE org_id=$1", &[&w.org]).await.unwrap();
        assert!(crate::domain::orginbox::deliver_inbound_in(&w.e, w.org, PEER, "anyone?", vec![], "in-stranded", HUB, &[], Some("stranded")).await.unwrap());
        assert!(crate::domain::orginbox::deliver_inbound_in(&w.e, w.org, PEER, "plain", vec![], "in-plain", HUB, &[], None).await.unwrap());
        assert_eq!((w.binder("stranded").await, w.got("in-stranded").await), (None, Vec::<String>::new()), "POSITIVE CONTROL: nobody to bind, the mail waits");
        crate::domain::orginbox::release_page(&w.e, w.org).await.unwrap();
        assert_eq!(w.binder("stranded").await, None, "still nobody");
        // a top-level agent joins
        let chief: i64 = w.c.query_one("INSERT INTO ot.agents(org_id,name,parent_id,tier,state,born) VALUES($1,'chief',NULL,'sol','live','2026-12-04') RETURNING id", &[&w.org]).await.unwrap().get(0);
        crate::domain::orginbox::release_page(&w.e, w.org).await.unwrap();
        assert_eq!(w.binder("stranded").await.as_deref(), Some("chief"), "the waiting thread is bound to the agent that can take it now");
        assert_eq!(w.got("in-stranded").await, vec!["chief"]);
        assert_eq!(w.mails(chief, "bound to you").await, 1);
        // the release pass grants no mailbox audience: the main conversation's waiting mail still waits
        assert_eq!(w.got("in-plain").await, Vec::<String>::new(), "plain waiting mail waits for a holder, as before");
        let holders: i64 = w.c.query_one("SELECT count(*) FROM ot.audiences WHERE org_id=$1 AND grantor='@extern' AND revoked_at IS NULL", &[&w.org]).await.unwrap().get(0);
        assert_eq!(holders, 0, "no audience was granted by the release");
    })
    .await;
}

/// Review 2026-12-04 (@threads-astra, Medium): the automatic binding answers an open request for exactly that
/// binding, as an explicit grant does: the request is settled as granted and `thread.audience.granted` is said.
#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn the_automatic_binding_settles_a_pending_request_for_it() {
    faked(vec![], async {
        let w = world().await;
        w.run(&Actor::User, json!({"action": "create", "peer": PEER, "thread": "wanted"})).await.unwrap();
        w.known("61", "wanted", true, 1).await;
        // the mailbox has no holder; `scout` holds a weak link to it, so first mail will bind the thread to scout.
        // (An agent that may make the grant itself, a holder or a top-level agent, cannot file a request.)
        w.c.execute("UPDATE ot.audiences SET revoked_at = now() WHERE org_id=$1 AND grantor='@extern'", &[&w.org]).await.unwrap();
        w.c.execute("INSERT INTO ot.audiences (org_id, grantee, grantor, reason) VALUES ($1,'scout','@extern-weak','fixture')", &[&w.org]).await.unwrap();
        // scout asks for the thread, and so does kid: both wait for a decider
        w.run(&who(w.scout, "scout"), json!({"action": "request", "peer": PEER, "thread": "wanted", "role": "primary", "reason": "mine"})).await.unwrap();
        w.run(&who(w.kid, "kid"), json!({"action": "request", "peer": PEER, "thread": "wanted", "role": "primary", "reason": "or mine"})).await.unwrap();
        let requests = || {
            let w = &w;
            async move {
                let rows = w.c.query("SELECT a.name, r.outcome, r.settled_by FROM ot.hub_thread_requests r JOIN ot.agents a ON a.id = r.grantee_id WHERE r.org_id=$1 AND r.name='wanted' ORDER BY a.name", &[&w.org]).await.unwrap();
                rows.iter().map(|r| (r.get::<_, String>(0), r.get::<_, Option<String>>(1), r.get::<_, Option<String>>(2))).collect::<Vec<_>>()
            }
        };
        assert_eq!(requests().await, vec![("kid".to_string(), None, None), ("scout".to_string(), None, None)], "POSITIVE CONTROL: both requests are open");
        assert!(crate::domain::orginbox::deliver_inbound_in(&w.e, w.org, PEER, "hello", vec![], "in-wanted", HUB, &[], Some("wanted")).await.unwrap());
        assert_eq!(w.binder("wanted").await.as_deref(), Some("scout"));
        assert_eq!(
            requests().await,
            vec![("kid".to_string(), None, None), ("scout".to_string(), Some("granted".to_string()), Some("@system".to_string()))],
            "the request for the binding that was made is settled; another agent's request stays for its decider"
        );
        // Known issue 14 (plan section 4.9): the agent that asked gets ONE WAKING answer. scout asked for itself, so
        // its answer is its own note of the binding, which is mail that starts a turn here (it is passive when
        // nobody asked: `the_first_mail_in_an_unbound_thread_binds_it_and_nobody_writes_there_before`).
        let notes = w.c.query("SELECT notice FROM ot.mail WHERE org_id=$1 AND recipient_agent_id=$2 AND sender='@system' AND position('had no binder when mail arrived' in body) > 0", &[&w.org, &w.scout]).await.unwrap();
        assert_eq!(notes.iter().map(|r| r.get::<_, bool>(0)).collect::<Vec<_>>(), vec![false], "one note, and it wakes");
        assert_eq!(w.mails(w.scout, "Your request to bind thread wanted").await, 0, "not answered twice");
        assert_eq!(w.mails(w.kid, "is granted").await, 0, "POSITIVE CONTROL: the other request was not answered");
        // an explicit grant of the same binding now has nothing left to do
        let again = w.run(&Actor::User, json!({"action": "grant", "peer": PEER, "thread": "wanted", "agent": "scout"})).await.unwrap();
        assert_eq!(again["already"], json!(true), "{again}");
    })
    .await;
}

/// USER 2026-12-04 md16eebd940f2 ("if youre typing in a thread, then that thread should get the typing indicator")
/// and review 2026-12-04 (@threads-astra): the typing heartbeat finds the thread of the mail a call answers where
/// the send finds it: the org mailbox's own row (a holder answers by the row's id), the agent's own copy, and a
/// worker's job copy; mail of the main conversation, and another agent's copy, name no thread.
#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn typing_finds_the_thread_of_the_mail_a_call_answers() {
    faked(vec![], async {
        use crate::domain::hub_threads::{conversation_of, Quoted};
        let w = world().await;
        w.run(&Actor::User, json!({"action": "create", "peer": PEER, "thread": "auth-fix", "agent": "kid"})).await.unwrap();
        w.known("13", "auth-fix", true, 1).await;
        w.run(&Actor::User, json!({"action": "create", "peer": PEER, "thread": "loose"})).await.unwrap();
        w.known("14", "loose", true, 1).await;
        assert!(crate::domain::orginbox::deliver_inbound_in(&w.e, w.org, PEER, "about the fix", vec![], "in-thread", HUB, &[], Some("auth-fix")).await.unwrap());
        assert!(crate::domain::orginbox::deliver_inbound_in(&w.e, w.org, PEER, "anyone?", vec![], "in-loose", HUB, &[], Some("loose")).await.unwrap());
        assert!(crate::domain::orginbox::deliver_inbound_in(&w.e, w.org, PEER, "plain", vec![], "in-main", HUB, &[], None).await.unwrap());
        let copy = |net_id: &'static str, agent: i64| {
            let w = &w;
            async move { w.c.query_one("SELECT uid FROM ot.mail WHERE org_id=$1 AND net_id=$2 AND recipient_agent_id=$3", &[&w.org, &net_id, &agent]).await.unwrap().get::<_, String>(0) }
        };
        let row = |net_id: &'static str| {
            let w = &w;
            async move { w.c.query_one("SELECT uid FROM ot.org_inbox WHERE org_id=$1 AND net_id=$2 AND dir='in'", &[&w.org, &net_id]).await.unwrap().get::<_, String>(0) }
        };
        // what typing knows of a call: the ids it answers (never which box they are of) and the thread it names
        let find = |agent: i64, with: &'static str, named: Option<&'static str>, ids: Vec<String>| {
            let w = &w;
            async move {
                let quotes: Vec<Quoted> = ids.into_iter().map(|id| Quoted { id, org_box: None }).collect();
                conversation_of(&w.e, w.org, with.to_string(), Some(agent), named, &quotes).await
            }
        };
        let thread_of = |agent: i64, ids: Vec<String>| {
            let find = &find;
            async move { find(agent, PEER, None, ids).await.unwrap().map(|t| t.name) }
        };
        // the binder answers its own copy of thread mail
        assert_eq!(thread_of(w.kid, vec![copy("in-thread", w.kid).await]).await.as_deref(), Some("auth-fix"), "POSITIVE CONTROL: the agent's own copy");
        // the mailbox holder (the thread's binder since its first mail) answers the ORG MAILBOX's row by its id
        assert_eq!(w.binder("loose").await.as_deref(), Some("front"));
        assert_eq!(thread_of(w.front, vec![row("in-loose").await]).await.as_deref(), Some("loose"), "a mailbox row's id names its thread");
        assert_eq!(thread_of(w.front, vec![copy("in-loose", w.front).await]).await.as_deref(), Some("loose"));
        // the main conversation names none, by the row and by the copy
        assert_eq!(thread_of(w.front, vec![row("in-main").await]).await, None);
        assert_eq!(thread_of(w.front, vec![copy("in-main", w.front).await]).await, None);
        // another agent's copy says nothing to this agent
        assert_eq!(thread_of(w.leaf, vec![copy("in-thread", w.kid).await]).await, None, "a copy that is not the caller's");
        // a thread the call names is taken as named; an unknown id names nothing
        let named = find(w.front, PEER, Some("loose"), vec![]).await.unwrap().unwrap();
        assert_eq!((named.name.as_str(), named.named), ("loose", true));
        assert_eq!(thread_of(w.front, vec!["m-none".into()]).await, None);
        // another contact's row of that id is not this contact's conversation
        assert!(find(w.front, "@net:bob.1", None, vec![row("in-loose").await]).await.unwrap().is_none(), "the row is with another contact than the call is to");
        // a worker's copy of a project job: its thread
        w.c.execute(
            "INSERT INTO ot.mail (uid, org_id, sender, recipient_kind, recipient_agent_id, recipient_name, kind, notice, body, state, extra)
             VALUES ('job-copy', $1, $2, 'agent', $3, 'leaf', 'message', false, 'x', 'read', $4)",
            &[&w.org, &PEER, &w.leaf, &json!({"hub_thread": "auth-fix", "outside_job": "job-1", "via_project": {"mail": "job-1", "outside": true}})],
        )
        .await
        .unwrap();
        assert_eq!(thread_of(w.leaf, vec!["job-copy".into()]).await.as_deref(), Some("auth-fix"));
        // EVERY answered mail is read (review 2026-12-04, @threads-astra): something that is no mail of this
        // conversation before the thread mail does not hide it, and the record of which thread it was in comes too
        let both = find(w.kid, PEER, None, vec!["m-none".into(), copy("in-thread", w.kid).await]).await.unwrap().unwrap();
        assert_eq!(both.name, "auth-fix");
        assert_eq!(both.origin, vec![vec![(HUB.to_string(), "13".to_string())]], "which thread the answered mail was in");
        // what the send refuses names no conversation to signal in: mail of the main conversation together with
        // thread mail, mail of two threads, and another thread named than the answered mail's
        assert!(find(w.front, PEER, None, vec![row("in-main").await, row("in-loose").await]).await.is_err());
        assert!(find(w.front, PEER, None, vec![row("in-thread").await, row("in-loose").await]).await.is_err());
        assert!(find(w.kid, PEER, Some("loose"), vec![copy("in-thread", w.kid).await]).await.is_err());
        assert!(find(w.front, PEER, Some("loose"), vec![row("in-main").await]).await.is_err(), "a known main-conversation quote, with a thread named");
    })
    .await;
}

/// Known issue 13 (review 2026-12-04, @threads-astra at a5a1b2a): with no mailbox holder, the recurring release
/// started at the first waiting row on every pass, so a page of thread rows that cannot be handed over hid a row
/// behind it that can. Rows that are not proven to lie in today's thread are no longer in that page at all, and
/// the pass goes on where its last full page ended.
#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn the_recurring_release_reaches_a_row_behind_a_page_that_cannot_go_on() {
    faked(vec![], async {
        let w = world().await;
        // `stuck`: a thread nobody can be bound to. Nobody holds the mailbox, nobody has a weak link to it, and
        // the only top-level agent holds a weak link to this very thread, so first mail passes it over.
        w.run(&Actor::User, json!({"action": "create", "peer": PEER, "thread": "stuck"})).await.unwrap();
        w.known("21", "stuck", true, 1).await;
        w.run(&Actor::User, json!({"action": "grant", "peer": PEER, "thread": "stuck", "agent": "boss", "role": "weak"})).await.unwrap();
        w.run(&Actor::User, json!({"action": "create", "peer": PEER, "thread": "auth-fix", "agent": "kid"})).await.unwrap();
        w.known("13", "auth-fix", true, 1).await;
        w.c.execute("DELETE FROM ot.audiences WHERE org_id=$1 AND grantor='@extern'", &[&w.org]).await.unwrap();
        // what a stopped engine left, oldest first: 30 rows of a thread of that name from BEFORE rows recorded their
        // thread (never proven), 100 proven rows of `stuck`, and then one row of the bound thread
        w.c.execute(
            "INSERT INTO ot.org_inbox (uid, org_id, dir, peer, body, net_id, hub, hub_thread)
             SELECT 'old-' || g, $1, 'in', $2, 'old ' || g, 'old-' || g, $3, 'stuck' FROM generate_series(1, 30) g",
            &[&w.org, &PEER, &HUB],
        )
        .await
        .unwrap();
        w.c.execute(
            "INSERT INTO ot.org_inbox (uid, org_id, dir, peer, body, net_id, hub, hub_thread, thread_refs)
             SELECT 'stuck-' || g, $1, 'in', $2, 'stuck ' || g, 'stuck-' || g, $3, 'stuck', $4 FROM generate_series(1, 100) g",
            &[&w.org, &PEER, &HUB, &json!({ HUB: "21" })],
        )
        .await
        .unwrap();
        w.c.execute(
            "INSERT INTO ot.org_inbox (uid, org_id, dir, peer, body, net_id, hub, hub_thread, thread_refs) VALUES ('behind', $1, 'in', $2, 'about the fix', 'behind', $3, 'auth-fix', $4)",
            &[&w.org, &PEER, &HUB, &json!({ HUB: "13" })],
        )
        .await
        .unwrap();
        // POSITIVE CONTROL, the old pass: it starts at the first row each time and never gets past the page
        assert_eq!(crate::domain::orginbox::release_page(&w.e, w.org).await.unwrap(), 100, "a full page, of rows that are proven only (the 30 old ones are not in it)");
        assert_eq!(w.binder("stuck").await, None, "nobody could be bound");
        assert!(w.got("behind").await.is_empty(), "the row behind the page was not reached");
        assert_eq!(crate::domain::orginbox::release_page(&w.e, w.org).await.unwrap(), 100, "and the same page again");
        assert!(w.got("behind").await.is_empty());
        // the recurring pass keeps its place: the second pass goes on behind the first page and hands the row over
        let mut at = 0i64;
        assert_eq!(crate::domain::orginbox::release_page_from(&w.e, w.org, &mut at).await.unwrap(), 100);
        assert!(at > 0, "a full page: the next pass goes on behind it");
        assert!(w.got("behind").await.is_empty());
        assert_eq!(crate::domain::orginbox::release_page_from(&w.e, w.org, &mut at).await.unwrap(), 1);
        assert_eq!(w.got("behind").await, vec!["kid"], "reached on the second pass");
        assert_eq!(at, 0, "the end was reached: the next pass starts over");
        // and it does start over: the stuck rows are looked at again (they go on as soon as somebody can be bound)
        assert_eq!(crate::domain::orginbox::release_page_from(&w.e, w.org, &mut at).await.unwrap(), 100);
        let waiting: i64 = w.c.query_one("SELECT count(*) FROM ot.org_inbox WHERE org_id=$1 AND hub_thread='stuck' AND NOT read AND delivered_to='[]'::jsonb", &[&w.org]).await.unwrap().get(0);
        assert_eq!(waiting, 130, "nothing of the stuck thread was handed to anybody or lost");
    })
    .await;
}

/// Known issue 15 (review 2026-12-04, @threads-astra at 03a434a): typing in a thread follows the send's own rule as
/// it stands NOW. A project-mail marker on the answered copy is no right: a worker whose job is gone shows nothing.
#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn typing_in_a_thread_is_for_who_may_write_there_now() {
    faked(vec![], async {
        use crate::domain::hub_threads::{conversation_of, InThread, Quoted};
        use crate::domain::orginbox::may_write_in_thread;
        use crate::net::typing::{route, Conversation};
        let w = world().await;
        w.run(&Actor::User, json!({"action": "create", "peer": PEER, "thread": "auth-fix", "agent": "kid"})).await.unwrap();
        w.known("13", "auth-fix", true, 1).await;
        w.run(&Actor::User, json!({"action": "create", "peer": PEER, "thread": "loose"})).await.unwrap();
        w.known("14", "loose", true, 1).await;
        w.run(&Actor::User, json!({"action": "grant", "peer": PEER, "thread": "auth-fix", "agent": "scout", "role": "weak"})).await.unwrap();
        let named = |thread: &str| InThread { peer: PEER.to_string(), name: thread.to_string(), named: true, origin: Vec::new(), origin_of: Vec::new() };
        let may = |agent: i64, name: &'static str, thread: &'static str| {
            let (w, named) = (&w, &named);
            async move { may_write_in_thread(&w.e, w.org, (agent, name), &named(thread), None).await.unwrap() }
        };
        // POSITIVE CONTROLS: the binder, a weak thread link, the mailbox's holder and a top-level agent may write
        assert!(may(w.kid, "kid", "auth-fix").await, "the binder");
        assert!(may(w.scout, "scout", "auth-fix").await, "a weak link to the thread");
        assert!(may(w.front, "front", "auth-fix").await, "the mailbox's holder");
        assert!(may(w.boss, "boss", "auth-fix").await, "a top-level agent");
        // an agent with no right in the thread
        assert!(!may(w.leaf, "leaf", "auth-fix").await);
        // THE ISSUE: leaf's copy of thread mail carries a project-mail marker, and the job it names is not one it
        // holds (it is gone). The marker alone showed leaf as typing; the send refuses this reply, and so does
        // typing now. The copy names the mailbox row it is of, so the thread it was in is on record and is still
        // the one there: the refusal is the job's, nothing else's.
        assert!(crate::domain::orginbox::deliver_inbound_in(&w.e, w.org, PEER, "about the fix", vec![], "in-thread", HUB, &[], Some("auth-fix")).await.unwrap());
        let row: String = w.c.query_one("SELECT uid FROM ot.org_inbox WHERE org_id=$1 AND net_id='in-thread' AND dir='in'", &[&w.org]).await.unwrap().get(0);
        w.c.execute(
            "INSERT INTO ot.mail (uid, org_id, sender, recipient_kind, recipient_agent_id, recipient_name, kind, notice, body, state, extra)
             VALUES ('job-copy', $1, $2, 'agent', $3, 'leaf', 'message', false, 'x', 'read', $4)",
            &[&w.org, &PEER, &w.leaf, &json!({"hub_thread": "auth-fix", "org_inbox_source": row, "outside_job": "job-1", "via_project": {"mail": "job-1", "outside": true}})],
        )
        .await
        .unwrap();
        let answered = conversation_of(&w.e, w.org, PEER.to_string(), Some(w.leaf), None, &[Quoted { id: "job-copy".into(), org_box: None }]).await.unwrap().unwrap();
        assert_eq!((answered.name.as_str(), answered.origin.clone()), ("auth-fix", vec![vec![(HUB.to_string(), "13".to_string())]]), "POSITIVE CONTROL: the copy's thread is found and is today's");
        assert!(!may_write_in_thread(&w.e, w.org, (w.leaf, "leaf"), &answered, Some("job-copy")).await.unwrap(), "a marker on old mail is no right");
        // the whole question as a call asks it (and asks it again while it is written): the binder answering its own
        // copy signals in the thread; the worker without its job signals nowhere
        let kid_copy: String = w.c.query_one("SELECT uid FROM ot.mail WHERE org_id=$1 AND net_id='in-thread' AND recipient_agent_id=$2", &[&w.org, &w.kid]).await.unwrap().get(0);
        let kid_call = Conversation { answers: vec![kid_copy], targets: 1, ..Default::default() };
        assert_eq!(route(&w.e, w.org, w.kid, "kid", Some(WITH), &kid_call).await.unwrap(), Some(Some("auth-fix".to_string())));
        assert_eq!(route(&w.e, w.org, w.leaf, "leaf", Some(WITH), &Conversation { answers: vec!["job-copy".into()], targets: 1, ..Default::default() }).await.unwrap(), None);
        // call shapes the send refuses signal nothing either: a thread field that is no name, and a thread named for
        // a call to several recipients
        assert_eq!(route(&w.e, w.org, w.kid, "kid", Some(WITH), &Conversation { bad_thread: true, ..Default::default() }).await.unwrap(), None);
        assert_eq!(route(&w.e, w.org, w.kid, "kid", None, &Conversation { thread: Some("auth-fix".into()), ..Default::default() }).await.unwrap(), None);
        assert_eq!(route(&w.e, w.org, w.kid, "kid", Some(WITH), &Conversation { thread: Some("auth-fix".into()), ..Default::default() }).await.unwrap(), Some(Some("auth-fix".to_string())), "POSITIVE CONTROL: the same thread, named for its one contact");
        // nobody writes in a thread without a binder, so nobody types there: not its weak link, not the holder
        assert_eq!(w.binder("loose").await, None, "POSITIVE CONTROL: no mail has bound it yet");
        w.run(&Actor::User, json!({"action": "grant", "peer": PEER, "thread": "loose", "agent": "scout", "role": "weak"})).await.unwrap();
        assert!(!may(w.scout, "scout", "loose").await);
        assert!(!may(w.front, "front", "loose").await);
        // a thread that does not exist
        assert!(!may(w.front, "front", "never-made").await);
        // THE RIGHT ENDS WITH THE LINK, also for a call that began while it stood: the same question, asked again
        // (every `RECHECK` while the call is written), is answered no once kid is unbound
        w.run(&Actor::User, json!({"action": "revoke", "peer": PEER, "thread": "auth-fix", "agent": "kid", "role": "primary"})).await.unwrap();
        assert!(!may(w.kid, "kid", "auth-fix").await);
        assert_eq!(route(&w.e, w.org, w.kid, "kid", Some(WITH), &kid_call).await.unwrap(), None, "the heartbeats of that call stop");
    })
    .await;
}

/// USER 2026-12-04 ma758eaa414bb ("these notifications for thread binding need particular styling") and review
/// 2026-12-04 (@threads-astra): a link notice carries the typed event the desktop draws as a card, and an agent
/// still reads the notice's own text: for a passive note to the mailbox's holder, and for the note that wakes
/// an agent whose request was granted.
#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_link_notice_carries_its_card_and_is_still_read_by_its_own_text() {
    faked(vec![], async {
        let w = world().await;
        w.run(&Actor::User, json!({"action": "create", "peer": PEER, "thread": "auth-fix"})).await.unwrap();
        w.known("13", "auth-fix", true, 1).await;
        // kid asks for the thread; boss (top-level) grants it: kid's note wakes it, front's (the holder) is passive
        w.run(&who(w.kid, "kid"), json!({"action": "request", "peer": PEER, "thread": "auth-fix", "role": "primary", "reason": "mine"})).await.unwrap();
        w.run(&who(w.boss, "boss"), json!({"action": "grant", "peer": PEER, "thread": "auth-fix", "agent": "kid"})).await.unwrap();
        let note = |agent: i64, part: &'static str| {
            let w = &w;
            async move {
                let r = w.c.query_one("SELECT body, notice, ev FROM ot.mail WHERE org_id=$1 AND recipient_agent_id=$2 AND sender='@system' AND position($3 in body) > 0 ORDER BY id DESC LIMIT 1", &[&w.org, &agent, &part]).await.unwrap();
                (r.get::<_, String>(0), r.get::<_, bool>(1), r.get::<_, Option<Value>>(2))
            }
        };
        // the grantee: woken (its request was answered), told how to answer in the thread, and carded
        let (body, notice, ev) = note(w.kid, "bound thread auth-fix").await;
        assert!(!notice, "POSITIVE CONTROL: the note that answers a request wakes the agent that asked");
        assert!(body.contains("comes to you alone") && body.contains("orgtree_message"), "{body}");
        let ev = ev.expect("the grantee's note carries the card's event");
        assert_eq!((ev["variant"].clone(), ev["outcome"].clone(), ev["object"]["name"].clone(), ev["target"].clone()),
            (json!("access.audience_changed"), json!("thread_bound"), json!("kid"), json!("@thread:thread-a/alex.3f9c2a/auth-fix")));
        assert!(crate::runtime::event_text::render_agent(&ev).is_none(), "an agent reads the body, not a line made from the event");
        // the mailbox's holder: a passive note with the same card, and its own words
        let (body, notice, ev) = note(w.front, "bound thread auth-fix").await;
        assert!(notice, "the holders' note wakes nobody");
        assert!(body.contains("to agent kid") && body.contains("not to the mailbox holders"), "{body}");
        let ev = ev.expect("the holder's note carries the card's event too");
        assert_eq!((ev["outcome"].clone(), ev["object"]["name"].clone()), (json!("thread_bound"), json!("kid")));
        assert!(crate::runtime::event_text::render_agent(&ev).is_none());
        // a move tells the old binder with the card of an unbinding that names where it went
        w.run(&Actor::User, json!({"action": "grant", "peer": PEER, "thread": "auth-fix", "agent": "scout"})).await.unwrap();
        let (body, _, ev) = note(w.kid, "moved thread auth-fix").await;
        assert!(body.contains("no longer comes to you"), "{body}");
        let ev = ev.expect("the old binder's note is carded");
        assert_eq!((ev["outcome"].clone(), ev["object"]["name"].clone(), ev["other"].clone()), (json!("thread_unbound"), json!("kid"), json!("scout")));
    })
    .await;
}

/// OT-26: a reply knows which thread the answered mail was in for every kind of copy an agent can answer: a
/// worker's copy of a project job, the binder's passive copy of a sent message, and a direct copy. After the
/// thread went and another took its name, none of them is of the thread that is there.
#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_reply_to_any_copy_of_a_removed_threads_mail_is_not_of_its_replacement() {
    faked(vec![], async {
        let w = world().await;
        w.run(&Actor::User, json!({"action": "create", "peer": PEER, "thread": "auth-fix", "agent": "kid"})).await.unwrap();
        w.known("13", "auth-fix", true, 1).await;
        let refs = json!({ HUB: "13" });
        // the org mailbox rows: one received, one sent, both in thread 13
        for (uid, dir) in [("row-in", "in"), ("row-out", "out")] {
            w.c.execute(
                "INSERT INTO ot.org_inbox (uid, org_id, dir, peer, body, net_id, hub, hub_thread, thread_refs) VALUES ($1, $2, $3, $4, 'x', $1, $5, 'auth-fix', $6)",
                &[&uid, &w.org, &dir, &PEER, &HUB, &refs],
            )
            .await
            .unwrap();
        }
        // the copies `kid` holds, each naming its row the way that kind of copy does
        let copy = |uid: &'static str, sender: &'static str, extra: Value| {
            let c = &w.c;
            let (org, kid) = (w.org, w.kid);
            async move {
                c.execute(
                    "INSERT INTO ot.mail (uid, org_id, sender, recipient_kind, recipient_agent_id, recipient_name, kind, notice, body, state, extra)
                     VALUES ($1, $2, $3, 'agent', $4, 'kid', 'message', false, 'x', 'read', $5)",
                    &[&uid, &org, &sender, &kid, &extra],
                )
                .await
                .unwrap();
            }
        };
        // (the project job mail a worker's copy names; it names the row)
        w.c.execute(
            "INSERT INTO ot.mail (uid, org_id, sender, recipient_kind, recipient_agent_id, recipient_name, kind, notice, body, state, extra)
             VALUES ('job-1', $1, $2, 'agent', $3, 'scout', 'message', false, 'x', 'read', $4)",
            &[&w.org, &PEER, &w.scout, &json!({"org_inbox": {"uid": "row-in", "peer": PEER, "hub_thread": "auth-fix"}})],
        )
        .await
        .unwrap();
        copy("c-direct", PEER, json!({"hub_thread": "auth-fix", "org_inbox_source": "row-in"})).await;
        copy("c-job", PEER, json!({"hub_thread": "auth-fix", "outside_job": "job-1", "via_project": {"mail": "job-1", "outside": true}})).await;
        copy("c-sent", "@system", json!({"hub_thread": "auth-fix", "thread_copy": {"dir": "out", "peer": PEER, "by": "front", "org_row": "row-out"}})).await;
        let origin_of = |quoted: Vec<&'static str>| {
            let w = &w;
            async move {
                let mut out = crate::domain::mail::Outgoing::new(crate::domain::mail::From::Agent { id: w.kid, name: "kid".into(), generation: 1 }, PEER, "reply");
                out.reply_to = Some(json!({ "id": quoted[0], "from": PEER }));
                out.replies = quoted.iter().map(|id| json!({ "id": id, "from": PEER })).collect();
                hub_threads::thread_of_send(&w.e, w.org, &out, &format!("net:{WITH}")).await.unwrap().expect("a reply in the thread").origin
            }
        };
        let today = || {
            let c = &w.c;
            let org = w.org;
            async move {
                c.query_one("SELECT jsonb_object_agg(hub, hub_ref) FROM ot.hub_threads WHERE org_id = $1 AND peer = $2 AND name = 'auth-fix' AND hub_ref <> ''", &[&org, &PEER]).await.unwrap().get::<_, Option<Value>>(0)
            }
        };
        let thirteen = vec![(HUB.to_string(), "13".to_string())];
        for id in ["c-direct", "c-job", "c-sent"] {
            let origin = origin_of(vec![id]).await;
            assert_eq!(origin, vec![thirteen.clone()], "{id}: the copy leads to its row's thread");
            assert!(hub_threads::still_that_thread(&origin, today().await.as_ref()), "POSITIVE CONTROL: {id} answers in the thread that is there");
        }
        // the thread goes and another takes its name
        hub_threads::hear_news(&w.e, w.org, HUB, OURS, &[News::Gone { id: "13".into(), with: WITH.into(), thread: "auth-fix".into() }], None).await.unwrap();
        w.known("14", "auth-fix", true, 1).await;
        for id in ["c-direct", "c-job", "c-sent"] {
            assert!(!hub_threads::still_that_thread(&origin_of(vec![id]).await, today().await.as_ref()), "{id}: not the thread that has the name now");
        }
        // a copy of thread mail whose row's references are gone (pruned when its thread went): its thread is not
        // recorded, so it is not known to be the thread that is there
        w.c.execute("UPDATE ot.org_inbox SET thread_refs = '{}'::jsonb WHERE org_id = $1 AND uid = 'row-out'", &[&w.org]).await.unwrap();
        assert_eq!(origin_of(vec!["c-sent"]).await, vec![Vec::<(String, String)>::new()]);
        assert!(!hub_threads::still_that_thread(&origin_of(vec!["c-sent"]).await, today().await.as_ref()));
        // the main conversation is one too: mail of it is not answered into a thread, alone or mixed
        w.c.execute(
            "INSERT INTO ot.org_inbox (uid, org_id, dir, peer, body, net_id, hub) VALUES ('row-main', $1, 'in', $2, 'x', 'row-main', $3)",
            &[&w.org, &PEER, &HUB],
        )
        .await
        .unwrap();
        copy("c-main", PEER, json!({"org_inbox_source": "row-main"})).await;
        let send = |quoted: Vec<&'static str>, thread: Option<&'static str>| {
            let w = &w;
            async move {
                let mut out = crate::domain::mail::Outgoing::new(crate::domain::mail::From::Agent { id: w.kid, name: "kid".into(), generation: 1 }, PEER, "reply");
                out.reply_to = Some(json!({ "id": quoted[0], "from": PEER }));
                out.replies = quoted.iter().map(|id| json!({ "id": id, "from": PEER })).collect();
                out.thread = thread.map(str::to_string);
                hub_threads::thread_of_send(&w.e, w.org, &out, &format!("net:{WITH}")).await
            }
        };
        assert!(send(vec!["c-main"], None).await.unwrap().is_none(), "POSITIVE CONTROL: answered in the main conversation");
        assert!(said(&send(vec!["c-main"], Some("auth-fix")).await.unwrap_err()).contains("main conversation"));
        assert!(said(&send(vec!["c-main", "c-direct"], None).await.unwrap_err()).contains("main conversation"));
        // mail of the new thread quoted together with mail of the old one is refused as a whole
        w.c.execute(
            "INSERT INTO ot.org_inbox (uid, org_id, dir, peer, body, net_id, hub, hub_thread, thread_refs) VALUES ('row-new', $1, 'in', $2, 'x', 'row-new', $3, 'auth-fix', $4)",
            &[&w.org, &PEER, &HUB, &json!({ HUB: "14" })],
        )
        .await
        .unwrap();
        copy("c-new", PEER, json!({"hub_thread": "auth-fix", "org_inbox_source": "row-new"})).await;
        assert!(hub_threads::still_that_thread(&origin_of(vec!["c-new"]).await, today().await.as_ref()), "POSITIVE CONTROL: the new thread's mail is answered there");
        assert!(!hub_threads::still_that_thread(&origin_of(vec!["c-new", "c-direct"]).await, today().await.as_ref()));
    })
    .await;
}

/// A pending request whose decider is retired goes to the next agent that may decide it, with the request on
/// its desk; it falls to the user only when there is none (review 2026-12-04).
#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_pending_request_goes_on_to_the_next_decider_when_its_decider_is_retired() {
    faked(vec![], async {
        let mut w = world().await;
        let kid = who(w.kid, "kid");
        w.run(&Actor::User, json!({"action": "create", "peer": PEER, "thread": "release"})).await.unwrap();
        w.known("5", "release", true, 1).await;
        w.run(&kid, json!({"action": "request", "peer": PEER, "thread": "release", "role": "weak", "reason": "I wrote the changelog"})).await.unwrap();
        let pending = requests_json(&w.c, w.org, None).await.unwrap();
        assert_eq!(pending[0]["decider"], json!("scout"), "POSITIVE CONTROL: its superior decides: {pending:?}");
        assert_eq!(w.mails(w.boss, "asks for a weak link to thread release").await, 0, "POSITIVE CONTROL: nobody else was asked");
        // the decider is retired
        let (org, scout) = (w.org, w.scout);
        let tx = w.c.transaction().await.unwrap();
        tx.execute("UPDATE ot.agents SET state = 'archived' WHERE id = $1", &[&scout]).await.unwrap();
        let gone = nodes_gone(&tx, org, &[scout], "retired").await.unwrap();
        tx.commit().await.unwrap();
        let pending = requests_json(&w.c, w.org, None).await.unwrap();
        assert_eq!(pending.len(), 1, "the request stays open: {pending:?}");
        assert_eq!(pending[0]["decider"], json!("boss"), "the next agent that may make that grant: {pending:?}");
        assert_eq!(w.mails(w.boss, "asks for a weak link to thread release").await, 1, "and it has the request on its desk");
        assert!(gone.notify.contains(&w.boss), "its desk is told of the new mail");
        assert!(gone.wake.contains(&w.boss), "and its turn is started: the request is mail to act on");
        // with the same "Audience requested" card as the first asking, and the request is the same one
        async fn cards(c: &tokio_postgres::Client, org: i64, to: Option<i64>) -> i64 {
            c.query_one(
                "SELECT count(*) FROM ot.mail WHERE org_id = $1 AND ev IS NOT NULL AND position('asks for a weak link to thread release' in body) > 0
                    AND (($2::bigint IS NULL AND recipient_kind = 'user') OR recipient_agent_id = $2)",
                &[&org, &to],
            )
            .await
            .unwrap()
            .get(0)
        }
        assert_eq!((cards(&w.c, org, Some(w.scout)).await, cards(&w.c, org, Some(w.boss)).await, cards(&w.c, org, None).await), (1, 1, 0), "one card each for the first decider and the next, none for the user");
        let rows: i64 = w.c.query_one("SELECT count(*) FROM ot.hub_thread_requests WHERE org_id = $1", &[&w.org]).await.unwrap().get(0);
        assert_eq!(rows, 1, "the same request, not a new one");
        // the next decider goes too and nobody else may decide: the user gets the notice and the card
        let boss = w.boss;
        let tx = w.c.transaction().await.unwrap();
        tx.execute("UPDATE ot.agents SET state = 'archived' WHERE id = $1", &[&boss]).await.unwrap();
        let gone = nodes_gone(&tx, org, &[boss], "retired").await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(cards(&w.c, org, None).await, 1, "the user has the request with its card");
        assert!(gone.changes.iter().any(|c| matches!(c, Change::UserMail)), "and is told of the new mail");
        let pending = requests_json(&w.c, w.org, None).await.unwrap();
        assert_eq!(pending.len(), 1, "still open: {pending:?}");
    })
    .await;
}

/// Plan section 4.9, "Not bound": a thread nobody is bound to is "active now" while whoever actually holds the
/// mailbox's mail is in a turn. An agent holder; or a worker holding a job made of the mailbox's mail, also one
/// that reached it through a relay (the job keeps its origin). A job of a bound thread is that thread's own.
#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn an_unbound_threads_active_now_follows_who_holds_the_mailboxs_mail() {
    let w = world().await;
    let busy = |ids: &[i64]| ids.iter().copied().collect::<std::collections::BTreeSet<i64>>();
    let active = |ids: Vec<i64>| {
        let w = &w;
        let set = busy(&ids);
        async move { hub_threads::our_side(&w.c, w.org, false, &set).await.unwrap().default.1 }
    };
    assert!(active(vec![w.front]).await, "POSITIVE CONTROL: the agent that holds the mailbox is in a turn");
    assert!(!active(vec![w.kid]).await, "an agent with no part in the mailbox");
    // a project holds the mailbox instead
    w.c.execute("INSERT INTO ot.agents(org_id,name,kind,tier,state,scope,born) VALUES($1,'pool','project','project','live','{}','2026-12-03')", &[&w.org]).await.unwrap();
    w.c.execute("UPDATE ot.audiences SET grantee='pool' WHERE org_id=$1 AND grantor='@extern'", &[&w.org]).await.unwrap();
    assert!(!active(vec![w.front]).await, "no longer the holder");
    assert!(!active(vec![w.kid]).await, "POSITIVE CONTROL: nobody holds a job yet");
    // `kid` holds an open ACK job made of the mailbox's mail, handed on by a relay
    let job = |uid: &'static str, extra: Value| {
        let c = &w.c;
        let (org, scout) = (w.org, w.scout);
        async move {
            c.execute(
                "INSERT INTO ot.mail (uid, org_id, sender, recipient_kind, recipient_agent_id, recipient_name, kind, notice, body, state, extra)
                 VALUES ($1, $2, $3, 'agent', $4, 'scout', 'message', false, 'x', 'read', $5)",
                &[&uid, &org, &PEER, &scout, &extra],
            )
            .await
            .unwrap();
        }
    };
    job("job-main", json!({"org_inbox": {"uid": "r1", "peer": PEER}, "relayed_from": {"name": "pool"}, "claimed": {"by_id": w.kid, "ack": true}})).await;
    assert!(active(vec![w.kid]).await, "the relayed worker that holds the job is in a turn");
    assert!(!active(vec![w.leaf]).await, "another agent's turn is not the mailbox's");
    w.c.execute("UPDATE ot.mail SET extra = jsonb_set(extra, '{claimed,acked_at}', to_jsonb(now())) WHERE uid='job-main'", &[]).await.unwrap();
    assert!(!active(vec![w.kid]).await, "acknowledged: the job is over");
    // a job of a bound thread is that thread's own, not the default's
    job("job-thread", json!({"org_inbox": {"uid": "r2", "peer": PEER, "hub_thread": "auth-fix", "thread_link": 1}, "claimed": {"by_id": w.kid, "ack": true}})).await;
    assert!(!active(vec![w.kid]).await);
}

/// Review 2026-12-04 (OT-25): after a quiet restart with no mailbox holder, the recurring pass starts at the first
/// waiting row every time. A bound thread's row behind a full page of the main conversation's waiting rows is
/// still handed to its binder; the main rows go on waiting.
#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_bound_threads_waiting_mail_is_found_behind_a_page_of_other_waiting_mail() {
    faked(vec![], async {
        let w = world().await;
        w.run(&Actor::User, json!({"action": "create", "peer": PEER, "thread": "auth-fix", "agent": "kid"})).await.unwrap();
        w.known("13", "auth-fix", true, 1).await;
        // nobody holds the mailbox now
        w.c.execute("DELETE FROM ot.audiences WHERE org_id=$1 AND grantor='@extern'", &[&w.org]).await.unwrap();
        // what a stopped engine left: 100 waiting rows of the main conversation, then one of the bound thread
        w.c.execute(
            "INSERT INTO ot.org_inbox (uid, org_id, dir, peer, body, net_id, hub)
             SELECT 'wait-' || g, $1, 'in', $2, 'main ' || g, 'wait-' || g, $3 FROM generate_series(1, 100) g",
            &[&w.org, &PEER, &HUB],
        )
        .await
        .unwrap();
        w.c.execute(
            "INSERT INTO ot.org_inbox (uid, org_id, dir, peer, body, net_id, hub, hub_thread, thread_refs) VALUES ('wait-thread', $1, 'in', $2, 'about the fix', 'wait-thread', $3, 'auth-fix', $4)",
            &[&w.org, &PEER, &HUB, &json!({ HUB: "13" })],
        )
        .await
        .unwrap();
        assert_eq!(crate::domain::orginbox::release_page(&w.e, w.org).await.unwrap(), 1, "the one row that has someone to go to");
        assert_eq!(w.got("wait-thread").await, vec!["kid"]);
        let main: i64 = w.c.query_one("SELECT count(*) FROM ot.org_inbox i WHERE org_id=$1 AND hub_thread IS NULL AND NOT read AND NOT EXISTS (SELECT 1 FROM ot.mail m WHERE m.org_id=i.org_id AND m.net_id=i.net_id)", &[&w.org]).await.unwrap().get(0);
        assert_eq!(main, 100, "POSITIVE CONTROL: the main conversation's mail still waits for a holder");
        assert_eq!(crate::domain::orginbox::release_page(&w.e, w.org).await.unwrap(), 0, "handed over once");
        // the same for a bound thread's row that arrived while the organization was on Do not disturb and is
        // still marked held now that it is back to normal (review 2026-12-04: the second query left held rows out)
        w.c.execute(
            "INSERT INTO ot.org_inbox (uid, org_id, dir, peer, body, net_id, hub, hub_thread, thread_refs, dnd_held) VALUES ('wait-held', $1, 'in', $2, 'held meanwhile', 'wait-held', $3, 'auth-fix', $4, true)",
            &[&w.org, &PEER, &HUB, &json!({ HUB: "13" })],
        )
        .await
        .unwrap();
        assert_eq!(crate::domain::orginbox::release_page(&w.e, w.org).await.unwrap(), 1);
        assert_eq!(w.got("wait-held").await, vec!["kid"]);
        let main: i64 = w.c.query_one("SELECT count(*) FROM ot.org_inbox i WHERE org_id=$1 AND hub_thread IS NULL AND NOT read AND NOT EXISTS (SELECT 1 FROM ot.mail m WHERE m.org_id=i.org_id AND m.net_id=i.net_id)", &[&w.org]).await.unwrap().get(0);
        assert_eq!(main, 100, "the main conversation's mail still waits");
    })
    .await;
}

/// Review 2026-12-04, second batch (finding 3) and OT-16: an unclear create is settled by asking its hub
/// about that very operation, not by a clock or by a name in the catalog.
#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn an_unclear_create_waits_for_the_hubs_word_on_that_operation() {
    // taken from the end: one's create (unclear), asked again (unclear, then made); two's create (unclear),
    // asked again (the name is another's)
    faked(vec![Ok(Made::Exists), Ok(Made::Unknown), Ok(Made::New), Ok(Made::Unknown), Ok(Made::Unknown)], async {
        let w = world().await;
        let pending = |name: &'static str| {
            let w = &w;
            async move {
                w.c.query("SELECT pending, create_op IS NOT NULL, create_hub FROM ot.hub_thread_links WHERE org_id=$1 AND name=$2 AND ended_at IS NULL", &[&w.org, &name])
                    .await.unwrap().iter().map(|r| (r.get::<_, bool>(0), r.get::<_, bool>(1), r.get::<_, Option<String>>(2))).collect::<Vec<_>>()
            }
        };
        let age = |name: &'static str| {
            let w = &w;
            async move { w.c.execute("UPDATE ot.hub_thread_links SET granted_at = now() - interval '10 minutes' WHERE org_id=$1 AND name=$2", &[&w.org, &name]).await.unwrap() }
        };
        let e = w.run(&Actor::User, json!({"action": "create", "peer": PEER, "thread": "one", "agent": "scout"})).await.unwrap_err();
        assert!(said(&e).contains("not known"), "{}", said(&e));
        assert_eq!(pending("one").await, vec![(true, true, Some("fixture".to_string()))], "the intent is kept, with its operation and the hub it went to");
        let again = w.run(&Actor::User, json!({"action": "create", "peer": PEER, "thread": "one", "agent": "kid"})).await.unwrap_err();
        assert!(said(&again).contains("pending"), "no second create runs beside it: {}", said(&again));
        // not yet old enough to be anyone's but the create's own
        assert_eq!(settle_pending(&w.e, w.org).await.unwrap(), 0);
        assert_eq!(pending("one").await.len(), 1);
        age("one").await;
        // the hub still cannot say: nothing is dropped for not knowing, however old
        assert_eq!(settle_pending(&w.e, w.org).await.unwrap(), 0);
        assert_eq!(pending("one").await, vec![(true, true, Some("fixture".to_string()))]);
        // (a question that got no answer is not asked again at once: the links are young again)
        assert_eq!(settle_pending(&w.e, w.org).await.unwrap(), 0);
        age("one").await;
        // the hub answers that operation as made: the link stands
        assert_eq!(settle_pending(&w.e, w.org).await.unwrap(), 1);
        assert_eq!((w.binder("one").await.as_deref(), pending("one").await[0].0), (Some("scout"), false));

        // the name turned out to be another's thread: the links go
        w.run(&Actor::User, json!({"action": "create", "peer": PEER, "thread": "two", "agent": "scout"})).await.unwrap_err();
        age("two").await;
        assert_eq!(settle_pending(&w.e, w.org).await.unwrap(), 1);
        assert_eq!(pending("two").await, vec![]);

        // an intent nothing was sent for (the engine stopped before the hub was chosen) is dropped without
        // asking any hub: the fake hub would answer "made" (no answers are left) and the link would stand
        w.c.execute("INSERT INTO ot.hub_thread_links (org_id, peer, name, node_id, role, granted_by, pending, create_op, granted_at) VALUES ($1,$2,'three',$3,'primary','@user',true,'op3', now() - interval '10 minutes')", &[&w.org, &PEER, &w.scout]).await.unwrap();
        assert_eq!(settle_pending(&w.e, w.org).await.unwrap(), 1);
        assert_eq!(pending("three").await, vec![]);

        // who asked is kept by id: an agent that was renamed before its create settled still gets its links
        // (review 2026-12-04; by name the links were dropped, or went to whoever took the name)
        let scout = who(w.scout, "scout");
        FAKE_HUB.with(|f| f.lock().unwrap().push(Ok(Made::Unknown)));
        w.run(&scout, json!({"action": "create", "peer": PEER, "thread": "four", "agent": "kid"})).await.unwrap_err();
        w.c.execute("UPDATE ot.agents SET name = 'pathfinder' WHERE id = $1", &[&w.scout]).await.unwrap();
        age("four").await;
        assert_eq!(settle_pending(&w.e, w.org).await.unwrap(), 1);
        assert_eq!((w.binder("four").await.as_deref(), pending("four").await[0].0), (Some("kid"), false));
    })
    .await;
}

/// Review 2026-12-04, OT-1b: granting a weak link on a thread that does not exist yet creates a thread nobody
/// is bound to, so the request goes to someone who may do that, never to a superior who could only be refused.
#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_weak_request_for_a_thread_not_made_yet_goes_to_one_who_may_make_it() {
    faked(vec![], async {
        let w = world().await;
        let (boss, kid) = (who(w.boss, "boss"), who(w.kid, "kid"));
        w.run(&kid, json!({"action": "request", "peer": PEER, "thread": "not-yet", "role": "weak", "reason": "to start it"})).await.unwrap();
        let pending = requests_json(&w.c, w.org, None).await.unwrap();
        assert_eq!((pending[0]["node"].clone(), pending[0]["decider"].clone()), (json!("kid"), json!("boss")), "not scout, kid's own superior, who may not make an unbound thread: {pending:?}");
        // its decider's grant is create-and-link, and stands
        let out = w.run(&boss, json!({"action": "grant", "peer": PEER, "thread": "not-yet", "agent": "kid", "role": "weak"})).await.unwrap();
        assert_eq!(w.weak("not-yet").await, vec!["kid"], "{out}");
        assert!(requests_json(&w.c, w.org, None).await.unwrap().is_empty());
        // POSITIVE CONTROL: for a thread that exists, the nearest superior still decides
        w.run(&Actor::User, json!({"action": "create", "peer": PEER, "thread": "there"})).await.unwrap();
        w.known("6", "there", true, 1).await;
        w.run(&kid, json!({"action": "request", "peer": PEER, "thread": "there", "role": "weak", "reason": "x"})).await.unwrap();
        assert_eq!(requests_json(&w.c, w.org, None).await.unwrap()[0]["decider"], json!("scout"));
    })
    .await;
}

/// USER 2026-12-04 m3291f61b821d: an org sending a message to a closed thread reopens it.
/// The hub reopens a closed thread for a new message (mail hub `api/mail.rs`, its own tests). The engine's part:
/// the send is neither refused nor held, the sender is told, and no link moves; the hub's news then opens the row.
#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_send_into_a_closed_thread_goes_out_and_the_thread_opens_again() {
    faked(vec![], async {
        let w = world().await;
        w.run(&Actor::User, json!({"action": "create", "peer": PEER, "thread": "billing", "agent": "kid"})).await.unwrap();
        w.known("6", "billing", true, 1).await;
        w.run(&Actor::User, json!({"action": "grant", "peer": PEER, "thread": "billing", "agent": "leaf", "role": "weak"})).await.unwrap();
        w.run(&Actor::User, json!({"action": "create", "peer": PEER, "thread": "gone-soon", "agent": "kid"})).await.unwrap();
        w.known("7", "gone-soon", true, 1).await;
        let plan = |thread: &'static str| {
            let w = &w;
            async move {
                let mut out = crate::domain::mail::Outgoing::new(crate::domain::mail::From::Agent { id: w.kid, name: "kid".into(), generation: 1 }, PEER, "hi");
                out.thread = Some(thread.into());
                let t = hub_threads::thread_of_send(&w.e, w.org, &out, &format!("net:{WITH}")).await?.ok_or_else(|| anyhow::anyhow!("no thread"))?;
                hub_threads::plan_send(&w.e, w.org, (w.kid, "kid"), &t, None, false).await
            }
        };
        // POSITIVE CONTROL: open, the receipt says nothing of reopening
        let open = plan("billing").await.expect("the binder writes in its open thread");
        assert!(!hub_threads::sent_note(&w.e, w.org, &open).await.contains("reopens"), "POSITIVE CONTROL: an open thread");
        // closed by the hub's word
        w.known("6", "billing", false, 2).await;
        assert!(!hub_threads::get(&w.c, w.org, PEER, "billing").await.unwrap().unwrap().open);
        let closed = plan("billing").await.expect("a closed thread refuses no send");
        hub_threads::recheck_send(&w.c, w.org, &closed, Some(w.kid)).await.expect("nor does the check the send makes as it is written");
        let note = hub_threads::sent_note(&w.e, w.org, &closed).await;
        assert!(note.contains("It goes out in thread billing.") && note.contains("The thread is closed: this message reopens it."), "{note}");
        // the hub reopened it for the message: its news opens the row, and every link is as it was
        w.known("6", "billing", true, 3).await;
        assert!(hub_threads::get(&w.c, w.org, PEER, "billing").await.unwrap().unwrap().open);
        assert_eq!(w.binder("billing").await.as_deref(), Some("kid"));
        assert_eq!(w.weak("billing").await, vec!["leaf"]);
        assert!(!hub_threads::sent_note(&w.e, w.org, &plan("billing").await.unwrap()).await.contains("reopens"));
        // CONTROL: a REMOVED thread is another matter: nothing is written there
        hub_threads::hear_news(&w.e, w.org, HUB, OURS, &[News::Gone { id: "7".into(), with: WITH.into(), thread: "gone-soon".into() }], None).await.unwrap();
        assert!(plan("gone-soon").await.is_err(), "a removed thread takes no mail");
    })
    .await;
}

/// USER 2026-12-04 me36ddb36bd70: `main_only` on `orgtree_inbox` list and conversation gives only the mail that
/// is in no hub thread. Mixed main and thread mail, both directions, both actions, across cursors.
#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn main_only_reads_leave_thread_mail_out() {
    faked(vec![], async {
        let w = world().await;
        w.run(&Actor::User, json!({"action": "create", "peer": PEER, "thread": "auth-fix", "agent": "front"})).await.unwrap();
        w.known("13", "auth-fix", true, 1).await;
        for (net_id, body, thread) in [("i1", "main-in-1", None), ("i2", "thread-in-1", Some("auth-fix")), ("i3", "main-in-2", None), ("i4", "thread-in-2", Some("auth-fix")), ("i5", "main-in-3", None)] {
            assert!(crate::domain::orginbox::deliver_inbound_in(&w.e, w.org, PEER, body, vec![], net_id, HUB, &[], thread).await.unwrap());
        }
        for (uid, body, thread) in [("o1", "main-out-1", None::<&str>), ("o2", "thread-out-1", Some("auth-fix")), ("o3", "main-out-2", None)] {
            w.c.execute(
                "INSERT INTO ot.org_inbox (uid, org_id, dir, peer, body, by_name, hub_thread, at) VALUES ($1, $2, 'out', $3, $4, 'front', $5, clock_timestamp())",
                &[&uid, &w.org, &PEER, &body, &thread],
            )
            .await
            .unwrap();
        }
        let caller = crate::runtime::Caller { org_id: w.org, org_slug: "thread-a".into(), agent_id: w.front, name: "front".into() };
        let call = |args: Value| {
            let (w, caller) = (&w, &caller);
            async move {
                let (ok, text) = crate::tools::call_tool(&w.e, caller, "orgtree_inbox", &args, None).await;
                (ok, serde_json::from_str::<Value>(&text).unwrap_or(Value::String(text)))
            }
        };
        let bodies = |v: &Value| -> Vec<String> {
            let text = v["messages"].to_string();
            ["main-in-1", "main-in-2", "main-in-3", "thread-in-1", "thread-in-2", "main-out-1", "main-out-2", "thread-out-1"].iter().filter(|b| text.contains(**b)).map(|b| b.to_string()).collect()
        };
        // CONVERSATION. POSITIVE CONTROL: all eight without it, the thread's three with thread=
        let (ok, all) = call(json!({"action": "conversation", "peer": PEER, "limit": 100})).await;
        assert!(ok, "{all}");
        assert_eq!(bodies(&all).len(), 8, "POSITIVE CONTROL: {all}");
        let (_, of_thread) = call(json!({"action": "conversation", "peer": PEER, "thread": "auth-fix", "limit": 100})).await;
        assert_eq!(bodies(&of_thread), vec!["thread-in-1", "thread-in-2", "thread-out-1"], "{of_thread}");
        // main_only, two to a page: 2 + 2 + 1, never a thread's mail, and the way on keeps main_only
        let mut seen: Vec<String> = Vec::new();
        let mut cursor: Option<String> = None;
        let mut pages = 0;
        loop {
            let mut args = json!({"action": "conversation", "peer": PEER, "main_only": true, "limit": 2});
            if let Some(c) = &cursor {
                args["cursor"] = json!(c);
            }
            let (ok, page) = call(args).await;
            assert!(ok, "{page}");
            pages += 1;
            assert_eq!(page["main_only"], json!(true), "{page}");
            let note = page["note"].as_str().unwrap();
            assert!(note.contains("in the main chat only"), "{note}");
            assert!(page["messages"].as_array().unwrap().iter().all(|m| m.get("thread").is_none()), "{page}");
            seen.extend(bodies(&page));
            match page["next_cursor"].as_str() {
                Some(c) => {
                    assert!(note.contains(&format!("main_only=true cursor={c}")), "{note}");
                    cursor = Some(c.to_string());
                }
                None => break,
            }
            assert!(pages < 6, "the pages end");
        }
        seen.sort();
        assert_eq!(seen, vec!["main-in-1", "main-in-2", "main-in-3", "main-out-1", "main-out-2"]);
        assert_eq!(pages, 3);
        // with a thread it is refused
        let (ok, both) = call(json!({"action": "conversation", "peer": PEER, "main_only": true, "thread": "auth-fix"})).await;
        assert!(!ok && both.to_string().contains("cannot go together"), "{both}");
        // LIST. POSITIVE CONTROL: the waiting mail has the thread's two
        let (ok, waiting) = call(json!({"action": "list", "limit": 200})).await;
        assert!(ok, "{waiting}");
        assert_eq!(waiting["messages"].as_array().unwrap().iter().filter(|m| m["thread"] == json!("auth-fix")).count(), 2, "POSITIVE CONTROL: {waiting}");
        let (_, main) = call(json!({"action": "list", "main_only": true, "limit": 200})).await;
        let whole: Vec<String> = main["messages"].as_array().unwrap().iter().map(|m| m["id"].as_str().unwrap().to_string()).collect();
        assert_eq!(bodies(&main), vec!["main-in-1", "main-in-2", "main-in-3"], "{main}");
        assert!(main["messages"].as_array().unwrap().iter().all(|m| m.get("thread").is_none()));
        assert_eq!(whole.len() + 2, waiting["messages"].as_array().unwrap().len(), "everything but the two of the thread");
        assert!(main["note"].as_str().unwrap().starts_with("Main chat only"), "{main}");
        // one to a page, across every cursor: the same mail in the same order
        let (mut paged, mut cursor) = (Vec::new(), None::<String>);
        loop {
            let mut args = json!({"action": "list", "main_only": true, "limit": 1});
            if let Some(c) = &cursor {
                args["cursor"] = json!(c);
            }
            let (ok, page) = call(args).await;
            assert!(ok, "{page}");
            paged.extend(page["messages"].as_array().unwrap().iter().map(|m| m["id"].as_str().unwrap().to_string()));
            match page["next_cursor"].as_str() {
                Some(c) => cursor = Some(c.to_string()),
                None => break,
            }
            assert!(paged.len() <= whole.len(), "the pages end");
        }
        assert_eq!(paged, whole);
        let (ok, both) = call(json!({"action": "list", "main_only": true, "thread": "auth-fix"})).await;
        assert!(!ok && both.to_string().contains("cannot go together"), "{both}");
    })
    .await;
}

/// Review 2026-12-04 (@threads-astra, Medium): a project's list ignored `main_only` (and `thread`), so a thread's
/// job showed among its main mail, and the two together were not refused there. Through the public tool.
#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_projects_list_keeps_main_only_and_thread_apart() {
    faked(vec![], async {
        let w = world().await;
        let pool: i64 = w.c.query_one("INSERT INTO ot.agents(org_id,name,parent_id,kind,tier,state,scope,born) VALUES($1,'pool',$2,'project','project','live','{}','2026-12-03') RETURNING id", &[&w.org, &w.boss]).await.unwrap().get(0);
        for (uid, body, extra) in [
            ("p-main-1", "main-job-1", json!({"org_inbox": {"uid": "r1", "peer": PEER}})),
            ("p-thread", "thread-job", json!({"org_inbox": {"uid": "r2", "peer": PEER, "hub_thread": "auth-fix"}})),
            ("p-main-2", "main-job-2", json!({"org_inbox": {"uid": "r3", "peer": PEER}})),
            ("p-plain", "from-an-agent", json!({})),
        ] {
            w.c.execute(
                "INSERT INTO ot.mail(uid,org_id,sender,recipient_kind,recipient_agent_id,recipient_name,body,state,extra) VALUES($1,$2,'front','agent',$3,'pool',$4,'pending',$5)",
                &[&uid, &w.org, &pool, &body, &extra],
            )
            .await
            .unwrap();
        }
        let caller = crate::runtime::Caller { org_id: w.org, org_slug: "thread-a".into(), agent_id: w.boss, name: "boss".into() };
        let call = |args: Value| {
            let (w, caller) = (&w, &caller);
            async move {
                let (ok, text) = crate::tools::call_tool(&w.e, caller, "orgtree_inbox", &args, None).await;
                (ok, serde_json::from_str::<Value>(&text).unwrap_or(Value::String(text)))
            }
        };
        let ids = |v: &Value| -> Vec<String> { v["messages"].as_array().unwrap().iter().map(|m| m["message_id"].as_str().unwrap().to_string()).collect() };
        // POSITIVE CONTROL: all four wait, newest first, and the thread's job names its thread
        let (ok, all) = call(json!({"action": "list", "project": "pool"})).await;
        assert!(ok, "{all}");
        assert_eq!(ids(&all), vec!["p-plain", "p-main-2", "p-thread", "p-main-1"], "POSITIVE CONTROL: {all}");
        assert_eq!(all["messages"][2]["thread"], json!("auth-fix"), "{all}");
        // main_only: everything but the thread's job
        let (ok, main) = call(json!({"action": "list", "project": "pool", "main_only": true})).await;
        assert!(ok, "{main}");
        assert_eq!(ids(&main), vec!["p-plain", "p-main-2", "p-main-1"], "{main}");
        assert_eq!(main["main_only"], json!(true));
        assert!(main["note"].as_str().unwrap().contains("Main chat only"), "{main}");
        // thread: that job alone
        let (ok, of) = call(json!({"action": "list", "project": "pool", "thread": "auth-fix"})).await;
        assert!(ok, "{of}");
        assert_eq!(ids(&of), vec!["p-thread"], "{of}");
        // the filter is applied before the page is cut, and the cursor keeps it
        let (_, first) = call(json!({"action": "list", "project": "pool", "main_only": true, "limit": 2})).await;
        assert_eq!(ids(&first), vec!["p-plain", "p-main-2"], "{first}");
        let cursor = first["next_cursor"].as_str().expect("a third main mail waits").to_string();
        let (ok, second) = call(json!({"action": "list", "project": "pool", "main_only": true, "limit": 2, "cursor": cursor})).await;
        assert!(ok, "{second}");
        assert_eq!(ids(&second), vec!["p-main-1"], "{second}");
        assert!(second["next_cursor"].is_null());
        let (ok, other) = call(json!({"action": "list", "project": "pool", "limit": 2, "cursor": cursor})).await;
        assert!(!ok && other.to_string().contains("another caller, project or filter"), "a cursor of a filtered list is for that filter: {other}");
        // both together are refused here too
        let (ok, both) = call(json!({"action": "list", "project": "pool", "main_only": true, "thread": "auth-fix"})).await;
        assert!(!ok && both.to_string().contains("cannot go together"), "{both}");
    })
    .await;
}

/// A hub that answers `/healthz` with these features and 404 to anything else, as a hub from before the thread
/// routes does, and counts what else it was asked.
#[nolog]
async fn http_hub(features: &'static [&'static str]) -> (String, Arc<std::sync::atomic::AtomicUsize>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let asked = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let count = asked.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else { return };
            let mut got = Vec::new();
            loop {
                let mut buf = vec![0u8; 8192];
                let n = socket.read(&mut buf).await.unwrap_or(0);
                got.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&got).to_string();
                let Some((head, body)) = text.split_once("\r\n\r\n") else {
                    if n == 0 { break } else { continue }
                };
                let want = head.to_ascii_lowercase().split("content-length:").nth(1).and_then(|v| v.split_whitespace().next().and_then(|v| v.parse::<usize>().ok())).unwrap_or(0);
                if body.len() >= want || n == 0 {
                    break;
                }
            }
            let text = String::from_utf8_lossy(&got).to_string();
            let asked: Value = text.split_once("\r\n\r\n").and_then(|(_, b)| serde_json::from_str(b).ok()).unwrap_or(Value::Null);
            let (status, body) = if text.starts_with("GET /healthz") {
                ("200 OK", json!({ "ok": true, "features": features }).to_string())
            } else {
                count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                if features.contains(&"threads") && text.starts_with("POST /api/threads/state ") {
                    ("200 OK", json!({ "thread": { "id": asked["thread_ref"], "with": asked["with"], "thread": asked["thread"], "state": asked["state"], "rev": 2, "state_by": asked["slug"] } }).to_string())
                } else if features.contains(&"threads") && text.starts_with("POST /api/threads ") {
                    // a hub with threads makes the thread it is asked for
                    ("200 OK", json!({ "thread": { "id": "t-made", "with": asked["with"], "thread": asked["thread"], "state": "open", "rev": 1, "created_by": asked["slug"] } }).to_string())
                } else {
                    ("404 Not Found", "{\"detail\":\"Not Found\"}".to_string())
                }
            };
            let _ = socket.write_all(format!("HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len()).as_bytes()).await;
            let _ = socket.shutdown().await;
        }
    });
    (address, asked)
}

/// USER 2026-12-04 17:48Z mbbad86631ed1: "opening threads should be refused on a mailhub that doesn't support
/// them", and 17:50Z m2950bea2b35d: "if there are multiple hubs an identity is reachable through, but only one of
/// them supports threads, then prefer that one and don't refuse because any hub doesnt support it".
///
/// Real hubs over HTTP stand in here (no `faked`): one from before Mail hub 2.7.0 (its `/healthz` lists no
/// `threads`, its thread routes are 404) and one that has threads.
#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_hub_without_threads_refuses_a_new_thread_before_anything_is_written() {
    use std::sync::atomic::Ordering::SeqCst;
    let w = world().await;
    let contact = PEER.trim_start_matches("@net:");
    let (old, old_asked) = http_hub(&["busy", "dnd", "last_active"]).await;
    let (new, new_asked) = http_hub(&["busy", "dnd", "last_active", "threads"]).await;
    // what would show a link row written and taken away again: the table's id sequence was never drawn from
    let drawn = || async {
        let rows: i64 = w.c.query_one("SELECT count(*) FROM ot.hub_thread_links", &[]).await.unwrap().get(0);
        let last: Option<i64> = w.c.query_one("SELECT pg_sequence_last_value(pg_get_serial_sequence('ot.hub_thread_links','id')::regclass)", &[]).await.unwrap().get(0);
        (rows, last)
    };
    assert_eq!(drawn().await, (0, None), "POSITIVE CONTROL: a fresh table");

    // 1. the only hub that reaches the contact has no threads: create is refused, and so is a preset
    crate::net::fixture_hubs(&w.e, w.org, OURS, &[("office", &old, Some("2.6.1"), &[contact])]);
    let refused = w.run(&Actor::User, json!({"action": "create", "peer": PEER, "thread": "auth-fix", "agent": "scout"})).await.unwrap_err().to_string();
    assert_eq!(refused, format!("mail hub office (Mail hub 2.6.1) has no thread support: threads need Mail hub 2.7.0 or later. No other connected mail hub of this organization reaches {contact}; nothing was created"));
    let bare = w.run(&Actor::User, json!({"action": "create", "peer": PEER, "thread": "auth-fix"})).await.unwrap_err().to_string();
    assert_eq!(bare, refused, "a thread nobody is bound to is refused the same way");
    w.c.execute("INSERT INTO ot.hub_thread_presets (org_id, name, binder_id, binder_missing, weak_ids) VALUES ($1,'triage',$2,false,$3)", &[&w.org, &w.scout, &vec![w.kid]]).await.unwrap();
    let preset = w.run(&Actor::User, json!({"action": "create", "peer": PEER, "preset": "triage"})).await.unwrap_err().to_string();
    assert_eq!(preset, refused, "a preset makes its thread the same way");
    assert_eq!(drawn().await, (0, None), "nothing was written, not even an intent that was taken away again");
    assert_eq!(old_asked.load(SeqCst), 0, "and the hub was asked for nothing but its features");

    // 2. a second hub reaches the contact and has threads: it is taken, though a plain message takes the first
    //    (hub ids differ per case: a hub's features are remembered per id)
    crate::net::fixture_hubs(&w.e, w.org, OURS, &[("old-first", &old, Some("2.6.1"), &[contact]), ("new-second", &new, Some("2.7.0"), &[contact])]);
    assert_eq!(crate::net::threads::create_hub(&w.e, w.org, PEER).await.unwrap(), "new-second");
    // ... and when it is the one a plain message takes
    crate::net::fixture_hubs(&w.e, w.org, OURS, &[("new-first", &new, Some("2.7.0"), &[contact]), ("old-second", &old, Some("2.6.1"), &[contact])]);
    assert_eq!(crate::net::threads::create_hub(&w.e, w.org, PEER).await.unwrap(), "new-first");
    // a hub with threads that does not reach the contact is no way to it
    crate::net::fixture_hubs(&w.e, w.org, OURS, &[("old-lists", &old, None, &[contact]), ("new-other", &new, Some("2.7.0"), &["sam.77aa01"])]);
    let apart = crate::net::threads::create_hub(&w.e, w.org, PEER).await.unwrap_err().to_string();
    assert!(apart.starts_with("mail hub old-lists (Mail hub 2.6.1) has no thread support: threads need Mail hub 2.7.0 or later. No other connected mail hub"), "{apart}");

    // 3. a hub that cannot be asked is not called a hub without threads
    let gone = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        format!("http://{}", l.local_addr().unwrap())
    };
    crate::net::fixture_hubs(&w.e, w.org, OURS, &[("silent", &gone, Some("2.7.0"), &[contact])]);
    let unasked = w.run(&Actor::User, json!({"action": "create", "peer": PEER, "thread": "auth-fix", "agent": "scout"})).await.unwrap_err().to_string();
    assert_eq!(unasked, format!("mail hub silent (Mail hub 2.7.0) could not be asked whether it has threads (try again shortly). No other connected mail hub of this organization reaches {contact}; nothing was created"));
    assert_eq!(drawn().await, (0, None));
    assert_eq!((old_asked.load(SeqCst), new_asked.load(SeqCst)), (0, 0), "no hub was asked to make anything in all of this");
    let before_control = drawn().await.1;

    // 4. a refused create settles no OTHER create (review 2026-12-04, @threads-astra): an older create's intent,
    //    stale by now and noted for the old hub, is neither asked about again nor dropped
    crate::net::fixture_hubs(&w.e, w.org, OURS, &[("office", &old, Some("2.6.1"), &[contact])]);
    let stale: i64 = w.c
        .query_one(
            "INSERT INTO ot.hub_thread_links (org_id, peer, name, node_id, role, granted_by, pending, create_op, create_hub, granted_at)
             VALUES ($1,$2,'earlier',$3,'primary','@user',true,'op-earlier','office', now() - interval '10 minutes') RETURNING id",
            &[&w.org, &PEER, &w.scout],
        )
        .await.unwrap().get(0);
    let later = w.run(&Actor::User, json!({"action": "create", "peer": PEER, "thread": "auth-fix", "agent": "scout"})).await.unwrap_err().to_string();
    assert_eq!(later, refused);
    let kept: Vec<i64> = w.c.query("SELECT id FROM ot.hub_thread_links WHERE pending AND create_op = 'op-earlier'", &[]).await.unwrap().iter().map(|r| r.get(0)).collect();
    assert_eq!(kept, vec![stale], "the older intent stands as it was");
    assert_eq!(old_asked.load(SeqCst), 0, "and its hub was not asked about it");
    // ... and a GRANT that becomes a create (a request waits for a thread that is not made yet) is refused the
    // same way and settles nothing either (the request is asked under the fake hub so that nobody is started)
    let kid = who(w.kid, "kid");
    faked(vec![], async { w.run(&kid, json!({"action": "request", "peer": PEER, "thread": "wanted", "role": "primary", "reason": "mine to answer"})).await.unwrap() }).await;
    let granted = w.run(&Actor::User, json!({"action": "grant", "peer": PEER, "thread": "wanted", "agent": "kid"})).await.unwrap_err().to_string();
    assert_eq!(granted, refused);
    let kept: Vec<i64> = w.c.query("SELECT id FROM ot.hub_thread_links WHERE pending AND create_op = 'op-earlier'", &[]).await.unwrap().iter().map(|r| r.get(0)).collect();
    assert_eq!(kept, vec![stale], "the older intent stands after the grant too");
    let linked: i64 = w.c.query_one("SELECT count(*) FROM ot.hub_thread_links WHERE name = 'wanted'", &[]).await.unwrap().get(0);
    assert_eq!((linked, old_asked.load(SeqCst)), (0, 0), "nothing was noted for the refused grant, and no hub was asked");
    // a caller with no right to the link is told so, whatever the hubs can do (the right is read first)
    let no_right = w.run(&who(w.leaf, "leaf"), json!({"action": "create", "peer": PEER, "thread": "auth-fix", "agent": "scout"})).await.unwrap_err().to_string();
    assert!(!no_right.contains("thread support"), "{no_right}");
    w.c.execute("DELETE FROM ot.hub_thread_links WHERE id = $1", &[&stale]).await.unwrap();

    // 5. ONE CREATE THROUGH THE TOOL with two hubs: made on the hub with threads, chosen once, and the older hub
    //    (the one a plain message takes) is asked for nothing. Nobody is bound, so nobody is told or started.
    crate::net::fixture_hubs(&w.e, w.org, OURS, &[("old-first", &old, Some("2.6.1"), &[contact]), ("new-second", &new, Some("2.7.0"), &[contact])]);
    let made = w.run(&Actor::User, json!({"action": "create", "peer": PEER, "thread": "release-notes"})).await.unwrap();
    assert_eq!((made["created"].clone(), made["thread"].clone()), (json!(true), json!("release-notes")), "{made}");
    assert_eq!((old_asked.load(SeqCst), new_asked.load(SeqCst)), (0, 1), "one request, to the hub with threads");
    let on: Vec<String> = w.c.query("SELECT hub FROM ot.hub_threads WHERE org_id=$1 AND name='release-notes'", &[&w.org]).await.unwrap().iter().map(|r| r.get(0)).collect();
    assert_eq!(on, vec!["new-second".to_string()]);

    // 6. REOPENING asks only the hubs that have threads (review, @threads-astra): the thread is known on both
    //    (a row kept from when the older endpoint had it); the older hub is named and not asked. Both are in the
    //    organization's saved list: a hub that is not was removed, and is passed over
    w.c.execute("UPDATE ot.orgs SET net = coalesce(net, '{}'::jsonb) || $2 WHERE id = $1",
        &[&w.org, &json!({"hubs": [{"id": "old-first", "address": old, "enabled": true}, {"id": "new-second", "address": new, "enabled": true}]})]).await.unwrap();
    for hub in ["old-first", "new-second"] {
        let t = HubThread { id: "t-held".into(), with: contact.into(), thread: "kept".into(), open: false, rev: 1, created_by: Some(OURS.into()), created_at: None, state_by: Some(OURS.into()), state_at: None, active_at: None, peer_owner: None, picture: None };
        hub_threads::hear_news(&w.e, w.org, hub, OURS, &[News::Is(t)], None).await.unwrap();
    }
    let held = || async {
        w.c.query("SELECT hub, open FROM ot.hub_threads WHERE org_id=$1 AND name='kept' ORDER BY hub", &[&w.org]).await.unwrap().iter().map(|r| (r.get::<_, String>(0), r.get::<_, bool>(1))).collect::<Vec<_>>()
    };
    assert_eq!(held().await, vec![("new-second".to_string(), false), ("old-first".to_string(), false)], "POSITIVE CONTROL: closed on both");
    // through the tool; the hub answers with the thread it was asked about (its `thread_ref`), which is recorded
    let partly = w.run(&Actor::User, json!({"action": "reopen", "peer": PEER, "thread": "kept"})).await.unwrap_err().to_string();
    assert!(partly.contains("was reopened on 1 mail hub(s), but not on: mail hub old-first (it has no thread support: threads need Mail hub 2.7.0 or later)"), "{partly}");
    assert_eq!((old_asked.load(SeqCst), new_asked.load(SeqCst)), (0, 2), "the hub with threads was asked, the other was not");
    assert_eq!(held().await, vec![("new-second".to_string(), true), ("old-first".to_string(), false)], "open where it could be reopened, as it was on the older hub");

    // CONTROL: the measure sees an intent that is written and taken away (a hub that says no after it was asked)
    faked(vec![Err("the hub said no".into())], async {
        let no = w.run(&Actor::User, json!({"action": "create", "peer": PEER, "thread": "auth-fix", "agent": "scout"})).await.unwrap_err().to_string();
        assert!(no.contains("the hub said no"), "{no}");
    })
    .await;
    // (case 4 put one row in by hand: the control must draw past it)
    let (rows, last) = drawn().await;
    assert!(rows == 0 && last > Some(1) && before_control.is_none(), "the sequence was drawn from: {rows} {last:?}");
}

// ------------------------------------------------------------------ several binders (multiple holders allowed)
//
// USER 2026-12-05 11:11:21Z mbfc246671045: "also the setting that enables multiple primary org inbox holders should
// also allow multiple bound agents to a single thread"; m626fc33b89af: "should be symmetrical with how multiple
// primary inbox holders function" (docket threads-allow-several-bound-agents-per-thread-wh). With
// `org_inbox_multi_holder` on, a thread's binders work as the mailbox's holders do.

impl World {
    /// Allow several org-mailbox holders, and with them several binders per thread.
    #[nolog]
    async fn multi(&self, on: bool) {
        self.c.execute("UPDATE ot.orgs SET settings = settings || jsonb_build_object('org_inbox_multi_holder', $2::bool) WHERE id=$1", &[&self.org, &on]).await.unwrap();
    }
    /// Every binder of the thread, by name, sorted.
    #[nolog]
    async fn binders(&self, name: &str) -> Vec<String> {
        let v = hub_threads::get(&self.c, self.org, PEER, name).await.unwrap().expect("the thread is known");
        let mut names: Vec<String> = v.binders.iter().map(|l| l.node.clone()).collect();
        names.sort();
        names
    }
    #[nolog]
    async fn arrive(&self, net_id: &str, name: &str, quoting: &[&str]) {
        let refs: Vec<String> = quoting.iter().map(|s| s.to_string()).collect();
        assert!(crate::domain::orginbox::deliver_inbound_in(&self.e, self.org, PEER, "hello", vec![], net_id, HUB, &refs, Some(name)).await.unwrap());
    }
    #[nolog]
    async fn halt(&self, id: i64, on: bool) {
        let h = if on { Some(json!({"by": "fixture"})) } else { None };
        self.c.execute("UPDATE ot.agents SET halt = $2 WHERE id = $1", &[&id, &h]).await.unwrap();
    }
    /// One of this org's sent messages in the thread, as the send path stores it (`net_id` = `uid`).
    #[nolog]
    async fn sent(&self, uid: &str, name: &str, hub_ref: &str, sender: i64) {
        self.c
            .execute(
                "INSERT INTO ot.org_inbox (uid, org_id, dir, peer, body, net_id, hub, hub_thread, thread_refs, sender_agent_id, state) VALUES ($1, $2, 'out', $3, 'x', $1, $4, $5, $6, $7, 'sent')",
                &[&uid, &self.org, &PEER, &HUB, &name, &json!({ HUB: hub_ref }), &sender],
            )
            .await
            .unwrap();
    }
}

/// Q1, Q7, Q10, Q11: a grant ADDS a binder (no right over the others needed); each binder that can run gets the
/// mail, a halted one only when none can run (then nobody stands in: the thread rule, @coordinator-opus
/// m228aaa56e13c); a revoke names its binder; a binder giving up its own leaves the rest bound. Off: a grant
/// moves, as before.
#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn with_several_holders_allowed_a_grant_adds_a_binder_and_each_gets_the_mail() {
    faked(vec![], async {
        let w = world().await;
        w.multi(true).await;
        let (mid, leaf) = (who(w.mid, "mid"), who(w.leaf, "leaf"));
        w.run(&Actor::User, json!({"action": "create", "peer": PEER, "thread": "pair", "agent": "scout"})).await.unwrap();
        w.known("31", "pair", true, 1).await;
        // `mid` has no right over `scout`: adding `leaf` beside it displaces nobody, so it needs none
        let g = w.run(&mid, json!({"action": "grant", "peer": PEER, "thread": "pair", "agent": "leaf"})).await.unwrap();
        assert_eq!((g["granted"].clone(), g["replaced"].clone()), (json!(true), Value::Null), "{g}");
        assert_eq!(w.binders("pair").await, vec!["leaf", "scout"]);
        assert_eq!(w.mails(w.scout, "moved thread pair").await, 0, "nobody was moved");
        // every binder gets the mail; the holder gets none
        w.arrive("in-both", "pair", &[]).await;
        assert_eq!(w.got("in-both").await, vec!["leaf", "scout"]);
        // a halted binder gets no copy while another can run (as a halted holder)
        w.halt(w.leaf, true).await;
        w.arrive("in-one", "pair", &[]).await;
        assert_eq!(w.got("in-one").await, vec!["scout"]);
        // none can run: every binder keeps a waiting copy, nobody stands in
        w.halt(w.scout, true).await;
        w.arrive("in-wait", "pair", &[]).await;
        assert_eq!(w.got("in-wait").await, vec!["leaf", "scout"]);
        w.halt(w.leaf, false).await;
        w.halt(w.scout, false).await;
        // the view lists them all, the first granted first
        let v = hub_threads::get(&w.c, w.org, PEER, "pair").await.unwrap().unwrap();
        assert_eq!(v.binders.iter().map(|l| l.node.as_str()).collect::<Vec<_>>(), vec!["scout", "leaf"]);
        assert_eq!(v.binder.as_ref().map(|l| l.node.as_str()), Some("scout"), "`binder` stays the first, for older readers");
        assert_eq!(hub_threads::view_json(&v)["binders"].as_array().map(|a| a.len()), Some(2));
        // the view says when the thread's newest message came, for lists that order threads by recency
        assert!(v.last_at.is_some(), "mail arrived in the thread");
        assert!(hub_threads::view_json(&v)["last_at"].is_string());
        // however long the mailbox's history is, that time is one index lookup a thread (migration 0119), never a pass
        // over the threaded rows: 20,000 more messages in the thread, and the plan still names the index only
        w.c.execute(
            "INSERT INTO ot.org_inbox OVERRIDING SYSTEM VALUE
             SELECT (jsonb_populate_record(i, jsonb_build_object('id', i.id + 1000000 + g, 'uid', 'bulk-' || g, 'net_id', 'bulk-' || g,
                       'at', now() - make_interval(hours => 1, secs => g)))).*
               FROM ot.org_inbox i, generate_series(1, 20000) g WHERE i.org_id = $1 AND i.net_id = 'in-one'",
            &[&w.org],
        ).await.unwrap();
        w.c.batch_execute("ANALYZE ot.org_inbox").await.unwrap();
        let plan = w.c
            .query(&format!("EXPLAIN {}", hub_threads::last_at_sql()), &[&w.org, &vec![PEER.to_string()], &vec!["pair".to_string()]])
            .await.unwrap().iter().map(|r| r.get::<_, String>(0)).collect::<Vec<_>>().join("\n");
        assert!(plan.contains("org_inbox_hub_thread_at"), "the newest message is found by its index:\n{plan}");
        assert!(!plan.contains("Seq Scan on org_inbox"), "and never by reading the mailbox through:\n{plan}");
        let again = hub_threads::get(&w.c, w.org, PEER, "pair").await.unwrap().unwrap();
        assert_eq!(again.last_at, v.last_at, "the added history is older: the newest message is the same one");
        // a revoke that names no node is refused when there are several
        let e = w.run(&Actor::User, json!({"action": "revoke", "peer": PEER, "thread": "pair"})).await.unwrap_err();
        assert!(said(&e).contains("several binders"), "{}", said(&e));
        // a binder gives up its own: the others stay bound
        w.run(&leaf, json!({"action": "revoke", "peer": PEER, "thread": "pair", "agent": "leaf"})).await.unwrap();
        assert_eq!(w.binders("pair").await, vec!["scout"]);
        w.arrive("in-after", "pair", &[]).await;
        assert_eq!(w.got("in-after").await, vec!["scout"]);
        // POSITIVE CONTROL, one binder allowed: a grant is a move and needs the right over both
        w.multi(false).await;
        assert!(w.run(&mid, json!({"action": "grant", "peer": PEER, "thread": "pair", "agent": "leaf"})).await.is_err());
        let moved = w.run(&Actor::User, json!({"action": "grant", "peer": PEER, "thread": "pair", "agent": "leaf"})).await.unwrap();
        assert_eq!(moved["replaced"]["name"], json!("scout"), "{moved}");
        assert_eq!(w.binders("pair").await, vec!["leaf"]);
    })
    .await;
}

/// Q2: "replies go back to their owner", as in the mailbox. Among the binders: a reply quoting what a binder sent
/// goes to that binder; quoting the contact's own earlier mail, to the binders that got it; quoting what someone
/// else wrote (a holder), to every binder.
#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn with_several_binders_a_reply_goes_back_to_whoever_wrote_or_got_what_it_quotes() {
    faked(vec![], async {
        let w = world().await;
        w.multi(true).await;
        w.run(&Actor::User, json!({"action": "create", "peer": PEER, "thread": "pair", "agent": "scout"})).await.unwrap();
        w.known("32", "pair", true, 1).await;
        w.run(&Actor::User, json!({"action": "grant", "peer": PEER, "thread": "pair", "agent": "leaf"})).await.unwrap();
        w.arrive("in-plain", "pair", &[]).await;
        assert_eq!(w.got("in-plain").await, vec!["leaf", "scout"], "POSITIVE CONTROL: unquoted mail reaches both");
        // what `scout` wrote: the reply is scout's alone
        w.sent("out-scout", "pair", "32", w.scout).await;
        w.arrive("re-scout", "pair", &["out-scout"]).await;
        assert_eq!(w.got("re-scout").await, vec!["scout"]);
        // the contact's own mail that only `leaf` got (scout was halted then)
        w.halt(w.scout, true).await;
        w.arrive("in-leaf", "pair", &[]).await;
        w.halt(w.scout, false).await;
        assert_eq!(w.got("in-leaf").await, vec!["leaf"], "POSITIVE CONTROL");
        w.arrive("re-leaf", "pair", &["in-leaf"]).await;
        assert_eq!(w.got("re-leaf").await, vec!["leaf"]);
        // what the holder wrote in the thread: no binder owns it, so every binder gets the reply
        w.sent("out-front", "pair", "32", w.front).await;
        w.arrive("re-front", "pair", &["out-front"]).await;
        assert_eq!(w.got("re-front").await, vec!["leaf", "scout"]);
        // a binder that is no longer one owns nothing: the reply goes to those bound now
        w.run(&Actor::User, json!({"action": "revoke", "peer": PEER, "thread": "pair", "agent": "scout"})).await.unwrap();
        w.run(&Actor::User, json!({"action": "grant", "peer": PEER, "thread": "pair", "agent": "kid"})).await.unwrap();
        w.arrive("re-gone", "pair", &["out-scout"]).await;
        assert_eq!(w.got("re-gone").await, vec!["kid", "leaf"]);
    })
    .await;
}

/// Q3, USER 2026-12-05 m8d0e03a58e71: "do send bound agents copies of each other's outbound mail in both threads
/// and the main org inbox". What a binder writes in its thread reaches every OTHER agent binder as one passive
/// copy, and what anyone else writes there (a holder) reaches every agent binder. Each agent binder may write.
#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn every_agent_binder_hears_what_the_others_write_in_its_thread() {
    faked(vec![], async {
        let w = world().await;
        w.multi(true).await;
        w.run(&Actor::User, json!({"action": "create", "peer": PEER, "thread": "pair", "agent": "scout"})).await.unwrap();
        w.known("33", "pair", true, 1).await;
        w.run(&Actor::User, json!({"action": "grant", "peer": PEER, "thread": "pair", "agent": "leaf"})).await.unwrap();
        let plan = |id: i64, name: &'static str| {
            let w = &w;
            async move {
                let mut out = crate::domain::mail::Outgoing::new(crate::domain::mail::From::Agent { id, name: name.into(), generation: 1 }, PEER, "hi");
                out.thread = Some("pair".into());
                let t = hub_threads::thread_of_send(&w.e, w.org, &out, &format!("net:{WITH}")).await.unwrap().expect("the send names a thread");
                hub_threads::plan_send(&w.e, w.org, (id, name), &t, None, false).await
            }
        };
        let copied = |id: i64, name: &'static str, row: &'static str| {
            let w = &w;
            async move {
                let p = plan(id, name).await.unwrap_or_else(|e| panic!("{name} writes in its thread: {}", said(&e)));
                let mut to = hub_threads::copy_to_binder(&w.c, w.org, &p, name, Some(id), row, "hi", &[]).await.unwrap();
                to.sort();
                to
            }
        };
        assert_eq!(copied(w.scout, "scout", "o1").await, vec![w.leaf], "a binder's mail: one passive copy to the other binder, none to itself");
        assert_eq!(copied(w.leaf, "leaf", "o2").await, vec![w.scout], "and the other way");
        let mut both = vec![w.scout, w.leaf];
        both.sort();
        assert_eq!(copied(w.front, "front", "o3").await, both, "the holder's mail: one passive copy to each binder");
        assert!(plan(w.kid, "kid").await.is_err(), "POSITIVE CONTROL: no link, no write");
    })
    .await;
}

/// Q4: with several holders allowed, every holder gets the mailbox's mail, so the first mail of an unbound thread
/// binds every holder (one with a weak link to the thread is passed over).
#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn with_several_holders_the_first_mail_binds_every_holder() {
    faked(vec![], async {
        let w = world().await;
        w.multi(true).await;
        w.c.execute("INSERT INTO ot.audiences (org_id, grantee, grantor, reason) VALUES ($1,'mid','@extern','fixture')", &[&w.org]).await.unwrap();
        w.run(&Actor::User, json!({"action": "create", "peer": PEER, "thread": "loose"})).await.unwrap();
        w.known("34", "loose", true, 1).await;
        w.arrive("in-first", "loose", &[]).await;
        assert_eq!(w.binders("loose").await, vec!["front", "mid"]);
        assert_eq!(w.got("in-first").await, vec!["front", "mid"]);
        assert_eq!(w.mails(w.mid, "had no binder when mail arrived").await, 1, "each new binder is told once");
        // a holder with a weak link to the thread is passed over
        w.run(&Actor::User, json!({"action": "create", "peer": PEER, "thread": "loose-2", "agent": "mid", "role": "weak"})).await.unwrap();
        w.known("35", "loose-2", true, 1).await;
        w.arrive("in-first-2", "loose-2", &[]).await;
        assert_eq!(w.binders("loose-2").await, vec!["front"]);
        // POSITIVE CONTROL, one holder allowed: one binder, as before
        w.multi(false).await;
        w.run(&Actor::User, json!({"action": "create", "peer": PEER, "thread": "loose-3"})).await.unwrap();
        w.known("36", "loose-3", true, 1).await;
        w.arrive("in-first-3", "loose-3", &[]).await;
        assert_eq!(w.binders("loose-3").await.len(), 1);
    })
    .await;
}

/// Q5: listening while ANY binder can take the mail; active now while ANY binder is in a turn.
#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_thread_with_several_binders_listens_while_any_of_them_can() {
    faked(vec![], async {
        let w = world().await;
        w.multi(true).await;
        w.run(&Actor::User, json!({"action": "create", "peer": PEER, "thread": "pair", "agent": "scout"})).await.unwrap();
        w.known("37", "pair", true, 1).await;
        w.run(&Actor::User, json!({"action": "grant", "peer": PEER, "thread": "pair", "agent": "leaf"})).await.unwrap();
        let side = |busy: Vec<i64>| {
            let w = &w;
            async move {
                let set: std::collections::BTreeSet<i64> = busy.into_iter().collect();
                hub_threads::our_side(&w.c, w.org, true, &set).await.unwrap().bound[&(PEER.to_string(), "pair".to_string())]
            }
        };
        assert_eq!(w.binders("pair").await, vec!["leaf", "scout"], "the grant added leaf beside scout; it did not replace it");
        // the FIRST binder alone can run: a grant that replaced scout with leaf would stop listening here
        w.halt(w.leaf, true).await;
        assert_eq!(side(vec![w.scout]).await, (true, true), "the second binder is halted; the first can run and is in a turn");
        assert_eq!(side(vec![]).await, (true, false));
        // the second binder alone can run
        w.halt(w.leaf, false).await;
        w.halt(w.scout, true).await;
        assert_eq!(side(vec![w.leaf]).await, (true, true), "the first binder is halted; the second can run and is in a turn");
        assert_eq!(side(vec![]).await, (true, false));
        w.halt(w.leaf, true).await;
        assert!(!side(vec![]).await.0, "POSITIVE CONTROL: neither can run");
    })
    .await;
}

/// Q8: as with holders, several-holder mode is not turned off while a thread still has several binders: the
/// refusal names them, and the engine never picks a survivor.
#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn several_holder_mode_stays_on_while_a_thread_has_several_binders() {
    faked(vec![], async {
        let w = world().await;
        w.multi(true).await;
        w.run(&Actor::User, json!({"action": "create", "peer": PEER, "thread": "pair", "agent": "scout"})).await.unwrap();
        w.known("38", "pair", true, 1).await;
        assert!(hub_threads::several_binders(&w.c, w.org).await.unwrap().is_empty(), "POSITIVE CONTROL: one binder");
        w.run(&Actor::User, json!({"action": "grant", "peer": PEER, "thread": "pair", "agent": "leaf"})).await.unwrap();
        let many = hub_threads::several_binders(&w.c, w.org).await.unwrap();
        assert_eq!(many, vec![format!("pair with {PEER} (2 binders)")]);
        let e = crate::domain::orginbox::may_leave_multi_holder(&w.c, w.org).await.unwrap_err();
        assert!(said(&e).contains("revoke extra thread binders before disabling multi-holder mode") && said(&e).contains("pair with"), "{}", said(&e));
        w.run(&Actor::User, json!({"action": "revoke", "peer": PEER, "thread": "pair", "agent": "leaf"})).await.unwrap();
        crate::domain::orginbox::may_leave_multi_holder(&w.c, w.org).await.expect("one binder each: it may be turned off");
        assert_eq!(w.binders("pair").await, vec!["scout"], "nothing was chosen for anyone");
    })
    .await;
}

/// USER 2026-12-05 m8d0e03a58e71 (b): with several holders allowed, what one primary holder writes to an outside
/// party in the main conversation reaches every OTHER agent holder as one passive copy (new for holders). Nothing
/// for a non-holder's send, nothing with one holder allowed, no job for a project holder.
#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn with_several_holders_each_agent_holder_hears_what_the_others_send() {
    let w = world().await;
    w.multi(true).await;
    w.c.execute("INSERT INTO ot.audiences (org_id, grantee, grantor, reason) VALUES ($1,'mid','@extern','fixture')", &[&w.org]).await.unwrap();
    let project: i64 = w.c.query_one("INSERT INTO ot.agents(org_id,name,kind,tier,state,scope,born) VALUES($1,'pool','project','project','live','{}','2026-12-05') RETURNING id", &[&w.org]).await.unwrap().get(0);
    w.c.execute("INSERT INTO ot.audiences (org_id, grantee, grantor, reason) VALUES ($1,'pool','@extern','fixture')", &[&w.org]).await.unwrap();
    let copied = |id: i64, by: &'static str, row: &'static str| {
        let w = &w;
        async move {
            let mut to = crate::domain::orginbox::copy_to_holders(&w.c, w.org, true, PEER, by, Some(id), row, "hello", &[]).await.unwrap();
            to.sort();
            to
        }
    };
    assert_eq!(copied(w.front, "front", "h1").await, vec![w.mid], "the other agent holder; never the sender; no job for the project");
    assert_eq!(copied(w.mid, "mid", "h2").await, vec![w.front]);
    assert_eq!(copied(w.boss, "boss", "h3").await, Vec::<i64>::new(), "a top-level agent that holds nothing: no copies");
    let note: Value = w.c.query_one("SELECT extra FROM ot.mail WHERE org_id=$1 AND recipient_agent_id=$2 AND extra->'holder_copy'->>'org_row'='h1'", &[&w.org, &w.mid]).await.unwrap().get(0);
    let line = hub_threads::copy_note(&note).expect("the copy says why it is there");
    assert!(line.contains("front wrote this to") && line.contains("No reply is expected"), "{line}");
    let notice: bool = w.c.query_one("SELECT notice FROM ot.mail WHERE org_id=$1 AND recipient_agent_id=$2 AND extra->'holder_copy'->>'org_row'='h1'", &[&w.org, &w.mid]).await.unwrap().get(0);
    assert!(notice, "a passive copy: it wakes nobody");
    let jobs: i64 = w.c.query_one("SELECT count(*) FROM ot.mail WHERE org_id=$1 AND recipient_agent_id=$2", &[&w.org, &project]).await.unwrap().get(0);
    assert_eq!(jobs, 0);
    // POSITIVE CONTROL, one holder allowed: nothing
    assert_eq!(crate::domain::orginbox::copy_to_holders(&w.c, w.org, false, PEER, "front", Some(w.front), "h4", "hello", &[]).await.unwrap(), Vec::<i64>::new());
}

/// Q10, @coordinator-opus m9bd3b8f6ee80: a template preset with several binders binds them all where several
/// holders are allowed; with one allowed, it needs agent= or project= to name the one binder, and is refused
/// otherwise. The Threads tab's list shows every binder of a preset.
#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_preset_with_several_binders_binds_them_all_or_asks_for_the_one() {
    faked(vec![], async {
        let w = world().await;
        let preset = |name: &'static str| {
            let w = &w;
            async move {
                w.c.execute(
                    "INSERT INTO ot.hub_thread_presets (org_id, name, binder_id, binder_missing, weak_ids, more_binder_ids) VALUES ($1,$2,$3,false,'{}',$4)",
                    &[&w.org, &name, &w.scout, &vec![w.leaf]],
                )
                .await
                .unwrap();
            }
        };
        preset("pair").await;
        let listed = presets_json(&w.c, w.org).await.unwrap();
        let names: Vec<&str> = listed[0]["binders"].as_array().expect("every binder of the preset").iter().filter_map(|b| b["name"].as_str()).collect();
        assert_eq!(names, vec!["scout", "leaf"]);
        // several holders allowed: both are bound
        w.multi(true).await;
        w.run(&Actor::User, json!({"action": "create", "peer": PEER, "preset": "pair"})).await.unwrap();
        w.known("41", "pair", true, 1).await;
        assert_eq!(w.binders("pair").await, vec!["leaf", "scout"]);
        // one allowed: refused unless the one binder is named
        w.multi(false).await;
        preset("solo").await;
        let e = w.run(&Actor::User, json!({"action": "create", "peer": PEER, "preset": "solo"})).await.unwrap_err();
        assert!(said(&e).contains("2 binders") && said(&e).contains("agent=<name> or project=<name>"), "{}", said(&e));
        w.run(&Actor::User, json!({"action": "create", "peer": PEER, "preset": "solo", "agent": "leaf"})).await.unwrap();
        w.known("42", "solo", true, 1).await;
        assert_eq!(w.binders("solo").await, vec!["leaf"]);
    })
    .await;
}

/// Follow-up #1a: `status_report` / `active_for_hub` must emit each hub's originating `thread_ref`
/// (`ot.hub_threads.hub_ref`) on both live (`active: true`) and inactive (`active: false`) entries so
/// delayed reports for a reused thread name are dropped end-to-end.
#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn status_report_emits_hub_thread_ref_on_active_and_inactive_entries() {
    faked(vec![], async {
        let w = world().await;
        w.known("101", "live-t", true, 1).await;
        w.known("202", "idle-t", true, 1).await;
        w.c.execute(
            "INSERT INTO ot.hub_thread_links (org_id, peer, name, node_id, role, granted_by, pending)
             VALUES ($1, $2, 'live-t', $3, 'primary', '@user', false),
                    ($1, $2, 'idle-t', $4, 'primary', '@user', false)",
            &[&w.org, &PEER, &w.scout, &w.mid],
        )
        .await
        .unwrap();
        let mark = chrono::DateTime::parse_from_rfc3339("2026-12-05T14:00:00.000Z")
            .unwrap()
            .with_timezone(&chrono::Utc);
        w.c.execute(
            "UPDATE ot.hub_threads SET our_active_at = $2 WHERE org_id = $1 AND name IN ('live-t', 'idle-t')",
            &[&w.org, &mark],
        )
        .await
        .unwrap();
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        w.e.agents.map.pin().insert(
            w.scout,
            Arc::new(crate::runtime::AgentHandle {
                id: w.scout,
                org_id: w.org,
                tx,
                view: arc_swap::ArcSwap::from_pointee(json!({ "busy": true })),
                helpers: arc_swap::ArcSwap::from_pointee(json!({ "count": 0, "items": [], "truncated": false })),
            }),
        );

        let report = hub_threads::status_report(&w.e, w.org).await.unwrap();
        let payload = report.active_for_hub(HUB);
        assert_eq!(
            payload[WITH]["live-t"]["active"],
            json!(true),
            "live-t must be reported active: {payload}"
        );
        assert_eq!(
            payload[WITH]["live-t"]["thread_ref"],
            json!("101"),
            "live-t must carry originating hub_ref as thread_ref: {payload}"
        );
        assert_eq!(
            payload[WITH]["idle-t"]["active"],
            json!(false),
            "idle-t must be reported inactive with active_at: {payload}"
        );
        assert_eq!(
            payload[WITH]["idle-t"]["thread_ref"],
            json!("202"),
            "idle-t must carry originating hub_ref as thread_ref: {payload}"
        );
    })
    .await;
}

/// Follow-up #10: a hub's clock offset learned from `/healthz` or `/api/poll` must persist in
/// PostgreSQL so restarting the engine while a fast-clock hub remains offline still normalizes
/// its cached `peer_active_at` instead of falling back to offset 0 and outranking a genuinely
/// newer observation from another hub.
#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn persisted_hub_clock_offset_survives_restart_while_fast_hub_is_offline() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let w = world().await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let fast_url = format!("http://{}", listener.local_addr().unwrap());
    let srv = tokio::spawn(async move {
        if let Ok((mut stream, _)) = listener.accept().await {
            let mut buf = [0u8; 2048];
            let _ = stream.read(&mut buf).await;
            let fast_now = chrono::Utc::now().timestamp_millis() + 600_000; // +10 minutes fast
            let body = format!(
                r#"{{"ok":true,"name":"fast","version":"2.8.0","features":["last_active","threads","client_kinds"],"now":{fast_now}}}"#
            );
            let resp = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(resp.as_bytes()).await;
        }
    });

    // Learn +10m clock offset for h-fast via production /healthz reader
    let feats = crate::net::presence::hub_features_known(&w.e, w.org, "h-fast", &fast_url).await;
    assert!(feats.is_some_and(|f| f.client_kinds), "expected healthz features from fast hub stub");
    srv.abort();

    let ts = |s: &str| chrono::DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&chrono::Utc);
    // h-fast (+10m) reported 12:10Z (= 12:00Z real); h-true (0ms) reported 12:05Z (= 12:05Z real, 5m newer)
    w.c.execute(
        "INSERT INTO ot.hub_threads (org_id, hub, peer, name, hub_ref, open, rev, peer_active_now, peer_active_at)
         VALUES ($1, 'h-fast', $2, 'skew', '1', true, 1, false, $3),
                ($1, 'h-true', $2, 'skew', '2', true, 1, false, $4)",
        &[&w.org, &PEER, &ts("2026-12-05T12:10:00.000Z"), &ts("2026-12-05T12:05:00.000Z")],
    )
    .await
    .unwrap();

    // Simulate engine restart while h-fast stays offline: in-memory clock_offsets is empty,
    // only h-true (0ms) is live in ctx.
    w.e.net.clock_offsets.pin().clear();
    let mut ctx = crate::domain::hub_threads::ViewContext::default();
    ctx.clock_offsets_ms.insert("h-true".into(), 0);

    let listed = hub_threads::list_with(&w.c, w.org, Some(PEER), &ctx).await.unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(
        listed[0].peer_active_at,
        Some(ts("2026-12-05T12:05:00.000Z")),
        "after restart with fast hub offline, persisted +10m offset must keep genuinely newer h-true (12:05Z) ahead of raw h-fast (12:10Z)"
    );
}

/// Follow-up #6: if a saved completed turn for a bound-project worker (ACK or round-robin) or
/// unbound mailbox holder exists without its `ot.hub_threads.our_active_at` mark (e.g. crash/restart
/// or replay), `status_report` must idempotently catch up those real turn ends while ignoring
/// recovery-closed turns and turns earlier than a thread's creation.
#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn status_report_catches_up_saved_worker_and_holder_turns_excluding_recovery() {
    let w = world().await;
    let ts = |s: &str| chrono::DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&chrono::Utc);
    let t0 = ts("2026-12-05T10:00:00.000Z");
    let t1_start = ts("2026-12-05T10:01:00.000Z");
    let t1 = ts("2026-12-05T10:02:00.000Z");
    let t2_start = ts("2026-12-05T10:03:00.000Z");
    let t2 = ts("2026-12-05T10:04:00.000Z");
    let t3_start = ts("2026-12-05T10:05:00.000Z");
    let t3 = ts("2026-12-05T10:06:00.000Z");
    let t4 = ts("2026-12-05T10:10:00.000Z");
    let t5_start = ts("2026-12-05T10:11:00.000Z");
    let t5 = ts("2026-12-05T10:12:00.000Z");

    let project: i64 = w.c
        .query_one(
            "INSERT INTO ot.agents(org_id,name,kind,tier,state,scope,born) VALUES($1,'intake','project','project','live','{}','2026-12-03') RETURNING id",
            &[&w.org],
        )
        .await
        .unwrap()
        .get(0);

    // Insert 4 open hub threads with our_active_at = NULL
    w.c.execute(
        "INSERT INTO ot.hub_threads (org_id, hub, peer, name, hub_ref, open, rev, created_at)
         VALUES ($1, $2, $3, 'proj-ack', '1', true, 1, $4),
                ($1, $2, $3, 'proj-rr', '2', true, 1, $4),
                ($1, $2, $3, 'unbound-ok', '3', true, 1, $4),
                ($1, $2, $3, 'unbound-recovery', '4', true, 1, $5)",
        &[&w.org, &HUB, &PEER, &t0, &t4],
    )
    .await
    .unwrap();

    let ack_link: i64 = w.c
        .query_one(
            "INSERT INTO ot.hub_thread_links (org_id, peer, name, node_id, role, granted_by, granted_at, pending)
             VALUES ($1, $2, 'proj-ack', $3, 'primary', '@user', $4, false) RETURNING id",
            &[&w.org, &PEER, &project, &t0],
        )
        .await
        .unwrap()
        .get(0);
    let rr_link: i64 = w.c
        .query_one(
            "INSERT INTO ot.hub_thread_links (org_id, peer, name, node_id, role, granted_by, granted_at, pending)
             VALUES ($1, $2, 'proj-rr', $3, 'primary', '@user', $4, false) RETURNING id",
            &[&w.org, &PEER, &project, &t0],
        )
        .await
        .unwrap()
        .get(0);

    // 1. ACK worker (scout) finished turn at t1 on ack_link
    let _scout_turn: i64 = w.c
        .query_one(
            "INSERT INTO ot.turns (agent_id, started_at, ended_at, killed) VALUES ($1, $2, $3, false) RETURNING id",
            &[&w.scout, &t1_start, &t1],
        )
        .await
        .unwrap()
        .get(0);
    w.c.execute(
        "INSERT INTO ot.mail (uid, org_id, sender, recipient_kind, recipient_agent_id, recipient_name, body, state, extra)
         VALUES ('job-ack', $1, $2, 'agent', $3, 'intake', 'ack work', 'read', $4)",
        &[
            &w.org,
            &PEER,
            &project,
            &json!({
                "org_inbox": { "thread_link": ack_link },
                "claimed": { "by_id": w.scout, "ack": true, "at": crate::util::iso(t1_start), "acked_at": crate::util::iso(t1) }
            }),
        ],
    )
    .await
    .unwrap();

    // 2. Round-robin worker (kid) finished turn at t2 on rr_link
    let kid_turn: i64 = w.c
        .query_one(
            "INSERT INTO ot.turns (agent_id, started_at, ended_at, killed) VALUES ($1, $2, $3, false) RETURNING id",
            &[&w.kid, &t2_start, &t2],
        )
        .await
        .unwrap()
        .get(0);
    w.c.execute(
        "INSERT INTO ot.mail (uid, org_id, sender, recipient_kind, recipient_agent_id, recipient_name, body, state, extra)
         VALUES ('job-rr', $1, $2, 'agent', $3, 'intake', 'rr work', 'read', $4)",
        &[
            &w.org,
            &PEER,
            &project,
            &json!({
                "org_inbox": { "thread_link": rr_link },
                "claimed": { "by_id": w.kid, "ack": false }
            }),
        ],
    )
    .await
    .unwrap();
    w.c.execute(
        "INSERT INTO ot.mail (uid, org_id, sender, recipient_kind, recipient_agent_id, recipient_name, body, state, turn_id, extra)
         VALUES ('copy-rr', $1, $2, 'agent', $3, 'kid', 'rr work', 'delivered', $4, $5)",
        &[
            &w.org,
            &PEER,
            &w.kid,
            &kid_turn,
            &json!({ "hub_thread": "proj-rr", "outside_job": "job-rr" }),
        ],
    )
    .await
    .unwrap();

    // 3. Unbound mailbox holder (front): real turn at t3 + later recovery-closed turn at t5
    w.c.execute(
        "INSERT INTO ot.turns (agent_id, started_at, ended_at, killed, error)
         VALUES ($1, $2, $3, false, NULL),
                ($1, $4, $5, true, 'the engine stopped during this turn')",
        &[&w.front, &t3_start, &t3, &t5_start, &t5],
    )
    .await
    .unwrap();

    let report = hub_threads::status_report(&w.e, w.org).await.unwrap();
    let payload = report.active_for_hub(HUB);
    assert_eq!(
        payload[WITH]["proj-ack"]["active_at"],
        json!(crate::util::iso(t1)),
        "ACK bound-project worker completed turn must be caught up: {payload}"
    );
    assert_eq!(
        payload[WITH]["proj-rr"]["active_at"],
        json!(crate::util::iso(t2)),
        "round-robin bound-project worker completed turn must be caught up: {payload}"
    );
    assert_eq!(
        payload[WITH]["unbound-ok"]["active_at"],
        json!(crate::util::iso(t3)),
        "unbound mailbox holder completed turn must be caught up (excluding recovery turn t5): {payload}"
    );
    assert!(
        payload[WITH].get("unbound-recovery").is_none(),
        "recovery-closed turn t5 and pre-creation turn t3 must not stamp unbound-recovery: {payload}"
    );
}

/// The report runs in every network pass: with a thread bound to a project and one nobody is bound to, it
/// finds the workers' last turns without reading `ot.mail` from end to end, and says the same times.
#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn status_report_never_reads_the_whole_mail_table() {
    let w = world().await;
    let ts = |s: &str| chrono::DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&chrono::Utc);
    let project: i64 = w
        .c
        .query_one("INSERT INTO ot.agents(org_id,name,kind,tier,state,scope,born) VALUES($1,'intake','project','project','live','{}','2026-12-03') RETURNING id", &[&w.org])
        .await
        .unwrap()
        .get(0);
    w.c.execute(
        "INSERT INTO ot.hub_threads (org_id, hub, peer, name, hub_ref, open, rev, created_at)
         VALUES ($1, $2, $3, 'bound', '1', true, 1, $4), ($1, $2, $3, 'free', '2', true, 1, $4)",
        &[&w.org, &HUB, &PEER, &ts("2026-12-01T00:00:00.000Z")],
    )
    .await
    .unwrap();
    let link: i64 = w
        .c
        .query_one(
            "INSERT INTO ot.hub_thread_links (org_id, peer, name, node_id, role, granted_by, granted_at, pending)
             VALUES ($1, $2, 'bound', $3, 'primary', '@user', $4, false) RETURNING id",
            &[&w.org, &PEER, &project, &ts("2026-12-01T00:00:00.000Z")],
        )
        .await
        .unwrap()
        .get(0);
    // a year of ordinary mail; 2000 turns each of two workers, a minute apart; 2000 finished jobs of the
    // project, each acked in one of them: scout's of the bound thread, kid's of the mailbox's own mail
    w.c.batch_execute(&format!(
        "INSERT INTO ot.mail (uid, org_id, sender, recipient_kind, recipient_agent_id, recipient_name, body, state)
           SELECT 'filler-' || g, {org}, 'x', 'agent', {front}, 'front', repeat('word ', 60), 'read' FROM generate_series(1, 150000) g;
         INSERT INTO ot.turns (agent_id, started_at, ended_at)
           SELECT a, '2026-12-02T00:00Z'::timestamptz + g * interval '1 minute', '2026-12-02T00:00:30Z'::timestamptz + g * interval '1 minute'
             FROM generate_series(1, 2000) g, unnest(ARRAY[{scout}, {kid}]::bigint[]) a;
         INSERT INTO ot.mail (uid, org_id, sender, recipient_kind, recipient_agent_id, recipient_name, body, state, extra)
           SELECT 'job-' || a || '-' || g, {org}, 'x', 'agent', {project}, 'intake', 'job', 'read', jsonb_build_object(
                    'org_inbox', CASE WHEN a = {scout} THEN jsonb_build_object('thread_link', {link}) ELSE '{{\"uid\":\"o\"}}' END,
                    'claimed', jsonb_build_object('by_id', a, 'ack', true, 'at', '2026-12-02T00:00:10Z'::timestamptz + g * interval '1 minute',
                                                  'acked_at', '2026-12-02T00:00:20Z'::timestamptz + g * interval '1 minute'))
             FROM generate_series(1, 1000) g, unnest(ARRAY[{scout}, {kid}]::bigint[]) a;
         ANALYZE;",
        org = w.org, front = w.front, scout = w.scout, kid = w.kid,
    ))
    .await
    .unwrap();
    // other sessions' counts arrive within ten idle seconds
    let counted = || async {
        tokio::time::sleep(std::time::Duration::from_secs(12)).await;
        w.c.query_one("SELECT seq_tup_read FROM pg_stat_user_tables WHERE schemaname = 'ot' AND relname = 'mail'", &[]).await.unwrap().get::<_, i64>(0)
    };
    let before = counted().await;
    let t = std::time::Instant::now();
    let report = hub_threads::status_report(&w.e, w.org).await.unwrap();
    let took = t.elapsed();
    let read = counted().await - before;
    let payload = report.active_for_hub(HUB);
    // the turn each worker acked its last job in, not its later turns
    let last = json!(crate::util::iso(ts("2026-12-02T16:40:30.000Z")));
    assert_eq!((&payload[WITH]["bound"]["active_at"], &payload[WITH]["free"]["active_at"]), (&last, &last), "{payload}");
    eprintln!("status_report took {took:?} and read {read} mail rows in table scans");
    assert!(read < 1000, "{read} rows of ot.mail read in table scans, in {took:?}");
}

/// Follow-up #8a: `our_side` must read all primary thread bindings in bounded queries rather than
/// stopping at `LIMIT 2000`, so the 2,001st binding's live binder is never dropped to the idle mailbox default.
#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn our_side_reads_beyond_2000_primary_bindings() {
    let w = world().await;
    // Bulk-insert 2,000 primary bindings for idle `mid`, then the 2,001st for `scout`.
    w.c.execute(
        "INSERT INTO ot.hub_thread_links (org_id, peer, name, node_id, role, granted_by, pending)
         SELECT $1, $2, 't-' || lpad(g::text, 4, '0'), $3, 'primary', '@user', false
           FROM generate_series(1, 2000) AS g",
        &[&w.org, &PEER, &w.mid],
    )
    .await
    .unwrap();
    w.c.execute(
        "INSERT INTO ot.hub_thread_links (org_id, peer, name, node_id, role, granted_by, pending)
         VALUES ($1, $2, 't-2001', $3, 'primary', '@user', false)",
        &[&w.org, &PEER, &w.scout],
    )
    .await
    .unwrap();

    // Only scout (bound to the 2,001st thread) is mid-turn; mailbox holder `front` is idle.
    let busy: std::collections::BTreeSet<i64> = [w.scout].into_iter().collect();
    let ours = hub_threads::our_side(&w.c, w.org, false, &busy).await.unwrap();
    assert_eq!(ours.bound.len(), 2001, "all 2,001 primary bindings must be loaded");
    assert_eq!(
        ours.bound.get(&(PEER.to_string(), "t-2001".to_string())),
        Some(&(true, true)),
        "2,001st binding must retain active_now=true instead of disappearing past LIMIT 2000"
    );
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn thread_pictures_enforce_permissions_turnover_tombstone_and_cache_invalidation() {
    faked(vec![], async {
        let w = world().await;
        // Place a valid PNG inside the org's shared notes folder (readable by every agent via docs::readable)
        // and another outside every agent's folder scope to verify scope enforcement.
        let img_dir = w.e.cfg.org_notes_dir("thread-a");
        std::fs::create_dir_all(&img_dir).unwrap();
        let png_path = img_dir.join("badge.png");
        let outside_dir = std::env::temp_dir().join(format!("ot-tp-outside-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&outside_dir).unwrap();
        let outside_png = outside_dir.join("secret.png");
        let mut png_bytes = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut png_bytes, 4, 4);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            enc.write_header().unwrap().write_image_data(&[42; 64]).unwrap();
        }
        std::fs::write(&png_path, &png_bytes).unwrap();
        std::fs::write(&outside_png, &png_bytes).unwrap();

        // Bind thread "art" to scout, give kid a weak link; leaf is unrelated.
        w.known("t1", "art", true, 1).await;
        w.run(&Actor::User, json!({"action": "grant", "peer": PEER, "thread": "art", "agent": "scout"})).await.unwrap();
        w.run(&Actor::User, json!({"action": "grant", "peer": PEER, "thread": "art", "agent": "kid", "role": "weak"})).await.unwrap();

        // Weak link and unrelated agent are refused (same Forbidden, cannot probe or set).
        let weak_err = w.run(&who(w.kid, "kid"), json!({"action": "picture", "peer": PEER, "thread": "art", "picture": png_path.to_string_lossy()})).await.unwrap_err();
        assert!(said(&weak_err).contains("weak link"), "{}", said(&weak_err));
        let other_err = w.run(&who(w.leaf, "leaf"), json!({"action": "picture", "peer": PEER, "thread": "art", "remove": true})).await.unwrap_err();
        assert!(said(&other_err).contains("may not change the picture"), "{}", said(&other_err));

        // Bound agent cannot read an image outside its folder scope.
        let scope_err = w.run(&who(w.scout, "scout"), json!({"action": "picture", "peer": PEER, "thread": "art", "picture": outside_png.to_string_lossy()})).await.unwrap_err();
        assert!(said(&scope_err).contains("outside your working folder"), "{}", said(&scope_err));

        // Actor::User cannot pass a local host file path through action=picture.
        let user_path_err = w.run(&Actor::User, json!({"action": "picture", "peer": PEER, "thread": "art", "picture": png_path.to_string_lossy()})).await.unwrap_err();
        assert!(said(&user_path_err).contains("agents only"), "{}", said(&user_path_err));

        // Bound agent scout sets the picture from its readable folder; bytes stay out of tool output and audit.
        let set_out = w.run(&who(w.scout, "scout"), json!({"action": "picture", "peer": PEER, "thread": "art", "picture": png_path.to_string_lossy()})).await.unwrap();
        assert_eq!(set_out["updated"], json!(true));
        assert_eq!(set_out["removed"], json!(false));
        assert!(set_out["picture"]["sha256"].is_string(), "{set_out}");
        assert!(set_out["picture"].get("data").is_none(), "tool output must not carry image bytes: {set_out}");

        let view = hub_threads::get(&w.c, w.org, PEER, "art").await.unwrap().unwrap();
        let meta1 = view.picture.clone().expect("active picture meta exposed on ThreadView");
        let cached = crate::net::threads::get_picture(&w.e, w.org, PEER, "art").await.unwrap().expect("cached PNG served");
        assert_eq!(cached.meta.sha256, meta1.sha256);
        assert!(cached.data.is_some());

        // Cross-hub tombstone wins over an older active picture on another hub.
        let older_pic = HubThread {
            id: "t2".into(), with: WITH.into(), thread: "art".into(), open: true, rev: 1,
            created_by: Some(OURS.into()), created_at: None, state_by: Some(OURS.into()), state_at: None,
            active_at: None, peer_owner: Some("owner-a".into()), picture: Some(meta1.clone()),
        };
        hub_threads::hear_news(&w.e, w.org, "hub2", OURS, &[News::Is(older_pic)], None).await.unwrap();
        // Remove via user (Actor::User remove=true is allowed).
        let rem_out = w.run(&Actor::User, json!({"action": "picture", "peer": PEER, "thread": "art", "remove": true})).await.unwrap();
        assert_eq!(rem_out["removed"], json!(true));
        assert!(rem_out["picture"].is_null(), "{rem_out}");
        let view_after = hub_threads::get(&w.c, w.org, PEER, "art").await.unwrap().unwrap();
        assert!(view_after.picture.is_none(), "removed picture must surface as None across hubs");
        let cached_rows: i64 = w.c.query_one("SELECT count(*) FROM ot.hub_thread_pictures WHERE org_id = $1", &[&w.org]).await.unwrap().get(0);
        assert_eq!(cached_rows, 0, "removal clears cached bytes");

        // Re-set via desktop prepared bytes, then verify thread incarnation turnover (new hub_ref) drops metadata and cache.
        let prepared = crate::profile_pictures::image::prepare(Some(png_bytes.clone()), Default::default()).await.unwrap();
        let saved = set_picture_prepared(&w.e, w.org, &Actor::User, PEER, "art", prepared).await.unwrap();
        assert!(saved.meta.sha256.is_some());
        let cached_before: i64 = w.c.query_one("SELECT count(*) FROM ot.hub_thread_pictures WHERE org_id = $1 AND hub = $2", &[&w.org, &HUB]).await.unwrap().get(0);
        assert_eq!(cached_before, 1);
        let replaced = HubThread {
            id: "t1-new".into(), with: WITH.into(), thread: "art".into(), open: true, rev: 1,
            created_by: Some(OURS.into()), created_at: None, state_by: Some(OURS.into()), state_at: None,
            active_at: None, peer_owner: Some("owner-b".into()), picture: None,
        };
        hub_threads::hear_news(&w.e, w.org, HUB, OURS, &[News::Is(replaced)], None).await.unwrap();
        let cached_after: i64 = w.c.query_one("SELECT count(*) FROM ot.hub_thread_pictures WHERE org_id = $1 AND hub = $2", &[&w.org, &HUB]).await.unwrap().get(0);
        assert_eq!(cached_after, 0, "new thread incarnation must invalidate cached bytes");

        // Audit entries recorded without image data.
        let ops: Vec<(String, Value)> = w.c
            .query("SELECT op, detail FROM ot.events WHERE org_id = $1 AND op LIKE 'thread_picture_%' ORDER BY id", &[&w.org])
            .await
            .unwrap()
            .iter()
            .map(|r| (r.get(0), r.get(1)))
            .collect();
        assert_eq!(ops.iter().map(|(op, _)| op.as_str()).collect::<Vec<_>>(), ["thread_picture_set", "thread_picture_remove", "thread_picture_set"]);
        for (_, detail) in &ops {
            assert!(detail.get("data").is_none(), "audit detail must never contain image bytes: {detail}");
        }
        let _ = std::fs::remove_dir_all(&img_dir);
        let _ = std::fs::remove_dir_all(&outside_dir);
    })
    .await;
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn descendant_queue_actions_through_inbox() {
    faked(vec![], Box::pin(async {
        let w = world().await;
        w.run(&Actor::User, json!({"action":"create","peer":PEER,"thread":"auth-fix","agent":"kid"})).await.unwrap();
        w.known("13", "auth-fix", true, 1).await;
        w.c.execute("UPDATE ot.agents SET frozen=$2 WHERE id=$1",
            &[&w.kid, &json!({"limit":true,"resume_texts":["held request"]})]).await.unwrap();
        // Finish the binding notices before queueing the two deliveries under test.
        w.c.execute("UPDATE ot.mail SET state='delivered',delivered_at=now() WHERE org_id=$1 AND state='pending'",
            &[&w.org]).await.unwrap();
        for (id, body) in [("intended","selected body"),("other","other body")] {
            let files = vec![json!({"name":"private.txt","path":"private-fixture"})];
            assert!(crate::domain::orginbox::deliver_inbound_in(
                &w.e, w.org, PEER, body, files, id, HUB, &[], Some("auth-fix")
            ).await.unwrap());
        }
        let reader = |agent_id, name: &str| crate::runtime::Caller {
            org_id:w.org, org_slug:"thread-a".into(), agent_id, name:name.into(),
        };
        let boss = reader(w.boss, "boss");
        let snapshot = || async {
            w.c.query_one("SELECT jsonb_build_array(
                (SELECT jsonb_agg(to_jsonb(m) ORDER BY id) FROM ot.mail m WHERE org_id=$1),
                (SELECT jsonb_agg(to_jsonb(i) ORDER BY id) FROM ot.org_inbox i WHERE org_id=$1),
                (SELECT to_jsonb(a) FROM ot.agents a WHERE id=$2))",
                &[&w.org,&w.kid]).await.unwrap().get::<_,Value>(0)
        };
        let uid: String = w.c.query_one("SELECT uid FROM ot.mail WHERE recipient_agent_id=$1 AND net_id='intended'", &[&w.kid]).await.unwrap().get(0);
        let call = async |caller: &crate::runtime::Caller, args: Value| {
            Box::pin(crate::tools::call_tool(&w.e, caller, "orgtree_inbox", &args, None)).await
        };
        let ok = async |args: Value| {
            let (success,out) = call(&boss,args).await;
            assert!(success,"{out}");
            serde_json::from_str::<Value>(&out).unwrap()
        };
        // A project between the reporting agents doesn't confer sibling access.
        let project: i64 = w.c.query_one(
            "INSERT INTO ot.agents(org_id,name,kind,parent_id,tier,state,born)
             VALUES($1,'pool','project',$2,'project','live','2026-12-20') RETURNING id",
            &[&w.org,&w.scout]).await.unwrap().get(0);
        w.c.execute("UPDATE ot.agents SET parent_id=$1 WHERE id=$2",&[&project,&w.kid]).await.unwrap();
        assert!(!call(&boss,json!({"action":"pending_list","node":"pool"})).await.0);

        w.c.execute("INSERT INTO ot.mail(org_id,uid,recipient_agent_id,recipient_name,recipient_kind,sender,state,body,ev,extra)
            VALUES($1,'org-copy',$2,'kid','agent','@org:other','pending','outside',NULL,'{}'),
                  ($1,'unroutable',$2,'kid','agent','@user','pending','outside',jsonb_build_object('variant','runtime.external_unroutable'),'{}'),
                  ($1,'transfer',$2,'kid','agent','@user','pending','outside',NULL,jsonb_build_object('transfer_failure',true))",
            &[&w.org,&w.kid]).await.unwrap();
        w.c.execute("INSERT INTO ot.mail(org_id,uid,recipient_agent_id,recipient_name,recipient_kind,sender,state,body,kind)
            VALUES($1,'internal',$2,'kid','agent','@user','pending','inside','request')",
            &[&w.org,&w.kid]).await.unwrap();
        let before = snapshot().await;
        w.c.execute("UPDATE ot.orgs SET settings=jsonb_build_object('org_inbox_enabled',false) WHERE id=$1",&[&w.org]).await.unwrap();
        let internal = ok(json!({"action":"pending_list","node":"kid","limit":1})).await;
        assert_eq!(internal["messages"][0]["message_id"],"internal");
        assert!(internal["next_cursor"].is_null());
        assert_eq!(internal["messages"][0]["kind"],"message");
        for action in ["pending_read","pending_cancel"] {
            for hidden in [uid.as_str(),"org-copy","unroutable","transfer"] {
                let (success,why) = call(&boss,json!({"action":action,"node":"kid","message_id":hidden})).await;
                assert!(!success && why.contains("no such"),"{why}");
            }
        }
        let plain = ok(json!({"action":"pending_read","node":"kid","message_id":"internal","chunk_index":null})).await;
        assert_eq!(plain["kind"],"message");
        assert_eq!(plain["content"],"inside");
        w.c.execute("UPDATE ot.orgs SET settings=settings-'org_inbox_enabled' WHERE id=$1",&[&w.org]).await.unwrap();
        let restored = ok(json!({"action":"pending_list","node":"kid","cursor":null,"limit":null})).await;
        assert_eq!(restored["messages"][0]["message_id"],uid);
        for args in [
            json!({"action":"pending_list","node":"kid","cursor":"bogus"}),
            json!({"action":"pending_list","node":"kid","limit":0}),
            json!({"action":"pending_read","node":"kid","message_id":uid,"chunk_index":-1}),
        ] {
            let (success,why) = call(&boss,args).await;
            assert!(!success && !why.contains("failed inside the engine"),"{why}");
        }
        let page = ok(json!({"action":"pending_list","node":"kid","limit":1})).await;
        assert_eq!(page["messages"][0]["thread"],"auth-fix");
        assert_eq!(page["messages"][0]["message_id"],uid);
        let next = ok(json!({"action":"pending_list","node":"kid","cursor":page["next_cursor"]})).await;
        assert_eq!(next["messages"][0]["preview"],"other body");
        let read = json!({"action":"pending_read","node":"kid","message_id":uid});
        let cancel = json!({"action":"pending_cancel","node":"kid","message_id":uid});
        for args in [read.clone(),cancel.clone(),json!({"action":"pending_list","node":"kid"})] {
            assert!(!call(&reader(w.front,"front"),args.clone()).await.0);
            assert!(!call(&reader(w.kid,"kid"),args.clone()).await.0);
            assert!(!call(&crate::runtime::Caller {org_slug:"thread-b".into(),..reader(w.boss,"boss")},args).await.0);
        }
        let other: i64 = w.c.query_one("INSERT INTO ot.orgs(uuid,slug,name) VALUES(gen_random_uuid(),'thread-b','b') RETURNING id",&[]).await.unwrap().get(0);
        w.c.execute("INSERT INTO ot.agents(org_id,name,tier,state,born) VALUES($1,'foreign','sol','live','2026-12-03')",&[&other]).await.unwrap();
        for args in [
            json!({"action":"pending_list","node":"foreign"}),
            json!({"action":"pending_read","node":"leaf","message_id":uid}),
            json!({"action":"pending_cancel","node":"kid","message_id":uid,"project":"bad"}),
            json!({"action":"pending_cancel","node":"kid"}),
            json!({"action":"pending_list","node":"leaf","cursor":page["next_cursor"]}),
        ] { assert!(!call(&boss,args.clone()).await.0,"{args}"); }
        let item = ok(read.clone()).await;
        assert_eq!(item["content"],"selected body");
        assert!(!item.to_string().contains("private-fixture"));
        assert_eq!(before,snapshot().await);
        let scout = reader(w.scout,"scout");
        assert!(call(&scout,read.clone()).await.0);
        w.c.execute("UPDATE ot.agents SET parent_id=$1 WHERE id=$2",&[&w.mid,&w.kid]).await.unwrap();
        assert!(!call(&scout,read.clone()).await.0);
        assert!(!call(&scout,cancel.clone()).await.0);
        w.c.execute("UPDATE ot.agents SET parent_id=$1 WHERE id=$2",&[&project,&w.kid]).await.unwrap();
        let (a,b) = tokio::join!(ok(cancel.clone()),ok(cancel.clone()));
        let mut outcomes = [a["status"].as_str().unwrap(),b["status"].as_str().unwrap()];
        outcomes.sort();
        assert_eq!(outcomes,["already_cancelled","cancelled"]);
        assert!(!call(&boss,read).await.0);
        assert_eq!(ok(cancel).await["status"],"already_cancelled");
        let after = snapshot().await;
        assert_eq!(before[1],after[1]);
        assert_eq!(before[2],after[2]);
        for (index,row) in before[0].as_array().unwrap().iter().enumerate() {
            if row["uid"] == uid {
                assert_eq!(after[0][index]["state"],"retracted");
                assert!(after[0][index]["read_at"].is_null());
            } else {
                assert_eq!(after[0][index],*row);
            }
        }
        assert!(!call(&reader(w.kid,"kid"),json!({"action":"fetch","message_ids":[uid]})).await.1.contains("selected body"));

        // A direct, live recipient. Cancellation must preserve a separate recipient's copy.
        for (id,target,name) in [("plain",w.front,"front"),("copy",w.scout,"scout"),("race",w.front,"front")] {
            w.c.execute("INSERT INTO ot.mail(org_id,uid,recipient_agent_id,recipient_name,recipient_kind,sender,state,body,notice)
                VALUES($1,$2,$3,$4,'agent','@user','pending',repeat('z',66000),true)", &[&w.org,&id,&target,&name]).await.unwrap();
        }
        let tail = ok(json!({"action":"pending_read","node":"front","message_id":"plain","chunk_index":1})).await;
        assert_eq!(tail["content"].as_str().unwrap().len(),464);
        assert_eq!(ok(json!({"action":"pending_cancel","node":"front","message_id":"plain"})).await["status"],"cancelled");
        let claim = async |id: &'static str| w.c.execute(
            "UPDATE ot.mail SET state='delivering' WHERE uid=$1 AND state='pending'", &[&id]).await;
        assert_eq!(claim("plain").await.unwrap(),0);
        assert_eq!(claim("copy").await.unwrap(),1);
        let copied = json!({"action":"pending_cancel","node":"scout","message_id":"copy"});
        assert_eq!(ok(copied.clone()).await["status"],"delivering");
        w.c.execute("UPDATE ot.mail SET state='delivered',delivered_at=now() WHERE uid='copy'",&[]).await.unwrap();
        assert_eq!(ok(copied).await["status"],"already_delivered");
        let race = json!({"action":"pending_cancel","node":"front","message_id":"race"});
        let (out,claimed) = tokio::join!(ok(race.clone()),claim("race"));
        match claimed.unwrap() {
            1 => {
                assert_eq!(out["status"],"delivering");
                w.c.execute("UPDATE ot.mail SET state='pending' WHERE uid='race' AND state='delivering'",&[]).await.unwrap();
                assert_eq!(ok(race.clone()).await["status"],"cancelled");
            }
            _ => assert_eq!(out["status"],"cancelled"),
        }
        assert_eq!(claim("race").await.unwrap(),0);
        assert_eq!(ok(race).await["status"],"already_cancelled");
        let audit = w.c.query("SELECT op, detail FROM ot.events WHERE org_id=$1 AND op IN ('pending_list','pending_read','pending_cancel')",&[&w.org]).await.unwrap();
        assert!(audit.len()>=7);
        for r in audit {
            let detail: Value = r.get(1);
            assert!(detail["reader"]==w.boss || detail["reader"]==w.scout);
            assert!(!detail.to_string().contains("body") && !detail.to_string().contains("private"));
        }
    })).await;
}

// ------------------------------------------------------------------ re-binding hands on undelivered mail
//
// USER 2026-12-20 08:40Z (docket threads-mail-left-undelivered-for-an-agent-that-c): "if a thread has messages sent
// but undelivered to an agent who cant read them (frozen, halted, etc.), and then the thread is re-bound to one that
// can, those undelivered messages are stranged and undelivered, and readable by nobody". On every re-bind the mail
// the old binder never got goes to whoever takes the thread, in arrival order; what it got stays its history.

impl World {
    /// The hub ids of the thread mail `agent` holds and has not got yet (pending), oldest first.
    #[nolog]
    async fn unread(&self, agent: i64) -> Vec<String> {
        self.c
            .query("SELECT net_id FROM ot.mail WHERE org_id=$1 AND recipient_agent_id=$2 AND state='pending' AND net_id IS NOT NULL ORDER BY id", &[&self.org, &agent])
            .await
            .unwrap()
            .iter()
            .map(|r| r.get(0))
            .collect()
    }
    /// Who holds a copy of the arrived mail that is still to be read or was read (not retracted), sorted.
    #[nolog]
    async fn holds(&self, net_id: &str) -> Vec<String> {
        let mut names: Vec<String> = self.c.query("SELECT recipient_name FROM ot.mail WHERE org_id=$1 AND net_id=$2 AND state <> 'retracted'", &[&self.org, &net_id]).await.unwrap().iter().map(|r| r.get(0)).collect();
        names.sort();
        names
    }
    #[nolog]
    async fn freeze(&self, id: i64, on: bool) {
        let f = if on { Some(json!({"limit": true})) } else { None };
        self.c.execute("UPDATE ot.agents SET frozen = $2 WHERE id = $1", &[&id, &f]).await.unwrap();
    }
    /// What the binder read: its copy of this arrived mail is delivered.
    #[nolog]
    async fn read_it(&self, agent: i64, net_id: &str) {
        self.c.execute("UPDATE ot.mail SET state='delivered', delivered_at=now() WHERE org_id=$1 AND recipient_agent_id=$2 AND net_id=$3", &[&self.org, &agent, &net_id]).await.unwrap();
    }
}

/// The ticket's red case: bind to A, freeze A, the contact sends 2, re-bind to B: B gets both, in order, A neither;
/// what A had already read stays A's; A thawed later gets nothing twice.
#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_rebind_hands_the_old_binders_undelivered_mail_to_the_new_one_in_order() {
    faked(vec![], async {
        let w = world().await;
        let boss = who(w.boss, "boss");
        w.run(&Actor::User, json!({"action": "create", "peer": PEER, "thread": "ops", "agent": "kid"})).await.unwrap();
        w.known("31", "ops", true, 1).await;
        w.arrive("r0", "ops", &[]).await;
        w.read_it(w.kid, "r0").await;
        w.freeze(w.kid, true).await;
        w.arrive("r1", "ops", &[]).await;
        w.arrive("r2", "ops", &[]).await;
        assert_eq!(w.unread(w.kid).await, vec!["r1", "r2"], "POSITIVE CONTROL: the frozen binder's copies wait for it");
        w.run(&boss, json!({"action": "grant", "peer": PEER, "thread": "ops", "agent": "leaf"})).await.unwrap();
        assert_eq!(w.binder("ops").await.as_deref(), Some("leaf"));
        assert_eq!(w.unread(w.leaf).await, vec!["r1", "r2"], "the new binder gets the undelivered mail, in arrival order");
        assert_eq!(w.holds("r1").await, vec!["leaf"], "the old binder keeps no copy to read later");
        assert_eq!(w.holds("r2").await, vec!["leaf"]);
        assert_eq!(w.holds("r0").await, vec!["kid"], "what the old binder read stays its history and is not sent again");
        // later mail goes on in order behind it
        w.arrive("r3", "ops", &[]).await;
        assert_eq!(w.unread(w.leaf).await, vec!["r1", "r2", "r3"]);
        // the old binder thawed: nothing is delivered twice
        w.freeze(w.kid, false).await;
        assert!(w.unread(w.kid).await.is_empty(), "the thawed old binder has none of the moved mail");
        let delivered: Value = w.c.query_one("SELECT delivered_to FROM ot.org_inbox WHERE org_id=$1 AND net_id='r1'", &[&w.org]).await.unwrap().get(0);
        assert_eq!(delivered, json!(["leaf"]), "the record says who has it now");
    })
    .await;
}

/// A halted binder retired (or archived): its undelivered thread mail goes to whoever the thread is bound to next,
/// in order, and the mail that arrives after the retire waits behind it.
#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_retired_binders_undelivered_mail_goes_to_the_next_binder_in_order() {
    faked(vec![], async {
        let w = world().await;
        w.run(&Actor::User, json!({"action": "create", "peer": PEER, "thread": "ops", "agent": "kid"})).await.unwrap();
        w.known("32", "ops", true, 1).await;
        w.halt(w.kid, true).await;
        w.arrive("h1", "ops", &[]).await;
        w.arrive("h2", "ops", &[]).await;
        assert_eq!(w.unread(w.kid).await, vec!["h1", "h2"], "POSITIVE CONTROL: the halted binder's copies wait for it");
        {
            let mut c = w.e.db.get().await.unwrap();
            let tx = c.transaction().await.unwrap();
            tx.execute("UPDATE ot.agents SET state='archived', archived_at=now() WHERE id=$1", &[&w.kid]).await.unwrap();
            nodes_gone(&tx, w.org, &[w.kid], "its node was retired").await.unwrap();
            tx.commit().await.unwrap();
        }
        // mail that comes before the next network pass does not overtake it
        w.arrive("h3", "ops", &[]).await;
        hub_threads::sweep_held(&w.e).await.unwrap();
        assert_eq!(w.binder("ops").await.as_deref(), Some("front"), "bound again in the usual order: the mailbox's holder");
        assert_eq!(w.unread(w.front).await.into_iter().filter(|n| n.starts_with('h')).collect::<Vec<_>>(), vec!["h1", "h2", "h3"]);
        assert_eq!(w.holds("h1").await, vec!["front"]);
        assert!(w.unread(w.kid).await.is_empty(), "the retired binder keeps nothing to be delivered on a rehire");
    })
    .await;
}

/// The binder's link ended before this fix (or by any path that left the copies behind): the contact's next
/// message binds the thread, and the stranded mail goes to the new binder before it, in order.
#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn the_next_message_binds_the_thread_and_brings_the_stranded_mail_first() {
    faked(vec![], async {
        let w = world().await;
        w.run(&Actor::User, json!({"action": "create", "peer": PEER, "thread": "ops", "agent": "kid"})).await.unwrap();
        w.known("33", "ops", true, 1).await;
        w.freeze(w.kid, true).await;
        w.arrive("s1", "ops", &[]).await;
        w.arrive("s2", "ops", &[]).await;
        // as the engine before the fix left it: the link ended, the copies still wait for the old binder
        w.c.execute("UPDATE ot.hub_thread_links SET ended_at=now(), ended_why='fixture' WHERE org_id=$1 AND node_id=$2", &[&w.org, &w.kid]).await.unwrap();
        assert_eq!(w.binder("ops").await, None, "POSITIVE CONTROL: unbound, the mail stranded");
        w.arrive("s3", "ops", &[]).await;
        hub_threads::sweep_held(&w.e).await.unwrap();
        assert_eq!(w.binder("ops").await.as_deref(), Some("front"));
        assert_eq!(w.unread(w.front).await.into_iter().filter(|n| n.starts_with('s')).collect::<Vec<_>>(), vec!["s1", "s2", "s3"]);
        w.freeze(w.kid, false).await;
        assert!(w.unread(w.kid).await.is_empty(), "nothing waits for the old binder any more");
    })
    .await;
}

/// An unbind (the binder gives the thread up, or is unbound) while its mail waits: the waiting mail binds the
/// thread again in the usual order and goes to that binder; with a frozen binder giving it up, nobody loses it.
#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn an_unbind_hands_the_waiting_mail_to_the_next_binder() {
    faked(vec![], async {
        let w = world().await;
        w.run(&Actor::User, json!({"action": "create", "peer": PEER, "thread": "ops", "agent": "kid"})).await.unwrap();
        w.known("34", "ops", true, 1).await;
        w.freeze(w.kid, true).await;
        w.arrive("u1", "ops", &[]).await;
        w.run(&Actor::User, json!({"action": "revoke", "peer": PEER, "thread": "ops", "agent": "kid"})).await.unwrap();
        hub_threads::sweep_held(&w.e).await.unwrap();
        assert_eq!(w.binder("ops").await.as_deref(), Some("front"));
        assert_eq!(w.holds("u1").await, vec!["front"]);
        w.freeze(w.kid, false).await;
        assert!(w.unread(w.kid).await.is_empty());
    })
    .await;
}

/// Several binders: a binder that can run already got the mail, so a frozen one leaving moves nothing (no second
/// copy); mail only the frozen one held (every binder was frozen) goes to those left.
#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn with_several_binders_only_mail_nobody_else_got_moves() {
    faked(vec![], async {
        let w = world().await;
        w.multi(true).await;
        let boss = who(w.boss, "boss");
        w.run(&Actor::User, json!({"action": "create", "peer": PEER, "thread": "ops", "agent": "kid"})).await.unwrap();
        w.known("35", "ops", true, 1).await;
        w.run(&boss, json!({"action": "grant", "peer": PEER, "thread": "ops", "agent": "leaf"})).await.unwrap();
        assert_eq!(w.binders("ops").await, vec!["kid", "leaf"], "POSITIVE CONTROL: two binders");
        w.freeze(w.kid, true).await;
        w.arrive("m1", "ops", &[]).await;
        assert_eq!(w.holds("m1").await, vec!["leaf"], "POSITIVE CONTROL: the binder that can run got it");
        w.freeze(w.leaf, true).await;
        w.arrive("m2", "ops", &[]).await;
        assert_eq!(w.holds("m2").await, vec!["kid", "leaf"], "POSITIVE CONTROL: none can run, every binder waits for it");
        w.run(&Actor::User, json!({"action": "revoke", "peer": PEER, "thread": "ops", "agent": "kid"})).await.unwrap();
        hub_threads::sweep_held(&w.e).await.unwrap();
        assert_eq!(w.holds("m1").await, vec!["leaf"], "nothing doubled");
        assert_eq!(w.holds("m2").await, vec!["leaf"], "the leaving binder's copy is gone; the one left still has its own");
        w.freeze(w.kid, false).await;
        assert!(w.unread(w.kid).await.is_empty());
    })
    .await;
}
