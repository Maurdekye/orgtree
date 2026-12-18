//! One real meeting of the engine's feeds and the Mail hub (lead m379c7ca85781, 2026-12-18). The real
//! `orgtree-mailhub` binary (integ/mailhub-2.11.0) runs as a child process on loopback. The org is connected
//! through the engine's own net path (`net::start`: register, then poll or stream), with no `fake_hub` and no
//! seeded feature cache. Agents' calls go through the tool layer as they arrive, and another account on the hub
//! talks to it over plain HTTP. Synthetic only: 127.0.0.1, a disposable PostgreSQL, and the isolated
//! `orginbox_queue_fixture` database.
//!
//! Besides `ORGTREE_ORGINBOX_TEST_URL` and `ORGTREE_ORGINBOX_TEST_ROOT`, it needs:
//! - `ORGTREE_FEEDS_E2E_HUB_EXE`: the hub binary to meet;
//! - `ORGTREE_FEEDS_E2E_PG_ADMIN`: `postgres://<role>:<password>@127.0.0.1:<port>/postgres`, a role of a disposable
//!   loopback PostgreSQL that may create a database (the hub's own database is made there for each run).
//!
//! An unset variable fails the test and says so; the test never skips itself.
//! `cargo test -p orgtree-engine --bin orgtree-engine -- --ignored --nocapture --test-threads=1 net::feeds::real_hub_tests`
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use tokio_postgres::NoTls;

use crate::domain::hub_feeds::rights_tests::{world, World};
use crate::engine::Engine;
use crate::runtime::Caller;

const HUB_EXE: &str = "ORGTREE_FEEDS_E2E_HUB_EXE";
const PG_ADMIN: &str = "ORGTREE_FEEDS_E2E_PG_ADMIN";
/// The feed the scenario makes with its first post.
const SLUG: &str = "e2e-news";

#[nolog]
fn required(var: &str, what: &str) -> String {
    match std::env::var(var) {
        Ok(v) if !v.trim().is_empty() => v.trim().to_string(),
        _ => panic!("{var} is not set: {what}. This test meets a real hub and never skips itself."),
    }
}

/// A plain HTTP client for loopback, never through a proxy.
#[nolog]
fn http() -> reqwest::Client {
    reqwest::Client::builder().no_proxy().timeout(Duration::from_secs(20)).build().unwrap()
}

/// The end of the hub's stdout and stderr, for a failure message.
#[nolog]
fn logs(dir: &Path) -> String {
    let mut out = String::new();
    for f in ["hub.out", "hub.log"] {
        let text = std::fs::read(dir.join(f)).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
        let tail: String = text.chars().rev().take(3000).collect::<Vec<_>>().into_iter().rev().collect();
        out.push_str(&format!("\n--- {f} (last 3000 characters)\n{tail}"));
    }
    out
}

/// The real hub: a child process on loopback, with its own database on the disposable server. Dropped on a
/// failure, its child is killed (`kill_on_drop`); `stop` also drops its database.
struct RealHub {
    child: tokio::process::Child,
    url: String,
    hub_id: String,
    dir: PathBuf,
    admin: tokio_postgres::Config,
    db: String,
}

