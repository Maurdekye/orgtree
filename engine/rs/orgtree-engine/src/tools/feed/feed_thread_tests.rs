//! Feed threads as agents and the user meet them (docs/rust-engine/feed-threads.md): `orgtree_thread` with a feed, and
//! `orgtree_feed`, `orgtree_message` and `orgtree_react` for an agent that has one and no org mailbox. Against the
//! scripted fake hub and the isolated `orginbox_queue_fixture` database:
//! `cargo test -p orgtree-engine --bin orgtree-engine -- --ignored --test-threads=1 tools::feed::feed_thread_tests`.
use std::sync::Arc;

use serde_json::{json, Value};

use super::*;
use crate::domain::hub_feeds::rights_tests::{world, World};
use crate::net::feeds::fake_hub::{self, FakeHub};

const FEED: &str = "@feed:96f6f426/build";
const OPS: &str = "@feed:96f6f426/ops";

/// A hub with the feeds `build` and `ops`, head 10; everything else is not found.
#[nolog]
async fn hub(w: &World) -> FakeHub {
    let hub = fake_hub::start(Arc::new(|method: &str, path: &str, b: &Value| {
        let known = |s: &str| s == "build" || s == "ops";
        let asked = b["feed_id"].as_str().map(str::to_string).or_else(|| ["build", "ops"].iter().find(|s| path.contains(&format!("feed_id={s}"))).map(|s| s.to_string())).unwrap_or_default();
        if !known(&asked) && !path.starts_with("/api/feeds?") && path != "/api/feeds" {
            return (404, json!({ "code": "feed_not_found", "detail": "no such feed" }));
        }
        match (method, path) {
            ("GET", p) if p.starts_with("/api/feeds/resolve") => {
                (200, json!({ "feed": { "id": asked, "state": { "mode": "subscribe", "listed": true, "rev": "2", "start": "10" } }, "head": "10", "changes": "M1" }))
            }
            ("POST", "/api/feeds/read") => (200, json!({ "posts": [], "more": "0", "more_unread": "0" })),
            ("POST", "/api/feeds/subscribe") => (200, json!({ "posts": [], "more": "0", "more_unread": "0" })),
            ("POST", "/api/feeds/delivery") => (200, json!({ "changes": [], "cursor": "M2", "more": false })),
            ("POST", "/api/feeds/state") => (200, json!({ "feed_id": asked, "mode": "off", "listed": true, "rev": "3", "duplicate": false })),
            ("POST", "/api/feeds/send") => (200, json!({ "feed_id": asked, "post_id": "p11", "seq": "11", "at": "2026-12-25T10:00:00Z", "created": false, "duplicate": false })),
            ("POST", "/api/feeds/name") => (200, json!({ "name": b["name"], "by": "us.9", "at": "2026-12-25T10:00:00Z", "duplicate": false })),
            ("POST", "/api/feeds/remove") => (200, json!({ "removed": true, "duplicate": false })),
            _ => (404, json!({ "code": "not_found", "detail": "no route" })),
        }
    }))
    .await;
    fake_hub::connect(&w.e, w.org, "h1", &hub.url, "us.9");
    hub
}

/// The fixture's org with `front` holding the mailbox, `scout` a weak link, and `reader` and `second` under `boss` with
/// nothing.
#[nolog]
pub(super) async fn scene() -> World {
    let mut w = world(json!({ "org_inbox_multi_holder": true })).await;
    w.grant("front", "@extern").await;
    w.grant("scout", "@extern-weak").await;
    for (name, parent) in [("reader", "boss"), ("second", "boss"), ("junior", "plain")] {
        let id: i64 = w
            .c
            .query_one(
                "INSERT INTO ot.agents(org_id,name,parent_id,kind,tier,state,scope,born) VALUES($1,$2,$3,'agent','sol','live','{}','2026-12-25') RETURNING id",
                &[&w.org, &name, &w.ids[parent]],
            )
            .await
            .unwrap()
            .get(0);
        w.ids.insert(name, id);
    }
    w
}

#[nolog]
pub(super) fn caller(w: &World, name: &str) -> Caller {
    Caller { org_id: w.org, org_slug: "feeds-r".into(), agent_id: w.ids[name], name: name.into() }
}

