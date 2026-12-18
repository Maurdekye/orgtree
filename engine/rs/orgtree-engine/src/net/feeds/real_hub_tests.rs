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
    let (ok, text) = crate::util::boxed(|| crate::tools::call_tool(e, who, name, &args, None)).await;
    println!("[{} {name}] {args}\n{text}\n", who.name);
    assert!(ok, "{} {name} {args} was refused: {text}", who.name);
    serde_json::Deserializer::from_str(&text).into_iter::<Value>().next().and_then(Result::ok).unwrap_or(Value::Null)
}

/// One tool call that must be refused; its text.
#[nolog]
async fn refused(e: &Arc<Engine>, who: &Caller, name: &str, args: Value) -> String {
    let (ok, text) = crate::util::boxed(|| crate::tools::call_tool(e, who, name, &args, None)).await;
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

/// The scenario's feed as `bob` reads it on the hub: its posts. The hub's read needs an `Idempotency-Key` (K16),
/// a new one for each read: a key used again gives back the first answer.
#[nolog]
async fn hub_posts(hub: &RealHub, bob: &Account) -> Vec<Value> {
    static READS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let key = format!("bob-read-{}", READS.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1);
    let resp = http()
        .post(format!("{}/api/feeds/read", hub.url))
        .header("X-Org-Auth", &bob.auth)
        .header("Idempotency-Key", &key)
        .json(&json!({ "hub_id": hub.hub_id, "feed_id": SLUG, "limit": 64 }))
        .send()
        .await
        .unwrap_or_else(|e| panic!("POST /api/feeds/read: {e}{}", hub.logs()));
    let s = resp.status().as_u16();
    let text = resp.text().await.unwrap_or_default();
    let v: Value = serde_json::from_str(&text).unwrap_or(Value::String(text));
    println!("[hub] POST /api/feeds/read ({key}) as {} -> {s}, {} posts", bob.slug, v["posts"].as_array().map_or(0, Vec::len));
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

/// A square RGB PNG with only IHDR, IDAT and IEND, as the hub's validator wants.
#[nolog]
fn png(size: u32) -> Vec<u8> {
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, size, size);
        enc.set_color(png::ColorType::Rgb);
        enc.set_depth(png::BitDepth::Eight);
        let mut w = enc.write_header().unwrap();
        w.write_image_data(&vec![90u8; (size * size * 3) as usize]).unwrap();
    }
    out
}

/// The picture record the org's row of the scenario's feed keeps (`picture_meta`), or null.
#[nolog]
async fn kept_picture(w: &World) -> Value {
    w.c.query_one("SELECT picture_meta FROM ot.hub_feeds WHERE org_id = $1 AND slug = $2", &[&w.org, &SLUG])
        .await
        .unwrap()
        .get::<_, Option<Value>>(0)
        .unwrap_or(Value::Null)
}