impl RealHub {
    #[nolog]
    async fn start() -> RealHub {
        let exe = PathBuf::from(required(HUB_EXE, "the orgtree-mailhub binary to meet (integ/mailhub-2.11.0)"));
        assert!(exe.is_file(), "{HUB_EXE} names no file: {}", exe.display());
        let admin_url = required(PG_ADMIN, "the admin URL of a disposable loopback PostgreSQL where the hub's own database is made");
        let admin: tokio_postgres::Config = admin_url.parse().unwrap_or_else(|e| panic!("{PG_ADMIN} is not a PostgreSQL URL: {e}"));
        let loopback = !admin.get_hosts().is_empty()
            && admin.get_hosts().iter().all(|h| matches!(h, tokio_postgres::config::Host::Tcp(n) if n == "127.0.0.1" || n == "localhost"));
        assert!(loopback, "{PG_ADMIN} must name a loopback server (127.0.0.1)");
        assert!(!admin_url.contains('?'), "{PG_ADMIN} takes no query string");
        let (base, _) = admin_url.rsplit_once('/').filter(|(b, _)| b.contains('@')).unwrap_or_else(|| panic!("{PG_ADMIN} must end with /<database>"));
        let db = format!("hub_e2e_{}", &uuid::Uuid::new_v4().simple().to_string()[..12]);
        let (c, conn) = admin.connect(NoTls).await.unwrap_or_else(|e| panic!("{PG_ADMIN} could not be reached: {e}"));
        tokio::spawn(async move {
            let _ = conn.await;
        });
        c.batch_execute(&format!("CREATE DATABASE {db}")).await.unwrap_or_else(|e| panic!("CREATE DATABASE {db} on {PG_ADMIN}: {e}"));
        drop(c);
        let root = PathBuf::from(std::env::var("ORGTREE_ORGINBOX_TEST_ROOT").expect("owned engine root"));
        let dir = root.join("feeds-e2e").join(&db);
        std::fs::create_dir_all(dir.join("hub-data")).unwrap();
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let mut cmd = tokio::process::Command::new(&exe);
        // nothing of the calling shell's hub settings reaches the child: only what this run sets
        for (k, _) in std::env::vars() {
            if k.starts_with("HUB_") {
                cmd.env_remove(k);
            }
        }
        cmd.arg("serve")
            .env("HUB_DATABASE_URL", format!("{base}/{db}"))
            .env("HUB_DATA", dir.join("hub-data"))
            .env("HUB_BIND", "127.0.0.1")
            .env("HUB_PORT", port.to_string())
            .env("HUB_NAME", "feeds-e2e")
            .stdin(std::process::Stdio::null())
            .stdout(std::fs::File::create(dir.join("hub.out")).unwrap())
            .stderr(std::fs::File::create(dir.join("hub.log")).unwrap())
            .kill_on_drop(true);
        #[cfg(windows)]
        cmd.creation_flags(crate::winproc::CREATE_NO_WINDOW); // nothing shows on any desktop
        let mut child = cmd.spawn().unwrap_or_else(|e| panic!("{} could not be started: {e}", exe.display()));
        let url = format!("http://127.0.0.1:{port}");
        let began = Instant::now();
        let health: Value = loop {
            if let Some(st) = child.try_wait().unwrap() {
                panic!("the hub exited before it answered /healthz ({st}):{}", logs(&dir));
            }
            if let Ok(r) = http().get(format!("{url}/healthz")).timeout(Duration::from_secs(2)).send().await {
                if r.status().is_success() {
                    break r.json().await.expect("/healthz answers JSON");
                }
            }
            assert!(began.elapsed() < Duration::from_secs(60), "the hub did not answer /healthz in 60 s:{}", logs(&dir));
            tokio::time::sleep(Duration::from_millis(300)).await;
        };
        println!("[hub] pid {:?} at {url}, up in {} ms, /healthz {health}", child.id(), began.elapsed().as_millis());
        assert!(health["features"].as_array().is_some_and(|f| f.iter().any(|x| x == "feeds")), "the hub lists no feeds: {health}");
        let hub_id = health["hub_id"].as_str().unwrap_or_else(|| panic!("/healthz has no hub_id: {health}")).to_string();
        RealHub { child, url, hub_id, dir, admin, db }
    }

    #[nolog]
    fn logs(&self) -> String {
        logs(&self.dir)
    }