#[nolog]
async fn thread(w: &World, by: &str, args: Value) -> Result<Value> {
    let actor = if by == "@user" { Actor::User } else { Actor::Agent { id: w.ids[by], name: by.into() } };
    let input: crate::domain::hub_thread_ops::Args = serde_json::from_value(args).map_err(|e| anyhow::anyhow!("the arguments were not read: {e}"))?;
    crate::domain::hub_thread_ops::run(&w.e, w.org, &actor, &input).await
}

#[nolog]
async fn opened(w: &World, by: &str, feed: &str, agent: &str) -> Value {
    thread(w, by, json!({ "action": "create", "feed": feed, "agent": agent })).await.unwrap_or_else(|e| panic!("{by} opens {feed} for {agent}: {e:#}"))
}

#[nolog]
fn text_of(d: Result<Done>) -> String {
    format!("{:?}", d.unwrap_or_else(|e| panic!("refused: {e:#}")))
}

#[nolog]
fn no(what: &str, d: Result<Done>) -> String {
    match d {
        Ok(d) => panic!("{what} was answered: {d:?}"),
        Err(e) => e.to_string(),
    }
}

/// (live links, live subscriptions) of an agent, by slug.
#[nolog]
async fn has(w: &World, agent: &str) -> (Vec<String>, Vec<String>) {
    let mut out = Vec::new();
    for table in ["hub_feed_links", "hub_feed_agent_subs"] {
        let rows = w
            .c
            .query(&format!("SELECT f.slug FROM ot.{table} x JOIN ot.hub_feeds f ON f.id = x.feed_id WHERE x.agent_id = $1 AND x.ended_at IS NULL ORDER BY f.slug"), &[&w.ids[agent]])
            .await
            .unwrap();
        out.push(rows.iter().map(|r| r.get::<_, String>(0)).collect::<Vec<_>>());
    }
    let subs = out.pop().unwrap();
    (out.pop().unwrap(), subs)
}

#[nolog]
fn list(slugs: &[&str]) -> Vec<String> {
    slugs.iter().map(|s| s.to_string()).collect()
}

/// Who may open: the user, a holder, a top-level agent, a superior. Not the agent itself, a peer or a weak link. The
/// authority comes before any hub is asked.
#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn those_who_may_bind_a_contact_thread_open_a_feed_thread_and_nobody_else() {
    let w = scene().await;
    let hub = hub(&w).await;
    for by in ["reader", "second", "scout", "junior"] {
        let e = thread(&w, by, json!({ "action": "create", "feed": FEED, "agent": "reader" })).await.unwrap_err().to_string();
        assert!(e.contains("you may not open a feed thread for reader"), "{by}: {e}");
    }
    assert!(hub.asked.lock().unwrap().is_empty(), "no hub is asked for one who may not");
    let made = opened(&w, "@user", FEED, "reader").await;
    assert_eq!(made["changed"], json!(true), "{made}");
    let row = &made["feed_thread"];
    assert_eq!(
        (row["feed"].clone(), row["agent"].clone(), row["opened_by"].clone(), row["subscribed"].clone(), row["wake"].clone(), row["connected"].clone()),
        (json!(FEED), json!("reader"), json!("@user"), json!(true), json!(true), json!(true)),
        "{made}"
    );
    assert_eq!(opened(&w, "front", FEED, "second").await["changed"], json!(true), "a mailbox holder; and two agents may have the same feed");
    assert_eq!(opened(&w, "boss", OPS, "reader").await["changed"], json!(true), "a top-level agent; and one agent may have two feeds");
    assert_eq!(opened(&w, "plain", FEED, "junior").await["changed"], json!(true), "a superior without any right of its own");
    let again = opened(&w, "@user", FEED, "reader").await;
    assert_eq!(again["changed"], json!(false), "one that is open stays as it is: {again}");
    assert_eq!(has(&w, "reader").await, (list(&["build", "ops"]), list(&["build", "ops"])));
    // a feed that doesn't exist, a project, and a contact thread's fields
    assert!(thread(&w, "@user", json!({ "action": "create", "feed": "@feed:96f6f426/ghost", "agent": "reader" })).await.unwrap_err().to_string().contains("no feed #ghost"));
    assert!(thread(&w, "@user", json!({ "action": "create", "feed": FEED, "project": "pool" })).await.unwrap_err().to_string().contains("one agent"));
    assert!(thread(&w, "@user", json!({ "action": "create", "feed": FEED, "agent": "reader", "peer": "@net:bob.1" })).await.is_err());
    // who sees which
    let seen = |v: Value| v["feed_threads"].as_array().map_or(0, Vec::len);
    assert_eq!(seen(thread(&w, "@user", json!({ "action": "list" })).await.unwrap()), 4);
    assert_eq!(seen(thread(&w, "plain", json!({ "action": "list" })).await.unwrap()), 1, "a superior sees its reports'");
    assert_eq!(seen(thread(&w, "reader", json!({ "action": "list" })).await.unwrap()), 2);
    assert!(thread(&w, "scout", json!({ "action": "list" })).await.unwrap().get("feed_threads").is_none(), "an agent without one reads the list it always read");
}