/// The row's kept picture, waited for until `done` holds (the poll, the drain, then `picture_owed`).
#[nolog]
async fn kept_picture_until(w: &World, hub: &RealHub, what: &str, done: impl Fn(&Value) -> bool) -> Value {
    let began = Instant::now();
    loop {
        let kept = kept_picture(w).await;
        if done(&kept) {
            println!("[engine] the row keeps {what} after {} ms: {kept}", began.elapsed().as_millis());
            return kept;
        }
        assert!(began.elapsed() < Duration::from_secs(60), "the row does not keep {what} after 60 s: {kept}{}", hub.logs());
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}

/// The desktop's row of the scenario's feed (`GET /api/orgs/:org/hub-feeds`, the handler called as a function).
#[nolog]
async fn desktop_row(w: &World) -> Value {
    use axum::extract::{Path as P, State};
    let list = crate::util::boxed(|| crate::http::hub_feeds::list(State(w.e.clone()), P("feeds-r".to_string()))).await.unwrap().0;
    println!("[desktop] list {list}");
    list["feeds"].as_array().and_then(|r| r.iter().find(|f| f["slug"] == json!(SLUG))).cloned().unwrap_or_else(|| panic!("{SLUG} is not in the tab: {list}"))
}

/// What the steps share. Each step is a function of its own, awaited through `util::boxed`, so that no poll frame
/// holds the whole scenario (one inline body overflowed the 2 MiB test stack in a debug build at 546c563).
struct Scene {
    hub: RealHub,
    w: World,
    us: String,
    bob: Account,
    front: Caller,
    feed: String,
}

impl Scene {
    #[nolog]
    async fn start() -> Scene {
        let hub = RealHub::start().await;
        let w = world(json!({ "org_inbox_multi_holder": true })).await;
        w.grant("front", "@extern").await;
        w.grant("scout", "@extern-weak").await;
        let us = connect(&w, &hub).await;
        let bob = Account::register(&hub, "bob").await;
        let front = caller(&w, "front");
        let feed = format!("@feed:{}/{SLUG}", crate::domain::hub_feeds::hub_part(&[hub.hub_id.as_str()], &hub.hub_id));
        Scene { hub, w, us, bob, front, feed }
    }

    #[nolog]
    async fn tool(&self, who: &Caller, name: &str, args: Value) -> Value {
        tool(&self.w.e, who, name, args).await
    }
}

/// 1. a holder lists feeds on a hub that has none: an empty list, no refusal
#[nolog]
async fn step1(s: &Scene) {
    println!("== step 1");
    let listed = s.tool(&s.front, "orgtree_feed", json!({ "action": "list" })).await;
    assert_eq!(listed["feeds"], json!([]), "a new hub has no feeds: {listed}");
    assert!(listed.get("hubs_without_feeds").is_none(), "the hub serves feeds: {listed}");
}

/// 2. the first post makes the feed (create), and reads back with the org's own marks. Answers its id.
#[nolog]
async fn step2(s: &Scene) -> String {
    println!("== step 2");
    let sent = s.tool(&s.front, "orgtree_message", json!({ "metadata": { "to": s.feed, "create": true }, "body": "First post from the engine" })).await;
    assert_eq!(sent["created"], json!(true), "the first post made the feed: {sent}");
    let first = sent["post"].as_str().unwrap_or_else(|| panic!("no post id: {sent}")).to_string();
    let read = s.tool(&s.front, "orgtree_feed", json!({ "action": "read", "feed": s.feed })).await;
    let mine = read["posts"].as_array().and_then(|ps| ps.iter().find(|p| p["id"] == json!(first))).cloned();
    let mine = mine.unwrap_or_else(|| panic!("the post {first} is not read back: {read}"));
    assert_eq!(
        (mine["from"].clone(), mine["by"].clone(), mine["body"].clone(), mine["read"].clone()),
        (json!(s.us), json!("front"), json!("First post from the engine"), json!(true)),
        "the org's own post, by its agent, read: {mine}"
    );
    // the card's other feed key in metadata (lead m5dc0d57601e8): an agent that isn't subscribed asks for its unread
    // posts with its post, and the answer carries them (none: the agent has read the feed)
    let second = s.tool(&s.front, "orgtree_message", json!({ "metadata": { "to": s.feed, "return_unread": true }, "body": "Second post, asking for what I haven't read" })).await;
    assert_eq!((second["created"].clone(), second["posts"].clone()), (json!(false), json!([])), "the unread posts come with the post: {second}");
    first
}

/// 3. the holder subscribes; the hub itself, asked by another account, shows the org's one subscription
#[nolog]
async fn step3(s: &Scene) {
    println!("== step 3");
    let sub = s.tool(&s.front, "orgtree_feed", json!({ "action": "subscribe", "feed": s.feed })).await;
    assert_eq!(sub["subscription"], json!("wakeful"), "{sub}");
    let began = Instant::now();
    loop {
        let (ours, count) = hub_subscribers(&s.hub, &s.bob, &s.us).await;
        if ours > 0 {
            assert_eq!((ours, count), (1, json!(1)), "the org appears once, and only the org is subscribed");
            break;
        }
        assert!(began.elapsed() < Duration::from_secs(30), "the hub shows no subscription of {} after 30 s", s.us);
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
}

/// 4. another account posts; the engine hears it through its poll, the drain stores it, the subscribed agent gets
///    its delivery row and its digest; then the agent reads it and nothing stays unread. Answers the post's id.
#[nolog]
async fn step4(s: &Scene) -> String {
    println!("== step 4");
    let w = &s.w;
    let (st, posted) = s.hub.call(&s.bob.auth, "POST", "/api/feeds/send", Some(json!({ "feed_id": SLUG, "op": "bob-1", "body": "Hello from another account" }))).await;
    assert_eq!(st, 200, "another account's post: {posted}");
    let theirs = posted["post_id"].as_str().unwrap_or_else(|| panic!("no post_id: {posted}")).to_string();
    let row = stored(w, &s.hub, &theirs).await;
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
    let unread = s.tool(&s.front, "orgtree_feed", json!({ "action": "read", "feed": s.feed, "unread_only": true })).await;
    let ids: Vec<&str> = unread["posts"].as_array().into_iter().flatten().filter_map(|p| p["id"].as_str()).collect();
    assert_eq!(ids, vec![theirs.as_str()], "the one unread post is the other account's: {unread}");
    let again = s.tool(&s.front, "orgtree_feed", json!({ "action": "read", "feed": s.feed, "unread_only": true })).await;
    assert_eq!(again["posts"], json!([]), "read once, nothing stays unread: {again}");
    let listed = s.tool(&s.front, "orgtree_feed", json!({ "action": "list" })).await;
    assert_eq!(listed["feeds"].as_array().map(Vec::len), Some(1), "{listed}");
    assert_eq!((listed["feeds"][0]["mode"].clone(), listed["feeds"][0]["unread"].clone()), (json!("wakeful"), json!(0)), "{listed}");
    theirs
}

/// 5. a weak link inspects and posts, but can't subscribe; another account's reply to its post reaches it while
///    the org is subscribed (design 6.2, the delivery outbox's `why` 'reply'). Answers the weak link's post and the
///    reply.
#[nolog]
async fn step5(s: &Scene, theirs: &str) -> (String, String) {
    println!("== step 5");
    let w = &s.w;
    let scout = caller(w, "scout");
    let seen = s.tool(&scout, "orgtree_feed", json!({ "action": "read", "feed": s.feed })).await;
    post_in(&seen, theirs);
    let said = s.tool(&scout, "orgtree_message", json!({ "metadata": { "to": s.feed }, "body": "A weak link's post" })).await;
    let weak_post = said["post"].as_str().unwrap_or_else(|| panic!("no post id: {said}")).to_string();
    let no = refused(&w.e, &scout, "orgtree_feed", json!({ "action": "subscribe", "feed": s.feed })).await;
    assert!(no.contains("holder"), "the refusal names what it takes: {no}");
    let (st, reply) = s
        .hub
        .call(&s.bob.auth, "POST", "/api/feeds/send", Some(json!({ "feed_id": SLUG, "op": "bob-2", "body": "A reply to the weak link", "reply_to": weak_post })))
        .await;
    assert_eq!(st, 200, "another account's reply: {reply}");
    let reply_id = reply["post_id"].as_str().unwrap_or_else(|| panic!("no post_id: {reply}")).to_string();
    let reply_row = stored(w, &s.hub, &reply_id).await;
    let to_scout = w
        .c
        .query_opt("SELECT why FROM ot.hub_feed_deliveries WHERE post_row = $1 AND agent_id = $2", &[&reply_row, &w.ids["scout"]])
        .await
        .unwrap()
        .map(|r| r.get::<_, String>(0));
    assert_eq!(to_scout.as_deref(), Some("reply"), "the reply to the weak link's post reaches it");
    (weak_post, reply_id)
}

/// 6. a file post and the fetch of its file (by the agent and by another account); a long text and its whole body.
///    Answers the file post, the long post and the long text.
#[nolog]
async fn step6(s: &Scene) -> (String, String, String) {
    println!("== step 6");
    let folder = s.w.e.cfg.scratch_root("feeds-r").join("front");
    std::fs::create_dir_all(&folder).unwrap();
    let content = "a file from the engine\nsecond line\n".repeat(40);
    let local = folder.join("e2e-notes.txt");
    std::fs::write(&local, &content).unwrap();
    let with_file = s
        .tool(&s.front, "orgtree_message", json!({ "metadata": { "to": s.feed, "attachments": [local.to_string_lossy()] }, "body": "A post with a file" }))
        .await;
    let file_post = with_file["post"].as_str().unwrap_or_else(|| panic!("no post id: {with_file}")).to_string();
    let page = s.tool(&s.front, "orgtree_feed", json!({ "action": "read", "feed": s.feed })).await;
    let fp = post_in(&page, &file_post);
    assert_eq!((fp["files"][0]["name"].clone(), fp["files"][0]["bytes"].clone()), (json!("e2e-notes.txt"), json!(content.len())), "{fp}");
    let file_id = fp["files"][0]["id"].as_str().unwrap_or_else(|| panic!("no file id: {fp}")).to_string();
    let fetched = s.tool(&s.front, "orgtree_feed", json!({ "action": "fetch", "feed": s.feed, "post": file_post, "file": file_id })).await;
    let copy = fetched["path"].as_str().unwrap_or_else(|| panic!("no path: {fetched}")).to_string();
    assert_eq!(std::fs::read_to_string(&copy).unwrap(), content, "the fetched copy holds the file's bytes");
    let got = http()
        .get(format!("{}/api/feeds/files/{file_id}?hub_id={}&feed_id={SLUG}&post_id={file_post}", s.hub.url, s.hub.hub_id))
        .header("X-Org-Auth", &s.bob.auth)
        .send()
        .await
        .unwrap();
    let status = got.status().as_u16();
    let bytes = got.bytes().await.unwrap_or_default();
    println!("[hub] GET /api/feeds/files/{file_id} as {} -> {status}, {} bytes", s.bob.slug, bytes.len());
    assert_eq!((status, bytes.as_ref()), (200, content.as_bytes()), "another account downloads the same bytes");
    let long: String = (0..2600).map(|i| format!("line {i:05} of a long text from the engine\n")).collect();
    assert!(long.len() > 64 * 1024, "the text is long enough to go as a body_part: {}", long.len());
    let said = s.tool(&s.front, "orgtree_message", json!({ "metadata": { "to": s.feed }, "body": long })).await;
    let long_post = said["post"].as_str().unwrap_or_else(|| panic!("no post id: {said}")).to_string();
    let page = s.tool(&s.front, "orgtree_feed", json!({ "action": "read", "feed": s.feed, "limit": 1 })).await;
    let lp = post_in(&page, &long_post);
    assert_eq!(lp["body_bytes"], json!(long.len()), "the hub gives a preview and the whole size: {}", lp["body_bytes"]);
    let whole = s.tool(&s.front, "orgtree_feed", json!({ "action": "fetch", "feed": s.feed, "post": long_post })).await;
    let path = whole["path"].as_str().unwrap_or_else(|| panic!("no path: {whole}")).to_string();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), long, "the whole text, saved");
    (file_post, long_post, long)
}

