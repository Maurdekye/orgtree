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
    slug: String,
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
        Account { slug, auth }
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

/// One tool call that must be refused; its text.
#[nolog]
async fn refused(e: &Arc<Engine>, who: &Caller, name: &str, args: Value) -> String {
    let (ok, text) = crate::tools::call_tool(e, who, name, &args, None).await;
    println!("[{} {name}] {args}\n{text}\n", who.name);
    assert!(!ok, "{} {name} {args} was answered: {text}", who.name);
    text
}

/// The hub's own subscribers of the scenario's feed, as `bob` sees them: how often the org appears, and the count.
#[nolog]
async fn hub_subscribers(hub: &RealHub, bob: &Account, us: &str) -> (usize, Value) {
    let (s, v) = hub.call(&bob.auth, "GET", &format!("/api/feeds/subscribers?feed_id={SLUG}"), None).await;
    assert_eq!(s, 200, "the subscribers of {SLUG}: {v}");
    (v["items"].as_array().map(|a| a.iter().filter(|i| i["from"] == json!(us)).count()).unwrap_or(0), v["count"].clone())
}

/// The scenario's feed as `bob` reads it on the hub: its posts.
#[nolog]
async fn hub_posts(hub: &RealHub, bob: &Account) -> Vec<Value> {
    let (s, v) = hub.call(&bob.auth, "POST", "/api/feeds/read", Some(json!({ "feed_id": SLUG, "limit": 64 }))).await;
    assert_eq!(s, 200, "bob reads {SLUG}: {v}");
    v["posts"].as_array().cloned().unwrap_or_default()
}

/// A post of a tool's read answer by id.
#[nolog]
fn post_in(page: &Value, id: &str) -> Value {
    page["posts"].as_array().and_then(|ps| ps.iter().find(|p| p["id"] == json!(id))).cloned().unwrap_or_else(|| panic!("{id} is not on the page: {page}"))
}