/// What the agent may do in its feed, and that every other feed is refused with one text and no hub asked (K41).
#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn the_agent_uses_its_feed_and_no_other() {
    let w = scene().await;
    let hub = hub(&w).await;
    let reader = caller(&w, "reader");
    // before: the refusal says how to get one, and who opens it (coordinator m1a7e06fb1d58)
    let before = no("subscribe", run(&w.e, &reader, &json!({ "action": "subscribe", "feed": FEED })).await);
    assert!(before.contains("orgtree_thread action=create feed=") && before.contains("The user, a mailbox holder, a top-level agent or any superior of yours"), "{before}");
    let weak = no("a weak link's subscribe", run(&w.e, &caller(&w, "scout"), &json!({ "action": "subscribe", "feed": FEED })).await);
    assert!(weak.contains("orgtree_thread action=create feed="), "{weak}");

    opened(&w, "@user", FEED, "reader").await;
    // its own feed, by the whole address and by the bare name
    for name in [FEED, "@feed:build"] {
        text_of(run(&w.e, &reader, &json!({ "action": "read", "feed": name })).await);
    }
    let now = text_of(run(&w.e, &reader, &json!({ "action": "subscribe", "feed": FEED, "wake": false })).await);
    assert!(now.contains("Still subscribed; now passive") && now.contains("only a reply to a post you wrote yourself counts"), "{now}");
    let posted = text_of(post(&w.e, &reader, &json!({ "to": FEED, "body": "hello", "create": true }), false).await);
    assert!(posted.contains("Posted to @feed:96f6f426/build (post p11)"), "{posted}");
    let sent = w.c.query_one("SELECT agent_id, by_thread, request->>'create' FROM ot.hub_feed_sent WHERE post_id = 'p11'", &[]).await.unwrap();
    assert_eq!((sent.get::<_, i64>(0), sent.get::<_, bool>(1), sent.get::<_, String>(2)), (w.ids["reader"], true, "false".into()), "recorded as its own, and it never makes a feed");
    let listed = text_of(run(&w.e, &reader, &json!({ "action": "list" })).await);
    assert!(listed.contains("build") && !listed.contains("ops"), "its list is its feed threads: {listed}");
    // only its own post
    let e = no("another's post", run(&w.e, &reader, &json!({ "action": "remove", "feed": FEED, "post": "p3" })).await);
    assert!(e.contains("only posts you wrote yourself"), "{e}");
    text_of(run(&w.e, &reader, &json!({ "action": "remove", "feed": FEED, "post": "p11" })).await);
    // never the feed's name or picture, nor a search
    for args in [json!({ "action": "name", "feed": FEED, "name": "Mine" }), json!({ "action": "picture", "feed": FEED, "clear": true })] {
        assert!(no("the feed's look", run(&w.e, &reader, &args).await).contains("name and picture need the org mailbox"));
    }
    assert!(no("a search", run(&w.e, &reader, &json!({ "action": "list", "q": "o" })).await).contains("searching"));

    // every other feed: one text whether it exists or not, and no hub is asked
    let asked = hub.asked.lock().unwrap().len();
    let mut seen = std::collections::BTreeSet::new();
    for name in [OPS, "@feed:ops", "@feed:96f6f426/ghost", "@feed:aaaaaaaa/build"] {
        for args in [json!({ "action": "read", "feed": name }), json!({ "action": "subscribe", "feed": name }), json!({ "action": "fetch", "feed": name, "post": "p1" }), json!({ "action": "subscribers", "feed": name })] {
            seen.insert(no(name, run(&w.e, &reader, &args).await));
        }
        seen.insert(no(name, post(&w.e, &reader, &json!({ "to": name, "body": "hi" }), false).await));
        seen.insert(no(name, react(&w.e, &reader, &json!(name), "p1", "👍", false).await));
    }
    assert_eq!(seen.len(), 1, "one refusal whatever is named: {seen:#?}");
    assert_eq!(hub.asked.lock().unwrap().len(), asked, "and no hub was asked");
    // outside mail is still not its to send
    assert!(!crate::domain::orginbox::may_send_extern(&w.e, w.org, w.ids["reader"], "reader").await.unwrap_or(false), "a feed thread gives no outside mail");
    // unsubscribed, it still reads and posts
    text_of(run(&w.e, &reader, &json!({ "action": "unsubscribe", "feed": FEED })).await);
    assert_eq!(has(&w, "reader").await, (list(&["build"]), list(&[])));
    text_of(run(&w.e, &reader, &json!({ "action": "read", "feed": FEED })).await);
}