    /// One plain HTTP call as `auth` (`X-Org-Auth`); `hub_id` goes in the query of a GET, in the body of a POST.
    #[nolog]
    async fn call(&self, auth: &str, method: &str, path: &str, body: Option<Value>) -> (u16, Value) {
        let r = match method {
            "GET" => {
                let sep = if path.contains('?') { '&' } else { '?' };
                http().get(format!("{}{path}{sep}hub_id={}", self.url, self.hub_id))
            }
            _ => {
                let mut b = body.unwrap_or_else(|| json!({}));
                b["hub_id"] = json!(self.hub_id);
                http().post(format!("{}{path}", self.url)).json(&b)
            }
        };
        let resp = r.header("X-Org-Auth", auth).send().await.unwrap_or_else(|e| panic!("{method} {path}: {e}{}", self.logs()));
        let status = resp.status().as_u16();
        let text = resp.text().await.unwrap_or_default();
        let v = serde_json::from_str(&text).unwrap_or(Value::String(text));
        println!("[hub] {method} {path} as {} -> {status} {v}", auth.split(':').next().unwrap_or("?"));
        (status, v)
    }

    #[nolog]
    async fn stop(mut self) {
        let _ = self.child.start_kill();
        let _ = tokio::time::timeout(Duration::from_secs(10), self.child.wait()).await;
        if let Ok((c, conn)) = self.admin.connect(NoTls).await {
            tokio::spawn(async move {
                let _ = conn.await;
            });
            let _ = c.batch_execute(&format!("DROP DATABASE IF EXISTS {} WITH (FORCE)", self.db)).await;
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Another account on the hub, registered over plain HTTP the way any client registers.
struct Account {
    auth: String,
}

impl Account {
    #[nolog]
    async fn register(hub: &RealHub, name: &str) -> Account {
        let id = uuid::Uuid::new_v4().simple().to_string();
        let slug = format!("{name}.e2e.{}", &id[..6]);
        let auth = format!("{slug}:{id}");
        let (s, v) = hub.call(&auth, "POST", "/api/register", Some(json!({ "slug": slug, "org_name": name, "username": name }))).await;
        assert!((200..300).contains(&s), "{slug} could not register: HTTP {s} {v}");
        Account { auth }
    }
}

#[nolog]
fn caller(w: &World, name: &str) -> Caller {
    Caller { org_id: w.org, org_slug: "feeds-r".into(), agent_id: w.ids[name], name: name.into() }
}

/// One tool call as it arrives from an agent, answered; the JSON at the head of its text.
#[nolog]
async fn tool(e: &Arc<Engine>, who: &Caller, name: &str, args: Value) -> Value {
    let (ok, text) = crate::tools::call_tool(e, who, name, &args, None).await;
    println!("[{} {name}] {args}\n{text}\n", who.name);
    assert!(ok, "{} {name} {args} was refused: {text}", who.name);
    serde_json::Deserializer::from_str(&text).into_iter::<Value>().next().and_then(Result::ok).unwrap_or(Value::Null)
}

/// The org's hub list holds the real hub, and the engine's own net path connects it: registration, the features
/// and the hub's id from `/healthz`, the poller. Answers the org's address on the hub.
#[nolog]
async fn connect(w: &World, hub: &RealHub) -> String {
    assert!(!crate::net::offline(), "network mail is paused for this run (ORGTREE_NET_OFFLINE or a safe start): the engine can't meet the hub");
    let net = json!({ "autoconnect": false, "hubs": [{ "id": "h1", "address": hub.url, "enabled": true }] });
    w.c.execute("UPDATE ot.orgs SET net = $2 WHERE id = $1", &[&w.org, &net]).await.unwrap();
    crate::net::start(&w.e);
    crate::net::kick(&w.e);
    let began = Instant::now();
    let h = loop {
        match crate::net::feeds::hub(&w.e, w.org, "h1").await {
            Ok(h) => break h,
            Err(e) => assert!(began.elapsed() < Duration::from_secs(60), "the engine did not connect to the hub in 60 s; last: {e:#}{}", hub.logs()),
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    };
    assert_eq!(h.hub_id, hub.hub_id, "the engine read another hub id than /healthz gives");
    let net: Value = w.c.query_one("SELECT net FROM ot.orgs WHERE id = $1", &[&w.org]).await.unwrap().get(0);
    let us = net["identity"]["slug"].as_str().expect("the org's address").to_string();
    println!("[engine] connected as {us} in {} ms", began.elapsed().as_millis());
    us
}

/// Steps 1 to 4 of the lead's scenario (m379c7ca85781): list on an empty hub, the first post making the feed and
/// its read-back, the subscription as the hub sees it, and another account's post heard through the poll, stored,
/// delivered and digested, then read.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the isolated orginbox_queue_fixture database and a real Mail hub (ORGTREE_FEEDS_E2E_HUB_EXE, ORGTREE_FEEDS_E2E_PG_ADMIN)"]
#[nolog]
async fn the_engine_meets_the_real_hub() {
    let hub = RealHub::start().await;
    let w = world(json!({ "org_inbox_multi_holder": true })).await;
    w.grant("front", "@extern").await;
    w.grant("scout", "@extern-weak").await;
    let us = connect(&w, &hub).await;
    let bob = Account::register(&hub, "bob").await;
    let front = caller(&w, "front");
    let feed = format!("@feed:{}/{SLUG}", crate::domain::hub_feeds::hub_part(&[hub.hub_id.as_str()], &hub.hub_id));

    // 1. a holder lists feeds on a hub that has none: an empty list, no refusal
    println!("== step 1");
    let listed = tool(&w.e, &front, "orgtree_feed", json!({ "action": "list" })).await;
    assert_eq!(listed["feeds"], json!([]), "a new hub has no feeds: {listed}");
    assert!(listed.get("hubs_without_feeds").is_none(), "the hub serves feeds: {listed}");

    // 2. the first post makes the feed (create), and reads back with the org's own marks
    println!("== step 2");
    let sent = tool(&w.e, &front, "orgtree_message", json!({ "metadata": { "to": feed, "create": true }, "body": "First post from the engine" })).await;
    assert_eq!(sent["created"], json!(true), "the first post made the feed: {sent}");
    let first = sent["post"].as_str().unwrap_or_else(|| panic!("no post id: {sent}")).to_string();
    let read = tool(&w.e, &front, "orgtree_feed", json!({ "action": "read", "feed": feed })).await;
    let mine = read["posts"].as_array().and_then(|ps| ps.iter().find(|p| p["id"] == json!(first))).cloned();
    let mine = mine.unwrap_or_else(|| panic!("the post {first} is not read back: {read}"));
    assert_eq!(
        (mine["from"].clone(), mine["by"].clone(), mine["body"].clone(), mine["read"].clone()),
        (json!(us), json!("front"), json!("First post from the engine"), json!(true)),
        "the org's own post, by its agent, read: {mine}"
    );

    // 3. the holder subscribes; the hub itself, asked by another account, shows the org's one subscription
    println!("== step 3");
    let sub = tool(&w.e, &front, "orgtree_feed", json!({ "action": "subscribe", "feed": feed })).await;
    assert_eq!(sub["subscription"], json!("wakeful"), "{sub}");
    let began = Instant::now();
    let subs = loop {
        let (s, v) = hub.call(&bob.auth, "GET", &format!("/api/feeds/subscribers?feed_id={SLUG}"), None).await;
        assert_eq!(s, 200, "the subscribers of {SLUG}: {v}");
        let ours = v["items"].as_array().map(|a| a.iter().filter(|i| i["from"] == json!(us)).count()).unwrap_or(0);
        if ours > 0 {
            break v;
        }
        assert!(began.elapsed() < Duration::from_secs(30), "the hub shows no subscription of {us} after 30 s: {v}");
        tokio::time::sleep(Duration::from_millis(500)).await;
    };
    assert_eq!(subs["items"].as_array().map(|a| a.iter().filter(|i| i["from"] == json!(us)).count()), Some(1), "the org appears once: {subs}");
    assert_eq!(subs["count"], json!(1), "only the org is subscribed: {subs}");

    // 4. another account posts; the engine hears it through its poll, the drain stores it, the subscribed agent gets
    //    its delivery row and its digest; then the agent reads it and nothing stays unread
    println!("== step 4");
    let (s, posted) = hub.call(&bob.auth, "POST", "/api/feeds/send", Some(json!({ "feed_id": SLUG, "op": "bob-1", "body": "Hello from another account" }))).await;
    assert_eq!(s, 200, "another account's post: {posted}");
    let theirs = posted["post_id"].as_str().unwrap_or_else(|| panic!("no post_id: {posted}")).to_string();
    let began = Instant::now();
    let row: i64 = loop {
        let r = w
            .c
            .query_opt(
                "SELECT p.id FROM ot.hub_feed_posts p JOIN ot.hub_feeds f ON f.id = p.feed_id WHERE f.org_id = $1 AND p.post_id = $2",
                &[&w.org, &theirs],
            )
            .await
            .unwrap();
        if let Some(r) = r {
            break r.get(0);
        }
        assert!(began.elapsed() < Duration::from_secs(120), "the engine did not store {theirs} in 120 s{}", hub.logs());
        tokio::time::sleep(Duration::from_millis(250)).await;
    };
    println!("[engine] {theirs} stored after {} ms", began.elapsed().as_millis());
    let delivery = w
        .c
        .query_opt("SELECT why, wake FROM ot.hub_feed_deliveries WHERE post_row = $1 AND agent_id = $2", &[&row, &w.ids["front"]])
        .await
        .unwrap()
        .map(|r| (r.get::<_, String>(0), r.get::<_, bool>(1)));
    assert_eq!(delivery, Some(("post".to_string(), true)), "front's delivery row of {theirs}");
    let began = Instant::now();
    let digest: String = loop {
        let r = w
            .c
            .query_opt(
                "SELECT body FROM ot.mail WHERE org_id = $1 AND recipient_agent_id = $2 AND kind = 'feed' ORDER BY id DESC LIMIT 1",
                &[&w.org, &w.ids["front"]],
            )
            .await
            .unwrap();
        if let Some(r) = r {
            break r.get(0);
        }
        assert!(began.elapsed() < Duration::from_secs(30), "front got no digest of {theirs} in 30 s");
        tokio::time::sleep(Duration::from_millis(250)).await;
    };
    println!("[engine] front's digest:\n{digest}\n");
    assert!(digest.contains("Hello from another account") && digest.contains(&theirs), "the digest shows the post: {digest}");
    let unread = tool(&w.e, &front, "orgtree_feed", json!({ "action": "read", "feed": feed, "unread_only": true })).await;
    let ids: Vec<&str> = unread["posts"].as_array().into_iter().flatten().filter_map(|p| p["id"].as_str()).collect();
    assert_eq!(ids, vec![theirs.as_str()], "the one unread post is the other account's: {unread}");
    let again = tool(&w.e, &front, "orgtree_feed", json!({ "action": "read", "feed": feed, "unread_only": true })).await;
    assert_eq!(again["posts"], json!([]), "read once, nothing stays unread: {again}");
    let listed = tool(&w.e, &front, "orgtree_feed", json!({ "action": "list" })).await;
    assert_eq!(listed["feeds"].as_array().map(Vec::len), Some(1), "{listed}");
    assert_eq!((listed["feeds"][0]["mode"].clone(), listed["feeds"][0]["unread"].clone()), (json!("wakeful"), json!(0)), "{listed}");

    println!("== steps 1 to 4 passed");
    w.e.shutdown.cancel();
    tokio::time::sleep(Duration::from_millis(500)).await;
    hub.stop().await;
}