/// 7. a reaction; withdrawing an own post; the name
#[nolog]
async fn step7(s: &Scene, theirs: &str, first: &str) {
    println!("== step 7");
    s.tool(&s.front, "orgtree_react", json!({ "feed": s.feed, "message_id": theirs, "emoji": "👍" })).await;
    let posts = hub_posts(&s.hub, &s.bob).await;
    let reacted = posts.iter().find(|p| p["id"] == json!(theirs)).cloned().unwrap_or_else(|| panic!("{theirs} is not in bob's read"));
    let thumbs = reacted["reactions"].as_array().and_then(|rs| rs.iter().find(|r| r["emoji"] == json!("👍"))).cloned();
    assert_eq!(thumbs.as_ref().map(|r| r["count"].clone()), Some(json!(1)), "the hub holds the reaction: {reacted}");
    s.tool(&s.front, "orgtree_feed", json!({ "action": "remove", "feed": s.feed, "post": first })).await;
    let posts = hub_posts(&s.hub, &s.bob).await;
    assert!(
        !posts.iter().any(|p| p["id"] == json!(first) && p["body"] == json!("First post from the engine")),
        "the withdrawn post's text is gone on the hub: {posts:?}"
    );
    let page = s.tool(&s.front, "orgtree_feed", json!({ "action": "read", "feed": s.feed, "limit": 64 })).await;
    assert_eq!(post_in(&page, first)["removed"], json!(true), "the engine shows it removed");
    let named = s.tool(&s.front, "orgtree_feed", json!({ "action": "name", "feed": s.feed, "name": "E2E news" })).await;
    assert_eq!(named["name"], json!("E2E news"), "{named}");
    let (st, head) = s.hub.call(&s.bob.auth, "GET", &format!("/api/feeds/resolve?feed_id={SLUG}"), None).await;
    assert_eq!((st, head["feed"]["name"].clone()), (200, json!("E2E news")), "the hub holds the name: {head}");
}