/// A feed thread only adds: a weak link, and a top-level agent beside a holder (which counts as one), keep the feed's
/// name and the removal of any of the org's posts on a feed they also have a thread with, and gain the subscription.
#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_feed_thread_takes_nothing_from_a_weak_link() {
    let w = scene().await;
    let _hub = hub(&w).await;
    for who in ["scout", "boss"] {
        opened(&w, "@user", FEED, who).await;
        let me = caller(&w, who);
        text_of(run(&w.e, &me, &json!({ "action": "name", "feed": FEED, "name": "News" })).await);
        text_of(run(&w.e, &me, &json!({ "action": "remove", "feed": FEED, "post": "p3" })).await);
        text_of(run(&w.e, &me, &json!({ "action": "subscribe", "feed": FEED, "wake": false })).await);
        thread(&w, "@user", json!({ "action": "close", "feed": FEED, "agent": who })).await.unwrap();
        text_of(run(&w.e, &me, &json!({ "action": "read", "feed": FEED })).await);
        no("a weak link's subscribe", run(&w.e, &me, &json!({ "action": "subscribe", "feed": FEED })).await);
    }
}

/// Closing ends the link, the subscription and what waits, for that agent and feed alone; the agent itself may; a
/// holder's own subscription stays.
#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn closing_ends_that_agents_access_and_subscription_alone() {
    let w = scene().await;
    let _hub = hub(&w).await;
    for (feed, agent) in [(FEED, "reader"), (OPS, "reader"), (FEED, "second"), (FEED, "front")] {
        opened(&w, "@user", feed, agent).await;
    }
    let f: i64 = w.c.query_one("SELECT id FROM ot.hub_feeds WHERE slug = 'build'", &[]).await.unwrap().get(0);
    let p: i64 = w.c.query_one("INSERT INTO ot.hub_feed_posts (feed_id, seq, post_id, from_addr, at, ours) VALUES ($1, 11, 'p11', 'bob.1', now(), false) RETURNING id", &[&f]).await.unwrap().get(0);
    for a in ["reader", "second"] {
        w.c.execute("INSERT INTO ot.hub_feed_deliveries (org_id, agent_id, feed_id, post_row, why, wake) VALUES ($1, $2, $3, $4, 'post', true)", &[&w.org, &w.ids[a], &f, &p]).await.unwrap();
    }
    assert!(thread(&w, "second", json!({ "action": "close", "feed": FEED, "agent": "reader" })).await.unwrap_err().to_string().contains("you may not close"));
    let done = thread(&w, "reader", json!({ "action": "close", "feed": FEED, "agent": "reader" })).await.unwrap();
    assert_eq!((done["changed"].clone(), done["feed_thread"].clone()), (json!(true), Value::Null), "{done}");
    assert_eq!(has(&w, "reader").await, (list(&["ops"]), list(&["ops"])), "its other feed stays");
    assert_eq!(has(&w, "second").await, (list(&["build"]), list(&["build"])), "the other agent's stays");
    let waiting: Vec<i64> = w.c.query("SELECT agent_id FROM ot.hub_feed_deliveries WHERE state = 'pending'", &[]).await.unwrap().iter().map(|r| r.get(0)).collect();
    assert_eq!(waiting, [w.ids["second"]], "what waited for it goes");
    assert!(no("after closing", run(&w.e, &caller(&w, "reader"), &json!({ "action": "read", "feed": FEED })).await).contains("you have neither"));
    let why: String = w.c.query_one("SELECT ended_why FROM ot.hub_feed_agent_subs WHERE agent_id = $1 AND ended_at IS NOT NULL", &[&w.ids["reader"]]).await.unwrap().get(0);
    assert_eq!(why, "thread closed");
    // a mailbox holder's subscription is its own; closing works while the org mailbox is closed, opening does not
    w.c.execute("UPDATE ot.orgs SET settings = settings || '{\"org_inbox_enabled\": false}' WHERE id = $1", &[&w.org]).await.unwrap();
    thread(&w, "@user", json!({ "action": "close", "feed": FEED, "agent": "front" })).await.unwrap();
    assert_eq!(has(&w, "front").await, (list(&[]), list(&["build"])));
    assert!(thread(&w, "@user", json!({ "action": "create", "feed": FEED, "agent": "reader" })).await.is_err());
    assert!(thread(&w, "@user", json!({ "action": "close", "feed": FEED, "agent": "front" })).await.unwrap_err().to_string().contains("no feed thread"));
}