/// The row of `post_id` the engine stored, waited for (the poll, then the drain).
#[nolog]
async fn stored(w: &World, hub: &RealHub, post_id: &str) -> i64 {
    let began = Instant::now();
    loop {
        let r = w
            .c
            .query_opt(
                "SELECT p.id FROM ot.hub_feed_posts p JOIN ot.hub_feeds f ON f.id = p.feed_id WHERE f.org_id = $1 AND p.post_id = $2",
                &[&w.org, &post_id],
            )
            .await
            .unwrap();
        if let Some(r) = r {
            println!("[engine] {post_id} stored after {} ms", began.elapsed().as_millis());
            return r.get(0);
        }
        assert!(began.elapsed() < Duration::from_secs(120), "the engine did not store {post_id} in 120 s{}", hub.logs());
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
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
    // the card's other feed key in metadata (lead m5dc0d57601e8): an agent that isn't subscribed asks for its unread
    // posts with its post, and the answer carries them (none: the agent has read the feed)
    let second = tool(&w.e, &front, "orgtree_message", json!({ "metadata": { "to": feed, "return_unread": true }, "body": "Second post, asking for what I haven't read" })).await;
    assert_eq!((second["created"].clone(), second["posts"].clone()), (json!(false), json!([])), "the unread posts come with the post: {second}");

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
    let row = stored(&w, &hub, &theirs).await;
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

    // 5. a weak link inspects and posts, but can't subscribe; another account's reply to its post reaches it while
    //    the org is subscribed (design 6.2, the delivery outbox's `why` 'reply')
    println!("== step 5");
    let scout = caller(&w, "scout");
    let seen = tool(&w.e, &scout, "orgtree_feed", json!({ "action": "read", "feed": feed })).await;
    post_in(&seen, &theirs);
    let said = tool(&w.e, &scout, "orgtree_message", json!({ "metadata": { "to": feed }, "body": "A weak link's post" })).await;
    let weak_post = said["post"].as_str().unwrap_or_else(|| panic!("no post id: {said}")).to_string();
    let no = refused(&w.e, &scout, "orgtree_feed", json!({ "action": "subscribe", "feed": feed })).await;
    assert!(no.contains("holder"), "the refusal names what it takes: {no}");
    let (s, reply) = hub
        .call(&bob.auth, "POST", "/api/feeds/send", Some(json!({ "feed_id": SLUG, "op": "bob-2", "body": "A reply to the weak link", "reply_to": weak_post })))
        .await;
    assert_eq!(s, 200, "another account's reply: {reply}");
    let reply_id = reply["post_id"].as_str().unwrap_or_else(|| panic!("no post_id: {reply}")).to_string();
    let reply_row = stored(&w, &hub, &reply_id).await;
    let to_scout = w
        .c
        .query_opt("SELECT why FROM ot.hub_feed_deliveries WHERE post_row = $1 AND agent_id = $2", &[&reply_row, &w.ids["scout"]])
        .await
        .unwrap()
        .map(|r| r.get::<_, String>(0));
    assert_eq!(to_scout.as_deref(), Some("reply"), "the reply to the weak link's post reaches it");

    // 6. a file post and the fetch of its file (by the agent and by another account); a long text and its whole body
    println!("== step 6");
    let folder = w.e.cfg.scratch_root("feeds-r").join("front");
    std::fs::create_dir_all(&folder).unwrap();
    let content = "a file from the engine\nsecond line\n".repeat(40);
    let local = folder.join("e2e-notes.txt");
    std::fs::write(&local, &content).unwrap();
    let with_file = tool(
        &w.e,
        &front,
        "orgtree_message",
        json!({ "metadata": { "to": feed, "attachments": [local.to_string_lossy()] }, "body": "A post with a file" }),
    )
    .await;
    let file_post = with_file["post"].as_str().unwrap_or_else(|| panic!("no post id: {with_file}")).to_string();
    let page = tool(&w.e, &front, "orgtree_feed", json!({ "action": "read", "feed": feed })).await;
    let fp = post_in(&page, &file_post);
    assert_eq!((fp["files"][0]["name"].clone(), fp["files"][0]["bytes"].clone()), (json!("e2e-notes.txt"), json!(content.len())), "{fp}");
    let file_id = fp["files"][0]["id"].as_str().unwrap_or_else(|| panic!("no file id: {fp}")).to_string();
    let fetched = tool(&w.e, &front, "orgtree_feed", json!({ "action": "fetch", "feed": feed, "post": file_post, "file": file_id })).await;
    let copy = fetched["path"].as_str().unwrap_or_else(|| panic!("no path: {fetched}")).to_string();
    assert_eq!(std::fs::read_to_string(&copy).unwrap(), content, "the fetched copy holds the file's bytes");
    let got = http()
        .get(format!("{}/api/feeds/files/{file_id}?hub_id={}&feed_id={SLUG}", hub.url, hub.hub_id))
        .header("X-Org-Auth", &bob.auth)
        .send()
        .await
        .unwrap();
    let status = got.status().as_u16();
    let bytes = got.bytes().await.unwrap_or_default();
    println!("[hub] GET /api/feeds/files/{file_id} as {} -> {status}, {} bytes", bob.slug, bytes.len());
    assert_eq!((status, bytes.as_ref()), (200, content.as_bytes()), "another account downloads the same bytes");
    let long: String = (0..2600).map(|i| format!("line {i:05} of a long text from the engine\n")).collect();
    assert!(long.len() > 64 * 1024, "the text is long enough to go as a body_part: {}", long.len());
    let said = tool(&w.e, &front, "orgtree_message", json!({ "metadata": { "to": feed }, "body": long })).await;
    let long_post = said["post"].as_str().unwrap_or_else(|| panic!("no post id: {said}")).to_string();
    let page = tool(&w.e, &front, "orgtree_feed", json!({ "action": "read", "feed": feed, "limit": 1 })).await;
    let lp = post_in(&page, &long_post);
    assert_eq!(lp["body_bytes"], json!(long.len()), "the hub gives a preview and the whole size: {}", lp["body_bytes"]);
    let whole = tool(&w.e, &front, "orgtree_feed", json!({ "action": "fetch", "feed": feed, "post": long_post })).await;
    let path = whole["path"].as_str().unwrap_or_else(|| panic!("no path: {whole}")).to_string();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), long, "the whole text, saved");

    // 7. a reaction; withdrawing an own post; the name
    println!("== step 7");
    tool(&w.e, &front, "orgtree_react", json!({ "feed": feed, "message_id": theirs, "emoji": "👍" })).await;
    let posts = hub_posts(&hub, &bob).await;
    let reacted = posts.iter().find(|p| p["id"] == json!(theirs)).cloned().unwrap_or_else(|| panic!("{theirs} is not in bob's read"));
    let thumbs = reacted["reactions"].as_array().and_then(|rs| rs.iter().find(|r| r["emoji"] == json!("👍"))).cloned();
    assert_eq!(thumbs.as_ref().map(|r| r["count"].clone()), Some(json!(1)), "the hub holds the reaction: {reacted}");
    tool(&w.e, &front, "orgtree_feed", json!({ "action": "remove", "feed": feed, "post": first })).await;
    let posts = hub_posts(&hub, &bob).await;
    assert!(
        !posts.iter().any(|p| p["id"] == json!(first) && p["body"] == json!("First post from the engine")),
        "the withdrawn post's text is gone on the hub: {posts:?}"
    );
    let page = tool(&w.e, &front, "orgtree_feed", json!({ "action": "read", "feed": feed, "limit": 64 })).await;
    assert_eq!(post_in(&page, &first)["removed"], json!(true), "the engine shows it removed");
    let named = tool(&w.e, &front, "orgtree_feed", json!({ "action": "name", "feed": feed, "name": "E2E news" })).await;
    assert_eq!(named["name"], json!("E2E news"), "{named}");
    let (s, head) = hub.call(&bob.auth, "GET", &format!("/api/feeds/resolve?feed_id={SLUG}"), None).await;
    assert_eq!((s, head["feed"]["name"].clone()), (200, json!("E2E news")), "the hub holds the name: {head}");

    // 8. unsubscribe: the org's one subscription on the hub ends with its last subscribed agent
    println!("== step 8");
    w.grant("boss", "@extern").await;
    let boss = caller(&w, "boss");
    tool(&w.e, &boss, "orgtree_feed", json!({ "action": "subscribe", "feed": feed, "limit": 0 })).await;
    tool(&w.e, &front, "orgtree_feed", json!({ "action": "unsubscribe", "feed": feed })).await;
    let (ours, count) = hub_subscribers(&hub, &bob, &us).await;
    assert_eq!((ours, count), (1, json!(1)), "another agent is still subscribed: the org stays");
    tool(&w.e, &boss, "orgtree_feed", json!({ "action": "unsubscribe", "feed": feed })).await;
    let began = Instant::now();
    loop {
        let (ours, count) = hub_subscribers(&hub, &bob, &us).await;
        let on: bool = w
            .c
            .query_one(
                "SELECT EXISTS (SELECT 1 FROM ot.hub_feed_org_subs o JOIN ot.hub_feeds f ON f.id = o.feed_id WHERE f.org_id = $1 AND f.slug = $2 AND o.state = 'on')",
                &[&w.org, &SLUG],
            )
            .await
            .unwrap()
            .get(0);
        if ours == 0 && !on {
            assert_eq!(count, json!(0), "nobody is subscribed now");
            break;
        }
        assert!(began.elapsed() < Duration::from_secs(30), "the org is still subscribed on the hub 30 s after its last agent left");
        tokio::time::sleep(Duration::from_millis(500)).await;
    }

    // 9. the desktop's routes for the Feeds tab, on the same data
    println!("== step 9");
    use axum::extract::{Path as P, Query, State};
    let q = |post: Option<&str>| crate::http::hub_feeds::FeedQuery {
        hub: "h1".into(),
        feed: SLUG.into(),
        cursor: None,
        limit: Some(64),
        post: post.map(str::to_string),
        file: None,
        revision: None,
    };
    let list = crate::http::hub_feeds::list(State(w.e.clone()), P("feeds-r".to_string())).await.unwrap().0;
    println!("[desktop] list {list}");
    let row = list["feeds"].as_array().and_then(|r| r.iter().find(|f| f["slug"] == json!(SLUG))).cloned().unwrap_or_else(|| panic!("{SLUG} is not in the tab: {list}"));
    assert_eq!(
        (row["ref"].clone(), row["name"].clone(), row["hub_id"].clone(), row["subscribed"].clone(), row["org_subscribed"].clone()),
        (json!(feed), json!("E2E news"), json!(hub.hub_id), json!(0), json!(false)),
        "{row}"
    );
    assert!(list["hubs"].as_array().is_some_and(|h| h.iter().any(|h| h["hub"] == json!("h1") && h["feeds"] == json!(true))), "{list}");
    let posts = crate::http::hub_feeds::posts(State(w.e.clone()), P("feeds-r".to_string()), Query(q(None))).await.unwrap().0;
    println!("[desktop] posts {posts}");
    let view = |id: &str| posts["posts"].as_array().and_then(|ps| ps.iter().find(|p| p["id"] == json!(id))).cloned().unwrap_or_else(|| panic!("{id} is not in the tab's posts"));
    assert_eq!((view(&theirs)["sender"].clone(), view(&theirs)["ours"].clone()), (json!(bob.slug), json!(false)));
    assert_eq!((view(&file_post)["ours"].clone(), view(&file_post)["agent"].clone()), (json!(true), json!("front")));
    assert_eq!(view(&first)["removed"], json!(true));
    assert_eq!(view(&long_post)["body_bytes"], json!(long.len().to_string()));
    assert_eq!(view(&reply_id)["reply_to"]["id"], json!(weak_post));
    let body = crate::http::hub_feeds::body(State(w.e.clone()), P("feeds-r".to_string()), Query(q(Some(&long_post)))).await.unwrap();
    let body = axum::body::to_bytes(body.into_body(), 1 << 20).await.unwrap();
    assert_eq!(body.as_ref(), long.as_bytes(), "the tab's whole text of the long post");
    let subs = crate::http::hub_feeds::subscribers(State(w.e.clone()), P("feeds-r".to_string()), Query(q(None))).await.unwrap().0;
    println!("[desktop] subscribers {subs}");
    assert_eq!((subs["count"].clone(), subs["items"].clone()), (json!(0), json!([])), "the hub's page: nobody subscribed after step 8");

    println!("== steps 5 to 9 passed");
    w.e.shutdown.cancel();
    tokio::time::sleep(Duration::from_millis(500)).await;
    hub.stop().await;
}
