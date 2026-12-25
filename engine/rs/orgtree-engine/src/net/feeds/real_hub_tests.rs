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
    exe: PathBuf,
    db_url: String,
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
        let db_url = format!("{base}/{db}");
        RealHub { child, url, hub_id, dir, admin, db, exe, db_url }
    }

    /// One command of the hub's operator (`orgtree-mailhub ...`), beside the running hub on its database.
    #[nolog]
    async fn operator(&self, args: &[&str]) {
        let mut cmd = tokio::process::Command::new(&self.exe);
        for (k, _) in std::env::vars() {
            if k.starts_with("HUB_") {
                cmd.env_remove(k);
            }
        }
        cmd.args(args).env("HUB_DATABASE_URL", &self.db_url).env("HUB_DATA", self.dir.join("hub-data")).stdin(std::process::Stdio::null()).kill_on_drop(true);
        #[cfg(windows)]
        cmd.creation_flags(crate::winproc::CREATE_NO_WINDOW);
        let out = tokio::time::timeout(Duration::from_secs(60), cmd.output()).await.expect("the operator's command ends").unwrap();
        println!("[operator] {args:?} -> {} {}{}", out.status, String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        assert!(out.status.success(), "{args:?}");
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
    meet(w, hub).await
}

/// `connect` with the org's hubs and identity as the database holds them: what an engine does when it starts.
#[nolog]
async fn meet(w: &World, hub: &RealHub) -> String {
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

/// Another account's post on the scenario's feed (a reply when `reply_to` is given), stored by the engine. Answers
/// its id and the engine's row.
#[nolog]
async fn bob_says(s: &Scene, op: &str, body: &str, reply_to: Option<&str>) -> (String, i64) {
    let mut req = json!({ "feed_id": SLUG, "op": op, "body": body });
    if let Some(r) = reply_to {
        req["reply_to"] = json!(r);
    }
    let (st, posted) = s.hub.call(&s.bob.auth, "POST", "/api/feeds/send", Some(req)).await;
    assert_eq!(st, 200, "another account's post {op}: {posted}");
    let id = posted["post_id"].as_str().unwrap_or_else(|| panic!("no post_id: {posted}")).to_string();
    let row = stored(&s.w, &s.hub, &id).await;
    (id, row)
}

/// One agent's delivery row of a stored post, with the flags' columns (interface 8.1, migration 0108).
#[derive(Debug, PartialEq)]
struct Row {
    wake: bool,
    mention: bool,
    reply_to: Option<String>,
    held: bool,
}

#[nolog]
async fn row_of(w: &World, post_row: i64, agent: &str) -> Option<Row> {
    w.c.query_opt(
        "SELECT wake, ref_mention, ref_reply_to, held FROM ot.hub_feed_deliveries WHERE post_row = $1 AND agent_id = $2",
        &[&post_row, &w.ids[agent]],
    )
    .await
    .unwrap()
    .map(|r| Row { wake: r.get(0), mention: r.get(1), reply_to: r.get(2), held: r.get(3) })
}

/// The agent's newest feed mail so far (0 if none). A digest above it is new; one at or below it was a waiting digest
/// the pass extended, whose `notice` the earlier posts already decided (an agent of this scene never takes its mail).
#[nolog]
async fn last_feed_mail(w: &World, agent: &str) -> i64 {
    w.c.query_one(
        "SELECT COALESCE(max(id), 0) FROM ot.mail WHERE org_id = $1 AND recipient_agent_id = $2 AND kind = 'feed'",
        &[&w.org, &w.ids[agent]],
    )
    .await
    .unwrap()
    .get(0)
}

/// The agent's feed mail (a digest, new or extended) whose text holds `needle`, if any: its id, notice and body.
#[nolog]
async fn feed_mail_with(w: &World, agent: &str, needle: &str) -> Option<(i64, bool, String)> {
    w.c.query_opt(
        "SELECT id, notice, body FROM ot.mail WHERE org_id = $1 AND recipient_agent_id = $2 AND kind = 'feed' AND strpos(body, $3) > 0
          ORDER BY id DESC LIMIT 1",
        &[&w.org, &w.ids[agent], &needle],
    )
    .await
    .unwrap()
    .map(|r| (r.get(0), r.get(1), r.get(2)))
}

/// `feed_mail_with`, waited for (the drain, then the digest pass).
#[nolog]
async fn digest_with(s: &Scene, agent: &str, needle: &str) -> (i64, bool, String) {
    let began = Instant::now();
    loop {
        if let Some(m) = feed_mail_with(&s.w, agent, needle).await {
            println!("[engine] {agent}'s digest {} (notice {}) holds {needle} after {} ms:\n{}\n", m.0, m.1, began.elapsed().as_millis(), m.2);
            return m;
        }
        assert!(began.elapsed() < Duration::from_secs(30), "{agent} got no digest holding {needle} in 30 s{}", s.hub.logs());
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}

/// The digest's head line of the post `id` (`— id <id> · …`).
#[nolog]
fn head_of<'a>(body: &'a str, id: &str) -> &'a str {
    let at = format!("— id {id} ");
    body.lines().find(|l| l.starts_with(&at)).unwrap_or_else(|| panic!("no head line names {id}: {body}"))
}

/// The object of a digest in the read form (K55 rev 17 point 3): the JSON after its first line.
#[nolog]
fn read_form(body: &str) -> Value {
    let rest = body.split_once('\n').map(|x| x.1).unwrap_or("");
    serde_json::Deserializer::from_str(rest)
        .into_iter::<Value>()
        .next()
        .and_then(Result::ok)
        .unwrap_or_else(|| panic!("no read answer in the digest: {body}"))
}

/// One agent tool call, answered: its JSON head and its whole text (the lines after the JSON say what happened).
#[nolog]
async fn tool_text(s: &Scene, who: &Caller, name: &str, args: Value) -> (Value, String) {
    let (ok, text) = crate::util::boxed(|| crate::tools::call_tool(&s.w.e, who, name, &args, None)).await;
    println!("[{} {name}] {args}\n{text}\n", who.name);
    assert!(ok, "{} {name} {args} was refused: {text}", who.name);
    let head = serde_json::Deserializer::from_str(&text).into_iter::<Value>().next().and_then(Result::ok).unwrap_or(Value::Null);
    (head, text)
}

/// One call of the user tools as the user's MCP connection sends it (`tools/call` through `usermcp::handle`); its
/// JSON.
#[nolog]
async fn user_tool(s: &Scene, name: &str, args: Value) -> Value {
    let org = s.w.e.orgs.by_id(s.w.org).expect("the fixture's org handle");
    let msg = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": name, "arguments": args } });
    let res = crate::util::boxed(|| crate::tools::usermcp::handle(&s.w.e, Some(&org), &msg)).await;
    let text = res["result"]["content"][0]["text"].as_str().unwrap_or_default().to_string();
    println!("[user {name}] {args}\n{text}\n");
    assert_ne!(res["result"]["isError"], json!(true), "the user's {name} {args} was refused: {text}");
    serde_json::Deserializer::from_str(&text).into_iter::<Value>().next().and_then(Result::ok).unwrap_or(Value::Null)
}

/// The agent's system notices about the scenario's feed (the org switch's lines): notice flag and text, oldest first.
#[nolog]
async fn switch_lines(s: &Scene, agent: &str) -> Vec<(bool, String)> {
    let rows = s
        .w
        .c
        .query(
            "SELECT notice, body FROM ot.mail WHERE org_id = $1 AND recipient_agent_id = $2 AND kind = 'system' AND sender = '@system'
               AND strpos(body, $3) > 0 ORDER BY id",
            &[&s.w.org, &s.w.ids[agent], &s.feed],
        )
        .await
        .unwrap();
    rows.iter().map(|r| (r.get(0), r.get(1))).collect()
}

/// The agent's own `references_only` on its live subscription of the scenario's feed, as stored.
#[nolog]
async fn own_references_only(w: &World, agent: &str) -> bool {
    w.c.query_one(
        "SELECT s.references_only FROM ot.hub_feed_agent_subs s JOIN ot.hub_feeds f ON f.id = s.feed_id
          WHERE f.org_id = $1 AND f.slug = $2 AND s.agent_id = $3 AND s.ended_at IS NULL",
        &[&w.org, &SLUG, &w.ids[agent]],
    )
    .await
    .unwrap()
    .get(0)
}

/// How many of these stored posts (`ot.hub_feed_posts` rows) the agent has no read mark on.
#[nolog]
async fn unmarked(w: &World, agent: &str, rows: &[i64]) -> i64 {
    w.c.query_one(
        "SELECT count(*) FROM ot.hub_feed_posts p WHERE p.id = ANY($1)
            AND NOT EXISTS (SELECT 1 FROM ot.hub_feed_marks m WHERE m.feed_id = p.feed_id AND m.agent_id = $2 AND m.lo <= p.seq AND m.hi >= p.seq)",
        &[&rows, &w.ids[agent]],
    )
    .await
    .unwrap()
    .get(0)
}

/// The agent's unread number of the scenario's feed as `list` gives it, asked once: it must be known at once.
#[nolog]
async fn unread_of(s: &Scene, who: &Caller) -> i64 {
    let l = s.tool(who, "orgtree_feed", json!({ "action": "list" })).await;
    let row = l["feeds"].as_array().and_then(|fs| fs.iter().find(|f| f["feed"] == json!(s.feed))).cloned();
    let row = row.unwrap_or_else(|| panic!("{} is not in {}'s list: {l}", s.feed, who.name));
    row["unread"].as_i64().unwrap_or_else(|| panic!("{}'s unread number is not known: {l}", who.name))
}

/// 10. (K55) a quiet subscription that a mention of the org still wakes: a plain post makes a quiet digest; then
///     another account names the org's address as the hub gives it, in other letter case (K57.4); the row wakes, the
///     same digest turns waking, and its head line says why.
#[nolog]
async fn step10(s: &Scene) {
    println!("== step 10");
    let w = &s.w;
    assert_eq!(s.us, s.us.to_lowercase(), "the hub gives the org's address in lower case");
    let (sub, text) = tool_text(s, &s.front, "orgtree_feed", json!({ "action": "subscribe", "feed": s.feed, "wake": false, "limit": 0 })).await;
    assert_eq!(
        (sub["subscription"].clone(), sub["wake_on_reference"].clone(), sub["references_only"].clone(), sub["org_references_only"].clone()),
        (json!("passive"), json!(true), json!(false), json!(false)),
        "{sub}"
    );
    assert_eq!(sub["delivery"], json!("passive; a mention of your org or a reply to its posts still wakes you"), "{sub}");
    assert!(text.contains("Subscribed, passive; a mention of your org or a reply to its posts still wakes you."), "{text}");
    // a plain post first: it wakes nobody, and its digest is a quiet notice (front's earlier digests went with step 8's
    // unsubscribe, so this one is new)
    let before = last_feed_mail(w, "front").await;
    let (plain, row) = bob_says(s, "bob-10a", "A plain post", None).await;
    assert_eq!(row_of(w, row, "front").await, Some(Row { wake: false, mention: false, reply_to: None, held: false }), "front's row of the plain post");
    let (quiet, notice, _) = digest_with(s, "front", &plain).await;
    assert!(quiet > before && notice, "a new digest of a post that wakes nobody is a quiet notice");
    // the mention joins that waiting digest, and the digest turns waking (K55: a reference turns a quiet digest waking)
    let (id, row) = bob_says(s, "bob-10b", &format!("Please look, @net:{}", s.us.to_uppercase()), None).await;
    assert_eq!(row_of(w, row, "front").await, Some(Row { wake: true, mention: true, reply_to: None, held: false }), "front's row of the mention");
    let (mail, notice, body) = digest_with(s, "front", &id).await;
    assert_eq!((mail, notice), (quiet, false), "the mention extends the same mail, which now wakes");
    assert!(body.contains(&plain), "the plain post stays in it: {body}");
    let head = head_of(&body, &id);
    assert!(head.ends_with(" · mentions your org"), "the head line says why: {head}");
}

/// 11. a reply to the org's own post wakes the quiet subscription too; then `wake_on_reference=false` alone changes
///     only that, and the next mention doesn't wake; a reply to the weak link's post reaches the weak link (as in
///     step 5) and is no reference for front (K55 2a, the user's exception).
#[nolog]
async fn step11(s: &Scene, weak_post: &str) {
    println!("== step 11");
    let w = &s.w;
    let said = s.tool(&s.front, "orgtree_message", json!({ "metadata": { "to": s.feed }, "body": "The org's post, for a reply" })).await;
    let ours = said["post"].as_str().unwrap_or_else(|| panic!("no post id: {said}")).to_string();
    let (reply, row) = bob_says(s, "bob-11a", "A reply to the org's post", Some(&ours)).await;
    assert_eq!(
        row_of(w, row, "front").await,
        Some(Row { wake: true, mention: false, reply_to: Some(ours.clone()), held: false }),
        "front's row of the reply to the org's post"
    );
    let (_, _, body) = digest_with(s, "front", &reply).await;
    let head = head_of(&body, &reply);
    assert!(head.contains(&format!(" · reply to {ours} (your org's post)")), "the head line says why: {head}");

    // wake_on_reference=false alone, on front's subscription: the answer names the new mode
    let (sub, text) = tool_text(s, &s.front, "orgtree_feed", json!({ "action": "subscribe", "feed": s.feed, "wake_on_reference": false })).await;
    assert_eq!(
        (sub["subscription"].clone(), sub["wake_on_reference"].clone(), sub["references_only"].clone(), sub["delivery"].clone()),
        (json!("passive"), json!(false), json!(false), json!("passive")),
        "{sub}"
    );
    assert!(text.contains("Still subscribed; now passive. Notices already waiting stay as they are."), "{text}");
    let before = last_feed_mail(w, "front").await;
    let (id, row) = bob_says(s, "bob-11b", &format!("@net:{} once more", s.us), None).await;
    assert_eq!(row_of(w, row, "front").await, Some(Row { wake: false, mention: true, reply_to: None, held: false }), "the mention no longer wakes front");
    let (mail, notice, _) = digest_with(s, "front", &id).await;
    if mail > before {
        assert!(notice, "a new digest of a post that wakes nobody is a quiet notice");
    } else {
        println!("[engine] the mention extended front's waiting digest {mail}");
    }

    // the weak link's case
    let (reply, row) = bob_says(s, "bob-11c", "Another reply to the weak link", Some(weak_post)).await;
    let to_scout = w
        .c
        .query_opt("SELECT why FROM ot.hub_feed_deliveries WHERE post_row = $1 AND agent_id = $2", &[&row, &w.ids["scout"]])
        .await
        .unwrap()
        .map(|r| r.get::<_, String>(0));
    assert_eq!(to_scout.as_deref(), Some("reply"), "the reply {reply} to the weak link's post reaches it");
    assert_eq!(
        row_of(w, row, "front").await,
        Some(Row { wake: false, mention: false, reply_to: None, held: false }),
        "for front a reply to the weak link's post is no reference"
    );
}

/// 12. (K55 rev 17) references only: plain posts are held (rows, no digest, still unread), a post the agent reads
///     meanwhile is not brought again (point 5), and a mention brings the rest and itself as one digest in the read
///     form.
#[nolog]
async fn step12(s: &Scene) {
    println!("== step 12");
    let w = &s.w;
    let boss = caller(w, "boss");
    let (sub, text) = tool_text(s, &boss, "orgtree_feed", json!({ "action": "subscribe", "feed": s.feed, "references_only": true, "limit": 0 })).await;
    assert_eq!(
        (sub["subscription"].clone(), sub["references_only"].clone(), sub["org_references_only"].clone(), sub["delivery"].clone()),
        (json!("wakeful"), json!(true), json!(false), json!("wakeful; references only")),
        "{sub}"
    );
    assert!(
        text.contains("Subscribed, references only: posts reach you only with a post that mentions your org or replies to one of its posts; that post brings the ones held before it, and it wakes you."),
        "{text}"
    );
    let u0 = unread_of(s, &boss).await;
    let (a, a_row) = bob_says(s, "bob-12a", "Plain post A", None).await;
    let (b, b_row) = bob_says(s, "bob-12b", "Plain post B", None).await;
    for (id, row) in [(&a, a_row), (&b, b_row)] {
        assert_eq!(row_of(w, row, "boss").await, Some(Row { wake: false, mention: false, reply_to: None, held: true }), "boss's row of {id} is held");
    }
    // front, quiet, gets A and B as they come: its digest shows that the pass has run past them
    digest_with(s, "front", &b).await;
    assert_eq!(row_of(w, b_row, "front").await.map(|r| (r.wake, r.held)), Some((false, false)), "front is on all posts");
    assert!(feed_mail_with(w, "boss", &a).await.is_none() && feed_mail_with(w, "boss", &b).await.is_none(), "no digest brings boss a held post");
    // A and B wait unread, and list marks nothing: delivered posts keep the org's copy covering the feed, so list's
    // number is exact at once (ticket feeds-an-agent-s-unread-count-of-a-subscribed-fe); the read marks say the same
    let u1 = unread_of(s, &boss).await;
    assert_eq!(u1, u0 + 2, "A and B wait unread (list marks nothing)");
    assert_eq!(unmarked(w, "boss", &[a_row, b_row]).await, 2, "boss has no read mark on A or B");

    // point 5: boss reads B alone (a page of one, the newest)
    let page = s.tool(&boss, "orgtree_feed", json!({ "action": "read", "feed": s.feed, "limit": 1 })).await;
    let ids: Vec<&str> = page["posts"].as_array().into_iter().flatten().filter_map(|p| p["id"].as_str()).collect();
    assert_eq!(ids, vec![b.as_str()], "a page of one is the newest post: {page}");

    let (c, c_row) = bob_says(s, "bob-12c", &format!("C names @net:{}", s.us), None).await;
    assert_eq!(row_of(w, c_row, "boss").await, Some(Row { wake: true, mention: true, reply_to: None, held: false }), "boss's row of the mention");
    let (_, notice, body) = digest_with(s, "boss", &c).await;
    assert!(!notice, "the reference wakes boss");
    let first = body.lines().next().unwrap_or("");
    assert_eq!(
        first,
        format!("Feed #{SLUG} \"E2E news\" ({}) · references only: 2 new posts up to the newest that references your org, as orgtree_feed action=read answers them:", s.feed),
        "the read form's first line"
    );
    let o = read_form(&body);
    assert_eq!(o["feed"], json!(s.feed), "{o}");
    let got: Vec<(Value, Value)> = o["posts"]
        .as_array()
        .map(|ps| ps.iter().map(|p| (p["id"].clone(), p.get("reference").cloned().unwrap_or(Value::Null))).collect())
        .unwrap_or_default();
    assert_eq!(got, vec![(json!(a), Value::Null), (json!(c), json!("mentions your org"))], "A (held, unread) and C, oldest first; B, read, is not brought: {o}");
    assert!(o["more_unread"].is_number() || o["more_unread"].is_null(), "more_unread is a count or unknown: {o}");
}

/// 13. (K55, the org level) the user's switch through the user tools: front, on all, is held from then on and gets
///     the notice line; boss asking for all is clamped and told, and its own value is kept; back to all, both get
///     the line back, and what was held arrives with the next post delivered (point 8).
#[nolog]
async fn step13(s: &Scene) {
    println!("== step 13");
    let w = &s.w;
    let boss = caller(w, "boss");
    let on = user_tool(s, "orgtree_feed", json!({ "action": "org", "feed": s.feed, "org_references_only": true })).await;
    assert_eq!(
        (on["org_references_only"].clone(), on["affected"].clone()),
        (json!(true), json!(1)),
        "front, on all, is the one agent whose delivery changes; boss is references only by its own choice: {on}"
    );
    let line_on = crate::domain::hub_feed_events::org_switch_notice(&s.feed, true);
    assert_eq!(switch_lines(s, "front").await, vec![(true, line_on.clone())], "front's one quiet line");
    assert_eq!(switch_lines(s, "boss").await, Vec::<(bool, String)>::new(), "boss's delivery didn't change");

    // the clamp: boss asks for every post while the org's value is on
    let (sub, text) = tool_text(s, &boss, "orgtree_feed", json!({ "action": "subscribe", "feed": s.feed, "references_only": false })).await;
    assert_eq!(
        (sub["subscription"].clone(), sub["references_only"].clone(), sub["org_references_only"].clone(), sub["delivery"].clone()),
        (json!("wakeful"), json!(false), json!(true), json!("wakeful; references only (the user's setting for your org)")),
        "{sub}"
    );
    assert!(
        text.contains("Still subscribed; now wakeful; references only (the user's setting for your org). Notices already waiting stay as they are. You asked for every post as it arrives, but the user set this feed to references only for your org, so posts reach you only with a reference. Your own choice is kept and applies again if the org goes back to all posts."),
        "{text}"
    );
    assert!(!own_references_only(w, "boss").await, "boss's own value is stored as all");

    let (d, d_row) = bob_says(s, "bob-13d", "Plain post D", None).await;
    for agent in ["front", "boss"] {
        assert_eq!(row_of(w, d_row, agent).await.map(|r| (r.wake, r.held)), Some((false, true)), "{agent}'s row of D is held under the org's value");
    }
    // a held row is never due (index hub_feed_deliveries_due); a pass that wrongly took it has these seconds to show it
    tokio::time::sleep(Duration::from_secs(3)).await;
    for agent in ["front", "boss"] {
        assert!(feed_mail_with(w, agent, &d).await.is_none(), "no digest brings {agent} D while it is held");
    }

    let off = user_tool(s, "orgtree_feed", json!({ "action": "org", "feed": s.feed, "org_references_only": false })).await;
    assert_eq!(
        (off["org_references_only"].clone(), off["affected"].clone()),
        (json!(false), json!(2)),
        "front and boss (its own value is all) both go back to all posts: {off}"
    );
    let line_off = crate::domain::hub_feed_events::org_switch_notice(&s.feed, false);
    assert_eq!(switch_lines(s, "front").await, vec![(true, line_on), (true, line_off.clone())], "front's line back");
    assert_eq!(switch_lines(s, "boss").await, vec![(true, line_off)], "boss's line back");

    let (e, _) = bob_says(s, "bob-13e", "Plain post E", None).await;
    for agent in ["front", "boss"] {
        let (_, _, body) = digest_with(s, agent, &e).await;
        assert!(body.contains(&d), "{agent}: D, held, comes with E: {body}");
    }
}

/// The live feed threads and subscriptions of an agent, by slug.
#[nolog]
async fn feed_threads(w: &World, agent: i64) -> (Vec<String>, Vec<String>) {
    let mut out = Vec::new();
    for table in ["hub_feed_links", "hub_feed_agent_subs"] {
        let q = format!("SELECT f.slug FROM ot.{table} x JOIN ot.hub_feeds f ON f.id = x.feed_id WHERE x.agent_id = $1 AND x.ended_at IS NULL ORDER BY f.slug");
        out.push(w.c.query(&q, &[&agent]).await.unwrap().iter().map(|r| r.get::<_, String>(0)).collect::<Vec<_>>());
    }
    let subs = out.pop().unwrap();
    (out.pop().unwrap(), subs)
}

/// Whether the delivery row of `post_row` for an agent wakes it (None: it has none).
#[nolog]
async fn wakes(w: &World, post_row: i64, agent: i64) -> Option<bool> {
    w.c.query_opt("SELECT wake FROM ot.hub_feed_deliveries WHERE post_row = $1 AND agent_id = $2", &[&post_row, &agent]).await.unwrap().map(|r| r.get(0))
}

/// Waited for: `done` within 60 s.
#[nolog]
async fn until<F: std::future::Future<Output = bool>>(s: &Scene, what: &str, done: impl Fn() -> F) {
    let began = Instant::now();
    while !done().await {
        assert!(began.elapsed() < Duration::from_secs(60), "not within 60 s: {what}{}", s.hub.logs());
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    println!("[engine] {what} after {} ms", began.elapsed().as_millis());
}

/// 14. (feed threads) two agents without any outside right get a feed thread with the scenario's feed, one of them a
///     second feed too. The hub still sees one subscription of the org. Posts reach each by its own flags, a reply to
///     one's post is a reference for it alone, and no agent's name leaves the org. Answers the two agents.
#[nolog]
async fn step14(s: &Scene) -> (Caller, Caller) {
    println!("== step 14");
    let w = &s.w;
    let mut made = Vec::new();
    for name in ["reader", "second"] {
        let id: i64 = w
            .c
            .query_one(
                "INSERT INTO ot.agents(org_id,name,parent_id,kind,tier,state,scope,born) VALUES($1,$2,$3,'agent','sol','live','{}','2026-12-25') RETURNING id",
                &[&w.org, &name, &w.ids["boss"]],
            )
            .await
            .unwrap()
            .get(0);
        made.push(Caller { org_id: w.org, org_slug: "feeds-r".into(), agent_id: id, name: name.into() });
    }
    let (second, reader) = (made.pop().unwrap(), made.pop().unwrap());
    let no = refused(&w.e, &reader, "orgtree_feed", json!({ "action": "read", "feed": s.feed })).await;
    assert!(no.contains("A feed thread gives an agent one feed"), "{no}");

    let two = s.feed.replace(SLUG, "e2e-two");
    s.tool(&s.front, "orgtree_message", json!({ "metadata": { "to": two, "create": true }, "body": "The second feed" })).await;
    let open = user_tool(s, "orgtree_thread", json!({ "action": "create", "feed": s.feed, "agent": "reader" })).await;
    assert_eq!((open["changed"].clone(), open["feed_thread"]["subscribed"].clone(), open["feed_thread"]["connected"].clone()), (json!(true), json!(true), json!(true)), "{open}");
    user_tool(s, "orgtree_thread", json!({ "action": "create", "feed": two, "agent": "reader" })).await;
    user_tool(s, "orgtree_thread", json!({ "action": "create", "feed": s.feed, "agent": "second", "wake": false })).await;
    let both = vec!["e2e-news".to_string(), "e2e-two".to_string()];
    assert_eq!(feed_threads(w, reader.agent_id).await, (both.clone(), both));
    assert_eq!(hub_subscribers(&s.hub, &s.bob, &s.us).await.0, 1, "the hub sees the org once, whoever is subscribed in it");

    let (post, row) = bob_says(s, "bob-14a", "News for everyone", None).await;
    assert_eq!((wakes(w, row, reader.agent_id).await, wakes(w, row, second.agent_id).await), (Some(true), Some(false)), "each by its own flags");
    until(s, "the reader's digest", || async { w.c.query_opt("SELECT 1 FROM ot.mail WHERE recipient_agent_id = $1 AND kind = 'feed' AND strpos(body, $2) > 0", &[&reader.agent_id, &post]).await.unwrap().is_some() }).await;
    let page = s.tool(&reader, "orgtree_feed", json!({ "action": "read", "feed": s.feed })).await;
    assert_eq!(post_in(&page, &post)["body"], json!("News for everyone"));

    let sent = s.tool(&reader, "orgtree_message", json!({ "metadata": { "to": s.feed, "reply_to": post }, "body": "An answer from the feed thread" })).await;
    let answer = sent["post"].as_str().unwrap().to_string();
    let on_hub = hub_posts(&s.hub, &s.bob).await.into_iter().find(|p| p["id"] == json!(answer)).expect("the answer is on the hub");
    assert_eq!(on_hub["from"], json!(s.us), "it goes out as the org");
    assert!(!on_hub.to_string().contains("reader"), "no agent's name leaves the org: {on_hub}");
    let (_, row) = bob_says(s, "bob-14b", "Thanks", Some(&answer)).await;
    assert_eq!((wakes(w, row, reader.agent_id).await, wakes(w, row, second.agent_id).await), (Some(true), Some(false)), "a reply to the reader's post is a reference for the reader alone");
    let front: (bool, Option<String>) = {
        let r = w.c.query_one("SELECT ref_mention, ref_reply_to FROM ot.hub_feed_deliveries WHERE post_row = $1 AND agent_id = $2", &[&row, &w.ids["front"]]).await.unwrap();
        (r.get(0), r.get(1))
    };
    assert_eq!(front, (false, None), "and none for the holder");
    (reader, second)
}

/// 15. (feed threads) the hub's operator removes the second feed: its feed thread ends and the agent is told. The org
///     leaves the hub and comes back: the feed thread waits, shown as not connected, and goes on.
#[nolog]
async fn step15(s: &Scene, reader: &Caller) {
    println!("== step 15");
    let w = &s.w;
    s.hub.operator(&["feed", "remove", "e2e-two", "--reason", "the test removes it"]).await;
    until(s, "the removed feed's thread ends", || async { feed_threads(w, reader.agent_id).await == (vec!["e2e-news".to_string()], vec!["e2e-news".to_string()]) }).await;
    // the notice is written after the ending's commit
    until(s, "the agent is told", || async { w.c.query_one("SELECT count(*) FROM ot.mail WHERE recipient_agent_id = $1 AND body LIKE '%was removed on its mail hub%'", &[&reader.agent_id]).await.unwrap().get::<_, i64>(0) == 1 }).await;

    let enabled = |on: bool| {
        let c = &w.c;
        let e = &w.e;
        async move {
            c.execute("UPDATE ot.orgs SET net = jsonb_set(net, '{hubs,0,enabled}', $2) WHERE id = $1", &[&w.org, &json!(on)]).await.unwrap();
            crate::net::kick(e);
        }
    };
    let connected = || async { crate::domain::hub_feed_threads::rows(&w.e, &w.c, w.org, Some(&[reader.agent_id])).await.unwrap()[0]["connected"] == json!(true) };
    enabled(false).await;
    until(s, "the feed thread shows as not connected", || async { !connected().await }).await;
    assert_eq!(feed_threads(w, reader.agent_id).await.0, ["e2e-news"], "it is kept");
    enabled(true).await;
    until(s, "the feed thread is connected again", connected).await;
    let (_, row) = bob_says(s, "bob-15", "After coming back", None).await;
    assert_eq!(wakes(w, row, reader.agent_id).await, Some(true));
}

/// 16. (feed threads) closing one agent's feed thread and retiring the other's agent; a move keeps it.
#[nolog]
async fn step16(s: &Scene, reader: &Caller, second: &Caller) {
    println!("== step 16");
    let w = &s.w;
    user_tool(s, "orgtree_thread", json!({ "action": "close", "feed": s.feed, "agent": "second" })).await;
    let handle = w.e.orgs.by_id(w.org).unwrap();
    let req = json!({ "op": "move", "node": "reader", "new_parent": "plain" });
    crate::util::boxed(|| crate::domain::ops::run(&w.e, &handle, crate::domain::ops::Actor::User, &req)).await.unwrap();
    let (_, row) = bob_says(s, "bob-16a", "After the close and the move", None).await;
    assert_eq!((wakes(w, row, reader.agent_id).await, wakes(w, row, second.agent_id).await), (Some(true), None));
    refused(&w.e, second, "orgtree_feed", json!({ "action": "read", "feed": s.feed })).await;
}

/// 17. (feed threads) a restart: the first engine stops, another starts on the same database, and the feed thread goes
///     on; then the agent is retired and nothing reaches it any more.
#[nolog]
async fn step17(mut s: Scene, reader: Caller) -> Scene {
    println!("== step 17");
    s.w.e.shutdown.cancel();
    tokio::time::sleep(Duration::from_millis(800)).await;
    s.w.e = crate::domain::hub_feeds::rights_tests::engine_on(s.w.org);
    let us = meet(&s.w, &s.hub).await;
    assert_eq!(us, s.us, "the same org on the hub");
    let (post, row) = bob_says(&s, "bob-17a", "After the restart", None).await;
    assert_eq!(wakes(&s.w, row, reader.agent_id).await, Some(true));
    let page = s.tool(&reader, "orgtree_feed", json!({ "action": "read", "feed": s.feed })).await;
    assert_eq!(post_in(&page, &post)["body"], json!("After the restart"));
    let handle = s.w.e.orgs.by_id(s.w.org).unwrap();
    let req = json!({ "op": "retire", "node": "reader" });
    crate::util::boxed(|| crate::domain::ops::run(&s.w.e, &handle, crate::domain::ops::Actor::User, &req)).await.unwrap();
    assert_eq!(feed_threads(&s.w, reader.agent_id).await, (Vec::new(), Vec::new()));
    let (_, row) = bob_says(&s, "bob-17b", "After the retirement", None).await;
    assert_eq!(wakes(&s.w, row, reader.agent_id).await, None);
    s
}

/// 18. the hub is taken out of the org's hubs and added again under a new row, with a post in between: front, a holder
///     subscribed since step 3, keeps its choices and gets the post and the next one.
#[nolog]
async fn step18(s: &Scene) {
    println!("== step 18");
    let w = &s.w;
    let front = w.ids["front"];
    let net: Value = w.c.query_one("SELECT net FROM ot.orgs WHERE id = $1", &[&w.org]).await.unwrap().get(0);
    let choices = || async { w.c.query("SELECT f.hub, s.wake, s.wake_on_reference, s.references_only FROM ot.hub_feed_agent_subs s JOIN ot.hub_feeds f ON f.id = s.feed_id WHERE s.agent_id = $1 AND s.ended_at IS NULL AND f.slug = $2", &[&front, &SLUG]).await.unwrap().iter().map(|r| (r.get::<_, String>(0), r.get::<_, bool>(1), r.get::<_, bool>(2), r.get::<_, bool>(3))).collect::<Vec<_>>() };
    let before = choices().await;
    assert_eq!(before.len(), 1);
    let hubs = |list: Value| {
        let (c, e) = (&w.c, &w.e);
        async move {
            c.execute("UPDATE ot.orgs SET net = jsonb_set(net, '{hubs}', $2) WHERE id = $1", &[&w.org, &list]).await.unwrap();
            crate::net::kick(e);
        }
    };
    hubs(json!([])).await;
    until(s, "the hub is gone", || async { !crate::net::feeds::is_connected(&w.e, w.org, "h1") }).await;
    let (st, away) = s.hub.call(&s.bob.auth, "POST", "/api/feeds/send", Some(json!({ "feed_id": SLUG, "op": "bob-18a", "body": "While you were away" }))).await;
    assert_eq!(st, 200, "{away}");
    let mut again = net["hubs"].clone();
    again[0]["id"] = json!("h9");
    hubs(again).await;
    until(s, "the hub is back under a new row", || async { crate::net::feeds::is_connected(&w.e, w.org, "h9") }).await;
    let (_, row) = bob_says(s, "bob-18b", "And after", None).await;
    assert!(wakes(w, row, front).await.is_some(), "the holder goes on receiving");
    let missed = stored(w, &s.hub, away["post_id"].as_str().unwrap()).await;
    assert!(wakes(w, missed, front).await.is_some(), "and what came while the hub was away");
    let after = choices().await;
    assert_eq!((after[0].0.as_str(), after[0].1, after[0].2, after[0].3), ("h9", before[0].1, before[0].2, before[0].3), "with its own choices");
    assert_eq!(hub_subscribers(&s.hub, &s.bob, &s.us).await.0, 1);
}

/// The lead's scenario (m379c7ca85781, m5dc0d57601e8, m8d323ee9e610; the flags' steps 10 to 13, m559c66c4033a),
/// each step in a frame of its own.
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
    boxed(|| step10(&s)).await;
    boxed(|| step11(&s, &made.weak_post)).await;
    boxed(|| step12(&s)).await;
    boxed(|| step13(&s)).await;
    println!("== steps 10 to 13 passed");
    let (reader, second) = boxed(|| step14(&s)).await;
    boxed(|| step15(&s, &reader)).await;
    boxed(|| step16(&s, &reader, &second)).await;
    let s = boxed(|| step17(s, reader)).await;
    println!("== steps 14 to 17 passed");
    boxed(|| step18(&s)).await;
    println!("== step 18 passed");
    let Scene { hub, w, .. } = s;
    w.e.shutdown.cancel();
    tokio::time::sleep(Duration::from_millis(500)).await;
    hub.stop().await;
}