/// The agent's life: a retirement ends all its feed threads and a rehire brings none back; a move and a rename keep
/// them, and who may close follows the tree.
#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_retired_agent_loses_its_feed_threads_and_a_moved_one_keeps_them() {
    let w = scene().await;
    let _hub = hub(&w).await;
    for (feed, agent) in [(FEED, "reader"), (OPS, "reader"), (FEED, "junior")] {
        opened(&w, "@user", feed, agent).await;
    }
    let handle = w.e.orgs.by_id(w.org).unwrap();
    crate::domain::ops::run(&w.e, &handle, Actor::User, &json!({ "op": "retire", "node": "reader" })).await.unwrap();
    assert_eq!(has(&w, "reader").await, (list(&[]), list(&[])));
    w.c.execute("UPDATE ot.agents SET state = 'live', archived_at = NULL WHERE name = 'reader'", &[]).await.unwrap();
    assert!(no("a rehired agent", run(&w.e, &caller(&w, "reader"), &json!({ "action": "read", "feed": FEED })).await).contains("you have neither"));
    // junior moves from plain to second and gets another name
    w.c.execute("UPDATE ot.agents SET parent_id = $1, name = 'senior' WHERE name = 'junior'", &[&w.ids["second"]]).await.unwrap();
    assert_eq!(has(&w, "junior").await, (list(&["build"]), list(&["build"])));
    assert!(thread(&w, "plain", json!({ "action": "close", "feed": FEED, "agent": "senior" })).await.is_err(), "no longer its superior");
    thread(&w, "second", json!({ "action": "close", "feed": FEED, "agent": "senior" })).await.unwrap();
    assert_eq!(has(&w, "junior").await, (list(&[]), list(&[])));
}

/// A feed its hub removed: at the next pass the feed threads end and the agents are told; a holder's subscription is
/// left as it always was.
#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_removed_feed_closes_its_feed_threads() {
    let w = scene().await;
    let _hub = hub(&w).await;
    for (feed, agent) in [(FEED, "reader"), (OPS, "reader"), (FEED, "front")] {
        opened(&w, "@user", feed, agent).await;
    }
    w.c.execute("UPDATE ot.hub_feeds SET gone_at = now() WHERE slug = 'build'", &[]).await.unwrap();
    crate::domain::hub_feed_intake::pass(&w.e, &[w.org]).await;
    assert_eq!(has(&w, "reader").await, (list(&["ops"]), list(&["ops"])));
    assert_eq!(has(&w, "front").await, (list(&[]), list(&["build"])));
    let told: i64 = w
        .c
        .query_one("SELECT count(*) FROM ot.mail WHERE recipient_name = 'reader' AND body LIKE '%was removed on its mail hub%' AND notice", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(told, 1);
}