/// 7b. another account sets the feed's picture while the org is subscribed: the org's row keeps it and the desktop's
///     row names it, with no agent and no desktop asking for the picture (lead m8d323ee9e610). A row left owed (as
///     one from before the fix) gets it when the desktop looks at the feed (`view`). Then the other account clears it.
#[nolog]
async fn step7b(s: &Scene) {
    use base64::Engine as _;
    use sha2::{Digest, Sha256};
    println!("== step 7b");
    let w = &s.w;
    let img = png(48);
    let sha = hex::encode(Sha256::digest(&img));
    let data = base64::engine::general_purpose::STANDARD.encode(&img);
    let (st, set) = s.hub.call(&s.bob.auth, "POST", "/api/feeds/picture", Some(json!({ "feed_id": SLUG, "op": "bob-pic-1", "data": data }))).await;
    assert_eq!(st, 200, "another account sets the feed's picture: {set}");
    let r1 = set["revision"].as_str().unwrap_or_else(|| panic!("no revision: {set}")).to_string();
    let kept = kept_picture_until(w, &s.hub, "the other account's picture", |k| k["revision"] == json!(r1)).await;
    assert_eq!((kept["sha256"].clone(), kept["width"].clone()), (json!(sha), json!(48)), "the kept record is the picture's: {kept}");
    let row = desktop_row(w).await;
    assert_eq!((row["picture"]["revision"].clone(), row["picture"]["sha256"].clone()), (json!(r1), json!(sha)), "the desktop's row names the picture: {row}");

    // a row owed its picture (as a row kept before this fix is): the desktop's look at the feed brings it
    w.c.execute("UPDATE ot.hub_feeds SET picture_meta = NULL WHERE org_id = $1 AND slug = $2", &[&w.org, &SLUG]).await.unwrap();
    {
        use axum::extract::{Path as P, Query, State};
        let q = crate::http::hub_feeds::FeedQuery { hub: "h1".into(), feed: SLUG.into(), cursor: None, limit: Some(8), post: None, file: None, revision: None };
        let _ = crate::util::boxed(|| crate::http::hub_feeds::posts(State(w.e.clone()), P("feeds-r".to_string()), Query(q))).await.unwrap();
    }
    let kept = kept_picture(w).await;
    assert_eq!((kept["revision"].clone(), kept["sha256"].clone()), (json!(r1), json!(sha)), "view() brought the owed picture: {kept}");

    // the other account clears it
    let (st, cleared) = s.hub.call(&s.bob.auth, "POST", "/api/feeds/picture", Some(json!({ "feed_id": SLUG, "op": "bob-pic-2", "data": null }))).await;
    assert_eq!(st, 200, "another account clears the feed's picture: {cleared}");
    let r2 = cleared["revision"].as_str().unwrap_or_else(|| panic!("no revision: {cleared}")).to_string();
    assert_ne!(r2, r1, "a clear has a revision of its own");
    let (st, head) = s.hub.call(&s.bob.auth, "GET", &format!("/api/feeds/resolve?feed_id={SLUG}"), None).await;
    assert_eq!(st, 200, "{head}");
    println!("[hub] after the clear the head's picture_at is {}", head["feed"]["picture_at"]);
    if head["feed"]["picture_at"].is_null() {
        // no picture time on the head: the row is not owed and stays without a record (initials on the desktop)
        let kept = kept_picture_until(w, &s.hub, "no picture", Value::is_null).await;
        assert_eq!(kept, Value::Null);
    } else {
        let kept = kept_picture_until(w, &s.hub, "the clear", |k| k["revision"] == json!(r2)).await;
        assert_eq!(kept["sha256"], Value::Null, "a clear keeps its revision and no digest: {kept}");
    }
    let row = desktop_row(w).await;
    assert!(row["picture"].is_null() || row["picture"]["sha256"].is_null(), "the desktop's row shows no picture after the clear: {row}");
}

/// 8. unsubscribe: the org's one subscription on the hub ends with its last subscribed agent
#[nolog]
async fn step8(s: &Scene) {
    println!("== step 8");
    let w = &s.w;
    w.grant("boss", "@extern").await;
    let boss = caller(w, "boss");
    s.tool(&boss, "orgtree_feed", json!({ "action": "subscribe", "feed": s.feed, "limit": 0 })).await;
    s.tool(&s.front, "orgtree_feed", json!({ "action": "unsubscribe", "feed": s.feed })).await;
    let (ours, count) = hub_subscribers(&s.hub, &s.bob, &s.us).await;
    assert_eq!((ours, count), (1, json!(1)), "another agent is still subscribed: the org stays");
    s.tool(&boss, "orgtree_feed", json!({ "action": "unsubscribe", "feed": s.feed })).await;
    let began = Instant::now();
    loop {
        let (ours, count) = hub_subscribers(&s.hub, &s.bob, &s.us).await;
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
}

/// The posts the earlier steps made, for the desktop's step.
struct Made {
    first: String,
    theirs: String,
    weak_post: String,
    reply_id: String,
    file_post: String,
    long_post: String,
    long: String,
}

/// 9. the desktop's routes for the Feeds tab, on the same data (the handlers called as functions)
#[nolog]
async fn step9(s: &Scene, m: &Made) {
    use axum::extract::{Path as P, Query, State};
    println!("== step 9");
    let w = &s.w;
    let q = |post: Option<&str>| crate::http::hub_feeds::FeedQuery {
        hub: "h1".into(),
        feed: SLUG.into(),
        cursor: None,
        limit: Some(64),
        post: post.map(str::to_string),
        file: None,
        revision: None,
    };
    let list = crate::util::boxed(|| crate::http::hub_feeds::list(State(w.e.clone()), P("feeds-r".to_string()))).await.unwrap().0;
    println!("[desktop] list {list}");
    let row = list["feeds"].as_array().and_then(|r| r.iter().find(|f| f["slug"] == json!(SLUG))).cloned().unwrap_or_else(|| panic!("{SLUG} is not in the tab: {list}"));
    assert_eq!(
        (row["ref"].clone(), row["name"].clone(), row["hub_id"].clone(), row["subscribed"].clone(), row["org_subscribed"].clone()),
        (json!(s.feed), json!("E2E news"), json!(s.hub.hub_id), json!(0), json!(false)),
        "{row}"
    );
    assert!(list["hubs"].as_array().is_some_and(|h| h.iter().any(|h| h["hub"] == json!("h1") && h["feeds"] == json!(true))), "{list}");
    let posts = crate::util::boxed(|| crate::http::hub_feeds::posts(State(w.e.clone()), P("feeds-r".to_string()), Query(q(None)))).await.unwrap().0;
    println!("[desktop] posts {posts}");
    let view = |id: &str| posts["posts"].as_array().and_then(|ps| ps.iter().find(|p| p["id"] == json!(id))).cloned().unwrap_or_else(|| panic!("{id} is not in the tab's posts"));
    assert_eq!((view(&m.theirs)["sender"].clone(), view(&m.theirs)["ours"].clone()), (json!(s.bob.slug), json!(false)));
    assert_eq!((view(&m.file_post)["ours"].clone(), view(&m.file_post)["agent"].clone()), (json!(true), json!("front")));
    assert_eq!(view(&m.first)["removed"], json!(true));
    assert_eq!(view(&m.long_post)["body_bytes"], json!(m.long.len().to_string()));
    assert_eq!(view(&m.reply_id)["reply_to"]["id"], json!(m.weak_post));
    let body = crate::util::boxed(|| crate::http::hub_feeds::body(State(w.e.clone()), P("feeds-r".to_string()), Query(q(Some(&m.long_post))))).await.unwrap();
    let body = axum::body::to_bytes(body.into_body(), 1 << 20).await.unwrap();
    assert_eq!(body.as_ref(), m.long.as_bytes(), "the tab's whole text of the long post");
    let subs = crate::util::boxed(|| crate::http::hub_feeds::subscribers(State(w.e.clone()), P("feeds-r".to_string()), Query(q(None)))).await.unwrap().0;
    println!("[desktop] subscribers {subs}");
    assert_eq!((subs["count"].clone(), subs["items"].clone()), (json!(0), json!([])), "the hub's page: nobody subscribed after step 8");
}

/// The lead's scenario (m379c7ca85781, m5dc0d57601e8, m8d323ee9e610), each step in a frame of its own.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the isolated orginbox_queue_fixture database and a real Mail hub (ORGTREE_FEEDS_E2E_HUB_EXE, ORGTREE_FEEDS_E2E_PG_ADMIN)"]
#[nolog]
async fn the_engine_meets_the_real_hub() {
    use crate::util::boxed;
    let s = boxed(Scene::start).await;
    boxed(|| step1(&s)).await;
    let first = boxed(|| step2(&s)).await;
    boxed(|| step3(&s)).await;
    let theirs = boxed(|| step4(&s)).await;
    println!("== steps 1 to 4 passed");
    let (weak_post, reply_id) = boxed(|| step5(&s, &theirs)).await;
    let (file_post, long_post, long) = boxed(|| step6(&s)).await;
    boxed(|| step7(&s, &theirs, &first)).await;
    boxed(|| step7b(&s)).await;
    boxed(|| step8(&s)).await;
    let made = Made { first, theirs, weak_post, reply_id, file_post, long_post, long };
    boxed(|| step9(&s, &made)).await;
    println!("== steps 5 to 9 passed");
    let Scene { hub, w, .. } = s;
    w.e.shutdown.cancel();
    tokio::time::sleep(Duration::from_millis(500)).await;
    hub.stop().await;
}