/// A hub taken out of the org's hubs: the feed thread is still shown, with its feed and as not connected, and can be
/// closed. Added again the hub has a new row: opening replaces the old feed thread, never a second one.
#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn a_hub_removed_from_the_org_leaves_a_feed_thread_that_can_be_closed_or_replaced() {
    let w = scene().await;
    let hub = hub(&w).await;
    opened(&w, "@user", FEED, "reader").await;
    opened(&w, "@user", FEED, "second").await;
    fake_hub::connect(&w.e, w.org, "h2", "http://127.0.0.1:9", "us.9");
    let shown = thread(&w, "@user", json!({ "action": "list" })).await.unwrap()["feed_threads"].clone();
    assert_eq!((shown[0]["feed"].clone(), shown[0]["hub"].clone(), shown[0]["connected"].clone()), (json!(FEED), json!("h1"), json!(false)), "{shown}");
    thread(&w, "@user", json!({ "action": "close", "feed": FEED, "agent": "second" })).await.unwrap();
    assert_eq!(has(&w, "second").await.0, list(&[]));
    fake_hub::connect(&w.e, w.org, "h3", &hub.url, "us.9");
    opened(&w, "@user", FEED, "reader").await;
    let rows = thread(&w, "@user", json!({ "action": "list" })).await.unwrap()["feed_threads"].clone();
    assert_eq!((rows.as_array().map(Vec::len), rows[0]["hub"].clone(), rows[0]["connected"].clone()), (Some(1), json!("h3"), json!(true)), "{rows}");
}

/// The desktop's bell for an agent that has a feed thread and no mailbox: the Feeds tab's own route subscribes it and
/// changes its choices.
#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn the_desktops_route_subscribes_an_agent_with_a_feed_thread() {
    let w = scene().await;
    let _hub = hub(&w).await;
    opened(&w, "@user", FEED, "reader").await;
    let f = FeedRef { hub: "h1".into(), hub_id: fake_hub::HUB_ID.into(), slug: "build".into() };
    let id = w.ids["reader"];
    let ask = |wake| feeds::SubscribeArgs { limit: Some(0), wake: Some(wake), ..Default::default() };
    assert!(!feeds::subscribe(&w.e, w.org, &Actor::User, id, &f, ask(false)).await.unwrap().wake);
    feeds::unsubscribe(&w.e, w.org, &Actor::User, id, &f).await.unwrap();
    assert!(feeds::subscribe(&w.e, w.org, &Actor::User, id, &f, ask(true)).await.unwrap().wake);
    assert!(feeds::subscribe(&w.e, w.org, &Actor::User, w.ids["second"], &f, ask(true)).await.is_err(), "one without a feed thread is refused");
}

/// What the desktop and the agent read of it: the org record's arrays, and the agent's own line.
#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn the_record_and_the_agents_state_show_feed_threads() {
    let w = scene().await;
    let _hub = hub(&w).await;
    opened(&w, "front", FEED, "reader").await;
    let rows = feeds::desktop_rows_of(&w.e, w.org).await.unwrap();
    let agents = rows[0]["agents"].clone();
    assert_eq!((agents[0]["name"].clone(), agents[0]["thread"].clone()), (json!("reader"), json!(true)), "{rows}");
    let shown = |who: &'static str| {
        let (e, c) = (w.e.clone(), caller(&w, who));
        async move { text_of(crate::tools::orgview::chart(&e, &c, &json!({})).await) }
    };
    assert!(shown("reader").await.contains("Your feed threads: @feed:96f6f426/build (subscribed)."));
    assert!(!shown("second").await.contains("feed thread"));
    text_of(run(&w.e, &caller(&w, "reader"), &json!({ "action": "unsubscribe", "feed": FEED })).await);
    assert!(shown("reader").await.contains("@feed:96f6f426/build (not subscribed)"));
}
